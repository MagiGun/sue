//! A material layer can show the pixels of another layer in this project.
//! Its source is a typed id. It survives the source being removed and
//! restored by a different picture's undo stack. The material's ordinary
//! image relation always points to its own embedded snapshot.

use sue_core::txn::{ReplaceComponent, SetProperty, SpawnEntity};
use sue_core::{Arena, Entity, EntityId, PixelFormat, RasterTile2D, Relation};
use sue_model::class;
use sue_model::picture::{self, LayerKind};

use super::{
    Edit, MATERIAL_IMAGE, MATERIAL_IMAGE_CLASS, MATERIAL_LAYER, Placement, new_material_layer,
    raster, size_of,
};

/// Source layer of linked artwork (`Entity`). The source supplies its
/// pixels only. Masks, appearance and placement belong to each instance.
pub const SOURCE: &str = "material.source_layer";

/// The stored source, including when that layer has gone away.
#[must_use]
pub fn source(arena: &Arena, layer: EntityId) -> Option<EntityId> {
    let entity = arena.get_by_id(layer).ok()?;
    if entity.class() != MATERIAL_LAYER {
        return None;
    }
    entity.property(SOURCE)?.as_entity()
}

/// Only concrete, ordinary RGBA8 layers can supply pixels. Never follow
/// a second reference, even if a file contains a cycle or a self-link.
#[must_use]
pub fn artwork(arena: &Arena, id: EntityId) -> Option<&RasterTile2D> {
    let entity = arena.get_by_id(id).ok()?;
    if entity.class() != class::LAYER
        || LayerKind::of(entity) != LayerKind::Raster
        || entity.property(SOURCE).is_some()
        || picture::picture_of(arena, id).is_none()
    {
        return None;
    }
    valid_image(raster(arena, id)?)
}

fn valid_image(image: &RasterTile2D) -> Option<&RasterTile2D> {
    (image.format() == PixelFormat::Rgba8 && image.width() > 0 && image.height() > 0)
        .then_some(image)
}

/// The embedded image is private to its material. An invalid edge must
/// never cause a real layer or another material's pixels to be removed
/// or overwritten.
#[must_use]
pub fn embedded(arena: &Arena, layer: EntityId) -> Option<EntityId> {
    if arena.get_by_id(layer).ok()?.class() != MATERIAL_LAYER {
        return None;
    }
    let images = arena.relations().targets(layer, MATERIAL_IMAGE);
    let [id] = images.as_slice() else {
        return None;
    };
    (arena.get_by_id(*id).ok()?.class() == MATERIAL_IMAGE_CLASS
        && arena.relations().sources(*id, MATERIAL_IMAGE) == [layer]
        && picture::picture_of(arena, *id).is_none())
    .then_some(*id)
}

/// The image actually sampled by the compositor and thumbnail caches.
#[must_use]
pub fn image_id(arena: &Arena, layer: EntityId) -> Option<EntityId> {
    if let Some(id) = source(arena, layer)
        && artwork(arena, id).is_some()
    {
        return Some(id);
    }
    let id = embedded(arena, layer)?;
    valid_image(raster(arena, id)?)?;
    Some(id)
}

/// Places the copied layer's pixels at original size in the middle of
/// `picture`. At odd sizes the corner is rounded to an integer pixel.
///
/// # Errors
/// If the source or destination is missing or the source cannot be linked.
pub fn paste(
    arena: &Arena,
    picture: EntityId,
    current: Option<EntityId>,
    from: EntityId,
) -> Result<(Edit, EntityId), String> {
    let [w, h] = size_of(arena, picture)?;
    let image = artwork(arena, from).ok_or_else(|| tr!("linked-source-invalid"))?;
    let name = arena
        .get_by_id(from)
        .map_err(|error| error.to_string())?
        .name();
    let center = |canvas: u32, side: u32| {
        (i64::from(canvas) - i64::from(side)).div_euclid(2) as f32 + side as f32 * 0.5
    };
    let place = Placement {
        at: [center(w, image.width()), center(h, image.height())],
        scale: 1.0,
        angle: 0.0,
        tile: false,
    };
    let (edit, id) = new_material_layer(arena, picture, current, name, image.clone(), place);
    Ok((edit.then(SetProperty::new(id, SOURCE, from)), id))
}

/// Changes the source, preserving the instance's mask and placement.
/// With `None`, embeds the pixels showing now and makes this material
/// independent. Reconnecting also refreshes the embedded snapshot.
///
/// # Errors
/// If the material is locked, the requested source is invalid, or there
/// are no pixels to embed. A missing image can be repaired by relinking.
pub fn reconnect(arena: &Arena, layer: EntityId, to: Option<EntityId>) -> Result<Edit, String> {
    let entity = arena.get_by_id(layer).map_err(|error| error.to_string())?;
    if super::pattern::is_pattern(entity) {
        return Err(tr!("pattern-relink-warning"));
    }
    if entity.class() != MATERIAL_LAYER || (to.is_none() && source(arena, layer).is_none()) {
        return Err(tr!("linked-select-material"));
    }
    if picture::is_locked(entity) {
        return Err(tr!("is-locked", name = entity.name()));
    }
    let image = match to {
        Some(id) => artwork(arena, id),
        None => super::material_image(arena, layer),
    }
    .ok_or_else(|| tr!("linked-source-invalid"))?;
    let (label, change) = match to {
        Some(id) => (tr!("linked-relink"), SetProperty::new(layer, SOURCE, id)),
        None => (tr!("linked-detach"), SetProperty::remove(layer, SOURCE)),
    };
    let mut edit = Edit::new(label.clone());
    if let Some(id) = embedded(arena, layer) {
        if raster(arena, id).is_none_or(|before| {
            before.tile_revisions() != image.tile_revisions()
                || before.width() != image.width()
                || before.height() != image.height()
                || before.format() != image.format()
        }) {
            edit = edit.then(ReplaceComponent::new(id, image.clone(), label));
        }
    } else if arena.relations().targets(layer, MATERIAL_IMAGE).is_empty() {
        let owned = Entity::new(entity.name(), image.clone()).with_class(MATERIAL_IMAGE_CLASS);
        let tie = Relation::new(layer, MATERIAL_IMAGE, owned.id());
        edit = edit.then(SpawnEntity::new(owned).with_relation(tie));
    } else {
        return Err(tr!("linked-invalid-owner"));
    }
    Ok(edit.then(change))
}

#[cfg(test)]
mod tests;
