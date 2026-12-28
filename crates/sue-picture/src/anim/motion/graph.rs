//! The graph editor uses the same curves as playback. A sparse property
//! says which outgoing segments have hand-set tangents, so future key
//! edits can still calculate the other tangents automatically.

use super::*;
use std::collections::{BTreeMap, BTreeSet};

pub(super) const MANUAL: &str = "anim.manual_handles";

/// Which control point of a segment is being moved.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Side {
    /// Offset from the left key.
    Out,
    /// Offset from the right key.
    In,
}

impl Side {
    /// Limit a point to its segment without moving the other arm. The
    /// numeric controls, drag preview and committed curve use this alike.
    #[must_use]
    pub fn limited(self, left: Key, right: Key, mut offset: [f64; 2]) -> Option<[f64; 2]> {
        let Interpolation::Bezier { out, incoming } = left.interpolation else {
            return None;
        };
        if left.time >= right.time
            || !offset
                .into_iter()
                .chain(out)
                .chain(incoming)
                .all(f64::is_finite)
        {
            return None;
        }
        let span = (right.time - left.time).seconds();
        offset[0] = match self {
            Self::Out => offset[0].clamp(0.0, (span + incoming[0]).clamp(0.0, span)),
            Self::In => offset[0].clamp((out[0] - span).clamp(-span, 0.0), 0.0),
        };
        Some(offset)
    }
}

/// A proposed edit to one curve, also used for an uncommitted preview.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Drag {
    /// A key and its outgoing handles move together.
    Key {
        /// Time of the original key.
        from: Time,
        /// New time. The dragged key replaces any key here.
        to: Time,
        /// New value, in the channel's native units.
        value: f64,
    },
    /// Both handles belong to the key at the start of a segment.
    Handle {
        /// The time of the left key.
        start: Time,
        /// The end being edited.
        side: Side,
        /// Offset from that end, in seconds and native value units.
        offset: [f64; 2],
    },
}

/// The times of the segments the artist shaped by hand on a channel.
fn markers(value: Option<&Value>) -> BTreeSet<Time> {
    let Some(Value::List(times)) = value else {
        return BTreeSet::new();
    };
    times
        .iter()
        .filter_map(|value| match value {
            Value::Time(time) => Some(*time),
            _ => None,
        })
        .collect()
}

fn property(entity: &Entity) -> Option<&BTreeMap<String, Value>> {
    match entity.property(MANUAL)? {
        Value::Map(map) => Some(map),
        _ => None,
    }
}

/// Whether a segment starting at `time` has manual handles.
#[must_use]
pub fn manual(entity: &Entity, channel: &str, time: Time) -> bool {
    matches!(property(entity).and_then(|map| map.get(channel)),
        Some(Value::List(times)) if times.binary_search_by_key(&time, |item| match item {
            Value::Time(t) => *t,
            _ => Time::ZERO,
        }).is_ok())
}

/// Keep the control points ordered, even when a move or paste puts a
/// different key just after this one. Shorten both arms proportionally.
fn bounded(mut out: [f64; 2], mut incoming: [f64; 2], span: f64) -> Interpolation {
    out[0] = out[0].clamp(0.0, span);
    incoming[0] = incoming[0].clamp(-span, 0.0);
    let reach = out[0] - incoming[0];
    if reach > span {
        out[0] *= span / reach;
        incoming[0] = out[0] - span;
    }
    Interpolation::Bezier { out, incoming }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Channel {
    pub(super) curve: Curve,
    pub(super) manual: BTreeSet<Time>,
}

impl Channel {
    pub(super) fn read(entity: &Entity, name: &str) -> Self {
        Self {
            curve: entity
                .ext::<Animation>()
                .and_then(|anim| anim.channel(name))
                .cloned()
                .unwrap_or_default(),
            manual: markers(property(entity).and_then(|map| map.get(name))),
        }
    }

    pub(super) fn put(&mut self, time: Time, value: f64, ease: Ease) {
        // Object-tool and camera updates pass a default ease. They must
        // not silently reset a custom segment when updating its value.
        let interpolation = if self.manual.contains(&time) {
            self.curve.remove(time).map(|key| key.interpolation)
        } else {
            None
        }
        .unwrap_or_else(|| ease.interpolation());
        self.curve.insert(Key {
            time,
            value,
            interpolation,
        });
    }

    pub(super) fn move_to(&mut self, from: Time, to: Time, value: Option<f64>) -> bool {
        let Some(mut key) = self.curve.remove(from) else {
            return false;
        };
        let manual = self.manual.remove(&from);
        self.manual.remove(&to);
        if manual {
            self.manual.insert(to);
        }
        let changed = from != to || value.is_some_and(|v| v != key.value);
        key.time = to;
        key.value = value.unwrap_or(key.value);
        self.curve.insert(key);
        changed
    }

    fn drag(&mut self, drag: Drag) -> bool {
        match drag {
            Drag::Key { from, to, value } => {
                value.is_finite() && self.move_to(from, to, Some(value))
            }
            Drag::Handle {
                start,
                side,
                offset,
            } => {
                let keys = self.curve.keys();
                let Ok(index) = keys.binary_search_by_key(&start, |key| key.time) else {
                    return false;
                };
                let Some(next) = keys.get(index + 1) else {
                    return false;
                };
                let mut key = keys[index];
                let Interpolation::Bezier {
                    mut out,
                    mut incoming,
                } = key.interpolation
                else {
                    return false;
                };
                let Some(offset) = side.limited(key, *next, offset) else {
                    return false;
                };
                match side {
                    Side::Out => out = offset,
                    Side::In => incoming = offset,
                }
                let interpolation = bounded(out, incoming, (next.time - start).seconds());
                if interpolation == key.interpolation {
                    return false;
                }
                key.interpolation = interpolation;
                self.curve.insert(key);
                self.manual.insert(start);
                true
            }
        }
    }

    pub(super) fn smooth(&mut self) {
        if !self
            .curve
            .keys()
            .iter()
            .any(|key| matches!(key.interpolation, Interpolation::Bezier { .. }))
        {
            self.manual.clear();
            return;
        }
        let mut result = smoothed(&self.curve);
        let keys = self.curve.keys();
        self.manual.retain(|time| {
            let Ok(index) = keys.binary_search_by_key(time, |key| key.time) else {
                return false;
            };
            let Some(next) = keys.get(index + 1) else {
                return false;
            };
            let mut key = keys[index];
            let Interpolation::Bezier { out, incoming } = key.interpolation else {
                return false;
            };
            if !out.into_iter().chain(incoming).all(f64::is_finite) {
                return false;
            }
            key.interpolation = bounded(out, incoming, (next.time - key.time).seconds());
            result.insert(key);
            true
        });
        self.curve = result;
    }
}

/// The editable curve while a drag is in progress. Only the selected
/// channel is copied. No artwork or animation component is changed.
#[must_use]
pub fn preview(entity: &Entity, channel: &str, drag: Drag) -> Option<Curve> {
    // A handle move cannot affect the slopes of neighbouring keys.
    // Avoid re-reading the marker list and rebuilding the entire curve.
    let move_key = matches!(drag, Drag::Key { .. });
    let mut data = Channel {
        curve: entity.ext::<Animation>()?.channel(channel)?.clone(),
        manual: if move_key {
            markers(property(entity).and_then(|map| map.get(channel)))
        } else {
            BTreeSet::new()
        },
    };
    if !data.drag(drag) {
        return None;
    }
    if move_key {
        figure::unwrap_angles(channel, &mut data.curve);
        data.smooth();
    }
    Some(data.curve)
}

/// One undo step for a completed graph drag or keyboard adjustment.
#[must_use]
pub fn edit(arena: &Arena, layer: EntityId, channel: &str, drag: Drag) -> Option<Edit> {
    let mut tracks = Tracks::new(arena, layer);
    tracks
        .write(channel, matches!(drag, Drag::Key { .. }), |data| {
            data.drag(drag)
        })
        .then(|| tracks.finish(arena, layer, tr!("graph-edit-curve")))
}

/// Reset just the selected segment, including a manually shaped Smooth
/// segment, without affecting keys on any other channel.
#[must_use]
pub fn set_ease(
    arena: &Arena,
    layer: EntityId,
    channel: &str,
    time: Time,
    ease: Ease,
) -> Option<Edit> {
    super::ease_where(arena, layer, &[time], ease, |name| name == channel)
}

/// World Space cuts share the exact channel order of ordinary camera keys.
pub(crate) const CAMERA_CHANNELS: [&str; 8] = super::camera3d::CHANNELS;

/// Replace camera segments in one edit, without recalculating tangents
/// around a cut. A rejected channel discards the whole proposal.
pub(crate) fn camera_segments(
    arena: &Arena,
    layer: EntityId,
    label: String,
    mut change: impl FnMut(usize, &mut Curve, &mut BTreeSet<Time>) -> bool,
) -> Option<Edit> {
    let entity = arena.get_by_id(layer).ok()?;
    let manual = property(entity);
    if entity.property(MANUAL).is_some() && manual.is_none() {
        return None;
    }
    let mut tracks = Tracks::new(arena, layer);
    for (index, name) in CAMERA_CHANNELS.into_iter().enumerate() {
        if let Some(value) = manual.and_then(|map| map.get(name))
            && !matches!(value, Value::List(times) if times.iter().all(|t| matches!(t, Value::Time(_))))
        {
            return None;
        }
        if !tracks.write(name, false, |data| {
            change(index, &mut data.curve, &mut data.manual)
        }) {
            return None;
        }
    }
    Some(tracks.finish(arena, layer, label))
}

/// Accumulates multiple channel changes in a single component write. An
/// untouched channel, even a curve owned by another applet, stays exact.
pub(super) struct Tracks {
    pose_changed: bool,
    animation: Animation,
    manual: BTreeMap<String, Value>,
}

impl Tracks {
    pub(super) fn new(arena: &Arena, layer: EntityId) -> Self {
        Self {
            pose_changed: false,
            animation: animation_of(arena, layer),
            manual: arena
                .get_by_id(layer)
                .ok()
                .and_then(property)
                .cloned()
                .unwrap_or_default(),
        }
    }

    pub(super) fn names(&self) -> Vec<String> {
        self.animation
            .channels()
            .map(|(name, _)| name.to_owned())
            .collect()
    }

    pub(super) fn update(&mut self, name: &str, change: impl FnOnce(&mut Channel) -> bool) -> bool {
        self.write(name, true, change)
    }

    fn write(
        &mut self,
        name: &str,
        smooth: bool,
        change: impl FnOnce(&mut Channel) -> bool,
    ) -> bool {
        let curve = self.animation.remove_channel(name);
        let existed = curve.is_some();
        let mut channel = Channel {
            curve: curve.unwrap_or_default(),
            manual: markers(self.manual.get(name)),
        };
        let changed = change(&mut channel);
        if changed {
            self.pose_changed |= name.starts_with(figure::PREFIX);
            if smooth {
                figure::unwrap_angles(name, &mut channel.curve);
                channel.smooth();
            }
            if channel.manual.is_empty() {
                self.manual.remove(name);
            } else {
                let times = channel.manual.into_iter().map(Value::Time).collect();
                self.manual.insert(name.to_owned(), Value::List(times));
            }
        }
        if changed || existed {
            *self.animation.channel_mut(name) = channel.curve;
        }
        changed
    }

    pub(super) fn finish(mut self, arena: &Arena, layer: EntityId, label: String) -> Edit {
        if self.pose_changed {
            figure::complete_partial(arena, layer, &mut self.animation);
        }
        let mut edit = Edit::new(label).then(SetExtension::set(layer, self.animation));
        let before = arena.get_by_id(layer).ok().and_then(property);
        if self.manual.is_empty() {
            if before.is_some() {
                edit = edit.then(SetProperty::remove(layer, MANUAL));
            }
        } else if before != Some(&self.manual) {
            edit = edit.then(SetProperty::new(layer, MANUAL, Value::Map(self.manual)));
        }
        edit
    }

    pub(super) fn clear(&mut self) {
        self.animation = Animation::new();
        self.manual.clear();
    }

    pub(super) fn remove(&mut self, name: &str) {
        self.animation.remove_channel(name);
        self.manual.remove(name);
    }

    /// Move the original curves and their manual markers together without
    /// running the automatic tangent calculation on either set of tracks.
    pub(super) fn transfer(&mut self, names: &[&str], to: &mut Self) {
        for &name in names {
            if let Some(curve) = self.animation.remove_channel(name) {
                *to.animation.channel_mut(name) = curve;
                if let Some(markers) = self.manual.remove(name) {
                    to.manual.insert(name.to_owned(), markers);
                }
            }
        }
    }

    pub(super) fn has_keys(&self) -> bool {
        self.animation
            .channels()
            .any(|(_, curve)| !curve.keys().is_empty())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{camera, doc};
    use sue_core::ReversibleTransaction;

    fn rate() -> Rate {
        Rate::new(12, 1)
    }

    fn at(frame: i64) -> Time {
        Time::from_frames(frame, rate())
    }

    fn picture() -> (Arena, EntityId, EntityId) {
        let mut arena = Arena::new();
        let (mut made, picture) = doc::create(&doc::NewPicture::default()).unwrap();
        made.apply(&mut arena).unwrap();
        let layer = doc::layers(&arena, picture).last().unwrap().id;
        (arena, picture, layer)
    }

    fn sample(arena: &Arena, layer: EntityId) -> Curve {
        animation_of(arena, layer)
            .channel(POSITION_X)
            .unwrap()
            .clone()
    }

    fn shaped() -> (Arena, EntityId) {
        let (mut arena, _, layer) = picture();
        for frame in [0, 12, 24] {
            key(
                &arena,
                layer,
                at(frame),
                &[(POSITION_X, frame as f64), (SCALE, 2.0)],
                Ease::Smooth,
            )
            .apply(&mut arena)
            .unwrap();
        }
        let drag = Drag::Handle {
            start: at(0),
            side: Side::Out,
            offset: [0.48, 37.5],
        };
        let before = arena.get_by_id(layer).unwrap().clone();
        let previewed = preview(&before, POSITION_X, drag).unwrap();
        assert_ne!(previewed.sample(at(3)), sample(&arena, layer).sample(at(3)));
        assert_eq!(arena.get_by_id(layer).unwrap(), &before);
        let mut edit = edit(&arena, layer, POSITION_X, drag).unwrap();
        edit.apply(&mut arena).unwrap();
        let after = arena.get_by_id(layer).unwrap().clone();
        assert_eq!(sample(&arena, layer), previewed);
        assert!(manual(&after, POSITION_X, at(0)));
        assert!(!manual(&after, SCALE, at(0)));
        edit.revert(&mut arena).unwrap();
        assert_eq!(arena.get_by_id(layer).unwrap(), &before);
        edit.apply(&mut arena).unwrap();
        assert_eq!(arena.get_by_id(layer).unwrap(), &after);
        (arena, layer)
    }

    #[test]
    fn manual_handles_round_trip_survive_pose_changes_and_reset_on_request() {
        let (arena, layer) = shaped();
        let mut file = sue_core::SueFile::new();
        file.set_arena(&arena);
        let mut loaded = sue_core::SueFile::from_bytes(&file.to_bytes())
            .unwrap()
            .arena(&sue_model::registry())
            .unwrap();
        assert_eq!(sample(&loaded, layer), sample(&arena, layer));
        assert!(manual(loaded.get_by_id(layer).unwrap(), POSITION_X, at(0)));
        let before = sample(&loaded, layer).keys()[0].interpolation;
        for frame in [0, 12, 18] {
            key(
                &loaded,
                layer,
                at(frame),
                &[(POSITION_X, 32.0)],
                Ease::Linear,
            )
            .apply(&mut loaded)
            .unwrap();
            assert_eq!(sample(&loaded, layer).keys()[0].interpolation, before);
        }
        let mut reset = super::set_ease(&loaded, layer, POSITION_X, at(0), Ease::Smooth).unwrap();
        reset.apply(&mut loaded).unwrap();
        assert_ne!(sample(&loaded, layer).keys()[0].interpolation, before);
        assert!(loaded.get_by_id(layer).unwrap().property(MANUAL).is_none());
        reset.revert(&mut loaded).unwrap();
        assert_eq!(sample(&loaded, layer).keys()[0].interpolation, before);
    }

    #[test]
    fn alt_drag_keeps_the_source_and_its_handles_and_only_replaces_matching_channels() {
        let (mut arena, layer) = shaped();
        key(&arena, layer, at(11), &[(OPACITY, 0.35)], Ease::Linear)
            .apply(&mut arena)
            .unwrap();
        let before = arena.get_by_id(layer).unwrap().clone();
        assert!(duplicate_key(&arena, layer, at(0), at(0)).is_none());
        assert!(duplicate_key(&arena, layer, at(5), at(11)).is_none());
        let mut duplicate = duplicate_key(&arena, layer, at(0), at(11)).unwrap();
        duplicate.apply(&mut arena).unwrap();
        let entity = arena.get_by_id(layer).unwrap();
        for frame in [0, 11] {
            assert!(manual(entity, POSITION_X, at(frame)));
            let k = sample(&arena, layer)
                .keys()
                .iter()
                .find(|k| k.time == at(frame))
                .copied()
                .unwrap();
            let Interpolation::Bezier { out, .. } = k.interpolation else {
                panic!()
            };
            assert_eq!(out[1], 37.5);
        }
        let opacity = pose(&arena, layer, at(11), [64, 64])
            .unwrap()
            .opacity
            .unwrap();
        assert!((opacity - 0.35).abs() < 1e-5);
        let after = entity.clone();
        duplicate.revert(&mut arena).unwrap();
        assert_eq!(arena.get_by_id(layer).unwrap(), &before);
        duplicate.apply(&mut arena).unwrap();
        assert_eq!(arena.get_by_id(layer).unwrap(), &after);
    }

    #[test]
    fn crossed_replaced_pasted_and_shifted_keys_keep_ordered_handles_and_undo() {
        let (mut arena, layer) = shaped();
        let initial = arena.get_by_id(layer).unwrap().clone();
        let copied = copy_keys(&arena, layer, rate(), 0, 1);
        let mut pasted = paste_keys(&arena, layer, rate(), 11, &copied).unwrap();
        pasted.apply(&mut arena).unwrap();
        assert!(manual(arena.get_by_id(layer).unwrap(), POSITION_X, at(11)));
        let curve = sample(&arena, layer);
        let Interpolation::Bezier { out, incoming } = curve.keys()[1].interpolation else {
            panic!()
        };
        assert_eq!(out[1], 37.5);
        assert!(
            out[0] >= 0.0 && incoming[0] <= 0.0 && out[0] <= at(1).seconds() + incoming[0] + 1e-10
        );
        pasted.revert(&mut arena).unwrap();
        assert_eq!(arena.get_by_id(layer).unwrap(), &initial);
        let mut crossed = move_key(&arena, layer, at(0), at(23)).unwrap();
        crossed.apply(&mut arena).unwrap();
        assert!(manual(arena.get_by_id(layer).unwrap(), POSITION_X, at(23)));
        assert!(!manual(arena.get_by_id(layer).unwrap(), POSITION_X, at(0)));
        let mut shifted = shift_edit(&arena, layer, 1, 7, rate()).unwrap();
        shifted.apply(&mut arena).unwrap();
        assert!(manual(arena.get_by_id(layer).unwrap(), POSITION_X, at(30)));
        shifted.revert(&mut arena).unwrap();
        let mut replace = move_key(&arena, layer, at(12), at(23)).unwrap();
        replace.apply(&mut arena).unwrap();
        assert_eq!(sample(&arena, layer).keys().len(), 2);
        assert!(!manual(arena.get_by_id(layer).unwrap(), POSITION_X, at(23)));
        replace.revert(&mut arena).unwrap();
        crossed.revert(&mut arena).unwrap();
        assert_eq!(arena.get_by_id(layer).unwrap(), &initial);
        let automatic = copy_keys(&arena, layer, rate(), 12, 13);
        let mut overwrite = paste_keys(&arena, layer, rate(), 0, &automatic).unwrap();
        overwrite.apply(&mut arena).unwrap();
        assert!(!manual(arena.get_by_id(layer).unwrap(), POSITION_X, at(0)));
        overwrite.revert(&mut arena).unwrap();
        assert_eq!(arena.get_by_id(layer).unwrap(), &initial);
    }

    #[test]
    fn moving_one_channel_to_the_last_key_prunes_the_orphan_marker_only() {
        let (mut arena, layer) = shaped();
        let old = animation_of(&arena, layer);
        let drag = Drag::Key {
            from: at(0),
            to: at(24),
            value: 44.0,
        };
        let mut change = edit(&arena, layer, POSITION_X, drag).unwrap();
        change.apply(&mut arena).unwrap();
        assert_eq!(sample(&arena, layer).sample(at(24)), Some(44.0));
        assert_eq!(
            animation_of(&arena, layer).channel(SCALE),
            old.channel(SCALE)
        );
        assert!(arena.get_by_id(layer).unwrap().property(MANUAL).is_none());
        change.revert(&mut arena).unwrap();
        assert_eq!(animation_of(&arena, layer), old);
        for offset in [[f64::NAN, 0.0], [0.0, f64::INFINITY]] {
            let invalid = Drag::Handle {
                start: at(0),
                side: Side::In,
                offset,
            };
            assert!(edit(&arena, layer, POSITION_X, invalid).is_none());
        }
    }

    #[test]
    fn camera_incoming_handle_survives_object_tool_updates_and_deletion_undo() {
        let (mut arena, picture, _) = picture();
        let (mut made, folder) = camera::new_camera(&arena, picture, None);
        made.apply(&mut arena).unwrap();
        for frame in [0, 12] {
            camera::key_value(
                &arena,
                folder,
                camera::ANGLE,
                at(frame),
                frame as f64,
                Ease::Smooth,
            )
            .apply(&mut arena)
            .unwrap();
        }
        let incoming = Drag::Handle {
            start: at(0),
            side: Side::In,
            offset: [-2.0, -1.25],
        };
        edit(&arena, folder, camera::ANGLE, incoming)
            .unwrap()
            .apply(&mut arena)
            .unwrap();
        camera::key(&arena, folder, at(0), camera::Camera::still([320, 240]))
            .apply(&mut arena)
            .unwrap();
        let before = arena.get_by_id(folder).unwrap().clone();
        let animation = before.ext::<Animation>().unwrap();
        let Interpolation::Bezier { out, incoming } =
            animation.channel(camera::ANGLE).unwrap().keys()[0].interpolation
        else {
            panic!()
        };
        assert!((out[0] - 1.0 / 3.0).abs() < 1e-10);
        assert_eq!(incoming[1], -1.25);
        assert!(incoming[0] >= out[0] - 1.0);
        assert!(!keyframes_on(&before));
        let mut delete = camera::delete_value_key(&arena, folder, camera::ANGLE, at(12)).unwrap();
        delete.apply(&mut arena).unwrap();
        assert!(arena.get_by_id(folder).unwrap().property(MANUAL).is_none());
        delete.revert(&mut arena).unwrap();
        assert_eq!(arena.get_by_id(folder).unwrap(), &before);
    }
}
