//! Smooth, closed clay surfaces. Each pole is a single vertex. The
//! pupil, iris and white share vertices so oblique views have no gap.

use std::ops::Range;

use super::{Mouth, Point, Skin, add, bell, cross, length, scale, sub, unit_or};

pub(super) struct Mesh<'a> {
    pub points: &'a mut Vec<Point>,
    pub skin: &'a mut Vec<Skin>,
    pub tris: &'a mut Vec<u32>,
    pub colors: Vec<Point>,
}

impl Mesh<'_> {
    /// Sample a deformed sphere in local coordinates, with +Z in front.
    fn shell(
        &mut self,
        joint: usize,
        bands: &[f32],
        sample: impl Fn(Point) -> (Point, f32),
    ) -> Range<usize> {
        const ROUND: u32 = 32;
        let mut push = |unit| {
            let index = self.points.len() as u32;
            let (p, tone) = sample(unit);
            self.points.push(p);
            self.skin
                .push([(joint as u16, 1.), (0, 0.), (0, 0.), (0, 0.)]);
            self.colors.push([tone; 3]);
            index
        };
        let pole = push([0., 0., 1.]);
        let mut before = pole;
        for &polar in bands {
            let (r, z) = polar.to_radians().sin_cos();
            let mut first = 0;
            for i in 0..ROUND {
                let (s, c) = (i as f32 / ROUND as f32 * std::f32::consts::TAU).sin_cos();
                let at = push([r * c, r * s, z]);
                if i == 0 {
                    first = at;
                }
                let next = (i + 1) % ROUND;
                if before == pole {
                    self.tris.extend([pole, at, first + next]);
                } else {
                    self.tris.extend([
                        before + i,
                        at,
                        first + next,
                        before + i,
                        first + next,
                        before + next,
                    ]);
                }
            }
            before = first;
        }
        let end = push([0., 0., -1.]);
        for i in 0..ROUND {
            self.tris
                .extend([end, before + (i + 1) % ROUND, before + i]);
        }
        pole as usize..end as usize + 1
    }

    pub(super) fn eye(&mut self, joint: usize, [pivot, end]: [Point; 2], radius: f32) {
        let front = unit_or(sub(end, pivot), [0., 0., 1.]);
        let across = unit_or(cross([0., 1., 0.], front), [1., 0., 0.]);
        let up = cross(front, across);
        let _ = self.shell(
            joint,
            &[
                4., 8., 9.5, 10.5, 12., 14., 17., 20., 22., 23.5, 24.5, 26., 30., 37., 46., 57.,
                69., 82., 96., 110., 124., 138., 152., 166.,
            ],
            |[x, y, z]| {
                let dir = add(scale(front, z), add(scale(across, x), scale(up, y)));
                let radial = x.hypot(y);
                let tone = if z < 0. || radial > 0.43 {
                    0.98
                } else {
                    // A quiet limbal rim and one small reflected light, both
                    // in the clay palette. No floating highlight geometry.
                    let base = if radial < 0.17 {
                        0.075
                    } else if radial < 0.39 {
                        0.36 - 0.28 * y
                    } else {
                        0.20
                    };
                    let glint = bell((x + 0.147).hypot(y - 0.147) / 0.083);
                    base + (1. - base) * glint
                };
                (add(pivot, scale(dir, radius)), tone)
            },
        );
    }

    /// A single rounded dental arch and a broad tongue, intentionally
    /// without tooth seams. Their neutral shapes nest behind the lips.
    pub(super) fn mouth(&mut self, [top, low, left, right]: [usize; 4]) -> Mouth {
        const BANDS: &[f32] = &[15., 30., 45., 60., 75., 90., 105., 120., 135., 150., 165.];
        let half = length(sub(self.points[left], self.points[right])) * 0.5;
        let (above, below) = (self.points[top], self.points[low]);
        let arch = self.shell(1, BANDS, |[x, y, z]| {
            let offset = [0.84 * x, 0.26 + 0.23 * y, -0.58 + 0.15 * z - 0.45 * x * x];
            (
                add(above, scale(offset, half)),
                0.79 + 0.09 * z - 0.10 * x * x,
            )
        });
        let tongue = self.shell(2, BANDS, |[x, y, z]| {
            let groove = 0.04 * bell(x.abs() / 0.22) * y.max(0.);
            let offset = [0.77 * x, -0.27 + 0.24 * y - groove, -1.14 + 0.76 * z];
            (add(below, scale(offset, half)), 0.47 + 0.08 * z + 0.09 * y)
        });
        Mouth {
            top,
            low,
            half,
            arch,
            tongue,
        }
    }
}
