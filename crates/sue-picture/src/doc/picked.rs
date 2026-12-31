//! Edits of every picked layer at once, as Clip Studio Paint makes them:
//! a folder goes with what it holds. Duplicate, delete, show, hide, lock,
//! move, merge, rasterize and Create Folder and Insert Layer.

use std::collections::{BTreeSet, HashMap};

use sue_core::txn::{DespawnEntity, Relate, SetExtension, SetProperty, SpawnEntity, Unrelate};
use sue_core::{Arena, CHILD, EntityId, PixelFormat, RasterTile2D, Relation, Value};
use sue_model::picture::{self, LayerKind, LayerStyle};
use sue_model::{BlendMode, Sequence, class};

use super::{
    Edit, MASK, MEMBER, folder_of, folders_around, is_folder, keys_above, label, layers, mask_of,
    new_folder, size_of,
};
use crate::anim::cels::Bake;
use crate::composite::{FrameView, RenderOptions, flatten_view};
use crate::three::world;

/// The camera's own raster is transparent and a linked layer is sampled
/// only by its camera. Baking either in isolation would lose the drawing.
/// Pass the actual layers being replaced, including folder contents.
///
/// # Errors
/// A camera and one of its sources would end up on opposite sides of the edit.
pub fn check_world_selection(
    arena: &Arena,
    picture: EntityId,
    ids: &[EntityId],
) -> Result<(), String> {
    for id in picture::layers(arena, picture) {
        // A partial bake has no playhead. Never substitute a layer's
        // static pixels for a keyed camera or a moving world member.
        if ids.contains(&id)
            && (world::is_world(arena, id) || world::owner(arena, id).is_some())
            && std::iter::once(id)
                .chain(super::folders_around(arena, id))
                .any(|target| !crate::anim::motion::key_times(arena, target).is_empty())
        {
            return Err(tr!("world-bake-frame"));
        }
        if let Some(camera) = world::owner(arena, id)
            && ids.contains(&id) != ids.contains(&camera)
        {
            return Err(tr!("world-incomplete-selection"));
        }
    }
    Ok(())
}

/// A direct pixel operation cannot use the camera's backing raster or
/// silently replace a world source by a layer without its placement.
pub(super) fn standalone_pixels(arena: &Arena, id: EntityId) -> Result<(), String> {
    if world::is_world(arena, id) || world::owner(arena, id).is_some() {
        return Err(tr!("world-needs-flat-layer"));
    }
    Ok(())
}

/// `ids` without the ones inside a folder that is picked too (the folder
/// speaks for them), in stacking order, bottom first.
#[must_use]
pub fn outermost(arena: &Arena, picture: EntityId, ids: &[EntityId]) -> Vec<EntityId> {
    layers(arena, picture)
        .into_iter()
        .map(|info| info.id)
        .filter(|id| ids.contains(id))
        .filter(|id| {
            !folders_around(arena, *id)
                .iter()
                .any(|folder| ids.contains(folder))
        })
        .collect()
}

/// `ids` with everything in the picked folders, in stacking order.
#[must_use]
pub fn with_members(arena: &Arena, picture: EntityId, ids: &[EntityId]) -> Vec<EntityId> {
    layers(arena, picture)
        .into_iter()
        .map(|info| info.id)
        .filter(|id| {
            ids.contains(id)
                || folders_around(arena, *id)
                    .iter()
                    .any(|folder| ids.contains(folder))
        })
        .collect()
}

/// The edit that sets `key` to `value` on every picked layer (show, hide,
/// lock, palette color...), named as for one; `None` when it changes
/// nothing.
#[must_use]
pub fn set_layers(
    arena: &Arena,
    ids: &[EntityId],
    key: &str,
    value: impl Into<Value>,
) -> Option<Edit> {
    let value = value.into();
    let mut edit = Edit::new(label(key, &value));
    let mut changed = false;
    for id in ids {
        let Ok(entity) = arena.get_by_id(*id) else {
            continue;
        };
        if entity.property(key) != Some(&value) {
            edit = edit.then(SetProperty::new(*id, key, value.clone()));
            changed = true;
        }
    }
    changed.then_some(edit)
}

/// The edit that removes every picked layer, a folder with what it holds
/// and a layer with its mask (undo brings them all back in place).
///
/// # Errors
/// If nothing would be left of the picture.
pub fn delete_layers(arena: &Arena, picture: EntityId, ids: &[EntityId]) -> Result<Edit, String> {
    let gone = with_members(arena, picture, ids);
    if gone.is_empty() {
        return Err(tr!("layer-not-picture"));
    }
    let left = layers(arena, picture)
        .iter()
        .filter(|info| !gone.contains(&info.id) && !is_folder(arena, info.id))
        .count();
    if left == 0 {
        return Err(tr!("picture-keeps-least-one-layer"));
    }
    let edit = Edit::new(if gone.len() == 1 {
        tr!("delete-layer")
    } else {
        tr!("delete-layers")
    });
    Ok(remove_layers(arena, &gone, None, edit))
}

/// Remove a layer block and the assets only it owns. A mask moved to
/// a replacement raster layer remains in the arena.
pub(super) fn remove_layers(
    arena: &Arena,
    gone: &[EntityId],
    keep: Option<EntityId>,
    edit: Edit,
) -> Edit {
    let mut edit = crate::three::scene::remove_owned_models(arena, gone, edit);
    let mut removed = BTreeSet::new();
    // The top first, so undo puts them back from the bottom.
    for id in gone.iter().rev() {
        for attached in attached(arena, *id) {
            if Some(attached) != keep
                && removed.insert(attached)
                && arena
                    .relations()
                    .involving(attached)
                    .iter()
                    .all(|tie| tie.to == attached && (tie.from == *id || gone.contains(&tie.from)))
            {
                edit = edit.then(DespawnEntity::new(attached));
            }
        }
        edit = edit.then(DespawnEntity::new(*id));
    }
    edit
}

/// The edit that copies every picked layer right above itself, a folder
/// with all it holds (and an animation folder with its track), each copy
/// in the folder its original is in and with a copy of its mask. Answers
/// the copies of the picked layers, bottom first.
///
/// # Errors
/// If a picked layer is not in the picture.
pub fn duplicate_layers(
    arena: &Arena,
    picture: EntityId,
    ids: &[EntityId],
) -> Result<(Edit, Vec<EntityId>), String> {
    let picked = outermost(arena, picture, ids);
    if picked.is_empty() {
        return Err(tr!("layer-not-picture"));
    }
    let mut edit = Edit::new(tr!("duplicate-layer"));
    let mut copies = Vec::new();
    let mut timeline = crate::anim::timeline(arena, picture).cloned();
    for &top in &picked {
        let block = with_members(arena, picture, &[top]);
        let keys = keys_above(arena, picture, Some(top), block.len());
        let source = arena.get_by_id(top).map_err(|error| error.to_string())?;
        let name = tr!("copy", source = source.name());
        let roots = HashMap::from([(top, (folder_of(arena, top), name))]);
        let (duplicate, map) = duplicate_block(arena, picture, &block, keys, &roots)?;
        edit = edit.then(duplicate);
        if let Some(sequence) = &mut timeline {
            copy_tracks(sequence, &block, &map);
            crate::anim::movie::copy_tracks(arena, sequence, &block, &map);
        }
        copies.push(map[&top]);
    }
    edit = crate::anim::motion::limb::relink_copies(arena, &picked, &copies, edit);
    if let Some(sequence) = timeline
        && crate::anim::timeline(arena, picture) != Some(&sequence)
    {
        edit = edit.then(SetExtension::set(picture, sequence));
    }
    Ok((edit, copies))
}

/// Copy ordered layers and their owned assets in two passes. Each root
/// supplies its new parent and name. Callers handle timeline changes.
pub(crate) fn duplicate_block(
    arena: &Arena,
    picture: EntityId,
    block: &[EntityId],
    keys: Vec<sue_core::OrderKey>,
    roots: &HashMap<EntityId, (Option<EntityId>, String)>,
) -> Result<(Edit, HashMap<EntityId, EntityId>), String> {
    duplicate_block_with(arena, picture, block, keys, roots, &|_| Ok(()))
}

/// Prepare a new layer and its own 3D model before assigning fresh ids.
/// This lets a continued cel keep the pose visible at the playhead
/// while an ordinary duplicate keeps all of its motion.
pub(crate) fn duplicate_block_with(
    arena: &Arena,
    picture: EntityId,
    block: &[EntityId],
    keys: Vec<sue_core::OrderKey>,
    roots: &HashMap<EntityId, (Option<EntityId>, String)>,
    prepare: &dyn Fn(&mut sue_core::Entity) -> Result<(), String>,
) -> Result<(Edit, HashMap<EntityId, EntityId>), String> {
    let mut edit = Edit::new(tr!("duplicate-layer"));
    let mut map: HashMap<EntityId, EntityId> = HashMap::new();
    for id in block {
        map.insert(*id, EntityId::new());
        for attached in attached(arena, *id) {
            map.insert(attached, EntityId::new());
        }
    }
    let mut remap = |old: EntityId| map.get(&old).copied().unwrap_or(old);
    let mut spawned = BTreeSet::new();
    for (id, order) in block.iter().zip(keys) {
        let source = arena.get_by_id(*id).map_err(|error| error.to_string())?;
        let new = map[id];
        let mut copy = source.clone();
        prepare(&mut copy)?;
        let mut copy = copy.with_id(new);
        copy.remap_entities(&mut remap);
        // A duplicate may keep the native artwork, but its source row
        // and the links to that row still belong to the original.
        if let Some(foreign) = copy.ext_mut::<sue_model::Foreign>()
            && foreign.format == "clip"
            && foreign.part == "layer"
        {
            foreign.part = "layer-copy".into();
        }
        if let Some((_, name)) = roots.get(id) {
            copy.set_name(name.clone());
        }
        edit = edit.then(
            SpawnEntity::new(copy).with_relation(Relation::new(picture, CHILD, new).ordered(order)),
        );
        for (kind, attached) in attachments(arena, *id) {
            let mut link = arena
                .relations()
                .get(*id, kind, attached)
                .ok_or_else(|| tr!("layer-not-picture"))?;
            link.from = new;
            link.to = map[&attached];
            for value in link.properties.values_mut() {
                value.remap_entities(&mut remap);
            }
            if spawned.insert(attached) {
                let source = arena
                    .get_by_id(attached)
                    .map_err(|error| error.to_string())?;
                let mut asset = source.clone().with_id(link.to);
                asset.remap_entities(&mut remap);
                edit = edit.then(SpawnEntity::new(asset).with_relation(link));
            } else {
                edit = edit.then(Relate::new(link));
            }
        }
    }
    // Once every copy is there: restore folder membership and
    // redirect internal ties (including light tables) to the new layers.
    for id in block {
        let new = map[id];
        let parent = match roots.get(id) {
            Some((folder, _)) => *folder,
            None => folder_of(arena, *id).map(|folder| map.get(&folder).copied().unwrap_or(folder)),
        };
        if let Some(folder) = parent {
            edit = edit.then(Relate::new(Relation::new(folder, MEMBER, new)));
        }
        for relation in arena.relations().involving(*id) {
            if relation.from != *id
                || [
                    CHILD,
                    MEMBER,
                    MASK,
                    super::MATERIAL_IMAGE,
                    crate::endless::CELLS,
                ]
                .contains(&relation.kind.as_str())
            {
                continue;
            }
            let mut tie = relation.clone();
            tie.from = new;
            tie.to = remap(relation.to);
            for value in tie.properties.values_mut() {
                value.remap_entities(&mut remap);
            }
            // A duplicated 3D layer has its own pose, paint and
            // placement. Independent references keep their old links.
            if relation.kind == sue_core::REF
                && crate::three::is_3d(arena, *id)
                && crate::three::model_of(arena, *id) == Some(relation.to)
            {
                edit = crate::three::scene::duplicate_model(arena, edit, tie, prepare)?;
                continue;
            }
            edit = edit.then(Relate::new(tie));
        }
    }
    Ok((edit, map))
}

/// Adds to `sequence`, right after each, a copy of the track of every
/// animation folder of `block`, standing for that folder's copy and
/// showing the copies of its cels (`map` takes each original to its copy).
fn copy_tracks(sequence: &mut Sequence, block: &[EntityId], map: &HashMap<EntityId, EntityId>) {
    for folder in block {
        let Some(index) = crate::anim::track_of(sequence, *folder) else {
            continue;
        };
        let mut track = sequence.tracks[index].clone();
        track
            .properties
            .set(crate::anim::TRACK_FOLDER, Value::Entity(map[folder]));
        let clips: Vec<sue_model::Clip> = track.clips().to_vec();
        while track.remove(0).is_some() {}
        for mut clip in clips {
            clip.source = map.get(&clip.source).copied().unwrap_or(clip.source);
            track.insert(clip);
        }
        sequence.tracks.insert(index + 1, track);
    }
}

/// The edit that moves every picked layer by `by` picture pixels (Move
/// Layer), the layers in a picked folder too; a mask unlinked from its
/// layer stays. `None` when nothing moves.
#[must_use]
pub fn move_layers(
    arena: &Arena,
    picture: EntityId,
    ids: &[EntityId],
    by: [i64; 2],
) -> Option<Edit> {
    if by == [0, 0] {
        return None;
    }
    let mut edit = Edit::new(tr!("move-layer"));
    let mut any = false;
    for id in with_members(arena, picture, ids) {
        let Ok(entity) = arena.get_by_id(id) else {
            continue;
        };
        if is_folder(arena, id) || LayerKind::of(entity) != LayerKind::Raster {
            continue;
        }
        let at = LayerStyle::of(entity).offset;
        edit = edit
            .then(SetProperty::new(id, picture::X, at[0] + by[0]))
            .then(SetProperty::new(id, picture::Y, at[1] + by[1]));
        any = true;
    }
    any.then_some(edit)
}

/// The edit that makes a folder right above the topmost picked layer, in
/// the folder that one is in, and moves every picked layer into it in
/// their order (Create Folder and Insert Layer); a picked folder goes in
/// with what it holds. Answers the new folder.
#[must_use]
pub fn folder_insert(
    arena: &Arena,
    picture: EntityId,
    ids: &[EntityId],
) -> Option<(Edit, EntityId)> {
    let picked = outermost(arena, picture, ids);
    let top = *picked.last()?;
    // A direct cel must be wrapped with its own exposures. Grouping
    // several under an ordinary folder would strand the old keys.
    if picked
        .iter()
        .any(|&id| crate::anim::cel_folder(arena, id).is_some())
    {
        return None;
    }
    super::layers::check_drawing_scope(arena, &picked, false).ok()?;
    let block = with_members(arena, picture, &picked);
    if block
        .iter()
        .any(|&id| !crate::anim::editing::range::layer_editable(arena, id))
    {
        return None;
    }
    // The folder right above the top one, in its folder (where New Layer
    // Folder puts it with that one picked).
    let stack = layers(arena, picture);
    let folder_key = keys_above(arena, picture, Some(top), 1).pop()?;
    let (mut edit, folder) = new_folder(arena, picture, Some(top), false);
    // The picked layers right under it, in their order, above the last
    // layer under the top one that is not picked.
    let at = stack.iter().position(|info| info.id == top)?;
    let mut low = stack[..at]
        .iter()
        .rev()
        .find(|info| !block.contains(&info.id))
        .map(|info| info.order.clone());
    for info in stack.iter().filter(|info| block.contains(&info.id)) {
        let key = sue_core::OrderKey::between(low.as_ref(), Some(&folder_key));
        edit = edit.then(Relate::new(
            Relation::new(picture, CHILD, info.id).ordered(key.clone()),
        ));
        low = Some(key);
    }
    for id in picked {
        if let Some(outer) = folder_of(arena, id) {
            edit = edit.then(Unrelate::new(outer, MEMBER, id));
        }
        edit = edit.then(Relate::new(Relation::new(folder, MEMBER, id)));
    }
    Some((
        Edit::new(tr!("create-folder-and-insert-layer")).then(edit),
        folder,
    ))
}

/// `true` if `layer` is clipped to a layer below it that is not among
/// `merged`: the nearest unclipped layer under it in its folder.
fn clipped_outside(arena: &Arena, picture: EntityId, layer: EntityId, merged: &[EntityId]) -> bool {
    let stack = layers(arena, picture);
    let Some(at) = stack.iter().position(|info| info.id == layer) else {
        return false;
    };
    if !stack[at].style.clip {
        return false;
    }
    let folder = folder_of(arena, layer);
    stack[..at]
        .iter()
        .rev()
        .filter(|info| folder_of(arena, info.id) == folder)
        .find(|info| !info.style.clip)
        .is_some_and(|base| !merged.contains(&base.id))
}

/// What the picked layers show together, as the picture shows them
/// without the folders around them: a full-size raster, every effect,
/// mask, mode and folder in it baked.
fn composite_of(
    arena: &Arena,
    picture: EntityId,
    ids: &[EntityId],
    frame: u32,
    keep: Option<EntityId>,
) -> Option<RasterTile2D> {
    let shown = with_members(arena, picture, ids);
    let picked = outermost(arena, picture, ids);
    // A copy of the picture costs no pixels (they are shared): in it,
    // everything else hides and the picked layers leave their folders.
    let mut alone = arena.clone();
    for info in layers(arena, picture) {
        if !shown.contains(&info.id) {
            let mut hide = SetProperty::new(info.id, picture::VISIBLE, false);
            sue_core::ReversibleTransaction::apply(&mut hide, &mut alone).ok()?;
        }
    }
    for id in &picked {
        if let Some(outer) = folder_of(arena, *id) {
            alone.unrelate(outer, MEMBER, *id);
        }
        // Clipped to a layer that is not merged: its own pixels go in
        // whole, and the merged layer keeps the clip (`merge_picked`).
        if clipped_outside(arena, picture, *id, &shown) {
            let mut unclip = SetProperty::new(*id, picture::CLIP, false);
            sue_core::ReversibleTransaction::apply(&mut unclip, &mut alone).ok()?;
        }
    }
    // Baking a drawing takes the paint and layer effects at the requested
    // time. Do not apply shot-space motion, crop or onion skin to a cel.
    // A surviving lower layer still owns its effect channels after merging.
    let view = crate::anim::timeline(arena, picture).map(|timeline| {
        let at = sue_core::Time::from_frames(i64::from(frame), timeline.rate);
        let mut view = FrameView {
            movies: crate::anim::movie::shown(arena, timeline, shown.iter().copied(), at),
            ..Default::default()
        };
        for &id in &shown {
            let Ok(entity) = arena.get_by_id(id) else {
                continue;
            };
            if let Some(swatch) = super::swatches::link(entity)
                && let Some(color) = super::swatches::animation::animated(arena, swatch, at)
            {
                view.fill_colors.push((id, color));
            }
            if Some(id) != keep
                && let Some(effect) = crate::anim::motion::fx::sample(entity, at)
            {
                view.fx.push((id, effect));
            }
        }
        view.fill_colors.sort_unstable_by_key(|item| item.0);
        view.fx.sort_unstable_by_key(|item| item.0);
        view
    });
    flatten_view(&alone, picture, RenderOptions::default(), view.as_ref())
}

/// The properties a raster layer made from others keeps of the one it
/// stands for: its name, flags and color, not how it was laid on (the
/// pixels have that baked in) nor its effects or lighting recipe.
fn kept_properties(source: &sue_core::Entity) -> Vec<(String, Value)> {
    source
        .properties()
        .iter()
        .filter(|(key, _)| {
            !key.starts_with("effect.")
                && !key.starts_with("shade.")
                && *key != super::linked::SOURCE
                && *key != super::swatches::LINK
                && ![
                    picture::OPACITY,
                    picture::BLEND,
                    picture::X,
                    picture::Y,
                    picture::VISIBLE,
                    picture::CLIP,
                    super::OPEN,
                    super::MASK_ON,
                ]
                .contains(key)
                // A replacement raster carries only the visible ink. The
                // source entity (including inactive language drafts and
                // readings) returns intact when the conversion is undone.
                && !key.starts_with("sue.paint.script.")
                && (source.class() != super::TEXT || !key.starts_with("text."))
        })
        .map(|(key, value)| (key.to_owned(), value.clone()))
        .collect()
}

/// The edit that replaces the picked layers with one raster layer of what
/// they show together (Merge Selected Layers, and Merge on a folder):
/// effects, masks, modes and folders baked. With a folder picked, the
/// result takes the topmost picked one's name and place; else it is the
/// lowest picked layer, as before. Answers the merged layer.
///
/// # Errors
/// If fewer than two layers are picked and none is a folder, or one is
/// locked, or the selection includes only part of a world.
pub fn merge_picked(
    arena: &Arena,
    picture: EntityId,
    ids: &[EntityId],
    frame: u32,
) -> Result<(Edit, EntityId), String> {
    let picked = outermost(arena, picture, ids);
    let folders = picked.iter().any(|id| is_folder(arena, *id));
    if picked.len() < 2 && !folders {
        return Err(tr!("pick-two-more-raster-layers-merge"));
    }
    super::layers::check_drawing_scope(arena, &picked, true)?;
    let all = with_members(arena, picture, &picked);
    check_world_selection(arena, picture, &all)?;
    // A plain raster layer at the bottom takes the pixels in; else a new
    // layer does, in the topmost picked one's place.
    let lowest = picked.first().copied().filter(|id| {
        !folders
            && arena
                .get_by_id(*id)
                .is_ok_and(|entity| entity.class() == class::LAYER)
            && super::raster(arena, *id).is_some()
    });
    // Do not remove a light without its base, or bake an image while leaving
    // its clipped shadow attached to a different drawing.
    for id in picture::layers(arena, picture) {
        let Ok(layer) = arena.get_by_id(id) else {
            continue;
        };
        let Some(source) = layer.property("shade.source").and_then(Value::as_entity) else {
            if layer.property("shade.version").is_some() && all.contains(&id) {
                return Err(tr!("shade-light-unlinked"));
            }
            continue;
        };
        if all.contains(&source) != all.contains(&id) {
            return Err(tr!("shade-merge-pair"));
        }
        if all.contains(&id) {
            crate::shading::timing::check_bake(arena, picture, source, id, lowest != Some(source))?;
        }
    }
    if let Some(locked) = all
        .iter()
        .filter_map(|id| arena.get_by_id(*id).ok())
        .find(|entity| picture::is_locked(entity))
    {
        return Err(tr!("is-locked", name = locked.name()));
    }
    // The lowest picked layer clipped to one that is not merged: the
    // merged layer stays clipped to it, as the lowest one was.
    let keep_clip = picked
        .first()
        .is_some_and(|lowest| clipped_outside(arena, picture, *lowest, &all));
    let label = tr!("merge-selected-layers");
    let tile = composite_of(arena, picture, &picked, frame, lowest)
        .ok_or(tr!("the-picture-has-no-size"))?;
    let (mut edit, into) = match lowest {
        Some(into) => {
            let edit = Edit::new(&label)
                .then(sue_core::txn::ReplaceComponent::new(into, tile, &label))
                .then(SetProperty::new(into, picture::X, 0_i64))
                .then(SetProperty::new(into, picture::Y, 0_i64))
                .then(SetProperty::new(into, picture::OPACITY, 1.0))
                .then(SetProperty::new(
                    into,
                    picture::BLEND,
                    BlendMode::Normal.name(),
                ))
                .then(SetProperty::new(into, picture::VISIBLE, true))
                .then(SetProperty::new(into, picture::CLIP, keep_clip));
            // Effects and lighting are in the replacement pixels now.
            let effects: Vec<String> = arena
                .get_by_id(into)
                .map(|entity| {
                    entity
                        .properties()
                        .iter()
                        .filter(|(key, _)| key.starts_with("effect.") || key.starts_with("shade."))
                        .map(|(key, _)| key.to_owned())
                        .collect()
                })
                .unwrap_or_default();
            let edit = effects
                .into_iter()
                .fold(edit, |edit, key| edit.then(SetProperty::remove(into, key)));
            (edit, into)
        }
        None => {
            let top = *picked.last().ok_or(tr!("layer-not-picture"))?;
            let (mut edit, id) = raster_in_place_of(arena, picture, top, tile, &label)?;
            if keep_clip {
                edit = edit.then(SetProperty::new(id, picture::CLIP, true));
            }
            (edit, id)
        }
    };
    let gone: Vec<_> = all.iter().copied().filter(|id| *id != into).collect();
    edit = remove_layers(arena, &gone, None, edit);
    if let Some(mask) = mask_of(arena, into) {
        // Its mask is in the pixels now.
        edit = edit.then(DespawnEntity::new(mask));
    }
    let bake = if let &[layer] = picked.as_slice() {
        Bake::Replace { layer, into }
    } else if let Some(folder) = crate::anim::cel_folder(arena, picked[0]) {
        Bake::CombineCels { folder, into }
    } else {
        Bake::Remove
    };
    Ok((bake.timing(arena, picture, &gone, edit)?, into))
}

/// The edit that spawns a raster layer holding `tile` right above `layer`,
/// in its folder, with the properties `layer` keeps (see
/// [`kept_properties`]); the caller removes `layer`.
fn raster_in_place_of(
    arena: &Arena,
    picture: EntityId,
    layer: EntityId,
    tile: RasterTile2D,
    label: &str,
) -> Result<(Edit, EntityId), String> {
    let source = arena.get_by_id(layer).map_err(|error| error.to_string())?;
    let mut fresh = sue_core::Entity::new(source.name(), tile).with_class(class::LAYER);
    for (key, value) in kept_properties(source) {
        fresh = fresh.with_property(&key, value);
    }
    let id = fresh.id();
    let order = super::key_above(arena, picture, Some(layer));
    let mut spawn =
        SpawnEntity::new(fresh).with_relation(Relation::new(picture, CHILD, id).ordered(order));
    if let Some(folder) = folder_of(arena, layer) {
        spawn = spawn.with_relation(Relation::new(folder, MEMBER, id));
    }
    Ok((Edit::new(label).then(spawn), id))
}

/// `true` if Rasterize makes a difference to `layer`: anything but a
/// plain raster layer with no effect on (a folder, a vector, text, frame,
/// 3D or paper layer, or a raster layer whose effects it bakes).
#[must_use]
pub fn rasterizes(arena: &Arena, layer: EntityId) -> bool {
    let Ok(entity) = arena.get_by_id(layer) else {
        return false;
    };
    if entity.class() == super::CORRECTION {
        return false;
    }
    is_folder(arena, layer)
        || entity.class() != class::LAYER
        || !crate::effects::Effects::of(entity, 72.0).is_plain()
}

/// The edit that turns `layer` into a plain raster layer in its place
/// (Rasterize): any kind of layer, its effects baked into its pixels; a
/// folder becomes one layer of what it shows. Its name, flags, opacity,
/// mode, folder and mask stay. Returns the new layer.
///
/// # Errors
/// If there is nothing to rasterize (see [`rasterizes`]) or the layer is
/// locked, or the layer contains only part of a world.
pub fn rasterize_any(
    arena: &Arena,
    picture: EntityId,
    layer: EntityId,
) -> Result<(Edit, EntityId), String> {
    rasterize_at(arena, picture, layer, 0)
}

/// Rasterize a drawing, sampling linked colors and effects at the active frame.
///
/// # Errors
/// Uses the same layer, lock and size checks as [`rasterize_any`].
pub fn rasterize_at(
    arena: &Arena,
    picture: EntityId,
    layer: EntityId,
    frame: u32,
) -> Result<(Edit, EntityId), String> {
    if !rasterizes(arena, layer) {
        return Err(tr!("only-vector-layers-rasterize"));
    }
    let entity = arena.get_by_id(layer).map_err(|error| error.to_string())?;
    if picture::is_locked(entity) {
        return Err(tr!("is-locked", name = entity.name()));
    }
    let folder = is_folder(arena, layer);
    let gone = with_members(arena, picture, &[layer]);
    check_world_selection(arena, picture, &gone)?;
    super::layers::check_cel_merge(arena, gone.iter().copied())?;
    // What the layer itself shows, laid on plainly: its opacity and mode
    // stay properties, its mask stays a mask.
    let mut alone = arena.clone();
    for (key, value) in [
        (picture::OPACITY, Value::from(1.0)),
        (picture::BLEND, Value::from(BlendMode::Normal.name())),
        (picture::VISIBLE, Value::from(true)),
        (picture::CLIP, Value::from(false)),
        (super::MASK_ON, Value::from(false)),
    ] {
        if folder && key == picture::BLEND {
            continue;
        }
        let mut step = SetProperty::new(layer, key, value);
        sue_core::ReversibleTransaction::apply(&mut step, &mut alone)
            .map_err(|error| error.to_string())?;
    }
    if folder && super::folder_blend(arena, layer) != BlendMode::Through {
        // The folder's own mode is how its composite is laid on: kept as
        // the new layer's, and left out of what it shows.
        let mut step = SetProperty::new(layer, picture::BLEND, BlendMode::Normal.name());
        sue_core::ReversibleTransaction::apply(&mut step, &mut alone)
            .map_err(|error| error.to_string())?;
    }
    let tile = composite_of(&alone, picture, &[layer], frame, None)
        .ok_or(tr!("the-picture-has-no-size"))?;
    stand_in(arena, picture, layer, &gone, tile, &tr!("rasterize"))
}

/// The edit that puts `tile` in the place of `layer`, laid on the way
/// `layer` was: its opacity, mode, mask, clip and timing go over to it.
/// `gone` (the layer, and what a folder holds) leave the picture.
pub(crate) fn stand_in(
    arena: &Arena,
    picture: EntityId,
    layer: EntityId,
    gone: &[EntityId],
    tile: RasterTile2D,
    label: &str,
) -> Result<(Edit, EntityId), String> {
    let entity = arena.get_by_id(layer).map_err(|error| error.to_string())?;
    let folder = is_folder(arena, layer);
    let (mut edit, id) = raster_in_place_of(arena, picture, layer, tile, label)?;
    // How it was laid on, kept.
    let style = LayerStyle::of(entity);
    let blend = if folder {
        super::folder_blend(arena, layer)
    } else {
        style.blend
    };
    let blend = if blend == BlendMode::Through {
        BlendMode::Normal
    } else {
        blend
    };
    edit = edit
        .then(SetProperty::new(
            id,
            picture::OPACITY,
            f64::from(style.opacity),
        ))
        .then(SetProperty::new(id, picture::BLEND, blend.name()))
        .then(SetProperty::new(id, picture::VISIBLE, style.visible))
        .then(SetProperty::new(id, picture::CLIP, style.clip));
    // Its mask goes over to the new layer as it is.
    if let Some(mask) = mask_of(arena, layer) {
        edit = edit
            .then(Unrelate::new(layer, MASK, mask))
            .then(Relate::new(Relation::new(id, MASK, mask)))
            .then(SetProperty::new(
                id,
                super::MASK_ON,
                super::mask_on(arena, layer),
            ));
        // The new layer sits at the picture's corner: the mask keeps its
        // place on the canvas, remade over the canvas like the layer.
        edit = mask_over_canvas(arena, picture, layer, edit)?;
    }
    edit = remove_layers(arena, gone, mask_of(arena, layer), edit);
    edit = Bake::Replace { layer, into: id }.timing(arena, picture, gone, edit)?;
    Ok((edit, id))
}

/// `true` when Merge Down can lay `layer` on the layer below as plain
/// pixels: a raster layer of 8-bit color with no mask and no effect.
pub(super) fn merges_plainly(arena: &Arena, layer: EntityId) -> bool {
    arena.get_by_id(layer).is_ok_and(|entity| {
        !is_folder(arena, layer)
            && mask_of(arena, layer).is_none()
            && crate::effects::Effects::of(entity, 72.0).is_plain()
            && super::raster(arena, layer).is_some_and(|tile| tile.format() == PixelFormat::Rgba8)
    })
}

/// The edit that merges `layer` (a folder with what it holds, or a layer
/// with a mask or effects) into the raster layer `below` it (Merge Down):
/// what `layer` shows, its mask, effects, mode and folders baked, laid
/// over `below`'s own pixels and effects. `below` keeps its id, opacity,
/// mode and mask.
///
/// # Errors
/// If `below` is locked or the picture has no size.
pub(super) fn merge_down_baked(
    arena: &Arena,
    picture: EntityId,
    layer: EntityId,
    below: EntityId,
    frame: u32,
) -> Result<Edit, String> {
    let entity = arena.get_by_id(below).map_err(|error| error.to_string())?;
    if picture::is_locked(entity) {
        return Err(tr!("is-locked", name = entity.name()));
    }
    let mut alone = arena.clone();
    for (key, value) in [
        (picture::OPACITY, Value::from(1.0)),
        (picture::BLEND, Value::from(BlendMode::Normal.name())),
        (picture::VISIBLE, Value::from(true)),
        (picture::CLIP, Value::from(false)),
        (super::MASK_ON, Value::from(false)),
    ] {
        let mut step = SetProperty::new(below, key, value);
        sue_core::ReversibleTransaction::apply(&mut step, &mut alone)
            .map_err(|error| error.to_string())?;
    }
    let tile = composite_of(&alone, picture, &[below, layer], frame, Some(below))
        .ok_or(tr!("the-picture-has-no-size"))?;
    let name = arena
        .get_by_id(layer)
        .map(|entity| entity.name().to_owned())
        .unwrap_or_default();
    let mut edit = Edit::new(tr!("merge", name = name))
        .then(sue_core::txn::ReplaceComponent::new(
            below,
            tile,
            tr!("merge-2"),
        ))
        .then(SetProperty::new(below, picture::X, 0_i64))
        .then(SetProperty::new(below, picture::Y, 0_i64));
    // The layer moves to the picture's corner and takes its size; its
    // mask stays where it is on the canvas, remade over the canvas so it
    // lies over the layer's pixels as painting a mask expects.
    edit = mask_over_canvas(arena, picture, below, edit)?;
    for (key, _) in entity.properties().iter() {
        if key.starts_with("effect.") {
            edit = edit.then(SetProperty::remove(below, key));
        }
    }
    let gone = with_members(arena, picture, &[layer]);
    Ok(remove_layers(arena, &gone, None, edit))
}

/// `edit` followed by remaking `layer`'s mask, if it has one, over the
/// whole canvas at its corner, where a layer made of what the picture
/// shows sits: the mask shows the same on the canvas as before.
fn mask_over_canvas(
    arena: &Arena,
    picture: EntityId,
    layer: EntityId,
    edit: Edit,
) -> Result<Edit, String> {
    let size = size_of(arena, picture)?;
    super::convert::mask_resized(arena, layer, edit, [0, 0], [0, 0], |mask, at| {
        super::convert::covered(mask.is_deep(), mask, at, size)
    })
}

/// The entities that belong to `layer` alone and go where it goes (its
/// mask, an image material's image, its cells of lines), with the relation
/// that ties each.
fn attachments(arena: &Arena, layer: EntityId) -> Vec<(&'static str, EntityId)> {
    let mut out: Vec<(&'static str, EntityId)> = mask_of(arena, layer)
        .map(|mask| (MASK, mask))
        .into_iter()
        .collect();
    if let Some(image) = super::linked::embedded(arena, layer) {
        out.push((super::MATERIAL_IMAGE, image));
    }
    // The lines of an endless canvas.
    out.extend(
        crate::endless::store::cells(arena, layer)
            .into_iter()
            .map(|cell| (crate::endless::CELLS, cell)),
    );
    out
}

/// The entities of [`attachments`].
fn attached(arena: &Arena, layer: EntityId) -> Vec<EntityId> {
    attachments(arena, layer)
        .into_iter()
        .map(|(_, id)| id)
        .collect()
}
