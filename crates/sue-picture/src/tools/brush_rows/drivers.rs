//! Input bindings on a saved brush that have no field on the legacy tip.

use super::{Binding, BrushPreset, Combine, input, param};

/// The tip text only describes a few pen inputs. Keep the rest on the sub
/// tool so changing its name, size or tool group cannot discard them. A
/// brush with a custom chain still paints with that chain.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Drivers(Vec<Binding>);

impl Drivers {
    fn manages(binding: &Binding) -> bool {
        binding.param != param::ASPECT && !sue_brush::presets::legacy_says(binding)
    }

    pub(super) fn of_preset(preset: &BrushPreset) -> Self {
        Self(
            preset
                .dynamics
                .iter()
                .filter(|b| Self::manages(b))
                .cloned()
                .collect(),
        )
    }

    /// Replace only bindings owned by these rows. Base presets, including a
    /// built-in with the same name, can already carry some of them.
    pub fn apply(&self, preset: &mut BrushPreset, round_mask: bool) {
        let accepts = |b: &Binding| {
            Self::manages(b)
                && (!round_mask || matches!(b.param.as_str(), param::FLOW | param::DENSITY))
        };
        if self
            .0
            .iter()
            .filter(|b| accepts(b))
            .eq(preset.dynamics.iter().filter(|b| accepts(b)))
        {
            return;
        }
        preset.dynamics.retain(|b| !accepts(b));
        preset
            .dynamics
            .extend(self.0.iter().filter(|b| accepts(b)).cloned());
    }

    /// Simple controls can faithfully edit a single multiplier per input.
    /// A compound chain stays intact when the user changes the base slider.
    #[must_use]
    pub fn controls(&self, key: &str) -> Option<crate::brush::Dynamics> {
        use sue_model::Response;
        let mut d = crate::brush::Dynamics::NONE;
        let mut seen = [false; 4];
        for b in self.0.iter().filter(|b| b.param == key) {
            if b.combine != Combine::Multiply || b.max != 1.0 || !(0.0..=1.0).contains(&b.min) {
                return None;
            }
            let index = match b.input.as_str() {
                input::PRESSURE => {
                    d.pressure = b.on;
                    d.pressure_min = b.min;
                    d.pressure_curve = b.curve;
                    0
                }
                input::SPEED => {
                    d.velocity = b.on;
                    d.velocity_min = b.min;
                    d.velocity_curve = b.curve;
                    1
                }
                input::TILT => {
                    d.tilt = b.on;
                    d.tilt_min = b.min;
                    d.tilt_curve = b.curve;
                    2
                }
                input::RANDOM if b.curve == Response::LINEAR => {
                    d.random = b.on;
                    d.random_min = b.min;
                    3
                }
                _ => return None,
            };
            if std::mem::replace(&mut seen[index], true) {
                return None;
            }
        }
        Some(d)
    }

    /// Keep disabled curves and extension fields for future editing.
    pub fn update(&mut self, key: &str, d: &crate::brush::Dynamics) -> bool {
        use sue_model::Response;
        if !matches!(key, param::FLOW | param::DENSITY | param::TEXTURE_STRENGTH)
            || self.controls(key).is_none_or(|old| old == *d)
        {
            return false;
        }
        for (axis, on, min, curve) in [
            (
                input::PRESSURE,
                d.pressure,
                d.pressure_min,
                d.pressure_curve,
            ),
            (input::SPEED, d.velocity, d.velocity_min, d.velocity_curve),
            (input::TILT, d.tilt, d.tilt_min, d.tilt_curve),
            (input::RANDOM, d.random, d.random_min, Response::LINEAR),
        ] {
            if let Some(known) = self
                .0
                .iter_mut()
                .find(|b| b.param == key && b.input == axis)
            {
                known.on = on;
                known.min = min;
                known.curve = curve;
            } else if on || min > 0. || !curve.is_linear() {
                self.0.push(
                    Binding::new(key, axis)
                        .range(min, 1.)
                        .curve(curve)
                        .switched(on),
                );
            }
        }
        true
    }

    /// Speed correction is useful even with pressure-only size and opacity.
    #[must_use]
    pub fn uses_speed(&self) -> bool {
        self.0.iter().any(|b| b.on && b.input == input::SPEED)
    }
}
