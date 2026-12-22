//! Point dragging. A wrist can lift the clavicle as it reaches. A
//! fingertip bends three links together, measured in the palm's axes.

use super::{
    Body, HAND_LIMITS, IDENTITY, Kind, Mat3, Pose, Side, aimed_at, apply, at, clamped, crossed,
    dotted, euler, hand_from_body, human, limb_of, limits, long, minus, mul, one_onto_body,
    own_space, reached, transpose,
};
use crate::figure::{add, solve};

type Point = [f32; 3];

/// Drag a part's free end to a world point. For a forearm or shin the
/// target is the wrist or ankle. The rings still turn one joint alone.
#[must_use]
pub fn dragged(pose: &Pose, body: &Body, joint: usize, target: Point, keep: bool) -> Pose {
    if !target.into_iter().all(f32::is_finite) {
        return pose.clone();
    }
    if let Some(limb) = limb_of(body, joint) {
        if body.kind == Kind::Body
            && let Some(side) = at::ARMS.iter().position(|arm| *arm == limb)
        {
            return raised(pose, body, side, target, keep);
        }
        return reached(pose, body, limb, target, keep);
    }
    if let Some((hand, tip)) = fingertip(body, joint) {
        return curled(pose, body, joint, hand, tip, target, keep);
    }
    aimed_at(pose, body, joint, target, keep)
}

fn raised(pose: &Pose, body: &Body, side: usize, target: Point, keep: bool) -> Pose {
    let arm = at::ARMS[side];
    let [upper, elbow, wrist] = arm;
    let shoulder = at::SHOULDERS[side];
    let start = solve(pose, body);
    let near = long(minus(start[elbow].0, start[upper].0));
    let far = long(minus(start[wrist].0, start[elbow].0));
    let span = (near + far).max(1e-6);
    let up = apply(&start[at::CHEST].1, [0., 1., 0.]);
    // The chest end of the clavicle stays fixed throughout the drag.
    // Differences preserve an artist's existing shrug and undo the lift
    // when the hand comes down, even across separate gestures.
    let lift = |point| {
        let height = dotted(minus(point, start[shoulder].0), up) / span;
        let t = ((height + 0.25) / 1.2).clamp(0., 1.);
        32. * t * t * (3. - 2. * t)
    };
    let change = (lift(target) - lift(start[wrist].0)) * if side == 0 { 1. } else { -1. };
    if change.abs() < 1e-4 {
        return reached(pose, body, arm, target, keep);
    }
    // Keep the wrist on its target in preference to a full shrug, e.g.
    // when a bent elbow has already met its stop.
    let mut best = None;
    for share in [1., 0.5, 0.] {
        let mut raised = pose.clone();
        if raised.0.len() <= shoulder {
            raised.0.resize(shoulder + 1, [0.; 3]);
        }
        raised.0[shoulder][2] += change * share;
        if keep {
            raised.0[shoulder] = clamped(raised.0[shoulder], &limits(body, shoulder));
        }
        let trial = reached(&raised, body, arm, target, keep);
        let miss = long(minus(solve(&trial, body)[wrist].0, target));
        if miss <= span * 0.001 {
            return trial;
        }
        if best.as_ref().is_none_or(|(error, _)| miss < *error) {
            best = Some((miss, trial));
        }
    }
    best.map_or_else(|| pose.clone(), |(_, pose)| pose)
}

fn fingertip(body: &Body, joint: usize) -> Option<(Option<Side>, usize)> {
    let (side, tip) = match body.kind {
        Kind::Hand => (None, joint),
        Kind::Body => {
            let side = [Side::Left, Side::Right].into_iter().find(|&side| {
                let first = at::FINGERS[side as usize];
                (first..first + 15).contains(&joint)
            })?;
            (Some(side), joint - at::FINGERS[side as usize] + 1)
        }
        _ => return None,
    };
    ((3..=15).contains(&tip) && tip.is_multiple_of(3)).then_some((side, tip))
}

fn curled(
    pose: &Pose,
    body: &Body,
    joint: usize,
    side: Option<Side>,
    tip: usize,
    target: Point,
    keep: bool,
) -> Pose {
    let shaped = human::shaped(body);
    let placed = human::posed(pose, &shaped, body);
    let first = joint - 2;
    let Some(parent) = shaped.joints[first].parent else {
        return pose.clone();
    };
    let palm = side.map_or(IDENTITY, |side| shaped.hands[side as usize]);
    let own = |v| {
        let mut p = apply(&transpose(&palm), v);
        if side == Some(Side::Right) {
            p[0] = -p[0];
        }
        p
    };
    let local = minus(own_space(body, target), placed[first].0);
    let goal = own(apply(&transpose(&placed[parent].1), local));
    let bones = [
        shaped.joints[first + 1].offset,
        shaped.joints[joint].offset,
        shaped.joints[joint].bone,
    ]
    .map(own);
    let span = bones.into_iter().map(long).sum::<f32>();
    if span < 1e-6 || body.place.scale <= 0. {
        return pose.clone();
    }
    let goal = goal.map(|value| value / (span * body.place.scale));
    let bones = bones.map(|bone| bone.map(|value| value / span));
    let hand = side.map(|side| hand_from_body(body, pose, side));
    let base = hand.as_ref().unwrap_or(pose);
    let previous = [tip - 2, tip - 1, tip].map(|i| base.0.get(i).copied().unwrap_or_default());
    let turns = fitted(bones, previous, tip, goal, keep);
    let mut out = pose.clone();
    if turns == previous {
        return out;
    }
    if out.0.len() <= joint {
        out.0.resize(joint + 1, [0.; 3]);
    }
    for (i, turn) in turns.into_iter().enumerate() {
        out.0[first + i] = side.map_or(turn, |side| one_onto_body(body, side, turn));
    }
    out
}

/// Endpoint and derivatives of the tip with respect to x, y and z at
/// each joint. All distances here are in lengths of this finger.
fn endpoint(bones: [Point; 3], turns: [Point; 3]) -> (Point, [Point; 9]) {
    let mut axes = [[0.; 3]; 9];
    let mut origins = [[0.; 3]; 3];
    let mut frame = IDENTITY;
    let mut point = [0.; 3];
    for (i, turn) in turns.into_iter().enumerate() {
        origins[i] = point;
        axes[i * 3 + 2] = apply(&frame, [0., 0., 1.]);
        let (s, c) = turn[2].to_radians().sin_cos();
        axes[i * 3 + 1] = apply(&frame, [-s, c, 0.]);
        frame = mul(&frame, &euler(turn));
        axes[i * 3] = apply(&frame, [1., 0., 0.]);
        point = add(point, apply(&frame, bones[i]));
    }
    (
        point,
        std::array::from_fn(|k| crossed(axes[k], minus(point, origins[k / 3]))),
    )
}

/// Solve the damped least squares system in endpoint space. The diagonal
/// term keeps nearly straight fingers from flipping on a small drag.
fn step(columns: &[Point; 9], error: Point) -> Point {
    let mut a: Mat3 = IDENTITY.map(|row| row.map(|n| n * 0.0025));
    for &column in columns {
        for (i, row) in a.iter_mut().enumerate() {
            for (j, value) in row.iter_mut().enumerate() {
                *value += column[i] * column[j];
            }
        }
    }
    let inverse = [
        crossed(a[1], a[2]),
        crossed(a[2], a[0]),
        crossed(a[0], a[1]),
    ];
    let determinant = dotted(a[0], inverse[0]);
    inverse.map(|row| dotted(row, error) / determinant)
}

fn fitted(
    bones: [Point; 3],
    previous: [Point; 3],
    tip: usize,
    goal: Point,
    keep: bool,
) -> [Point; 3] {
    let mut turns = previous;
    let mut best = turns;
    let mut miss = long(minus(goal, endpoint(bones, turns).0));
    if miss < 1e-5 {
        return previous;
    }
    // At full extension a pull straight towards the palm has zero
    // first derivative. Start the bend on the palm side of the hinge.
    if tip != 15 && turns[1][0].abs() < 3. && long(goal) < 0.999 {
        turns[1][0] = 8.;
        turns[2][0] = 5.;
    }
    let stops = [tip - 2, tip - 1, tip].map(|i| HAND_LIMITS[i]);
    for _ in 0..24 {
        let (point, mut columns) = endpoint(bones, turns);
        let error = minus(goal, point);
        for (k, column) in columns.iter_mut().enumerate() {
            // Sideways movement belongs at the knuckle. Preserve the
            // finger's roll. A thumb has its own multi-axis saddle.
            if tip != 15 && k != 2 && !k.is_multiple_of(3) {
                *column = [0.; 3];
            }
        }
        let correction = step(&columns, error);
        let angles = columns.map(|column| dotted(column, correction).to_degrees());
        let scale = 18. / angles.into_iter().map(f32::abs).fold(18., f32::max);
        for (k, angle) in turns.iter_mut().flatten().enumerate() {
            *angle += angles[k] * scale;
            if keep {
                let [lo, hi] = stops[k / 3][k % 3];
                *angle = (*angle).clamp(lo, hi);
            }
        }
        let distance = long(minus(goal, endpoint(bones, turns).0));
        if distance < miss {
            best = turns;
            miss = distance;
            if miss < 0.0001 {
                break;
            }
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::figure::{bones, hand_onto_body};
    use crate::three::Placement;

    fn placed(kind: Kind, side: Side) -> Body {
        Body {
            kind,
            side,
            ground: false,
            place: Placement {
                position: [-0.3, 1.1, 0.5],
                turn: [31., -27., 18.],
                scale: 1.7,
            },
            ..Body::default()
        }
    }

    #[test]
    fn raising_the_wrist_lifts_one_shoulder_and_lowering_it_releases_the_lift() {
        let body = placed(Kind::Body, Side::Left);
        let mut pose = Pose::rest();
        pose.0[at::CHEST] = [10., 12., -14.];
        let before = solve(&pose, &body);
        let frame = before[at::CHEST].1;
        for (side, sign) in [1., -1.].into_iter().enumerate() {
            let [upper, elbow, wrist] = at::ARMS[side];
            let shoulder = at::SHOULDERS[side];
            let length = |a: usize, b: usize| long(minus(before[b].0, before[a].0));
            let span = length(upper, elbow) + length(elbow, wrist);
            let target = add(
                before[upper].0,
                apply(&frame, [0.15 * sign * span, 0.68 * span, 0.34 * span]),
            );
            let up = dragged(&pose, &body, wrist, target, true);
            let after = solve(&up, &body);
            let rise = dotted(
                minus(after[upper].0, before[upper].0),
                apply(&frame, [0., 1., 0.]),
            );
            assert!(rise > span * 0.035, "rise {rise}, span {span}");
            assert!((10.0..=40.0).contains(&(up.0[shoulder][2] * sign)));
            assert!(long(minus(after[wrist].0, target)) < span * 0.001);
            for (i, turn) in up.0.iter().enumerate() {
                if ![shoulder, upper, elbow].contains(&i) {
                    assert_eq!(*turn, pose.0[i]);
                }
            }
            let down = dragged(&up, &body, wrist, before[wrist].0, true);
            assert!(down.0[shoulder][2].abs() < 0.1);
            assert!(long(minus(solve(&down, &body)[wrist].0, before[wrist].0)) < span * 0.002);
        }
    }

    #[test]
    fn fingertip_drags_follow_world_targets_without_stealing_other_digits() {
        for side in [Side::Left, Side::Right] {
            for kind in [Kind::Hand, Kind::Body] {
                let body = placed(kind, side);
                let mut start = Pose(vec![[0.; 3]; body.joints().len()]);
                let wrist = if kind == Kind::Hand {
                    0
                } else {
                    at::ARMS[side as usize][2]
                };
                start.0[wrist] = [21., 7., -12.];
                for tip in [3, 6, 9, 12, 15] {
                    let mut goal = Pose(vec![[0.; 3]; 16]);
                    let angles = if tip == 15 {
                        [[15., 12., -12.], [24., -3., 8.], [8., -5., 6.]]
                    } else {
                        [[38., 0., 12.], [64., 0., 0.], [38., 0., 0.]]
                    };
                    goal.0[tip - 2..=tip].copy_from_slice(&angles);
                    let mut wanted = start.clone();
                    let joint = if kind == Kind::Hand {
                        wanted.0[tip - 2..=tip].copy_from_slice(&angles);
                        tip
                    } else {
                        hand_onto_body(&body, &mut wanted, side, &goal);
                        at::FINGERS[side as usize] + tip - 1
                    };
                    let target = bones(&wanted, &body)[joint].1;
                    let bent = dragged(&start, &body, joint, target, true);
                    let now = bones(&bent, &body)[joint].1;
                    let miss = long(minus(now, target)) / body.place.scale;
                    assert!(miss < 0.001, "{kind:?} {side:?} {joint}: {miss}");
                    for (index, angles) in bent.0.iter().enumerate() {
                        if !(joint - 2..=joint).contains(&index) {
                            assert_eq!(*angles, start.0[index]);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn a_straight_finger_can_start_curling_and_stops_before_overbending() {
        let body = Body {
            kind: Kind::Hand,
            ..Body::default()
        };
        let pose = Pose(vec![[0.; 3]; 16]);
        let chain = bones(&pose, &body);
        let root = chain[1].0;
        let tip = chain[3].1;
        assert_eq!(dragged(&pose, &body, 3, tip, true), pose);
        assert_eq!(dragged(&pose, &body, 3, [f32::NAN; 3], true), pose);
        let bent = dragged(&pose, &body, 3, root, true);
        assert!(bent.0[2][0] > 20.);
        assert!(long(minus(bones(&bent, &body)[3].1, root)) < 0.65 * long(minus(tip, root)));
        for (joint, turn) in bent.0.iter().enumerate().take(4).skip(1) {
            assert_eq!(*turn, clamped(*turn, &HAND_LIMITS[joint]));
        }
    }

    #[test]
    fn both_ends_of_a_right_thumb_mirror_the_left_even_when_bent() {
        let left = Body {
            kind: Kind::Hand,
            ..Body::default()
        };
        let right = Body {
            side: Side::Right,
            ..left
        };
        let pose = left.preset(2);
        let a = bones(&pose, &left);
        let b = bones(&pose, &right);
        for (left, right) in a[13..=15].iter().zip(&b[13..=15]) {
            for ([x, y, z], other) in [(left.0, right.0), (left.1, right.1)] {
                assert!(long(minus([-x, y, z], other)) < 1e-6);
            }
        }
    }
}
