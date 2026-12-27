//! Two-bone posing. Use a joint's actual attachment offsets, including
//! the small bend in a shaped leg, and never change a bone's length.
//! Positions supplied by the editor are in world space. The working
//! frame for a limb is its upper joint's parent.

use super::{
    Body, Kind, Limits, Mat3, Pose, about, apply, at, clamped, crossed, dotted, euler, human,
    limits, long, minus, mul, transpose, unit,
};
use crate::figure::{IDENTITY, add, solve};

type Point = [f32; 3];

fn scaled(p: Point, amount: f32) -> Point {
    p.map(|v| v * amount)
}

fn finite(p: Point) -> bool {
    p.into_iter().all(f32::is_finite)
}

fn turn(pose: &Pose, joint: usize) -> Point {
    pose.0.get(joint).copied().unwrap_or_default()
}

fn around(value: f32, reference: f32) -> f32 {
    reference + (value - reference + 180.0).rem_euclid(360.0) - 180.0
}

/// The same orientation can have two very different sets of XYZ angles.
/// Use an equivalent triplet inside the limits before clipping any angle.
/// At a pitch pole, X and Z describe a single rotation. Retain the
/// previous roll there instead of taking atan2(0, 0) twice.
fn fit(frame: &Mat3, reference: Point, stops: Option<Limits>) -> (Point, bool) {
    let cos_y = frame[0][0].hypot(frame[1][0]);
    let y = (-frame[2][0]).atan2(cos_y).to_degrees();
    let z = if cos_y < 1e-5 {
        reference[2]
    } else {
        frame[1][0].atan2(frame[0][0]).to_degrees()
    };
    let x = if cos_y < 1e-5 {
        (-frame[1][2]).atan2(frame[1][1]).to_degrees() + y.signum() * z
    } else {
        frame[2][1].atan2(frame[2][2]).to_degrees()
    };
    let candidate = |angles: Point| {
        let near = [0, 1, 2].map(|i| around(angles[i], reference[i]));
        let legal = stops.map_or(near, |range| clamped(near, &range));
        let error = [0, 1, 2].map(|i| around(legal[i], near[i]) - near[i]);
        let delta = minus(legal, reference);
        (legal, dotted(error, error), dotted(delta, delta))
    };
    let mut best = candidate([x, y, z]);
    let mut consider = |angles| {
        let trial = candidate(angles);
        if trial.1 < best.1 - 1e-6 || ((trial.1 - best.1).abs() < 1e-6 && trial.2 < best.2) {
            best = trial;
        }
    };
    consider([x + 180., 180. - y, z + 180.]);
    if cos_y < 1e-5
        && let Some(range) = stops
    {
        for edge in range[2] {
            consider([x + y.signum() * (edge - z), y, edge]);
        }
    }
    (best.0, best.1 < 1e-6)
}

/// Rotate two rays onto one another. atan2 retains tiny angles around
/// full extension, where acos rounds the dot product to exactly 1.
/// At the antipode turn about the bend axis rather than a camera axis.
fn align(from: Point, to: Point, hinge: Point) -> Mat3 {
    let (Some(from), Some(to)) = (unit(from), unit(to)) else {
        return IDENTITY;
    };
    let cross = crossed(from, to);
    let cos = dotted(from, to);
    if long(cross) > 1e-6 {
        about(cross, long(cross).atan2(cos).to_degrees())
    } else if cos < 0.0 {
        about(perpendicular(from, hinge), 180.)
    } else {
        IDENTITY
    }
}

fn perpendicular(ray: Point, preferred: Point) -> Point {
    let across = minus(preferred, scaled(ray, dotted(ray, preferred)));
    unit(across).unwrap_or_else(|| {
        let other = if ray[0].abs() < 0.8 {
            [1., 0., 0.]
        } else {
            [0., 1., 0.]
        };
        crossed(ray, other)
    })
}

#[derive(Clone, Copy)]
struct Limb {
    joints: [usize; 3],
    first: Point,
    second: Point,
    parent: Mat3,
    top: Point,
}

impl Limb {
    fn new(
        body: &Body,
        shaped: &human::Shaped,
        pose: &Pose,
        placed: &[(Point, Mat3)],
        joints: [usize; 3],
    ) -> Option<Self> {
        let [upper, lower, end] = joints;
        let root = shaped.joints.get(upper)?;
        // Imported offsets already include the bind transforms. While a
        // helper has no local turn it simply adds its offset in the same
        // frame. Only a declared limb may skip joints. Never write a
        // helper's turn or assume an independently posed helper is rigid.
        let segment = |from: usize, mut to: usize| {
            let mut offset = [0.; 3];
            for _ in 0..shaped.joints.len() {
                let joint = shaped.joints.get(to)?;
                offset = add(offset, joint.offset);
                to = joint.parent?;
                if to == from {
                    return Some(scaled(offset, body.place.scale));
                }
                if body.kind != Kind::Imported
                    || !shaped.limbs.contains(&joints)
                    || turn(pose, to) != [0.; 3]
                {
                    return None;
                }
            }
            None
        };
        let first = segment(upper, lower)?;
        let second = segment(lower, end)?;
        if !finite(first) || !finite(second) || long(first) < 1e-6 || long(second) < 1e-6 {
            return None;
        }
        let parent = match root.parent {
            Some(joint) => placed.get(joint)?.1,
            None => body.place.matrix(),
        };
        Some(Self {
            joints,
            first,
            second,
            parent,
            top: placed.get(upper)?.0,
        })
    }

    fn ray(&self, lower: Point) -> Point {
        add(self.first, apply(&euler(lower), self.second))
    }

    /// A built-in elbow or knee turns about its local X. Factoring
    /// out the existing twist makes the squared reach a constant plus
    /// B cos(x) + C sin(x). This holds even for a leg whose knee and
    /// ankle are not exactly below the hip at rest.
    fn fold(&self, body: &Body, previous: Point, distance: f32, keep: bool) -> Point {
        let joint = self.joints[1];
        let stops = limits(body, joint);
        if body.kind != Kind::Body {
            return self.imported_fold(previous, distance, keep.then_some(stops));
        }
        let mut lower = if keep {
            clamped(previous, &stops)
        } else {
            previous
        };
        let upper = apply(&transpose(&euler([0., lower[1], lower[2]])), self.first);
        let fore = self.second;
        let b = upper[1] * fore[1] + upper[2] * fore[2];
        let c = upper[2] * fore[1] - upper[1] * fore[2];
        let radius = b.hypot(c);
        if radius <= f32::EPSILON * long(upper) * long(fore) {
            return lower;
        }
        let constant = dotted(upper, upper) + dotted(fore, fore) + 2. * upper[0] * fore[0];
        let cos = ((distance * distance - constant) / (2. * radius)).clamp(-1., 1.);
        let bend = cos.acos().to_degrees();
        let straight = c.atan2(b).to_degrees();
        let mut way = if stops[0][0] < 0. { -1. } else { 1. };
        // An unrestricted, deliberately reversed bend retains its side.
        // Do not let tiny rest offsets decide which way a knee folds.
        if !keep && lower[0] * way < -0.5 {
            way = -way;
        }
        let target = straight + way * bend;
        lower[0] = if keep {
            target.clamp(stops[0][0], stops[0][1])
        } else {
            around(target, previous[0])
        };
        lower
    }

    /// An imported rig may have bones on any axis. Keep its current
    /// plane, with a perpendicular fallback for perfectly straight rigs.
    fn imported_fold(&self, previous: Point, distance: f32, stops: Option<Limits>) -> Point {
        let frame = euler(previous);
        let l1 = long(self.first);
        let l2 = long(self.second);
        let a = scaled(self.first, l1.recip());
        let b = scaled(apply(&frame, self.second), l2.recip());
        let cross = crossed(a, b);
        let now = long(cross).atan2(dotted(a, b));
        let want = ((distance * distance - l1 * l1 - l2 * l2) / (2. * l1 * l2))
            .clamp(-1., 1.)
            .acos();
        let hinge = unit(cross).unwrap_or_else(|| perpendicular(a, apply(&frame, [1., 0., 0.])));
        let change = about(hinge, (want - now).to_degrees());
        fit(&mul(&change, &frame), previous, stops).0
    }

    /// Restore a pinned hand or foot in world space without touching
    /// its fingers, toes or any other joints.
    fn face(&self, out: &mut Pose, body: &Body, frame: Mat3, keep: bool) {
        let [upper, lower, end] = self.joints;
        let above = mul(
            &mul(&self.parent, &euler(out.0[upper])),
            &euler(out.0[lower]),
        );
        let wanted = mul(&transpose(&above), &frame);
        let previous = out.0[end];
        let next = fit(&wanted, previous, keep.then(|| limits(body, end))).0;
        if long(minus(previous, next)) > 1e-4 {
            out.0[end] = next;
        }
    }

    fn reach(&self, out: &mut Pose, body: &Body, to: Point, keep: bool) {
        let [upper, lower, _] = self.joints;
        let goal = apply(&transpose(&self.parent), to);
        let prior = euler(out.0[upper]);
        let was = apply(&prior, self.ray(out.0[lower]));
        if long(minus(goal, was)) <= 1e-6 * (long(self.first) + long(self.second)) {
            return;
        }
        let bend = self.fold(body, out.0[lower], long(goal), keep);
        let ray = self.ray(bend);
        let hinge = apply(&prior, [1., 0., 0.]);
        // Transport the previous bend plane along the old reach first.
        // A target exactly at the shoulder still has a useful last ray.
        let folded = apply(&prior, ray);
        let reference = if unit(was).is_some() { was } else { folded };
        let straighten = align(folded, reference, hinge);
        let aim = align(reference, goal, hinge);
        let desired = mul(&aim, &mul(&straighten, &prior));
        let stops = keep.then(|| limits(body, upper));
        let new_upper = aim_with_stops(&desired, out.0[upper], stops, ray);
        if finite(new_upper) && finite(bend) {
            out.0[upper] = new_upper;
            out.0[lower] = bend;
        }
    }
}

/// At a shoulder stop, try the remaining degree of freedom around
/// the shoulder-to-wrist ray before giving up the target. The common
/// unconstrained case requires one matrix decomposition and no search.
fn aim_with_stops(desired: &Mat3, previous: Point, stops: Option<Limits>, ray: Point) -> Point {
    let (mut best, exact) = fit(desired, previous, stops);
    let target = apply(desired, ray);
    let Some(axis) = unit(target) else {
        return best;
    };
    if exact || stops.is_none() {
        return best;
    }
    let error = |turn| long(minus(apply(&euler(turn), ray), target));
    let mut distance = error(best);
    let trial = |angle| fit(&mul(&about(axis, angle), desired), previous, stops);
    // The two signs are considered together to avoid biasing the
    // figure's left or right side. Refine a boundary to < 0.03 degrees.
    for step in 1..=36 {
        let mut found = None;
        for sign in [-1., 1.] {
            let angle = step as f32 * 5.;
            let (mut turn, inside) = trial(angle * sign);
            if inside {
                let (mut lo, mut hi) = (angle - 5., angle);
                for _ in 0..8 {
                    let mid = (lo + hi) * 0.5;
                    let (closer, legal) = trial(mid * sign);
                    if legal {
                        hi = mid;
                        turn = closer;
                    } else {
                        lo = mid;
                    }
                }
                if found.is_none_or(|(angle, _)| hi < angle) {
                    found = Some((hi, turn));
                }
            } else {
                let miss = error(turn);
                if miss < distance {
                    distance = miss;
                    best = turn;
                }
            }
        }
        if let Some((_, turn)) = found {
            return turn;
        }
    }
    best
}

/// Bend the arm or leg so the wrist or ankle reaches a world-space
/// target. Only the two carrying joints change, even with limits on.
/// A target beyond extension or flexion stops at the available reach.
#[must_use]
pub fn reached(pose: &Pose, body: &Body, limb: [usize; 3], target: Point, keep: bool) -> Pose {
    let mut out = pose.clone();
    if !finite(target) {
        return out;
    }
    let shaped = human::shaped(body);
    let placed = solve(pose, body);
    let Some(chain) = Limb::new(body, &shaped, pose, &placed, limb) else {
        return out;
    };
    extend(&mut out, limb);
    chain.reach(&mut out, body, minus(target, chain.top), keep);
    out
}

fn extend(out: &mut Pose, [upper, lower, end]: [usize; 3]) {
    let count = upper.max(lower).max(end) + 1;
    if out.0.len() < count {
        out.0.resize(count, [0.; 3]);
    }
}

/// Swivel an elbow or knee about the shoulder-to-wrist or hip-to-ankle
/// line. Pass a limb from [`super::limb_of`] and a right-handed angle
/// in degrees relative to the gesture's starting pose. The wrist or
/// ankle stays in place. Its orientation is counter-rotated as far as
/// limits permit. A straight limb remembers the next bend's direction
/// through its upper joint's twist, with no extra stored pose state.
#[must_use]
pub fn swiveled(pose: &Pose, body: &Body, limb: [usize; 3], by: f32, keep: bool) -> Pose {
    let mut out = pose.clone();
    let angle = by % 360.;
    if !angle.is_finite() || angle.abs() <= 1e-5 {
        return out;
    }
    let shaped = human::shaped(body);
    if !shaped.limbs.contains(&limb) {
        return out;
    }
    let placed = solve(pose, body);
    let Some(chain) = Limb::new(body, &shaped, pose, &placed, limb) else {
        return out;
    };
    let [upper, lower, end] = limb;
    let Some(axis) = unit(chain.ray(turn(pose, lower))) else {
        return out;
    };
    let previous = turn(pose, upper);
    let start = euler(previous);
    let stops = keep.then(|| limits(body, upper));
    let planted = keep && body.ground && body.kind == Kind::Body && at::LEGS.contains(&limb);
    let candidate = |degrees| {
        let (trial, legal) = fit(&mul(&start, &about(axis, degrees)), previous, stops);
        if planted && legal {
            // When the foot sets the floor height, clipping the ankle
            // alone would lift the entire figure. Stop at the last
            // swivel that still admits the original sole orientation.
            let above = mul(
                &mul(&chain.parent, &euler(trial)),
                &euler(turn(pose, lower)),
            );
            let ankle = mul(&transpose(&above), &placed[end].1);
            return (
                trial,
                fit(&ankle, turn(pose, end), Some(limits(body, end))).1,
            );
        }
        (trial, legal)
    };
    // Find the first stop along a long drag. Clamping individual Euler
    // angles would instead dislodge the hand or foot.
    let steps = if keep {
        (angle.abs() / 10.).ceil() as usize
    } else {
        1
    };
    let (mut best, mut amount) = (previous, 0.);
    for step in 1..=steps {
        let mut ask = angle * step as f32 / steps as f32;
        let (trial, legal) = candidate(ask);
        if legal {
            best = trial;
            amount = ask;
            continue;
        }
        for _ in 0..12 {
            let mid = (amount + ask) * 0.5;
            let (trial, legal) = candidate(mid);
            if legal {
                best = trial;
                amount = mid;
            } else {
                ask = mid;
            }
        }
        break;
    }
    if !finite(best) || amount.abs() < 1e-5 {
        return out;
    }
    extend(&mut out, limb);
    out.0[upper] = best;
    chain.face(&mut out, body, placed[end].1, keep);
    out
}

/// Restore the world positions and orientations of pinned hands and
/// feet after posing another joint. A pin can appear more than once.
#[must_use]
pub fn held(pose: &Pose, before: &Pose, body: &Body, pins: &[usize], keep: bool) -> Pose {
    let mut out = pose.clone();
    if pins.is_empty() || pose == before {
        return out;
    }
    let shaped = human::shaped(body);
    let was = solve(before, body);
    let placed = solve(pose, body);
    for &limb in &shaped.limbs {
        let end = limb[2];
        if pins.contains(&end)
            && let Some(chain) = Limb::new(body, &shaped, pose, &placed, limb)
        {
            extend(&mut out, limb);
            chain.reach(&mut out, body, minus(was[end].0, chain.top), keep);
            chain.face(&mut out, body, was[end].1, keep);
        }
    }
    out
}

#[derive(Clone, Copy)]
struct Hold {
    limb: Limb,
    pinned: bool,
    foot: bool,
    radius: f32,
}

/// Move the pelvis, keeping explicit pins at their original world points.
/// In ground mode unpinned feet can travel along the floor. A sideways
/// shift on straight legs lowers the pelvis just enough for the planted
/// foot to remain reachable. If a requested move would break contact or
/// go beyond a joint stop, stop the drag at the last reachable pose.
#[must_use]
pub fn moved(pose: &Pose, body: &Body, shift: Point, pins: &[usize], keep: bool) -> (Pose, Point) {
    let stood = body.place.position;
    let grounded = body.ground && body.kind == Kind::Body;
    if !finite(shift) || shift == [0.; 3] {
        return (pose.clone(), stood);
    }
    if !grounded && pins.is_empty() {
        return (pose.clone(), add(stood, shift));
    }
    let shaped = human::shaped(body);
    let before = solve(pose, body);
    let mut holds = Vec::new();
    for &joints in &shaped.limbs {
        let foot = body.kind == Kind::Body && at::LEGS.contains(&joints);
        let pinned = pins.contains(&joints[2]);
        if !(pinned || grounded && foot) {
            continue;
        }
        let Some(limb) = Limb::new(body, &shaped, pose, &before, joints) else {
            // Moving the root without compensating this chain would
            // silently release an explicit hand or foot pin.
            if pinned {
                return (pose.clone(), stood);
            }
            continue;
        };
        let reach = long(limb.first) + long(limb.second);
        let straight = limb.fold(body, turn(pose, joints[1]), 2. * reach, keep);
        let radius = long(limb.ray(straight)).max(long(minus(before[joints[2]].0, limb.top)));
        holds.push(Hold {
            limb,
            foot,
            pinned,
            radius,
        });
    }
    if holds.is_empty() {
        return (pose.clone(), add(stood, shift));
    }
    let up = apply(&body.place.matrix(), [0., 1., 0.]);
    let height = dotted(shift, up);
    let across = minus(shift, scaled(up, height));
    let tolerance = body.place.scale * 0.0003 + 1e-6;
    let attempt = |portion: f32| -> Option<(Pose, Point)> {
        let travel = scaled(across, portion);
        let target = |hold: &Hold| {
            let end = before[hold.limb.joints[2]].0;
            if hold.pinned { end } else { add(end, travel) }
        };
        // For each grip the pelvis must lie inside a sphere. Intersect
        // those spheres along the vertical line at the requested XZ.
        let mut low = f32::NEG_INFINITY;
        let mut high = f32::INFINITY;
        for hold in &holds {
            let ray = minus(minus(target(hold), hold.limb.top), travel);
            let center = dotted(ray, up);
            let flat = minus(ray, scaled(up, center));
            let remaining = hold.radius * hold.radius - dotted(flat, flat);
            if remaining < 0. {
                return None;
            }
            let room = remaining.sqrt();
            low = low.max(center - room);
            high = high.min(center + room);
        }
        if low > high {
            return None;
        }
        let vertical = (height * portion).clamp(low, high);
        let displacement = add(travel, scaled(up, vertical));
        let position = add(stood, if grounded { travel } else { displacement });
        let mut out = pose.clone();
        for hold in &holds {
            let chain = hold.limb;
            extend(&mut out, chain.joints);
            let ray = minus(minus(target(hold), chain.top), displacement);
            chain.reach(&mut out, body, ray, keep);
            chain.face(&mut out, body, before[chain.joints[2]].1, keep);
        }
        let mut placed = *body;
        placed.place.position = position;
        let after = solve(&out, &placed);
        for hold in &holds {
            let end = hold.limb.joints[2];
            if long(minus(after[end].0, target(hold))) > tolerance {
                return None;
            }
            if hold.foot && grounded {
                // Keep the sole level too. A nearly stationary ankle
                // can otherwise hide a heel visibly rolling off a floor.
                let sole = |m: &Mat3| apply(m, [0., 1., 0.]);
                if long(minus(sole(&before[end].1), sole(&after[end].1))) > 0.01 {
                    return None;
                }
            }
        }
        Some((out, position))
    };
    if let Some(found) = attempt(1.) {
        return found;
    }
    // A fixed bound also covers the nonlinear limits and the actual
    // ground height (which may be set by another part of the figure).
    let (mut lo, mut hi) = (0., 1.);
    let mut best = (pose.clone(), stood);
    for _ in 0..12 {
        let mid = (lo + hi) * 0.5;
        if let Some(found) = attempt(mid) {
            best = found;
            lo = mid;
        } else {
            hi = mid;
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changing_euler_branch_at_the_shoulder_does_not_change_the_rotation() {
        let stops = limits(&Body::default(), 5);
        for rotation in [
            [-163., 96., 154.],
            [-92., 90., 35.],
            [-78., -90., 44.],
            [-184., 50., 183.],
        ] {
            let frame = euler(rotation);
            let (turn, exact) = fit(&frame, [-112., 70., 50.], Some(stops));
            assert!(exact, "{rotation:?} became {turn:?}");
            for (a, b) in frame.into_iter().zip(euler(turn)) {
                assert!(long(minus(a, b)) < 1e-5);
            }
        }
    }

    #[test]
    fn an_imported_arm_along_local_x_can_bend_without_a_named_hinge() {
        let body = Body {
            kind: Kind::Imported,
            ground: false,
            ..Body::default()
        };
        let limb = Limb {
            joints: [0, 1, 2],
            first: [0.4, 0., 0.],
            second: [0.3, 0., 0.],
            parent: IDENTITY,
            top: [0.; 3],
        };
        let mut pose = Pose(vec![[0.; 3]; 3]);
        for target in [
            [0.4, 0.3, 0.1],
            [0.7, 0., 0.],
            [-0.5, 0., 0.],
            [0.11, 0., 0.],
        ] {
            limb.reach(&mut pose, &body, target, false);
            let actual = apply(&euler(pose.0[0]), limb.ray(pose.0[1]));
            assert!(
                long(minus(actual, target)) < 1e-5,
                "{actual:?} vs {target:?}"
            );
        }
    }

    #[test]
    fn keeping_the_target_beats_clipping_a_shoulder_into_a_different_direction() {
        let limits = limits(&Body::default(), 5);
        // A pure twist around a straight arm lies outside the allowed
        // shoulder turn. An equivalent reach exists with less twist.
        let ray = [0., -0.6, 0.];
        let desired = mul(&euler([12., 0., 30.]), &about(ray, 126.));
        let result = aim_with_stops(&desired, [0.; 3], Some(limits), ray);
        let miss = minus(apply(&desired, ray), apply(&euler(result), ray));
        assert!(long(miss) < 0.00003, "{result:?} missed by {miss:?}");
        assert_eq!(clamped(result, &limits), result);
    }
}
