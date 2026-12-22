//! Regional pose application and the side-to-side Mirror Pose operation.
//! The result is an ordinary Pose. The caller records one pose edit,
//! exactly as for a preset. No selection, mask or source is persisted.

mod slots;
#[cfg(test)]
mod tests;
mod vrm;

use super::human::{self, at};
use super::{
    Body, HAND, JOINTS, Kind, Pose, Side, hand_from_body, hand_onto_body, held, limited, solve,
};
use slots::{HEAD, Slots, region};

/// Which local joint turns to take from a pose. Upper and lower divide
/// the full body at the waist. Arms and hands are deliberately disjoint
/// so applying an arm gesture can keep an existing grip.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PosePart {
    /// Every compatible joint.
    #[default]
    All,
    /// Spine, chest, neck, head, face, both arms and both hands.
    Upper,
    /// Pelvis, both legs, feet and toes.
    Lower,
    /// Spine and chest, leaving the pelvis and neck angles alone.
    Torso,
    /// Neck, skull and all available face joints.
    Head,
    /// Jaw and eyes, plus the other face parts of a standalone head.
    Face,
    /// Shoulder, upper arm and forearm.
    Arm(Side),
    /// Wrist and all fifteen finger joints.
    Hand(Side),
    /// Thigh, shin, foot and toes.
    Leg(Side),
}

impl PosePart {
    fn includes(self, joint: Self) -> bool {
        match self {
            Self::All => true,
            Self::Upper => matches!(
                joint,
                Self::Torso | Self::Head | Self::Face | Self::Arm(_) | Self::Hand(_)
            ),
            Self::Lower => matches!(joint, Self::Lower | Self::Leg(_)),
            Self::Head => matches!(joint, Self::Head | Self::Face),
            _ => self == joint,
        }
    }
}

/// Groups enabled in Mirror Pose. The default includes all three.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MirrorParts {
    /// Shoulder, upper arm and forearm.
    pub arms: bool,
    /// Wrist and fingers.
    pub hands: bool,
    /// Thigh, shin, foot and toes.
    pub legs: bool,
}

impl Default for MirrorParts {
    fn default() -> Self {
        Self {
            arms: true,
            hands: true,
            legs: true,
        }
    }
}

/// The narrowest selectable part for a picked joint. The hip belongs
/// to Lower. An unfamiliar imported bone has no implied body part.
#[must_use]
pub fn pose_part(body: &Body, joint: usize) -> Option<PosePart> {
    let slot = match body.kind {
        Kind::Body => (joint < JOINTS.len()).then_some(joint)?,
        Kind::Hand => return (joint < HAND.len()).then_some(PosePart::Hand(body.side)),
        Kind::Head => *HEAD.get(joint)?,
        Kind::Imported => match crate::model3d::humanoid(body.rig) {
            Some(map) => map.slot(joint)?,
            None => slots::named(human::shaped(body).joints.get(joint)?.name)?,
        },
    };
    Some(region(slot))
}

/// Apply a preset or registered pose to part of the current figure.
/// A hand material affects fingers only on a body. Either Arm or Hand
/// selects that side, Upper or All takes both. A body pose can supply
/// one standalone hand (pick Hand, or use the hand model's side).
///
/// A material identifies only its kind. Imported sources therefore
/// require [`applied_part_from`] and the actual source rig. None means
/// the source or requested part could not be applied. An unchanged
/// result can be skipped when recording undo.
#[must_use]
pub fn applied_part(
    base: &Pose,
    body: &Body,
    source: &Pose,
    source_kind: Kind,
    part: PosePart,
    pins: &[usize],
    keep: bool,
) -> Option<Pose> {
    if source_kind == Kind::Imported {
        return None;
    }
    let from = if body.kind == source_kind {
        *body
    } else {
        Body {
            kind: source_kind,
            ..Body::default()
        }
    };
    applied_part_from(base, body, source, &from, part, pins, keep)
}

/// Apply a pose with its source model available. Built-in bodies use
/// their own hand frames. Body poses on a VRM use the declared skeleton,
/// retaining the current face and finger turns. Other imports use named joints in
/// their local axes, never a guessed skeleton based on the joint count.
/// Unknown joints of different rigs are skipped unless their names match
/// exactly in All. This does not retarget different bind orientations or
/// infer how a standalone hand fits an imported skeleton.
///
/// Pins take precedence. Unrelated angles (including any outside limits)
/// remain untouched except for the compensation needed to hold a pin.
#[must_use]
pub fn applied_part_from(
    base: &Pose,
    body: &Body,
    source: &Pose,
    from: &Body,
    part: PosePart,
    pins: &[usize],
    keep: bool,
) -> Option<Pose> {
    let mut edit = Changes::new(base, body, pins);
    if from.kind == Kind::Body
        && body.kind == Kind::Imported
        && let Some(map) = crate::model3d::humanoid(body.rig)
    {
        vrm::transfer(&mut edit, source, from, part, &map)?;
        return edit.finish(keep);
    }
    match (from.kind, body.kind) {
        (Kind::Hand, Kind::Body) => {
            for side in [Side::Left, Side::Right] {
                if part.includes(PosePart::Hand(side)) || part == PosePart::Arm(side) {
                    edit.fingers(side, source, source.0.len().saturating_sub(1));
                }
            }
        }
        (Kind::Body, Kind::Hand) => {
            let side = match part {
                PosePart::Hand(side) => side,
                PosePart::All | PosePart::Upper => body.side,
                _ => return None,
            };
            let hand = hand_from_body(from, source, side);
            let count = source
                .0
                .len()
                .saturating_sub(at::FINGERS[side as usize])
                .min(15);
            for index in 1..=count {
                edit.put(index, hand.0[index]);
            }
        }
        (Kind::Hand, Kind::Hand) if matches!(part, PosePart::All | PosePart::Hand(_)) => {
            for (index, &turn) in source.0.iter().take(HAND.len()).enumerate() {
                edit.put(index, turn);
            }
        }
        (Kind::Hand, _) | (_, Kind::Hand) => return None,
        (Kind::Imported, Kind::Imported) if part == PosePart::All && body.rig == from.rig => {
            // The exact same skeleton can even pose its unnamed bones.
            let count = human::shaped(body).joints.len();
            for (index, &turn) in source.0.iter().take(count).enumerate() {
                edit.put(index, turn);
            }
        }
        _ => {
            let to = Slots::of(body);
            let original = Slots::of(from);
            let carry = body.kind == Kind::Body
                && from.kind == Kind::Body
                && from != body
                && matches!(part, PosePart::All | PosePart::Upper | PosePart::Hand(_))
                && human::shaped(body).hands != human::shaped(from).hands;
            for (slot, index) in to.iter() {
                if !part.includes(region(slot)) || (carry && slots::finger(slot)) {
                    continue;
                }
                if let Some(angle) = original.get(slot).and_then(|i| source.0.get(i)) {
                    edit.put(index, *angle);
                }
            }
            if carry {
                for side in [Side::Left, Side::Right] {
                    if part.includes(PosePart::Hand(side)) {
                        edit.carry_fingers(from, source, side, side);
                    }
                }
            }
            if part == PosePart::All && from.kind == Kind::Imported && body.kind == Kind::Imported {
                slots::other_matches(from, body, |a, b| {
                    if let Some(&angle) = source.0.get(a) {
                        edit.put(b, angle);
                    }
                });
            }
        }
    }
    edit.finish(keep)
}

/// Mirror enabled groups from one side to the other. Some(Left) writes
/// only the right side. None swaps the two sides from the same snapshot.
/// The torso, face and unselected groups keep their own turns. Standalone
/// heads and hands have no paired limbs. An unpaired or ambiguous bone
/// on an imported skeleton has no partner and is skipped.
#[must_use]
pub fn mirrored_parts(
    base: &Pose,
    body: &Body,
    from: Option<Side>,
    parts: MirrorParts,
    pins: &[usize],
    keep: bool,
) -> Option<Pose> {
    if !matches!(body.kind, Kind::Body | Kind::Imported) {
        return None;
    }
    let mut edit = Changes::new(base, body, pins);
    let slots = Slots::of(body);
    for (source, target) in [(Side::Left, Side::Right), (Side::Right, Side::Left)] {
        if from.is_some_and(|side| side != source) {
            continue;
        }
        for (slot, index) in slots.iter() {
            let chosen = match region(slot) {
                PosePart::Arm(side) => parts.arms && side == target,
                PosePart::Hand(side) => parts.hands && side == target,
                PosePart::Leg(side) => parts.legs && side == target,
                _ => false,
            };
            if !chosen || (body.kind == Kind::Body && slots::finger(slot)) {
                continue;
            }
            if let Some(other) = JOINTS.get(slot).and_then(|joint| joint.mirror)
                && let Some([x, y, z]) = slots.get(other).and_then(|i| base.0.get(i)).copied()
            {
                edit.put(index, [x, -y, -z]);
            }
        }
        if parts.hands && body.kind == Kind::Body {
            edit.carry_fingers(body, base, source, target);
        }
    }
    edit.finish(keep)
}

/// Blend toward a pose on the same skeleton. The part masks have
/// already been applied to `target`. Do not clamp unrelated joints.
/// Resolve pins after interpolation so a half-strength bend keeps
/// the hand or foot planted too.
#[must_use]
pub fn blended_pose(
    base: &Pose,
    body: &Body,
    target: &Pose,
    amount: f32,
    pins: &[usize],
    keep: bool,
) -> Pose {
    if !amount.is_finite() || amount <= 0.0 || base == target {
        return base.clone();
    }
    let mut changes = Changes::new(base, body, pins);
    for (joint, &end) in target.0.iter().enumerate() {
        let start = base.0.get(joint).copied().unwrap_or_default();
        if start == end {
            continue;
        }
        let mut turn = end;
        if amount < 1.0 {
            let bounds = super::limits(body, joint);
            for axis in 0..3 {
                let mut by = end[axis] - start[axis];
                // A limited shoulder must pass through its legal arc.
                // Free rotations instead take the short way across 180.
                if (!keep || bounds[axis][1] - bounds[axis][0] >= 360.0) && by.abs() > 180.0 {
                    by = (by + 180.0).rem_euclid(360.0) - 180.0;
                }
                turn[axis] = start[axis] + amount * by;
            }
        }
        changes.put(joint, turn);
    }
    changes.finish(keep).unwrap_or_else(|| base.clone())
}

/// Track written channels so enforcing limits cannot clamp a different
/// limb, overwrite the face, or erase extra turns in a stored pose.
struct Changes<'a> {
    base: &'a Pose,
    body: &'a Body,
    pins: &'a [usize],
    next: Pose,
    touched: Vec<usize>,
}

impl<'a> Changes<'a> {
    fn new(base: &'a Pose, body: &'a Body, pins: &'a [usize]) -> Self {
        Self {
            base,
            body,
            pins,
            next: base.clone(),
            touched: Vec::new(),
        }
    }

    fn put(&mut self, joint: usize, turn: [f32; 3]) {
        if self.pins.contains(&joint) || !turn.into_iter().all(f32::is_finite) {
            return;
        }
        if self.next.0.len() <= joint {
            self.next.0.resize(joint + 1, [0.; 3]);
        }
        self.next.0[joint] = turn;
        self.touched.push(joint);
    }

    fn fingers(&mut self, side: Side, hand: &Pose, count: usize) {
        if count == 0 {
            return;
        }
        let first = at::FINGERS[side as usize];
        let mut converted = Pose(Vec::new());
        hand_onto_body(self.body, &mut converted, side, hand);
        for index in first..first + count.min(15) {
            // Two inverse frame changes can introduce a few millionths
            // of a degree. A neutral or already-matching grip should
            // not create an edit merely from floating point noise.
            let mut angle = converted.0[index];
            if angle.iter().all(|v| v.abs() < 0.0001) {
                angle = [0.; 3];
            } else if let Some(previous) = self.base.0.get(index)
                && previous
                    .iter()
                    .zip(angle)
                    .all(|(a, b)| (a - b).abs() < 0.0001)
            {
                angle = *previous;
            }
            self.put(index, angle);
        }
    }

    fn carry_fingers(&mut self, from: &Body, pose: &Pose, source: Side, target: Side) {
        // The two hands' palms have distinct carrying frames. Reflecting
        // the body's Euler angles alone can change a thumb's curl.
        let count = pose.0.len().saturating_sub(at::FINGERS[source as usize]);
        if count > 0 {
            self.fingers(target, &hand_from_body(from, pose, source), count);
        }
    }

    fn finish(mut self, keep: bool) -> Option<Pose> {
        if self.touched.is_empty() {
            return None;
        }
        if keep {
            let legal = limited(&self.next, self.body);
            for &joint in &self.touched {
                self.next.0[joint] = legal.0[joint];
            }
        }
        if self.pins.is_empty() || self.next == *self.base {
            return Some(self.next);
        }
        let shaped = human::shaped(self.body);
        let pins: Vec<_> = shaped
            .limbs
            .iter()
            .map(|limb| limb[2])
            .filter(|end| self.pins.contains(end))
            .collect();
        if pins.is_empty() {
            return Some(self.next);
        }

        let original = solve(self.base, self.body);
        let mut anchored = held(&self.next, self.base, self.body, &pins, keep);
        let missed = |pose: &Pose| {
            let after = solve(pose, self.body);
            pins.iter()
                .copied()
                .filter(|&pin| {
                    let (Some((p, old)), Some((q, new))) = (original.get(pin), after.get(pin))
                    else {
                        return true;
                    };
                    p.iter()
                        .zip(q)
                        .any(|(a, b)| (a - b).abs() > 0.0002 * self.body.place.scale)
                        || old
                            .iter()
                            .flatten()
                            .zip(new.iter().flatten())
                            .any(|(a, b)| (a - b).abs() > 0.002)
                })
                .collect::<Vec<_>>()
        };
        let failed = missed(&anchored);
        if failed.is_empty() {
            return Some(anchored);
        }
        // A preset can put the shoulder beyond the reach of a fixed
        // wrist. Retry without that pin's ancestors, preserving any
        // independent edits (including fingers and the opposite arm).
        for pin in failed {
            let mut index = Some(pin);
            for _ in 0..shaped.joints.len() {
                let Some(joint) = index else { break };
                if let Some(turn) = self.next.0.get_mut(joint) {
                    *turn = self.base.0.get(joint).copied().unwrap_or_default();
                }
                index = shaped.joints.get(joint)?.parent;
            }
        }
        anchored = held(&self.next, self.base, self.body, &pins, keep);
        // Grounding can couple unrelated limbs. Do not silently break
        // a pin when even the independent edits change floor contact.
        missed(&anchored).is_empty().then_some(anchored)
    }
}
