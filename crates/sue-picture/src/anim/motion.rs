//! Layer keyframes, as Clip Studio Paint's "Enable keyframes on this
//! layer": a layer, folder or animation folder moves, turns, scales and
//! fades along the timeline. The keys are the shared [`Animation`] on the
//! layer (the camera folder's use the same), one curve a value
//! ([`POSITION_X`] to [`OPACITY`]), each key with its own [`Ease`].
//! A 3D layer can also animate its [camera](camera_at) and [lighting](light)
//! independently on the same track.
//! A World Space source can animate its [placement](placement_at).
//!
//! The keys count only while the layer's [`KEYFRAMES`] flag is on, so
//! turning keyframes off keeps them for later, as Clip Studio Paint does.

use sue_core::txn::{SetExtension, SetProperty};
use sue_core::{Arena, Entity, EntityId, Rate, Time, Value};
use sue_model::{Animation, Curve, Interpolation, Key};

use super::Edit;

pub mod batch;
mod camera3d;
pub use camera3d::{camera_at, key_camera};
pub(super) mod cel;
pub mod figure;
pub mod fx;
pub mod graph;
pub mod light;
pub mod limb;
pub mod pins;
mod placement;
pub use placement::{
    PLACEMENT_VALUES, key_placement, key_placement_value, move_placement_keys, placement_at,
    placement_keyed,
};
pub mod presets;
pub(super) mod range;
mod retime;
pub mod transform;
pub(crate) mod world_light;
pub(super) use retime::{retime_layer, retime_visual_clips};

/// Keyframes count on this layer (`Bool`): Enable keyframes on this
/// layer.
pub const KEYFRAMES: &str = "anim.keyframes";
/// How far the layer is moved across, in picture pixels.
pub const POSITION_X: &str = "layer.position.x";
/// How far the layer is moved down, in picture pixels.
pub const POSITION_Y: &str = "layer.position.y";
/// How much the layer is scaled (1 as it is).
pub const SCALE: &str = "layer.scale";
/// How far the layer is turned, in degrees, clockwise.
pub const ROTATION: &str = "layer.rotation";
/// The centre the layer turns and scales about, across (picture pixels).
pub const CENTER_X: &str = "layer.center.x";
/// The centre the layer turns and scales about, down (picture pixels).
pub const CENTER_Y: &str = "layer.center.y";
/// The layer's opacity, 0 to 1.
pub const OPACITY: &str = "layer.opacity";

/// The 2D values a layer keyframe can hold, in the order the timeline
/// shows them (Position, Scale ratio, Rotate, Center of rotation,
/// Opacity).
pub const VALUES: [&str; 7] = [
    POSITION_X, POSITION_Y, SCALE, ROTATION, CENTER_X, CENTER_Y, OPACITY,
];

/// How a key moves on to the next one: Clip Studio Paint's three kinds of
/// keyframe.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Ease {
    /// Holds its value until the next key.
    Hold,
    /// A straight line to the next key.
    Linear,
    /// A smooth curve through the keys around it.
    Smooth,
}

impl Ease {
    /// The three, in the order Clip Studio Paint lists them.
    pub const ALL: [Self; 3] = [Self::Smooth, Self::Linear, Self::Hold];

    /// The stable name (saved with presets and shortcuts).
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Hold => "hold",
            Self::Linear => "linear",
            Self::Smooth => "smooth",
        }
    }

    /// The kind named `name`.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|ease| ease.name() == name)
    }

    /// The kind of `interpolation`: a Bezier is Smooth.
    #[must_use]
    pub const fn of(interpolation: Interpolation) -> Self {
        match interpolation {
            Interpolation::Constant => Self::Hold,
            Interpolation::Linear => Self::Linear,
            Interpolation::Bezier { .. } => Self::Smooth,
        }
    }

    /// The interpolation it starts as (Smooth's handles are set by
    /// [`smoothed`] once the keys around are known).
    #[must_use]
    pub const fn interpolation(self) -> Interpolation {
        match self {
            Self::Hold => Interpolation::Constant,
            Self::Linear => Interpolation::Linear,
            Self::Smooth => Interpolation::Bezier {
                out: [0.0; 2],
                incoming: [0.0; 2],
            },
        }
    }
}

/// `curve` with the handles of every Smooth key set from the keys around
/// it: each key's slope is the one from the key before to the key after
/// (flat at the first and the last), and a handle reaches a third of the
/// way to the next key. Two keys ease in and out; more pass smoothly
/// through. Called after every change, so the handles never go stale.
#[must_use]
pub fn smoothed(curve: &Curve) -> Curve {
    let keys = curve.keys();
    let slope = |index: usize| -> f64 {
        if index == 0 || index + 1 >= keys.len() {
            return 0.0;
        }
        let (before, after) = (keys[index - 1], keys[index + 1]);
        let span = (after.time - before.time).seconds();
        if span <= 0.0 {
            0.0
        } else {
            (after.value - before.value) / span
        }
    };
    let mut out = Curve::new();
    for (index, key) in keys.iter().enumerate() {
        let mut key = *key;
        if let (Interpolation::Bezier { .. }, Some(next)) = (key.interpolation, keys.get(index + 1))
        {
            let third = (next.time - key.time).seconds() / 3.0;
            key.interpolation = Interpolation::Bezier {
                out: [third, slope(index) * third],
                incoming: [-third, -slope(index + 1) * third],
            };
        }
        out.insert(key);
    }
    out
}

/// `true` if keyframes count on `entity`.
#[must_use]
pub fn keyframes_on(entity: &Entity) -> bool {
    entity.property(KEYFRAMES).and_then(Value::as_bool) == Some(true)
}

/// Enabling one channel would also resume these saved keys on the layer.
#[must_use]
pub fn keyframes_paused(entity: &Entity) -> bool {
    !keyframes_on(entity)
        && entity
            .ext::<Animation>()
            .is_some_and(|a| a.channels().any(|(_, curve)| !curve.keys().is_empty()))
}

/// The edit that turns keyframes on `layer` on or off (the keys stay).
#[must_use]
pub fn enable_keyframes(layer: EntityId, on: bool) -> Edit {
    Edit::new(tr!("enable-keyframes-on-this-layer")).then(SetProperty::new(layer, KEYFRAMES, on))
}

/// How a layer stands at a frame: where its keyframes put it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    /// Moved across and down (picture pixels).
    pub position: [f32; 2],
    /// Scaled (1 as it is).
    pub scale: f32,
    /// Turned, in degrees clockwise.
    pub rotation: f32,
    /// The point it turns and scales about (picture pixels).
    pub center: [f32; 2],
    /// Its opacity, when a key sets it.
    pub opacity: Option<f32>,
}

impl Pose {
    /// Where a layer stands with no keys: as it is, turning about the
    /// middle of a `size` canvas.
    #[must_use]
    pub fn still(size: [u32; 2]) -> Self {
        Self {
            position: [0.0; 2],
            scale: 1.0,
            rotation: 0.0,
            center: [size[0] as f32 / 2.0, size[1] as f32 / 2.0],
            opacity: None,
        }
    }

    /// `true` if it does not move the layer.
    #[must_use]
    pub fn is_still(&self) -> bool {
        self.position == [0.0; 2] && (self.scale - 1.0).abs() < 1e-6 && self.rotation.abs() < 1e-6
    }

    /// What each canvas point sees on the layer standing so, as an affine
    /// map (see [`crate::composite::compose`]): the layer is scaled and
    /// turned about its centre, then moved.
    #[must_use]
    pub fn map(&self) -> [f32; 6] {
        let s = self.scale.max(0.001);
        let (sin, cos) = self.rotation.to_radians().sin_cos();
        // The inverse of: turn and scale about the centre, then move.
        let (a, b, c, d) = (cos / s, sin / s, -sin / s, cos / s);
        let [cx, cy] = self.center;
        let (px, py) = (cx + self.position[0], cy + self.position[1]);
        [a, b, c, d, cx - (a * px + b * py), cy - (c * px + d * py)]
    }
}

/// Where `layer` stands at `time` by its keyframes on a `size` canvas;
/// `None` when it has none that count.
#[must_use]
pub fn pose(arena: &Arena, layer: EntityId, time: Time, size: [u32; 2]) -> Option<Pose> {
    let entity = arena.get_by_id(layer).ok()?;
    if !keyframes_on(entity) {
        return None;
    }
    pose_on(
        entity,
        super::cadence::movement_time(arena, layer, time),
        time,
        size,
    )
}

fn pose_of(entity: &Entity, time: Time, size: [u32; 2]) -> Option<Pose> {
    if !keyframes_on(entity) {
        return None;
    }
    pose_on(entity, time, time, size)
}

// Caller has checked that keyframes are enabled. The compositing loop
// can then skip the folder lookup entirely for unanimated layers.
fn pose_on(entity: &Entity, time: Time, master: Time, size: [u32; 2]) -> Option<Pose> {
    let animation = entity.ext::<Animation>()?;
    Some(sampled_pose(
        |name| animation.channel(name),
        time,
        master,
        size,
    ))
}

fn sampled_pose<'a>(
    curve: impl Fn(&str) -> Option<&'a Curve>,
    time: Time,
    master: Time,
    size: [u32; 2],
) -> Pose {
    let value = |channel: &str| {
        curve(channel)
            .and_then(|curve| curve.sample(if channel == OPACITY { master } else { time }))
            .map(|value| value as f32)
    };
    let still = Pose::still(size);
    Pose {
        position: [
            value(POSITION_X).unwrap_or(0.0),
            value(POSITION_Y).unwrap_or(0.0),
        ],
        scale: value(SCALE).unwrap_or(1.0),
        rotation: value(ROTATION).unwrap_or(0.0),
        center: [
            value(CENTER_X).unwrap_or(still.center[0]),
            value(CENTER_Y).unwrap_or(still.center[1]),
        ],
        opacity: value(OPACITY).map(|opacity| opacity.clamp(0.0, 1.0)),
    }
}

/// What keyframes do to the layers at a frame: each moved layer with the
/// map it is seen through, and each faded one with its opacity.
pub type Poses = (Vec<(EntityId, [f32; 6])>, Vec<(EntityId, f32)>);

/// The layers of `picture` that keyframes move or fade at `time`: the
/// maps and opacities a frame view shows them with.
#[must_use]
pub fn poses(arena: &Arena, picture: EntityId, time: Time, size: [u32; 2]) -> Poses {
    collect_poses(
        arena,
        super::index::layers(arena, picture),
        time,
        size,
        None,
        super::timeline(arena, picture)
            .and_then(|seq| {
                u32::try_from(super::frame_index(time, seq.rate))
                    .ok()
                    .map(|f| super::cadence::movement::Samples::new(arena, seq, f))
            })
            .unwrap_or_default(),
    )
}

pub(super) fn collect_poses<'a>(
    arena: &Arena,
    layers: impl IntoIterator<Item = super::index::Layer<'a>>,
    time: Time,
    size: [u32; 2],
    mut frame: Option<&mut crate::composite::FrameView>,
    actors: super::cadence::movement::Samples,
) -> Poses {
    let mut moves = Vec::new();
    let mut opacities = Vec::new();
    let mut chains = Vec::new();
    for info in layers {
        if !keyframes_on(info.entity) {
            continue;
        }
        let local = actors.at(arena, info.id, time);
        let Some(pose) = pose_on(info.entity, local, time, size) else {
            continue;
        };
        if let Some(chain) = limb::sample(arena, info.id, info.entity, local, size) {
            chains.push(chain);
        }
        if let Some(frame) = frame.as_mut() {
            // Hidden actors may still be visible through a World camera.
            if let Some(sample) = figure::sample(arena, info.id, local) {
                frame.figures.push((info.id, sample));
            }
            // Both the lens and lighting follow the project, even on a held actor.
            if let Some(view) = light::animated_view(arena, info.id, time) {
                frame.views_3d.push((info.id, view));
            }
            if let Some(sun) = world_light::sample(info.entity, time) {
                frame.world_lights.push((info.id, sun));
            }
            // Hiding a drawing does not stop its children's 3D motion.
            if (!frame.hidden.contains(&info.id)
                || !crate::three::world::children(arena, info.id).is_empty())
                && let Some(at) = placement::sample(arena, info.id, local)
            {
                frame.world_placements.push((info.id, at));
            }
            if let Some(bend) = pins::sample(arena, info.id, local) {
                frame.pins.push((info.id, bend));
            }
        }
        if !pose.is_still() {
            moves.push((info.id, pose.map()));
        }
        if let Some(opacity) = pose.opacity {
            opacities.push((info.id, opacity));
        }
    }
    // Apply the solved chain after all local motion, regardless of layer order.
    for chain in chains {
        chain.apply(&mut moves);
    }
    (moves, opacities)
}

/// The animation of `layer` (empty when it has none).
fn animation_of(arena: &Arena, layer: EntityId) -> Animation {
    arena
        .get_by_id(layer)
        .ok()
        .and_then(|entity| entity.ext::<Animation>())
        .cloned()
        .unwrap_or_default()
}

/// The edit that keys `values` (channel and value) of `layer` at `time`
/// with `ease`, replacing keys there. Keys turn keyframes on, as adding a
/// keyframe does in Clip Studio Paint.
#[must_use]
pub fn key(arena: &Arena, layer: EntityId, time: Time, values: &[(&str, f64)], ease: Ease) -> Edit {
    let mut edit = put_keys(arena, layer, time, values, |_| ease, tr!("add-keyframe"));
    if !arena.get_by_id(layer).is_ok_and(keyframes_on) {
        edit = edit.then(SetProperty::new(layer, KEYFRAMES, true));
    }
    edit
}

pub(crate) fn put_keys(
    arena: &Arena,
    layer: EntityId,
    time: Time,
    values: &[(&str, f64)],
    ease: impl Fn(&Curve) -> Ease,
    label: String,
) -> Edit {
    let mut tracks = graph::Tracks::new(arena, layer);
    write_values(&mut tracks, time, values, ease);
    tracks.finish(arena, layer, label)
}

fn write_values(
    tracks: &mut graph::Tracks,
    time: Time,
    values: &[(&str, f64)],
    ease: impl Fn(&Curve) -> Ease,
) {
    for &(channel, value) in values {
        tracks.update(channel, |data| {
            let interpolation = ease(&data.curve);
            data.put(time, value, interpolation);
            true
        });
    }
}

/// Add Keyframe on a World Space member records its visible placement.
/// Other layers key the visible pose on its movement tick. Camera and
/// opacity keys always follow the actual playhead. Graph edits use [key].
#[must_use]
pub fn key_pose(arena: &Arena, layer: EntityId, time: Time, pose: &Pose, ease: Ease) -> Edit {
    let layer = crate::three::world::member(arena, layer);
    let label = tr!("add-keyframe");
    let Ok(entity) = arena.get_by_id(layer) else {
        return Edit::new(label);
    };
    if sue_model::picture::is_locked(entity) {
        return Edit::new(label);
    }
    let mut tracks = graph::Tracks::new(arena, layer);
    let master = time;
    let time = super::cadence::movement_time(arena, layer, master);
    if crate::figure::of_layer(arena, layer).is_some()
        && figure::current(arena, layer, time)
            .and_then(|actor| figure::write_pose(&mut tracks, arena, layer, time, &actor, ease))
            .is_none()
    {
        return Edit::new(label);
    }
    if let Some(camera) = crate::three::world::direct_owner(arena, layer) {
        let at =
            placement_at(arena, layer, time).unwrap_or_else(|| crate::three::Placement::of(entity));
        if crate::three::world::place(arena, camera, layer, &at).is_err() {
            return Edit::new(label);
        }
        placement::write(&mut tracks, entity, time, &at.values(), ease);
    } else {
        let mut displayed = *pose;
        displayed.opacity = None;
        write_values(&mut tracks, time, &transform_values(&displayed), |_| ease);
        let mut values = Vec::new();
        if let Some(alpha) = pose.opacity {
            values.push((OPACITY, f64::from(alpha)));
        }
        if let Some(camera) = camera3d::current_values(arena, layer, master) {
            let flight = crate::three::world::is_world(arena, layer);
            values.extend(
                camera
                    .into_iter()
                    .filter(|(name, _)| flight || *name != crate::three::TRAVEL),
            );
        }
        write_values(&mut tracks, master, &values, |_| ease);
    }
    let mut edit = tracks.finish(arena, layer, label);
    if !keyframes_on(entity) {
        edit = edit.then(SetProperty::new(layer, KEYFRAMES, true));
    }
    edit
}

/// A drag of the 2D handles must not insert keys in a 3D camera's path.
#[must_use]
pub fn key_transform(arena: &Arena, layer: EntityId, time: Time, pose: &Pose, ease: Ease) -> Edit {
    key(arena, layer, time, &transform_values(pose), ease)
}

/// During a hold the canvas shows an earlier transform. Edit that key
/// without stamping the current frame's opacity onto the held exposure.
#[must_use]
pub fn key_displayed_transform(
    arena: &Arena,
    layer: EntityId,
    master: Time,
    pose: &Pose,
    ease: Ease,
) -> Edit {
    let time = super::cadence::movement_time(arena, layer, master);
    let mut displayed = *pose;
    if time != master {
        displayed.opacity = None;
    }
    key_transform(arena, layer, time, &displayed, ease)
}

fn transform_values(pose: &Pose) -> Vec<(&'static str, f64)> {
    let mut values = vec![
        (POSITION_X, f64::from(pose.position[0])),
        (POSITION_Y, f64::from(pose.position[1])),
        (SCALE, f64::from(pose.scale)),
        (ROTATION, f64::from(pose.rotation)),
        (CENTER_X, f64::from(pose.center[0])),
        (CENTER_Y, f64::from(pose.center[1])),
    ];
    if let Some(opacity) = pose.opacity {
        values.push((OPACITY, f64::from(opacity)));
    }
    values
}

/// The times `layer` has keyframes at, on any value.
#[must_use]
pub fn key_times(arena: &Arena, layer: EntityId) -> Vec<Time> {
    let Some(anim) = arena
        .get_by_id(layer)
        .ok()
        .and_then(|e| e.ext::<Animation>())
    else {
        return Vec::new();
    };
    let mut out: Vec<Time> = anim
        .channels()
        .flat_map(|(_, curve)| curve.keys().iter().map(|key| key.time))
        .collect();
    out.sort();
    out.dedup();
    out
}

/// The edit that takes `layer`'s keys at `time` away (every value, or
/// only `channel`); `None` when there are none.
#[must_use]
pub fn delete_key(
    arena: &Arena,
    layer: EntityId,
    time: Time,
    channel: Option<&str>,
) -> Option<Edit> {
    delete_where(arena, layer, &[time], tr!("delete-keyframe"), |name| {
        channel.is_none_or(|only| only == name)
    })
}

pub(crate) fn delete_where(
    arena: &Arena,
    layer: EntityId,
    times: &[Time],
    label: String,
    matches: impl Fn(&str) -> bool,
) -> Option<Edit> {
    let mut tracks = graph::Tracks::new(arena, layer);
    let mut any = false;
    for name in tracks.names().into_iter().filter(|name| matches(name)) {
        any |= tracks.update(&name, |data| {
            let removed = |&&time: &&Time| data.curve.remove(time).is_some();
            times.iter().filter(removed).count() > 0
        });
    }
    any.then(|| tracks.finish(arena, layer, label))
}

/// The edit that moves `layer`'s keys at `from` (every value) to `to`, a
/// key already there giving way, as a keyframe's mark dragged along its
/// track; `None` when there is none at `from` or it would not move.
#[must_use]
pub fn move_key(arena: &Arena, layer: EntityId, from: Time, to: Time) -> Option<Edit> {
    drag_keys(arena, layer, &[(from, to)], false)
}

/// Alt-drag copies only the exact keys under one diamond. Keep unrelated
/// channels at the destination, manual curve handles and the clipboard.
#[must_use]
pub fn duplicate_key(arena: &Arena, layer: EntityId, from: Time, to: Time) -> Option<Edit> {
    drag_keys(arena, layer, &[(from, to)], true)
}

/// Translate one layer's selected marks together. The caller orders the
/// outermost key first in the direction of travel, so a shift by one
/// frame can safely land on a selected neighbour's former position.
pub(in crate::anim) fn drag_keys(
    arena: &Arena,
    layer: EntityId,
    times: &[(Time, Time)],
    duplicate: bool,
) -> Option<Edit> {
    let mut tracks = graph::Tracks::new(arena, layer);
    let mut any = false;
    for name in tracks.names() {
        any |= tracks.update(&name, |data| {
            let mut changed = false;
            for &(from, to) in times {
                if from == to {
                    continue;
                }
                changed |= if duplicate {
                    copy_key(data, from, to)
                } else {
                    data.move_to(from, to, None)
                };
            }
            changed
        });
    }
    any.then(|| {
        let label = if duplicate {
            tr!("duplicate-keyframe")
        } else {
            tr!("move-keyframe")
        };
        tracks.finish(arena, layer, label)
    })
}

fn copy_key(data: &mut graph::Channel, from: Time, to: Time) -> bool {
    let keys = data.curve.keys();
    let Ok(index) = keys.binary_search_by_key(&from, |k| k.time) else {
        return false;
    };
    let mut key = keys[index];
    key.time = to;
    let manual = data.manual.contains(&from);
    if let Ok(other) = keys.binary_search_by_key(&to, |k| k.time)
        && keys[other] == key
        && data.manual.contains(&to) == manual
    {
        return false;
    }
    data.curve.insert(key);
    if manual {
        data.manual.insert(to);
    } else {
        data.manual.remove(&to);
    }
    true
}

/// The edit that takes every key of `layer` away (Delete all keyframes).
#[must_use]
pub fn delete_all_keys(arena: &Arena, layer: EntityId) -> Option<Edit> {
    arena.get_by_id(layer).ok()?.ext::<Animation>()?;
    let mut tracks = graph::Tracks::new(arena, layer);
    tracks.clear();
    Some(tracks.finish(arena, layer, tr!("delete-all-keyframes")))
}

/// The edit that switches `layer`'s keys at `times` to `ease` (Switch
/// keyframe to Hold, Linear or Smooth interpolation); `None` when none
/// change.
#[must_use]
pub fn set_ease(arena: &Arena, layer: EntityId, times: &[Time], ease: Ease) -> Option<Edit> {
    ease_where(arena, layer, times, ease, |_| true)
}

pub(crate) fn ease_where(
    arena: &Arena,
    layer: EntityId,
    times: &[Time],
    ease: Ease,
    matches: impl Fn(&str) -> bool,
) -> Option<Edit> {
    let mut tracks = graph::Tracks::new(arena, layer);
    let mut any = false;
    for name in tracks.names().into_iter().filter(|name| matches(name)) {
        any |= tracks.update(&name, |data| {
            let mut changed = false;
            for &time in times {
                let keys = data.curve.keys();
                if let Ok(index) = keys.binary_search_by_key(&time, |key| key.time) {
                    let mut key = keys[index];
                    if data.manual.remove(&time) || Ease::of(key.interpolation) != ease {
                        key.interpolation = ease.interpolation();
                        data.curve.insert(key);
                        changed = true;
                    }
                }
            }
            changed
        });
    }
    any.then(|| tracks.finish(arena, layer, tr!("switch-keyframe-interpolation")))
}

/// A key of one value as Copy Frames takes it: its frame from the first
/// frame copied, the value's channel, its value and how it moves on.
#[derive(Clone, Debug, PartialEq)]
pub struct CopiedKey {
    /// Frames after the first frame copied.
    pub offset: u32,
    /// The value's channel.
    pub channel: String,
    /// The value.
    pub value: f64,
    /// How it moves on to the next key.
    pub interpolation: sue_model::Interpolation,
    /// The outgoing segment keeps its hand-shaped handles.
    pub manual: bool,
}

/// The keys of `layer` on frames `start` to before `end` at `rate` (Copy
/// Frames on its track).
#[must_use]
pub fn copy_keys(
    arena: &Arena,
    layer: EntityId,
    rate: Rate,
    start: u32,
    end: u32,
) -> Vec<CopiedKey> {
    let mut out = Vec::new();
    let Ok(entity) = arena.get_by_id(layer) else {
        return out;
    };
    let Some(animation) = entity.ext::<Animation>() else {
        return out;
    };
    let mut compatible = figure::compatible(arena, layer);
    for (name, curve) in animation.channels() {
        if !compatible(name) {
            continue;
        }
        for key in curve.keys() {
            let frame = crate::anim::frame_index(key.time, rate);
            if frame >= i64::from(start) && frame < i64::from(end) {
                out.push(CopiedKey {
                    offset: (frame - i64::from(start)) as u32,
                    channel: name.to_owned(),
                    value: key.value,
                    interpolation: key.interpolation,
                    manual: graph::manual(entity, name, key.time),
                });
            }
        }
    }
    out
}

/// Refuse a whole paste if any of its keys would be unusable here.
pub(super) fn accepts(arena: &Arena, layer: EntityId, keys: &[CopiedKey]) -> bool {
    pins::accepts(arena, layer, keys)
        && limb::accepts(arena, layer, keys)
        && figure::accepts(arena, layer, keys)
        && (!keys
            .iter()
            .any(|key| light::CHANNELS.contains(&key.channel.as_str()))
            || crate::three::model_of(arena, layer).is_some())
        && (!keys
            .iter()
            .any(|key| crate::three::world::lighting::CHANNELS.contains(&key.channel.as_str()))
            || crate::three::world::is_world(arena, layer))
        && (!keys
            .iter()
            .any(|key| PLACEMENT_VALUES.contains(&key.channel.as_str()))
            || crate::three::world::direct_owner(arena, layer).is_some())
        && (crate::three::is_3d(arena, layer)
            || !keys
                .iter()
                .any(|key| camera3d::CHANNELS.contains(&key.channel.as_str())))
}

/// The edit that lays `keys` on `layer` from frame `at` at `rate`,
/// replacing keys there (Paste Frames on its track); `None` when there are
/// none.
#[must_use]
pub fn paste_keys(
    arena: &Arena,
    layer: EntityId,
    rate: Rate,
    at: u32,
    keys: &[CopiedKey],
) -> Option<Edit> {
    if keys.is_empty() || !accepts(arena, layer, keys) {
        return None;
    }
    let mut tracks = graph::Tracks::new(arena, layer);
    let mut grouped = std::collections::BTreeMap::<&str, Vec<&CopiedKey>>::new();
    for key in keys {
        grouped.entry(&key.channel).or_default().push(key);
    }
    for (name, keys) in grouped {
        tracks.update(name, |data| {
            for key in keys {
                let time = Time::from_frames(i64::from(at.saturating_add(key.offset)), rate);
                data.curve.insert(Key {
                    time,
                    value: key.value,
                    interpolation: key.interpolation,
                });
                if key.manual {
                    data.manual.insert(time);
                } else {
                    data.manual.remove(&time);
                }
            }
            true
        });
    }
    let mut edit = tracks.finish(arena, layer, tr!("paste-frames"));
    if !arena.get_by_id(layer).is_ok_and(keyframes_on) && !crate::camera::is_camera(arena, layer) {
        edit = edit.then(SetProperty::new(layer, KEYFRAMES, true));
    }
    Some(edit)
}

/// The kind of `layer`'s key at `time` (the first value keyed there).
#[must_use]
pub fn ease_at(arena: &Arena, layer: EntityId, time: Time) -> Option<Ease> {
    animation_of(arena, layer)
        .channels()
        .find_map(|(_, curve)| {
            curve
                .keys()
                .iter()
                .find(|key| key.time == time)
                .map(|key| Ease::of(key.interpolation))
        })
}

fn shifted_channel(data: &mut graph::Channel, frame: u32, by: i64, rate: Rate) -> bool {
    let mut moved = graph::Channel::default();
    for key in data.curve.keys() {
        let at = crate::anim::frame_index(key.time, rate);
        let manual = data.manual.contains(&key.time);
        let mut key = *key;
        if at > i64::from(frame) {
            let to = at.saturating_add(by);
            if to <= i64::from(frame) {
                continue;
            }
            key.time = Time::from_frames(to, rate);
        }
        moved.curve.insert(key);
        if manual {
            moved.manual.insert(key.time);
        } else {
            moved.manual.remove(&key.time);
        }
    }
    let changed = moved.curve != data.curve || moved.manual != data.manual;
    *data = moved;
    changed
}

/// `animation` with every automatic key after `frame` moved `by` frames at
/// `rate`. For a document edit, use `shift_edit` to carry hand-shaped
/// segments along with their keys.
#[must_use]
pub fn shifted(animation: &Animation, frame: u32, by: i64, rate: Rate) -> Animation {
    let mut out = Animation::new();
    for (name, curve) in animation.channels() {
        let mut data = graph::Channel {
            curve: curve.clone(),
            ..Default::default()
        };
        shifted_channel(&mut data, frame, by, rate);
        figure::unwrap_angles(name, &mut data.curve);
        *out.channel_mut(name) = smoothed(&data.curve);
    }
    out
}

pub(super) fn shift_edit(
    arena: &Arena,
    layer: EntityId,
    frame: u32,
    by: i64,
    rate: Rate,
) -> Option<Edit> {
    arena.get_by_id(layer).ok()?.ext::<Animation>()?;
    let mut tracks = graph::Tracks::new(arena, layer);
    let mut any = false;
    for name in tracks.names() {
        any |= tracks.update(&name, |data| shifted_channel(data, frame, by, rate));
    }
    any.then(|| tracks.finish(arena, layer, tr!("move-keyframe")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc::{NewPicture, create};
    use sue_core::ReversibleTransaction;

    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-3
    }

    #[test]
    fn eases_read_back_by_name_and_map_to_interpolations() {
        for ease in Ease::ALL {
            assert_eq!(Ease::from_name(ease.name()), Some(ease));
            assert_eq!(Ease::of(ease.interpolation()), ease);
        }
        assert_eq!(Ease::from_name("bounce"), None);
    }

    #[test]
    fn a_tween_between_two_keys_stands_as_its_ease_says_at_the_middle() {
        let size = [100, 100];
        let rate = Rate::new(10, 1);
        let at = |frame: i64| Time::from_frames(frame, rate);
        for (ease, middle, quarter) in [
            (Ease::Hold, 0.0, 0.0),
            (Ease::Linear, 20.0, 10.0),
            // Smooth eases out of the first key: the middle is half way
            // (it is symmetric), a quarter of the way is behind linear.
            (Ease::Smooth, 20.0, f32::NAN),
        ] {
            let mut arena = Arena::new();
            let (mut made, picture) = create(&NewPicture {
                width: 100,
                height: 100,
                ..NewPicture::default()
            })
            .unwrap();
            made.apply(&mut arena).unwrap();
            let layer = crate::doc::layers(&arena, picture).last().unwrap().id;
            let before = arena.get_by_id(layer).unwrap().clone();
            let mut first = key(
                &arena,
                layer,
                at(0),
                &[(POSITION_X, 0.0), (OPACITY, 1.0)],
                ease,
            );
            first.apply(&mut arena).unwrap();
            let mut second = key(
                &arena,
                layer,
                at(8),
                &[(POSITION_X, 40.0), (OPACITY, 0.0)],
                ease,
            );
            second.apply(&mut arena).unwrap();
            let now = pose(&arena, layer, at(4), size).expect("keyframes are on");
            assert!(near(now.position[0], middle), "{ease:?}: {now:?}");
            let fourth = pose(&arena, layer, at(2), size).unwrap();
            if quarter.is_nan() {
                assert!(
                    fourth.position[0] > 0.0 && fourth.position[0] < 10.0,
                    "smooth starts slowly: {fourth:?}"
                );
            } else {
                assert!(near(fourth.position[0], quarter), "{ease:?}: {fourth:?}");
            }
            // The composite shows it: a pixel at the left edge is seen
            // 20 pixels on in the middle of a linear tween.
            let map = now.map();
            if ease != Ease::Hold {
                assert!(near(map[4], -20.0), "{map:?}");
            }
            // Undo, both keys: the layer is as it was.
            second.revert(&mut arena).unwrap();
            first.revert(&mut arena).unwrap();
            assert_eq!(arena.get_by_id(layer).unwrap(), &before);
        }
    }

    #[test]
    fn a_key_moved_along_its_track_takes_every_value_and_undoes() {
        let mut arena = Arena::new();
        let (mut made, picture) = create(&NewPicture::default()).unwrap();
        made.apply(&mut arena).unwrap();
        let layer = crate::doc::layers(&arena, picture).last().unwrap().id;
        let rate = Rate::new(12, 1);
        let at = |frame: i64| Time::from_frames(frame, rate);
        let mut first = key(
            &arena,
            layer,
            at(0),
            &[(POSITION_X, 0.0), (OPACITY, 1.0)],
            Ease::Linear,
        );
        first.apply(&mut arena).unwrap();
        let mut second = key(
            &arena,
            layer,
            at(4),
            &[(POSITION_X, 40.0), (OPACITY, 0.5)],
            Ease::Hold,
        );
        second.apply(&mut arena).unwrap();
        let before = arena.get_by_id(layer).unwrap().clone();
        assert!(move_key(&arena, layer, at(4), at(4)).is_none(), "no move");
        assert!(move_key(&arena, layer, at(2), at(6)).is_none(), "no key");
        let mut moved = move_key(&arena, layer, at(4), at(10)).expect("a key on 4");
        moved.apply(&mut arena).unwrap();
        assert_eq!(key_times(&arena, layer), [at(0), at(10)]);
        assert_eq!(ease_at(&arena, layer, at(10)), Some(Ease::Hold));
        let late = pose(&arena, layer, at(10), [64, 64]).unwrap();
        assert!(near(late.position[0], 40.0) && late.opacity.is_some_and(|o| near(o, 0.5)));
        // Onto the other key: that one gives way.
        let mut onto = move_key(&arena, layer, at(10), at(0)).unwrap();
        onto.apply(&mut arena).unwrap();
        assert_eq!(key_times(&arena, layer), [at(0)]);
        assert!(near(
            pose(&arena, layer, at(0), [64, 64]).unwrap().position[0],
            40.0
        ));
        onto.revert(&mut arena).unwrap();
        moved.revert(&mut arena).unwrap();
        assert_eq!(arena.get_by_id(layer).unwrap(), &before);
    }

    #[test]
    fn three_smooth_keys_pass_smoothly_through_the_middle_one() {
        let rate = Rate::new(10, 1);
        let mut curve = Curve::new();
        for (frame, value) in [(0, 0.0), (10, 10.0), (20, 20.0)] {
            curve.insert(Key {
                time: Time::from_frames(frame, rate),
                value,
                interpolation: Ease::Smooth.interpolation(),
            });
        }
        let curve = smoothed(&curve);
        // On a straight run the middle key keeps the run's slope.
        let near_middle = curve.sample(Time::from_frames(11, rate)).unwrap();
        assert!((near_middle - 11.0).abs() < 0.3, "{near_middle}");
    }

    #[test]
    fn keys_switch_ease_go_and_turn_off_with_undo() {
        let mut arena = Arena::new();
        let (mut made, picture) = create(&NewPicture::default()).unwrap();
        made.apply(&mut arena).unwrap();
        let layer = crate::doc::layers(&arena, picture).last().unwrap().id;
        let rate = Rate::new(24, 1);
        let at = |frame: i64| Time::from_frames(frame, rate);
        let mut pose_now = Pose::still([64, 64]);
        let mut one = key_pose(&arena, layer, at(0), &pose_now, Ease::Linear);
        one.apply(&mut arena).unwrap();
        pose_now.rotation = 90.0;
        let mut two = key_pose(&arena, layer, at(12), &pose_now, Ease::Linear);
        two.apply(&mut arena).unwrap();
        assert_eq!(key_times(&arena, layer), vec![at(0), at(12)]);
        let snapshot = arena.get_by_id(layer).unwrap().clone();
        let mut hold = set_ease(&arena, layer, &[at(0)], Ease::Hold).unwrap();
        hold.apply(&mut arena).unwrap();
        assert_eq!(ease_at(&arena, layer, at(0)), Some(Ease::Hold));
        assert!(near(
            pose(&arena, layer, at(6), [64, 64]).unwrap().rotation,
            0.0
        ));
        assert!(
            set_ease(&arena, layer, &[at(0)], Ease::Hold).is_none(),
            "nothing to change"
        );
        hold.revert(&mut arena).unwrap();
        assert_eq!(arena.get_by_id(layer).unwrap(), &snapshot);
        // Off keeps the keys but they no longer count.
        let mut off = enable_keyframes(layer, false);
        off.apply(&mut arena).unwrap();
        assert!(pose(&arena, layer, at(6), [64, 64]).is_none());
        assert_eq!(key_times(&arena, layer).len(), 2);
        off.revert(&mut arena).unwrap();
        let mut gone = delete_key(&arena, layer, at(12), Some(ROTATION)).unwrap();
        gone.apply(&mut arena).unwrap();
        assert_eq!(key_times(&arena, layer).len(), 2, "the other values stay");
        gone.revert(&mut arena).unwrap();
        let mut all = delete_all_keys(&arena, layer).unwrap();
        all.apply(&mut arena).unwrap();
        assert!(key_times(&arena, layer).is_empty());
        all.revert(&mut arena).unwrap();
        assert_eq!(arena.get_by_id(layer).unwrap(), &snapshot);
    }
}
