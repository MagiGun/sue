//! A small sheet to draw a tip on with a pen: lines that swell and thin
//! as a hand draws them, and blocks that cover what was drawn behind
//! them. The building tips ([`super::building`]) are drawn on it.
//!
//! Lengths are shares of the sheet's height: it is 1 high and `long`
//! long, `y` running down. What leaves it at one end comes in at the
//! other, so a band drawn on it repeats without a join.

use std::f32::consts::{PI, TAU};

use super::scenery::chance;
use crate::brush::TipShape;

/// A tip's name and what draws it.
pub(super) type Tip = (&'static str, fn() -> Drawing);

/// How many samples a texel has each way.
const FINE: usize = 4;

/// A point of the sheet.
pub(super) type At = [f32; 2];

/// As [`chance`], from -1 to 1.
pub(super) fn sway(n: u32) -> f32 {
    chance(n) * 2.0 - 1.0
}

/// The sheet: which of a texel's samples hold ink.
pub(super) struct Drawing {
    width: usize,
    height: usize,
    bits: Vec<u16>,
}

impl Drawing {
    /// An empty sheet `height` texels high and `long` times as long.
    pub(super) fn new(height: usize, long: usize) -> Self {
        let width = height * long;
        Self {
            width,
            height,
            bits: vec![0; width * height],
        }
    }

    /// How long the sheet is.
    pub(super) fn long(&self) -> f32 {
        self.width as f32 / self.height as f32
    }

    /// The tip `name` that covers what holds ink.
    pub(super) fn tip(&self, name: &str) -> TipShape {
        TipShape {
            name: name.to_owned(),
            side: self.height as u32,
            long: (self.width / self.height) as u32,
            cover: self
                .bits
                .iter()
                .map(|bits| bits.count_ones() as f32 / 16.0)
                .collect(),
            colors: None,
            opaque_rgba: None,
        }
    }

    /// Inks (or clears) every sample `inside` holds for, looking only
    /// between `low` and `high`.
    pub(super) fn lay(&mut self, low: At, high: At, ink: bool, inside: impl Fn(f32, f32) -> bool) {
        self.texels(low, high, ink, |x, y, at| {
            let mut bits = 0_u16;
            for fy in 0..FINE {
                for fx in 0..FINE {
                    if inside(at(x, fx), at(y, fy)) {
                        bits |= 1 << (fy * FINE + fx);
                    }
                }
            }
            bits
        });
    }

    /// As [`Self::lay`] for a shape that says how deep inside it a place
    /// lies (negative outside), which changes by no more than `slope`
    /// times the way gone. Only the texels its rim crosses are sampled.
    fn lay_deep(
        &mut self,
        low: At,
        high: At,
        ink: bool,
        slope: f32,
        deep: impl Fn(f32, f32) -> f32,
    ) {
        // From a texel's middle to the sample in its corner, and a bit.
        let reach = 0.55 / self.height as f32 * slope;
        let scale = self.height as f32;
        self.texels(low, high, ink, |x, y, at| {
            let middle = deep((x + 0.5) / scale, (y + 0.5) / scale);
            if middle.abs() > reach {
                return if middle > 0.0 { u16::MAX } else { 0 };
            }
            let mut bits = 0_u16;
            for fy in 0..FINE {
                for fx in 0..FINE {
                    if deep(at(x, fx), at(y, fy)) > 0.0 {
                        bits |= 1 << (fy * FINE + fx);
                    }
                }
            }
            bits
        });
    }

    /// Inks (or clears) the samples `bits` gives for each texel between
    /// `low` and `high`. It gets the texel and where its samples lie.
    fn texels(
        &mut self,
        low: At,
        high: At,
        ink: bool,
        mut bits: impl FnMut(f32, f32, &dyn Fn(f32, usize) -> f32) -> u16,
    ) {
        let scale = self.height as f32;
        let row = |y: f32| (y * scale).clamp(0.0, scale) as usize;
        let (top, bottom) = (row(low[1]), (row(high[1]) + 1).min(self.height));
        let (left, right) = (
            (low[0] * scale).floor() as i64,
            (high[0] * scale).floor() as i64 + 1,
        );
        let at = |texel: f32, fine: usize| (texel + (fine as f32 + 0.5) / FINE as f32) / scale;
        for y in top..bottom {
            for x in left..right {
                let bits = bits(x as f32, y as f32, &at);
                if bits == 0 {
                    continue;
                }
                let texel =
                    &mut self.bits[y * self.width + x.rem_euclid(self.width as i64) as usize];
                if ink {
                    *texel |= bits;
                } else {
                    *texel &= !bits;
                }
            }
        }
    }

    /// The smallest box around `points`, `reach` wider on every side.
    fn around(points: &[At], reach: f32) -> (At, At) {
        let mut low = [f32::INFINITY; 2];
        let mut high = [f32::NEG_INFINITY; 2];
        for point in points {
            for axis in 0..2 {
                low[axis] = low[axis].min(point[axis] - reach);
                high[axis] = high[axis].max(point[axis] + reach);
            }
        }
        (low, high)
    }

    /// Fills the shape with corners `points`, or clears it.
    pub(super) fn area(&mut self, points: &[At], ink: bool) {
        let (low, high) = Self::around(points, 0.0);
        // Where the sides cross a row of samples: a place is inside with
        // an odd number of them to its right.
        let mut row = f32::NAN;
        let mut sides: [Vec<f32>; FINE] = Default::default();
        self.texels(low, high, ink, |x, texel, at| {
            if texel != row {
                row = texel;
                for (fine, sides) in sides.iter_mut().enumerate() {
                    let y = at(texel, fine);
                    sides.clear();
                    let mut before = points[points.len() - 1];
                    for &point in points {
                        if (point[1] > y) != (before[1] > y) {
                            sides.push(
                                (before[0] - point[0]) * (y - point[1]) / (before[1] - point[1])
                                    + point[0],
                            );
                        }
                        before = point;
                    }
                }
            }
            let mut bits = 0_u16;
            for (fy, sides) in sides.iter().enumerate() {
                if sides.is_empty() {
                    continue;
                }
                for fx in 0..FINE {
                    let x = at(x, fx);
                    if sides.iter().filter(|side| x < **side).count() % 2 == 1 {
                        bits |= 1 << (fy * FINE + fx);
                    }
                }
            }
            bits
        });
    }

    /// Fills a round spot, or clears it.
    pub(super) fn spot(&mut self, [cx, cy]: At, radius: f32, ink: bool) {
        self.lay_deep(
            [cx - radius, cy - radius],
            [cx + radius, cy + radius],
            ink,
            1.0,
            |x, y| radius - (x - cx).hypot(y - cy),
        );
    }

    /// A line through `points`, each with its own width there.
    pub(super) fn trace(&mut self, points: &[(At, f32)]) {
        for pair in points.windows(2) {
            let ((a, wide_a), (b, wide_b)) = (pair[0], pair[1]);
            let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
            let squared = (dx * dx + dy * dy).max(1e-12);
            let (low, high) = Self::around(&[a, b], wide_a.max(wide_b) * 0.5);
            let slope = 1.0 + (wide_b - wide_a).abs() * 0.5 / squared.sqrt();
            self.lay_deep(low, high, true, slope, |x, y| {
                let t = (((x - a[0]) * dx + (y - a[1]) * dy) / squared).clamp(0.0, 1.0);
                let away = (x - a[0] - dx * t).hypot(y - a[1] - dy * t);
                (wide_a + (wide_b - wide_a) * t) * 0.5 - away
            });
        }
    }

    /// A pen line through `points` as a hand draws it: never quite
    /// straight, `wide` in the middle and `thin` times that at its ends.
    pub(super) fn pen(&mut self, points: &[At], wide: f32, thin: f32, seed: u32) {
        let length: f32 = points.windows(2).map(|w| gap(w[0], w[1])).sum();
        let mut line = Vec::new();
        let mut gone = 0.0;
        for pair in points.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            let run = gap(a, b).max(1e-6);
            let steps = (run / 0.03).ceil().max(1.0) as usize;
            let across = [-(b[1] - a[1]) / run, (b[0] - a[0]) / run];
            for step in 0..=steps {
                if step == 0 && !line.is_empty() {
                    continue;
                }
                let t = step as f32 / steps as f32;
                let along = (gone + run * t) / length.max(1e-6);
                // It wavers most far from the points it has to meet.
                let free = (t * PI).sin() * (run * 0.35).min(0.12);
                let off = free
                    * ((along * 5.0 + chance(seed) * 6.0).sin() * 0.045
                        + (along * 13.0 + chance(seed + 1) * 6.0).sin() * 0.02);
                let press = thin + (1.0 - thin) * (along * PI).sin().max(0.0).sqrt();
                let press = press * (1.0 + 0.12 * (along * 17.0 + chance(seed + 2) * 6.0).sin());
                line.push((
                    [
                        a[0] + (b[0] - a[0]) * t + across[0] * off,
                        a[1] + (b[1] - a[1]) * t + across[1] * off,
                    ],
                    wide * press,
                ));
            }
            gone += run;
        }
        self.trace(&line);
    }

    /// A pen line at height `y` that runs the whole sheet round and
    /// meets itself.
    pub(super) fn course(&mut self, y: f32, wide: f32, seed: u32) {
        let long = self.long();
        let turn = TAU / long;
        let steps = (long / 0.03).ceil() as usize;
        let line: Vec<(At, f32)> = (0..=steps)
            .map(|step| {
                let x = long * step as f32 / steps as f32;
                let wave = |times: f32, n: u32| (x * turn * times + chance(seed + n) * 6.0).sin();
                let off = wave(2.0, 0) * 0.003 + wave(5.0, 1) * 0.002;
                let press = 1.0 + wave(3.0, 2) * 0.18 + wave(7.0, 3) * 0.14;
                ([x, y + off], wide * press)
            })
            .collect();
        self.trace(&line);
    }

    /// The outline of `points` in pen lines, a line to each side, over
    /// whatever was drawn there before.
    pub(super) fn block(&mut self, points: &[At], wide: f32, seed: u32) {
        self.area(points, false);
        for at in 0..points.len() {
            let next = points[(at + 1) % points.len()];
            self.pen(&[points[at], next], wide, 0.8, seed + at as u32 * 3);
        }
    }
}

/// How far `a` is from `b`.
pub(super) fn gap(a: At, b: At) -> f32 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}
