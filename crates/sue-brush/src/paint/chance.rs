//! What chance does to a brush, one dab after the other.
//!
//! On its way from the pen a value that chance drives is new at every
//! point. A line that is kept to be painted again at any size
//! ([`crate::replay::track`]) cannot be kept so: all of its points would
//! have to be. It is made without that chance ([`calm`]), and every dab
//! rolls its own here, by its number, so the same dab is the same one
//! however large the line is painted and however few points it has.

use std::borrow::Cow;

use sue_model::BrushPreset;
use sue_model::brush::{Binding, input, param};

use super::key;
use super::plan::Point;
use crate::math::chance;

/// The channel of the one roll a dab has for all of these.
const ROLL: u64 = 0x5245_4C4F;

/// Where a point has a value.
type Place = fn(&mut Point) -> &mut f32;

/// One value, what drives it and how far it may go.
type Does = (Place, Binding, Option<(f32, f32)>);

/// The values of a brush that chance drives, and how.
#[derive(Clone, Debug)]
pub(super) struct Chance {
    does: Vec<Does>,
}

impl Chance {
    /// That of `preset`, if anything of it is left to chance.
    pub fn of(preset: &BrushPreset) -> Option<Self> {
        let rolled = || preset.dynamics.iter().filter(|binding| rolls(binding));
        rolled().next()?;
        let registry = super::registry();
        let does = rolled()
            .filter_map(|binding| {
                let range = registry
                    .param(&binding.param)
                    .filter(|_| binding.param != param::ANGLE)
                    .map(|def| (def.min, def.max));
                Some((place(&binding.param)?, binding.clone(), range))
            })
            .collect();
        Some(Self { does })
    }

    /// `point` as the dab `number` of the stroke `seed` has it.
    pub fn roll(&self, seed: u64, number: u64, mut point: Point) -> Point {
        let share = chance(seed, number, ROLL);
        for (place, binding, range) in &self.does {
            let value = place(&mut point);
            *value = binding.apply(*value, share);
            if let Some((min, max)) = range {
                *value = value.clamp(*min, *max);
            }
        }
        point
    }
}

/// Whether `binding` gives a value anew at every point.
fn rolls(binding: &Binding) -> bool {
    binding.on && binding.input == input::RANDOM
}

/// Where a point has the value of the parameter `name`.
fn place(name: &str) -> Option<Place> {
    Some(match name {
        param::SIZE => |p| &mut p.size,
        param::OPACITY | param::FLOW | param::DENSITY => |p| &mut p.strength,
        param::HARDNESS => |p| &mut p.hardness,
        param::ASPECT => |p| &mut p.aspect,
        param::ANGLE => |p| &mut p.angle,
        param::SPACING => |p| &mut p.spacing,
        param::SCATTER => |p| &mut p.scatter,
        param::TEXTURE_STRENGTH => |p| &mut p.texture_strength,
        param::HUE => |p| &mut p.hue,
        param::SATURATION => |p| &mut p.saturation,
        param::LUMINOSITY => |p| &mut p.luminosity,
        key::PARTICLE_SIZE => |p| &mut p.particle_size,
        key::PARTICLE_DENSITY => |p| &mut p.particle_density,
        key::SPRAY_DEVIATION => |p| &mut p.deviation,
        _ => return None,
    })
}

/// `preset` without what chance does at every point.
#[must_use]
pub fn calm(preset: &BrushPreset) -> Cow<'_, BrushPreset> {
    if !preset.dynamics.iter().any(rolls) {
        return Cow::Borrowed(preset);
    }
    let mut calm = preset.clone();
    calm.dynamics.retain(|binding| !rolls(binding));
    Cow::Owned(calm)
}
