//! A repeating performance, independent of the picture's exposure sheet.
//! Frame one is time zero. Only timing metadata lives in the property.
//! The shared Animation component holds one sparse curve per control.

use super::{Channel, Pose};
use crate::{
    anim::{self, motion::Ease},
    doc,
};
use sue_core::{
    Arena, ComponentType, Entity, EntityId, Rate, Time, Value,
    txn::{SetExtension, SetProperty},
};
use sue_model::{Animation, Interpolation, Key, picture};

#[cfg(test)]
mod tests;

const PROPERTY: &str = "paint.avatar.take";
const PREFIX: &str = "paint.avatar.take.";
const VERSION: i64 = 1;

/// Editable, one-based pose keys. Each key's easing drives the segment
/// leaving it, including the last key's return to the first.
#[derive(Clone, Debug, PartialEq)]
pub struct Take {
    fps: u32,
    frames: u32,
    keys: Vec<(u32, Pose, Ease)>,
}

impl Default for Take {
    fn default() -> Self {
        Self {
            fps: 12,
            frames: 72,
            keys: Vec::new(),
        }
    }
}

impl Take {
    /// Highest supported playback rate.
    pub const MAX_FPS: u32 = 60;
    /// Longest supported loop in frames.
    pub const MAX_FRAMES: u32 = 360;

    /// Playback rate in frames per second.
    #[must_use]
    pub fn fps(&self) -> u32 {
        self.fps
    }

    /// Number of frames in one loop, including the last frame.
    #[must_use]
    pub fn frames(&self) -> u32 {
        self.frames
    }

    /// Whether no performance poses have been recorded.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }

    /// Frame, pose and outgoing easing in increasing frame order.
    #[must_use]
    pub fn keys(&self) -> Vec<(u32, Pose, Ease)> {
        self.keys.clone()
    }

    /// Read the timeline without copying every pose while the playhead moves.
    #[must_use]
    pub fn keyframes(&self) -> &[(u32, Pose, Ease)] {
        &self.keys
    }

    fn index(&self, frame: u32) -> Result<usize, usize> {
        self.keys.binary_search_by_key(&frame, |k| k.0)
    }

    /// The exact key, if present. This does not wrap or interpolate.
    #[must_use]
    pub fn key(&self, frame: u32) -> Option<(Pose, Ease)> {
        let (_, pose, ease) = self.keys[self.index(frame).ok()?];
        Some((pose, ease))
    }

    /// Sample a fractional frame, wrapping in either direction. A non-finite
    /// input starts at frame one. An empty take returns the neutral pose.
    #[must_use]
    pub fn sample(&self, frame: f64) -> Pose {
        let count = self.keys.len();
        if count == 0 {
            return Pose::default();
        }
        let period = f64::from(self.frames);
        let frame = if frame.is_finite() {
            (frame - 1.).rem_euclid(period) + 1.
        } else {
            1.
        };
        let i = self.keys.partition_point(|k| f64::from(k.0) <= frame);
        let (left, a, ease) = self.keys[if i == 0 { count - 1 } else { i - 1 }];
        if count == 1 || frame == f64::from(left) || ease == Ease::Hold {
            return a;
        }
        let (right, b, _) = self.keys[i % count];
        // Extend the adjacent endpoint by one period only for this sample.
        let start = f64::from(left) - if i == 0 { period } else { 0. };
        let end = f64::from(right) + if i == count { period } else { 0. };
        let t = (frame - start) / (end - start);
        let t = if ease == Ease::Smooth {
            t * t * (3. - 2. * t)
        } else {
            t
        };
        let mut pose = Pose::default();
        for c in Channel::ALL {
            let x = f64::from(a.get(c));
            pose.set(c, (x + (f64::from(b.get(c)) - x) * t) as f32);
        }
        pose
    }

    /// Change the rate and length while retaining all key frame numbers.
    ///
    /// # Errors
    /// The rate must be 1 to 60 fps, the length 1 to 360 frames, and
    /// the final key must still fit.
    pub fn configure(&mut self, fps: u32, frames: u32) -> Result<(), String> {
        if !(1..=Self::MAX_FPS).contains(&fps) || !(1..=Self::MAX_FRAMES).contains(&frames) {
            return Err(tr!("avatar-take-limits"));
        }
        if let Some(&(last, _, _)) = self.keys.last()
            && last > frames
        {
            return Err(tr!("avatar-take-short", frame = last));
        }
        self.fps = fps;
        self.frames = frames;
        Ok(())
    }

    fn check_frame(&self, frame: u32) -> Result<(), String> {
        if !(1..=self.frames).contains(&frame) {
            return Err(tr!("avatar-take-frame", frames = self.frames));
        }
        Ok(())
    }

    /// Insert or update the complete pose and easing at a single frame.
    ///
    /// # Errors
    /// The frame must lie inside this take.
    pub fn put(&mut self, frame: u32, pose: Pose, ease: Ease) -> Result<(), String> {
        self.check_frame(frame)?;
        let key = (frame, pose, ease);
        match self.index(frame) {
            Ok(i) => self.keys[i] = key,
            Err(i) => self.keys.insert(i, key),
        }
        Ok(())
    }

    /// Remove only a key at this exact frame. Returns whether one existed.
    pub fn remove(&mut self, frame: u32) -> bool {
        let Ok(i) = self.index(frame) else {
            return false;
        };
        self.keys.remove(i);
        true
    }

    /// Move one pose and its easing, preserving every other key.
    ///
    /// # Errors
    /// Requires a keyed source and a free destination in this take.
    pub fn shift(&mut self, from: u32, to: u32) -> Result<(), String> {
        self.check_frame(from)?;
        self.check_frame(to)?;
        let i = self
            .index(from)
            .map_err(|_| tr!("avatar-take-missing", frame = from))?;
        if self.index(to).is_ok() {
            return Err(tr!("avatar-take-occupied", frame = to));
        }
        let (_, pose, ease) = self.keys.remove(i);
        self.put(to, pose, ease)
    }

    /// Rebuild the editable pose rows only if every control and segment can
    /// be represented faithfully. Unknown extension data must survive.
    pub(super) fn load(arena: &Arena, picture: EntityId) -> Result<Self, String> {
        let page = arena
            .get_by_id(picture)
            .map_err(|_| tr!("avatar-picture"))?;
        if !picture::is_picture(page) || picture::size(page).is_none() {
            return Err(tr!("avatar-picture"));
        }
        Self::read(page).ok_or_else(|| tr!("avatar-take-damaged"))
    }

    fn read(page: &Entity) -> Option<Self> {
        let mut take = Self::default();
        let metadata = page.property(PROPERTY);
        if let Some(data) = metadata {
            let Value::List(fields) = data else {
                return None;
            };
            let [Value::Int(VERSION), Value::Int(fps), Value::Int(frames)] = fields.as_slice()
            else {
                return None;
            };
            take.configure(u32::try_from(*fps).ok()?, u32::try_from(*frames).ok()?)
                .ok()?;
        }
        let Some(animation) = page.ext::<Animation>() else {
            return page.ext_named(Animation::NAME).is_none().then_some(take);
        };
        let mut axes = Vec::new();
        for (name, curve) in animation.channels() {
            let Some(id) = name.strip_prefix(PREFIX) else {
                continue;
            };
            let keys = curve.keys();
            if keys.is_empty() || keys.len() > take.frames as usize {
                return None;
            }
            axes.push((Channel::named(id)?, keys));
        }
        let Some(&(_, times)) = axes.first() else {
            return Some(take);
        };
        if metadata.is_none()
            || axes.len() != Channel::ALL.len()
            || axes.iter().any(|(_, keys)| keys.len() != times.len())
        {
            return None;
        }
        let rate = Rate::new(take.fps, 1);
        let wrap = times[0].time + Time::from_frames(i64::from(take.frames), rate);
        for (i, key) in times.iter().enumerate() {
            let frame = anim::frame_index(key.time, rate);
            if !(0..i64::from(take.frames)).contains(&frame)
                || Time::from_frames(frame, rate) != key.time
            {
                return None;
            }
            let next = times.get(i + 1).map_or(wrap, |k| k.time);
            let ease = Ease::of(key.interpolation);
            let expected = interpolation(ease, next - key.time);
            let mut pose = Pose::default();
            for &(channel, keys) in &axes {
                let k = keys[i];
                let value = k.value as f32;
                if k.time != key.time
                    || k.interpolation != expected
                    || f64::from(channel.bound(value)) != k.value
                {
                    return None;
                }
                pose.set(channel, value);
            }
            take.keys.push((frame as u32 + 1, pose, ease));
        }
        Some(take)
    }

    fn write(&self, current: Option<&Animation>) -> Animation {
        // Carry over unrelated tracks without copying all the old pose keys.
        let mut animation = Animation::new();
        if let Some(current) = current {
            for (name, curve) in current.channels() {
                if !name.starts_with(PREFIX) {
                    *animation.channel_mut(name) = curve.clone();
                }
            }
        }
        if self.is_empty() {
            return animation;
        }
        let rate = Rate::new(self.fps, 1);
        let time = |f: u32| Time::from_frames(i64::from(f) - 1, rate);
        let duration = Time::from_frames(i64::from(self.frames), rate);
        let mut curves = Channel::ALL.map(|_| sue_model::Curve::new());
        for (i, &(frame, pose, ease)) in self.keys.iter().enumerate() {
            let at = time(frame);
            let next = self
                .keys
                .get(i + 1)
                .map_or_else(|| time(self.keys[0].0) + duration, |k| time(k.0));
            let interpolation = interpolation(ease, next - at);
            for (channel, curve) in Channel::ALL.into_iter().zip(&mut curves) {
                curve.insert(Key {
                    time: at,
                    value: f64::from(pose.get(channel)),
                    interpolation,
                });
            }
        }
        for (channel, curve) in Channel::ALL.into_iter().zip(curves) {
            let name = format!("{PREFIX}{}", channel.id());
            *animation.channel_mut(&name) = curve;
        }
        animation
    }

    /// Return an atomic timing and curve edit, leaving other animation intact.
    pub(super) fn edit(
        &self,
        arena: &Arena,
        picture: EntityId,
    ) -> Result<Option<doc::Edit>, String> {
        let old = Self::load(arena, picture)?;
        let page = arena
            .get_by_id(picture)
            .map_err(|_| tr!("avatar-picture"))?;
        if picture::is_locked(page) {
            return Err(tr!("avatar-take-locked"));
        }
        if *self == old {
            return Ok(None);
        }
        let mut edit = doc::Edit::new(tr!("avatar-take-undo"));
        let metadata = (*self != Self::default()).then(|| {
            Value::List(vec![
                Value::Int(VERSION),
                Value::Int(i64::from(self.fps)),
                Value::Int(i64::from(self.frames)),
            ])
        });
        if page.property(PROPERTY) != metadata.as_ref() {
            edit = edit.then(match metadata {
                Some(data) => SetProperty::new(picture, PROPERTY, data),
                None => SetProperty::remove(picture, PROPERTY),
            });
        }
        if !self.is_empty() || !old.is_empty() {
            let current = page.ext::<Animation>();
            let next = self.write(current);
            if current != Some(&next) {
                edit = edit.then(if next.channels().next().is_none() {
                    SetExtension::remove(picture, Animation::NAME)
                } else {
                    SetExtension::set(picture, next)
                });
            }
        }
        Ok((!edit.is_empty()).then_some(edit))
    }
}

// Horizontal tangents and evenly spaced time handles give exactly
// smoothstep, with no overshoot outside the control's permitted range.
fn interpolation(ease: Ease, span: Time) -> Interpolation {
    if ease != Ease::Smooth {
        return ease.interpolation();
    }
    let third = span.seconds() / 3.;
    Interpolation::Bezier {
        out: [third, 0.],
        incoming: [-third, 0.],
    }
}
