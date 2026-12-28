//! An editable pin rig on a raster. Bindings and keyed displacements
//! use fractions of the original raster's width and height. Resizing it
//! and moving it on the canvas therefore keep the pins on the drawing.

use super::graph::{Channel, Tracks};
use super::{CopiedKey, Ease, Edit, keyframes_on};
use crate::anim::{cadence::movement::Clock, setup, timeline};
use crate::composite::{FrameView, PinWarp};
use crate::doc;
use crate::warp::Pin;
use std::sync::Arc;
use sue_core::txn::SetProperty;
use sue_core::{Arena, Entity, EntityId, PixelFormat, Time, Value};
use sue_model::{Animation, picture};

/// Maximum number of controls on one raster. Each grid sample visits
/// the pins twice, irrespective of the number of keyframes.
pub const LIMIT: usize = 24;
/// Timeline created on the first edit of a still page.
pub const START_FPS: u32 = 24;
/// Two seconds of editable frames on a still page.
pub const START_LENGTH: u32 = 48;
const PROPERTY: &str = "anim.pins";
pub(super) const PREFIX: &str = "layer.pin.";
const VERSION: i64 = 1;

#[derive(Clone, Debug, PartialEq)]
struct Binding {
    id: EntityId,
    rest: [f64; 2],
}

impl Binding {
    fn channels(&self) -> [String; 2] {
        ["x", "y"].map(|axis| format!("{PREFIX}{}.{axis}", self.id))
    }

    fn value(&self) -> Value {
        Value::List(vec![
            Value::Text(self.id.to_string()),
            Value::Vec2(self.rest),
        ])
    }

    fn pin(&self, size: [u32; 2], shift: [f64; 2]) -> Pin {
        let pixels = |v: [f64; 2]| std::array::from_fn(|i| (v[i] * f64::from(size[i])) as f32);
        Pin::at(pixels(self.rest)).dragged(pixels(std::array::from_fn(|i| {
            self.rest[i]
                + if shift[i].is_finite() {
                    shift[i].clamp(-4., 4.)
                } else {
                    0.
                }
        })))
    }
}

// Skip an unknown or damaged binding list as a whole. Preserve it on
// disk by refusing to replace it with a partially understood draft.
fn bindings(entity: &Entity) -> Option<(bool, Vec<Binding>)> {
    let Value::List(data) = entity.property(PROPERTY)? else {
        return None;
    };
    let [
        Value::Int(VERSION),
        Value::Bool(activated),
        Value::List(list),
    ] = data.as_slice()
    else {
        return None;
    };
    if list.len() > LIMIT {
        return None;
    }
    let mut out = Vec::<Binding>::with_capacity(list.len());
    for value in list {
        let Value::List(fields) = value else {
            return None;
        };
        let [Value::Text(id), Value::Vec2(rest)] = fields.as_slice() else {
            return None;
        };
        if id.len() != 36 {
            return None;
        }
        let id = id.parse::<EntityId>().ok()?;
        if id.is_nil()
            || out.iter().any(|p| p.id == id)
            || !rest.iter().all(|v| (0.0..=1.0).contains(v))
        {
            return None;
        }
        out.push(Binding { id, rest: *rest });
    }
    Some((*activated, out))
}

pub(super) fn channels(arena: &Arena, layer: EntityId) -> Vec<String> {
    arena
        .get_by_id(layer)
        .ok()
        .and_then(bindings)
        .into_iter()
        .flat_map(|(_, list)| list)
        .flat_map(|p| p.channels())
        .collect()
}

/// A paste can transfer these curves only to the same rig or a copy
/// of it. Matching by ordinal would move an unrelated part of a drawing.
pub(in crate::anim) fn accepts(arena: &Arena, layer: EntityId, keys: &[CopiedKey]) -> bool {
    let mut known = None;
    keys.iter().all(|key| {
        !key.channel.starts_with(PREFIX)
            || known
                .get_or_insert_with(|| channels(arena, layer))
                .contains(&key.channel)
    })
}

/// Playback reads only the two samples per pin, never copying key lists.
pub(super) fn sample(arena: &Arena, layer: EntityId, time: Time) -> Option<PinWarp> {
    let entity = arena.get_by_id(layer).ok()?;
    let (_, bindings) = bindings(entity)?;
    let animation = entity.ext::<Animation>()?;
    let raster = doc::raster(arena, layer)?;
    let size = [raster.width(), raster.height()];
    let pins = bindings
        .iter()
        .map(|binding| {
            let shift = binding.channels().map(|name| {
                animation
                    .channel(&name)
                    .and_then(|curve| curve.sample(time))
                    .unwrap_or(0.)
            });
            binding.pin(size, shift)
        })
        .collect();
    PinWarp::new(size, pins)
}

#[derive(Clone, Debug, PartialEq)]
struct Control {
    binding: Binding,
    axes: [Channel; 2],
}

impl Control {
    fn pin(&self, size: [u32; 2], time: Time) -> Pin {
        self.binding.pin(
            size,
            std::array::from_fn(|i| self.axes[i].curve.sample(time).unwrap_or(0.)),
        )
    }
}

/// Editable draft. History shares unchanged controls and never retains
/// a copy of the raster, the arena or other animation channels.
#[derive(Clone, Debug, PartialEq)]
pub struct Rig {
    picture: EntityId,
    layer: EntityId,
    revision: [u64; 2],
    movement: Clock,
    size: [u32; 2],
    activated: bool,
    controls: Vec<Arc<Control>>,
}

impl Rig {
    /// Start a pose edit on an unlocked raster in the active picture.
    ///
    /// # Errors
    /// Returns a user-facing explanation if the layer cannot be edited.
    pub fn open(arena: &Arena, picture: EntityId, layer: EntityId) -> Result<Self, String> {
        let bad = || tr!("pins-select-layer");
        let entity = arena.get_by_id(layer).map_err(|_| bad())?;
        let page = arena.get_by_id(picture).map_err(|_| bad())?;
        let seq = timeline(arena, picture);
        let raster = doc::raster(arena, layer).ok_or_else(bad)?;
        if raster.format() != PixelFormat::Rgba8
            || raster.width() == 0
            || raster.height() == 0
            || !picture::layers(arena, picture).contains(&layer)
            || crate::vector::is_vector(arena, layer)
        {
            return Err(bad());
        }
        if std::iter::once(layer)
            .chain(doc::folders_around(arena, layer))
            .any(|id| {
                arena.get_by_id(id).map_or(true, picture::is_locked)
                    || seq
                        .into_iter()
                        .flat_map(|sequence| &sequence.tracks)
                        .any(|track| {
                            track.locked
                                && (setup::track_layer(track) == Some(id)
                                    || crate::anim::track_folder(track) == Some(id))
                        })
            })
        {
            return Err(tr!("timeline-locked-rows"));
        }
        if !keyframes_on(entity)
            && entity
                .ext::<Animation>()
                .is_some_and(|a| a.channels().any(|(_, curve)| !curve.keys().is_empty()))
        {
            return Err(tr!("pins-disabled"));
        }
        let (activated, bindings) = if entity.property(PROPERTY).is_some() {
            bindings(entity).ok_or_else(|| tr!("pins-incompatible"))?
        } else {
            (false, Vec::new())
        };
        let controls = bindings
            .into_iter()
            .map(|binding| {
                let axes = binding.channels().map(|name| Channel::read(entity, &name));
                Arc::new(Control { binding, axes })
            })
            .collect();
        Ok(Self {
            picture,
            layer,
            size: [raster.width(), raster.height()],
            revision: [page.revision(), entity.revision()],
            movement: Clock::read(arena, picture, layer)?,
            activated,
            controls,
        })
    }

    /// The displayed movement tick at a playhead frame. Key operations
    /// themselves accept exact times, including keys between ticks.
    #[must_use]
    pub fn movement_frame(&self, frame: u32) -> u32 {
        self.movement.frame(frame)
    }

    /// The layer being posed.
    #[must_use]
    pub fn layer(&self) -> EntityId {
        self.layer
    }

    /// Raster size in pixels.
    #[must_use]
    pub fn size(&self) -> [u32; 2] {
        self.size
    }

    /// Number of controls.
    #[must_use]
    pub fn len(&self) -> usize {
        self.controls.len()
    }

    /// Whether the layer has no pins.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.controls.is_empty()
    }

    /// Number of axis keys, for bounding draft history.
    #[must_use]
    pub fn key_count(&self) -> usize {
        self.controls
            .iter()
            .flat_map(|p| &p.axes)
            .map(|axis| axis.curve.keys().len())
            .sum()
    }

    /// Rest and posed position of one control in raster pixels.
    #[must_use]
    pub fn pin(&self, index: usize, time: Time) -> Option<Pin> {
        Some(self.controls.get(index)?.pin(self.size, time))
    }

    /// Times keyed on this control.
    #[must_use]
    pub fn times(&self, index: usize) -> Vec<Time> {
        let Some(p) = self.controls.get(index) else {
            return Vec::new();
        };
        let mut times: Vec<_> = p
            .axes
            .iter()
            .flat_map(|axis| axis.curve.keys().iter().map(|key| key.time))
            .collect();
        times.sort_unstable();
        times.dedup();
        times
    }

    /// Interpolation leading from the selected key.
    #[must_use]
    pub fn ease(&self, index: usize, time: Time) -> Option<Ease> {
        self.controls.get(index)?.axes.iter().find_map(|axis| {
            let keys = axis.curve.keys();
            let i = keys.binary_search_by_key(&time, |key| key.time).ok()?;
            Some(Ease::of(keys[i].interpolation))
        })
    }

    fn rest(&self, at: [f32; 2]) -> Option<[f64; 2]> {
        let rest = std::array::from_fn(|i| f64::from(at[i]) / f64::from(self.size[i]));
        rest.iter().all(|v| (0.0..=1.0).contains(v)).then_some(rest)
    }

    /// Add a stationary anchor on the unposed raster, in pixels.
    pub fn add(&mut self, at: [f32; 2]) -> Option<usize> {
        let rest = self.rest(at)?;
        if self.len() >= LIMIT || self.controls.iter().any(|p| p.binding.rest == rest) {
            return None;
        }
        self.controls.push(Arc::new(Control {
            binding: Binding {
                id: EntityId::new(),
                rest,
            },
            axes: Default::default(),
        }));
        Some(self.len() - 1)
    }

    /// Adjust a binding across the whole animation, retaining its offsets.
    pub fn bind(&mut self, index: usize, at: [f32; 2]) -> bool {
        let Some(rest) = self.rest(at) else {
            return false;
        };
        if self.controls.iter().any(|p| p.binding.rest == rest) {
            return false;
        }
        let Some(p) = self.controls.get_mut(index) else {
            return false;
        };
        Arc::make_mut(p).binding.rest = rest;
        true
    }

    /// Remove one control with both of its curves.
    pub fn remove(&mut self, index: usize) -> bool {
        if index >= self.len() {
            return false;
        }
        self.controls.remove(index);
        true
    }

    /// Pose a control in raster pixels. A first drag later than frame
    /// one also sets a resting key there so earlier frames stay anchored.
    pub fn key(&mut self, index: usize, time: Time, at: [f32; 2], ease: Ease) -> bool {
        let Some(p) = self.controls.get_mut(index) else {
            return false;
        };
        if time < Time::ZERO || !at.into_iter().all(f32::is_finite) {
            return false;
        }
        let p = Arc::make_mut(p);
        for (i, axis) in p.axes.iter_mut().enumerate() {
            let value = f64::from(at[i]) / f64::from(self.size[i]) - p.binding.rest[i];
            if time > Time::ZERO && axis.curve.keys().is_empty() {
                axis.put(Time::ZERO, 0., ease);
            }
            axis.put(time, value.clamp(-4., 4.), ease);
            axis.smooth();
        }
        true
    }

    /// Set the outgoing interpolation of an existing key only.
    pub fn set_ease(&mut self, index: usize, time: Time, ease: Ease) -> bool {
        let Some(p) = self.controls.get_mut(index) else {
            return false;
        };
        let mut changed = false;
        for axis in &mut Arc::make_mut(p).axes {
            if let Some(mut key) = axis.curve.remove(time) {
                changed |= axis.manual.remove(&time) || Ease::of(key.interpolation) != ease;
                key.interpolation = ease.interpolation();
                axis.curve.insert(key);
                axis.smooth();
            }
        }
        changed
    }

    /// Move both axes of one pin together. Only a key on that same pin
    /// can be replaced when dropping onto an occupied frame.
    pub fn move_key(&mut self, index: usize, from: Time, to: Time) -> bool {
        if from == to || to < Time::ZERO {
            return false;
        }
        let Some(p) = self.controls.get_mut(index) else {
            return false;
        };
        let mut changed = false;
        for axis in &mut Arc::make_mut(p).axes {
            if axis.move_to(from, to, None) {
                axis.smooth();
                changed = true;
            }
        }
        changed
    }

    /// Delete a pin key without affecting any other control or channel.
    pub fn delete_key(&mut self, index: usize, time: Time) -> bool {
        let Some(p) = self.controls.get_mut(index) else {
            return false;
        };
        let mut changed = false;
        for axis in &mut Arc::make_mut(p).axes {
            if axis.curve.remove(time).is_some() {
                axis.manual.remove(&time);
                axis.smooth();
                changed = true;
            }
        }
        changed
    }

    /// Replace only the selected raster's pins at the given playhead time.
    pub fn preview(&self, view: &mut FrameView, time: Time, rest: bool) {
        view.pins.retain(|(id, _)| *id != self.layer);
        if !rest {
            let time = self.movement.at(time);
            let pins = self
                .controls
                .iter()
                .map(|p| p.pin(self.size, time))
                .collect();
            if let Some(bend) = PinWarp::new(self.size, pins) {
                view.pins.push((self.layer, bend));
            }
        }
    }

    /// One undoable edit for the whole draft, or none for no change.
    ///
    /// # Errors
    /// Rejects a stale draft or a newly locked layer.
    pub fn edit(&self, arena: &Arena) -> Result<Option<Edit>, String> {
        let before = Self::open(arena, self.picture, self.layer)?;
        if self.revision != before.revision
            || self.size != before.size
            || self.movement != before.movement
        {
            return Err(tr!("pins-stale"));
        }
        if before == *self {
            return Ok(None);
        }
        let mut tracks = Tracks::new(arena, self.layer);
        for p in &before.controls {
            if !self
                .controls
                .iter()
                .any(|next| next.binding.id == p.binding.id)
            {
                for name in p.binding.channels() {
                    tracks.remove(&name);
                }
            }
        }
        for p in &self.controls {
            let prior = before
                .controls
                .iter()
                .find(|prior| prior.binding.id == p.binding.id);
            for (i, name) in p.binding.channels().into_iter().enumerate() {
                if prior.is_some_and(|old| old.axes[i] == p.axes[i]) {
                    continue;
                }
                if p.axes[i].curve.keys().is_empty() {
                    tracks.remove(&name);
                    continue;
                }
                tracks.update(&name, |axis| {
                    *axis = p.axes[i].clone();
                    true
                });
            }
        }
        let animated = self.key_count() > 0;
        let entity = arena.get_by_id(self.layer).map_err(|_| tr!("pins-stale"))?;
        let mut edit = if animated || before.key_count() > 0 {
            tracks.finish(arena, self.layer, tr!("anim-pins"))
        } else {
            Edit::new(tr!("anim-pins"))
        };
        // A resting binding alone must not switch the layer into
        // keyframe editing. Release the switch only when we turned it
        // on and no ordinary motion has since been added.
        let activated = animated && (self.activated || !keyframes_on(entity));
        if animated && !keyframes_on(entity) {
            edit = edit.then(SetProperty::new(self.layer, super::KEYFRAMES, true));
        } else if !animated
            && self.activated
            && keyframes_on(entity)
            && entity.ext::<Animation>().is_none_or(|animation| {
                animation
                    .channels()
                    .all(|(name, curve)| name.starts_with(PREFIX) || curve.keys().is_empty())
            })
        {
            edit = edit.then(SetProperty::remove(self.layer, super::KEYFRAMES));
        }
        if self.is_empty() {
            edit = edit.then(SetProperty::remove(self.layer, PROPERTY));
        } else {
            let list = self.controls.iter().map(|p| p.binding.value()).collect();
            let property = Value::List(vec![
                Value::Int(VERSION),
                Value::Bool(activated),
                Value::List(list),
            ]);
            edit = edit.then(SetProperty::new(self.layer, PROPERTY, property));
        }
        if timeline(arena, self.picture).is_none() {
            edit = edit.then(setup::create_timeline(
                arena,
                self.picture,
                START_FPS,
                START_LENGTH,
                &setup::Settings::named(tr!("timeline-1")),
            ));
        }
        Ok(Some(edit))
    }
}

#[cfg(test)]
mod tests;
