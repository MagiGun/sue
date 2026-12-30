//! A figure's pose lives on its layer's animation. The figure model
//! supplies the unkeyed pose, and changing its shape leaves compatible
//! keys in place. The layer camera and World placement have separate curves.

use super::{CopiedKey, Ease, Edit, KEYFRAMES, graph, keyframes_on};
use crate::figure::{self as model, Kind, Pose};
use crate::three::{self, Placement};
use std::collections::HashSet;
use std::fmt::Write;
use sue_core::txn::SetProperty;
use sue_core::{Arena, Entity, EntityId, Time, Value};
use sue_model::{Animation, Curve, picture};

mod timing;
pub use timing::{Timing, editable, remove, set_ease, timing};

#[cfg(test)]
mod tests;

pub(super) const PREFIX: &str = "figure.pose.";

/// A complete drawing figure at one instant, before World placement.
#[derive(Clone, Debug, PartialEq)]
pub struct Sample {
    /// Local joint rotations, in the figure's skeleton order.
    pub pose: Pose,
    /// Where the model stands within its 3D layer.
    pub place: Placement,
}

impl Sample {
    /// Every number of it, as [`Layout::visit`] names them.
    fn values(&self) -> impl Iterator<Item = f32> + Clone + '_ {
        self.pose
            .0
            .iter()
            .flatten()
            .copied()
            .chain(self.place.position)
            .chain(self.place.turn)
            .chain([self.place.scale])
    }
}

struct Layout {
    stem: String,
    joints: usize,
}

/// Imported rig cache IDs change with colors and morphs. Only ordered
/// joint names and parent indices matter when reusing pose channels.
/// Use stable FNV-1a over UTF-8 and fixed-width little endian indices.
fn skeleton(joints: &[model::Joint]) -> u64 {
    let mut id = 0xcbf2_9ce4_8422_2325_u64;
    for joint in joints {
        let parent = joint.parent.map_or(u32::MAX, |index| index as u32);
        for byte in parent
            .to_le_bytes()
            .into_iter()
            .chain((joint.name.len() as u64).to_le_bytes())
            .chain(joint.name.bytes())
        {
            id = (id ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
        }
    }
    id
}

fn actor(arena: &Arena, layer: EntityId) -> Option<&Entity> {
    if !three::is_3d(arena, layer) {
        return None;
    }
    arena.get_by_id(model::of_layer(arena, layer)?).ok()
}

impl Layout {
    fn of(entity: &Entity) -> Option<Self> {
        let kind = entity
            .property(model::KIND)
            .and_then(Value::as_str)
            .map_or(Kind::Body, Kind::from_key);
        let joints = match kind {
            Kind::Body => model::JOINTS.len(),
            Kind::Hand => model::HAND.len(),
            Kind::Head => model::HEAD_JOINTS.len(),
            Kind::Imported => {
                let rig = crate::model3d::rig(crate::model3d::rig_of(entity))?;
                return (!rig.joints.is_empty()).then(|| Self {
                    stem: format!("{PREFIX}rig.{:016x}.", skeleton(&rig.joints)),
                    joints: rig.joints.len(),
                });
            }
        };
        Some(Self {
            stem: format!("{PREFIX}{}.", kind.key()),
            joints,
        })
    }

    /// Reuse one string for every curve lookup during playback. The order
    /// here matches the flat sequence of values written by key().
    fn visit(&self, mut field: impl FnMut(&str) -> Option<()>) -> Option<()> {
        let mut name = self.stem.clone();
        for index in 0..self.joints {
            name.truncate(self.stem.len());
            write!(name, "joint.{index}.").ok()?;
            for axis in ['x', 'y', 'z'] {
                name.push(axis);
                field(&name)?;
                name.pop();
            }
        }
        for tail in [
            "position.x",
            "position.y",
            "position.z",
            "turn.x",
            "turn.y",
            "turn.z",
            "scale",
        ] {
            name.truncate(self.stem.len());
            name.push_str(tail);
            field(&name)?;
        }
        Some(())
    }
}

/// Compatible channels for the timeline's range operations, including
/// when a new destination has no keys yet.
#[must_use]
pub fn channels(arena: &Arena, layer: EntityId) -> Vec<String> {
    let Some(layout) = actor(arena, layer).and_then(Layout::of) else {
        return Vec::new();
    };
    let mut names = Vec::with_capacity(layout.joints * 3 + 7);
    let _ = layout.visit(|name| {
        names.push(name.to_owned());
        Some(())
    });
    names
}

/// Only the current rig belongs on the clipboard. Curves of a previous
/// model stay dormant and can play again when it is restored.
pub(super) fn compatible(arena: &Arena, layer: EntityId) -> impl FnMut(&str) -> bool {
    let mut known = None;
    move |name: &str| {
        !name.starts_with(PREFIX)
            || known
                .get_or_insert_with(|| channels(arena, layer).into_iter().collect::<HashSet<_>>())
                .contains(name)
    }
}

pub(super) fn accepts(arena: &Arena, layer: EntityId, keys: &[CopiedKey]) -> bool {
    let mut allows = compatible(arena, layer);
    keys.iter().all(|key| {
        allows(&key.channel) && (!key.channel.starts_with(PREFIX) || (key.value as f32).is_finite())
    })
}

/// Remove whole revolutions before smoothing. Revisit both sides after
/// inserts, moves, pastes and deletions, even when keys arrive backwards.
/// Handle offsets are relative and follow their key without modification.
pub(super) fn unwrap_angles(name: &str, curve: &mut Curve) {
    if name != crate::three::LIGHT
        && name != crate::three::world::lighting::CHANNELS[0]
        && (!name.starts_with(PREFIX) || (!name.contains(".joint.") && !name.contains(".turn.")))
    {
        return;
    }
    if !curve
        .keys()
        .windows(2)
        .any(|pair| (pair[1].value - pair[0].value).abs() > 180.0)
    {
        return;
    }
    let mut out = Curve::new();
    for mut key in curve.keys().iter().copied() {
        if let Some(last) = out.keys().last() {
            let delta = key.value - last.value;
            if delta.abs() > 180.0 {
                key.value -= (delta / 360.0).round() * 360.0;
            }
        }
        out.insert(key);
    }
    *curve = out;
}

pub(crate) fn angle(value: f32) -> f32 {
    if value.abs() <= 180.0 {
        value
    } else {
        (value + 180.0).rem_euclid(360.0) - 180.0
    }
}

/// The complete keyed pose. A different skeleton, missing channel,
/// disabled animation or invalid number leaves the static model in use.
#[must_use]
pub fn sample(arena: &Arena, layer: EntityId, time: Time) -> Option<Sample> {
    let entity = arena.get_by_id(layer).ok()?;
    if !keyframes_on(entity) || entity.class() != three::CLASS {
        return None;
    }
    let animation = entity.ext::<Animation>()?;
    // A camera or World placement by itself must not load a rig.
    if !animation
        .channels()
        .any(|(name, _)| name.starts_with(PREFIX))
    {
        return None;
    }
    let layout = Layout::of(actor(arena, layer)?)?;
    let mut pose = Pose(vec![[0.0; 3]; layout.joints]);
    let mut place = Placement::default();
    let mut fields = pose
        .0
        .iter_mut()
        .flatten()
        .chain(&mut place.position)
        .chain(&mut place.turn)
        .chain(std::iter::once(&mut place.scale));
    layout.visit(|name| {
        let value = animation.channel(name)?.sample(time)? as f32;
        if !value.is_finite() {
            return None;
        }
        *fields.next()? = value;
        Some(())
    })?;
    for joint in &mut pose.0 {
        *joint = joint.map(angle);
    }
    place.turn = place.turn.map(angle);
    place.scale = place
        .scale
        .clamp(*Placement::SCALES.start(), *Placement::SCALES.end());
    Some(Sample { pose, place })
}

/// A pose that cannot currently be sampled is still animation. Never
/// reinterpret an edit on that frame as an edit of the model's rest pose.
#[must_use]
pub fn animated(arena: &Arena, layer: EntityId) -> bool {
    let Ok(entity) = arena.get_by_id(layer) else {
        return false;
    };
    if !keyframes_on(entity) {
        return false;
    }
    let Some(animation) = entity.ext::<Animation>() else {
        return false;
    };
    let Some(layout) = actor(arena, layer).and_then(Layout::of) else {
        return false;
    };
    animation
        .channels()
        .any(|(name, curve)| name.starts_with(&layout.stem) && !curve.keys().is_empty())
}

/// Sample only the keyed body seen in the active take. Camera controls
/// and object lighting use their own time.
#[must_use]
pub fn displayed(arena: &Arena, layer: EntityId, time: Time) -> Option<Sample> {
    sample(
        arena,
        layer,
        crate::anim::cadence::movement_time(arena, layer, time),
    )
}

/// The visible pose for editing, including an unanimated or disabled rig.
#[must_use]
pub fn current(arena: &Arena, layer: EntityId, time: Time) -> Option<Sample> {
    displayed(arena, layer, time).or_else(|| {
        if animated(arena, layer) {
            return None;
        }
        let entity = actor(arena, layer)?;
        let layout = Layout::of(entity)?;
        let pose = Pose::of(entity);
        (pose.0.len() == layout.joints && pose.0.iter().flatten().all(|v| v.is_finite())).then(
            || Sample {
                pose,
                place: Placement::of(entity),
            },
        )
    })
}

/// Whether the active figure has a complete set of playable channels.
#[must_use]
pub fn keyed(arena: &Arena, layer: EntityId) -> bool {
    sample(arena, layer, Time::ZERO).is_some()
}

/// Key the whole figure as one undoable change without redrawing or
/// modifying the shared model. Reject invalid poses before editing.
#[must_use]
pub fn key(arena: &Arena, layer: EntityId, time: Time, value: &Sample, ease: Ease) -> Option<Edit> {
    let mut tracks = graph::Tracks::new(arena, layer);
    write_pose(&mut tracks, arena, layer, time, value, ease)?;
    let mut edit = tracks.finish(arena, layer, tr!("key-figure"));
    if !arena.get_by_id(layer).is_ok_and(keyframes_on) {
        edit = edit.then(SetProperty::new(layer, KEYFRAMES, true));
    }
    Some(edit)
}

/// Key a whole motion, whose times go up, as one undoable change. It
/// takes the place of the keys between its first and last.
#[must_use]
pub fn key_all(arena: &Arena, layer: EntityId, motion: &[(Time, Sample)]) -> Option<Edit> {
    let entity = arena.get_by_id(layer).ok()?;
    let source = actor(arena, layer)?;
    let layout = Layout::of(source)?;
    let (first, last) = (motion.first()?.0, motion.last()?.0);
    let sound = motion.windows(2).all(|pair| pair[0].0 < pair[1].0)
        && motion.iter().all(|(_, sample)| {
            sample.pose.0.len() == layout.joints
                && Placement::SCALES.contains(&sample.place.scale)
                && sample.values().all(f32::is_finite)
        });
    if picture::is_locked(entity) || picture::is_locked(source) || !sound {
        return None;
    }
    let mut tracks = graph::Tracks::new(arena, layer);
    let mut fields: Vec<_> = motion
        .iter()
        .map(|(time, sample)| (*time, sample.values()))
        .collect();
    layout.visit(|name| {
        let values = fields
            .iter_mut()
            .map(|(time, field)| Some((*time, field.next()?)))
            .collect::<Option<Vec<_>>>()?;
        tracks.update(name, |channel| {
            let old: Vec<Time> = channel
                .curve
                .keys()
                .iter()
                .map(|key| key.time)
                .filter(|time| (first..=last).contains(time))
                .collect();
            for time in old {
                channel.curve.remove(time);
            }
            for (i, &(time, value)) in values.iter().enumerate() {
                // What stands still needs only its two ends.
                let still = |other: Option<&(Time, f32)>| other.is_some_and(|o| o.1 == value);
                if !(still(values.get(i + 1)) && i > 0 && still(values.get(i - 1))) {
                    channel.put(time, f64::from(value), Ease::Linear);
                }
            }
            true
        });
        Some(())
    })?;
    let mut edit = tracks.finish(arena, layer, tr!("key-motion"));
    if !keyframes_on(entity) {
        edit = edit.then(SetProperty::new(layer, KEYFRAMES, true));
    }
    Some(edit)
}

// A general layer key includes the figure and camera or World placement.
// Both parts must use one curve batch so the second preserves the first.
pub(super) fn write_pose(
    tracks: &mut graph::Tracks,
    arena: &Arena,
    layer: EntityId,
    time: Time,
    value: &Sample,
    ease: Ease,
) -> Option<()> {
    let entity = arena.get_by_id(layer).ok()?;
    let source = actor(arena, layer)?;
    let layout = Layout::of(source)?;
    if picture::is_locked(entity)
        || picture::is_locked(source)
        || layout.joints != value.pose.0.len()
        || !Placement::SCALES.contains(&value.place.scale)
    {
        return None;
    }
    let mut fields = value.values();
    if !fields.clone().all(f32::is_finite) {
        return None;
    }
    layout.visit(|name| {
        let number = f64::from(fields.next()?);
        tracks.update(name, |channel| {
            let keys = channel.curve.keys();
            let interpolation = keys
                .binary_search_by_key(&time, |k| k.time)
                .map_or(ease, |i| Ease::of(keys[i].interpolation));
            channel.put(time, number, interpolation);
            true
        });
        Some(())
    })?;
    Some(())
}

// A value edited in the graph can outlive its surrounding full poses.
// Preserve the other axes at the nearest surviving sample when a delete
// or range edit removes their last value. A partial paste into an unkeyed
// figure inherits that figure's own resting pose.
pub(super) fn complete_partial(arena: &Arena, layer: EntityId, animation: &mut Animation) {
    use sue_model::{Interpolation, Key};
    let Some(layout) = actor(arena, layer).and_then(Layout::of) else {
        return;
    };
    let mut first: Option<Time> = None;
    let mut missing = false;
    let _ = layout.visit(|name| {
        if let Some(key) = animation
            .channel(name)
            .and_then(|curve| curve.keys().first())
        {
            first = Some(first.map_or(key.time, |time| time.min(key.time)));
        } else {
            missing = true;
        }
        Some(())
    });
    if !missing {
        return;
    }
    let Some(time) = first else {
        return;
    };
    let Some(base) = current(arena, layer, time) else {
        return;
    };
    let mut fields = base.values();
    let _ = layout.visit(|name| {
        let value = f64::from(fields.next()?);
        if animation
            .channel(name)
            .is_none_or(|curve| curve.keys().is_empty())
        {
            animation.channel_mut(name).insert(Key {
                time,
                value,
                interpolation: Interpolation::Linear,
            });
        }
        Some(())
    });
}
