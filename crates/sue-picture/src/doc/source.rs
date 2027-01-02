//! What a layer's pixels are drawn from: the lines of a vector layer, the
//! place and size of words, effect lines, frames and balloons, and the
//! widths of borders and effects. When the canvas changes, these change
//! with the pixels, so an edit draws them again where they were.

use sue_core::txn::{SetExtension, SetProperty};
use sue_core::{Arena, Entity, EntityId, Value};

use super::convert::move_shapes;
use super::{Edit, TEXT, comic, raster};
use crate::manga::{self, EffectLines, style};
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
    if let Some(mut panels) = comic::panels(arena, layer) {
        for [x, y] in panels.iter_mut().flatten() {
            (*x, *y) = (place(*x, 0), place(*y, 1));
        }
        let panels = manga::encode_panels(&panels);
        edit = edit.then(SetProperty::new(layer, manga::PANELS, panels));
    }
    if let Some(shapes) = text(manga::SHAPES) {
        let shapes = move_shapes(shapes, place);
        edit = edit.then(SetProperty::new(layer, manga::SHAPES, shapes));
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
    if entity.property(style::STYLES).is_some() {
        let count = comic::panels(arena, layer).map_or(0, |panels| panels.len());
        let mut styles = style::read(entity, count);
        for style in &mut styles {
            style.width *= wide;
        }
        edit = edit.then(SetProperty::new(
            layer,
            style::STYLES,
            style::encode(&styles),
        ));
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

/// The middle of the words of text layer `entity`, in its own pixels.
pub(super) fn middle_of_words(entity: &Entity) -> Option<[f32; 2]> {
    if entity.class() != TEXT {
        return None;
    }
    let area: Vec<f32> = entity
        .property("text.box")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .split(',')
        .filter_map(|number| number.trim().parse().ok())
        .collect();
    if let [x0, y0, x1, y1] = area[..] {
        return Some([(x0 + x1) / 2.0, (y0 + y1) / 2.0]);
    }
    let number = |key: &str| entity.property(key).and_then(Value::as_f64);
    Some([number("text.x")? as f32, number("text.y")? as f32])
}

/// `edit` followed by turning or mirroring what else `layer` is drawn
/// from, as `point` turns or mirrors the layer's own pixels. Words are
/// drawn upright: they keep their middle.
pub(super) fn source_turned(
    arena: &Arena,
    layer: EntityId,
    mut edit: Edit,
    point: impl Fn([f32; 2]) -> [f32; 2],
) -> Edit {
    let Ok(entity) = arena.get_by_id(layer) else {
        return edit;
    };
    let text = |key: &str| entity.property(key).and_then(Value::as_str);
    if let Some(mut lines) = text(manga::EFFECT_SPEC).and_then(EffectLines::decode) {
        (lines.a, lines.b) = (point(lines.a), point(lines.b));
        edit = edit.then(SetProperty::new(layer, manga::EFFECT_SPEC, lines.encode()));
    }
    if let Some(panels) = text(manga::PANELS) {
        let mut panels = manga::decode_panels(panels);
        for corner in panels.iter_mut().flatten() {
            *corner = point(*corner);
        }
        edit = edit.then(SetProperty::new(
            layer,
            manga::PANELS,
            manga::encode_panels(&panels),
        ));
    }
    if let Some(shapes) = text(manga::SHAPES) {
        let shapes: Vec<_> = manga::decode_shapes(shapes)
            .iter()
            .map(|shape| shape.mapped(&point))
            .collect();
        edit = edit.then(SetProperty::new(
            layer,
            manga::SHAPES,
            manga::encode_shapes(&shapes),
        ));
    }
    if entity.class() != TEXT {
        return edit;
    }
    if let Some(path) = text("text.path").filter(|path| !path.is_empty()) {
        let numbers: Vec<f32> = path
            .split([',', ';'])
            .filter_map(|number| number.trim().parse().ok())
            .collect();
        let points: Vec<String> = numbers
            .as_chunks::<2>()
            .0
            .iter()
            .map(|at| point(*at))
            .map(|[x, y]| format!("{x},{y}"))
            .collect();
        edit = edit.then(SetProperty::new(layer, "text.path", points.join(";")));
    }
    let Some(middle) = middle_of_words(entity) else {
        return edit;
    };
    let to = point(middle);
    let by = [to[0] - middle[0], to[1] - middle[1]];
    for (key, axis) in [("text.x", 0), ("text.y", 1)] {
        if let Some(at) = entity.property(key).and_then(Value::as_f64) {
            edit = edit.then(SetProperty::new(layer, key, at + f64::from(by[axis])));
        }
    }
    if let Some(area) = text("text.box") {
        let area = numbers_with(area, |value, axis| value + by[axis % 2]);
        edit = edit.then(SetProperty::new(layer, "text.box", area));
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
