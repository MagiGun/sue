//! A live plane links one native layer or one ordinary folder to the camera.
//! The picture still owns the children, their order, masks and animation.

use std::collections::HashMap;

use super::{Arena, CAMERA, Entity, EntityId, class, direct_owner, doc, picture};
use crate::{anim, camera, three, vector};

/// Whether this source is edited in its native tools on the flat canvas.
/// A child shares its attached folder's plane. Use [`super::can_attach`] to
/// check an unattached layer for the selected camera.
#[must_use]
pub fn is_live_plane(arena: &Arena, id: EntityId) -> bool {
    arena
        .get_by_id(super::member(arena, id))
        .is_ok_and(|entity| native(arena, entity))
}

pub(super) fn native(arena: &Arena, entity: &Entity) -> bool {
    match entity.class() {
        vector::CLASS | doc::TEXT => true,
        class::FOLDER => ordinary(arena, entity.id()),
        _ => false,
    }
}

fn ordinary(arena: &Arena, folder: EntityId) -> bool {
    doc::is_folder(arena, folder)
        && !anim::is_animation_folder(arena, folder)
        && !camera::is_camera(arena, folder)
}

// Direct links win after a layer move. Never follow a camera back into
// its own shot or hide an unrelated drawing through a stale folder link.
pub(super) fn link(arena: &Arena, id: EntityId) -> Option<(EntityId, EntityId)> {
    if let Some(world) = direct_owner(arena, id) {
        return Some((id, world));
    }
    let mut current = doc::folder_of(arena, id)?;
    if three::is_3d(arena, id) || (doc::is_folder(arena, id) && !ordinary(arena, id)) {
        return None;
    }
    for depth in 0..=32 {
        if let Some(world) = direct_owner(arena, current) {
            let cel = depth == 0 && anim::is_animation_folder(arena, current);
            return ((cel || ordinary(arena, current))
                && picture::picture_of(arena, id) == picture::picture_of(arena, current))
            .then_some((current, world));
        }
        if !ordinary(arena, current) {
            break;
        }
        current = doc::folder_of(arena, current)?;
    }
    None
}

/// The same source list drives both projection and held camera invalidation.
/// A loose vector or text layer needs no second walk over the picture.
pub(crate) fn live_layers(
    arena: &Arena,
    picture: EntityId,
    members: &[EntityId],
) -> HashMap<EntityId, Vec<EntityId>> {
    let mut roots = HashMap::new();
    let mut folders = false;
    for &id in members {
        if let Ok(entity) = arena.get_by_id(id)
            && native(arena, entity)
        {
            folders |= entity.class() == class::FOLDER;
            roots.insert(id, vec![id]);
        }
    }
    if folders {
        for id in picture::layers(arena, picture) {
            let root = super::member(arena, id);
            if root != id
                && let Some(children) = roots.get_mut(&root)
            {
                children.push(id);
            }
        }
    }
    roots
}

// Do not adopt a subtree containing a camera or another World member.
// The same limit as folders_around keeps even a malformed tree finite.
pub(super) fn candidate(arena: &Arena, picture: EntityId, layer: &Entity) -> bool {
    if !native(arena, layer) {
        return false;
    }
    if layer.class() != class::FOLDER {
        return doc::raster(arena, layer.id()).is_some();
    }
    let mut seen = std::collections::HashSet::from([layer.id()]);
    let mut folders = vec![(layer.id(), 0)];
    while let Some((folder, depth)) = folders.pop() {
        for child in arena.relations().targets(folder, doc::MEMBER) {
            if depth > 32
                || !seen.insert(child)
                || doc::folder_of(arena, child) != Some(folder)
                || picture::picture_of(arena, child) != Some(picture)
                || !arena.relations().targets(child, CAMERA).is_empty()
                || three::is_3d(arena, child)
            {
                return false;
            }
            let Ok(entity) = arena.get_by_id(child) else {
                return false;
            };
            if ordinary(arena, child) {
                folders.push((child, depth + 1));
            } else if picture::LayerKind::of(entity) != picture::LayerKind::Raster
                && !matches!(
                    entity.class(),
                    doc::FILL_LAYER | doc::GRADIENT_LAYER | doc::MATERIAL_LAYER | doc::CORRECTION
                )
            {
                return false;
            }
        }
    }
    true
}
