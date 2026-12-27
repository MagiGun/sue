//! A drawing plane can be an ordinary animation folder. Its placement
//! and camera link belong to the folder. Each exposure points at a real
//! raster layer, including the original drawing used for the first cel.

use sue_core::txn::{Relate, Rename, SetExtension, SetProperty, Unrelate};
use sue_core::{Arena, EntityId, PixelFormat, Rate, Relation, Time, Value};
use sue_model::{Clip, Sequence, Track, class, picture};

use super::{CAMERA, PLANE_FACING, check_member, check_world};
use crate::anim::{self, motion, setup};
use crate::doc::{self, Edit};

#[cfg(test)]
mod tests;

pub(crate) fn raster(arena: &Arena, id: EntityId) -> bool {
    arena
        .get_by_id(id)
        .is_ok_and(|entity| matches!(entity.class(), class::LAYER | class::IMAGE))
        && doc::raster(arena, id).is_some_and(|tile| tile.format() == PixelFormat::Rgba8)
}

fn check_plane(
    arena: &Arena,
    picture: EntityId,
    world: EntityId,
    plane: EntityId,
) -> Result<(), String> {
    check_world(arena, picture, world)?;
    check_member(arena, world, plane, true)?;
    if !raster(arena, plane)
        || !setup::standalone_layer(arena, plane)
        || arena.relations().targets(plane, CAMERA) != [world]
    {
        return Err(tr!("world-cels-plain"));
    }
    if let Some(sequence) = anim::timeline(arena, picture)
        && let Some(track) = setup::track_of_layer(sequence, plane)
        && !anim::editing::range::editable(arena, &sequence.tracks[track])
    {
        return Err(tr!("timeline-locked-rows"));
    }
    Ok(())
}

/// Whether this drawing can become a cel without nesting animation folders.
#[must_use]
pub fn can_convert(arena: &Arena, picture: EntityId, world: EntityId, plane: EntityId) -> bool {
    check_plane(arena, picture, world, plane).is_ok()
}

/// Keep the row's order, notes and timing. A layer clip ends by itself,
/// but an exposure holds until the next assignment. Fill the gaps with
/// explicit blanks so a trimmed drawing stays trimmed.
fn exposures(row: &mut Track, picture: EntityId, folder: EntityId, plane: EntityId, end: Time) {
    row.kind = anim::CELS.to_owned();
    row.properties.remove(setup::TRACK_LAYER);
    row.properties
        .set(anim::TRACK_FOLDER, Value::Entity(folder));
    let blank = |from, to| {
        let mut clip = Clip::new(picture, from, to - from);
        clip.properties.set(anim::BLANK, true);
        clip
    };
    let mut cursor = Time::ZERO;
    for mut clip in std::mem::take(row.clips_mut()) {
        let from = clip.start.max(cursor);
        let to = clip.end().min(end);
        if from >= to {
            continue;
        }
        if from > cursor {
            row.clips_mut().push(blank(cursor, from));
        }
        clip.source = plane;
        clip.start = from;
        clip.duration = to - from;
        row.clips_mut().push(clip);
        cursor = to;
    }
    if cursor < end {
        row.clips_mut().push(blank(cursor, end));
    }
}

// A plane or camera added since the timeline was created may have no row.
fn ensure_track(arena: &Arena, sequence: &mut Sequence, layer: EntityId, length: u32) -> usize {
    if let Some(index) = setup::track_of_layer(sequence, layer) {
        return index;
    }
    let name = arena.get_by_id(layer).map_or("", sue_core::Entity::name);
    let index = sequence.tracks.len();
    sequence
        .tracks
        .push(setup::layer_track(name, layer, sequence.rate, length));
    index
}

/// Wrap the existing raster in place. Returns one undo step, the world
/// member to select and the row of its cels. A picture without a timeline
/// starts with one second at 24 frames per second.
///
/// # Errors
/// The drawing must pass [`can_convert`].
pub fn convert(
    arena: &Arena,
    picture: EntityId,
    world: EntityId,
    plane: EntityId,
) -> Result<(Edit, EntityId, usize), String> {
    check_plane(arena, picture, world, plane)?;
    let layer = arena.get_by_id(plane).map_err(|error| error.to_string())?;
    let (wrap, folder) = doc::new_folder(arena, picture, Some(plane), true);
    let mut edit = Edit::new(tr!("world-cels-convert"))
        .then(wrap)
        .then(Rename::new(folder, layer.name()))
        .then(Rename::new(plane, "1"))
        .then(SetProperty::new(folder, anim::ANIMATION, true))
        .then(Unrelate::new(plane, CAMERA, world))
        .then(Relate::new(Relation::new(folder, CAMERA, world)));
    for key in motion::PLACEMENT_VALUES.into_iter().chain([PLANE_FACING]) {
        if let Some(value) = layer.property(key) {
            edit = edit
                .then(SetProperty::new(folder, key, value.clone()))
                .then(SetProperty::remove(plane, key));
        }
    }
    edit = super::parent::transfer(arena, plane, folder, edit);
    edit = edit.then(motion::move_placement_keys(arena, plane, folder));

    let (mut sequence, length) = match anim::timeline(arena, picture) {
        Some(sequence) => (sequence.clone(), anim::length(arena, picture)),
        None => {
            edit = edit.then(SetProperty::new(picture, anim::LENGTH, 24_i64));
            (setup::new_sequence(arena, picture, 24, 24), 24)
        }
    };
    if setup::standalone_layer(arena, world) {
        ensure_track(arena, &mut sequence, world, length);
    }
    let index = ensure_track(arena, &mut sequence, plane, length);
    let end = Time::from_frames(i64::from(length), sequence.rate);
    exposures(&mut sequence.tracks[index], picture, folder, plane, end);
    Ok((
        edit.then(SetExtension::set(picture, sequence)),
        folder,
        index,
    ))
}

/// Add a blank drawing at a held or blank frame. On an assignment, use
/// the next free frame. The returned frame is where the playhead belongs.
///
/// # Errors
/// Requires an editable world animation folder with raster cels, an
/// editable timeline row, and space for a new assignment.
pub fn new_cel(
    arena: &Arena,
    picture: EntityId,
    world: EntityId,
    folder: EntityId,
    frame: u32,
) -> Result<(Edit, EntityId, u32), String> {
    check_folder(arena, picture, world, folder)?;
    anim::cels::new_cel_with_frame(arena, picture, folder, frame)
}

/// Both creating and duplicating a plane cel must respect the same
/// camera, folder and drawing constraints.
pub(crate) fn check_folder(
    arena: &Arena,
    picture: EntityId,
    world: EntityId,
    folder: EntityId,
) -> Result<(), String> {
    check_world(arena, picture, world)?;
    check_member(arena, world, folder, true)?;
    if !anim::is_animation_folder(arena, folder)
        || arena.relations().targets(folder, CAMERA) != [world]
    {
        return Err(tr!("not-an-animation-folder"));
    }
    // The ordinary cel command copies a folder cel's entire structure.
    // Only direct raster drawings are valid sources for a plane.
    if anim::cels(arena, picture, folder)
        .into_iter()
        .any(|id| !drawing(arena, picture, folder, id))
    {
        return Err(tr!("world-cels-raster"));
    }
    Ok(())
}

fn drawing(arena: &Arena, picture: EntityId, folder: EntityId, id: EntityId) -> bool {
    doc::folder_of(arena, id) == Some(folder)
        && picture::picture_of(arena, id) == Some(picture)
        && arena.relations().targets(id, CAMERA).is_empty()
        && raster(arena, id)
}

fn row(arena: &Arena, picture: EntityId, folder: EntityId) -> Option<(&Track, Rate)> {
    if !anim::is_animation_folder(arena, folder)
        || picture::picture_of(arena, folder) != Some(picture)
    {
        return None;
    }
    let sequence = anim::timeline(arena, picture)?;
    let track = sequence
        .tracks
        .iter()
        .find(|track| track.kind == anim::CELS && anim::track_folder(track) == Some(folder))?;
    Some((track, sequence.rate))
}

/// The actual drawing to edit at this frame. Blanks, missing drawings
/// and layers that have since left the folder have no paint target.
#[must_use]
pub fn held(arena: &Arena, picture: EntityId, folder: EntityId, frame: u32) -> Option<EntityId> {
    if frame >= anim::length(arena, picture) {
        return None;
    }
    let (track, rate) = row(arena, picture, folder)?;
    anim::cel_at(track, rate, frame).filter(|&id| drawing(arena, picture, folder, id))
}

/// Jump to the nearest drawn exposure strictly before or after the
/// playhead. Skip blanks and missing drawings and stop at either end.
#[must_use]
pub fn step(
    arena: &Arena,
    picture: EntityId,
    folder: EntityId,
    frame: u32,
    forward: bool,
) -> Option<(EntityId, u32)> {
    let (track, rate) = row(arena, picture, folder)?;
    let length = anim::length(arena, picture);
    let clips = track.clips();
    let at = |clip: &Clip| crate::anim::frame_index(clip.start, rate);
    let resolve = |clip: &Clip| {
        let target = u32::try_from(at(clip)).ok()?;
        if target >= length
            || clip.properties.get(anim::BLANK).and_then(Value::as_bool) == Some(true)
        {
            return None;
        }
        drawing(arena, picture, folder, clip.source).then_some((clip.source, target))
    };
    if forward {
        let start = clips.partition_point(|clip| at(clip) <= i64::from(frame));
        clips[start..].iter().find_map(resolve)
    } else {
        let end = clips.partition_point(|clip| at(clip) < i64::from(frame));
        clips[..end].iter().rev().find_map(resolve)
    }
}
