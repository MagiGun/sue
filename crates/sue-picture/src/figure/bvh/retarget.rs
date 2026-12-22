//! BVH stores a hierarchy of offsets and intrinsic turns, without an
//! explicit rest orientation per bone. Keep the source's twist, but turn
//! Sue's hanging limbs onto the source's rest rays. A child's local turn
//! then accounts for both its own and its parent's rest orientation.

use super::names::{self, PARTS, Slots};
use super::{Body, Channel, Error, Joint, Mat3, Point, Pose};
use crate::figure::human::{self, at};
use crate::figure::{IDENTITY, JOINTS, add, apply, between, euler, limits, mul, transpose, unit};

const DOWN: Point = [0.0, -1.0, 0.0];

fn minus(a: Point, b: Point) -> Point {
    [0, 1, 2].map(|i| a[i] - b[i])
}

fn length(p: Point) -> f32 {
    p[0].hypot(p[1]).hypot(p[2])
}

fn cross([x, y, z]: Point, [a, b, c]: Point) -> Point {
    [y * c - z * b, z * a - x * c, x * b - y * a]
}

/// Choose an axis only when the named joints clearly identify it. A bent
/// spine or sloping shoulders must not introduce a permanent root tilt.
fn cardinal(v: Point) -> Option<Point> {
    let v = unit(v)?;
    let i = v.iter().position(|x| x.abs() > 0.85)?;
    let mut axis = [0.0; 3];
    axis[i] = v[i].signum();
    Some(axis)
}

/// Most files use Y up and anatomical left along X. If the rest offsets
/// establish other axes, change basis with a proper rotation (no mirror).
fn basis(slots: &Slots, rest: &[Point]) -> Mat3 {
    let ray = |to: usize, from: usize| cardinal(minus(rest[slots[to]?], rest[slots[from]?]));
    let y = [at::HEAD, at::NECK, at::CHEST, at::SPINE]
        .into_iter()
        .find_map(|upper| ray(upper, at::HIPS))
        .unwrap_or(IDENTITY[1]);
    let x = [[11, 14], [5, 8], at::SHOULDERS]
        .into_iter()
        .find_map(|[left, right]| ray(left, right))
        .filter(|x| length(cross(*x, y)) > 0.5)
        .unwrap_or(if y[0] == 0.0 {
            IDENTITY[0]
        } else {
            IDENTITY[1]
        });
    [x, y, cross(x, y)]
}

#[derive(Clone, Copy)]
struct Frame {
    pos: Point,
    axes: Mat3,
}

impl Joint {
    /// Multiply each channel on the right, in file order. For instance
    /// Zrotation Xrotation Yrotation gives Rz * Rx * Ry. A translation
    /// after a turn is in the axes established up to that point.
    fn local(&self, values: &[f32]) -> Frame {
        let mut axes = IDENTITY;
        let mut pos = [0.0; 3];
        for (&channel, &v) in self.channels.iter().zip(&values[self.first..]) {
            if v == 0.0 {
                continue;
            }
            match channel {
                Channel::Position(axis) => {
                    for i in 0..3 {
                        pos[i] += axes[i][axis] * v;
                    }
                }
                Channel::Rotation(axis) => {
                    let (sin, cos) = v.to_radians().sin_cos();
                    let (i, j) = ((axis + 1) % 3, (axis + 2) % 3);
                    for row in &mut axes {
                        (row[i], row[j]) =
                            (row[i] * cos + row[j] * sin, row[j] * cos - row[i] * sin);
                    }
                }
            }
        }
        Frame { pos, axes }
    }
}

/// Work relative to the root. Adding a large absolute travel distance
/// to every joint would cost precision in a forearm or a short foot.
fn solve(joints: &[Joint], values: &[f32], basis: Mat3) -> Vec<Frame> {
    let mut world: Vec<Frame> = Vec::with_capacity(joints.len());
    for joint in joints {
        let local = joint.local(values);
        let frame = match joint.parent {
            Some(parent) => {
                let up = world[parent];
                Frame {
                    pos: add(up.pos, apply(&up.axes, add(joint.offset, local.pos))),
                    axes: mul(&up.axes, &local.axes),
                }
            }
            None => Frame {
                pos: [0.0; 3],
                axes: mul(&basis, &local.axes),
            },
        };
        world.push(frame);
    }
    world
}

pub(super) struct Binding {
    slots: Slots,
    basis: Mat3,
    /// Source leg length and the corresponding Sue thigh/knee/foot.
    leg: Option<(f32, [usize; 3])>,
}

impl Binding {
    pub(super) fn new(joints: &[Joint]) -> Result<Self, Error> {
        let slots = names::slots(joints)?;
        let mut rest = Vec::with_capacity(joints.len());
        for joint in joints {
            rest.push(
                joint
                    .parent
                    .map_or([0.0; 3], |p| add(rest[p], joint.offset)),
            );
        }
        let basis = basis(&slots, &rest);
        let leg = at::LEGS.into_iter().find_map(|parts| {
            let [Some(a), Some(b), Some(c)] = parts.map(|i| slots[i]) else {
                return None;
            };
            if !names::below(joints, b, a) || !names::below(joints, c, b) {
                return None;
            }
            let top = length(minus(rest[b], rest[a]));
            let bottom = length(minus(rest[c], rest[b]));
            (top > 1e-5 && bottom > 1e-5 && (0.4..=2.5).contains(&(top / bottom)))
                .then_some((top + bottom, parts))
        });
        Ok(Self { slots, basis, leg })
    }

    pub(super) fn count(&self) -> usize {
        self.slots.iter().flatten().count()
    }

    pub(super) fn travel(
        &self,
        joints: &[Joint],
        start: &[f32],
        now: &[f32],
        body: &Body,
    ) -> Option<Point> {
        let (source, [_, knee, foot]) = self.leg?;
        let root = joints.first()?;
        if !root
            .channels
            .iter()
            .any(|c| matches!(c, Channel::Position(_)))
        {
            return None;
        }
        let shaped = human::shaped(body);
        let target = &shaped.joints;
        let factor =
            (length(target[knee].offset) + length(target[foot].offset)) * body.place.scale / source;
        if !factor.is_finite() || factor <= 0.0 {
            return None;
        }
        let shift = minus(root.local(now).pos, root.local(start).pos);
        let delta = apply(
            &body.place.matrix(),
            apply(&self.basis, shift.map(|v| v * factor)),
        );
        delta.into_iter().all(f32::is_finite).then_some(delta)
    }

    /// An extra twist joint or animated position channel can change the
    /// source ray. Measure the actual child in this joint's own frame
    /// instead of assuming that it always sits at a static offset.
    fn correction(
        &self,
        part: usize,
        end: usize,
        joints: &[Joint],
        source: &[Frame],
        prior: Mat3,
    ) -> Mat3 {
        let Some(i) = self.slots[part] else {
            return prior;
        };
        let offset = match self.slots[end] {
            Some(child) if names::below(joints, child, i) => {
                let ray = minus(source[child].pos, source[i].pos);
                apply(&transpose(&source[i].axes), ray)
            }
            _ => joints[i].end.unwrap_or_default(),
        };
        let Some(want) = unit(apply(&self.basis, offset)) else {
            return prior;
        };
        let from = apply(&prior, DOWN);
        if length(minus(from, want)) < 1e-5 {
            return prior;
        }
        mul(&between(from, want), &prior)
    }

    fn world_turns(&self, joints: &[Joint], values: &[f32]) -> [Mat3; PARTS] {
        let source = solve(joints, values, self.basis);
        let mut bind = [IDENTITY; PARTS];
        for [upper, lower, end] in at::ARMS.into_iter().chain(at::LEGS) {
            bind[upper] = self.correction(upper, lower, joints, &source, IDENTITY);
            bind[lower] = self.correction(lower, end, joints, &source, bind[upper]);
            if at::ARMS.iter().any(|a| a[2] == end) {
                // Hands hang along the forearm. A fingertip or thumb End Site
                // is not a reliable definition of wrist orientation.
                bind[end] = bind[lower];
            }
        }
        let back = transpose(&self.basis);
        std::array::from_fn(|part| {
            self.slots[part].map_or(IDENTITY, |i| mul(&mul(&source[i].axes, &back), &bind[part]))
        })
    }

    /// Missing ancestors keep their base turn. Divide out the nearest
    /// mapped ancestor so helper bones and extra spine motion are included
    /// exactly once, even when a source omits e.g. Sue's clavicle.
    fn relative(&self, world: &[Mat3; PARTS], part: usize) -> Mat3 {
        let mut up = JOINTS[part].parent;
        while let Some(parent) = up {
            if self.slots[parent].is_some() {
                return mul(&transpose(&world[parent]), &world[part]);
            }
            up = JOINTS[parent].parent;
        }
        world[part]
    }

    pub(super) fn pose(
        &self,
        joints: &[Joint],
        values: &[f32],
        base: &Pose,
        body: &Body,
        keep: bool,
    ) -> Pose {
        let world = self.world_turns(joints, values);
        let mut pose = base.clone();
        if pose.0.len() < JOINTS.len() {
            pose.0.resize(JOINTS.len(), [0.0; 3]);
        }
        for (i, slot) in self.slots.iter().enumerate() {
            if slot.is_some() {
                let m = self.relative(&world, i);
                pose.0[i] = angles(&m, body, i, keep);
            }
        }
        if keep {
            for limb in at::ARMS.into_iter().chain(at::LEGS) {
                self.fit_hinge(&world, limb, &mut pose, body);
            }
        }
        pose
    }

    /// An elbow which bends around BVH Z would disappear if we just
    /// clamped its Z turn to zero. Try fitting the bend in Sue's hinge
    /// plane, sharing roll with the upper arm. Only take the change if the
    /// two bone directions together are closer. Knees flex the other way.
    fn fit_hinge(&self, world: &[Mat3; PARTS], limb: [usize; 3], pose: &mut Pose, body: &Body) {
        let [top, mid, tip] = limb;
        if self.slots[top].is_none() || self.slots[mid].is_none() {
            return;
        }
        let arm = at::ARMS.contains(&limb);
        let sign = if arm { -1.0 } else { 1.0 };
        let upper = self.relative(world, top);
        let lower = mul(&upper, &self.relative(world, mid));
        let first = apply(&upper, DOWN);
        let second = apply(&lower, DOWN);
        let error = |a: Point, b: Point| {
            let m = euler(a);
            let n = mul(&m, &euler(b));
            length(minus(first, apply(&m, DOWN))).powi(2)
                + length(minus(second, apply(&n, DOWN))).powi(2)
        };
        let mut best = error(pose.0[top], pose.0[mid]);
        if best < 1e-5 {
            return;
        }
        let roll = |[x, _, z]: Point| (-sign * x).atan2(-sign * z).to_degrees();
        let local = apply(&transpose(&upper), second);
        if local[0].hypot(local[2]) < 0.01 {
            return;
        }
        let rolled = mul(&upper, &euler([0.0, roll(local), 0.0]));
        for a in [pose.0[top], angles(&rolled, body, top, true)] {
            let v = apply(&transpose(&euler(a)), second);
            let fold = sign * v[0].hypot(v[2]).atan2(-v[1]).to_degrees();
            let b = clamp([fold, roll(v), 0.0], body, mid);
            let trial = error(a, b);
            if trial + 1e-5 < best {
                best = trial;
                pose.0[top] = a;
                pose.0[mid] = b;
                if self.slots[tip].is_some() {
                    let want = mul(&lower, &self.relative(world, tip));
                    let chosen = mul(&euler(a), &euler(b));
                    pose.0[tip] = angles(&mul(&transpose(&chosen), &want), body, tip, true);
                }
            }
        }
    }
}

fn clamp(turn: Point, body: &Body, part: usize) -> Point {
    let range = limits(body, part);
    [0, 1, 2].map(|i| {
        let [min, max] = range[i];
        let center = (min + max) / 2.0;
        let near = turn[i] + 360.0 * ((center - turn[i]) / 360.0).round();
        near.clamp(min, max)
    })
}

/// Stable at a pitch pole, where only the difference or sum of X and Z
/// is determined. Prefer an equivalent set of angles inside the joint
/// stops over clipping the first Euler decomposition.
fn angles(m: &Mat3, body: &Body, part: usize, keep: bool) -> Point {
    let cos = m[0][0].hypot(m[1][0]);
    let y = (-m[2][0]).atan2(cos).to_degrees();
    let (x, z) = if cos < 1e-5 {
        ((-m[1][2]).atan2(m[1][1]).to_degrees(), 0.0)
    } else {
        (
            m[2][1].atan2(m[2][2]).to_degrees(),
            m[1][0].atan2(m[0][0]).to_degrees(),
        )
    };
    let primary = [x, y, z];
    if !keep {
        return primary;
    }
    // Measure how far each axis had to be clipped. A pure yaw beyond a
    // neck stop should not introduce new pitch and roll.
    let clipped = |turn| {
        let fitted = clamp(turn, body, part);
        let error = minus(fitted, turn).map(|d| d - 360. * (d / 360.).round());
        (fitted, length(error))
    };
    let mut best = clipped(primary);
    if best.1 < 1e-5 {
        return best.0;
    }
    let mut consider = |turn| {
        let trial = clipped(turn);
        if trial.1 < best.1 {
            best = trial;
        }
    };
    consider([x + 180.0, 180.0 - y, z + 180.0]);
    if cos < 1e-5 {
        for edge in limits(body, part)[2] {
            consider([x + y.signum() * edge, y, edge]);
        }
    }
    best.0
}
