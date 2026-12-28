//! Analytic inverse kinematics in the coordinate system of the common parent.
//! Keep the requested goal separate from the reachable point. A planted foot
//! can leave reach and come back while the character's hip is moving.

/// Picture pixels relative to the common parent, before camera transforms.
pub type Point = [f64; 2];

/// The values an animator keys. The middle joint is solved at every sample.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Targets {
    pub root: Point,
    pub goal: Point,
    /// Opposite side from the bind pose. This is a held switch.
    pub flip: bool,
    /// Rotation of the hand or foot in degrees, relative to its chosen base.
    pub twist: f64,
}

impl Targets {
    #[must_use]
    pub fn neutral(rest: [Point; 3]) -> Self {
        Self {
            root: rest[0],
            goal: rest[2],
            flip: false,
            twist: 0.,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Solution {
    pub joints: [Point; 3],
    /// Rigid rotation of each cutout from its original artwork, in degrees.
    pub rotations: [f64; 3],
    /// Signed turn at the joint, in degrees. Straight is zero.
    pub bend: f64,
    pub reached: bool,
}

fn sub(a: Point, b: Point) -> Point {
    [a[0] - b[0], a[1] - b[1]]
}

fn length(v: Point) -> f64 {
    v[0].hypot(v[1])
}

fn cross(a: Point, b: Point) -> f64 {
    a[0] * b[1] - a[1] * b[0]
}

fn turn(a: Point, b: Point) -> f64 {
    cross(a, b).atan2(a[0] * b[0] + a[1] * b[1]).to_degrees()
}

/// Work in f64 until producing inverse sample maps. In particular, a nearly
/// straight leg must not pop at its reach limit.
#[must_use]
pub fn solve(rest: [Point; 3], target: Targets, max_bend: f64, follow: bool) -> Option<Solution> {
    if !(0.0..=180.0).contains(&max_bend)
        || !target.twist.is_finite()
        || !rest
            .into_iter()
            .chain([target.root, target.goal])
            .flatten()
            .all(|n| n.is_finite() && n.abs() <= 1e9)
    {
        return None;
    }
    let [start, joint, end] = rest;
    let first = sub(joint, start);
    let second = sub(end, joint);
    let (a, b) = (length(first), length(second));
    if a < 0.5 || b < 0.5 {
        return None;
    }
    let Targets {
        root,
        goal,
        flip,
        twist,
    } = target;
    let rest_axis = sub(end, start);
    let aim = sub(goal, root);
    let distance = length(aim);
    // At a full fold choose the rest direction, or the perpendicular to
    // the first bone if the endpoints already coincide at bind time.
    let basis = if distance > 1e-9 {
        aim
    } else if length(rest_axis) > 1e-9 {
        rest_axis
    } else {
        [first[1], -first[0]]
    };
    let len = length(basis);
    let axis = basis.map(|x| x / len);
    let normal = [-axis[1], axis[0]];
    let side = if (cross(rest_axis, first) < 0.) ^ flip {
        -1.
    } else {
        1.
    };
    // The half-angle form avoids cancellation when a and b nearly agree.
    let c = (0.5 * max_bend.to_radians()).cos();
    let min = ((a - b).powi(2) + 4. * a * b * c * c).sqrt().min(a + b);
    let reach = distance.clamp(min, a + b);
    let reached = (distance - reach).abs() <= 1e-7;
    let (mid, tip) = if !flip && reached && aim == rest_axis {
        (std::array::from_fn(|i| root[i] + first[i]), goal)
    } else {
        let along = if reach < 1e-9 && a == b {
            0.
        } else {
            (0.5 * (reach + (a - b) * (a + b) / reach)).clamp(-a, a)
        };
        let rise = ((a - along) * (a + along)).max(0.).sqrt() * side;
        (
            std::array::from_fn(|i| root[i] + along * axis[i] + rise * normal[i]),
            std::array::from_fn(|i| root[i] + reach * axis[i]),
        )
    };
    let upper = sub(mid, root);
    let lower = sub(tip, mid);
    let rotations = [turn(first, upper), turn(second, lower)];
    let base = if follow { rotations[1] } else { 0. };
    Some(Solution {
        joints: [root, mid, tip],
        rotations: [rotations[0], rotations[1], base + twist],
        bend: turn(upper, lower),
        reached,
    })
}

impl Solution {
    /// Destination to source, as expected by FrameView::warp.
    pub(super) fn map(self, rest: Point, index: usize) -> Option<[f32; 6]> {
        let [x, y] = self.joints[index];
        let (s, c) = self.rotations[index].to_radians().sin_cos();
        let dx = rest[0] - c * x - s * y;
        let dy = rest[1] + s * x - c * y;
        if s.abs() < 1e-10 && c > 0. && dx.abs().max(dy.abs()) < 1e-7 {
            return None;
        }
        Some([c, s, -s, c, dx, dy].map(|n| n as f32))
    }
}
