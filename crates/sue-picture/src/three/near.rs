//! Near-plane clipping for triangles and lines in camera space.
//!
//! A cut triangle can project to a quadrilateral. Its projected boundary
//! sets the raster bounds. Sampling the original face in homogeneous
//! coordinates keeps its exact vertex and material indices, with no extra
//! triangle, diagonal or vertex buffer.

use super::Camera;

#[cfg(test)]
mod tests;

pub(super) const NEAR: f32 = 0.05;
type Point = [f32; 3];

// Always start at the visible end. The two windings of a shared edge
// must produce the same intersection, including when an endpoint lies
// on the plane. Use the two distances separately to avoid cancellation.
fn intersection(front: Point, back: Point) -> Point {
    let a = f64::from(front[2]) - f64::from(NEAR);
    let b = f64::from(NEAR) - f64::from(back[2]);
    let at = |k: usize| ((b * f64::from(front[k]) + a * f64::from(back[k])) / (a + b)) as f32;
    [at(0), at(1), NEAR]
}

pub(super) fn segment(a: Point, b: Point) -> Option<[Point; 2]> {
    if !a.into_iter().chain(b).all(f32::is_finite) {
        return None;
    }
    match (a[2] >= NEAR, b[2] >= NEAR) {
        (true, true) => Some([a, b]),
        (true, false) => Some([a, intersection(a, b)]),
        (false, true) => Some([intersection(b, a), b]),
        (false, false) => None,
    }
}

/// One partially visible face. Whole faces use the normal screen-space
/// fast path. A face completely outside the near plane has no samples.
#[derive(Clone, Copy)]
pub(super) struct Cut([Point; 3]);

impl Cut {
    pub(super) fn new(points: [Point; 3]) -> Option<Self> {
        (points.iter().any(|p| p[2] > NEAR)
            && points.iter().any(|p| p[2] < NEAR)
            && points.iter().flatten().all(|v| v.is_finite()))
        .then_some(Self(points))
    }

    /// Any face with a part in front of the near plane, also a whole one.
    pub(super) fn seen(points: [Point; 3]) -> Option<Self> {
        (points.iter().any(|p| p[2] > NEAR) && points.iter().flatten().all(|v| v.is_finite()))
            .then_some(Self(points))
    }

    /// The visible vertices and both new edges' endpoints, in full
    /// camera pixels. Never divide by the depth of a hidden vertex.
    pub(super) fn bounds(&self, lens: &Camera) -> [f32; 4] {
        let mut low = [f32::INFINITY; 2];
        let mut high = [f32::NEG_INFINITY; 2];
        let mut include = |p| {
            let projected = lens.screen(p);
            for i in 0..2 {
                low[i] = low[i].min(projected[i]);
                high[i] = high[i].max(projected[i]);
            }
        };
        for i in 0..3 {
            let a = self.0[i];
            let b = self.0[(i + 1) % 3];
            if a[2] >= NEAR {
                include(a);
                if b[2] < NEAR {
                    include(intersection(a, b));
                }
            } else if b[2] >= NEAR {
                include(intersection(b, a));
            }
        }
        [low[0], low[1], high[0], high[1]]
    }

    /// Depth and original barycentric weights at a ray through a canvas
    /// sample. Subtracting the ray times each vertex depth puts the ray
    /// at the origin without projecting any vertex. Signed edge areas
    /// then give the weights directly in 3D. Keep the three edge tests
    /// symmetric so adjacent clipped faces cannot both reject their seam.
    pub(super) fn at(&self, lens: &Camera, [x, y]: [f32; 2]) -> Option<(f32, [f32; 3])> {
        let rx = f64::from(x - lens.size[0] * 0.5) / f64::from(lens.focal);
        let ry = f64::from(lens.size[1] * 0.5 - y) / f64::from(lens.focal);
        let [a, b, c] = self.0.map(|[x, y, z]| {
            [
                f64::from(x) - rx * f64::from(z),
                f64::from(y) - ry * f64::from(z),
            ]
        });
        let edge = |p: [f64; 2], q: [f64; 2]| p[0] * q[1] - p[1] * q[0];
        let w = [edge(b, c), edge(c, a), edge(a, b)];
        if w.iter().any(|&n| n < 0.) && w.iter().any(|&n| n > 0.) {
            return None;
        }
        let sum = w[0] + w[1] + w[2];
        if !sum.is_finite() || sum == 0. {
            return None;
        }
        let z = self.0.map(|p| f64::from(p[2]));
        let depth = (w[0] * z[0] + w[1] * z[1] + w[2] * z[2]) / sum;
        if depth < f64::from(NEAR) || !(depth as f32).is_finite() {
            return None;
        }
        Some((depth as f32, w.map(|n| (n / sum) as f32)))
    }

    /// Locate a painted texel using the same original face weights.
    /// A texel in the removed portion cannot receive paint.
    pub(super) fn texel(&self, lens: &Camera, weights: [f32; 3]) -> Option<[f32; 2]> {
        let [a, b, c] = self.0;
        let [u, v, w] = weights;
        let point = [0, 1, 2].map(|k| u * a[k] + v * b[k] + w * c[k]);
        (point[2] >= NEAR).then(|| {
            let [x, y, _] = lens.screen(point);
            [x, y]
        })
    }
}
