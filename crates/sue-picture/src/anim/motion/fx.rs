//! Timeline Effects. The order and bypass switches belong to the layer,
//! its channel keys to the same Animation as its motion. FrameView carries
//! only the sampled settings, so identical holds share a prepared frame.

use super::{Ease, KEYFRAMES, keyframes_on};
use crate::{anim, depth::Depth, doc, filters::Filter};
use sue_core::{Arena, Entity, EntityId, Time, Value, txn::SetProperty};
use sue_model::{Animation, picture};

mod draft;
pub use draft::{Draft, Stage};

#[cfg(test)]
mod tests;

const ORDER: &str = "anim.fx.order";

/// Stable stage identities. Each effect can appear once in the stack.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(i64)]
pub enum Kind {
    /// Colored light around an alpha silhouette.
    Glow = 1,
    /// Colored, soft, translated alpha underneath the source.
    Shadow = 2,
    /// Premultiplied Gaussian blur.
    Blur = 3,
    /// Hue, saturation and luminosity.
    Color = 4,
}

/// A slider in its displayed units. Color channels share a single picker.
#[derive(Clone, Copy, Debug)]
pub struct Param {
    /// Name in the layer Animation.
    pub name: &'static str,
    /// Initial value for a new stage.
    pub initial: f64,
    /// Inclusive lower bound.
    pub low: f64,
    /// Inclusive upper bound.
    pub high: f64,
}

const fn knob(name: &'static str, initial: f64, low: f64, high: f64) -> Param {
    Param {
        name,
        initial,
        low,
        high,
    }
}

impl Param {
    fn checked(self, value: f64) -> f64 {
        if value.is_finite() {
            value.clamp(self.low, self.high)
        } else {
            self.initial
        }
    }
}

impl Kind {
    /// Default routing when copying keys to a layer without a stack.
    pub const ALL: [Self; 4] = [Self::Glow, Self::Shadow, Self::Blur, Self::Color];

    /// Parameters in display order, in pixels, percentages, degrees and RGB.
    #[must_use]
    pub fn params(self) -> &'static [Param] {
        const GLOW: [Param; 5] = [
            knob("fx.glow.strength", 85., 0., 200.),
            knob("fx.glow.radius", 12., 0.5, 64.),
            knob("fx.glow.red", 255., 0., 255.),
            knob("fx.glow.green", 214., 0., 255.),
            knob("fx.glow.blue", 126., 0., 255.),
        ];
        const SHADOW: [Param; 7] = [
            knob("fx.shadow.opacity", 55., 0., 100.),
            knob("fx.shadow.x", 6., -128., 128.),
            knob("fx.shadow.y", 8., -128., 128.),
            knob("fx.shadow.blur", 4., 0., 64.),
            knob("fx.shadow.red", 32., 0., 255.),
            knob("fx.shadow.green", 25., 0., 255.),
            knob("fx.shadow.blue", 57., 0., 255.),
        ];
        const BLUR: [Param; 1] = [knob("fx.blur.radius", 3., 0., 64.)];
        const COLOR: [Param; 3] = [
            knob("fx.color.hue", 0., -180., 180.),
            knob("fx.color.saturation", 15., -100., 100.),
            knob("fx.color.lightness", 0., -100., 100.),
        ];
        match self {
            Self::Glow => &GLOW,
            Self::Shadow => &SHADOW,
            Self::Blur => &BLUR,
            Self::Color => &COLOR,
        }
    }

    /// Number of numeric controls before the optional color picker.
    #[must_use]
    pub fn sliders(self) -> usize {
        self.params().len()
            - if matches!(self, Self::Glow | Self::Shadow) {
                3
            } else {
                0
            }
    }
}

/// A bounded set of filter parameters. Store the names and order in the
/// document, never the potentially large filter or its rendered pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Settings(Kind, [f32; 7]);

impl Settings {
    fn filter(self) -> Filter {
        let Self(kind, v) = self;
        let rgb = |at: usize| [v[at], v[at + 1], v[at + 2]].map(|n| n.round() as u8);
        match kind {
            Kind::Glow => Filter::Glow {
                strength: v[0] / 100.,
                radius: v[1],
                rgb: rgb(2),
            },
            Kind::Shadow => Filter::DropShadow {
                opacity: v[0] / 100.,
                dx: v[1],
                dy: v[2],
                blur: v[3],
                rgb: rgb(4),
            },
            Kind::Blur => Filter::GaussianBlur { radius: v[0] },
            Kind::Color => Filter::HueSaturation {
                hue: v[0],
                saturation: v[1] / 100.,
                luminosity: v[2] / 100.,
            },
        }
    }

    fn padding(self) -> u32 {
        // Each Gaussian is three box passes, each with radius at most
        // (2/3 of the requested radius + 1). Include the translated source.
        let blur = |radius: f32| (2. * radius).ceil() as u32 + 3;
        let Self(kind, v) = self;
        match kind {
            Kind::Glow => blur(v[1]),
            Kind::Shadow => blur(v[3]) + v[1].abs().max(v[2].abs()).ceil() as u32,
            Kind::Blur => blur(v[0]),
            Kind::Color => 0,
        }
    }
}

/// Non-neutral stages at a single point in time, in application order.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sample([Option<Settings>; 4]);

impl Sample {
    fn push(&mut self, kind: Kind, mut at: impl FnMut(usize) -> Option<f64>) {
        let mut v = [0.; 7];
        let mut any = false;
        for (i, &p) in kind.params().iter().enumerate() {
            let value = at(i);
            any |= value.is_some();
            v[i] = p.checked(value.unwrap_or(p.initial)) as f32;
        }
        // Even a Through folder needs to behave exactly as before when
        // every effect is neutral or the last key was removed externally.
        let active = if kind == Kind::Color {
            v[..3] != [0.; 3]
        } else {
            v[0] > 0.
        };
        if any
            && active
            && let Some(slot) = self.0.iter_mut().find(|s| s.is_none())
        {
            *slot = Some(Settings(kind, v));
        }
    }

    fn finish(self) -> Option<Self> {
        self.0[0].map(|_| self)
    }

    pub(crate) fn apply<S: Depth>(self, pixels: &mut [S], width: u32, height: u32) {
        for stage in self.0.into_iter().flatten() {
            stage.filter().apply(pixels, width, height, None, [0, 0]);
        }
    }

    /// A projected tile can read each preceding stage through its own
    /// source tiles. Splitting here bounds the active halo by the largest
    /// single filter while preserving the native order and RGBA8 rounding.
    pub(crate) fn split_last(mut self) -> (usize, Option<Self>, Self) {
        let at = self.0.iter().rposition(Option::is_some).unwrap_or(0);
        let mut stage = Self::default();
        stage.0[0] = self.0[at].take();
        (at, self.finish(), stage)
    }

    pub(crate) fn padding(self) -> u32 {
        self.0.into_iter().flatten().map(Settings::padding).sum()
    }
}

/// Store an ordered list of stage numbers, negative when bypassed. A
/// missing stage may still have keys pasted using the normal key clipboard.
fn routing(layer: &Entity) -> [(Kind, bool); 4] {
    let mut route = Kind::ALL.map(|kind| (kind, true));
    if let Some(Value::List(list)) = layer.property(ORDER) {
        let mut next = 0;
        for item in list.iter().take(4) {
            let Some(n) = item.as_i64() else {
                continue;
            };
            if let Some(i) = route[next..]
                .iter()
                .position(|(kind, _)| *kind as u64 == n.unsigned_abs())
            {
                route[next..=next + i].rotate_right(1);
                route[next].1 = n > 0;
                next += 1;
            }
        }
    }
    route
}

/// Layer or isolated folder suitable for a two-dimensional effect. A
/// correction needs its backdrop. Live planes composite the effect before projection.
#[must_use]
pub fn target(arena: &Arena, picture_id: EntityId, layer: EntityId) -> bool {
    let Ok(entity) = arena.get_by_id(layer) else {
        return false;
    };
    picture::picture_of(arena, layer) == Some(picture_id)
        && (crate::three::world::owner(arena, layer).is_none()
            || crate::three::world::is_live_plane(arena, layer))
        && (doc::is_folder(arena, layer)
            || picture::LayerKind::of(entity) == picture::LayerKind::Raster
            || matches!(
                entity.class(),
                doc::FILL_LAYER | doc::GRADIENT_LAYER | doc::MATERIAL_LAYER
            ))
}

/// Sample only the native curves. Neutral stacks cost no isolated pass.
pub(crate) fn sample(layer: &Entity, time: Time) -> Option<Sample> {
    if !keyframes_on(layer) {
        return None;
    }
    let animation = layer.ext::<Animation>()?;
    if layer.property(ORDER).is_none()
        && !animation
            .channels()
            .any(|(name, _)| name.starts_with("fx."))
    {
        return None;
    }
    let mut out = Sample::default();
    for (kind, enabled) in routing(layer) {
        if enabled {
            out.push(kind, |i| {
                animation.channel(kind.params()[i].name)?.sample(time)
            });
        }
    }
    out.finish()
}
