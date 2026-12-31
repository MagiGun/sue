//! How far from the pen's way a stroke's paint can land, told from the
//! brush alone: which strokes an edit may have to paint again, without
//! painting them to find out.

use sue_model::BrushPreset;
use sue_model::brush::param;

use crate::paint::{Behaviours, key, registry};

/// The most `name` gets in `preset`, whatever the pen does, starting
/// from its value divided by `share`.
fn most(preset: &BrushPreset, name: &str, share: f32) -> f32 {
    let registry = registry();
    let base = registry.value(preset, name).unwrap_or(0.0) / share;
    let (mut low, mut high) = (base, base);
    for binding in preset.bindings(name).filter(|binding| binding.on) {
        let ends = [low, high];
        (low, high) = (f32::INFINITY, f32::NEG_INFINITY);
        for step in 0..=64_u8 {
            for end in ends {
                let value = binding.apply(end, f32::from(step) / 64.0);
                low = low.min(value);
                high = high.max(value);
            }
        }
    }
    // A curve may bulge a little between two of the steps.
    let high = high.max(high + (high - low) * 0.05);
    let high = registry
        .param(name)
        .map_or(high, |def| high.clamp(def.min, def.max));
    if high.is_finite() { high } else { 0.0 }
}

/// How many layer pixels from the box around its samples a stroke of
/// `preset` can lay paint, drawn at `scale` screen points a layer pixel
/// with its samples at most `apart` pixels from one to the next.
/// `texels` is the longer side of its tip picture (of the smallest, when
/// it has several), 0 for a round tip.
///
/// Never too little; a stroke seldom fills it.
#[must_use]
pub fn reach(preset: &BrushPreset, texels: u32, scale: f32, apart: f32) -> f32 {
    let on_screen = preset.size_on_screen && scale.is_finite() && scale > 0.0;
    let size = most(preset, param::SIZE, if on_screen { scale } else { 1.0 }).max(0.0);
    let behaviours = Behaviours::from_preset(preset);
    // The widest thing it stamps.
    let mark = behaviours.spray.map_or(size, |spray| {
        let particle = most(preset, key::PARTICLE_SIZE, 1.0).max(spray.size);
        size.max(if spray.linked {
            particle * size
        } else {
            particle
        })
    });
    // A tip turned any way, and what reading its picture spreads.
    let tip = mark * std::f32::consts::FRAC_1_SQRT_2
        + 3.0
        + if texels > 0 {
            mark / texels as f32
        } else {
            0.0
        };
    let scatter = most(preset, param::SCATTER, 1.0).max(0.0) * size;
    let edge = behaviours.watercolor.map_or(0.0, |edge| {
        let part = |v: f32| {
            if v.is_finite() {
                v.clamp(0.0, 200.0)
            } else {
                0.0
            }
        };
        2.0 * (part(edge.range).ceil() + part(edge.blur).ceil()) + 1.0
    });
    // A band runs on past a hook at its ends, a flick past its lift.
    let on = (size * 0.1).max(10.0)
        + if preset.input.flick {
            (size * 4.0 + 16.0).min(120.0)
        } else {
            0.0
        };
    // The curve through samples far apart swings out between them.
    let swing = if apart.is_finite() { apart * 0.25 } else { 0.0 };
    tip + scatter + edge + on + swing
}
