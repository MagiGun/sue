//! Edit several keys of one graph curve together. The keys that stay
//! hold their place: a gesture is shortened until no chosen key meets
//! one, so a group never replaces or passes a key as a single drag can.

use super::graph::{Channel, Tracks};
use super::{Ease, Edit, figure};
use crate::anim::frame_index;
use crate::camera;
use std::collections::BTreeSet;
use sue_core::{Arena, Entity, EntityId, Rate, Time};
use sue_model::{Curve, Interpolation, Key};

#[cfg(test)]
mod tests;

/// The chosen keys of one curve on the timeline they are edited in.
#[derive(Clone, Copy, Debug)]
pub struct Selection<'a> {
    /// The channel's name.
    pub channel: &'a str,
    /// The exact times of the chosen keys, in order.
    pub times: &'a [Time],
    /// The timeline's frame rate.
    pub rate: Rate,
    /// The timeline's frames.
    pub length: u32,
}

/// What a gesture does to the chosen keys. Values are in the channel's
/// own units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Op {
    /// Move in time, in value, or both.
    Move {
        /// Frames to move by.
        frames: i64,
        /// Added to every value.
        value: f64,
    },
    /// Spread the keys over other frames, each on the nearest one.
    Retime {
        /// Frame of the first chosen key.
        first: i64,
        /// Frame of the last chosen key.
        last: i64,
    },
    /// Stretch the values about one that stays.
    Scale {
        /// The value that stays.
        pivot: f64,
        /// How much the distance to it grows.
        factor: f64,
    },
}

/// A curve as an edit would leave it.
#[derive(Clone, Debug, PartialEq)]
pub struct Preview {
    /// All its keys.
    pub curve: Curve,
    /// The times the chosen keys have now, in order.
    pub times: Vec<Time>,
}

impl Selection<'_> {
    fn frame(&self, time: Time) -> i64 {
        frame_index(time, self.rate)
    }

    fn at(&self, frame: i64) -> Time {
        Time::from_frames(frame, self.rate)
    }

    fn has(&self, time: Time) -> bool {
        self.times.binary_search(&time).is_ok()
    }

    /// The frames of the first and the last chosen key.
    #[must_use]
    pub fn span(&self) -> Option<[i64; 2]> {
        Some([
            self.frame(*self.times.first()?),
            self.frame(*self.times.last()?),
        ])
    }

    /// Where a chosen key goes. A key between two frames keeps its
    /// distance from the frame before it.
    fn destination(&self, op: Op, time: Time) -> Time {
        let frame = self.frame(time);
        let to = match op {
            Op::Move { frames, .. } => frame.saturating_add(frames),
            Op::Retime { first, last } => {
                let Some([from, end]) = self.span() else {
                    return time;
                };
                let old = i128::from((end - from).max(1));
                let new = i128::from(last - first);
                let offset = i128::from(frame - from);
                first + ((offset * new + old / 2).div_euclid(old)) as i64
            }
            Op::Scale { .. } => frame,
        };
        if to == frame {
            return time;
        }
        let rest = (time - self.at(frame)).min(self.at(to + 1) - self.at(to) - Time(1));
        self.at(to) + rest
    }

    /// Whether every key keeps its place in the order, on a frame of its
    /// own, and none is taken off the timeline.
    fn holds(&self, keys: &[Key], op: Op) -> bool {
        let last = i64::from(self.length) - 1;
        let mut before: Option<(i64, bool)> = None;
        for key in keys {
            let from = self.frame(key.time);
            let to = if self.has(key.time) {
                self.frame(self.destination(op, key.time))
            } else {
                from
            };
            let moved = to != from;
            if (to < 0 && to < from) || (to > last && to > from) {
                return false;
            }
            // Keys an import left on one frame stay so until moved.
            if before.is_some_and(|(frame, other)| (moved || other) && frame >= to) {
                return false;
            }
            before = Some((to, moved));
        }
        true
    }

    /// The nearest edit to `op` that the other keys, the timeline and the
    /// value limits allow. `limits` gives the lowest and highest value
    /// for a key that has the given one; a value already outside them is
    /// kept, and moves only back towards them.
    #[must_use]
    pub fn fit(&self, curve: &Curve, op: Op, limits: impl Fn(f64) -> [f64; 2]) -> Option<Op> {
        let keys = curve.keys();
        let [from, end] = self.span()?;
        let final_frame = i64::from(self.length) - 1;
        if !op.finite() {
            return None;
        }
        let chosen = || {
            keys.iter()
                .enumerate()
                .filter(|(_, key)| self.has(key.time))
        };
        let (mut low, mut high) = (f64::NEG_INFINITY, f64::INFINITY);
        let op = match op {
            Op::Move { frames, value } => {
                let (mut back, mut forward) = ((-from).min(0), (final_frame - end).max(0));
                for (i, key) in chosen() {
                    let frame = self.frame(key.time);
                    if let Some(k) = i
                        .checked_sub(1)
                        .map(|i| keys[i])
                        .filter(|k| !self.has(k.time))
                    {
                        back = back.max((self.frame(k.time) + 1 - frame).min(0));
                    }
                    if let Some(k) = keys.get(i + 1).filter(|k| !self.has(k.time)) {
                        forward = forward.min((self.frame(k.time) - 1 - frame).max(0));
                    }
                    let [min, max] = limits(key.value);
                    low = low.max((min - key.value).min(0.0));
                    high = high.min((max - key.value).max(0.0));
                }
                Op::Move {
                    frames: frames.clamp(back, forward),
                    value: value.max(low).min(high),
                }
            }
            Op::Retime {
                mut first,
                mut last,
            } => {
                // Fewer frames than keys can never hold them. Beyond that
                // the edge steps back until every key has its own frame.
                let least = (self.times.len() as i64 - 1).min(end - from);
                first = first.max(from.min(0)).min(end - least);
                last = last.min(end.max(final_frame)).max(from + least);
                while !self.holds(keys, Op::Retime { first, last }) {
                    if [first, last] == [from, end] {
                        return None;
                    }
                    first += (from - first).signum();
                    last += (end - last).signum();
                }
                Op::Retime { first, last }
            }
            Op::Scale { pivot, factor } => {
                for (_, key) in chosen() {
                    let reach = key.value - pivot;
                    if reach == 0.0 {
                        continue;
                    }
                    let [min, max] = limits(key.value);
                    let a = (min.min(key.value) - pivot) / reach;
                    let b = (max.max(key.value) - pivot) / reach;
                    low = low.max(a.min(b).min(1.0));
                    high = high.min(a.max(b).max(1.0));
                }
                Op::Scale {
                    pivot,
                    factor: factor.max(low).min(high),
                }
            }
        };
        Some(op)
    }

    /// The edited keys with the hand-shaped segments that go with them.
    pub(super) fn apply(&self, data: &mut Channel, op: Op) -> bool {
        let keys = data.curve.keys();
        if !op.finite()
            || self.times.is_empty()
            || !self
                .times
                .iter()
                .all(|time| keys.binary_search_by_key(time, |key| key.time).is_ok())
            || !self.holds(keys, op)
        {
            return false;
        }
        let mut curve = Curve::new();
        let mut manual = BTreeSet::new();
        for (i, key) in keys.iter().enumerate() {
            let next = keys.get(i + 1);
            let (left, right) = (self.has(key.time), next.is_some_and(|k| self.has(k.time)));
            let mut to = *key;
            if left {
                to.time = self.destination(op, key.time);
                to.value = op.value(key.value);
            }
            if data.manual.contains(&key.time) {
                manual.insert(to.time);
                if let Interpolation::Bezier { out, incoming } = &mut to.interpolation {
                    // Handles stretch with a segment that is stretched as
                    // a whole. One with an end that stays keeps them.
                    if let (true, true, Some(next)) = (left, right, next) {
                        let span = (self.destination(op, next.time) - to.time).seconds();
                        let ratio = span / (next.time - key.time).seconds();
                        out[0] *= ratio;
                        incoming[0] *= ratio;
                    }
                    if let Op::Scale { factor, .. } = op {
                        out[1] *= if left { factor } else { 1.0 };
                        incoming[1] *= if right { factor } else { 1.0 };
                    }
                }
            }
            if !(to.value as f32).is_finite() {
                return false;
            }
            curve.insert(to);
        }
        let changed = curve != data.curve;
        data.curve = curve;
        data.manual = manual;
        changed
    }

    /// The times of the chosen keys after `op`.
    #[must_use]
    pub fn moved(&self, op: Op) -> Vec<Time> {
        self.times
            .iter()
            .map(|&time| self.destination(op, time))
            .collect()
    }

    /// The curve while a gesture is in progress. Nothing is changed.
    #[must_use]
    pub fn preview(&self, entity: &Entity, op: Op) -> Option<Preview> {
        let mut data = Channel::read(entity, self.channel);
        if !self.apply(&mut data, op) {
            return None;
        }
        figure::unwrap_angles(self.channel, &mut data.curve);
        data.smooth();
        Some(Preview {
            curve: data.curve,
            times: self.moved(op),
        })
    }

    /// Take the chosen keys away.
    #[must_use]
    pub fn delete(&self, arena: &Arena, layer: EntityId) -> Option<Edit> {
        let label = if camera::is_camera(arena, layer) {
            tr!("delete-camera-keyframe")
        } else {
            tr!("delete-keyframe")
        };
        super::delete_where(arena, layer, self.times, label, |name| name == self.channel)
    }

    /// Set how every chosen key moves on to the next.
    #[must_use]
    pub fn ease(&self, arena: &Arena, layer: EntityId, ease: Ease) -> Option<Edit> {
        super::ease_where(arena, layer, self.times, ease, |name| name == self.channel)
    }

    /// One undo step for the finished gesture; `None` when it changes
    /// nothing or would put two keys on one frame.
    #[must_use]
    pub fn edit(&self, arena: &Arena, layer: EntityId, op: Op) -> Option<Edit> {
        let mut tracks = Tracks::new(arena, layer);
        tracks
            .update(self.channel, |data| self.apply(data, op))
            .then(|| tracks.finish(arena, layer, tr!("graph-edit-curve")))
    }
}

impl Op {
    fn finite(self) -> bool {
        match self {
            Self::Move { value, .. } => value.is_finite(),
            Self::Retime { .. } => true,
            Self::Scale { pivot, factor } => pivot.is_finite() && factor.is_finite(),
        }
    }

    fn value(self, value: f64) -> f64 {
        match self {
            Self::Move { value: by, .. } => value + by,
            Self::Retime { .. } => value,
            Self::Scale { factor: 1.0, .. } => value,
            Self::Scale { pivot, factor } => pivot + (value - pivot) * factor,
        }
    }
}
