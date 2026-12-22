//! Map joints to the body's stable order. A standalone head has four
//! extra slots. They are transient lookup keys, never stored as joints.

use std::collections::HashMap;

use super::{Body, JOINTS, Kind, PosePart, Side, at, human};

const NOSE: usize = JOINTS.len();
const BROW: usize = NOSE + 1;
const EARS: [usize; 2] = [BROW + 1, BROW + 2];
const COUNT: usize = BROW + 3;
const TOES: [usize; 2] = [19, 20];

pub(super) const HEAD: [usize; 9] = [
    at::NECK,
    at::HEAD,
    at::JAW,
    NOSE,
    BROW,
    at::EYES[0],
    at::EYES[1],
    EARS[0],
    EARS[1],
];

pub(super) fn finger(slot: usize) -> bool {
    (at::FINGERS[0]..at::JAW).contains(&slot)
}

pub(super) fn region(slot: usize) -> PosePart {
    for side in [Side::Left, Side::Right] {
        let i = side as usize;
        if slot == at::ARMS[i][2] || (at::FINGERS[i]..at::FINGERS[i] + 15).contains(&slot) {
            return PosePart::Hand(side);
        }
        if slot == at::SHOULDERS[i] || at::ARMS[i][..2].contains(&slot) {
            return PosePart::Arm(side);
        }
        if slot == TOES[i] || at::LEGS[i].contains(&slot) {
            return PosePart::Leg(side);
        }
    }
    match slot {
        at::HIPS => PosePart::Lower,
        at::SPINE | at::CHEST => PosePart::Torso,
        at::HEAD | at::NECK => PosePart::Head,
        _ => PosePart::Face,
    }
}

/// Fixed-size table even for a large rig. Two imported joints resolving
/// to the same role make the role ambiguous, so neither is overwritten.
pub(super) struct Slots([Option<usize>; COUNT]);

impl Slots {
    pub(super) fn of(body: &Body) -> Self {
        let mut out = [None; COUNT];
        match body.kind {
            Kind::Body => {
                for (i, slot) in out.iter_mut().take(JOINTS.len()).enumerate() {
                    *slot = Some(i);
                }
            }
            Kind::Head => {
                for (index, slot) in HEAD.into_iter().enumerate() {
                    out[slot] = Some(index);
                }
            }
            Kind::Imported => {
                let mut seen = [false; COUNT];
                for (i, joint) in human::shaped(body).joints.iter().enumerate() {
                    if let Some(slot) = named(joint.name) {
                        out[slot] = (!seen[slot]).then_some(i);
                        seen[slot] = true;
                    }
                }
            }
            Kind::Hand => {}
        }
        Self(out)
    }

    pub(super) fn iter(&self) -> impl Iterator<Item = (usize, usize)> + '_ {
        self.0
            .iter()
            .enumerate()
            .filter_map(|(slot, index)| index.map(|i| (slot, i)))
    }

    pub(super) fn get(&self, slot: usize) -> Option<usize> {
        self.0[slot]
    }
}

/// Recognize complete names only. Accept namespaces, LeftArm, arm.L and
/// L_arm. A label such as "bright light" contains neither a side marker
/// nor a known anatomical role.
pub(super) fn named(name: &str) -> Option<usize> {
    let raw = name.rsplit([':', '|']).next()?.trim();
    if raw.len() > 160 || !raw.is_ascii() {
        return None;
    }
    let compact: String = raw
        .bytes()
        .filter(u8::is_ascii_alphanumeric)
        .map(|b| char::from(b.to_ascii_lowercase()))
        .collect();
    let name = compact.as_str();
    match name {
        "hips" | "pelvis" => return Some(at::HIPS),
        "spine" => return Some(at::SPINE),
        "chest" | "upperchest" | "spine2" => return Some(at::CHEST),
        "neck" => return Some(at::NECK),
        "head" | "skull" => return Some(at::HEAD),
        "jaw" => return Some(at::JAW),
        "nose" => return Some(NOSE),
        "brow" => return Some(BROW),
        _ => {}
    }
    for (i, label) in ["left", "right"].into_iter().enumerate() {
        let short = label.as_bytes()[0];
        let mut part = name
            .strip_prefix(label)
            .or_else(|| name.strip_suffix(label));
        if part.is_none() {
            let bytes = raw.as_bytes();
            if bytes.len() > 2
                && bytes[0].to_ascii_lowercase() == short
                && !bytes[1].is_ascii_alphanumeric()
            {
                part = name.get(1..);
            } else if bytes.len() > 2
                && bytes[bytes.len() - 1].to_ascii_lowercase() == short
                && !bytes[bytes.len() - 2].is_ascii_alphanumeric()
            {
                part = name.get(..name.len() - 1);
            }
        }
        let Some(part) = part else { continue };
        return Some(match part {
            "shoulder" | "clavicle" | "collar" => at::SHOULDERS[i],
            "arm" | "upperarm" => at::ARMS[i][0],
            "forearm" | "lowerarm" | "elbow" => at::ARMS[i][1],
            "hand" | "wrist" => at::ARMS[i][2],
            "thigh" | "upperleg" | "upleg" => at::LEGS[i][0],
            "shin" | "leg" | "lowerleg" | "knee" | "calf" => at::LEGS[i][1],
            "foot" | "ankle" => at::LEGS[i][2],
            "toes" | "toe" | "toebase" => TOES[i],
            "eye" => at::EYES[i],
            "ear" => EARS[i],
            _ => at::FINGERS[i] + digit(part)?,
        });
    }
    None
}

fn digit(part: &str) -> Option<usize> {
    let part = part.strip_prefix("hand").unwrap_or(part);
    for (label, i) in [
        ("index", 0),
        ("middle", 1),
        ("ring", 2),
        ("little", 3),
        ("pinky", 3),
        ("thumb", 4),
    ] {
        if let Some(segment) = part.strip_prefix(label) {
            let segment = segment.strip_prefix("finger").unwrap_or(segment);
            let joint = match segment {
                "base" | "proximal" | "1" | "01" => 0,
                "middle" | "intermediate" | "2" | "02" => 1,
                "tip" | "distal" | "3" | "03" => 2,
                _ => return None,
            };
            return Some(3 * i + joint);
        }
    }
    None
}

/// Full in-memory transfer can also use exact unique names such as
/// "Tail 1". Unrecognized names never participate in regional operations.
pub(super) fn other_matches(from: &Body, to: &Body, mut matched: impl FnMut(usize, usize)) {
    fn names(body: &Body) -> HashMap<&'static str, Option<usize>> {
        let mut map = HashMap::new();
        for (index, joint) in human::shaped(body).joints.iter().enumerate() {
            if !joint.name.trim().is_empty() && named(joint.name).is_none() {
                map.entry(joint.name)
                    .and_modify(|entry| *entry = None)
                    .or_insert(Some(index));
            }
        }
        map
    }
    let source = names(from);
    if source.is_empty() {
        return;
    }
    for (name, index) in names(to) {
        if let (Some(a), Some(b)) = (source.get(name).copied().flatten(), index) {
            matched(a, b);
        }
    }
}
