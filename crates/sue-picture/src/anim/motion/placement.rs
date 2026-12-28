//! World Space motion belongs to the member layer. Both a raster plane
//! and a model use the same channels, distinct from their 2D motion and
//! from the view or shared geometry of a model.

use super::{Ease, Edit, KEYFRAMES, graph, keyframes_on};
use crate::three::{self, Placement, world};
use sue_core::txn::SetProperty;
use sue_core::{Arena, EntityId, Time};
use sue_model::Animation;

#[cfg(test)]
mod tests;

/// The graph channels in [`Placement::values`] order. Angles are raw
/// degrees, including deliberate turns past 180 or through several laps.
pub const PLACEMENT_VALUES: [&str; 7] = [
    three::OBJECT_X,
    three::OBJECT_Y,
    three::OBJECT_Z,
    three::OBJECT_YAW,
    three::OBJECT_PITCH,
    three::OBJECT_ROLL,
    three::OBJECT_SCALE,
];

/// Whether this member has placement keys, including temporarily disabled
/// ones. Detaching a member keeps its curves dormant for reattachment.
#[must_use]
pub fn placement_keyed(arena: &Arena, member: EntityId) -> bool {
    arena
        .get_by_id(member)
        .ok()
        .and_then(|e| e.ext::<Animation>())
        .is_some_and(|animation| {
            PLACEMENT_VALUES.iter().any(|name| {
                animation
                    .channel(name)
                    .is_some_and(|curve| !curve.keys().is_empty())
            })
        })
        && world::direct_owner(arena, member).is_some()
}

/// Sample the member's active curves. Unkeyed fields use the member's own
/// static placement. Smooth handles can send the scale past either limit.
#[must_use]
pub fn placement_at(arena: &Arena, member: EntityId, time: Time) -> Option<Placement> {
    sample(
        arena,
        member,
        crate::anim::cadence::movement_time(arena, member, time),
    )
}

// Frame composition passes the selected take's sample directly. A
// storyboard frame can come from a different take than the live canvas.
pub(super) fn sample(arena: &Arena, member: EntityId, time: Time) -> Option<Placement> {
    let entity = arena.get_by_id(member).ok()?;
    if !keyframes_on(entity) {
        return None;
    }
    let animation = entity.ext::<Animation>()?;
    let samples = PLACEMENT_VALUES.map(|name| {
        let value = animation.channel(name)?.sample(time)? as f32;
        value.is_finite().then_some(value)
    });
    if samples.iter().all(Option::is_none) {
        return None;
    }
    world::direct_owner(arena, member)?;
    let base = Placement::of(entity);
    let [x, y, z, yaw, pitch, roll, scale] = samples;
    Some(Placement {
        position: [
            x.unwrap_or(base.position[0]),
            y.unwrap_or(base.position[1]),
            z.unwrap_or(base.position[2]),
        ],
        turn: [
            yaw.unwrap_or(base.turn[0]),
            pitch.unwrap_or(base.turn[1]),
            roll.unwrap_or(base.turn[2]),
        ],
        scale: scale
            .unwrap_or(base.scale)
            .clamp(*Placement::SCALES.start(), *Placement::SCALES.end()),
    })
}

/// Record one World Space gesture. The camera, 2D layer transform, shared
/// model and saved placement remain untouched.
#[must_use]
pub fn key_placement(
    arena: &Arena,
    member: EntityId,
    time: Time,
    at: &Placement,
    ease: Ease,
) -> Edit {
    let Some(camera) = world::direct_owner(arena, member) else {
        return Edit::new(tr!("add-keyframe"));
    };
    if world::place(arena, camera, member, at).is_err() {
        return Edit::new(tr!("add-keyframe"));
    }
    put(arena, member, time, &at.values(), ease)
}

/// Add just one placement channel in the graph editor.
#[must_use]
pub fn key_placement_value(
    arena: &Arena,
    member: EntityId,
    time: Time,
    name: &str,
    value: f64,
    ease: Ease,
) -> Option<Edit> {
    world::direct_owner(arena, member)?;
    if !PLACEMENT_VALUES.contains(&name)
        || !(value as f32).is_finite()
        || (name == three::OBJECT_SCALE && !Placement::SCALES.contains(&(value as f32)))
    {
        return None;
    }
    Some(put(arena, member, time, &[(name, value)], ease))
}

fn put(arena: &Arena, member: EntityId, time: Time, values: &[(&str, f64)], ease: Ease) -> Edit {
    let label = tr!("add-keyframe");
    let Ok(entity) = arena.get_by_id(member) else {
        return Edit::new(label);
    };
    let mut tracks = graph::Tracks::new(arena, member);
    write(&mut tracks, entity, time, values, ease);
    let mut edit = tracks.finish(arena, member, label);
    if !keyframes_on(entity) {
        edit = edit.then(SetProperty::new(member, KEYFRAMES, true));
    }
    edit
}

pub(super) fn write(
    tracks: &mut graph::Tracks,
    entity: &sue_core::Entity,
    time: Time,
    values: &[(&str, f64)],
    ease: Ease,
) {
    let base = Placement::of(entity).values();
    for &(name, value) in values {
        tracks.update(name, |data| {
            // A different field may already have keys from the graph.
            // Anchor the first gesture on each individual axis at zero.
            if time > Time::ZERO
                && data.curve.keys().is_empty()
                && let Some((_, start)) = base.iter().find(|(channel, _)| *channel == name)
            {
                data.put(Time::ZERO, *start, ease);
            }
            let keys = data.curve.keys();
            let interpolation = keys
                .binary_search_by_key(&time, |key| key.time)
                .map_or(ease, |i| Ease::of(keys[i].interpolation));
            data.put(time, value, interpolation);
            true
        });
    }
}

/// When turning a plane into a cel folder, transfer just its World Space
/// curves to the newly spawned folder. The original cel keeps any other
/// motion and the corresponding manual handles.
#[must_use]
pub fn move_placement_keys(arena: &Arena, from: EntityId, to: EntityId) -> Edit {
    let label = tr!("world-model-place");
    if from == to || !placement_keyed(arena, from) {
        return Edit::new(label);
    }
    let mut source = graph::Tracks::new(arena, from);
    let mut target = graph::Tracks::new(arena, to);
    source.transfer(&PLACEMENT_VALUES, &mut target);
    let other = source.has_keys();
    let mut edit = source
        .finish(arena, from, label.clone())
        .then(target.finish(arena, to, label));
    if let Ok(layer) = arena.get_by_id(from)
        && let Some(enabled) = layer.property(KEYFRAMES)
    {
        edit = edit.then(SetProperty::new(to, KEYFRAMES, enabled.clone()));
        if !other {
            edit = edit.then(SetProperty::remove(from, KEYFRAMES));
        }
    }
    edit
}
