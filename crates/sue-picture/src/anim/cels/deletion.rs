//! Keep assignments in sync with the layers shared by every timeline.

use std::collections::{HashMap, HashSet};

use sue_core::{Arena, EntityId, ReversibleTransaction};
use sue_model::{Clip, SequenceEdit, Track};

use crate::anim::{self, Edit, setup};
use crate::three::world;

/// Extend a layer deletion with its timeline changes. A unique sibling
/// with the deleted cel's name takes over its exposures. Return that layer
/// to select when deleting a single exposed drawing on the active timeline.
#[must_use]
pub fn without_layers(
    arena: &Arena,
    picture: EntityId,
    gone: &[EntityId],
    mut edit: Edit,
) -> (Edit, Option<EntityId>) {
    let timelines = setup::timelines(arena, picture);
    if timelines.is_empty() {
        return (edit, None);
    }
    let gone: HashSet<_> = gone.iter().copied().collect();
    // Two surviving siblings with one name are ambiguous, even when
    // only one of them is currently assigned.
    let mut siblings = HashMap::new();
    for layer in anim::index::layers(arena, picture) {
        let name = layer.entity.name();
        if !gone.contains(&layer.id)
            && !name.is_empty()
            && let Some(folder) = anim::cel_folder(arena, layer.id)
        {
            siblings
                .entry((folder, name))
                .and_modify(|id| *id = None)
                .or_insert(Some(layer.id));
        }
    }
    let replacement = |id, folder: Option<EntityId>| {
        let folder = folder?;
        if anim::cel_folder(arena, id) != Some(folder) {
            return None;
        }
        let name = arena.get_by_id(id).ok()?.name();
        let sibling = siblings.get(&(folder, name)).copied().flatten()?;
        (!world::is_world(arena, sibling) && world::owner(arena, sibling).is_none())
            .then_some(sibling)
    };
    let removed_track = |track: &Track| {
        let layer = setup::track_layer(track).or_else(|| {
            (track.kind == anim::CELS || track.kind == setup::CAMERA)
                .then(|| anim::track_folder(track))
                .flatten()
        });
        layer.is_some_and(|id| gone.contains(&id))
    };
    let removed_cel = |clip: &Clip| anim::key_cel(clip).is_some_and(|id| gone.contains(&id));
    let mut select = None;
    for entry in timelines {
        let owner = entry.aside.unwrap_or(picture);
        let Some(sequence) = anim::timeline(arena, owner) else {
            continue;
        };
        if !sequence.tracks.iter().any(|track| {
            removed_track(track)
                || (track.kind == anim::CELS && track.clips().iter().any(removed_cel))
        }) {
            continue;
        }
        let mut out = sequence.clone();
        out.tracks.retain(|track| !removed_track(track));
        for track in out
            .tracks
            .iter_mut()
            .filter(|track| track.kind == anim::CELS)
        {
            let folder = anim::track_folder(track);
            for clip in track.clips_mut() {
                if !removed_cel(clip) {
                    continue;
                }
                // Changing only the source preserves holds, labels and
                // planned blanks. An unmatched drawing leaves a blank.
                if let Some(id) = replacement(clip.source, folder) {
                    clip.source = id;
                    if entry.aside.is_none() && gone.len() == 1 {
                        select = Some(id);
                    }
                } else {
                    clip.source = picture;
                    clip.properties.set(anim::BLANK, true);
                }
            }
        }
        if let Some(change) = SequenceEdit::between(owner, edit.label(), sequence, &out) {
            edit = edit.then(change);
        }
    }
    (edit, select)
}
