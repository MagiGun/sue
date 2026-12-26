//! Paint held by the bristles. A split load carries two independent
//! mixtures, each picking up from its own side of the moving tip.

use sue_model::BrushPreset;

use super::{LOCAL_MIX, PICKUP_BOOST, Planned, Wet, unit};
use crate::paint::key;

/// A wet brush loaded with the main and sub colors. Without this setting
/// the whole tip shares one reservoir, including when replaying a stroke.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SplitLoad {
    /// Width of the transition as a share of the tip. Zero is a hard edge.
    pub softness: f32,
    /// Degrees from the tip's own orientation. At zero the main color
    /// sits above the sub color before the tip turns.
    pub angle: f32,
}

impl Default for SplitLoad {
    fn default() -> Self {
        Self {
            softness: 0.35,
            angle: 0.0,
        }
    }
}

impl SplitLoad {
    #[must_use]
    pub fn of_preset(preset: &BrushPreset) -> Option<Self> {
        let softness = preset.value(key::SPLIT_LOAD).filter(|v| v.is_finite())?;
        let angle = preset
            .value(key::LOAD_ANGLE)
            .filter(|v| v.is_finite())
            .unwrap_or(0.0);
        Some(Self {
            softness: unit(softness),
            angle: angle.clamp(-180.0, 180.0),
        })
    }

    pub fn write(preset: &mut BrushPreset, load: Option<Self>) {
        if let Some(load) = load {
            preset.set(key::SPLIT_LOAD, unit(load.softness));
            preset.set(key::LOAD_ANGLE, load.angle.clamp(-180.0, 180.0));
        } else if preset.unset(key::SPLIT_LOAD).is_some() {
            preset.unset(key::LOAD_ANGLE);
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Secondary {
    pub color: [f32; 3],
    pub reservoir: Reservoir,
    normal: [f32; 2],
    softness: f32,
}

impl Secondary {
    pub fn new(load: SplitLoad, color: [f32; 3]) -> Self {
        let (cos, sin) = crate::math::cos_sin(load.angle);
        Self {
            color: color.map(unit),
            reservoir: Reservoir::default(),
            normal: [-sin, cos],
            softness: load.softness,
        }
    }

    pub fn seam(&self, dab: &Planned) -> Seam {
        // Project the tip's own coordinate system into the layer once per
        // dab. A hard seam still has one pixel of antialiasing.
        let [mut x, mut y] = self.normal;
        y /= dab.aspect.clamp(0.01, 1.0);
        if dab.flip[0] {
            x = -x;
        }
        if dab.flip[1] {
            y = -y;
        }
        let width = (2.0 * dab.disc.radius * self.softness).max((x * x + y * y).sqrt());
        let (c, s) = (dab.turn.cos(), dab.turn.sin());
        Seam {
            center: dab.disc.at,
            slope: [(c * x - s * y) / width, (s * x + c * y) / width],
        }
    }
}

/// Both pickup and deposition use the same split at a pixel center.
#[derive(Clone, Copy, Debug)]
pub(super) struct Seam {
    center: [f32; 2],
    slope: [f32; 2],
}

impl Seam {
    #[inline]
    pub fn share(self, x: i32, y: i32) -> f32 {
        unit(
            0.5 + (x as f32 + 0.5 - self.center[0]) * self.slope[0]
                + (y as f32 + 0.5 - self.center[1]) * self.slope[1],
        )
    }
}

/// Coverage and the mean premultiplied color the leading edge met.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Pickup {
    picked: [f32; 4],
    pub weight: f32,
    met: f32,
}

impl Pickup {
    #[inline]
    pub fn add(&mut self, pixel: [f32; 4], coverage: f32, fresh: f32) {
        for (picked, channel) in self.picked.iter_mut().zip(pixel) {
            *picked += channel * fresh;
        }
        self.weight += coverage;
        self.met += fresh;
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Reservoir {
    color: Option<[f32; 4]>,
    /// Share of the original pigment left after pickup and replenishment.
    own_share: f32,
}

impl Reservoir {
    /// Returns the paint for this dab and the share of its original
    /// pigment. The mixture left on the bristles feeds the next dab.
    /// Empty pixels do not dilute a loaded brush. A blender drags transparency.
    pub fn mix(
        &mut self,
        contact: Pickup,
        wet: Wet,
        loaded: bool,
        color: [f32; 3],
        refill: f32,
        direct: f32,
    ) -> ([f32; 4], f32) {
        let fresh = if contact.weight > 0.0 {
            contact.met / contact.weight
        } else {
            0.0
        };
        let mut picked = if contact.met > 0.0 {
            contact.picked.map(|v| v / contact.met)
        } else {
            [0.0; 4]
        };
        let mut take = wet.pickup * (1.0 - wet.stretch) * (fresh * PICKUP_BOOST).min(1.0);
        if loaded {
            if picked[3] > 0.0 {
                take *= unit(picked[3]);
                picked = picked.map(|v| v / picked[3]);
            } else {
                take = 0.0;
            }
        }
        let own = [color[0], color[1], color[2], 1.0];
        let reservoir = match self.color {
            None if loaded => {
                // Land with fresh paint. The first dab mixes locally on
                // contact, and the bristles carry part of that contact
                // onward. A broad tip can cover all the paint at an edge
                // before its leading rim meets any more of it.
                let touched = take * LOCAL_MIX;
                self.own_share = 1.0 - touched;
                self.color = Some(std::array::from_fn(|k| {
                    own[k] + (picked[k] - own[k]) * touched
                }));
                return (own, 1.0);
            }
            None => picked,
            Some(r) => {
                let carried: [f32; 4] = std::array::from_fn(|k| r[k] + (picked[k] - r[k]) * take);
                self.own_share *= 1.0 - take;
                self.own_share += (1.0 - self.own_share) * refill;
                std::array::from_fn(|k| carried[k] + (own[k] - carried[k]) * refill)
            }
        };
        self.color = Some(reservoir);
        let paint = std::array::from_fn(|k| reservoir[k] + (own[k] - reservoir[k]) * direct);
        (paint, self.own_share + (1.0 - self.own_share) * direct)
    }
}
