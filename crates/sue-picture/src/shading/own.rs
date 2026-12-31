//! Each color's own shadows for Shading Assist. A drawing in flat colors
//! has a handful of them and a photo a great many, so a color's run is
//! worked out once and looked up from then on.

use std::collections::HashMap;

use crate::ramp::{BASE_AT, Look, Run, shadow_step};

/// How many colors are worked out from themselves. A drawing with its
/// smoothed edges stays far below; past it, colors closer than anyone can
/// see share a run and keep their own distance from it.
const EXACT: usize = 4096;

/// The places kept of a smooth shadow. Those between are mixed.
const SMOOTH: u8 = 16;

pub(super) struct Shadows {
    look: Look,
    /// How many places of a run are kept: the steps, or the smooth ones.
    places: u8,
    smooth: bool,
    /// The runs, `places` colors each, from light to dark.
    runs: Vec<[u8; 3]>,
    exact: HashMap<[u8; 3], usize>,
    /// The runs of the colors past [`EXACT`], by their six high bits a
    /// channel; 0 is none yet.
    near: Vec<u32>,
    last: ([u8; 3], usize, [i16; 3]),
}

impl Shadows {
    /// Shadows in `bands` hard steps, or smooth ones at 0.
    pub(super) fn new(look: Look, bands: u8) -> Self {
        let mut shadows = Self {
            look,
            places: if bands == 0 { SMOOTH } else { bands },
            smooth: bands == 0,
            runs: Vec::new(),
            exact: HashMap::new(),
            near: Vec::new(),
            last: ([0; 3], 0, [0; 3]),
        };
        shadows.last.1 = shadows.run([0; 3]);
        shadows.exact.insert([0; 3], 0);
        shadows
    }

    /// Works out the run of `base` and answers where it starts.
    fn run(&mut self, base: [u8; 3]) -> usize {
        let start = self.runs.len();
        let run = Run::new(base, self.look);
        for place in 1..=self.places {
            let shade = if self.smooth {
                f32::from(place) / f32::from(self.places)
            } else {
                shadow_step(place, self.places)
            };
            self.runs.push(run.at(BASE_AT * (1.0 - shade)));
        }
        start
    }

    /// The run `rgb` reads and how far it lies from that run's own color.
    fn find(&mut self, rgb: [u8; 3]) -> (usize, [i16; 3]) {
        if let Some(run) = self.exact.get(&rgb) {
            return (*run, [0; 3]);
        }
        if self.exact.len() < EXACT {
            let run = self.run(rgb);
            self.exact.insert(rgb, run);
            return (run, [0; 3]);
        }
        let shared = rgb.map(|v| v & 0xFC | 2);
        let key = rgb.iter().fold(0, |key, v| key << 6 | usize::from(v >> 2));
        if self.near.is_empty() {
            self.near = vec![0; 1 << 18];
        }
        if self.near[key] == 0 {
            self.near[key] = self.run(shared) as u32;
        }
        let away = [0, 1, 2].map(|k| i16::from(rgb[k]) - i16::from(shared[k]));
        (self.near[key] as usize, away)
    }

    /// The color `rgb` has at `shade`, over 0 to 1 (the deepest).
    pub(super) fn of(&mut self, rgb: [u8; 3], shade: f32) -> [u8; 3] {
        if self.last.0 != rgb {
            let (run, away) = self.find(rgb);
            self.last = (rgb, run, away);
        }
        let (_, start, away) = self.last;
        let run = &self.runs[start..start + usize::from(self.places)];
        let tone = |index: usize| [0, 1, 2].map(|k| i16::from(run[index][k]) + away[k]);
        let at = shade.clamp(0.0, 1.0) * f32::from(self.places);
        let color = if self.smooth {
            let below = (at as usize).min(run.len() - 1);
            let from = match below {
                0 => rgb.map(i16::from),
                _ => tone(below - 1),
            };
            let to = tone(below);
            let part = at - below as f32;
            [0, 1, 2].map(|k| from[k] + (f32::from(to[k] - from[k]) * part).round() as i16)
        } else {
            tone((at.round() as usize).clamp(1, run.len()) - 1)
        };
        color.map(|v| v.clamp(0, 255) as u8)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ramp::{ShadingRamp, apart};

    #[test]
    fn many_colors_share_runs_and_stay_close_to_their_own() {
        let look = Look::default();
        for bands in [0, 1, 3] {
            let mut shadows = Shadows::new(look, bands);
            for value in 0..EXACT as u32 + 3000 {
                let mixed = value.wrapping_mul(2_654_435_761);
                let rgb = [(mixed >> 8) as u8, (mixed >> 16) as u8, (mixed >> 24) as u8];
                for shade in [1.0, 0.0625] {
                    let at = match (bands, shade) {
                        (0, _) => shade,
                        (1, _) => 2.0 / 3.0,
                        (_, 1.0) => 1.0,
                        _ => 1.0 / 3.0,
                    };
                    let shown = shadows.of(rgb, shade);
                    let want = ShadingRamp::new(rgb, look).at(BASE_AT * (1.0 - at));
                    // Steps, and the kept places of a smooth shadow, are
                    // exact. Those between lie between their neighbors.
                    let own = (value as usize) < EXACT - 1;
                    let near = shown.iter().zip(want).all(|(a, b)| a.abs_diff(b) <= 7);
                    assert!(
                        shown == want || !own && (near || apart(shown, want) < 0.03),
                        "{value}: {rgb:?} at {at}: {shown:?}, not {want:?}"
                    );
                }
            }
            assert_eq!(shadows.exact.len(), EXACT);
        }
    }
}
