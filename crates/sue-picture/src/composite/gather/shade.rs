//! Generated shadows modify a drawing's RGB before it touches the
//! backdrop. A temporary compositor group isolates the drawing and its
//! lights without allocating a raster or changing the document stack.

use sue_core::{Arena, Entity, Value};
use sue_model::{
    BlendMode,
    picture::{LayerKind, LayerStyle},
};

use super::{Layer, Source};

#[cfg(test)]
mod tests;

/// Only a generated Multiply raster immediately over its clipping base
/// (or its other lights). If the artist changes the blend, unclips it or
/// moves it past an ordinary clip, keep the usual stack semantics.
pub(super) fn on_base(
    arena: &Arena,
    entity: &Entity,
    style: LayerStyle,
    below: Option<&Layer<'_>>,
) -> bool {
    if !style.clip
        || style.blend != BlendMode::Multiply
        || !matches!(entity.property("shade.version"), Some(Value::Int(1)))
        || LayerKind::of(entity) != LayerKind::Raster
    {
        return false;
    }
    let Some(base) = below else { return false };
    if base.style.clip || matches!(base.source, Source::Correction(_)) {
        return false;
    }
    // More than one light, including a hidden earlier variation, uses
    // the same group. Its first member is the original clipping base.
    let id = match (&base.source, base.id) {
        (Source::Group(members), None) => members.first().and_then(|layer| layer.id),
        (_, id) => id,
    };
    id.is_some_and(|id| {
        entity.property("shade.source").and_then(Value::as_entity) == Some(id)
            && crate::doc::folder_of(arena, id) == crate::doc::folder_of(arena, entity.id())
    })
}

pub(super) fn push<'a>(stack: &mut Vec<Layer<'a>>, light: Layer<'a>) {
    if !light.shade {
        stack.push(light);
        return;
    }
    // on_base only marks a light when that drawing has been gathered.
    let Some(mut base) = stack.pop() else {
        stack.push(light);
        return;
    };
    if base.id.is_none()
        && let Source::Group(members) = &mut base.source
    {
        members.push(light);
        stack.push(base);
        return;
    }
    // The base's mask, opacity, effects and live stroke stay on its own
    // row. Only its blend with the backdrop moves outside the group.
    let style = LayerStyle {
        visible: base.style.visible,
        blend: base.style.blend,
        ..LayerStyle::default()
    };
    base.style.blend = BlendMode::Normal;
    stack.push(Layer::new(Source::Group(vec![base, light]), style));
}
