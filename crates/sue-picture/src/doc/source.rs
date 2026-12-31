//! What a layer's pixels are drawn from: the lines of a vector layer, the
//! place and size of words, effect lines, frames and balloons, and the
//! widths of borders and effects. When the canvas changes, these change
//! with the pixels, so an edit draws them again where they were.

use sue_core::txn::{SetExtension, SetProperty};
use sue_core::{Arena, EntityId, Value};

use super::convert::move_shapes;
use super::{Edit, TEXT, raster};
use crate::manga::{self, EffectLines};
use crate::vector::transform::{Mapping, geometry};
use crate::vector::{self, corners};

/// `edit` followed by carrying the lines of vector layer `layer`, with
/// their brushes and symmetry, to where `point` takes the layer's own
/// pixels: moved, scaled, turned by quarters or mirrored.
pub(super) fn lines_carried(
    arena: &Arena,
    layer: EntityId,
    edit: Edit,
    point: impl Fn([f32; 2]) -> [f32; 2],
) -> Edit {
    if !vector::is_vector(arena, layer) {
        return edit;
    }
    let Some(pixels) = raster(arena, layer) else {
        return edit;
    };
    let from = [0.0, 0.0, pixels.width() as f32, pixels.height() as f32];
    let kept = vector::geometry(arena, layer);
    let lines = vector::lines(&kept);
    let all: Vec<usize> = (0..lines.len()).collect();
    let carried = Mapping::new(from, corners(from).map(point), true)
        .and_then(|map| map.project(&lines, &all, false).ok())
        .and_then(|lines| geometry(&kept, &lines, &[]));
    match carried {
        Some(carried) => edit.then(SetExtension::set(layer, carried)),
        None => edit,
    }
}

/// `edit` followed by carrying what else `layer` is drawn from: moved by
/// `shift`, then scaled by `scale`.
pub(super) fn source_carried(
    arena: &Arena,
    layer: EntityId,
    mut edit: Edit,
    shift: [f32; 2],
    scale: [f32; 2],
) -> Edit {
    let Ok(entity) = arena.get_by_id(layer) else {
        return edit;
    };
    let wide = (scale[0] * scale[1]).sqrt();
    if shift == [0.0, 0.0] && scale == [1.0, 1.0] {
        return edit;
    }
    let number = |key: &str| entity.property(key).and_then(Value::as_f64);
    let text = |key: &str| entity.property(key).and_then(Value::as_str);
    let place = |value: f32, axis: usize| (value + shift[axis % 2]) * scale[axis % 2];
    if entity.class() == TEXT {
        for (key, axis) in [("text.x", 0), ("text.y", 1)] {
            if let Some(at) = number(key) {
                edit = edit.then(SetProperty::new(
                    layer,
                    key,
                    f64::from(place(at as f32, axis)),
                ));
            }
        }
        for key in ["text.path", "text.box"] {
            if let Some(points) = text(key) {
                edit = edit.then(SetProperty::new(layer, key, numbers_with(points, place)));
            }
        }
    }
    if let Some(mut lines) = text(manga::EFFECT_SPEC).and_then(EffectLines::decode) {
        for at in [&mut lines.a, &mut lines.b] {
            *at = [place(at[0], 0), place(at[1], 1)];
        }
        lines.line *= wide;
        edit = edit.then(SetProperty::new(layer, manga::EFFECT_SPEC, lines.encode()));
    }
    for key in [manga::PANELS, manga::SHAPES] {
        if let Some(shapes) = text(key) {
            edit = edit.then(SetProperty::new(
                layer,
                key,
                move_shapes(shapes, shift, scale),
            ));
        }
    }
    if (wide - 1.0).abs() < f32::EPSILON {
        return edit;
    }
    // Sizes and widths in pixels.
    for key in ["text.size", manga::BORDER, manga::GUTTER, manga::LINE] {
        if let Some(size) = number(key) {
            edit = edit.then(SetProperty::new(layer, key, f64::from(size as f32 * wide)));
        }
    }
    // The size Fit Text to Balloon was given and the one it found, then
    // its line breaks.
    if let Some(fit) = text("text.fit") {
        let (sizes, breaks) = fit.split_once(';').unwrap_or((fit, ""));
        let mut sizes = numbers_with(sizes, |value, _| value * wide);
        if !breaks.is_empty() {
            sizes.push(';');
            sizes.push_str(breaks);
        }
        edit = edit.then(SetProperty::new(layer, "text.fit", sizes));
    }
    for (key, value) in crate::effects::scaled(entity, f64::from(wide)) {
        edit = edit.then(SetProperty::new(layer, key, value));
    }
    edit
}

/// `text`, groups of numbers apart by `;` and in them by `,`, each number
/// changed by `change`, which is also told how many come before it in its
/// group.
fn numbers_with(text: &str, change: impl Fn(f32, usize) -> f32) -> String {
    let group = |group: &str| {
        let numbers = group.split(',').enumerate();
        numbers
            .map(|(index, number)| match number.trim().parse::<f32>() {
                Ok(value) => change(value, index).to_string(),
                Err(_) => number.to_owned(),
            })
            .collect::<Vec<_>>()
            .join(",")
    };
    text.split(';').map(group).collect::<Vec<_>>().join(";")
}
