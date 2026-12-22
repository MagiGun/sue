//! Transfer body poses to declared VRM joints in the imported model's
//! own coordinate system. The result contains local turns only, never
//! a replacement mesh, translation, bone length or scale.

use super::{Body, Changes, JOINTS, Pose, PosePart, at, human, region};
use crate::figure::{IDENTITY, Mat3, apply, between, mul, transpose, unit};
use crate::model3d::Humanoid;

pub(super) fn transfer(
    edit: &mut Changes<'_>,
    source: &Pose,
    from: &Body,
    part: PosePart,
    map: &Humanoid,
) -> Option<()> {
    let avatar = crate::model3d::rig(edit.body.rig)?;
    let body = human::shaped(from);
    let posed = human::solved(source, &body, 1.);
    let axes = map.basis;
    let point = |slot: usize| Some(avatar.bind.get(map.joints[slot]?)?.1);
    let orient = |a: usize, b: usize, inherited: &Mat3| -> Option<Mat3> {
        let (start, end) = (point(a)?, point(b)?);
        let ray = [0, 1, 2].map(|i| end[i] - start[i]);
        let bind = unit(apply(inherited, ray))?;
        let desired = unit(apply(&axes, body.joints.get(b)?.offset))?;
        Some(mul(&between(bind, desired), inherited))
    };
    // A VRM commonly has its arms out horizontally. Sue's neutral arms
    // hang down. Carry the upper segment's adjustment through the elbow
    // before adjusting the forearm, retaining twist about the limb.
    let mut rest = [IDENTITY; JOINTS.len()];
    for [up, low, end] in at::ARMS.into_iter().chain(at::LEGS) {
        rest[up] = orient(up, low, &IDENTITY)?;
        rest[low] = orient(low, end, &rest[up])?;
    }
    for (i, toe) in [19, 20].into_iter().enumerate() {
        let [_, fore, hand] = at::ARMS[i];
        rest[hand] = rest[fore];
        let [_, _, foot] = at::LEGS[i];
        if map.joints[toe].is_some() {
            rest[foot] = orient(foot, toe, &IDENTITY).unwrap_or(IDENTITY);
            rest[toe] = rest[foot];
        }
    }
    let back = transpose(&axes);
    let model = |slot: usize| {
        let turned = mul(&mul(&axes, &posed[slot].1), &back);
        mul(&turned, &rest[slot])
    };
    // Subtract the nearest *declared* parent frame, even when applying
    // only one arm. This folds an omitted shoulder or neck into its child
    // while preserving the target's own torso and placement.
    for (slot, &joint) in map.joints.iter().enumerate() {
        let Some(joint) = joint else { continue };
        if slot >= source.0.len() || !part.includes(region(slot)) {
            continue;
        }
        let parent = map.parents[slot].map_or(IDENTITY, model);
        let local = mul(&transpose(&parent), &model(slot));
        edit.put(joint, angles(&local));
    }
    Some(())
}

/// A vertical pitch leaves X and Z coupled. Pick the equivalent turn
/// with zero Z instead of amplifying noise in the two vanishing columns.
fn angles(m: &Mat3) -> [f32; 3] {
    let cos = m[0][0].hypot(m[1][0]);
    let y = (-m[2][0]).atan2(cos);
    let (x, z) = if cos < 1e-5 {
        ((-m[1][2]).atan2(m[1][1]), 0.)
    } else {
        (m[2][1].atan2(m[2][2]), m[1][0].atan2(m[0][0]))
    };
    [x, y, z].map(|v| if v.abs() < 1e-6 { 0. } else { v.to_degrees() })
}
