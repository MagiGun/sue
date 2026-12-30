//! Movie layers on the timeline ([`crate::movie`]): taking one in, and
//! which frame of it a frame of the timeline shows.
//!
//! The layer's clip is where the movie is: its start is the movie's first
//! picture (or the one its source time says, once the head was cut off),
//! and moving the clip moves the movie. A movie runs at its own speed
//! whatever the timeline's frame rate is.

use std::collections::HashMap;

use sue_core::txn::{SetExtension, SetProperty, SpawnEntity};
use sue_core::{Arena, CHILD, Entity, EntityId, Relation, Time, Value};
use sue_model::Sequence;

use super::setup;
use crate::doc::{
    Edit, MATERIAL_IMAGE, MATERIAL_IMAGE_CLASS, MATERIAL_LAYER, MEMBER, Placement, size_of,
};
use crate::movie::{
    FRAMES, Facts, Found, RATE_DENOMINATOR, RATE_NUMERATOR, Shown, Sound, of_layer,
};

/// The edit that takes the movie `found` into `picture` as one layer named
/// `name`, above `below`, its first picture on `frame` of the timeline.
/// Its sound starts there too, on an audio track of its own. The timeline
/// grows to hold the whole movie. Without one, one is made at the movie's
/// own rate. Returns the layer too.
///
/// # Errors
/// If the picture is locked or has no size, or the frame is past the
/// longest timeline.
pub fn import(
    arena: &Arena,
    picture: EntityId,
    below: Option<EntityId>,
    name: &str,
    found: Found,
    frame: u32,
) -> Result<(Edit, EntityId), String> {
    let [width, height] = size_of(arena, picture)?;
    if arena
        .get_by_id(picture)
        .is_ok_and(sue_model::picture::is_locked)
    {
        return Err(tr!("timeline-locked-rows"));
    }
    let Found {
        movie,
        facts,
        first,
        sound,
    } = found;
    let there = super::timeline(arena, picture);
    let rate = there.map_or(facts.rate, |sequence| sequence.rate);
    let frame = if there.is_some() { frame } else { 0 };
    let end = frame
        .saturating_add(facts.length_at(rate))
        .min(super::MAX_TIMELINE_FRAMES);
    if end <= frame {
        return Err(tr!("timeline-too-long"));
    }

    // In the middle, on whole pixels, as linked artwork is placed.
    let center = |canvas: u32, side: u32| {
        (i64::from(canvas) - i64::from(side)).div_euclid(2) as f32 + side as f32 * 0.5
    };
    let place = Placement {
        at: [center(width, first.width()), center(height, first.height())],
        scale: 1.0,
        angle: 0.0,
        tile: false,
    };
    let layer = place.on(Entity::empty(name, MATERIAL_LAYER));
    let id = layer.id();
    let image = Entity::new(name, first)
        .with_class(MATERIAL_IMAGE_CLASS)
        .with_ext(movie)
        .with_property(RATE_NUMERATOR, i64::from(facts.rate.numerator()))
        .with_property(RATE_DENOMINATOR, i64::from(facts.rate.denominator()))
        .with_property(FRAMES, facts.frames);
    let tie = Relation::new(id, MATERIAL_IMAGE, image.id());

    let (mut orders, folder) = super::import_landing(arena, picture, below, 1);
    let mut spawn = SpawnEntity::new(layer)
        .with_relation(Relation::new(picture, CHILD, id).ordered(orders.pop().unwrap_or_default()));
    if let Some(folder) = folder {
        spawn = spawn.with_relation(Relation::new(folder, MEMBER, id));
    }
    let (mut sequence, length) = match there {
        Some(sequence) => {
            let before = super::length(arena, picture);
            let length = before.max(end);
            let mut sequence = sequence.clone();
            if length > before {
                sequence = super::retimed(&sequence, rate, length);
                super::motion::retime_visual_clips(&mut sequence, rate, before, length);
            }
            (sequence, length)
        }
        None => (setup::new_sequence_at_rate(arena, picture, rate, end), end),
    };
    let mut track = setup::layer_track(name, id, rate, end - frame);
    for clip in track.clips_mut() {
        // Both ends on whole frames: at 23.976 a start and a length
        // rounded apart can leave the last frame out.
        clip.start = Time::from_frames(i64::from(frame), rate);
        clip.duration = Time::from_frames(i64::from(end), rate) - clip.start;
    }
    sequence.tracks.push(track);
    let mut edit = Edit::new(tr!("import-movie", name = name))
        .then(spawn)
        .then(SpawnEntity::new(image).with_relation(tie));
    if let Sound::Kept(pcm) = sound {
        let sound = super::put_sound(&mut sequence, name, pcm, frame);
        edit = edit.then(SpawnEntity::new(sound));
    }
    let edit = edit
        .then(SetExtension::set(picture, sequence))
        .then(SetProperty::new(picture, super::LENGTH, i64::from(length)));
    Ok((edit, id))
}

/// Adds to `sequence` a copy of the track of every movie layer of `block`,
/// for its copy (`map` takes each original to its copy): without one the
/// copy would start at the timeline's start.
pub(crate) fn copy_tracks(
    arena: &Arena,
    sequence: &mut Sequence,
    block: &[EntityId],
    map: &HashMap<EntityId, EntityId>,
) {
    for layer in block {
        let (Some(_), Some(copy), Some(index)) = (
            of_layer(arena, *layer),
            map.get(layer),
            setup::track_of_layer(sequence, *layer),
        ) else {
            continue;
        };
        let mut track = sequence.tracks[index].clone();
        track
            .properties
            .set(setup::TRACK_LAYER, Value::Entity(*copy));
        for clip in track.clips_mut() {
            clip.source = *copy;
        }
        sequence.tracks.insert(index + 1, track);
    }
}

/// The movie layers among `layers` and the frame each shows at `time` of
/// `sequence`.
pub(crate) fn shown(
    arena: &Arena,
    sequence: &Sequence,
    layers: impl Iterator<Item = EntityId>,
    time: Time,
) -> Vec<Shown> {
    layers
        .filter_map(|layer| {
            let (_, _, facts) = of_layer(arena, layer)?;
            Some(Shown::new(
                layer,
                frame_at(arena, sequence, layer, facts, time),
            ))
        })
        .collect()
}

fn frame_at(
    arena: &Arena,
    sequence: &Sequence,
    layer: EntityId,
    facts: Facts,
    time: Time,
) -> Option<i64> {
    // A clip's own clock goes through seconds and can land a hair before
    // the frame it means.
    let hair = Time::from_seconds(1e-5);
    let clip = if setup::standalone_layer(arena, layer) {
        match setup::track_of_layer(sequence, layer) {
            Some(index) => Some(sequence.tracks[index].at(time).next()?),
            None => None,
        }
    } else {
        // Among an animation folder's cels it starts over with each
        // exposure.
        let exposure = sequence
            .tracks
            .iter()
            .filter(|track| setup::is_cel_track(track))
            .flat_map(|track| track.at(time))
            .find(|clip| {
                clip.source == layer
                    && clip.properties.get(super::BLANK).and_then(Value::as_bool) != Some(true)
            });
        Some(exposure?)
    };
    let at = clip.map_or(time, |clip| clip.source_time(time));
    let frame = (at + hair).frame(facts.rate);
    (0..facts.frames).contains(&frame).then_some(frame)
}
