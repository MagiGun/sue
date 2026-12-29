//! Dense landmark tracks on a connected piece of ink.
//!
//! The closest four pins on a silhouette may change across a face.
//! During foreshortening this can reverse even a very small triangle
//! between otherwise consistent guides. Fit the common motion first,
//! then interpolate its residual with a smooth radial basis. The grid
//! goes through the controls and has no sliver triangles at a pin.
//! Evaluate the surface once. Each vertex then follows a quadratic,
//! just like a guide, for the whole sequence.
use super::super::MAX_GUIDES;
use super::{Fit, Guide, Point, Triangle, budget, folded};

type Correction = [f64; 4];

pub(super) struct Grid {
    stride: usize,
    vertices: Vec<(Point, Guide)>,
}

// A multiquadric plus a constant reproduces a shared correction and
// works on straight rows too. The scale regularizes the derivative at
// a landmark without smoothing away a requested position.
fn kernel(a: Point, b: Point, radius2: f64) -> f64 {
    let d = |k: usize| f64::from(a[k]) - f64::from(b[k]);
    (d(0).powi(2) + d(1).powi(2) + radius2).sqrt()
}

fn solve(points: &[Point], values: &[Correction], radius2: f64) -> Result<Vec<Correction>, String> {
    const C: usize = MAX_GUIDES + 1;
    let n = points.len();
    let mut a = [[0.; C + 4]; C];
    for (i, &p) in points.iter().enumerate() {
        for (j, &q) in points.iter().enumerate() {
            a[i][j] = kernel(p, q, radius2);
        }
        a[n][i] = 1.;
        a[i][n] = 1.;
        a[i][C..].copy_from_slice(&values[i]);
    }
    // At most 17 rows, with four right hand sides (end and bend).
    for i in 0..=n {
        let pivot = (i..=n)
            .max_by(|&j, &k| a[j][i].abs().total_cmp(&a[k][i].abs()))
            .ok_or_else(folded)?;
        a.swap(i, pivot);
        let divisor = a[i][i];
        if !divisor.is_finite() || divisor.abs() < 1e-12 {
            return Err(folded());
        }
        for item in &mut a[i][i..] {
            *item /= divisor;
        }
        let row = a[i];
        for (k, line) in a[..=n].iter_mut().enumerate() {
            if k != i {
                let factor = line[i];
                for (x, y) in line[i..].iter_mut().zip(&row[i..]) {
                    *x -= factor * y;
                }
            }
        }
    }
    Ok(a[..=n]
        .iter()
        .map(|row| std::array::from_fn(|k| row[C + k]))
        .collect())
}

// Split between controls instead of inserting a pin almost on a grid
// line. Coordinate differences below 1/64 px can share the same line.
fn lines(lo: f32, hi: f32, anchors: impl Iterator<Item = f32>, step: f32) -> Vec<f32> {
    let mut stops = Vec::from_iter(anchors);
    stops.sort_by(f32::total_cmp);
    let mut out = vec![lo];
    let mut start = lo;
    for end in stops.into_iter().chain([hi]) {
        let length = end - start;
        if length < 1. / 64. {
            continue;
        }
        let count = (length / step).ceil() as u32;
        for i in 1..count {
            out.push(start + length * i as f32 / count as f32);
        }
        out.push(end);
        start = end;
    }
    out
}

impl Grid {
    pub(super) fn bind(
        guides: &[Guide],
        side: usize,
        origin: [u32; 2],
        size: [u32; 2],
        left: &mut usize,
    ) -> Result<Self, String> {
        let points = guides
            .iter()
            .map(|g| [g.from, g.to][side])
            .collect::<Vec<_>>();
        let end = Fit::new(guides, side, if side == 0 { 1. } else { 0. })?;
        let middle = Fit::new(guides, side, 0.5)?;
        let base = |p: Point| {
            let q = end.forward(p);
            let half = middle.forward(p);
            let arc: Point = std::array::from_fn(|k| half[k] - 0.5 * (p[k] + q[k]));
            (q, arc)
        };
        let mut rhs = Vec::with_capacity(guides.len());
        let mut nearest2 = f64::MAX;
        for (i, (&p, g)) in points.iter().zip(guides).enumerate() {
            let (q, arc) = base(p);
            let other = [g.to, g.from][side];
            rhs.push(
                [
                    other[0] - q[0],
                    other[1] - q[1],
                    g.offset[0] - arc[0],
                    g.offset[1] - arc[1],
                ]
                .map(f64::from),
            );
            for &prev in &points[..i] {
                nearest2 = nearest2.min(kernel(p, prev, 0.).powi(2));
            }
        }
        let radius2 = nearest2 * 0.25;
        let weights = solve(&points, &rhs, radius2)?;
        let step = size[0].max(size[1]).div_ceil(44).max(4) as f32;
        let [x, y] = [0, 1].map(|axis| {
            let lo = origin[axis] as f32 - 1.;
            lines(
                lo,
                lo + size[axis] as f32,
                points.iter().map(|p| p[axis]),
                step,
            )
        });
        let faces = (x.len() - 1) * (y.len() - 1) * 2;
        *left = left.checked_sub(faces).ok_or_else(budget)?;
        let mut vertices = Vec::with_capacity(x.len() * y.len());
        for v in y {
            for &u in &x {
                let p = [u, v];
                let mut delta = weights[points.len()];
                for (&site, w) in points.iter().zip(&weights) {
                    let phi = kernel(p, site, radius2);
                    for k in 0..4 {
                        delta[k] += phi * w[k];
                    }
                }
                let (mut q, mut offset) = base(p);
                for k in 0..2 {
                    q[k] += delta[k] as f32;
                    offset[k] += delta[k + 2] as f32;
                }
                let (from, to) = if side == 0 { (p, q) } else { (q, p) };
                let pixel = [u - origin[0] as f32, v - origin[1] as f32];
                vertices.push((pixel, Guide { from, to, offset }));
            }
        }
        Ok(Self {
            stride: x.len(),
            vertices,
        })
    }

    pub(super) fn project(&self, t: f32) -> Vec<(Triangle, Triangle)> {
        let projected: Vec<_> = self.vertices.iter().map(|v| v.1.point(t)).collect();
        let w = self.stride;
        let mut faces = Vec::with_capacity(self.vertices.len() * 2);
        for i in 0..self.vertices.len() - w {
            if (i + 1).is_multiple_of(w) {
                continue;
            }
            for ids in [[i, i + 1, i + w + 1], [i, i + w + 1, i + w]] {
                faces.push((ids.map(|j| self.vertices[j].0), ids.map(|j| projected[j])));
            }
        }
        faces
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_reaching_hand_follows_all_twelve_arcs_on_both_drawings_without_foldover() {
        let controls = [
            (-12., -133.),
            (-93., -36.),
            (55., -79.),
            (20., 148.),
            (-46., -104.),
            (26., -115.),
            (-29., 29.),
            (35., 2.),
            (-30., 113.),
            (40., 93.),
            (-42., 156.),
            (57., 158.),
        ];
        let guides = controls.map(|(x, y): (f32, f32)| {
            let tip = ((-y - 47.) / 88.).clamp(0., 1.);
            Guide {
                from: [226. + 0.63 * x + 0.19 * y, 181. - 0.17 * x + 0.94 * y],
                to: [
                    377. + 1.29 * x - 0.30 * y + tip * (x + 13.) * 0.061,
                    160. + 0.15 * x + 0.67 * y + tip * 9.,
                ],
                offset: if y > 118. {
                    [-20., 4.]
                } else if y > 60. {
                    [-11., -12.]
                } else {
                    [-7., -17.]
                },
            }
        });
        for side in 0..2 {
            let mut left = 8192;
            let grid = Grid::bind(&guides, side, [112, 5], [365, 344], &mut left).unwrap();
            for i in 0..=12 {
                let t = i as f32 / 12.;
                let faces = grid.project(t);
                assert!(
                    faces
                        .iter()
                        .all(|(a, b)| super::super::area2(*a) * super::super::area2(*b) > 0.)
                );
                for guide in guides {
                    let p = [guide.from, guide.to][side];
                    let vertex = grid
                        .vertices
                        .iter()
                        .find(|(pos, _)| {
                            (pos[0] + 112. - p[0]).abs() < 0.01 && (pos[1] + 5. - p[1]).abs() < 0.01
                        })
                        .unwrap();
                    let result = vertex.1.point(t);
                    let goal = guide.point(t);
                    assert!((result[0] - goal[0]).hypot(result[1] - goal[1]) < 0.01);
                }
            }
        }
    }
}
