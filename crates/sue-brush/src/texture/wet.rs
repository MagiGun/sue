//! Relief stays on the sheet. The pigment settling over it has both a
//! broad wash and finer granulation. Their scale, direction and placement
//! are chosen only at pen-down, so neighboring dabs read the same field.

use super::{Paper, cos_sin};
use crate::math::chance;

#[derive(Clone, Debug)]
struct Band {
    u: [f32; 2],
    v: [f32; 2],
    footprint: f32,
}

impl Band {
    /// Coordinates are in sheet texels. The mip footprint is the texels
    /// under one layer pixel along the narrower of the two axes.
    fn new(inverse: f32, size: f32, angle: f32, stretch: f32) -> Self {
        let (cos, sin) = cos_sin(angle);
        let along = 1.0 / (size * stretch);
        let across = 1.0 / size;
        Self {
            u: [cos * along, sin * along],
            v: [-sin * across, cos * across],
            footprint: inverse * across,
        }
    }

    #[inline]
    fn at(&self, paper: &Paper, x: f32, y: f32, offset: [f32; 2]) -> f32 {
        let u = self.u[0] * x + self.u[1] * y + offset[0];
        let v = self.v[0] * x + self.v[1] * y + offset[1];
        paper.sample(u, v, self.footprint)
    }
}

/// A slow bend in the sheet. Interpolate two displacements at once.
/// The lattice never contributes brightness, only where fibres bend.
/// Use unwrapped positions so two copies of a tile never bend alike.
#[inline]
pub(super) fn bend(x: f32, y: f32) -> [f32; 2] {
    let u = (x + 0.37 * y) / 80.0;
    let v = (y - 0.37 * x) / 80.0;
    let (ix, iy) = (u.floor(), v.floor());
    let smooth = |t: f32| t * t * (3.0 - 2.0 * t);
    let (tx, ty) = (smooth(u - ix), smooth(v - iy));
    const X: u32 = 0x9e37_79b9;
    const Y: u32 = 0x85eb_ca6b;
    let at = (ix as i32 as u32)
        .wrapping_mul(X)
        .wrapping_add((iy as i32 as u32).wrapping_mul(Y));
    let offset = |n: u32| {
        let z = (n ^ (n >> 16)).wrapping_mul(0x7feb_352d);
        let z = (z ^ (z >> 15)).wrapping_mul(0x846c_a68b);
        let z = z ^ (z >> 16);
        [f32::from(z as i16), f32::from((z >> 16) as i16)]
    };
    let row = |n: u32| {
        let [a, b] = offset(n);
        let [c, d] = offset(n.wrapping_add(X));
        [a + (c - a) * tx, b + (d - b) * tx]
    };
    let [a, b] = row(at);
    let [c, d] = row(at.wrapping_add(Y));
    let amplitude = 16.0 / 32768.0;
    [
        (a + (c - a) * ty) * amplitude,
        (b + (d - b) * ty) * amplitude,
    ]
}

#[derive(Clone, Debug)]
pub(super) struct Wash {
    inverse: f32,
    relief: Band,
    body: Band,
    fine: Band,
    weights: [f32; 3],
}

impl Wash {
    pub(super) fn new(canvas: bool, authored: f32, selected: f32, seed: u64) -> Self {
        let valid = |scale: f32| {
            if scale.is_finite() && scale > 1.0e-3 {
                scale
            } else {
                1.0
            }
        };
        let scale = valid(authored);
        let inverse = 1.0 / scale;
        let growth = (valid(selected) / scale).clamp(0.25, 6.5);
        let random = |index| chance(seed, index, 0x7761_7368);
        let sign = if random(4) < 0.5 { -1.0 } else { 1.0 };
        let turn = sign * (17.0 + 24.0 * random(0));
        let fine_turn = -sign * (19.0 + 35.0 * random(1));
        let spread = growth * (0.84 + 0.32 * random(2));
        // The cloth keeps its short threads under longer streaks of oil.
        // On cold press the rounded contours of a wash carry fine silt.
        let (width, stretch, fine, weights) = if canvas {
            (0.80, 1.75 + 0.9 * random(3), 0.61, [0.76, 0.96, 0.60])
        } else {
            (1.0, 1.0 + 0.22 * random(3), 0.27, [0.68, 0.82, 0.52])
        };
        let fine = fine * spread.sqrt().min(1.65);
        Self {
            inverse,
            relief: Band::new(inverse, 1.0, 7.0, 1.0),
            body: Band::new(inverse, width * spread, turn, stretch),
            fine: Band::new(inverse, fine, fine_turn, 1.0),
            weights,
        }
    }

    #[inline]
    pub(super) fn sample(&self, paper: &Paper, x: f32, y: f32, origin: [f32; 2]) -> f32 {
        let (x, y) = (x * self.inverse, y * self.inverse);
        let [dx, dy] = bend(x, y);
        let relief = self.relief.at(paper, x + dx, y + dy, [0.; 2]);
        let body = self.body.at(paper, x - 0.74 * dy, y + 0.74 * dx, origin);
        let fine = self.fine.at(paper, x + dy, y - dx, [origin[1], -origin[0]]);
        let mean = paper.mean();
        let [sheet, wash, silt] = self.weights;
        mean + sheet * (relief - mean) + wash * (body - mean) + silt * (fine - mean)
    }
}

#[cfg(test)]
mod tests;
