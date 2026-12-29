//! Camera lighting follows project time, including during a held drawing.
//! Only the shared lighting channels change. Lens, pose and opacity stay put.

use super::{Ease, Edit, KEYFRAMES, graph, keyframes_on, keyframes_paused};
use crate::anim;
use crate::three::world::{
    self,
    lighting::{self, CHANNELS, ENABLED, Light},
};
use sue_core::{Arena, Entity, EntityId, Time, txn::SetProperty};
use sue_model::{Animation, picture};

#[cfg(test)]
mod tests;

fn tracks(entity: &Entity) -> Option<&Animation> {
    world::is_camera(entity).then(|| entity.ext::<Animation>())?
}

/// Whether this camera holds shared lighting keys, including paused ones.
#[must_use]
pub fn keyed(entity: &Entity) -> bool {
    tracks(entity).is_some_and(|animation| {
        CHANNELS.iter().any(|name| {
            animation
                .channel(name)
                .is_some_and(|curve| !curve.keys().is_empty())
        })
    })
}

/// Whether shared light edits target active keys.
#[must_use]
pub fn active(entity: &Entity) -> bool {
    keyframes_on(entity) && keyed(entity)
}

fn modes(entity: &Entity, time: Time) -> impl Iterator<Item = Ease> + '_ {
    let animation = tracks(entity).filter(|_| keyframes_on(entity));
    CHANNELS.into_iter().filter_map(move |name| {
        let keys = animation?.channel(name)?.keys();
        let index = keys.binary_search_by_key(&time, |key| key.time).ok()?;
        Some(Ease::of(keys[index].interpolation))
    })
}

/// Whether the camera has a shared lighting key at this project time.
#[must_use]
pub fn has_key(entity: &Entity, time: Time) -> bool {
    modes(entity, time).next().is_some()
}

/// The outgoing mode if all lighting keys at this time agree.
#[must_use]
pub fn ease_at(entity: &Entity, time: Time) -> Option<Ease> {
    let mut modes = modes(entity, time);
    let first = modes.next()?;
    modes.all(|mode| mode == first).then_some(first)
}

fn read(entity: &Entity, time: Time) -> Light {
    let base = Light::of(entity);
    let Some(animation) = tracks(entity).filter(|_| keyframes_on(entity)) else {
        return base;
    };
    base.sample(|name| animation.channel(name)?.sample(time))
}

/// Sample the lighting controls even while the shared switch is off.
#[must_use]
pub fn at(arena: &Arena, camera: EntityId, time: Time) -> Option<Light> {
    let entity = arena
        .get_by_id(camera)
        .ok()
        .filter(|e| world::is_camera(e))?;
    Some(read(entity, time))
}

// Static controls need no per-frame entry. The renderer reads the camera.
pub(super) fn sample(entity: &Entity, time: Time) -> Option<Light> {
    if !world::is_camera(entity)
        || !entity
            .property(ENABLED)
            .and_then(sue_core::Value::as_bool)
            .unwrap_or(false)
        || !active(entity)
    {
        return None;
    }
    Some(read(entity, time))
}

fn checked(arena: &Arena, camera: EntityId, time: Time) -> Result<&Entity, String> {
    let entity = lighting::checked(arena, camera)?;
    if keyframes_paused(entity) {
        return Err(tr!("enable-keyframes-on-this-layer"));
    }
    let page = picture::picture_of(arena, camera).ok_or_else(|| tr!("world-model-pick"))?;
    let sequence = anim::timeline(arena, page).ok_or_else(|| tr!("light-key-time"))?;
    let frame = anim::frame_index(time, sequence.rate);
    if !(0..i64::from(anim::length(arena, page))).contains(&frame)
        || Time::from_frames(frame, sequence.rate) != time
    {
        return Err(tr!("light-key-time"));
    }
    Ok(entity)
}

/// Record the numeric controls at one frame. The switch remains a setting
/// for the shot. A first edit after the start anchors the saved values at zero.
///
/// # Errors
/// Requires an editable camera with unpaused keys, a project frame and valid controls.
pub fn key(
    arena: &Arena,
    camera: EntityId,
    time: Time,
    light: &Light,
    ease: Ease,
) -> Result<Edit, String> {
    let entity = checked(arena, camera, time)?;
    if !light.valid() {
        return Err(tr!("light-key-invalid"));
    }
    let start = Light::of(entity).values();
    let mut tracks = graph::Tracks::new(arena, camera);
    for (i, (name, value)) in CHANNELS.into_iter().zip(light.values()).enumerate() {
        tracks.update(name, |data| {
            if time > Time::ZERO && data.curve.keys().is_empty() {
                data.put(Time::ZERO, f64::from(start[i]), ease);
            }
            let keys = data.curve.keys();
            let mode = keys
                .binary_search_by_key(&time, |key| key.time)
                .map_or(ease, |k| Ease::of(keys[k].interpolation));
            data.put(time, f64::from(value), mode);
            true
        });
    }
    let mut edit = tracks.finish(arena, camera, tr!("light-key-add"));
    if !keyframes_on(entity) {
        edit = edit.then(SetProperty::new(camera, KEYFRAMES, true));
    }
    if Light::of(entity).enabled != light.enabled {
        edit = edit.then(SetProperty::new(camera, ENABLED, light.enabled));
    }
    let page = picture::picture_of(arena, camera).ok_or_else(|| tr!("world-model-pick"))?;
    Ok(anim::setup::with_layer_track(arena, page, camera, edit))
}

/// Key the default numeric lighting without changing the shot's switch.
///
/// # Errors
/// The same checks as [`key`] apply.
pub fn reset(arena: &Arena, camera: EntityId, time: Time, ease: Ease) -> Result<Edit, String> {
    let entity = checked(arena, camera, time)?;
    let light = Light {
        enabled: Light::of(entity).enabled,
        ..Light::default()
    };
    Ok(Edit::new(tr!("light-key-reset")).then(key(arena, camera, time, &light, ease)?))
}

/// Remove only the lighting keys and handles on this frame.
///
/// # Errors
/// Requires an editable camera and active lighting keys on the requested frame.
pub fn remove(arena: &Arena, camera: EntityId, time: Time) -> Result<Edit, String> {
    if !has_key(checked(arena, camera, time)?, time) {
        return Err(tr!("light-key-missing"));
    }
    super::delete_where(arena, camera, &[time], tr!("light-key-remove"), |name| {
        CHANNELS.contains(&name)
    })
    .ok_or_else(|| tr!("light-key-missing"))
}

/// Change only the lighting keys' outgoing interpolation.
///
/// # Errors
/// Requires an editable camera and a change to active lighting keys at this frame.
pub fn set_ease(arena: &Arena, camera: EntityId, time: Time, ease: Ease) -> Result<Edit, String> {
    if !has_key(checked(arena, camera, time)?, time) {
        return Err(tr!("light-key-missing"));
    }
    super::ease_where(arena, camera, &[time], ease, |name| {
        CHANNELS.contains(&name)
    })
    .ok_or_else(|| tr!("light-key-same-ease"))
}
