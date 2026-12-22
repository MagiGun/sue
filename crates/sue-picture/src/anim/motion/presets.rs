//! Reusable layer and camera motion. Presets contain local frame numbers,
//! sparse curve segments and their original dimensions. No drawing, layer
//! identifier or timeline link leaves the source picture.

use super::*;
use crate::anim::editing::{self, Selection};
use crate::anim::{self, setup};
use crate::camera;
use graph::{Channel, Tracks};
use range::{add, fragment, preserve_shape};
use std::collections::{BTreeMap, BTreeSet};
use sue_model::{SequenceEdit, picture};

mod file;
pub use file::{FILE_LIMIT, LIBRARY_LIMIT, decode, encode, library_bytes, read_library};

/// The destination row and its pose at the start of a prospective edit.
/// The original revisions guard a dialog left open through a file change.
#[derive(Clone, Debug)]
pub struct Destination {
    picture: EntityId,
    index: usize,
    layer: EntityId,
    revisions: [u64; 2],
    base: [f64; 7],
    at: u32,
    length: u32,
    size: [u32; 2],
    rate: Rate,
    camera: bool,
    locked: bool,
    dormant: bool,
}

fn names(camera: bool) -> [&'static str; 7] {
    if camera { camera::VALUES } else { VALUES }
}

fn when(frame: u32, rate: Rate) -> Time {
    Time::from_frames(i64::from(frame), rate)
}

/// Frame starts are rounded to a flick. On rates such as 13 fps that
/// can land just before the mathematical boundary used by Time::frame.
fn frame_at(time: Time, rate: Rate) -> u32 {
    let frame = time.frame(rate).clamp(0, i64::from(u32::MAX - 1)) as u32;
    if when(frame + 1, rate) == time {
        frame + 1
    } else {
        frame
    }
}

fn layer_pose(entity: &Entity, time: Time, size: [u32; 2]) -> [f64; 7] {
    let mut values = [
        0.0,
        0.0,
        1.0,
        0.0,
        f64::from(size[0]) / 2.0,
        f64::from(size[1]) / 2.0,
        f64::from(picture::LayerStyle::of(entity).opacity),
    ];
    if let Some(animation) = entity.ext::<Animation>() {
        for (value, name) in values.iter_mut().zip(VALUES) {
            if let Some(sample) = animation.channel(name).and_then(|curve| curve.sample(time)) {
                *value = sample;
            }
        }
    }
    values
}

impl Destination {
    /// A layer track, animation folder or camera row. Locked rows remain
    /// readable, so their motion can still be saved to the library.
    pub fn new(arena: &Arena, picture: EntityId, index: usize, at: u32) -> Result<Self, String> {
        let invalid = || tr!("motion-select-one");
        let sequence = anim::timeline(arena, picture).ok_or_else(invalid)?;
        let track = sequence.tracks.get(index).ok_or_else(invalid)?;
        let layer = match track.kind.as_str() {
            setup::CAMERA | anim::CELS => anim::track_folder(track),
            setup::LAYER => setup::track_layer(track),
            _ => None,
        }
        .ok_or_else(invalid)?;
        let page = arena.get_by_id(picture).map_err(|_| invalid())?;
        let size = picture::size(page)
            .filter(|size| !size.contains(&0))
            .ok_or_else(invalid)?;
        let entity = arena.get_by_id(layer).map_err(|_| invalid())?;
        let length = anim::length(arena, picture);
        let rate = sequence.rate;
        let camera = track.kind == setup::CAMERA;
        if at >= length || camera != camera::is_camera(arena, layer) {
            return Err(invalid());
        }
        let base = if camera {
            camera::values(arena, layer, Some(when(at, rate)), size)
        } else {
            layer_pose(entity, when(at, rate), size)
        };
        Ok(Self {
            picture,
            layer,
            index,
            revisions: [page.revision(), entity.revision()],
            size,
            at,
            length,
            rate,
            camera,
            base,
            locked: !editing::range::editable(arena, track),
            dormant: !camera
                && !keyframes_on(entity)
                && entity.ext::<Animation>().is_some_and(|animation| {
                    VALUES.iter().any(|name| {
                        animation
                            .channel(name)
                            .is_some_and(|curve| !curve.keys().is_empty())
                    })
                }),
        })
    }

    /// The layer, animation folder or camera being edited.
    #[must_use]
    pub fn layer(&self) -> EntityId {
        self.layer
    }

    /// Whether this row holds a 2D camera.
    #[must_use]
    pub fn camera(&self) -> bool {
        self.camera
    }

    /// A locked track, layer or one of its folders.
    #[must_use]
    pub fn locked(&self) -> bool {
        self.locked
    }

    /// Applying would re-enable existing keys on this layer.
    #[must_use]
    pub fn dormant(&self) -> bool {
        self.dormant
    }

    /// The first frame to replace, counting from zero.
    #[must_use]
    pub fn start(&self) -> u32 {
        self.at
    }

    /// Original timeline length.
    #[must_use]
    pub fn length(&self) -> u32 {
        self.length
    }

    /// Canvas dimensions of the destination.
    #[must_use]
    pub fn size(&self) -> [u32; 2] {
        self.size
    }

    /// Replace only the channels included in a projected motion. The
    /// hold before it and any animation following it survive the splice.
    pub fn apply(&self, arena: &Arena, motion: &Motion) -> Result<Edit, String> {
        let now = Self::new(arena, self.picture, self.index, self.at)?;
        if self.layer != now.layer
            || self.revisions != now.revisions
            || self.length != now.length
            || motion.camera != now.camera
            || motion.rate != now.rate
            || motion.size != now.size
        {
            return Err(tr!("motion-target-changed"));
        }
        if now.locked {
            return Err(tr!("timeline-locked-rows"));
        }
        let end = self.at.saturating_add(motion.frames);
        if end > 100_000 {
            return Err(tr!("timeline-too-long"));
        }
        let mut tracks = Tracks::new(arena, self.layer);
        for (i, name) in names(self.camera).into_iter().enumerate() {
            let points = &motion.channels[i];
            if points.is_empty() {
                continue;
            }
            tracks.update(name, |data| {
                *data = splice(data, points, self.at, end, self.rate, self.base[i]);
                true
            });
        }
        let label = tr!("motion-apply");
        let mut edit = tracks.finish(arena, self.layer, label.clone());
        if !self.camera && !arena.get_by_id(self.layer).is_ok_and(keyframes_on) {
            edit = edit.then(SetProperty::new(self.layer, KEYFRAMES, true));
        }
        if end > self.length {
            let sequence =
                anim::timeline(arena, self.picture).ok_or_else(|| tr!("motion-target-changed"))?;
            if sequence.tracks[self.index].kind != anim::CELS {
                let mut grown = sequence.clone();
                editing::range::extend(
                    &mut grown.tracks[self.index],
                    self.length,
                    end - self.length,
                    self.rate,
                );
                if let Some(change) = SequenceEdit::between(self.picture, label, sequence, &grown) {
                    edit = edit.then(change);
                }
            }
            edit = edit.then(SetProperty::new(self.picture, anim::LENGTH, i64::from(end)));
        }
        Ok(edit)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Point {
    frame: u32,
    value: f64,
    interpolation: Interpolation,
    manual: bool,
}

impl Point {
    fn key(self, at: u32, rate: Rate) -> Key {
        Key {
            time: when(at + self.frame, rate),
            value: self.value,
            interpolation: self.interpolation,
        }
    }
}

/// The saved curves of one layer, folder or camera. Every nonempty
/// channel starts at frame zero and reaches the final frame.
#[derive(Clone, Debug, PartialEq)]
pub struct Motion {
    camera: bool,
    size: [u32; 2],
    rate: Rate,
    frames: u32,
    channels: [Vec<Point>; 7],
}

/// How to map a preset to its new row and frame rate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Placement {
    /// Total number of frames including both endpoints.
    pub frames: u32,
    /// Start at the row's existing pose, preserving the recorded change.
    pub relative: bool,
    /// Scale positions and pivots to the new canvas, separately per axis.
    pub resize: bool,
}

impl Motion {
    /// Capture the selected interval, or the full run of visible keys
    /// when only one frame is selected. Clip partial tweens exactly.
    pub fn capture(
        arena: &Arena,
        picture: EntityId,
        selection: &Selection,
    ) -> Result<Self, String> {
        let [index] = selection.tracks.as_slice() else {
            return Err(tr!("motion-select-one"));
        };
        let source = Destination::new(arena, picture, *index, selection.start)?;
        let empty = || tr!("motion-no-keys");
        let entity = arena.get_by_id(source.layer).map_err(|_| empty())?;
        let animation = entity.ext::<Animation>().ok_or_else(empty)?;
        let names = names(source.camera);
        let rate = source.rate;
        if selection.span() == 0 || selection.end > source.length {
            return Err(tr!("motion-select-one"));
        }
        let (first, last) = if selection.span() > 1 {
            (selection.start, selection.end - 1)
        } else {
            let mut first = source.length;
            let mut last = 0;
            for curve in names.iter().filter_map(|name| animation.channel(name)) {
                if let (Some(a), Some(b)) = (curve.keys().first(), curve.keys().last()) {
                    first = first.min(frame_at(a.time, rate));
                    last = last.max(frame_at(b.time, rate).min(source.length - 1));
                }
            }
            (first, last)
        };
        if first > last || last >= 100_000 {
            return Err(empty());
        }
        let from = when(first, rate);
        let to = when(last, rate);
        let mut motion = Self {
            camera: source.camera,
            size: source.size,
            rate,
            frames: last - first + 1,
            channels: Default::default(),
        };
        for (index, name) in names.into_iter().enumerate() {
            let Some(curve) = animation.channel(name) else {
                continue;
            };
            let keys = curve.keys();
            if keys.first().is_none_or(|key| key.time > to)
                || keys.last().is_none_or(|key| key.time < from)
            {
                continue;
            }
            // A clipped tween needs at most one neighbouring key on
            // either side. Leave the rest of a long take untouched.
            let a = keys
                .partition_point(|key| key.time < from)
                .saturating_sub(1);
            let b = keys.partition_point(|key| key.time <= to);
            let keys = &keys[a..(b + 1).min(keys.len())];
            let mut data = Channel::default();
            for &key in keys {
                add(&mut data, key, graph::manual(entity, name, key.time));
            }
            let times = std::iter::once(from)
                .chain(
                    keys.iter()
                        .map(|key| key.time)
                        .filter(|&time| from < time && time < to),
                )
                .chain((to > from).then_some(to));
            for time in times {
                let (key, manual) = fragment(&data, time, to);
                motion.channels[index].push(Point {
                    frame: frame_at(time, rate).saturating_sub(first),
                    value: key.value,
                    interpolation: key.interpolation,
                    manual,
                });
            }
        }
        if motion.channels.iter().all(Vec::is_empty) {
            return Err(empty());
        }
        motion.validate()?;
        Ok(motion)
    }

    /// True for camera motion. Camera angles are in radians, layers use
    /// degrees. The two target kinds cannot be silently interchanged.
    #[must_use]
    pub fn camera(&self) -> bool {
        self.camera
    }

    /// Original or projected page dimensions.
    #[must_use]
    pub fn size(&self) -> [u32; 2] {
        self.size
    }

    /// Original or projected frame count, including both endpoints.
    #[must_use]
    pub fn frames(&self) -> u32 {
        self.frames
    }

    /// Original or projected frame rate.
    #[must_use]
    pub fn rate(&self) -> Rate {
        self.rate
    }

    /// Channels present, in the order used by the timeline.
    pub fn active(&self) -> impl Iterator<Item = usize> + '_ {
        self.channels
            .iter()
            .enumerate()
            .filter_map(|(i, points)| (!points.is_empty()).then_some(i))
    }

    /// A curve for the preview, in native units from time zero.
    #[must_use]
    pub fn curve(&self, index: usize) -> Option<Curve> {
        let points = self
            .channels
            .get(index)
            .filter(|points| !points.is_empty())?;
        let mut curve = Curve::new();
        for point in points {
            curve.insert(point.key(0, self.rate));
        }
        Some(curve)
    }

    /// Number of destination frames for the same time from start to end.
    #[must_use]
    pub fn same_duration(&self, target: &Destination) -> u32 {
        (f64::from(self.frames - 1) * target.rate.as_f64() / self.rate.as_f64())
            .round()
            .min(100_000.0) as u32
            + 1
    }

    /// Map every distinct keyed pose together. Compression may move a
    /// rounded key by a frame to keep two neighbouring poses distinct.
    fn retime(&self, frames: u32) -> Result<BTreeMap<u32, u32>, String> {
        let times: BTreeSet<_> = self.channels.iter().flatten().map(|p| p.frame).collect();
        let count = times.len() as u32;
        if frames < count {
            return Err(tr!("motion-too-short", count = count));
        }
        let mut next = 0;
        let mut result = BTreeMap::new();
        for (i, frame) in times.into_iter().enumerate() {
            let desired = (f64::from(frame) * f64::from(frames - 1)
                / f64::from((self.frames - 1).max(1)))
            .round() as u32;
            let time = desired.clamp(next, frames - count + i as u32);
            result.insert(frame, time);
            next = time + 1;
        }
        Ok(result)
    }

    /// Build the actual curves used by both the preview and the edit.
    pub fn project(&self, target: &Destination, placement: Placement) -> Result<Self, String> {
        if target.camera != self.camera {
            return Err(tr!("motion-wrong-kind"));
        }
        if placement.frames == 0 || target.at.saturating_add(placement.frames) > 100_000 {
            return Err(tr!("timeline-too-long"));
        }
        let times = self.retime(placement.frames)?;
        let mut result = Self {
            camera: self.camera,
            size: target.size,
            rate: target.rate,
            frames: placement.frames,
            channels: Default::default(),
        };
        for channel in self.active() {
            let source = &self.channels[channel];
            let points = &mut result.channels[channel];
            let first = source[0].value;
            let current = target.base[channel];
            // Only positions and pivot coordinates are lengths. Scale is
            // multiplicative and rotations remain in their native units.
            let factor = match channel {
                0 | 1 | 4 | 5 if placement.resize => {
                    let axis = channel % 2;
                    f64::from(target.size[axis]) / f64::from(self.size[axis])
                }
                2 if placement.relative => current / first.max(0.000_001),
                _ => 1.0,
            };
            for (index, original) in source.iter().enumerate() {
                let mut point = *original;
                point.frame = times[&original.frame];
                point.value = if placement.relative {
                    current + (point.value - first) * factor
                } else {
                    point.value * factor
                };
                match channel {
                    2 => point.value = point.value.max(if self.camera { 0.01 } else { 0.001 }),
                    6 => point.value = point.value.clamp(0.0, 1.0),
                    _ => {}
                }
                if let Interpolation::Bezier { out, incoming } = &mut point.interpolation {
                    let right = source[index + 1].frame;
                    let old = when(right - original.frame, self.rate).seconds();
                    let new = when(times[&right] - point.frame, target.rate).seconds();
                    for arm in [out, incoming] {
                        arm[0] *= new / old;
                        arm[1] *= factor;
                    }
                }
                points.push(point);
            }
            if points.len() == 1 && placement.frames > 1 {
                points.push(Point {
                    frame: placement.frames - 1,
                    ..points[0]
                });
            }
        }
        result.validate()?;
        Ok(result)
    }
}

fn splice(data: &Channel, points: &[Point], at: u32, end: u32, rate: Rate, base: f64) -> Channel {
    let mut result = Channel::default();
    let keys = data.curve.keys();
    if at > 0 {
        let before = when(at - 1, rate);
        for key in keys.iter().take_while(|key| key.time < before) {
            let (key, manual) = fragment(data, key.time, before);
            add(&mut result, key, manual);
        }
        let value = data.curve.sample(before).unwrap_or(base);
        add(
            &mut result,
            Key {
                time: before,
                value,
                interpolation: Interpolation::Constant,
            },
            false,
        );
    }
    for &point in points {
        add(&mut result, point.key(at, rate), point.manual);
    }
    let after = when(end, rate);
    if let Some(last) = keys.last().filter(|key| key.time >= after) {
        let (key, manual) = fragment(data, after, last.time);
        add(&mut result, key, manual);
        for &key in keys.iter().filter(|key| key.time >= after) {
            add(&mut result, key, data.manual.contains(&key.time));
        }
    }
    preserve_shape(&mut result);
    result
}

#[cfg(test)]
mod tests;
