//! Stage a batch of sparse layer keys. Read-only inspection borrows the
//! existing curves. Only changed channels need new handles and smoothing.

use super::{
    Animation, Arena, Curve, Ease, Edit, Entity, KEYFRAMES, Key, Pose, SetProperty, Time, VALUES,
    batch::{Op, Selection},
    graph, keyframes_on, sampled_pose,
};
use std::{collections::BTreeMap, ops::Range};

/// An omitted ease retains the outgoing segment, or starts a linear one.
pub enum Update<'a> {
    Keys(&'a BTreeMap<Time, (f64, Option<Ease>)>),
    Clear(Range<Time>),
}

pub struct Draft<'a> {
    source: &'a Entity,
    changed: BTreeMap<&'static str, graph::Channel>,
}

impl<'a> Draft<'a> {
    #[must_use]
    pub fn read(source: &'a Entity) -> Self {
        Self {
            source,
            changed: BTreeMap::new(),
        }
    }

    /// Activating the layer would also wake curves from other tools.
    #[must_use]
    pub fn dormant(&self) -> bool {
        !keyframes_on(self.source)
            && self
                .source
                .ext::<Animation>()
                .is_some_and(|a| a.channels().any(|(_, c)| !c.keys().is_empty()))
    }

    #[must_use]
    pub fn curve(&self, name: &str) -> Option<&Curve> {
        match self.changed.get(name) {
            Some(data) => Some(&data.curve),
            None => self.source.ext::<Animation>()?.channel(name),
        }
    }

    #[must_use]
    pub fn manual(&self, name: &str, time: Time) -> bool {
        self.changed.get(name).map_or_else(
            || graph::manual(self.source, name, time),
            |data| data.manual.contains(&time),
        )
    }

    /// Apply one sorted batch per channel. Merge from left to right to
    /// avoid shifting the existing tail for every new key in a long shot.
    pub fn stage(&mut self, name: &'static str, update: Update<'_>) -> bool {
        if !VALUES.contains(&name) || self.changed.contains_key(name) || self.dormant() {
            return false;
        }
        let mut data = graph::Channel::read(self.source, name);
        let mut curve = Curve::new();
        let mut old = data.curve.keys().iter().copied().peekable();
        let mut reset = false;
        match update {
            Update::Clear(span) => {
                for key in old.filter(|key| !span.contains(&key.time)) {
                    curve.insert(key);
                }
            }
            Update::Keys(keys) => {
                for (&time, &(value, ease)) in keys {
                    if !value.is_finite() {
                        return false;
                    }
                    while let Some(key) = old.next_if(|key| key.time < time) {
                        curve.insert(key);
                    }
                    let previous = old.next_if(|key| key.time == time);
                    let interpolation = if let Some(ease) = ease {
                        reset |= data.manual.remove(&time);
                        ease.interpolation()
                    } else {
                        previous.map_or(Ease::Linear.interpolation(), |key| key.interpolation)
                    };
                    curve.insert(Key {
                        time,
                        value,
                        interpolation,
                    });
                }
                for key in old {
                    curve.insert(key);
                }
            }
        }
        if !reset && data.curve == curve {
            return false;
        }
        data.curve = curve;
        data.smooth();
        if !reset && data.curve.keys() == self.curve(name).map_or(&[][..], Curve::keys) {
            return false;
        }
        self.changed.insert(name, data);
        true
    }

    /// Move, retime or scale existing keys, as a drag in the graph does.
    pub fn stage_group(&mut self, keys: &Selection<'_>, op: Op) -> bool {
        let Some(name) = VALUES.into_iter().find(|&name| name == keys.channel) else {
            return false;
        };
        let mut data = graph::Channel::read(self.source, name);
        if self.changed.contains_key(name) || self.dormant() || !keys.apply(&mut data, op) {
            return false;
        }
        data.smooth();
        self.changed.insert(name, data);
        true
    }

    #[must_use]
    pub fn changed(&self) -> bool {
        !self.changed.is_empty()
    }

    /// Local movement and project-clock opacity, exactly as in playback.
    #[must_use]
    pub fn pose(&self, movement: Time, master: Time, size: [u32; 2]) -> Pose {
        if !self.changed() && !keyframes_on(self.source) {
            return Pose::still(size);
        }
        sampled_pose(|name| self.curve(name), movement, master, size)
    }

    /// The edit includes the first enable, never a dormant layer's keys.
    #[must_use]
    pub fn edit(self, arena: &Arena, label: String) -> Option<Edit> {
        let layer = self.source.id();
        if !self.changed()
            || self.dormant()
            || !std::ptr::eq(arena.get_by_id(layer).ok()?, self.source)
            || !crate::anim::editing::range::layer_editable(arena, layer)
        {
            return None;
        }
        let mut tracks = graph::Tracks::new(arena, layer);
        for (name, data) in self.changed {
            if data.curve.keys().is_empty() {
                tracks.remove(name);
            } else {
                tracks.update(name, |target| {
                    *target = data;
                    true
                });
            }
        }
        let mut edit = tracks.finish(arena, layer, label);
        if !keyframes_on(self.source) {
            edit = edit.then(SetProperty::new(layer, KEYFRAMES, true));
        }
        Some(edit)
    }
}
