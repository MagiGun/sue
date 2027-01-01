//! How a picture moved while a pen was on it.

use super::StrokePoint;
use super::math;
use crate::math::cos_sin;

/// A picture moved, turned, made larger or smaller, or mirrored: where
/// each place of it went.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Carry {
    /// `x' = m[0][0] x + m[0][1] y + m[0][2]`, and `y'` by `m[1]`.
    m: [[f64; 3]; 2],
    scale: f32,
}

impl Carry {
    /// It went by `m`: `x' = m[0][0] x + m[0][1] y + m[0][2]` and `y' =
    /// m[1][0] x + m[1][1] y + m[1][2]`. `None` when that leaves nothing
    /// of it.
    #[must_use]
    pub fn new(m: [[f64; 3]; 2]) -> Option<Self> {
        let [[a, b, _], [c, d, _]] = m;
        let scale = (a * d - b * c).abs().sqrt() as f32;
        (m.iter().flatten().all(|v| v.is_finite()) && scale.is_normal())
            .then_some(Self { m, scale })
    }

    /// How many times as large it is.
    #[must_use]
    pub fn scale(&self) -> f32 {
        self.scale
    }

    /// Where the place `pos` went.
    #[must_use]
    pub fn at(&self, pos: [f32; 2]) -> [f32; 2] {
        let [x, y] = pos.map(f64::from);
        self.m.map(|[a, b, c]| (a * x + b * y + c) as f32)
    }

    /// The way `direction` (degrees from 0 to 360) goes now.
    pub(super) fn turned(&self, direction: f32) -> f32 {
        let (cos, sin) = cos_sin(direction);
        let (x, y) = (f64::from(cos), f64::from(sin));
        let size = f64::from(self.scale);
        let way = self.m.map(|[a, b, _]| ((a * x + b * y) / size) as f32);
        math::direction(way).unwrap_or(direction)
    }
}

impl StrokePoint {
    /// Goes where the picture went.
    pub(super) fn carry(&mut self, by: &Carry) {
        self.pos = by.at(self.pos);
        self.size *= by.scale();
        self.wide *= by.scale();
        self.direction = by.turned(self.direction);
    }
}
