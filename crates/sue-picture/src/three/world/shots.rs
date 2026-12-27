//! Named camera framings belong to the World Space camera. Recalling one
//! keeps the current lighting, rendering options and preview resolution.

mod cuts;
#[cfg(test)]
mod tests;

pub use cuts::{cut, key_times};

use super::{Edit, View3D};
use crate::anim::{self, motion::graph::CAMERA_CHANNELS, setup};
use sue_core::txn::SetProperty;
use sue_core::{Arena, EntityId, Value};
use sue_model::picture;

const SHOTS: &str = "view3d.world_shots";
/// Maximum number of saved views per camera.
pub const MAX_SHOTS: usize = 64;
/// Maximum number of Unicode scalar values in a saved view name.
pub const MAX_NAME: usize = 80;

type Fields = [f32; CAMERA_CHANNELS.len()];

/// A named framing, independent of its source frame or drawing.
#[derive(Clone, Debug, PartialEq)]
pub struct Shot {
    pub name: String,
    fields: Fields,
}

impl Shot {
    /// Apply only the camera channels to the current view.
    #[must_use]
    pub fn view(&self, base: View3D) -> View3D {
        let [yaw, pitch, x, y, distance, fov, manga, travel] = self.fields;
        View3D {
            yaw,
            pitch,
            pan: [x, y],
            distance,
            fov,
            manga,
            travel,
            ..base
        }
    }

    fn encode(self) -> Value {
        let mut map = std::collections::BTreeMap::new();
        map.insert("name".into(), Value::Text(self.name));
        for (key, value) in CAMERA_CHANNELS.into_iter().zip(self.fields) {
            map.insert(key.into(), Value::Float(value.into()));
        }
        Value::Map(map)
    }

    fn decode(value: &Value) -> Option<Self> {
        let Value::Map(map) = value else { return None };
        if map.len() != CAMERA_CHANNELS.len() + 1 {
            return None;
        }
        let name = map.get("name")?.as_str()?;
        if !valid_name(name) || name.trim() != name {
            return None;
        }
        let mut fields = [0.; CAMERA_CHANNELS.len()];
        for (slot, key) in fields.iter_mut().zip(CAMERA_CHANNELS) {
            let Value::Float(value) = map.get(key)? else {
                return None;
            };
            *slot = *value as f32;
            if f64::from(*slot) != *value {
                return None;
            }
        }
        valid(fields).then(|| Self {
            name: name.into(),
            fields,
        })
    }
}

// Match the ranges in camera_at. Keep unwrapped yaw for multi-turn moves.
fn valid(fields: Fields) -> bool {
    let [_, pitch, _, _, distance, fov, manga, travel] = fields;
    fields.into_iter().all(f32::is_finite)
        && (-89.0..=89.0).contains(&pitch)
        && distance >= 0.5
        && (5.0..=150.0).contains(&fov)
        && (0.0..=1.0).contains(&manga)
        && (-500.0..=500.0).contains(&travel)
}

fn capture(view: &View3D) -> Result<Fields, String> {
    let [x, y] = view.pan;
    let fields = [
        view.yaw,
        view.pitch,
        x,
        y,
        view.distance,
        view.fov,
        view.manga,
        view.travel,
    ];
    valid(fields)
        .then_some(fields)
        .ok_or_else(|| tr!("world-shot-invalid"))
}

fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_NAME * 4
        && name.chars().count() <= MAX_NAME
        && !name.chars().any(char::is_control)
}

/// Read the saved views in display order. Reject an unreadable property
/// in its entirety so a later edit cannot silently drop unknown data.
pub fn list(arena: &Arena, camera: EntityId) -> Result<Vec<Shot>, String> {
    let entity = arena
        .get_by_id(camera)
        .ok()
        .filter(|e| super::is_camera(e))
        .ok_or_else(|| tr!("world-model-pick"))?;
    let Some(property) = entity.property(SHOTS) else {
        return Ok(Vec::new());
    };
    let bad = || tr!("world-shot-damaged");
    let Value::List(entries) = property else {
        return Err(bad());
    };
    if entries.len() > MAX_SHOTS {
        return Err(bad());
    }
    let mut shots = Vec::with_capacity(entries.len());
    for entry in entries {
        let shot = Shot::decode(entry).ok_or_else(bad)?;
        if shots.iter().any(|other: &Shot| other.name == shot.name) {
            return Err(bad());
        }
        shots.push(shot);
    }
    Ok(shots)
}

fn target(arena: &Arena, camera: EntityId) -> Result<EntityId, String> {
    let picture = picture::picture_of(arena, camera).ok_or_else(|| tr!("world-model-pick"))?;
    super::check_world(arena, picture, camera)?;
    if let Some(sequence) = anim::timeline(arena, picture)
        && std::iter::once(camera)
            .chain(crate::doc::folders_around(arena, camera))
            .any(|id| {
                sequence.tracks.iter().any(|row| {
                    row.locked
                        && (setup::track_layer(row) == Some(id)
                            || anim::track_folder(row) == Some(id))
                })
            })
    {
        return Err(tr!("timeline-locked-rows"));
    }
    Ok(picture)
}

fn edit(
    arena: &Arena,
    camera: EntityId,
    label: String,
    change: impl FnOnce(&mut Vec<Shot>) -> Result<(), String>,
) -> Result<Edit, String> {
    target(arena, camera)?;
    let mut shots = list(arena, camera)?;
    change(&mut shots)?;
    let write = if shots.is_empty() {
        SetProperty::remove(camera, SHOTS)
    } else {
        let entries = shots.into_iter().map(Shot::encode).collect();
        SetProperty::new(camera, SHOTS, Value::List(entries))
    };
    Ok(Edit::new(label).then(write))
}

fn unique(shots: &[Shot], name: &str, except: Option<usize>) -> Result<String, String> {
    let name = name.trim();
    if !valid_name(name) {
        return Err(tr!("world-shot-name-invalid"));
    }
    if shots
        .iter()
        .enumerate()
        .any(|(i, shot)| Some(i) != except && shot.name == name)
    {
        return Err(tr!("world-shot-duplicate"));
    }
    Ok(name.into())
}

/// Append a view with a unique, trimmed name.
pub fn remember(
    arena: &Arena,
    camera: EntityId,
    name: &str,
    view: &View3D,
) -> Result<Edit, String> {
    edit(arena, camera, tr!("world-shot-remember"), |shots| {
        if shots.len() >= MAX_SHOTS {
            return Err(tr!("world-shot-full"));
        }
        shots.push(Shot {
            name: unique(shots, name, None)?,
            fields: capture(view)?,
        });
        Ok(())
    })
}

/// Keep the name and order of the view at this zero-based index.
pub fn replace(
    arena: &Arena,
    camera: EntityId,
    index: usize,
    view: &View3D,
) -> Result<Edit, String> {
    edit(arena, camera, tr!("world-shot-replace"), |shots| {
        let shot = shots
            .get_mut(index)
            .ok_or_else(|| tr!("world-shot-missing"))?;
        shot.fields = capture(view)?;
        Ok(())
    })
}

/// Rename the saved view at this zero-based index.
pub fn rename(arena: &Arena, camera: EntityId, index: usize, name: &str) -> Result<Edit, String> {
    edit(arena, camera, tr!("world-shot-rename"), |shots| {
        let name = unique(shots, name, Some(index))?;
        let shot = shots
            .get_mut(index)
            .ok_or_else(|| tr!("world-shot-missing"))?;
        shot.name = name;
        Ok(())
    })
}

/// Remove the saved view without changing the camera or its keys.
pub fn delete(arena: &Arena, camera: EntityId, index: usize) -> Result<Edit, String> {
    edit(arena, camera, tr!("world-shot-delete"), |shots| {
        if index >= shots.len() {
            return Err(tr!("world-shot-missing"));
        }
        shots.remove(index);
        Ok(())
    })
}

/// Recall a saved view on a still picture or record it on an active
/// timeline. Lighting, render resolution and layer transforms stay put.
///
/// # Errors
/// Unknown view, protected layer, invalid time or dormant animation.
pub fn recall(
    arena: &Arena,
    camera: EntityId,
    index: usize,
    time: Option<sue_core::Time>,
    ease: crate::anim::motion::Ease,
) -> Result<Edit, String> {
    use crate::anim::motion;
    let picture = target(arena, camera)?;
    let entity = arena
        .get_by_id(camera)
        .map_err(|_| tr!("world-model-pick"))?;
    let views = list(arena, camera)?;
    let shot = views.get(index).ok_or_else(|| tr!("world-shot-missing"))?;
    let mut source = View3D::of(entity);
    capture(&source)?;
    if let Some(t) = time {
        let seq = anim::timeline(arena, picture).ok_or_else(|| tr!("world-shot-frame"))?;
        let f = t.frame(seq.rate);
        if t < sue_core::Time::ZERO
            || t >= sue_core::Time::from_frames(i64::from(anim::length(arena, picture)), seq.rate)
            || !(f..=f.saturating_add(1)).any(|i| sue_core::Time::from_frames(i, seq.rate) == t)
        {
            return Err(tr!("world-shot-frame"));
        }
        if !motion::keyframes_on(entity)
            && entity
                .ext::<sue_model::Animation>()
                .is_some_and(|a| a.channels().any(|(_, c)| !c.keys().is_empty()))
        {
            return Err(tr!("world-shot-disabled"));
        }
        source = motion::camera_at(arena, camera, t).unwrap_or(source);
        return Ok(setup::with_layer_track(
            arena,
            picture,
            camera,
            motion::key_camera(arena, camera, t, &shot.view(source), ease),
        ));
    }
    let view = shot.view(source);
    crate::three::set_view(arena, camera, &view, &tr!("world-shots-recall"))
        .ok_or_else(|| tr!("world-shot-invalid"))
}

/// Distinct in-range frames across the eight camera channels. A
/// fractional clock tick must not send navigation to the preceding frame.
#[must_use]
pub fn key_frames(arena: &Arena, camera: EntityId) -> Vec<u32> {
    let Some(pic) = picture::picture_of(arena, camera) else {
        return Vec::new();
    };
    let Some(sequence) = anim::timeline(arena, pic) else {
        return Vec::new();
    };
    let len = anim::length(arena, pic);
    let rate = sequence.rate;
    let mut frames: Vec<_> = key_times(arena, camera)
        .into_iter()
        .filter_map(|t| {
            let f = t.frame(rate);
            let frame = if sue_core::Time::from_frames(f.saturating_add(1), rate) == t {
                f.saturating_add(1)
            } else {
                f
            };
            u32::try_from(frame).ok().filter(|&i| i < len)
        })
        .collect();
    frames.dedup();
    frames
}
