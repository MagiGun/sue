//! Copy the drawings of an exposure range. The clipboard retains references,
//! so check both ends against the live picture before building any spawns.

use super::*;
use crate::anim::editing::{WANTED_CEL, wanted_cels};
use crate::three::world;
use std::collections::{HashMap, HashSet};

fn incompatible() -> String {
    tr!("paste-copied-cels-selection")
}

fn stale() -> String {
    tr!("paste-copied-cels-stale")
}

/// A folder must still have one unambiguous editable exposure track.
/// A locked source could have been copied using ordinary Copy Frames.
fn check_folder(
    arena: &Arena,
    picture: EntityId,
    sequence: &Sequence,
    folder: EntityId,
) -> Result<(), String> {
    let mut rows = sequence
        .tracks
        .iter()
        .filter(|track| track.kind == CELS && anim::track_folder(track) == Some(folder));
    let track = rows.next().ok_or_else(stale)?;
    if rows.next().is_some()
        || !anim::is_animation_folder(arena, folder)
        || picture::picture_of(arena, folder) != Some(picture)
        || doc::folders_around(arena, folder)
            .iter()
            .any(|&id| anim::is_animation_folder(arena, id))
    {
        return Err(stale());
    }
    if !editable(arena, track) {
        return Err(tr!("timeline-locked-rows"));
    }
    if let Some(camera) = world::owner(arena, folder) {
        world::cels::check_folder(arena, picture, camera, folder)?;
    }
    Ok(())
}

fn unique_name(name: &str, taken: &mut HashSet<String>) -> String {
    if !name.trim().is_empty() && taken.insert(name.to_owned()) {
        return name.to_owned();
    }
    let base = tr!("copy", source = name).trim().to_owned();
    let mut candidate = base.clone();
    let mut suffix = 2;
    while !taken.insert(candidate.clone()) {
        candidate = format!("{base} {suffix}");
        suffix += 1;
    }
    candidate
}

/// Overwriting an exposure also displaces its held drawing. Check the
/// leading hold and every key in the pasted span, excluding the far edge.
fn check_replaced(
    arena: &Arena,
    picture: EntityId,
    track: &Track,
    folder: EntityId,
    rate: Rate,
    range: std::ops::Range<u32>,
) -> Result<(), String> {
    for (_, cel, _) in anim::visible_keys(track, rate, range) {
        let Some(id) = cel else { continue };
        let entity = arena.get_by_id(id).map_err(|_| stale())?;
        if anim::cel_folder(arena, id) != Some(folder)
            || picture::picture_of(arena, id) != Some(picture)
        {
            return Err(stale());
        }
        if picture::is_locked(entity) {
            return Err(tr!("timeline-locked-rows"));
        }
    }
    Ok(())
}

/// Plan all rows together. A light table reference between two selected
/// drawings can then point to its copy even across folders.
pub(super) fn prepare(
    arena: &Arena,
    picture: EntityId,
    sequence: &Sequence,
    indices: &[usize],
    at: u32,
    frames: &Frames,
) -> Result<(Edit, Frames), String> {
    let stack = doc::layers(arena, picture);
    let mut sources = HashSet::new();
    let mut destinations = HashSet::new();
    let mut roots = HashMap::new();
    let mut block = Vec::new();
    let mut keys = Vec::new();
    for (row, &index) in frames.rows.iter().zip(indices) {
        let track = &sequence.tracks[index];
        let from = row.target.layer.ok_or_else(incompatible)?;
        let to = anim::track_folder(track).ok_or_else(incompatible)?;
        if track.kind != CELS
            || !sources.insert(from)
            || !destinations.insert(to)
            || !motion::accepts(arena, to, &row.keys)
        {
            return Err(incompatible());
        }
        check_folder(arena, picture, sequence, from)?;
        if to != from {
            check_folder(arena, picture, sequence, to)?;
        }
        check_replaced(
            arena,
            picture,
            track,
            to,
            sequence.rate,
            at..at + frames.span,
        )?;
        let plane = world::owner(arena, to).is_some();
        let mut selected = HashSet::new();
        let mut taken: HashSet<_> = stack
            .iter()
            .filter(|layer| doc::folder_of(arena, layer.id) == Some(to))
            .map(|layer| layer.name.clone())
            .collect();
        // Reserve names of drawings requested on explicit blanks too.
        taken.extend(
            wanted_cels(track, sequence.rate)
                .into_iter()
                .map(|(_, name)| name),
        );
        for (_, clip) in &row.runs {
            let Some(id) = anim::key_cel(clip) else {
                if let Some(name) = clip.properties.get(WANTED_CEL).and_then(Value::as_str) {
                    taken.insert(name.to_owned());
                }
                continue;
            };
            if selected.insert(id) {
                anim::cels::duplicate_source(arena, picture, from, Some(id))?;
                if plane && !world::cels::raster(arena, id) {
                    return Err(tr!("world-cels-raster"));
                }
            }
        }
        // Keep source stack order, including all nested folders. Insert
        // one contiguous block directly below the destination folder.
        let before = block.len();
        for layer in &stack {
            let id = layer.id;
            if selected.contains(&id) {
                roots.insert(id, (Some(to), unique_name(&layer.name, &mut taken)));
            } else if !doc::folders_around(arena, id)
                .iter()
                .any(|parent| selected.contains(parent))
            {
                continue;
            }
            if layer.locked
                || doc::mask_of(arena, id)
                    .is_some_and(|mask| arena.get_by_id(mask).is_ok_and(picture::is_locked))
            {
                return Err(tr!("timeline-locked-rows"));
            }
            block.push(id);
        }
        let pos = stack
            .iter()
            .position(|layer| layer.id == to)
            .ok_or_else(stale)?;
        let below = pos.checked_sub(1).map(|i| &stack[i].order);
        keys.extend(anim::cels::keys_between(
            below,
            Some(&stack[pos].order),
            block.len() - before,
        ));
    }
    let (edit, copies) = doc::duplicate_block(arena, picture, &block, keys, &roots)?;
    let mut remapped = frames.clone();
    for row in &mut remapped.rows {
        for (_, clip) in &mut row.runs {
            if let Some(id) = anim::key_cel(clip) {
                clip.source = *copies.get(&id).ok_or_else(stale)?;
            }
            for value in clip.properties.values_mut() {
                value.remap_entities(&mut |old| copies.get(&old).copied().unwrap_or(old));
            }
        }
    }
    Ok((edit, remapped))
}

#[cfg(test)]
mod tests;
