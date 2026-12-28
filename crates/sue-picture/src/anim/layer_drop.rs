//! A row can stand for a complete stack of layers. The bottom edge of a
//! folder is below its lowest member, even when that member is hidden.

use super::{
    Arena, DropPlace, Edit, EntityId, HashSet, editing::range, is_animation_folder, setup,
};
use crate::doc;
use std::collections::HashMap;
use sue_model::{SequenceEdit, picture};

#[cfg(test)]
mod tests;

/// Layer palette operations on the children of the same folder.
#[derive(Clone, Copy)]
pub enum LayerShift {
    /// One step forward. Loose artwork can cross a regular folder edge.
    Up,
    /// One step backward, with the same behavior at a folder edge.
    Down,
    /// The top of this stack.
    Front,
    /// The bottom of this stack, above the paper.
    Back,
    /// A recorded drag measured in siblings. A folder counts once.
    By(i64),
}

fn siblings(arena: &Arena, picture: EntityId, parent: Option<EntityId>) -> Vec<EntityId> {
    doc::layers(arena, picture)
        .into_iter()
        .filter(|item| {
            item.kind != sue_model::picture::LayerKind::Paper
                && doc::folder_of(arena, item.id) == parent
        })
        .map(|item| item.id)
        .collect()
}

/// The stack and position used to record a relative layer movement.
#[must_use]
pub fn sibling_position(
    arena: &Arena,
    picture: EntityId,
    layer: EntityId,
) -> Option<(Option<EntityId>, usize)> {
    let parent = doc::folder_of(arena, layer);
    let at = siblings(arena, picture, parent)
        .iter()
        .position(|&id| id == layer)?;
    Some((parent, at))
}

/// Move an entire row with its children. A keyboard nudge must never tear
/// a folder apart or silently change a drawing's assigned exposures.
/// Use an explicit drop to take a drawing off its animation track.
#[must_use]
pub fn shift_layer(
    arena: &Arena,
    picture: EntityId,
    layer: EntityId,
    shift: LayerShift,
) -> Option<Edit> {
    let parent = doc::folder_of(arena, layer);
    let rows = siblings(arena, picture, parent);
    let at = rows.iter().position(|&id| id == layer)?;
    let last = rows.len() - 1;
    let dest = match shift {
        LayerShift::Front => last,
        LayerShift::Back => 0,
        LayerShift::Up => (at + 1).min(last),
        LayerShift::Down => at.saturating_sub(1),
        LayerShift::By(by) => (at as i64).saturating_add(by).clamp(0, last as i64) as usize,
    };
    let target = rows[dest];
    let up = dest > at || matches!(shift, LayerShift::Up);
    let edge = if up {
        DropPlace::Above
    } else {
        DropPlace::Below
    };
    if matches!(shift, LayerShift::Up | LayerShift::Down)
        && !doc::is_folder(arena, layer)
        && !parent.is_some_and(|id| is_animation_folder(arena, id))
    {
        if dest == at {
            // Crossing the outer edge of an ordinary folder leaves its
            // contents behind. Stop at an enclosing animation folder.
            let outer = parent?;
            if doc::folder_of(arena, outer).is_some_and(|id| is_animation_folder(arena, id)) {
                return None;
            }
            return drop_layer_at(arena, picture, layer, outer, edge);
        }
        if doc::is_folder(arena, target) && !is_animation_folder(arena, target) {
            if up && let Some(&bottom) = siblings(arena, picture, Some(target)).first() {
                return drop_layer_at(arena, picture, layer, bottom, DropPlace::Below);
            }
            return drop_layer_at(arena, picture, layer, target, DropPlace::Into);
        }
    }
    drop_layer_at(arena, picture, layer, target, edge)
}

/// True for an animation folder or a wrapper that carries one. A complete
/// timeline track can sit alongside another one, never inside its cels.
#[must_use]
pub fn contains_animation_folder(arena: &Arena, picture: EntityId, layer: EntityId) -> bool {
    is_animation_folder(arena, layer)
        || (doc::is_folder(arena, layer)
            && doc::members(arena, picture, layer)
                .into_iter()
                .any(|id| is_animation_folder(arena, id)))
}

/// Like [`super::drop_layer`] with a specific edge. Both edges of a folder
/// are outside its contents. Only the center puts a layer inside it.
#[must_use]
pub fn drop_layer_at(
    arena: &Arena,
    picture: EntityId,
    layer: EntityId,
    onto: EntityId,
    place: DropPlace,
) -> Option<Edit> {
    drop_layers_at(arena, picture, &[layer], onto, place)
}

/// Drop all picked layers as one block, retaining their original stacking
/// order. A picked folder brings its children. The target itself stays put.
/// Refuse the entire drop if any part of the move is unavailable.
#[must_use]
pub fn drop_layers_at(
    arena: &Arena,
    picture: EntityId,
    layers: &[EntityId],
    onto: EntityId,
    place: DropPlace,
) -> Option<Edit> {
    let picked: HashSet<_> = layers.iter().copied().filter(|&id| id != onto).collect();
    if picked.is_empty() {
        return None;
    }
    let stack: Vec<_> = doc::layers(arena, picture)
        .into_iter()
        .map(|info| info.id)
        .collect();
    if !stack.contains(&onto) || picked.iter().any(|id| !stack.contains(id)) {
        return None;
    }
    let folders = picked.iter().any(|&id| doc::is_folder(arena, id));
    let mut roots = Vec::new();
    let mut members = HashSet::new();
    for &id in &stack {
        if folders
            && doc::folders_around(arena, id)
                .iter()
                .any(|p| picked.contains(p))
        {
            members.insert(id);
        } else if picked.contains(&id) {
            members.insert(id);
            roots.push(id);
        }
    }
    if members.contains(&onto) {
        return None;
    }
    let block: Vec<_> = stack
        .iter()
        .copied()
        .filter(|id| members.contains(id))
        .collect();
    let target_folder = doc::is_folder(arena, onto);
    let inside = target_folder && place == DropPlace::Into;
    let folder = if inside {
        Some(onto)
    } else {
        doc::folder_of(arena, onto)
    };
    // Stacking order is bottom first. Ignore the moving block while
    // finding the insertion point, even when extracting a folder member.
    let low = if inside || place == DropPlace::Below {
        let below_contents = target_folder && place == DropPlace::Below;
        stack
            .iter()
            .copied()
            .filter(|id| !members.contains(id))
            .take_while(|&id| {
                id != onto && !(below_contents && doc::folders_around(arena, id).contains(&onto))
            })
            .last()
    } else {
        Some(onto)
    };
    let at = stack.iter().position(|id| members.contains(id))?;
    let stays = at.checked_sub(1).map(|i| stack[i]) == low
        && stack.get(at..at + block.len()) == Some(block.as_slice());
    let mut edit = Edit::new(tr!("move-layer"));
    if !stays {
        edit = edit.then(doc::move_block(arena, picture, &block, low)?);
    }
    for &layer in &roots {
        if doc::folder_of(arena, layer) != folder {
            edit = edit.then(doc::set_folder(arena, layer, folder)?);
        }
    }
    if edit.is_empty() {
        return None;
    }
    with_timing(arena, picture, &roots, &block, folder, edit)
}

// Only the roots change parent. The rest of the moving block must also
// permit the move, but keeps all of its internal folder and timing links.
pub(super) fn with_timing(
    arena: &Arena,
    picture: EntityId,
    roots: &[EntityId],
    block: &[EntityId],
    folder: Option<EntityId>,
    mut edit: Edit,
) -> Option<Edit> {
    if !range::layer_editable(arena, folder.unwrap_or(picture))
        || block.iter().any(|&id| !range::layer_editable(arena, id))
    {
        return None;
    }
    if let Some(parent) = folder {
        if !doc::is_folder(arena, parent)
            || picture::picture_of(arena, parent) != Some(picture)
            || block.contains(&parent)
        {
            return None;
        }
        if block.iter().any(|&id| is_animation_folder(arena, id))
            && std::iter::once(parent)
                .chain(doc::folders_around(arena, parent))
                .any(|id| is_animation_folder(arena, id))
        {
            return None;
        }
    }

    let mut leaving = HashMap::<_, HashSet<_>>::new();
    for &id in roots {
        if let Some(from) = super::cel_folder(arena, id)
            && Some(from) != folder
        {
            leaving.entry(from).or_default().insert(id);
        }
    }
    if leaving.is_empty() {
        return Some(edit);
    }
    // One delta per owner, even when several departing drawings share a
    // row. Edit clips in place to keep holds, IDs, metadata and tie order.
    for entry in setup::timelines(arena, picture) {
        let owner = entry.aside.unwrap_or(picture);
        let sequence = super::timeline(arena, owner)?;
        let mut output = None;
        for (row, track) in sequence
            .tracks
            .iter()
            .enumerate()
            .filter(|(_, t)| t.kind == super::CELS)
        {
            // A legacy row without a folder can still show the moved layer.
            let Some(cels) = super::track_folder(track).and_then(|from| leaving.get(&from)) else {
                continue;
            };
            for (i, clip) in track.clips().iter().enumerate() {
                if super::key_cel(clip).is_some_and(|id| cels.contains(&id)) {
                    let out = output.get_or_insert_with(|| sequence.clone());
                    let blank = &mut out.tracks[row].clips_mut()[i];
                    blank.source = picture;
                    blank.properties.set(super::BLANK, true);
                }
            }
        }
        if let Some(out) = output
            && let Some(change) = SequenceEdit::between(owner, tr!("edit-track"), sequence, &out)
        {
            edit = edit.then(change);
        }
    }
    Some(edit)
}
