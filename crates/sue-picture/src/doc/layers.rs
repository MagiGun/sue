//! Making, copying, merging and removing layers: raster, vector, paper,
//! text and correction layers, and reference layers.

use sue_core::txn::{DespawnEntity, RasterEdit, RasterPatch, SetProperty, SpawnEntity};
use sue_core::{
    Arena, CHILD, Color, Entity, EntityId, OrderKey, PixelFormat, RasterTile2D, Relation, Value,
};
use sue_model::class;
use sue_model::picture::{self, LayerKind, LayerStyle};

use super::{Edit, LayerInfo, MEMBER, is_folder, landing, layers, raster, size_of};
use crate::anim::cels::Bake;
use crate::composite::{RenderOptions, flatten_view};
use crate::depth::Depth;

#[cfg(test)]
mod mergelight;

#[cfg(test)]
mod cel_merge;

// ----- Text layers -------------------------------------------------------------------

/// The class of a text layer.
pub const TEXT: &str = "sue.paint.text";

// ----- Correction layers -------------------------------------------------------------

/// The class of a correction layer: it changes the picture below it.
pub const CORRECTION: &str = "sue.paint.correction";

/// A correction layer's correction (`Text`, `Filter::to_text`).
pub const CORRECTION_FILTER: &str = "correction.filter";

/// The edit that puts a correction layer named `name` doing `text` right
/// above `layer` (or on top), and its id.
#[must_use]
pub fn new_correction(
    arena: &Arena,
    picture: EntityId,
    layer: Option<EntityId>,
    name: &str,
    text: &str,
) -> (Edit, EntityId) {
    let correction = Entity::empty(name, CORRECTION).with_property(CORRECTION_FILTER, text);
    let id = correction.id();
    let edit = Edit::new(tr!("new", name = name)).then(landed(arena, picture, layer, correction));
    (edit, id)
}

/// A new raster layer right above `below` (or at the top), clear or filled
/// with `fill` (straight RGBA).
///
/// # Errors
/// If the picture has no size.
pub fn add_raster_layer(
    arena: &Arena,
    picture: EntityId,
    below: Option<EntityId>,
    name: String,
    fill: Option<[u8; 4]>,
) -> Result<(SpawnEntity, EntityId), String> {
    let (keys, folder) = landing(arena, picture, below, 1);
    let (spawn, id) = add_raster_layer_at(
        arena,
        picture,
        keys.into_iter().next().unwrap_or_default(),
        name,
        fill,
    )?;
    Ok((joined(spawn, folder, id), id))
}

/// `spawn` (of layer `id`) also putting the layer in `folder`, if any.
fn joined(spawn: SpawnEntity, folder: Option<EntityId>, id: EntityId) -> SpawnEntity {
    match folder {
        Some(folder) => spawn.with_relation(Relation::new(folder, MEMBER, id)),
        None => spawn,
    }
}

/// The spawn of `layer` where a new layer goes with `current` picked (see
/// [`landing`]): in its place in the stack and in its folder. Every maker
/// of a new layer spawns it through this.
#[must_use]
pub fn landed(
    arena: &Arena,
    picture: EntityId,
    current: Option<EntityId>,
    mut layer: Entity,
) -> SpawnEntity {
    crate::depth::fit(arena, picture, &mut layer);
    let (keys, folder) = landing(arena, picture, current, 1);
    let id = layer.id();
    let order = keys.into_iter().next().unwrap_or_default();
    joined(
        SpawnEntity::new(layer).with_relation(Relation::new(picture, CHILD, id).ordered(order)),
        folder,
        id,
    )
}

/// A new raster layer at `order` in `picture`'s stack, clear or filled
/// with `fill` (straight RGBA).
///
/// # Errors
/// If the picture has no size.
pub fn add_raster_layer_at(
    arena: &Arena,
    picture: EntityId,
    order: OrderKey,
    name: String,
    fill: Option<[u8; 4]>,
) -> Result<(SpawnEntity, EntityId), String> {
    let [width, height] = size_of(arena, picture)?;
    let raster = match fill {
        Some(rgba) => RasterTile2D::from_bytes(
            width,
            height,
            PixelFormat::Rgba8,
            rgba.repeat(width as usize * height as usize),
        ),
        None => RasterTile2D::blank(width, height, PixelFormat::Rgba8),
    }
    .map_err(|error| error.to_string())?;
    let layer = Entity::new(name, raster).with_class(class::LAYER);
    let id = layer.id();
    Ok((
        SpawnEntity::new(layer).with_relation(Relation::new(picture, CHILD, id).ordered(order)),
        id,
    ))
}

/// A new raster layer named `name` right above `below` (or at the top),
/// holding `raster` (the picture's size).
///
/// # Errors
/// If `raster` is not the picture's size.
pub fn add_layer_pixels(
    arena: &Arena,
    picture: EntityId,
    below: Option<EntityId>,
    name: String,
    raster: RasterTile2D,
) -> Result<(SpawnEntity, EntityId), String> {
    let [width, height] = size_of(arena, picture)?;
    if raster.width() != width || raster.height() != height {
        return Err(tr!("layer-not-pictures-size"));
    }
    let raster = crate::depth::fitting(arena, picture, raster);
    let layer = Entity::new(name, raster).with_class(class::LAYER);
    let id = layer.id();
    Ok((landed(arena, picture, below, layer), id))
}

/// New raster layers right above `below` (or at the top), in the order
/// given (the first lowest), each named and holding its raster (the
/// picture's size); their spawns and ids.
///
/// # Errors
/// If a raster is not the picture's size.
pub fn add_layers_pixels(
    arena: &Arena,
    picture: EntityId,
    below: Option<EntityId>,
    layers_in: Vec<(String, RasterTile2D)>,
) -> Result<(Vec<SpawnEntity>, Vec<EntityId>), String> {
    let [width, height] = size_of(arena, picture)?;
    let (keys, folder) = landing(arena, picture, below, layers_in.len());
    let (mut spawns, mut ids) = (Vec::new(), Vec::new());
    for ((name, raster), order) in layers_in.into_iter().zip(keys) {
        if raster.width() != width || raster.height() != height {
            return Err(tr!("layer-not-pictures-size"));
        }
        let raster = crate::depth::fitting(arena, picture, raster);
        let layer = Entity::new(name, raster).with_class(class::LAYER);
        let id = layer.id();
        spawns.push(joined(
            SpawnEntity::new(layer).with_relation(Relation::new(picture, CHILD, id).ordered(order)),
            folder,
            id,
        ));
        ids.push(id);
    }
    Ok((spawns, ids))
}

/// A layer the fill and auto select can refer to (Set as Reference Layer,
/// `Bool`).
pub const REFERENCE: &str = "layer.reference";

/// `true` if `layer` is a reference layer.
#[must_use]
pub fn is_reference(arena: &Arena, layer: EntityId) -> bool {
    arena
        .get_by_id(layer)
        .ok()
        .and_then(|entity| entity.property(REFERENCE))
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

/// A new vector layer right above `below` (or at the top): clear pixels
/// and no lines yet.
///
/// # Errors
/// If the picture has no size.
pub fn add_vector_layer(
    arena: &Arena,
    picture: EntityId,
    below: Option<EntityId>,
    name: String,
) -> Result<(SpawnEntity, EntityId), String> {
    let [width, height] = size_of(arena, picture)?;
    let raster = RasterTile2D::blank(width, height, PixelFormat::Rgba8)
        .map_err(|error| error.to_string())?;
    let layer = Entity::new(name, raster)
        .with_class(crate::vector::CLASS)
        .with_ext(sue_model::Geometry::new());
    let id = layer.id();
    Ok((landed(arena, picture, below, layer), id))
}

/// The edit that merges the picked `ids` of `picture` (Merge Selected
/// Layers): what they show together, effects, masks, modes and folders
/// baked, in the lowest picked raster layer, or with a folder picked in a
/// new layer in the topmost one's place.
/// Hidden layers are left out. The edit carries the replaced drawings'
/// exposures in every timeline. Returns the merged layer.
///
/// # Errors
/// If fewer than two layers and no folder are picked, a layer is locked,
/// or the operation would flatten an animation folder.
pub fn merge_layers(
    arena: &Arena,
    picture: EntityId,
    ids: &[EntityId],
) -> Result<(Edit, EntityId), String> {
    merge_layers_at(arena, picture, ids, 0)
}

/// Merge selected layers, sampling color and effect keys at the active frame.
///
/// # Errors
/// Uses the same layer, lock and size checks as [`merge_layers`].
pub fn merge_layers_at(
    arena: &Arena,
    picture: EntityId,
    ids: &[EntityId],
    frame: u32,
) -> Result<(Edit, EntityId), String> {
    let members = ids
        .iter()
        .any(|&id| is_folder(arena, id))
        .then(|| super::with_members(arena, picture, ids));
    check_cel_merge(arena, members.as_deref().unwrap_or(ids).iter().copied())?;
    super::picked::merge_picked(arena, picture, ids, frame)
}

// A folder cel is a drawing and can be merged. The animation folder
// containing all the drawings may be selected on a blank frame. It
// must survive both manual merges and recorded actions, including a
// merge of an enclosing group.
pub(super) fn check_cel_merge(
    arena: &Arena,
    ids: impl IntoIterator<Item = EntityId>,
) -> Result<(), String> {
    use crate::anim;

    for id in ids {
        if anim::is_animation_folder(arena, id) {
            return Err(tr!("merge-animation-folder"));
        }
        if !anim::editing::range::layer_editable(arena, id) {
            return Err(tr!("timeline-locked-rows"));
        }
    }
    Ok(())
}

// Merge Down and Transfer must stay in one drawing. Merge Selected can
// also combine explicitly picked whole cels of one track. Their new layer
// stays in the same animation folder, so it can own all the old keys.
pub(super) fn check_drawing_scope(
    arena: &Arena,
    ids: &[EntityId],
    selected: bool,
) -> Result<(), String> {
    let Some((&first, rest)) = ids.split_first() else {
        return Ok(());
    };
    if rest.is_empty() {
        return Ok(());
    }
    if selected
        && let Some(folder) = crate::anim::cel_folder(arena, first)
        && rest
            .iter()
            .all(|&id| crate::anim::cel_folder(arena, id) == Some(folder))
    {
        return Ok(());
    }
    let drawing = |id| {
        let mut child = id;
        for folder in super::folders_around(arena, id) {
            if crate::anim::is_animation_folder(arena, folder) {
                return Some(child);
            }
            child = folder;
        }
        None
    };
    let owner = drawing(first);
    if rest.iter().any(|&id| drawing(id) != owner) {
        return Err(tr!("merge-animation-folder"));
    }
    Ok(())
}

/// A new vector layer right above `below` (or at the top) holding
/// `lines`, drawn (File, Import, Vector).
///
/// # Errors
/// If the picture has no size.
pub fn add_vector_lines(
    arena: &Arena,
    picture: EntityId,
    below: Option<EntityId>,
    name: String,
    lines: &[crate::vector::Line],
) -> Result<(SpawnEntity, EntityId), String> {
    let [width, height] = size_of(arena, picture)?;
    let raster =
        crate::vector::render(lines, width, height).ok_or(tr!("the-lines-cannot-be-drawn"))?;
    let layer = Entity::new(name, raster)
        .with_class(crate::vector::CLASS)
        .with_ext(crate::vector::to_geometry(lines));
    let id = layer.id();
    Ok((landed(arena, picture, below, layer), id))
}

/// An imported vector drawing right above `below`: its `lines` on a
/// vector layer, and its `fills`, when it has any, on a raster layer under
/// them; the spawns, and the layer to pick. `None` when it has neither.
///
/// # Errors
/// If the lines cannot be drawn or the fills are not the picture's size.
pub fn add_vector_drawing(
    arena: &Arena,
    picture: EntityId,
    below: Option<EntityId>,
    name: &str,
    lines: &[crate::vector::Line],
    fills: Option<RasterTile2D>,
) -> Result<Option<(Vec<SpawnEntity>, EntityId)>, String> {
    let [width, height] = size_of(arena, picture)?;
    let mut parts = Vec::new();
    if let Some(raster) = fills {
        if raster.width() != width || raster.height() != height {
            return Err(tr!("layer-not-pictures-size"));
        }
        let name = if lines.is_empty() {
            name.to_owned()
        } else {
            tr!("vector-fills", name = name)
        };
        parts.push(Entity::new(name, raster).with_class(class::LAYER));
    }
    if !lines.is_empty() {
        let raster =
            crate::vector::render(lines, width, height).ok_or(tr!("the-lines-cannot-be-drawn"))?;
        parts.push(
            Entity::new(name.to_owned(), raster)
                .with_class(crate::vector::CLASS)
                .with_ext(crate::vector::to_geometry(lines)),
        );
    }
    let Some(picked) = parts.last().map(Entity::id) else {
        return Ok(None);
    };
    let (keys, folder) = landing(arena, picture, below, parts.len());
    let spawns = parts
        .into_iter()
        .zip(keys)
        .map(|(layer, order)| {
            let id = layer.id();
            joined(
                SpawnEntity::new(layer)
                    .with_relation(Relation::new(picture, CHILD, id).ordered(order)),
                folder,
                id,
            )
        })
        .collect();
    Ok(Some((spawns, picked)))
}

/// A paper layer under every other layer.
#[must_use]
pub fn add_paper(arena: &Arena, picture: EntityId, color: Color) -> (SpawnEntity, EntityId) {
    let first = layers(arena, picture)
        .first()
        .map(|layer| layer.order.clone());
    let order = OrderKey::between(None, first.as_ref());
    let paper = Entity::empty(tr!("paper-2"), class::PAPER).with_property(picture::COLOR, color);
    let id = paper.id();
    (
        SpawnEntity::new(paper).with_relation(Relation::new(picture, CHILD, id).ordered(order)),
        id,
    )
}

/// A copy of `layer` right above it, under a new id, in the folder it is
/// in and with a copy of its mask; a folder's copy holds copies of all it
/// holds (see [`super::duplicate_layers`]).
///
/// # Errors
/// If the layer is gone.
pub fn duplicate(
    arena: &Arena,
    picture: EntityId,
    layer: EntityId,
) -> Result<(Edit, EntityId), String> {
    let (edit, copies) = super::duplicate_layers(arena, picture, &[layer])?;
    let id = copies.first().copied().ok_or(tr!("layer-not-picture"))?;
    Ok((edit, id))
}

/// Removes a layer (undo brings it back in its place).
#[must_use]
pub fn delete(layer: EntityId) -> DespawnEntity {
    DespawnEntity::new(layer)
}

/// Merges `layer` into the raster layer below it, with its blend mode and
/// opacity, and removes it. Returns the edit and the layer merged into.
///
/// # Errors
/// If the selection contains an animation folder or a locked drawing.
/// If there is no raster layer right below, either is not 8-bit RGBA,
/// or the merge would overwrite a live world, split one up or separate
/// a generated light from its drawing.
pub fn merge_down(
    arena: &Arena,
    picture: EntityId,
    layer: EntityId,
) -> Result<(Edit, EntityId), String> {
    merge_down_at(arena, picture, layer, 0)
}

/// Merge down, sampling the upper layer at the active frame.
///
/// # Errors
/// Uses the same layer, lock and size checks as [`merge_down`].
pub fn merge_down_at(
    arena: &Arena,
    picture: EntityId,
    layer: EntityId,
    frame: u32,
) -> Result<(Edit, EntityId), String> {
    let stack = layers(arena, picture);
    let index = stack
        .iter()
        .position(|info| info.id == layer)
        .ok_or(tr!("layer-not-picture"))?;
    // Under a folder is what lies under all it holds.
    let block = super::with_members(arena, picture, &[layer]);
    let lowest = stack
        .iter()
        .position(|info| block.first() == Some(&info.id))
        .unwrap_or(index);
    let below = lowest
        .checked_sub(1)
        .and_then(|at| stack.get(at))
        .filter(|info| info.kind == LayerKind::Raster && !is_folder(arena, info.id))
        .ok_or(tr!("there-no-raster-layer-below-merge"))?;
    if below.locked {
        return Err(tr!("is-locked", name = below.name));
    }
    check_cel_merge(arena, block.iter().copied().chain([below.id]))?;
    check_drawing_scope(arena, &[layer, below.id], false)?;
    super::picked::standalone_pixels(arena, below.id)?;
    super::check_world_selection(arena, picture, &block)?;
    let light = merge_light(arena, &stack, index, below)?;
    let finish = |edit: Edit| {
        let edit = Bake::Remove.timing(arena, picture, &block, edit)?;
        Ok((edit, below.id))
    };
    // Two layers of one tone stay that tone, its settings open to change,
    // when the picture looks the same.
    if light.is_none()
        && let Some(pixels) = super::tones::tone_into(arena, picture, layer, below.id)
    {
        let edit = Edit::new(tr!("merge", name = stack[index].name))
            .then(pixels)
            .then(DespawnEntity::new(layer));
        return finish(edit);
    }
    if light.is_none()
        && (!super::picked::merges_plainly(arena, layer)
            || crate::anim::timeline(arena, picture).is_some_and(|timeline| {
                let at = sue_core::Time::from_frames(i64::from(frame), timeline.rate);
                arena
                    .get_by_id(layer)
                    .is_ok_and(|entity| crate::anim::motion::fx::sample(entity, at).is_some())
            }))
    {
        // A folder, or a layer with a mask or effects: baked.
        let edit = super::picked::merge_down_baked(arena, picture, layer, below.id, frame)?;
        return finish(edit);
    }
    let upper = raster(arena, layer).ok_or(tr!("only-raster-layers-merge"))?;
    let lower = &super::raster_to_edit(arena, below.id).ok_or(tr!("only-raster-layers-merge"))?;
    if upper.format() != PixelFormat::Rgba8 || lower.format() != PixelFormat::Rgba8 {
        return Err(tr!("only-rgba-layers-merge"));
    }
    let style = stack[index].style;
    let mut edit = Edit::new(tr!("merge", name = stack[index].name));
    if style.visible
        && let Some(patch) = merged_patch(upper, style, lower, below.style.offset, light.as_ref())
    {
        edit = edit.then(RasterEdit::new(below.id, tr!("merge-2"), vec![patch]));
    }
    // A generated light can have a mask even on this direct pixel path.
    let edit = if light.is_some() {
        super::picked::remove_layers(arena, &[layer], None, edit)
    } else {
        edit.then(DespawnEntity::new(layer))
    };
    finish(edit)
}

/// Transfer To Lower Layer: `layer`'s pixels are laid onto the raster
/// layer below it, as Merge Down does, and `layer` stays, emptied. Answers
/// the edit and the layer below.
///
/// # Errors
/// As [`merge_down`].
pub fn transfer_down(
    arena: &Arena,
    picture: EntityId,
    layer: EntityId,
) -> Result<(Edit, EntityId), String> {
    let stack = layers(arena, picture);
    let index = stack
        .iter()
        .position(|info| info.id == layer)
        .ok_or(tr!("layer-not-picture"))?;
    let below = index
        .checked_sub(1)
        .and_then(|at| stack.get(at))
        .filter(|info| info.kind == LayerKind::Raster)
        .ok_or(tr!("there-no-raster-layer-below-merge"))?;
    if below.locked || stack[index].locked {
        return Err(tr!("is-locked", name = below.name));
    }
    check_cel_merge(arena, [layer, below.id])?;
    check_drawing_scope(arena, &[layer, below.id], false)?;
    super::picked::standalone_pixels(arena, layer)?;
    super::picked::standalone_pixels(arena, below.id)?;
    let light = merge_light(arena, &stack, index, below)?;
    let upper = raster(arena, layer).ok_or(tr!("only-raster-layers-merge"))?;
    let lower = &super::raster_to_edit(arena, below.id).ok_or(tr!("only-raster-layers-merge"))?;
    if upper.format() != PixelFormat::Rgba8 || lower.format() != PixelFormat::Rgba8 {
        return Err(tr!("only-rgba-layers-merge"));
    }
    let style = stack[index].style;
    let mut edit = Edit::new(tr!("transfer-to-lower-layer"));
    if let Some(patch) = merged_patch(upper, style, lower, below.style.offset, light.as_ref()) {
        edit = edit.then(RasterEdit::new(below.id, tr!("merge-2"), vec![patch]));
    }
    // The upper layer, emptied.
    let (width, height) = (upper.width(), upper.height());
    if let Some(before) = RasterPatch::read(upper, 0, 0, width, height)
        && before.iter().skip(3).step_by(4).any(|alpha| *alpha != 0)
    {
        let empty =
            RasterTile2D::from_bytes(width, height, PixelFormat::Rgba8, vec![0; before.len()])
                .map_err(|error| error.to_string())?;
        if let Some(patch) = RasterPatch::between(upper, &empty, [0, 0, width, height]) {
            edit = edit.then(RasterEdit::new(layer, tr!("clear"), vec![patch]));
        }
    }
    // A cleared layer must no longer be found as the drawing's light.
    if let Some(light) = light {
        for (key, _) in light.item.properties().iter() {
            if key.starts_with("shade.") {
                edit = edit.then(SetProperty::remove(layer, key));
            }
        }
    }
    Ok((edit, below.id))
}

type Mask<'a> = Option<(&'a RasterTile2D, [i64; 2])>;

struct Light<'a> {
    item: &'a Entity,
    drawing: Mask<'a>,
    shadow: Mask<'a>,
}

/// Only bake a generated light directly into its own clipping base.
/// A second light would lose its isolated group on transfer. Effects
/// and motion cannot be represented by a patch to the drawing's RGB.
fn merge_light<'a>(
    arena: &'a Arena,
    stack: &[LayerInfo],
    index: usize,
    below: &LayerInfo,
) -> Result<Option<Light<'a>>, String> {
    let top = &stack[index];
    let item = arena.get_by_id(top.id).map_err(|e| e.to_string())?;
    let version = item.property("shade.version");
    let source = item.property("shade.source");
    // A generated layer affects RGB only inside its own base. Ordinary paint
    // merged into it could be multiplied or disappear altogether. Removing a
    // referenced drawing could also retarget the clip to unrelated pixels.
    if arena.get_by_id(below.id).is_ok_and(|e| {
        e.property("shade.version").is_some() || e.property("shade.source").is_some()
    }) || stack.iter().any(|row| {
        arena
            .get_by_id(row.id)
            .is_ok_and(|e| e.property("shade.source").and_then(Value::as_entity) == Some(top.id))
    }) {
        return Err(tr!("shade-merge-pair"));
    }
    if version.is_none() && source.is_none() {
        return Ok(None);
    }
    if !matches!(version, Some(Value::Int(1)))
        || source.and_then(Value::as_entity) != Some(below.id)
        || top.kind != LayerKind::Raster
        || !top.style.clip
        || top.style.blend != crate::shading::layer::blend(item)
        || below.style.clip
        || super::folder_of(arena, top.id) != super::folder_of(arena, below.id)
    {
        return Err(tr!("shade-light-unlinked"));
    }
    if top.locked || top.alpha_locked {
        return Err(tr!("shade-layer-locked"));
    }
    let page = picture::picture_of(arena, top.id).ok_or_else(|| tr!("layer-not-picture"))?;
    crate::shading::timing::check_bake(arena, page, below.id, top.id, false)?;
    let effects = |id| {
        arena
            .get_by_id(id)
            .map(|e| crate::effects::Effects::of(e, 72.0))
    };
    for layer in [top, below] {
        if !layer.style.visible || layer.style.opacity <= 0.0 {
            return Err(tr!("shade-layer-hidden"));
        }
        if effects(layer.id).is_ok_and(|e| !e.is_plain()) {
            return Err(tr!("shade-merge-complex"));
        }
    }
    if top.style.draft != below.style.draft
        || super::folders_around(arena, top.id)
            .into_iter()
            .any(|id| effects(id).is_ok_and(|e| e.color.is_some()))
        || stack[index + 1..].iter().any(|row| {
            arena.get_by_id(row.id).is_ok_and(|entity| {
                entity.property("shade.source").and_then(Value::as_entity) == Some(below.id)
            })
        })
    {
        return Err(tr!("shade-merge-complex"));
    }
    let mask = |id| -> Result<Mask<'a>, String> {
        let Some(mask) = super::mask_of(arena, id).filter(|_| super::mask_on(arena, id)) else {
            return Ok(None);
        };
        raster(arena, mask)
            .zip(super::mask_offset(arena, id))
            .map(Some)
            .ok_or_else(|| tr!("shade-layer-mask"))
    };
    Ok(Some(Light {
        item,
        drawing: mask(below.id)?,
        shadow: mask(top.id)?,
    }))
}

/// The lower layer's pixels with the upper one laid over them, as a patch
/// covering the upper layer's pixels.
fn merged_patch(
    upper: &RasterTile2D,
    style: LayerStyle,
    lower: &RasterTile2D,
    lower_offset: [i64; 2],
    light: Option<&Light<'_>>,
) -> Option<RasterPatch> {
    let merge = Merge {
        size: [upper.width(), upper.height()],
        style,
        lower_offset,
        light,
    };
    let under = [lower.width(), lower.height()];
    if lower.is_deep() {
        let top = upper.samples16()?;
        let rect = merge.bounds(&top, under)?;
        let mut part = Vec::new();
        lower.read16(rect, &mut part);
        merge.lay(&top, &mut part, rect);
        let mut after = lower.clone();
        after.write16(rect, &part);
        return RasterPatch::between(lower, &after, rect);
    }
    let top = upper.bytes()?;
    let rect = merge.bounds(top, under)?;
    let [x, y, width, height] = rect;
    let before = RasterPatch::read(lower, x, y, width, height)?;
    let mut after = before.clone();
    merge.lay(top, &mut after, rect);
    Some(RasterPatch {
        x,
        y,
        width,
        height,
        before,
        after,
        fine: None,
    })
}

/// One layer about to be laid into the pixels of the one below it.
struct Merge<'a> {
    /// The upper layer's size.
    size: [u32; 2],
    style: LayerStyle,
    lower_offset: [i64; 2],
    light: Option<&'a Light<'a>>,
}

impl Merge<'_> {
    /// Where the upper layer's pixels land in the lower layer.
    fn shift(&self) -> [i64; 2] {
        [
            self.style.offset[0] - self.lower_offset[0],
            self.style.offset[1] - self.lower_offset[1],
        ]
    }

    /// The part of the lower layer (`[x, y, width, height]`, it is `size`
    /// large) the upper one's pixels reach.
    fn bounds<S: Depth>(&self, top: &[S], size: [u32; 2]) -> Option<[u32; 4]> {
        let shift = self.shift();
        let mut bounds: Option<[u32; 4]> = None;
        for y in 0..self.size[1] {
            for x in 0..self.size[0] {
                if top[((y * self.size[0] + x) * 4 + 3) as usize] == S::ZERO {
                    continue;
                }
                let (lx, ly) = (i64::from(x) + shift[0], i64::from(y) + shift[1]);
                if lx < 0 || ly < 0 || lx >= i64::from(size[0]) || ly >= i64::from(size[1]) {
                    continue;
                }
                let (lx, ly) = (lx as u32, ly as u32);
                bounds = Some(match bounds {
                    Some([a, b, c, d]) => [a.min(lx), b.min(ly), c.max(lx + 1), d.max(ly + 1)],
                    None => [lx, ly, lx + 1, ly + 1],
                });
            }
        }
        let [x0, y0, x1, y1] = bounds?;
        Some([x0, y0, x1 - x0, y1 - y0])
    }

    /// Lays the upper layer's pixels `top` over `after`, the lower
    /// layer's in its rectangle `[x0, y0, width, height]`.
    fn lay<S: Depth>(&self, top: &[S], after: &mut [S], [x0, y0, width, height]: [u32; 4]) {
        let (style, lower_offset, light) = (self.style, self.lower_offset, self.light);
        let shift = self.shift();
        for y in 0..height {
            for x in 0..width {
                let (lx, ly) = (i64::from(x0 + x), i64::from(y0 + y));
                let (ux, uy) = (lx - shift[0], ly - shift[1]);
                if ux < 0
                    || uy < 0
                    || ux >= i64::from(self.size[0])
                    || uy >= i64::from(self.size[1])
                {
                    continue;
                }
                let at = ((uy as u32 * self.size[0] + ux as u32) * 4) as usize;
                let mut source = super::unit_of(&top[at..at + 4]);
                let here = ((y * width + x) * 4) as usize;
                let mut out = super::unit_of(&after[here..here + 4]);
                if let Some(light) = light {
                    let shown = |mask: Mask<'_>| {
                        mask.map_or(1.0, |(tile, offset)| {
                            super::cover(
                                tile,
                                lx + lower_offset[0] - offset[0],
                                ly + lower_offset[1] - offset[1],
                            )
                        })
                    };
                    // The drawing keeps its own alpha, opacity and live mask.
                    // Only the light's coverage controls the change in RGB.
                    if out[3] == 0.0 || shown(light.drawing) == 0.0 {
                        continue;
                    }
                    source[3] *= shown(light.shadow);
                    crate::composite::shade(&mut out, source, style.blend, style.opacity);
                } else {
                    source[3] *= style.opacity;
                    out = style.blend.composite(out, source);
                }
                after[here..here + 4].copy_from_slice(&super::samples_of(out));
            }
        }
    }
}

/// Replace the visible layers with one raster, keeping hidden layers
/// and their source data in place.
///
/// # Errors
/// A missing picture size or a selection that would split up a world.
pub fn merge_visible_here(arena: &Arena, picture: EntityId) -> Result<(Edit, EntityId), String> {
    merge_visible_here_at(arena, picture, 0)
}

/// Merge the layers visible on this frame in place. Layers outside their
/// clips keep their pixels and timing, including on other takes.
///
/// # Errors
/// Rejects replacing drawings that belong to an animation folder.
pub fn merge_visible_here_at(
    arena: &Arena,
    picture: EntityId,
    frame: u32,
) -> Result<(Edit, EntityId), String> {
    let visible = |id| {
        arena
            .get_by_id(id)
            .is_ok_and(|layer| LayerStyle::of(layer).visible)
    };
    let shown = |id| visible(id) && super::folders_around(arena, id).into_iter().all(visible);
    let mut gone: Vec<_> = picture::layers(arena, picture)
        .into_iter()
        .filter(|&id| !is_folder(arena, id) && shown(id))
        .filter(|&id| crate::three::world::owner(arena, id).is_none_or(shown))
        .collect();
    // Keep the drawing guard even on a blank frame of an animation folder.
    if gone
        .iter()
        .any(|&id| crate::anim::outside_animation(arena, Some(id)) != Some(id))
    {
        return Err(tr!("merge-animation-folder"));
    }
    // Use the very same view for removal and rendering. A hidden folder
    // hides its children. An off-clip World camera keeps its sources too.
    let view = crate::anim::frame_view(arena, picture, frame, None, Some(false));
    if let Some(view) = &view {
        let exposed = |id| !view.hidden.contains(&id);
        // A clipped shadow can span frames on which its base is hidden.
        // Removing either half alone would break the pair on other frames.
        if gone.iter().any(|&id| {
            arena
                .get_by_id(id)
                .ok()
                .and_then(|layer| layer.property("shade.source"))
                .and_then(Value::as_entity)
                .is_some_and(|source| exposed(id) != exposed(source))
        }) {
            return Err(tr!("shade-merge-pair"));
        }
        gone.retain(|&id| exposed(id) && crate::three::world::owner(arena, id).is_none_or(exposed));
    }
    super::check_world_selection(arena, picture, &gone)?;
    check_cel_merge(arena, gone.iter().copied())?;
    let (merged, id) = if let Some(view) = &view {
        merge_pixels(arena, picture, false, Some(view))?
    } else {
        merge_visible(arena, picture, false)?
    };
    let edit = Edit::new(tr!("merge-visible-layers")).then(merged);
    let edit = super::picked::remove_layers(arena, &gone, None, edit);
    Ok((Bake::Remove.timing(arena, picture, &gone, edit)?, id))
}

/// Composites the visible layers into a new raster layer on top (`flatten`
/// false), or replaces every layer with that one layer (`flatten` true).
///
/// # Errors
/// If the picture has no size or flattening would remove a locked layer
/// or an animation folder.
pub fn merge_visible(
    arena: &Arena,
    picture: EntityId,
    flatten: bool,
) -> Result<(Edit, EntityId), String> {
    super::check_world_selection(arena, picture, &picture::layers(arena, picture))?;
    merge_pixels(arena, picture, flatten, None)
}

/// Merge the shot at the playhead, excluding editor guides and onion skins.
/// A non-destructive copy keeps the camera and animation available.
///
/// # Errors
/// The picture or its timeline cannot be sampled at this frame, or
/// flattening would remove a locked layer or animation folder.
pub fn merge_visible_at(
    arena: &Arena,
    picture: EntityId,
    frame: u32,
    flatten: bool,
) -> Result<(Edit, EntityId), String> {
    let view = crate::anim::frame_view(arena, picture, frame, None, Some(false))
        .ok_or_else(|| tr!("world-bake-frame"))?;
    merge_pixels(arena, picture, flatten, Some(&view))
}

fn merge_pixels(
    arena: &Arena,
    picture: EntityId,
    flatten: bool,
    view: Option<&crate::composite::FrameView>,
) -> Result<(Edit, EntityId), String> {
    size_of(arena, picture)?;
    let stack = layers(arena, picture);
    if flatten {
        check_cel_merge(arena, stack.iter().map(|info| info.id))
            .map_err(|why| format!("{why} → {}", tr!("merge-visible-to-new-layer")))?;
    }
    let raster = flatten_view(arena, picture, RenderOptions::default(), view)
        .ok_or_else(|| tr!("the-picture-has-no-size"))?;
    let name = if flatten {
        tr!("layer-number", number = 1)
    } else {
        tr!("merged")
    };
    let layer = Entity::new(name, raster).with_class(class::LAYER);
    let id = layer.id();
    let mut edit = Edit::new(if flatten {
        tr!("flatten-image")
    } else {
        tr!("merge-visible-to-new-layer")
    });
    if flatten {
        let gone: Vec<_> = stack.iter().map(|info| info.id).collect();
        edit = super::picked::remove_layers(arena, &gone, None, edit);
        edit = Bake::Remove.timing(arena, picture, &gone, edit)?;
        edit = edit.then(
            SpawnEntity::new(layer)
                .with_relation(Relation::new(picture, CHILD, id).ordered(OrderKey::default())),
        );
    } else {
        let order = arena.relations().next_order(picture, CHILD);
        edit = edit.then(
            SpawnEntity::new(layer).with_relation(Relation::new(picture, CHILD, id).ordered(order)),
        );
    }
    Ok((edit, id))
}
