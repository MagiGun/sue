//! A timeline view for the selected layer or camera. Drag previews live
//! only in this palette. The document receives one transaction on release.

mod controls;
mod group;
mod input;
mod joints;
#[cfg(test)]
mod tests;
mod view;

use egui::{Align2, Pos2, Rect, Ui, pos2, vec2};
use sue_core::{Arena, Entity, EntityId, Rate, Time};
use sue_model::{Animation, Curve, Interpolation, Key, picture};
use sue_wm::ui::{self as wm_ui, Density, Space, TextRole};
use sue_wm::{AppletContext, Theme};

use super::Edit;
use crate::anim::audio::mix;
use crate::anim::motion::graph::{self, Drag, Side};
use crate::anim::motion::{self, Ease};
use crate::studio::SuePaint;
use crate::{anim, camera, doc, three};
use group::Group;
use view::View;

#[derive(Default)]
pub(crate) struct Graph {
    pub(crate) open: bool,
    target: Option<Target>,
    picker: joints::Picker,
    last_frame: Option<u32>,
    channel: usize,
    view: Option<View>,
    selected: Option<Pick>,
    group: Group,
    pending: Option<Pending>,
    scrubbing: bool,
    cancelled: bool,
    /// What a mixer strip is called; a layer goes by its own name.
    title: Option<String>,
    /// The plot, which takes Delete while it has the keyboard.
    plot: Option<egui::Id>,
    erase: bool,
}

#[derive(PartialEq, Eq)]
struct Target {
    picture: EntityId,
    primary: EntityId,
    layer: EntityId,
    rate: Rate,
    length: u32,
    world: Option<EntityId>,
    // A model or joint switch cancels the old channel's drag even if
    // both axes have a key on exactly the same frame.
    joint: Option<(EntityId, u64, usize)>,
}

/// A handle is addressed by the key it is attached to, including the
/// incoming handle which the curve stores on the previous key.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Pick {
    time: Time,
    side: Option<Side>,
}

impl Pick {
    fn key(time: Time) -> Self {
        Self { time, side: None }
    }

    fn index(self, keys: &[Key]) -> Option<usize> {
        keys.binary_search_by_key(&self.time, |k| k.time).ok()
    }

    fn segment(self, keys: &[Key]) -> Option<usize> {
        let i = self.index(keys)?;
        if self.side == Some(Side::In) {
            i.checked_sub(1)
        } else {
            Some(i)
        }
    }
}

#[derive(Clone, Copy)]
struct Pending {
    pick: Pick,
    revision: u64,
    /// Absent for the numeric controls.
    origin: Option<Pos2>,
    drag: Option<Drag>,
}

#[derive(Default)]
struct Action {
    edit: Option<Edit>,
    frame: Option<u32>,
    /// The curve as `edit` leaves it, for the pass that releases a drag.
    shown: Option<Curve>,
}

/// Borrow just the active channel, never clone the document or sequence
/// to draw or scrub. All display units live here, outside the file format.
#[derive(Clone, Copy)]
struct Source<'a> {
    arena: &'a Arena,
    entity: &'a Entity,
    rate: Rate,
    length: u32,
    frame: u32,
    size: [u32; 2],
    camera: bool,
    world: Option<EntityId>,
    /// Presence and edit permission are constant across this graph draw.
    lighting: Option<bool>,
    locked: bool,
    channel: usize,
    joint: Option<joints::Joint<'a>>,
}

impl<'a> Source<'a> {
    /// A World camera can stay selected in the layer palette while a
    /// joint is being edited. All graph operations must use one owner.
    fn for_graph(
        arena: &'a Arena,
        sequence: &sue_model::Sequence,
        picture: EntityId,
        primary: EntityId,
        frame: u32,
        channel: usize,
        joint: Option<joints::Joint<'a>>,
    ) -> Option<Self> {
        let layer = joint.map_or(primary, |j| j.layer);
        let entity = arena.get_by_id(layer).ok()?;
        let world = three::world::owner(arena, layer);
        if layer != primary && world != Some(primary) {
            return None;
        }
        Some(Self {
            arena,
            entity,
            frame,
            rate: sequence.rate,
            length: anim::length(arena, picture).max(1),
            size: arena
                .get_by_id(picture)
                .ok()
                .and_then(picture::size)
                .unwrap_or([0, 0]),
            camera: camera::is_camera(arena, layer),
            world,
            lighting: motion::light::keyed(entity).then(|| motion::light::editable(arena, layer)),
            locked: joints::locked(arena, sequence, picture, entity, joint)
                || mix::strip_of(sequence, layer).is_some_and(|strip| strip.locked(sequence)),
            channel,
            joint,
        })
    }

    /// A 3D layer has a camera inside the layer as well as its placement
    /// on the canvas. In a world the camera lives on a separate layer,
    /// and a member shows its world placement alongside its 2D motion.
    fn channels(&self) -> &[&'a str] {
        const LAYER_3D: [&str; 15] = {
            let [x, y, scale, angle, cx, cy, opacity] = motion::VALUES;
            [
                three::YAW,
                three::PITCH,
                three::PAN_X,
                three::PAN_Y,
                three::DISTANCE,
                three::FOV,
                three::MANGA,
                x,
                y,
                scale,
                angle,
                cx,
                cy,
                opacity,
                three::TRAVEL,
            ]
        };
        const MEMBER: [&str; 14] = {
            let [x, y, z, yaw, pitch, roll, scale] = motion::PLACEMENT_VALUES;
            let [u, v, zoom, angle, cx, cy, opacity] = motion::VALUES;
            [
                x, y, z, yaw, pitch, roll, scale, u, v, zoom, angle, cx, cy, opacity,
            ]
        };
        // Append to the original fourteen axes only after lighting has
        // been keyed. The World camera keeps its own travel axis instead.
        const fn lit(base: &[&'static str]) -> [&'static str; 20] {
            let mut names = [""; 20];
            let mut i = 0;
            while i < names.len() {
                names[i] = if i < 14 {
                    base[i]
                } else {
                    motion::light::CHANNELS[i - 14]
                };
                i += 1;
            }
            names
        }
        const LIT_MODEL: [&str; 20] = lit(&LAYER_3D);
        const LIT_MEMBER: [&str; 20] = lit(&MEMBER);
        if let Some(joint) = &self.joint {
            &joint.names
        } else if mix::is_strip(self.entity) {
            &[mix::LEVEL, mix::PAN]
        } else if self.camera {
            &camera::VALUES
        } else if self.world.is_some() {
            if self.lighting.is_some() {
                &LIT_MEMBER
            } else {
                &MEMBER
            }
        } else if three::world::is_camera(self.entity) {
            &LAYER_3D
        } else if self.entity.class() == three::CLASS {
            if self.lighting.is_some() {
                &LIT_MODEL
            } else {
                &LAYER_3D[..14]
            }
        } else {
            &motion::VALUES
        }
    }

    fn first_keyed(self) -> usize {
        if let Some(joint) = self.joint {
            return joint.preferred;
        }
        let animation = self.entity.ext::<Animation>();
        self.channels()
            .iter()
            .position(|name| {
                animation
                    .and_then(|a| a.channel(name))
                    .is_some_and(|curve| !curve.keys().is_empty())
            })
            .unwrap_or(0)
    }

    fn name(self) -> &'a str {
        self.channels()[self.channel]
    }

    fn read_only(self) -> bool {
        self.locked
            || self.joint.is_some_and(|joint| joint.fixed(self.channel))
            || (self.lighting == Some(false) && motion::light::CHANNELS.contains(&self.name()))
    }

    fn curve(self) -> Option<&'a Curve> {
        self.entity.ext::<Animation>()?.channel(self.name())
    }

    fn keys(self) -> &'a [Key] {
        self.curve().map_or(&[], Curve::keys)
    }

    fn multiplier(self) -> f64 {
        match self.name() {
            motion::SCALE
            | camera::SCALE
            | motion::OPACITY
            | camera::OPACITY
            | three::MANGA
            | three::INTENSITY
            | three::AMBIENT
            | three::FOG
            | three::FOG_HEIGHT
            | three::OBJECT_SCALE
            | mix::PAN => 100.0,
            camera::ANGLE => 1.0_f64.to_degrees(),
            _ => 1.0,
        }
    }

    fn suffix(self) -> &'static str {
        if self.joint.is_some() {
            return "°";
        }
        match self.name() {
            motion::SCALE
            | camera::SCALE
            | motion::OPACITY
            | camera::OPACITY
            | three::MANGA
            | three::INTENSITY
            | three::AMBIENT
            | three::FOG
            | three::FOG_HEIGHT
            | three::OBJECT_SCALE
            | mix::PAN => "%",
            mix::LEVEL => "dB",
            camera::ANGLE
            | motion::ROTATION
            | three::YAW
            | three::PITCH
            | three::LIGHT
            | three::LIGHT_HEIGHT
            | three::FOV
            | three::OBJECT_YAW
            | three::OBJECT_PITCH
            | three::OBJECT_ROLL => "°",
            three::PAN_X
            | three::PAN_Y
            | three::DISTANCE
            | three::OBJECT_X
            | three::OBJECT_Y
            | three::OBJECT_Z => "",
            _ => "px",
        }
    }

    /// The lowest and the highest value a key may have, for a joint on
    /// the turn that `value` is on.
    fn limits(self, value: f64) -> [f64; 2] {
        if let Some(joint) = self.joint {
            return joint.limits(self.channel, value);
        }
        match self.name() {
            motion::OPACITY
            | camera::OPACITY
            | three::MANGA
            | three::AMBIENT
            | three::FOG
            | three::FOG_HEIGHT => [0.0, 1.0],
            three::PITCH | three::LIGHT_HEIGHT => [-89.0, 89.0],
            three::INTENSITY => [0.0, 2.0],
            three::DISTANCE => [0.5, f64::INFINITY],
            three::FOV => [5.0, 150.0],
            three::OBJECT_SCALE => [
                f64::from(*three::Placement::SCALES.start()),
                f64::from(*three::Placement::SCALES.end()),
            ],
            camera::SCALE => [0.01, f64::INFINITY],
            motion::SCALE => [0.001, f64::INFINITY],
            mix::LEVEL => [mix::SILENT, mix::LOUDEST],
            mix::PAN => [-1.0, 1.0],
            _ => [f64::NEG_INFINITY, f64::INFINITY],
        }
    }

    fn bounded(self, value: f64) -> f64 {
        let [min, max] = self.limits(value);
        value.clamp(min, max)
    }

    fn step(self) -> f64 {
        match self.name() {
            three::PAN_X
            | three::PAN_Y
            | three::DISTANCE
            | three::OBJECT_X
            | three::OBJECT_Y
            | three::OBJECT_Z => 0.1,
            _ => 1.0,
        }
    }

    fn time(self, frame: u32) -> Time {
        Time::from_frames(i64::from(frame), self.rate)
    }

    fn snap(self, frame: f64) -> u32 {
        (frame.round() as u32).min(self.length.saturating_sub(1))
    }

    fn current(self) -> f64 {
        let time = self.time(self.frame);
        if let Some(value) = self.curve().and_then(|curve| curve.sample(time)) {
            return value;
        }
        if self.joint.is_some() {
            return 0.0;
        }
        if mix::is_strip(self.entity) {
            return mix::still(self.entity, self.name());
        }
        if self.camera {
            return camera::values(self.arena, self.entity.id(), Some(time), self.size)
                [self.channel];
        }
        if self.world.is_some() && self.channel < motion::PLACEMENT_VALUES.len() {
            return three::Placement::of(self.entity).values()[self.channel].1;
        }
        let view = || three::View3D::of(self.entity);
        match self.name() {
            three::YAW => f64::from(view().yaw),
            three::PITCH => f64::from(view().pitch),
            three::PAN_X => f64::from(view().pan[0]),
            three::PAN_Y => f64::from(view().pan[1]),
            three::DISTANCE => f64::from(view().distance),
            three::FOV => f64::from(view().fov),
            three::MANGA => f64::from(view().manga),
            three::TRAVEL => f64::from(view().travel),
            three::LIGHT => f64::from(view().light),
            three::LIGHT_HEIGHT => f64::from(view().light_height),
            three::INTENSITY => f64::from(view().intensity),
            three::AMBIENT => f64::from(view().ambient),
            three::FOG => f64::from(view().fog),
            three::FOG_HEIGHT => f64::from(view().fog_height),
            motion::CENTER_X => f64::from(self.size[0]) / 2.0,
            motion::CENTER_Y => f64::from(self.size[1]) / 2.0,
            motion::SCALE => 1.0,
            motion::OPACITY => f64::from(picture::LayerStyle::of(self.entity).opacity),
            _ => 0.0,
        }
    }

    /// Coordinates of a key or a handle in frames and display units.
    fn point(self, keys: &[Key], pick: Pick) -> Option<[f64; 2]> {
        let index = pick.index(keys)?;
        let key = keys[index];
        let offset = if let Some(side) = pick.side {
            let segment = pick.segment(keys)?;
            keys.get(segment + 1)?;
            let Interpolation::Bezier { out, incoming } = keys[segment].interpolation else {
                return None;
            };
            match side {
                Side::Out => out,
                Side::In => incoming,
            }
        } else {
            [0.0, 0.0]
        };
        Some([
            (key.time.seconds() + offset[0]) * self.rate.as_f64(),
            (key.value + offset[1]) * self.multiplier(),
        ])
    }

    fn propose(self, pick: Pick, point: [f64; 2]) -> Option<Drag> {
        if self.read_only() || !point.into_iter().all(f64::is_finite) {
            return None;
        }
        let key = self.keys()[pick.index(self.keys())?];
        let value = point[1] / self.multiplier();
        if self.joint.is_some() && !(value as f32).is_finite() {
            return None;
        }
        if let Some(side) = pick.side {
            let index = pick.segment(self.keys())?;
            let left = self.keys()[index];
            let right = *self.keys().get(index + 1)?;
            Some(Drag::Handle {
                start: left.time,
                side,
                offset: side.limited(
                    left,
                    right,
                    [
                        point[0] / self.rate.as_f64() - key.time.seconds(),
                        value - key.value,
                    ],
                )?,
            })
        } else {
            Some(Drag::Key {
                from: pick.time,
                to: self.time(self.snap(point[0])),
                // Retiming must preserve an existing out-of-range pose.
                value: if self.joint.is_some() && value == key.value {
                    value
                } else {
                    self.bounded(value)
                },
            })
        }
    }

    fn add(self, point: [f64; 2], action: &mut Action) -> Option<Pick> {
        if self.read_only() || !point.into_iter().all(f64::is_finite) {
            return None;
        }
        let frame = self.snap(point[0]);
        let time = self.time(frame);
        let value = self.bounded(point[1] / self.multiplier());
        if !value.is_finite() || (self.joint.is_some() && !(value as f32).is_finite()) {
            return None;
        }
        let pick = Pick::key(time);
        if pick.index(self.keys()).is_none() {
            action.edit = Some(if self.camera {
                camera::key_value(
                    self.arena,
                    self.entity.id(),
                    self.name(),
                    time,
                    value,
                    Ease::Smooth,
                )
            } else if motion::PLACEMENT_VALUES.contains(&self.name()) {
                motion::key_placement_value(
                    self.arena,
                    self.entity.id(),
                    time,
                    self.name(),
                    value,
                    Ease::Smooth,
                )?
            } else {
                motion::key(
                    self.arena,
                    self.entity.id(),
                    time,
                    &[(self.name(), value)],
                    if mix::is_strip(self.entity) {
                        Ease::Linear
                    } else {
                        Ease::Smooth
                    },
                )
            });
        }
        action.frame = Some(frame);
        Some(pick)
    }

    /// A pose plays only while every axis of a joint keeps a key.
    fn can_delete(self, count: usize) -> bool {
        !self.read_only() && count > 0 && (self.joint.is_none() || self.keys().len() > count)
    }

    fn delete(self, times: &[Time]) -> Option<Edit> {
        if !self.can_delete(times.len()) {
            return None;
        }
        self.picks(times).delete(self.arena, self.entity.id())
    }
}

impl Graph {
    pub(crate) fn set_open(&mut self, open: bool) {
        self.open = open;
        if !open {
            self.target = None;
            self.picker = joints::Picker::default();
            self.group = Group::default();
        }
        self.last_frame = None;
        self.cancel();
    }

    fn cancel(&mut self) {
        self.pending = None;
        self.group.hold = None;
        self.group.marquee = None;
        self.scrubbing = false;
        self.cancelled = true;
    }

    pub(crate) fn zoom(&mut self, factor: f32) {
        if let Some(view) = self.view.as_mut() {
            view.zoom([0.5, 0.5], [f64::from(factor), 1.0]);
        }
    }

    fn choose(&mut self, source: Source<'_>) {
        self.cancel();
        self.group.times.clear();
        self.channel = source.channel;
        self.view = Some(View::fit(source));
        let keys = source.keys();
        let i = keys.partition_point(|key| key.time < source.time(source.frame));
        self.selected = keys
            .get(i)
            .or_else(|| keys.last())
            .map(|key| Pick::key(key.time));
    }

    fn commit(&mut self, source: Source<'_>, drag: Drag, action: &mut Action) {
        if source.read_only() || self.cancelled {
            return;
        }
        action.edit = graph::edit(source.arena, source.entity.id(), source.name(), drag);
        if action.edit.is_none() {
            return;
        }
        action.shown = graph::preview(source.entity, source.name(), drag);
        if let Drag::Key { to, .. } = drag {
            self.selected = Some(Pick::key(to));
            action.frame = Some(source.snap(crate::anim::frame_index(to, source.rate) as f64));
        }
    }

    fn show(&mut self, ui: &mut Ui, area: Rect, mut source: Source<'_>, theme: &Theme) -> Action {
        let mut action = Action::default();
        let keys = source.keys();
        self.refresh_group(keys);
        if let Some(pick) = self.selected
            && source.point(keys, pick).is_none()
        {
            self.selected = pick.index(keys).map(|_| Pick::key(pick.time));
        }
        let at = Pick::key(source.time(source.frame));
        if (self.selected.is_none() || self.last_frame != Some(source.frame))
            && self.pending.is_none()
            && self.group.times.is_empty()
            && !self.group.busy()
            && self.selected.is_none_or(|pick| pick.time != at.time)
            && at.index(keys).is_some()
        {
            self.selected = Some(at);
        }
        self.last_frame = Some(source.frame);
        if !ui.input(|input| input.pointer.primary_down() || input.pointer.primary_released()) {
            self.cancelled = false;
            self.pending = None;
            self.group.hold = None;
            self.group.marquee = None;
            self.scrubbing = false;
        }
        let held = self.pending.map(|pending| pending.revision);
        let revision = held.or(self.group.hold.as_ref().map(|hold| hold.revision));
        if revision.is_some_and(|held| held != source.entity.revision() || source.read_only())
            || ((revision.is_some() || self.scrubbing || self.group.marquee.is_some())
                && ui.input(|i| i.key_pressed(egui::Key::Escape)))
        {
            self.cancel();
        }
        let plot = if self.picker.width > 0. {
            wm_ui::input::dropdown_wheel_on_focus(ui, |ui| {
                self.controls(ui, area, &mut source, &mut action, theme)
            })
        } else {
            self.controls(ui, area, &mut source, &mut action, theme)
        };
        if plot.width() <= 24.0 || plot.height() <= 16.0 {
            self.cancel();
            return action;
        }
        let mut view = self.view.unwrap_or_else(|| View::fit(source));
        self.input(ui, (area, plot), &mut view, source, &mut action, theme);
        self.view = Some(view);
        let drag = self.pending.and_then(|pending| pending.drag);
        let mut times = self.group.shown(plot, view, source);
        let preview = if let Some(curve) = action.shown.take() {
            Some(curve)
        } else if let Some(op) = self.group.op() {
            let picks = source.picks(&self.group.times);
            picks.preview(source.entity, op).map(|shown| {
                times = shown.times;
                shown.curve
            })
        } else {
            drag.and_then(|drag| graph::preview(source.entity, source.name(), drag))
        };
        let curve = preview.as_ref().or_else(|| source.curve());
        let grouped = !times.is_empty() || self.group.marquee.is_some();
        let selected = match drag {
            Some(Drag::Key { to, .. }) => Some(Pick::key(to)),
            _ => self.selected.filter(|_| !grouped),
        };
        view.paint(ui, plot, source, curve, selected, theme);
        if grouped {
            let keys = curve.map_or(&[][..], Curve::keys);
            self.group
                .paint(ui, (plot, view), source, (keys, &times), theme);
        }
        action
    }
}

impl SuePaint {
    /// Layer commands follow the visible curve group. Refuse an old
    /// actor selection between a member change and the next graph pass.
    pub(crate) fn timeline_key_layer(&self, arena: &Arena) -> Option<EntityId> {
        if let Some(strip) = self.mixer_strip(arena) {
            return strip.entity(anim::timeline(arena, self.picture()?)?);
        }
        let primary = self.key_target_layer(arena)?;
        let graph = &self.anim_ui.graph;
        if graph.open
            && let Some(target) = &graph.target
            && let Some((model, _, _)) = target.joint
        {
            return (target.picture == self.picture()?
                && primary == target.primary
                && self.active_figure(arena) == Some(target.layer)
                && crate::figure::of_layer(arena, target.layer) == Some(model)
                && (primary == target.layer
                    || three::world::owner(arena, target.layer) == Some(primary)))
            .then_some(target.layer);
        }
        Some(primary)
    }

    pub(crate) fn writable_key_layer(&self, arena: &Arena) -> Option<EntityId> {
        let layer = self.timeline_key_layer(arena)?;
        let writable = match self.mixer_strip(arena) {
            Some(strip) => !strip.locked(anim::timeline(arena, self.picture()?)?),
            None => anim::editing::range::layer_editable(arena, layer),
        };
        writable.then_some(layer)
    }

    pub(super) fn graph_ui(
        &mut self,
        ui: &mut Ui,
        area: Rect,
        cx: &mut AppletContext<'_>,
        theme: &Theme,
    ) -> bool {
        let arena = &cx.world.arena;
        let Some(picture) = self.picture() else {
            return false;
        };
        let Some(sequence) = anim::timeline(arena, picture) else {
            self.anim_ui.graph.set_open(false);
            return false;
        };
        // The strip picked in the Audio Mixer comes before the layer.
        let strip = self.mixer_strip(arena);
        let Some(entity) = strip
            .map_or_else(
                || self.key_target_layer(arena),
                |strip| strip.entity(sequence),
            )
            .and_then(|layer| arena.get_by_id(layer).ok())
        else {
            self.anim_ui.graph.cancel();
            ui.painter().text(
                area.center(),
                Align2::CENTER_CENTER,
                match strip {
                    Some(strip) => {
                        let name = super::mixer::strip_name(sequence, strip);
                        tr!("mixer-no-keys", name = name)
                    }
                    None => tr!("pick-a-layer-folder-first"),
                },
                theme.text_font(TextRole::Caption),
                theme.text_muted(),
            );
            return true;
        };
        let frame = self.doc().map_or(0, |doc| doc.frame);
        let primary = entity.id();
        let actor = self.active_figure(arena).filter(|_| strip.is_none());
        let title = strip.map(|strip| super::mixer::strip_name(sequence, strip));
        let mut inner = crate::panels::child(ui, area, "timeline-graph");
        let graph = &mut self.anim_ui.graph;
        graph.title = title;
        let rig = graph.picker.sync(arena, primary, actor, self.figure_joint);
        if let Some(rig) = &rig
            && let Some(index) = graph.picker.show(&mut inner, area, rig, theme)
        {
            self.figure_joint = Some(index);
        }
        let joint = rig
            .as_ref()
            .and_then(|rig| rig.joint(graph.picker.selected?, self.figure_limits));
        let Some(mut source) = Source::for_graph(
            arena,
            sequence,
            picture,
            primary,
            frame,
            graph.channel,
            joint,
        ) else {
            graph.cancel();
            return true;
        };
        let layer = source.entity.id();
        let world = source.world;
        let target = Target {
            picture,
            primary,
            layer,
            rate: sequence.rate,
            length: source.length,
            world,
            joint: joint.map(|j| (j.model, j.revision, j.index)),
        };
        if graph.target.as_ref() != Some(&target)
            || source.channel >= source.channels().len()
            || (graph.last_frame.is_none() && source.keys().is_empty())
        {
            graph.target = Some(target);
            source.channel = source.first_keyed();
            graph.choose(source);
        }
        let exposures = world.is_some() && anim::is_animation_folder(arena, layer);
        let action = graph.show(&mut inner, area, source, theme);
        let camera = source.camera;
        let changed = action.edit.is_some_and(|edit| Self::apply(cx, edit));
        if changed && camera {
            self.camera_pending = None;
        }
        if (changed || action.frame.is_some())
            && let Some(doc) = self.doc_mut()
        {
            doc.playing = None;
            // The selected curve must remain selected even when its
            // layer belongs to a cel that is hidden at the new frame.
            if let Some(frame) = action.frame {
                if exposures {
                    self.go_to_frame(&cx.world.arena, i64::from(frame));
                } else {
                    doc.frame = frame;
                }
            }
        }
        true
    }
}
