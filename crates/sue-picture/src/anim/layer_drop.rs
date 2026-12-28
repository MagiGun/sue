//! A row can stand for a complete stack of layers. The bottom edge of a
//! folder is below its lowest member, even when that member is hidden.

use super::{Arena, DropPlace, Edit, EntityId, HashSet, is_animation_folder, set_folder};
use crate::doc;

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
    if layer == onto {
        return None;
    }
    let stack: Vec<_> = doc::layers(arena, picture)
        .into_iter()
        .map(|info| info.id)
        .collect();
    if !stack.contains(&layer) || !stack.contains(&onto) {
        return None;
    }
    let mut members = HashSet::from([layer]);
    if doc::is_folder(arena, layer) {
        members.extend(doc::members(arena, picture, layer));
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
    if let Some(parent) = folder
        && block.iter().any(|&id| is_animation_folder(arena, id))
        && std::iter::once(parent)
            .chain(doc::folders_around(arena, parent))
            .any(|id| is_animation_folder(arena, id))
    {
        return None;
    }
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
    let moved = if stays {
        None
    } else {
        Some(doc::move_block(arena, picture, &block, low)?)
    };
    let joined = set_folder(arena, layer, folder);
    if moved.is_none() && joined.is_none() {
        return None;
    }
    let mut edit = Edit::new(tr!("move-layer"));
    for step in [moved, joined].into_iter().flatten() {
        edit = edit.then(step);
    }
    Some(edit)
}
