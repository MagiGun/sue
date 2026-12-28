//! Only the edited layer's effect curves are staged. A successful edit
//! merges them with the original movement, pins and other animation.

use super::*;
use crate::anim::motion::graph::{Channel, Tracks};

/// One independently timed effect in a draft stack.
#[derive(Clone, Debug, PartialEq)]
pub struct Stage {
    kind: Kind,
    /// Bypass does not destroy any keys.
    pub enabled: bool,
    channels: Vec<Channel>,
}

impl Stage {
    /// Which filter this stage runs.
    #[must_use]
    pub fn kind(&self) -> Kind {
        self.kind
    }

    /// The currently visible values in the same order as Kind::params.
    #[must_use]
    pub fn values(&self, time: Time) -> Vec<f64> {
        self.kind
            .params()
            .iter()
            .zip(&self.channels)
            .map(|(&p, c)| p.checked(c.curve.sample(time).unwrap_or(p.initial)))
            .collect()
    }

    /// Times from all controls, including any keyed separately in a graph.
    #[must_use]
    pub fn times(&self) -> Vec<Time> {
        let mut times: Vec<_> = self
            .channels
            .iter()
            .flat_map(|c| c.curve.keys().iter().map(|key| key.time))
            .collect();
        times.sort_unstable();
        times.dedup();
        times
    }

    /// Interpolation leaving the current key or starting the current span.
    #[must_use]
    pub fn ease(&self, time: Time) -> Ease {
        self.channels
            .iter()
            .find_map(|channel| {
                let keys = channel.curve.keys();
                let index = keys
                    .partition_point(|key| key.time <= time)
                    .saturating_sub(1);
                Some(Ease::of(keys.get(index)?.interpolation))
            })
            .unwrap_or(Ease::Linear)
    }

    /// Insert or update this frame. Explicitly choosing a new easing mode
    /// releases manual handles here. Editing a value alone preserves them.
    pub fn key(&mut self, time: Time, values: &[f64], ease: Ease) {
        if values.len() != self.channels.len() || values.iter().any(|v| !v.is_finite()) {
            return;
        }
        let reset = self.ease(time) != ease;
        for ((channel, param), &value) in
            self.channels.iter_mut().zip(self.kind.params()).zip(values)
        {
            if reset {
                channel.manual.remove(&time);
            }
            channel.put(time, param.checked(value), ease);
            channel.smooth();
        }
    }
}

/// Uncommitted stage order, bypass flags and editable channels.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Draft {
    stages: Vec<Stage>,
}

impl Draft {
    /// Read only the channels this dialog owns.
    #[must_use]
    pub fn read(entity: &Entity) -> Self {
        let stages = routing(entity)
            .into_iter()
            .filter_map(|(kind, enabled)| {
                let channels: Vec<_> = kind
                    .params()
                    .iter()
                    .map(|p| Channel::read(entity, p.name))
                    .collect();
                channels
                    .iter()
                    .any(|c| !c.curve.keys().is_empty())
                    .then_some(Stage {
                        kind,
                        enabled,
                        channels,
                    })
            })
            .collect();
        Self { stages }
    }

    /// Stages in render order.
    #[must_use]
    pub fn stages(&self) -> &[Stage] {
        &self.stages
    }

    /// Change the parameters or bypass of one stage.
    pub fn stage_mut(&mut self, index: usize) -> Option<&mut Stage> {
        self.stages.get_mut(index)
    }

    /// Append an initial key or return the index of a stage already present.
    pub fn add(&mut self, kind: Kind, time: Time) -> usize {
        if let Some(index) = self.stages.iter().position(|stage| stage.kind == kind) {
            return index;
        }
        let index = self.stages.len();
        let mut stage = Stage {
            kind,
            enabled: true,
            channels: vec![Channel::default(); kind.params().len()],
        };
        stage.key(time, &stage.values(time), Ease::Linear);
        self.stages.push(stage);
        index
    }

    /// Exchange two stages without changing their keys.
    pub fn swap(&mut self, a: usize, b: usize) {
        if a < self.stages.len() && b < self.stages.len() {
            self.stages.swap(a, b);
        }
    }

    /// Remove a stage and its keys from the draft.
    pub fn remove(&mut self, index: usize) {
        if index < self.stages.len() {
            self.stages.remove(index);
        }
    }

    /// Removing the final key also removes the effect from the route.
    pub fn delete_key(&mut self, index: usize, time: Time) {
        let Some(stage) = self.stages.get_mut(index) else {
            return;
        };
        for channel in &mut stage.channels {
            if channel.curve.remove(time).is_some() {
                channel.manual.remove(&time);
                channel.smooth();
            }
        }
        if stage.channels.iter().all(|c| c.curve.keys().is_empty()) {
            self.remove(index);
        }
    }

    /// The same compact settings that the committed frame will sample.
    #[must_use]
    pub fn sample(&self, time: Time) -> Option<Sample> {
        let mut out = Sample::default();
        for stage in self.stages.iter().filter(|stage| stage.enabled) {
            out.push(stage.kind, |i| stage.channels[i].curve.sample(time));
        }
        out.finish()
    }

    /// Merge only modified effect channels into one transaction. Any other
    /// curves and hand-shaped handles stay exactly as they were.
    #[must_use]
    pub fn edit(
        &self,
        arena: &Arena,
        picture: EntityId,
        layer: EntityId,
        label: String,
    ) -> Option<doc::Edit> {
        let entity = arena.get_by_id(layer).ok()?;
        if !target(arena, picture, layer)
            || !anim::editing::range::layer_editable(arena, layer)
            || anim::timeline(arena, picture).is_none()
            || Self::read(entity) == *self
        {
            return None;
        }
        let mut tracks = Tracks::new(arena, layer);
        for kind in Kind::ALL {
            let stage = self.stages.iter().find(|s| s.kind == kind);
            for (i, param) in kind.params().iter().enumerate() {
                let Some(value) = stage
                    .map(|s| &s.channels[i])
                    .filter(|c| !c.curve.keys().is_empty())
                else {
                    tracks.remove(param.name);
                    continue;
                };
                if &Channel::read(entity, param.name) != value {
                    tracks.update(param.name, |c| {
                        c.clone_from(value);
                        true
                    });
                }
            }
        }
        let mut edit = tracks.finish(arena, layer, label);
        let mut order: Vec<_> = self
            .stages
            .iter()
            .map(|stage| {
                let n = stage.kind as i64;
                Value::Int(if stage.enabled { n } else { -n })
            })
            .collect();
        if let Some(Value::List(old)) = entity.property(ORDER) {
            order.extend(
                old.iter()
                    .filter(|v| {
                        !v.as_i64()
                            .is_some_and(|n| (1..=4).contains(&n.unsigned_abs()))
                    })
                    .cloned(),
            );
        }
        if order.is_empty() {
            if entity.property(ORDER).is_some() {
                edit = edit.then(SetProperty::remove(layer, ORDER));
            }
        } else {
            edit = edit.then(SetProperty::new(layer, ORDER, Value::List(order)));
        }
        if !self.stages.is_empty() && !keyframes_on(entity) {
            edit = edit.then(SetProperty::new(layer, KEYFRAMES, true));
        }
        Some(edit)
    }
}
