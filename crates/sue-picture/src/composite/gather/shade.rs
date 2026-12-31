//! Generated shadows, and corrections clipped to a drawing, modify its
//! RGB before it touches the backdrop. A temporary compositor group
//! isolates the drawing and its lights without allocating a raster or
//! changing the document stack.

use sue_core::{Arena, Entity, Value};
use sue_model::{
    BlendMode,
    picture::{LayerKind, LayerStyle},
};

use super::{Layer, Source};

#[cfg(test)]
mod tests;

/// Only a generated raster or a correction immediately over its clipping
/// base (or its other lights). If the artist changes the blend, unclips it or
/// moves it past an ordinary clip, keep the usual stack semantics.
pub(super) fn on_base(
    arena: &Arena,
    entity: &Entity,
    style: LayerStyle,
    below: Option<&Layer<'_>>,
) -> bool {
    let correction = entity.class() == crate::doc::CORRECTION;
    let light = matches!(entity.property("shade.version"), Some(Value::Int(1)))
        && style.blend == crate::shading::layer::blend(entity)
        && LayerKind::of(entity) == LayerKind::Raster;
    if !style.clip || !(correction || light) {
        return false;
    }
    let Some(base) = below else { return false };
    if base.style.clip || matches!(base.source, Source::Correction(_)) {
        return false;
    }
    // More than one light, including a hidden earlier variation, uses
    // the same group. Its first member is the original clipping base.
    let id = match (&base.source, base.id) {
        (Source::Group(members), None)
            if members[1..]
                .iter()
                .all(|member| member.shade || matches!(member.source, Source::Correction(_))) =>
        {
            members.first().and_then(|layer| layer.id)
        }
        (_, id) => id,
    };
    id.is_some_and(|id| {
        (correction || entity.property("shade.source").and_then(Value::as_entity) == Some(id))
            && crate::doc::folder_of(arena, id) == crate::doc::folder_of(arena, entity.id())
    })
}

pub(super) fn push<'a>(stack: &mut Vec<Layer<'a>>, mut light: Layer<'a>) {
    if !light.shade {
        stack.push(light);
        return;
    }
    // In the group there is only the drawing, so a correction is an
    // ordinary one there.
    if matches!(light.source, Source::Correction(_)) {
        light.shade = false;
        light.style.clip = false;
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
