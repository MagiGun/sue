//! Lighting and fog on a model layer. The lens and light may be keyed
//! separately, but share one rendered view at the project playhead.

use super::{Ease, Edit, KEYFRAMES, camera3d, figure, graph, keyframes_on};
use crate::{
    anim,
    three::{self, View3D},
};
use sue_core::{Arena, Entity, EntityId, Time, txn::SetProperty};
use sue_model::{Animation, picture};

/// The numeric light controls in property order. Shadow switches and
/// Follow Camera remain settings of the entire model.
pub const CHANNELS: [&str; 6] = [
    three::LIGHT,
    three::LIGHT_HEIGHT,
    three::INTENSITY,
    three::AMBIENT,
    three::FOG,
    three::FOG_HEIGHT,
];

/// Copy just the six animatable controls, preserving the target's lens,
/// drawing style and static switches.
#[must_use]
pub fn apply(source: View3D, target: View3D) -> View3D {
    View3D {
        light: source.light,
        light_height: source.light_height,
        intensity: source.intensity,
        ambient: source.ambient,
        fog: source.fog,
        fog_height: source.fog_height,
        ..target
    }
}

fn fields(view: View3D) -> [f32; CHANNELS.len()] {
    [
        view.light,
        view.light_height,
        view.intensity,
        view.ambient,
        view.fog,
        view.fog_height,
    ]
}

fn lighting(entity: &Entity) -> Option<&Animation> {
    if entity.class() != three::CLASS || three::world::is_camera(entity) {
        return None;
    }
    entity.ext::<Animation>()
}

/// True when there are light keys, including on a temporarily disabled layer.
#[must_use]
pub fn keyed(entity: &Entity) -> bool {
    lighting(entity).is_some_and(|animation| {
        CHANNELS.iter().any(|name| {
            animation
                .channel(name)
                .is_some_and(|curve| !curve.keys().is_empty())
        })
    })
}

/// Whether the lighting sliders write keys with timeline playback enabled.
#[must_use]
pub fn active(entity: &Entity) -> bool {
    keyframes_on(entity) && keyed(entity)
}

fn modes(entity: &Entity, time: Time) -> impl Iterator<Item = Ease> + '_ {
    let animation = lighting(entity).filter(|_| keyframes_on(entity));
    CHANNELS.into_iter().filter_map(move |name| {
        let keys = animation?.channel(name)?.keys();
        let i = keys.binary_search_by_key(&time, |key| key.time).ok()?;
        Some(Ease::of(keys[i].interpolation))
    })
}

/// Whether at least one enabled light curve has a key at this project time.
#[must_use]
pub fn has_key(entity: &Entity, time: Time) -> bool {
    modes(entity, time).next().is_some()
}

/// The outgoing mode if the lighting keys here agree. A mixed selection
/// or an in-between frame has no single mode.
#[must_use]
pub fn ease_at(entity: &Entity, time: Time) -> Option<Ease> {
    let mut modes = modes(entity, time);
    let first = modes.next()?;
    modes.all(|mode| mode == first).then_some(first)
}

/// Avoid injecting a view into the compositing cache on unanimated layers.
pub(super) fn animated_view(arena: &Arena, layer: EntityId, time: Time) -> Option<View3D> {
    let entity = arena.get_by_id(layer).ok()?;
    if entity.class() != three::CLASS || !keyframes_on(entity) {
        return None;
    }
    let lens = camera3d::camera_at(arena, layer, time);
    let Some(animation) = lighting(entity) else {
        return lens;
    };
    let samples = CHANNELS.map(|name| {
        let value = animation.channel(name)?.sample(time)? as f32;
        value.is_finite().then_some(value)
    });
    if samples.iter().all(Option::is_none) {
        return lens;
    }
    // A graph handle may overshoot the physical limits between keys.
    let [direction, height, intensity, ambient, fog, fog_height] = samples;
    let base = lens.unwrap_or_else(|| View3D::of(entity));
    Some(View3D {
        light: direction.map_or(base.light, figure::angle),
        light_height: height.unwrap_or(base.light_height).clamp(-89., 89.),
        intensity: intensity.unwrap_or(base.intensity).clamp(0., 2.),
        ambient: ambient.unwrap_or(base.ambient).clamp(0., 1.),
        fog: fog.unwrap_or(base.fog).clamp(0., 1.),
        fog_height: fog_height.unwrap_or(base.fog_height).clamp(0., 1.),
        ..base
    })
}

/// Displayed view of a 3D layer at project time, including the stored
/// values for unkeyed controls. This never applies an actor's exposure hold.
#[must_use]
pub fn view_at(arena: &Arena, layer: EntityId, time: Time) -> Option<View3D> {
    let entity = arena.get_by_id(layer).ok()?;
    (entity.class() == three::CLASS)
        .then(|| animated_view(arena, layer, time).unwrap_or_else(|| View3D::of(entity)))
}

/// A light belongs to a model. Respect its asset, parent, take and World
/// camera locks even when invoked directly rather than from a timeline row.
#[must_use]
pub fn editable(arena: &Arena, layer: EntityId) -> bool {
    let allowed =
        |id| three::scene::editable(arena, id) && anim::editing::range::layer_editable(arena, id);
    three::model_of(arena, layer)
        .and_then(|model| arena.get_by_id(model).ok())
        .is_some_and(|model| !picture::is_locked(model))
        && allowed(layer)
        && three::world::owner(arena, layer).is_none_or(allowed)
}

fn checked(arena: &Arena, layer: EntityId, time: Time) -> Result<&Entity, String> {
    if !editable(arena, layer) {
        return Err(tr!("light-key-locked"));
    }
    let page = picture::picture_of(arena, layer).ok_or_else(|| tr!("pick-a-3d-layer"))?;
    let sequence = anim::timeline(arena, page).ok_or_else(|| tr!("light-key-time"))?;
    let frame = anim::frame_index(time, sequence.rate);
    if !(0..i64::from(anim::length(arena, page))).contains(&frame)
        || Time::from_frames(frame, sequence.rate) != time
    {
        return Err(tr!("light-key-time"));
    }
    arena.get_by_id(layer).map_err(|_| tr!("pick-a-3d-layer"))
}

/// Key only the numeric lighting. Replacing a key preserves its outgoing
/// interpolation and handles. A first key after zero anchors the start.
///
/// # Errors
/// Requires an editable model without paused keys, an exact project frame
/// and valid light values.
pub fn key(
    arena: &Arena,
    layer: EntityId,
    time: Time,
    view: &View3D,
    ease: Ease,
) -> Result<Edit, String> {
    key_with_camera(arena, layer, time, view, ease, None)
}

/// As [key], optionally including a changed lens in the same gesture.
///
/// # Errors
/// The checks of [key] also apply to the optional camera edit.
pub fn key_with_camera(
    arena: &Arena,
    layer: EntityId,
    time: Time,
    view: &View3D,
    ease: Ease,
    camera: Option<Ease>,
) -> Result<Edit, String> {
    let entity = checked(arena, layer, time)?;
    if super::keyframes_paused(entity) {
        return Err(tr!("enable-keyframes-on-this-layer"));
    }
    let mut target = fields(*view);
    if !target.into_iter().all(f32::is_finite)
        || !(-89.0..=89.0).contains(&view.light_height)
        || !(0.0..=2.0).contains(&view.intensity)
        || !target[3..].iter().all(|value| (0.0..=1.0).contains(value))
    {
        return Err(tr!("light-key-invalid"));
    }
    // Accept equivalent turns from older files, but keep the first knot
    // in the dial range before unwrapping adjacent directions.
    target[0] = figure::angle(target[0]);
    let mut start = fields(View3D::of(entity));
    if !start.into_iter().all(f32::is_finite) {
        return Err(tr!("light-key-invalid"));
    }
    start[0] = figure::angle(start[0]);
    let anchor = time > Time::ZERO;
    let mut tracks = graph::Tracks::new(arena, layer);
    if let Some(mode) = camera
        && !camera3d::write(&mut tracks, entity, time, view, mode)
    {
        return Err(tr!("light-key-invalid"));
    }
    for (i, name) in CHANNELS.into_iter().enumerate() {
        tracks.update(name, |data| {
            if anchor && data.curve.keys().is_empty() {
                data.put(Time::ZERO, f64::from(start[i]), ease);
            }
            let keys = data.curve.keys();
            let mode = keys
                .binary_search_by_key(&time, |key| key.time)
                .map_or(ease, |k| Ease::of(keys[k].interpolation));
            data.put(time, f64::from(target[i]), mode);
            true
        });
    }
    let mut edit = tracks.finish(arena, layer, tr!("light-key-add"));
    if !keyframes_on(entity) {
        edit = edit.then(SetProperty::new(layer, KEYFRAMES, true));
    }
    let picture = picture::picture_of(arena, layer).ok_or_else(|| tr!("pick-a-3d-layer"))?;
    Ok(anim::setup::with_layer_track(arena, picture, layer, edit))
}

/// Key the model's stored lighting here, without clearing earlier or later keys.
///
/// # Errors
/// Requires an editable model and a project frame as for [key].
pub fn reset(arena: &Arena, layer: EntityId, time: Time, ease: Ease) -> Result<Edit, String> {
    let entity = arena.get_by_id(layer).map_err(|_| tr!("pick-a-3d-layer"))?;
    let step = key(arena, layer, time, &View3D::of(entity), ease)?;
    Ok(Edit::new(tr!("light-key-reset")).then(step))
}

/// Remove only this frame's lighting keys and handles.
///
/// # Errors
/// Requires an editable model with a light key at the given project frame.
pub fn remove(arena: &Arena, layer: EntityId, time: Time) -> Result<Edit, String> {
    if !has_key(checked(arena, layer, time)?, time) {
        return Err(tr!("light-key-missing"));
    }
    super::delete_where(arena, layer, &[time], tr!("light-key-remove"), |name| {
        CHANNELS.contains(&name)
    })
    .ok_or_else(|| tr!("light-key-missing"))
}

/// Change the outgoing interpolation of lighting only, including any manual tangents.
///
/// # Errors
/// Requires an editable model and a change to the keys on this project frame.
pub fn set_ease(arena: &Arena, layer: EntityId, time: Time, ease: Ease) -> Result<Edit, String> {
    if !has_key(checked(arena, layer, time)?, time) {
        return Err(tr!("light-key-missing"));
    }
    super::ease_where(arena, layer, &[time], ease, |name| CHANNELS.contains(&name))
        .ok_or_else(|| tr!("light-key-same-ease"))
}

#[cfg(test)]
mod tests;
