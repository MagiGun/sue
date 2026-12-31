//! A fan of hairs in the moving frame of the tip. Each bundle holds a
//! different amount of pigment. Its path bends with the pen and the hairs
//! draw together or separate along the mark. Nothing is sampled from
//! canvas coordinates or the event count, so pauses and worker splits do
//! not reset the fan.

use super::math::{chance, smoothstep, unit};
use crate::raster::{Places, RUN, Run, Turn};

/// What the planner carries to a stamp. Distance is in original brush
/// diameters, independent of the pressure and taper of the current dab.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bristles {
    pub(super) seed: u64,
    pub(super) distance: f32,
    pub(super) pressure: f32,
    pub(super) lean: f32,
    pub(super) amount: f32,
    /// How many times as large as it was drawn the dab is painted.
    pub(super) by: f32,
}

const BINS: usize = 64;

/// Sample across the fan once per dab. The sweep is smooth along a
/// stroke, but resolves individual hairs across it. Reduce separation
/// on a fine point so one channel cannot erase an entire eyelash.
#[derive(Clone, Copy, Debug)]
pub(super) struct Fan {
    reach: [u8; BINS + 1],
    width: f32,
    skew: f32,
    spread: f32,
    trim: f32,
}

impl Bristles {
    pub(super) fn fan(self, radius: f32) -> Option<Fan> {
        let split = self.amount * smoothstep(1.8, 12.0, radius / self.by);
        if split <= 0.0 || !radius.is_finite() {
            return None;
        }
        // One stable fingerprint per load. Changes along the stroke
        // interpolate between stations, rather than changing every dab.
        let phase = self.distance * 0.52;
        let station = phase.floor() as u64;
        let t = smoothstep(0.0, 1.0, phase.fract());
        let load = |bundle: u64| {
            let a = chance(self.seed, station, 128 + bundle);
            let b = chance(self.seed, station.saturating_add(1), 128 + bundle);
            a + (b - a) * t
        };
        let relax = 1.0 - self.pressure;
        // A fresh load holds the bundles together. They settle outwards
        // over the first brush width, as they do when pressure increases.
        // Limit lateral flutter once the fan has reached its full width.
        let gathered = 1.0 - smoothstep(0.1, 1.45, self.distance);
        let spread = split * (0.15 * relax + 0.31 * gathered + 0.07 * (load(120) - 0.5));
        let skew = split
            * (0.14 * self.lean
                + 0.16 * (chance(self.seed, 0, 126) - 0.5)
                + 0.105 * (load(121) - 0.5));
        // A held pen does not drain the ink. Each bundle loses contact
        // sooner near the sides or on the side raised by a tilt.
        let spent = self.distance / (self.distance + 5.0);
        let dry = 0.15 * relax + 0.18 * spent + 0.28 * split;
        let mut reach = [0; BINS + 1];
        let mut last = load(0);
        let mut next = load(1);
        for (i, out) in reach.iter_mut().enumerate() {
            let v = i as f32 * (2.0 / BINS as f32) - 1.0;
            if i != 0 && i % 4 == 0 {
                last = next;
                next = load((i / 4 + 1) as u64);
            }
            let bundle = last + (next - last) * ((i % 4) as f32 / 4.0);
            let strand = chance(self.seed, i as u64, 125);
            let deposit =
                0.44 * bundle + 0.36 * strand + 0.20 * load(20 + i as u64) - dry - 0.24 * v * v
                    + 0.12 * self.lean * v;
            let gap = 1.0 - smoothstep(-0.13, 0.11, deposit);
            let room = unit(1.2 * split);
            *out = (255.0 * unit(1.0 - gap * room) + 0.5) as u8;
        }
        // Resolve fine gaps over a pixel before rotating the tip. Without
        // this footprint a thin strand can alternate between black and
        // transparent samples as a curved contour crosses the pixel grid.
        let window = (BINS as f32 * 0.53 / radius).clamp(0.0, 6.0);
        if window > 0.5 {
            let source = reach;
            let half = window.ceil() as usize;
            for (i, out) in reach.iter_mut().enumerate() {
                let lo = i.saturating_sub(half);
                let hi = (i + half).min(BINS);
                let mut sum = 0.0;
                let mut mass = 0.0;
                for (j, sample) in source[lo..=hi].iter().enumerate() {
                    let weight = (window + 0.5 - i.abs_diff(lo + j) as f32).max(0.0);
                    sum += f32::from(*sample) * weight;
                    mass += weight;
                }
                *out = (sum / mass + 0.5) as u8;
            }
        }
        Some(Fan {
            reach,
            width: radius,
            skew,
            spread,
            trim: split * (0.24 + 0.35 * relax),
        })
    }
}

impl Fan {
    /// [`Self::contact`] of the pixels at the columns `x` of the row at
    /// `y`: bit for bit the same, with only the hairs looked up one by
    /// one.
    #[inline]
    pub(super) fn contacts(&self, x: &Run, y: f32, center: [f32; 2], turn: Turn) -> Places {
        let (c, s) = (turn.cos(), turn.sin());
        let dy = y - center[1];
        let (mut v, mut index) = ([0.0; RUN], [0.0; RUN]);
        for i in 0..RUN {
            v[i] = ((c * dy - s * (x[i] - center[0])) / self.width).clamp(-1.0, 1.0);
            index[i] = (1.0 + v[i]) * (BINS as f32 * 0.5);
        }
        let mut share = [0.0; RUN];
        for i in 0..RUN {
            let k = (index[i] as usize).min(BINS - 1);
            let (a, b) = (f32::from(self.reach[k]), f32::from(self.reach[k + 1]));
            share[i] = (a + (b - a) * (index[i] - k as f32)) / 255.0;
        }
        let mut places = Places::straight(x, y);
        for i in 0..RUN {
            let side = self.width * (1.0 - v[i] * v[i]) * (self.skew + self.spread * v[i]);
            let length = (c * (x[i] - center[0]) + s * dy) * self.trim * (1.0 - share[i]);
            places.x[i] = x[i] + c * length - s * side;
            places.y[i] = y + s * length + c * side;
        }
        places.share = share;
        places
    }

    /// Bend the contact in the transverse direction. Receding hairs
    /// leave less color and have shorter tips at both ends of a mark.
    /// The original bounding box remains sufficient.
    #[inline]
    pub(super) fn contact(&self, p: [f32; 2], center: [f32; 2], turn: Turn) -> ([f32; 2], f32) {
        let (c, s) = (turn.cos(), turn.sin());
        let (dx, dy) = (p[0] - center[0], p[1] - center[1]);
        let v = ((c * dy - s * dx) / self.width).clamp(-1.0, 1.0);
        let index = (1.0 + v) * (BINS as f32 * 0.5);
        let i = (index as usize).min(BINS - 1);
        let a = f32::from(self.reach[i]);
        let b = f32::from(self.reach[i + 1]);
        let deposit = (a + (b - a) * (index - i as f32)) / 255.0;
        let side = self.width * (1.0 - v * v) * (self.skew + self.spread * v);
        let length = (c * dx + s * dy) * self.trim * (1.0 - deposit);
        (
            [p[0] + c * length - s * side, p[1] + s * length + c * side],
            deposit,
        )
    }
}
