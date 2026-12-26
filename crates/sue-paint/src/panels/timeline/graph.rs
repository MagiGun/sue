//! A timeline view for the selected layer or camera. Drag previews live
//! only in this palette. The document receives one transaction on release.

mod controls;
mod input;
#[cfg(test)]
mod tests;
mod view;

use egui::{Align2, Pos2, Rect, Ui, pos2, vec2};
use sue_core::{Arena, Entity, EntityId, Rate, Time};
use sue_model::{Animation, Curve, Interpolation, Key, picture};
use sue_wm::ui::{self as wm_ui, Density, Space, TextRole};
use sue_wm::{AppletContext, Theme};

use super::Edit;
use crate::anim::motion::graph::{self, Drag, Side};
use crate::anim::motion::{self, Ease};
use crate::studio::SuePaint;
use crate::{anim, camera, doc, three};
use view::View;

#[derive(Default)]
pub(crate) struct Graph {
    pub(crate) open: bool,
    target: Option<(EntityId, EntityId, Rate, u32, Option<EntityId>)>,
    last_frame: Option<u32>,
    channel: usize,
    view: Option<View>,
    selected: Option<Pick>,
    pending: Option<Pending>,
    scrubbing: bool,
    cancelled: bool,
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
    locked: bool,
    channel: usize,
}

impl<'a> Source<'a> {
    /// A 3D layer has a camera inside the layer as well as its placement
    /// on the canvas. In a world the camera lives on a separate layer,
    /// and a member shows its world placement alongside its 2D motion.
    fn channels(self) -> &'static [&'static str] {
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
        if self.camera {
            &camera::VALUES
        } else if self.world.is_some() {
            &MEMBER
        } else if three::world::is_camera(self.entity) {
            &LAYER_3D
        } else if self.entity.class() == three::CLASS {
            &LAYER_3D[..14]
        } else {
            &motion::VALUES
        }
    }

    fn first_keyed(self) -> usize {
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

    fn name(self) -> &'static str {
        self.channels()[self.channel]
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
            | three::OBJECT_SCALE => 100.0,
            camera::ANGLE => 1.0_f64.to_degrees(),
            _ => 1.0,
        }
    }

    fn suffix(self) -> &'static str {
        match self.name() {
            motion::SCALE
            | camera::SCALE
            | motion::OPACITY
            | camera::OPACITY
            | three::MANGA
            | three::OBJECT_SCALE => "%",
            camera::ANGLE
            | motion::ROTATION
            | three::YAW
            | three::PITCH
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

    fn bounded(self, value: f64) -> f64 {
        match self.name() {
            motion::OPACITY | camera::OPACITY | three::MANGA => value.clamp(0.0, 1.0),
            three::PITCH => value.clamp(-89.0, 89.0),
            three::DISTANCE => value.max(0.5),
            three::FOV => value.clamp(5.0, 150.0),
            three::OBJECT_SCALE => value.clamp(
                f64::from(*three::Placement::SCALES.start()),
                f64::from(*three::Placement::SCALES.end()),
            ),
            camera::SCALE => value.max(0.01),
            motion::SCALE => value.max(0.001),
            _ => value,
        }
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
        if self.locked || !point.into_iter().all(f64::is_finite) {
            return None;
        }
        let key = self.keys()[pick.index(self.keys())?];
        let value = point[1] / self.multiplier();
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
                value: self.bounded(value),
            })
        }
    }

    fn add(self, point: [f64; 2], action: &mut Action) -> Option<Pick> {
        let frame = self.snap(point[0]);
        let time = self.time(frame);
        let value = self.bounded(point[1] / self.multiplier());
        if self.locked || !value.is_finite() {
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
                    Ease::Smooth,
                )
            });
        }
        action.frame = Some(frame);
        Some(pick)
    }

    fn delete(self, pick: Pick) -> Option<Edit> {
        if self.locked {
            return None;
        }
        if self.camera {
            camera::delete_value_key(self.arena, self.entity.id(), self.name(), pick.time)
        } else {
            motion::delete_key(self.arena, self.entity.id(), pick.time, Some(self.name()))
        }
    }
}

impl Graph {
    pub(crate) fn set_open(&mut self, open: bool) {
        self.open = open;
        self.last_frame = None;
        self.cancel();
    }

    fn cancel(&mut self) {
        self.pending = None;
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
        if source.locked || self.cancelled {
            return;
        }
        action.edit = graph::edit(source.arena, source.entity.id(), source.name(), drag);
        if action.edit.is_some()
            && let Drag::Key { to, .. } = drag
        {
            self.selected = Some(Pick::key(to));
            action.frame = Some(source.snap(to.frame(source.rate) as f64));
        }
    }

    fn show(&mut self, ui: &mut Ui, area: Rect, mut source: Source<'_>, theme: &Theme) -> Action {
        let mut action = Action::default();
        let keys = source.keys();
        if let Some(pick) = self.selected
            && source.point(keys, pick).is_none()
        {
            self.selected = pick.index(keys).map(|_| Pick::key(pick.time));
        }
        let at = Pick::key(source.time(source.frame));
        if (self.selected.is_none() || self.last_frame != Some(source.frame))
            && self.pending.is_none()
            && self.selected.is_none_or(|pick| pick.time != at.time)
            && at.index(keys).is_some()
        {
            self.selected = Some(at);
        }
        self.last_frame = Some(source.frame);
        if !ui.input(|input| input.pointer.primary_down() || input.pointer.primary_released()) {
            self.cancelled = false;
            self.pending = None;
            self.scrubbing = false;
        }
        if self
            .pending
            .is_some_and(|pending| pending.revision != source.entity.revision() || source.locked)
            || ((self.pending.is_some() || self.scrubbing)
                && ui.input(|i| i.key_pressed(egui::Key::Escape)))
        {
            self.cancel();
        }
        let mut inner = crate::panels::child(ui, area, "timeline-graph");
        let plot = self.controls(&mut inner, area, &mut source, &mut action, theme);
        if plot.width() <= 24.0 || plot.height() <= 16.0 {
            self.cancel();
            return action;
        }
        let mut view = self.view.unwrap_or_else(|| View::fit(source));
        self.input(
            &mut inner,
            (area, plot),
            &mut view,
            source,
            &mut action,
            theme,
        );
        self.view = Some(view);
        let drag = self.pending.and_then(|pending| pending.drag);
        let preview = drag.and_then(|drag| graph::preview(source.entity, source.name(), drag));
        let curve = preview.as_ref().or_else(|| source.curve());
        let selected = match drag {
            Some(Drag::Key { to, .. }) => Some(Pick::key(to)),
            _ => self.selected,
        };
        view.paint(&inner, plot, source, curve, selected, theme);
        action
    }
}

impl SuePaint {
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
        let Some(entity) = self
            .key_target_layer(arena)
            .and_then(|layer| arena.get_by_id(layer).ok())
        else {
            self.anim_ui.graph.cancel();
            ui.painter().text(
                area.center(),
                Align2::CENTER_CENTER,
                tr!("pick-a-layer-folder-first"),
                theme.text_font(TextRole::Caption),
                theme.text_muted(),
            );
            return true;
        };
        let frame = self.doc().map_or(0, |doc| doc.frame);
        let layer = entity.id();
        let world = three::world::owner(arena, layer);
        let locked = picture::is_locked(entity)
            || world.is_some_and(|id| !three::scene::editable(arena, id))
            || anim::track_for_layer(arena, sequence, layer)
                .is_some_and(|index| sequence.tracks[index].locked)
            || anim::setup::track_of_layer(sequence, layer)
                .is_some_and(|index| sequence.tracks[index].locked)
            || doc::folders_around(arena, layer)
                .into_iter()
                .any(|folder| arena.get_by_id(folder).is_ok_and(picture::is_locked));
        let graph = &mut self.anim_ui.graph;
        let mut source = Source {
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
            locked,
            channel: graph.channel,
        };
        let target = (picture, layer, sequence.rate, source.length, source.world);
        if graph.target != Some(target)
            || source.channel >= source.channels().len()
            || (graph.last_frame.is_none() && source.keys().is_empty())
        {
            graph.target = Some(target);
            source.channel = source.first_keyed();
            graph.choose(source);
        }
        let exposures = world.is_some() && anim::is_animation_folder(arena, layer);
        let action = graph.show(ui, area, source, theme);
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
