//! Fit the common motion in picture space before bending the residual.
//! Two controls give a similarity. A triangle can shorten in depth
//! without shrinking across the knuckles.
use super::{Guide, Point, folded};

#[derive(Clone, Copy)]
pub(super) struct Fit {
    origin: [f64; 2],
    target: [f64; 2],
    matrix: [f64; 4],
    inverse: [f64; 4],
}

fn apply([a, b, c, d]: [f64; 4], origin: [f64; 2], dest: [f64; 2], p: Point) -> Point {
    let (x, y) = (f64::from(p[0]) - origin[0], f64::from(p[1]) - origin[1]);
    [
        (dest[0] + a * x + b * y) as f32,
        (dest[1] + c * x + d * y) as f32,
    ]
}

fn center(guides: &[Guide], point: impl Fn(&Guide) -> [f64; 2]) -> [f64; 2] {
    let n = guides.len().max(1) as f64;
    std::array::from_fn(|k| guides.iter().map(|g| point(g)[k]).sum::<f64>() / n)
}

fn shape(guides: &[Guide], side: usize) -> ([f64; 2], [f64; 3]) {
    let source = |g: &Guide| [g.from, g.to][side].map(f64::from);
    let origin = center(guides, source);
    let (mut xx, mut xy, mut yy) = (0., 0., 0.);
    for g in guides {
        let [x, y] = source(g);
        let (x, y) = (x - origin[0], y - origin[1]);
        xx += x * x;
        xy += x * y;
        yy += y * y;
    }
    (origin, [xx, xy, yy])
}

fn straight([xx, xy, yy]: [f64; 3]) -> bool {
    xx * yy - xy * xy <= (xx + yy).powi(2) * 1e-5
}

impl Fit {
    pub fn new(guides: &[Guide], side: usize, t: f32) -> Result<Self, String> {
        let (origin, [xx, xy, yy]) = shape(guides, side);
        let goal = |g: &Guide| g.point(t).map(f64::from);
        let target = center(guides, goal);
        let (mut ux, mut uy, mut vx, mut vy) = (0., 0., 0., 0.);
        for g in guides {
            let [x, y] = [g.from, g.to][side].map(f64::from);
            let [u, v] = goal(g);
            let (x, y) = (x - origin[0], y - origin[1]);
            let (u, v) = (u - target[0], v - target[1]);
            ux += u * x;
            uy += u * y;
            vx += v * x;
            vy += v * y;
        }
        let trace = xx + yy;
        let determinant = xx * yy - xy * xy;
        let matrix = if guides.len() < 2 {
            [1., 0., 0., 1.]
        } else if straight([xx, xy, yy]) || straight(shape(guides, 1 - side).1) {
            // A straight lash can bend on the other key. A full affine
            // fit from the bent side back to the line would collapse
            // its width. Let the local pins carry the bend on both sides.
            let a = (ux + vy) / trace;
            let b = (vx - uy) / trace;
            [a, -b, b, a]
        } else {
            [
                (ux * yy - uy * xy) / determinant,
                (uy * xx - ux * xy) / determinant,
                (vx * yy - vy * xy) / determinant,
                (vy * xx - vx * xy) / determinant,
            ]
        };
        let [a, b, c, d] = matrix;
        let det = a * d - b * c;
        let inverse = [d / det, -b / det, -c / det, a / det];
        if det <= 1e-6 || !matrix.iter().chain(&inverse).all(|n| n.abs() <= 64.) {
            return Err(folded());
        }
        Ok(Self {
            origin,
            target,
            matrix,
            inverse,
        })
    }

    pub fn forward(self, p: Point) -> Point {
        apply(self.matrix, self.origin, self.target, p)
    }

    pub fn back(self, p: Point) -> Point {
        apply(self.inverse, self.target, self.origin, p)
    }

    // A destination pixel can cover many source pixels along just one
    // axis. Sample across that footprint to retain thin receding lines.
    pub fn samples(self) -> [u32; 2] {
        let [a, b, c, d] = self.inverse;
        [a.hypot(c), b.hypot(d)].map(|n| if n > 1.5 { n.ceil() as u32 } else { 1 })
    }

    pub fn translated(self) -> bool {
        self.matrix == [1., 0., 0., 1.]
    }

    pub fn shift(self) -> Option<[i32; 2]> {
        if !self.translated() {
            return None;
        }
        let delta = self.forward([0.; 2]);
        delta
            .iter()
            .all(|v| v.fract() == 0.)
            .then(|| delta.map(|x| x as i32))
    }

    pub fn residual(self, guides: &[Guide], side: usize, t: f32) -> bool {
        guides.iter().any(|g| {
            let projected = self.forward([g.from, g.to][side]);
            let goal = g.point(t);
            (projected[0] - goal[0]).hypot(projected[1] - goal[1]) > 0.01
        })
    }
}
