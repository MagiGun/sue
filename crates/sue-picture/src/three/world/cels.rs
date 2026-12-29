//! A drawing plane can be an ordinary animation folder. Its placement
//! and camera link belong to the folder. Each exposure points at a real
//! raster layer, including the original drawing used for the first cel.

use sue_core::txn::{Relate, Rename, SetExtension, SetProperty, Unrelate};
use sue_core::{Arena, EntityId, PixelFormat, Rate, Relation, Time, Value};
use sue_model::{Clip, Sequence, SequenceEdit, Track, class, picture};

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
) -> Result<Vec<EntityId>, String> {
    check_world(arena, picture, world)?;
    check_member(arena, world, plane, true)?;
    if !raster(arena, plane)
        || !setup::standalone_layer(arena, plane)
        || arena.relations().targets(plane, CAMERA) != [world]
    {
        return Err(tr!("world-cels-plain"));
    }
    if !anim::editing::range::layer_editable(arena, plane) {
        return Err(tr!("timeline-locked-rows"));
    }
    // Conversion reparents the drawing for every take, including those
    // held off the picture. Never leave a dormant standalone row behind.
    let others = arena.relations().targets(picture, setup::OTHER_TIMELINE);
    if let Some(sequence) = anim::timeline(arena, picture) {
        check_take(sequence, picture, plane, anim::length(arena, picture))?;
    } else if !others.is_empty() {
        return Err(ambiguous());
    }
    for &owner in &others {
        if !arena
            .get_by_id(owner)
            .is_ok_and(|item| item.class() == setup::TIMELINE_CLASS)
            || arena.relations().sources(owner, setup::OTHER_TIMELINE) != [picture]
        {
            return Err(ambiguous());
        }
        let sequence = anim::timeline(arena, owner).ok_or_else(ambiguous)?;
        check_take(sequence, picture, plane, anim::length(arena, owner))?;
    }
    Ok(others)
}

fn ambiguous() -> String {
    tr!("world-cels-timing")
}

// A layer clip shows at frame starts inside [start, end). Cel keys
// instead hold from their frame on. Round both edges to the next
// sampled frame, including trims a single flick off the boundary.
fn boundary(time: Time, rate: Rate, end: Time) -> Time {
    let time = time.clamp(Time::ZERO, end);
    let frame = anim::frame_index(time, rate);
    let at = Time::from_frames(frame, rate);
    if at < time {
        Time::from_frames(frame + 1, rate)
    } else {
        at
    }
}

fn check_take(
    sequence: &Sequence,
    picture: EntityId,
    plane: EntityId,
    length: u32,
) -> Result<(), String> {
    let rate = sequence.rate;
    let end = Time::from_frames(i64::from(length), rate);
    if end <= Time::ZERO || anim::frame_index(end, rate) != i64::from(length) {
        return Err(ambiguous());
    }
    let mut found = false;
    for row in &sequence.tracks {
        let layer = row
            .properties
            .get(setup::TRACK_LAYER)
            .and_then(Value::as_entity);
        if anim::track_folder(row) == Some(plane) {
            return Err(ambiguous());
        }
        if layer != Some(plane) {
            // Even a legacy cel row without a folder can control this
            // drawing's visibility. Do not give it a second exposure row.
            if matches!(row.kind.as_str(), anim::CELS | setup::LAYER | setup::CAMERA)
                && row.clips().iter().any(|clip| clip.source == plane)
            {
                return Err(ambiguous());
            }
            continue;
        }
        if found || row.kind != setup::LAYER || row.properties.get(anim::TRACK_FOLDER).is_some() {
            return Err(ambiguous());
        }
        found = true;
        let mut cursor = Time::ZERO;
        for clip in row.clips() {
            let from = boundary(clip.start, rate, end);
            let to = boundary(clip.end(), rate, end);
            let blank = clip.properties.get(anim::BLANK).and_then(Value::as_bool) == Some(true);
            // Dropping or merging clips would lose their identities,
            // notes or other per-clip settings. Refuse that conversion.
            if from < cursor
                || from >= to
                || (clip.source != plane && !(blank && clip.source == picture))
            {
                return Err(ambiguous());
            }
            cursor = to;
        }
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
fn exposures(row: &mut Track, picture: EntityId, folder: EntityId, rate: Rate, length: u32) {
    let end = Time::from_frames(i64::from(length), rate);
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
        let from = boundary(clip.start, rate, end);
        let to = boundary(clip.end(), rate, end);
        if from > cursor {
            row.clips_mut().push(blank(cursor, from));
        }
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
    let others = check_plane(arena, picture, world, plane)?;
    let layer = arena.get_by_id(plane).map_err(|error| error.to_string())?;
    let (wrap, folder) = doc::new_folder(arena, picture, Some(plane), true);
    let mut edit = Edit::new(tr!("world-cels-convert"))
        .then(wrap)
        .then(Rename::new(folder, layer.name()))
        .then(Rename::new(plane, "1"))
        .then(SetProperty::new(folder, anim::ANIMATION, true))
        .then(Unrelate::new(plane, CAMERA, world))
        .then(Relate::new(Relation::new(folder, CAMERA, world)));
    for key in motion::PLACEMENT_VALUES.into_iter().chain([
        PLANE_FACING,
        super::lighting::CASTS,
        super::lighting::RECEIVES,
    ]) {
        if let Some(value) = layer.property(key) {
            edit = edit
                .then(SetProperty::new(folder, key, value.clone()))
                .then(SetProperty::remove(plane, key));
        }
    }
    edit = super::parent::transfer(arena, plane, folder, edit);
    edit = edit.then(motion::move_placement_keys(arena, plane, folder));

    let convert_take = |sequence: &mut Sequence, length: u32| {
        // No row means the plane was visible for the entire take. An
        // existing empty row instead becomes one full-length blank.
        let index = ensure_track(arena, sequence, plane, length);
        exposures(
            &mut sequence.tracks[index],
            picture,
            folder,
            sequence.rate,
            length,
        );
        index
    };
    for owner in others {
        let before = anim::timeline(arena, owner).ok_or_else(ambiguous)?;
        let mut after = before.clone();
        convert_take(&mut after, anim::length(arena, owner));
        edit = edit.then(
            SequenceEdit::between(owner, tr!("edit-track"), before, &after)
                .ok_or_else(ambiguous)?,
        );
    }
    let before = anim::timeline(arena, picture);
    let (mut sequence, length) = before.map_or_else(
        || (setup::new_sequence(arena, picture, 24, 24), 24),
        |old| (old.clone(), anim::length(arena, picture)),
    );
    if setup::standalone_layer(arena, world) {
        ensure_track(arena, &mut sequence, world, length);
    }
    let index = convert_take(&mut sequence, length);
    edit = if let Some(before) = before {
        edit.then(
            SequenceEdit::between(picture, tr!("edit-track"), before, &sequence)
                .ok_or_else(ambiguous)?,
        )
    } else {
        edit.then(SetProperty::new(picture, anim::LENGTH, 24_i64))
            .then(SetExtension::set(picture, sequence))
    };
    Ok((edit, folder, index))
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

pub(super) fn drawing(arena: &Arena, picture: EntityId, folder: EntityId, id: EntityId) -> bool {
    arena.relations().sources(id, doc::MEMBER) == [folder]
        && arena.relations().sources(id, sue_core::CHILD) == [picture]
        && arena.relations().targets(id, doc::MEMBER).is_empty()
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
    let track = super::exposure::row(sequence, folder)?;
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
