//! Match explicit body names. Never fall back to file order or a joint
//! count. Both Mixamo's LeftShoulder → LeftArm and the common alternative
//! LeftCollar → LeftShoulder → LeftElbow need to work.

use super::{Error, Joint};
use crate::figure::human::at;

pub(super) const PARTS: usize = at::FINGERS[0];
pub(super) type Slots = [Option<usize>; PARTS];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Name {
    Part(usize),
    Root,
    Spine,
    Shoulder(usize),
    Leg(usize),
    Unknown,
}

fn side_name(side: usize, bone: &str) -> Option<Name> {
    let [arm, forearm, hand] = at::ARMS[side];
    let [thigh, shin, foot] = at::LEGS[side];
    let part = match bone {
        "clavicle" | "collar" | "collarbone" => at::SHOULDERS[side],
        "shoulder" => return Some(Name::Shoulder(side)),
        "arm" | "upperarm" | "uparm" | "shldr" | "humerus" => arm,
        "elbow" | "forearm" | "lowerarm" | "loarm" => forearm,
        "wrist" | "hand" => hand,
        "hip" | "thigh" | "upleg" | "upperleg" => thigh,
        "leg" => return Some(Name::Leg(side)),
        "knee" | "shin" | "lowerleg" | "calf" => shin,
        "foot" | "ankle" => foot,
        "toe" | "toes" | "toebase" | "ball" => 19 + side,
        _ => return None,
    };
    Some(Name::Part(part))
}

fn name(raw: &str) -> Name {
    let last = raw.rsplit([':', '|']).next().unwrap_or_default();
    // Never drop arbitrary non-ASCII characters to create a match.
    if !last.is_ascii() {
        return Name::Unknown;
    }
    let compact = last
        .chars()
        .filter(|c| !matches!(c, '-' | '_' | '.'))
        .collect::<String>()
        .to_ascii_lowercase();
    let mut key = compact.as_str();
    for prefix in ["mixamorig", "bip"] {
        if let Some(rest) = key.strip_prefix(prefix) {
            key = rest.trim_start_matches(|c: char| c.is_ascii_digit());
            break;
        }
    }
    let part = match key.trim_end_matches(|c: char| c.is_ascii_digit()) {
        "root" => return Name::Root,
        "hips" | "pelvis" | "hip" => at::HIPS,
        "spine" | "lowerback" | "abdomen" | "waist" => return Name::Spine,
        "chest" | "upperchest" | "upperback" | "thorax" => at::CHEST,
        "neck" => at::NECK,
        "head" => at::HEAD,
        _ => {
            for (side, label) in [(0, "left"), (1, "right"), (0, "l"), (1, "r")] {
                for rest in [key.strip_prefix(label), key.strip_suffix(label)]
                    .into_iter()
                    .flatten()
                {
                    if let Some(part) = side_name(side, rest) {
                        return part;
                    }
                }
            }
            return Name::Unknown;
        }
    };
    Name::Part(part)
}

/// Only walk parents of the child. Joint indices are topologically ordered.
pub(super) fn below(joints: &[Joint], mut child: usize, ancestor: usize) -> bool {
    while child > ancestor {
        let Some(parent) = joints[child].parent else {
            break;
        };
        child = parent;
    }
    child == ancestor
}

pub(super) fn slots(joints: &[Joint]) -> Result<Slots, Error> {
    let names: Vec<_> = joints.iter().map(|joint| name(&joint.name)).collect();
    let has_chest = names.contains(&Name::Part(at::CHEST));
    let mut slots: Slots = [None; PARTS];
    for (i, &role) in names.iter().enumerate() {
        let descendant = |wanted| {
            names
                .iter()
                .enumerate()
                .skip(i + 1)
                .any(|(j, &other)| other == wanted && below(joints, j, i))
        };
        let slot = match role {
            Name::Root | Name::Unknown => continue,
            Name::Part(part) => part,
            Name::Spine => {
                // Mixamo's Spine, Spine1 and Spine2 share Sue's spine and
                // chest. The final mapped turn includes all intermediate ones.
                match slots[at::SPINE] {
                    Some(previous) if !below(joints, i, previous) => return Err(Error::Ambiguous),
                    Some(_) if !has_chest => at::CHEST,
                    _ => at::SPINE,
                }
            }
            Name::Shoulder(side) => {
                let [upper, lower, _] = at::ARMS[side];
                if !descendant(Name::Part(upper))
                    && (descendant(Name::Part(lower)) || slots[at::SHOULDERS[side]].is_some())
                {
                    upper
                } else {
                    at::SHOULDERS[side]
                }
            }
            Name::Leg(side) => {
                let [upper, lower, _] = at::LEGS[side];
                if slots[upper].is_none() && descendant(Name::Part(lower)) {
                    upper
                } else {
                    lower
                }
            }
        };
        if let Some(previous) = slots[slot]
            && (!matches!(slot, at::SPINE | at::CHEST | at::NECK) || !below(joints, i, previous))
        {
            return Err(Error::Ambiguous);
        }
        slots[slot] = Some(i);
    }
    // "Root" alone could describe any object. Accept it as a pelvis only
    // when the hierarchy identifies a torso above both named thighs.
    if names.first() == Some(&Name::Root)
        && slots[at::HIPS].is_none()
        && (slots[at::SPINE].is_some() || slots[at::CHEST].is_some())
        && at::LEGS.iter().all(|leg| slots[leg[0]].is_some())
    {
        slots[at::HIPS] = Some(0);
    }
    if !slots.iter().flatten().any(|&index| {
        joints[index]
            .channels
            .iter()
            .any(|channel| matches!(channel, super::Channel::Rotation(_)))
    }) {
        return Err(Error::NoBody);
    }
    Ok(slots)
}
