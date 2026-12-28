//! Timed project colors. Each swatch keeps its ordinary base color. Four
//! shared animation curves override it from the first color key onwards.
//! A look remembers a named subset of colors by storing each value on
//! the swatch it belongs to, independent of name, palette order or fills.

use std::collections::{BTreeMap, HashSet};

use sue_core::txn::{SetExtension, SetProperty};
use sue_core::{Arena, Color, ColorSpace, ComponentType, EntityId, Time, Value};
use sue_model::{Animation, Interpolation, Key};

use super::{Edit, color, list};

#[cfg(test)]
mod tests;

const CHANNELS: [&str; 4] = [
    "swatch.color.red",
    "swatch.color.green",
    "swatch.color.blue",
    "swatch.color.alpha",
];
const LOOK: &str = "swatch.look.";

/// Interpolation from a key to the following key.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Transition {
    /// Keep the current color until the next key.
    #[default]
    Hold,
    /// Interpolate straight sRGB and opacity separately.
    Linear,
}

impl Transition {
    fn interpolation(self) -> Interpolation {
        match self {
            Self::Hold => Interpolation::Constant,
            Self::Linear => Interpolation::Linear,
        }
    }
}

/// One complete swatch key.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ColorKey {
    /// Straight sRGB and opacity.
    pub color: Color,
    /// Interpolation toward the next key.
    pub transition: Transition,
}

fn tracks(arena: &Arena, id: EntityId) -> Option<&Animation> {
    let swatch = arena.get_by_id(id).ok()?;
    if swatch.class() != super::SWATCH
        || !matches!(swatch.property(super::COLOR), Some(Value::Color(_)))
    {
        return None;
    }
    swatch.ext::<Animation>()
}

fn valid(value: Color) -> bool {
    value.rgb.iter().all(|v| v.is_finite()) && (0.0..=1.0).contains(&value.alpha)
}

/// The sorted times on the shared clock. Different frame rates sample
/// the same color at equal elapsed time.
pub fn times(
    arena: &Arena,
    id: EntityId,
) -> impl DoubleEndedIterator<Item = Time> + ExactSizeIterator + '_ {
    let animation = tracks(arena, id);
    let tracks = CHANNELS.map(|name| {
        animation
            .and_then(|a| a.channel(name))
            .map_or(&[][..], |curve| curve.keys())
    });
    let red = tracks[0];
    // Ordinary keys share the same time in all four channels. Keep this
    // path allocation-free. Imported partial keys must still be reachable
    // from the strip, the previous/next commands and agent inspection.
    let separate = tracks[1..]
        .iter()
        .any(|keys| {
            keys.len() != red.len() || keys.iter().zip(red).any(|(key, r)| key.time != r.time)
        })
        .then(|| {
            let mut times = tracks
                .into_iter()
                .flatten()
                .map(|key| key.time)
                .collect::<Vec<_>>();
            times.sort_unstable();
            times.dedup();
            times
        });
    (0..separate.as_ref().map_or(red.len(), Vec::len)).map(move |index| {
        separate
            .as_ref()
            .map_or_else(|| red[index].time, |all| all[index])
    })
}

/// Only the override. Before the first key (or without animation) the
/// ordinary fill path continues to resolve the swatch or its fallback.
pub(crate) fn animated(arena: &Arena, id: EntityId, time: Time) -> Option<Color> {
    let animation = tracks(arena, id)?;
    let mut rgba = [0.; 4];
    for (channel, dst) in CHANNELS.into_iter().zip(&mut rgba) {
        let curve = animation.channel(channel)?;
        if time < curve.keys().first()?.time {
            return None;
        }
        *dst = curve.sample(time)? as f32;
    }
    let [r, g, b, alpha] = rgba;
    let value = Color {
        rgb: [r, g, b],
        alpha,
        space: ColorSpace::Srgb,
    };
    valid(value).then_some(value)
}

/// Displayed swatch color on an animation timeline, including its base.
#[must_use]
pub fn sample(arena: &Arena, id: EntityId, time: Time) -> Option<Color> {
    animated(arena, id, time).or_else(|| color(arena, id))
}

/// The key exactly at this time. Held or interpolated values do not
/// enable removing or moving a key.
#[must_use]
pub fn exact(arena: &Arena, id: EntityId, time: Time) -> Option<ColorKey> {
    let animation = tracks(arena, id)?;
    let mut interpolation = None;
    for channel in CHANNELS {
        let keys = animation.channel(channel)?.keys();
        let i = keys.binary_search_by_key(&time, |key| key.time).ok()?;
        if interpolation.is_some_and(|old| old != keys[i].interpolation) {
            return None;
        }
        interpolation = Some(keys[i].interpolation);
    }
    let transition = match interpolation? {
        Interpolation::Constant => Transition::Hold,
        Interpolation::Linear => Transition::Linear,
        Interpolation::Bezier { .. } => return None,
    };
    Some(ColorKey {
        color: animated(arena, id, time)?,
        transition,
    })
}

/// Any color channel at this instant occupies the frame, including
/// partial or unfamiliar channels from an imported project.
#[must_use]
pub fn occupied(arena: &Arena, id: EntityId, time: Time) -> bool {
    tracks(arena, id).is_some_and(|animation| {
        animation.channels().any(|(name, curve)| {
            name.strip_prefix(super::COLOR)
                .is_some_and(|tail| tail.starts_with('.'))
                && curve.keys().binary_search_by_key(&time, |k| k.time).is_ok()
        })
    })
}

/// Replacing an incomplete key or a curve the editor cannot reproduce
/// would erase artist data. Ordinary holds between keys are editable.
#[must_use]
pub fn unsupported(arena: &Arena, id: EntityId, time: Time) -> bool {
    occupied(arena, id, time) && exact(arena, id, time).is_none()
}

fn insert(animation: &mut Animation, time: Time, value: ColorKey) {
    let value_srgb = value.color.to_space(ColorSpace::Srgb);
    let [r, g, b] = value_srgb.rgb;
    for (name, value_number) in CHANNELS.into_iter().zip([r, g, b, value_srgb.alpha]) {
        animation.channel_mut(name).insert(Key {
            time,
            value: f64::from(value_number),
            interpolation: value.transition.interpolation(),
        });
    }
}

fn erase(animation: &mut Animation, time: Time) {
    for name in CHANNELS {
        let channel = animation.channel_mut(name);
        channel.remove(time);
        if channel.keys().is_empty() {
            animation.remove_channel(name);
        }
    }
}

// Preserve other animation channels on a swatch. The undo step exchanges
// just the affected extension, as layer motion does.
fn change(
    arena: &Arena,
    id: EntityId,
    update: impl FnOnce(&mut Animation),
) -> Option<SetExtension> {
    color(arena, id)?;
    let old = tracks(arena, id);
    let mut next = old.cloned().unwrap_or_default();
    update(&mut next);
    if old == Some(&next) {
        return None;
    }
    Some(if next.channels().next().is_none() {
        SetExtension::remove(id, Animation::NAME)
    } else {
        SetExtension::set(id, next)
    })
}

/// Insert or update one color key. The original base color is unchanged.
#[must_use]
pub fn put(arena: &Arena, id: EntityId, time: Time, value: ColorKey) -> Option<Edit> {
    if time < Time::ZERO
        || !valid(value.color.to_space(ColorSpace::Srgb))
        || unsupported(arena, id, time)
    {
        return None;
    }
    let write = change(arena, id, |animation| insert(animation, time, value))?;
    let edit = Edit::new(tr!("swatch-time-key")).then(write);
    Some(super::colors(edit, HashSet::from([id])))
}

/// Remove a single key, exposing the previous hold, interpolation or base.
#[must_use]
pub fn remove(arena: &Arena, id: EntityId, time: Time) -> Option<Edit> {
    exact(arena, id, time)?;
    let write = change(arena, id, |animation| erase(animation, time))?;
    let edit = Edit::new(tr!("swatch-time-delete")).then(write);
    Some(super::colors(edit, HashSet::from([id])))
}

/// Move or duplicate a key, keeping the outgoing interpolation. Reject
/// an occupied destination, even if only part of a key survived an import.
#[must_use]
pub fn retime(arena: &Arena, id: EntityId, from: Time, to: Time, copy: bool) -> Option<Edit> {
    let value = exact(arena, id, from)?;
    if to < Time::ZERO || occupied(arena, id, to) {
        return None;
    }
    let write = change(arena, id, |animation| {
        if !copy {
            erase(animation, from);
        }
        insert(animation, to, value);
    })?;
    let label = if copy {
        tr!("swatch-time-duplicate")
    } else {
        tr!("swatch-time-move")
    };
    Some(super::colors(
        Edit::new(label).then(write),
        HashSet::from([id]),
    ))
}

fn look_name(name: &str) -> Option<&str> {
    let name = name.trim();
    (!name.is_empty() && name.chars().count() <= 80 && !name.chars().any(char::is_control))
        .then_some(name)
}

/// Saved looks in name order. Within each look the swatches follow the
/// supplied palette order. Equal RGB values remain distinct.
#[must_use]
pub fn looks(arena: &Arena, ids: &[EntityId]) -> BTreeMap<String, Vec<(EntityId, Color)>> {
    let mut out = BTreeMap::<String, Vec<_>>::new();
    for &id in ids {
        if color(arena, id).is_none() {
            continue;
        }
        let Ok(entry) = arena.get_by_id(id) else {
            continue;
        };
        for (key, value) in entry.properties().iter() {
            if let Some(name) = key.strip_prefix(LOOK)
                && look_name(name) == Some(name)
                && let Value::Color(value) = value
                && valid(*value)
            {
                out.entry(name.to_owned()).or_default().push((id, *value));
            }
        }
    }
    out
}

/// Save the colors visible now for a chosen group. A new look never
/// silently replaces an existing one or includes a newly added swatch.
#[must_use]
pub fn save_look(arena: &Arena, ids: &[EntityId], name: &str, time: Time) -> Option<Edit> {
    write_look(arena, ids, name, time, false)
}

/// Replace a known look in one undo step. A narrower selection removes
/// the omitted members, even when the name and their base colors stay.
#[must_use]
pub fn replace_look(arena: &Arena, ids: &[EntityId], name: &str, time: Time) -> Option<Edit> {
    write_look(arena, ids, name, time, true)
}

fn write_look(
    arena: &Arena,
    ids: &[EntityId],
    name: &str,
    time: Time,
    replace: bool,
) -> Option<Edit> {
    let property = format!("{LOOK}{}", look_name(name)?);
    if ids.is_empty() || time < Time::ZERO {
        return None;
    }
    let mut old = HashSet::new();
    for id in list(arena) {
        if let Some(existing) = arena.get_by_id(id).ok()?.property(&property) {
            if !replace || !matches!(existing,Value::Color(value) if valid(*value)) {
                return None;
            }
            old.insert(id);
        }
    }
    if replace && old.is_empty() {
        return None;
    }
    let mut edit = Edit::new(tr!("swatch-time-save-look"));
    let mut seen = HashSet::new();
    for &id in ids {
        if seen.insert(id) {
            let value = sample(arena, id, time)?;
            if !valid(value.to_space(ColorSpace::Srgb)) {
                return None;
            }
            edit = edit.then(SetProperty::new(id, &property, value));
        }
    }
    for id in old {
        if seen.insert(id) {
            edit = edit.then(SetProperty::remove(id, &property));
        }
    }
    Some(super::metadata(edit, seen))
}

/// Key a saved look or its members' base colors in a single palette edit.
/// Detached, missing and unrelated swatches never acquire a key.
#[must_use]
pub fn apply_look(
    arena: &Arena,
    name: &str,
    time: Time,
    transition: Transition,
    base: bool,
) -> Option<Edit> {
    if time < Time::ZERO {
        return None;
    }
    let property = format!("{LOOK}{}", look_name(name)?);
    let mut edit = Edit::new(if base {
        tr!("swatch-time-base-look")
    } else {
        tr!("swatch-time-apply-look")
    });
    let mut changed = HashSet::new();
    for id in list(arena) {
        let Some(Value::Color(value)) = arena.get_by_id(id).ok()?.property(&property) else {
            continue;
        };
        // Keep the visible membership in sync with the values we key.
        if !valid(*value) {
            return None;
        }
        let value = if base { color(arena, id)? } else { *value };
        if !valid(value.to_space(ColorSpace::Srgb)) || unsupported(arena, id, time) {
            return None;
        }
        if let Some(write) = change(arena, id, |animation| {
            insert(
                animation,
                time,
                ColorKey {
                    color: value,
                    transition,
                },
            )
        }) {
            edit = edit.then(write);
            changed.insert(id);
        }
    }
    (!changed.is_empty()).then(|| super::colors(edit, changed))
}

/// Forget a saved look. Keys already created from it remain editable.
#[must_use]
pub fn forget_look(arena: &Arena, name: &str) -> Option<Edit> {
    let property = format!("{LOOK}{}", look_name(name)?);
    let mut edit = Edit::new(tr!("swatch-time-forget-look"));
    let mut changed = HashSet::new();
    for id in list(arena) {
        if matches!(
            arena.get_by_id(id).ok()?.property(&property),
            Some(Value::Color(_))
        ) {
            edit = edit.then(SetProperty::remove(id, &property));
            changed.insert(id);
        }
    }
    (!changed.is_empty()).then(|| super::metadata(edit, changed))
}
