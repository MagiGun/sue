//! World Space selection stays on the camera while arranging the scene.
//! To paint, select the original layer. The canvas isolates that source
//! without changing anything that another view or an export can see.

mod cels;
mod lighting;
#[cfg(test)]
mod live_tests;
mod shots;
mod stage;
mod strip;

use super::{Gesture, SuePaint};
use crate::anim::{motion, setup};
use crate::panels::tool_property::world::{Action, CelAction};
use crate::three::Placement;
use crate::three::world;
use crate::tools::Tool;
use egui::{Rect, Ui};
pub(crate) use stage::Arrange;
use sue_core::{Arena, EntityId};
use sue_wm::ui::{self, Density, Space};
use sue_wm::{AppletContext, Theme};

/// Whether a still of `picture` depends on where its timeline is.
fn shows_a_frame(arena: &Arena, picture: EntityId) -> bool {
    crate::anim::timeline(arena, picture).is_some()
        && sue_model::picture::layers(arena, picture)
            .into_iter()
            .any(|id| crate::three::is_3d(arena, id) || crate::movie::of_layer(arena, id).is_some())
}

impl SuePaint {
    /// Raster exports of a keyed camera or a movie use the playhead. Build
    /// the clean view from the timeline, never from an isolated plane, a
    /// drag preview or the guide currently shown by the canvas.
    pub(super) fn flatten_picture_export(
        &self,
        arena: &Arena,
        picture: EntityId,
        options: crate::composite::RenderOptions,
    ) -> Option<sue_core::RasterTile2D> {
        Self::picture_at_frame(arena, picture, options, self.playhead_of(picture))
    }

    /// The frame an export of one picture shows, when it depends on it.
    pub(super) fn export_frame(&self, arena: &Arena, picture: EntityId) -> Option<u32> {
        shows_a_frame(arena, picture).then(|| self.playhead_of(picture))
    }

    fn playhead_of(&self, picture: EntityId) -> u32 {
        self.doc()
            .filter(|doc| doc.picture == picture)
            .or_else(|| self.docs.iter().find(|doc| doc.picture == picture))
            .map_or(0, |doc| doc.frame)
    }

    pub(crate) fn picture_at_frame(
        arena: &Arena,
        picture: EntityId,
        options: crate::composite::RenderOptions,
        frame: u32,
    ) -> Option<sue_core::RasterTile2D> {
        let view = if shows_a_frame(arena, picture) {
            Some(crate::anim::frame_view(
                arena,
                picture,
                frame,
                None,
                Some(false),
            )?)
        } else {
            None
        };
        crate::composite::flatten_view(arena, picture, options, view.as_ref())
    }

    pub(crate) fn world_canvas_state(
        &self,
        arena: &Arena,
    ) -> (
        Option<EntityId>,
        Option<(EntityId, crate::three::Placement)>,
    ) {
        let Some(layer) = self.layer() else {
            return (None, None);
        };
        let edit = world::owner(arena, layer)
            .filter(|_| {
                (self.extras.world.projected != Some(layer) || world::is_live_plane(arena, layer))
                    && self.world_source(arena, layer) == Some(layer)
            })
            .map(|_| layer);
        if let Some(Gesture::World(drag)) = &self.gesture
            && drag.world == layer
            && drag.at != drag.base
        {
            return (None, Some((drag.member, drag.at)));
        }
        let draft = self
            .extras
            .world
            .preview()
            .filter(|(member, _)| crate::three::world::owner(arena, *member) == Some(layer));
        (edit, draft)
    }

    pub(crate) fn show_world_guide(&self, arena: &Arena, edit: Option<EntityId>) -> bool {
        !self.extras.world.hide_guide && edit.is_some_and(|id| !crate::three::is_3d(arena, id))
    }

    pub(crate) fn static_world_view(&self, arena: &Arena) -> Option<crate::composite::FrameView> {
        let (world_edit, world_place) = self.world_canvas_state(arena);
        let light = self.world_light_preview(arena);
        if world_edit.is_none() && world_place.is_none() && light.is_none() {
            return None;
        }
        let views_3d = self
            .world_preview_camera(arena, world_place)
            .into_iter()
            .collect();
        Some(crate::composite::FrameView {
            views_3d,
            world_lights: light.into_iter().collect(),
            world_edit,
            world_guide: self.show_world_guide(arena, world_edit),
            world_place,
            ..Default::default()
        })
    }
    pub(crate) fn world_preview_camera(
        &self,
        arena: &Arena,
        draft: Option<(EntityId, Placement)>,
    ) -> Option<(EntityId, crate::three::View3D)> {
        let id = world::owner(arena, draft?.0)?;
        let view = self.view3d_now(arena, id)?;
        let size = crate::doc::raster(arena, id)?;
        Some((
            id,
            crate::three::Quick::view(&view, [size.width(), size.height()]),
        ))
    }

    pub(crate) fn world_for_selection(&self, arena: &Arena) -> Option<EntityId> {
        let picture = self.picture()?;
        if let Some(layer) = self.layer() {
            if world::is_world(arena, layer) {
                return Some(layer);
            }
            if let Some(owner) = world::owner(arena, layer) {
                return Some(owner);
            }
        }
        // Avoid silently assigning a layer to the wrong camera. When
        // there are several, the camera inspector offers Add layer.
        let mut cameras = sue_model::picture::layers(arena, picture)
            .into_iter()
            .filter(|id| world::is_world(arena, *id));
        let first = cameras.next()?;
        cameras.next().is_none().then_some(first)
    }

    pub(crate) fn focus_world(&mut self, arena: &Arena, world: EntityId, member: Option<EntityId>) {
        // Remember which child was being edited without changing the
        // camera selection or the root used for placement.
        if let Some(source) = self.layer()
            && world::owner(arena, source) == Some(world)
            && world::is_live_plane(arena, source)
        {
            self.extras.world.last_live = Some(source);
        }
        self.pick_layers(arena, &[world], crate::select::Op::Replace);
        self.extras.world.selected = member.map(|id| world::member(arena, id));
        self.extras.world.projected = None;
        self.extras.world.ink_map = None;
        self.pose_controls.arrange_world();
        self.surface_tool.move_objects = false;
        self.surface_tool.paint = false;
        self.figure_joint = None;
        self.toolbox.pick(Tool::Operation);
        self.toolbox.pick_sub(Tool::Operation, 0);
        // Tool Property is modal on phones. After attaching or returning,
        // leave the selected member's editing controls in reach.
        if member.is_some() && self.touch.handheld {
            self.touch.fullscreen = false;
            self.sheet = None;
        } else {
            self.show_palette(crate::dock::Palette::ToolProperty);
        }
    }

    pub(crate) fn enter_world(&mut self, cx: &mut AppletContext<'_>) {
        // Typing temporarily clears the source raster. Restore and commit it
        // before asking the camera to draw the source again.
        self.finish_typing(cx);
        let Some(world) = self.world_for_selection(&cx.world.arena) else {
            return;
        };
        let layer = self
            .layer()
            .filter(|id| world::owner(&cx.world.arena, *id) == Some(world));
        self.focus_world(&cx.world.arena, world, layer);
    }

    pub(crate) fn new_world(&mut self, cx: &mut AppletContext<'_>) {
        let Some(pic) = self.picture() else {
            return;
        };
        match world::create(&cx.world.arena, pic, self.layer()) {
            Ok((edit, world)) => {
                if Self::apply(
                    cx,
                    setup::with_layer_track(&cx.world.arena, pic, world, edit),
                ) {
                    self.focus_world(&cx.world.arena, world, None);
                }
            }
            Err(e) => cx.fail(e),
        }
    }

    fn edit_source(&mut self, arena: &Arena, member: EntityId) {
        self.extras.world.projected = None;
        self.extras.world.ink_map = None;
        self.extras.world.selected = Some(world::member(arena, member));
        self.pick_layers(arena, &[member], crate::select::Op::Replace);
        self.figure_joint = None;
        self.sheet = None;
        if world::is_live_plane(arena, member) {
            self.extras.world.last_live = Some(member);
            if crate::doc::is_folder(arena, world::member(arena, member)) {
                self.reveal_layer_row(arena);
            }
            if arena
                .get_by_id(member)
                .is_ok_and(|layer| layer.class() == crate::doc::TEXT)
            {
                self.toolbox.pick(Tool::Text);
                self.toolbox.pick_sub(Tool::Text, 0);
            } else if !arena.get_by_id(member).is_ok_and(|layer| {
                matches!(
                    layer.class(),
                    sue_model::class::LAYER | sue_model::class::IMAGE
                )
            }) {
                self.toolbox.pick(Tool::Operation);
                self.toolbox.pick_sub(Tool::Operation, 0);
            } else if !self.toolbox.tool().paints() {
                self.toolbox.pick(Tool::Pen);
            }
        } else if crate::three::is_3d(arena, member) {
            self.toolbox.pick(Tool::Operation);
            self.toolbox.pick_sub(Tool::Operation, 0);
        } else if !self.toolbox.tool().paints() {
            self.toolbox.pick(Tool::Pen);
        }
    }

    pub(crate) fn attach_to_world(&mut self, cx: &mut AppletContext<'_>) {
        if let Some(member) = self.layer() {
            self.world_action(cx, Action::Attach(member));
        }
    }

    pub(crate) fn world_action(&mut self, cx: &mut AppletContext<'_>, action: Action) {
        self.finish_typing(cx);
        let arena = &cx.world.arena;
        let (Some(pic), Some(id)) = (self.picture(), self.world_for_selection(arena)) else {
            return;
        };
        if !crate::three::scene::editable(arena, id) {
            return;
        }
        let change = match action {
            Action::AddPlane | Action::AddObject(_) => {
                let plane = matches!(action, Action::AddPlane);
                let lens = self.view3d_now(arena, id).unwrap_or_else(world::home);
                let added = match action {
                    Action::AddObject(kind) => {
                        world::add_object_in_view(arena, pic, id, kind, &lens)
                    }
                    _ => world::add_plane_in_view(arena, pic, id, &lens),
                };
                match added {
                    Ok((edit, member)) => {
                        if Self::apply(
                            cx,
                            setup::with_layer_track(&cx.world.arena, pic, member, edit),
                        ) {
                            if plane {
                                self.edit_source(&cx.world.arena, member);
                            } else {
                                self.extras.world.selected = Some(member);
                            }
                        }
                    }
                    Err(e) => cx.fail(e),
                }
                return;
            }
            Action::Attach(member) => {
                match world::attach(arena, pic, id, member) {
                    Ok(edit) => {
                        if Self::apply(
                            cx,
                            setup::with_layer_track(&cx.world.arena, pic, member, edit),
                        ) {
                            self.focus_world(&cx.world.arena, id, Some(member));
                        }
                    }
                    Err(e) => cx.fail(e),
                }
                return;
            }
            Action::Cel(member, action) => {
                self.world_cel_action(cx, id, member, action);
                return;
            }
            Action::Edit(target) | Action::Draw(target) => {
                let member = world::member(arena, target);
                let live = world::is_live_plane(arena, member);
                let draw = matches!(action, Action::Draw(_));
                if world::owner(arena, member) != Some(id)
                    || (draw && (live || crate::three::is_3d(arena, member)))
                {
                    return;
                }
                if crate::anim::is_animation_folder(arena, member) {
                    let mode = if draw {
                        CelAction::Draw
                    } else {
                        CelAction::Flat
                    };
                    self.world_cel_action(cx, id, member, mode);
                    return;
                }
                let source = if live && target == member {
                    self.extras
                        .world
                        .last_live
                        .filter(|&previous| {
                            world::owner(arena, previous) == Some(id)
                                && world::member(arena, previous) == member
                        })
                        .unwrap_or(member)
                } else {
                    target
                };
                self.edit_source(arena, source);
                if draw {
                    self.extras.world.projected = Some(member);
                    self.prepare_world_input(arena);
                }
                return;
            }
            Action::Frame(member) => {
                let member = world::member(arena, member);
                let Some(base) = self.view3d_now(arena, id) else {
                    return;
                };
                let frame = self.stage_frame(arena);
                let Some(at) = world::resolved(arena, id, member, frame.as_ref()) else {
                    return;
                };
                match world::fit_at_frame(arena, id, member, &base, at, frame.as_ref()) {
                    Ok(view) => {
                        if let Some(doc) = self.doc() {
                            let flat = self.layer().filter(|&layer| {
                                world::member(arena, layer) == member
                                    && self.world_source(arena, layer) == Some(layer)
                                    && self.extras.world.projected.is_none()
                            });
                            self.extras.world.back =
                                Some(crate::panels::tool_property::world::Previous {
                                    world: id,
                                    frame: doc.frame,
                                    key: self.camera_time_3d(arena, id),
                                    camera: base,
                                    window: doc.view,
                                    flat,
                                });
                            if let Some(layer) = flat {
                                if world::is_live_plane(arena, member) {
                                    // A live source must never use the projected
                                    // raster brush just to preview a framing.
                                    self.focus_world(arena, id, Some(member));
                                } else {
                                    self.extras.world.projected = Some(layer);
                                }
                            }
                        }
                        if view != base {
                            self.commit_world_view(cx, id, view);
                        }
                        self.fit_world_window(&cx.world.arena);
                    }
                    Err(error) => cx.fail(error),
                }
                return;
            }
            Action::Back => {
                let frame = self.doc().map_or(0, |d| d.frame);
                let key = self.camera_time_3d(arena, id);
                if let Some(prev) = self
                    .extras
                    .world
                    .back
                    .take()
                    .filter(|p| p.world == id && p.frame == frame && p.key == key)
                {
                    if self.view3d_now(arena, id) != Some(prev.camera) {
                        self.commit_world_view(cx, id, prev.camera);
                    }
                    if let Some(doc) = self.doc_mut() {
                        doc.view = prev.window;
                    }
                    let arena = &cx.world.arena;
                    if let Some(layer) = prev.flat
                        && self.layer() == Some(id)
                        && world::owner(arena, layer) == Some(id)
                        && world::is_live_plane(arena, layer)
                        && self.extras.world.selected == Some(world::member(arena, layer))
                    {
                        self.edit_source(arena, layer);
                    } else if prev.flat.is_some() && prev.flat == self.layer() {
                        self.extras.world.projected = None;
                        self.extras.world.ink_map = None;
                    }
                }
                return;
            }
            Action::PlaneFacing(member, mode) => {
                world::set_plane_facing(arena, id, world::member(arena, member), mode)
            }
            Action::Align(member) => {
                let member = world::member(arena, member);
                let (Some(view), Some(basis)) = (
                    self.view3d_now(arena, id),
                    world::placement_frame(arena, id, member, self.stage_frame(arena).as_ref()),
                ) else {
                    return;
                };
                let Some(aligned) = basis.to_local(world::face_viewer(&view, basis.displayed))
                else {
                    return cx.fail(tr!("world-parent-missing"));
                };
                self.place_world(cx, id, member, aligned, false, true);
                return;
            }
            Action::Arrange(mode) => {
                self.pose_controls.arrange_world();
                self.extras.world.mode = mode;
                return;
            }
            Action::Poses(member) | Action::StepPose(member, _) => {
                if self.active_figure(arena) == Some(member) {
                    self.run(
                        match action {
                            Action::StepPose(_, false) => "figure.key.previous",
                            Action::StepPose(_, true) => "figure.key.next",
                            _ => "figure.library",
                        },
                        cx,
                    );
                }
                return;
            }
            Action::KeyFigure(member) => {
                if self.active_figure(arena) == Some(member) {
                    self.key_figure(cx);
                }
                return;
            }
            Action::KeyMember(member) => {
                if crate::anim::timeline(arena, pic).is_none() {
                    self.run("anim.timeline.new", cx);
                } else if let Some(at) = self.world_at(arena, member) {
                    self.place_world(cx, id, member, at, true, false);
                }
                return;
            }
            Action::Place(member, at) => {
                self.place_world(cx, id, member, at, false, false);
                return;
            }
            Action::Bind(member, parent, snap) => {
                let member = world::member(arena, member);
                let frame = self.stage_frame(arena);
                if snap {
                    world::snap(arena, id, member, parent, frame.as_ref())
                } else {
                    world::bind(arena, id, member, parent, frame.as_ref())
                }
            }
            Action::Release(member) => world::release(
                arena,
                id,
                world::member(arena, member),
                self.stage_frame(arena).as_ref(),
            ),
            Action::Detach(member) => world::detach(arena, id, world::member(arena, member)),
            Action::Facing(on) => world::set_facing(arena, id, on),
            Action::Lighting(request) => {
                self.commit_world_light(cx, id, request);
                return;
            }
            Action::Shot(request) => {
                self.apply_shot(cx, id, request);
                return;
            }
            Action::Key => {
                if crate::anim::timeline(arena, pic).is_none() {
                    self.run("anim.timeline.new", cx);
                } else if let (Some(time), Some(view)) =
                    (self.timeline_time_3d(arena), self.view3d_now(arena, id))
                {
                    let edit =
                        motion::key_camera(arena, id, time, &view, self.extras.world.shots.ease());
                    Self::apply(cx, setup::with_layer_track(arena, pic, id, edit));
                } else {
                    cx.notify(tr!("world-timeline-off"));
                }
                return;
            }
            Action::Home => {
                let Some(base) = self.view3d_now(arena, id) else {
                    return;
                };
                let view = crate::three::scene::Match::Camera.apply(world::home(), base);
                if view == base {
                    return;
                }
                self.commit_world_view(cx, id, view);
                return;
            }
        };
        match change {
            Ok(edit) => {
                Self::apply(cx, edit);
            }
            Err(e) => cx.fail(e),
        }
    }

    fn fit_world_window(&mut self, arena: &Arena) {
        let viewport = self.viewport;
        if let Some(doc) = self.doc_mut()
            && let Some(size) = arena
                .get_by_id(doc.picture)
                .ok()
                .and_then(sue_model::picture::size)
        {
            doc.view.fit(viewport, size);
        }
    }

    fn world_at(&self, arena: &Arena, member: EntityId) -> Option<Placement> {
        let member = world::member(arena, member);
        self.timeline_time_3d(arena)
            .and_then(|time| motion::placement_at(arena, member, time))
            .or_else(|| arena.get_by_id(member).ok().map(Placement::of))
    }

    fn place_world(
        &mut self,
        cx: &mut AppletContext<'_>,
        world: EntityId,
        member: EntityId,
        at: Placement,
        key: bool,
        align: bool,
    ) {
        let arena = &cx.world.arena;
        let member = world::member(arena, member);
        let mut edit = match world::place(arena, world, member, &at) {
            Ok(edit) => edit,
            Err(error) => {
                cx.fail(error);
                return;
            }
        };
        let keyed = key || arena.get_by_id(member).is_ok_and(motion::keyframes_on);
        if keyed && let Some(time) = self.movement_time_3d(arena, member) {
            edit = motion::key_placement(arena, member, time, &at, motion::Ease::Smooth);
        } else if key {
            cx.notify(tr!("world-timeline-off"));
            return;
        }
        if align && world::faces_camera(arena, world, member) {
            match world::set_plane_facing(arena, world, member, Some(false)) {
                Ok(fixed) => edit = edit.then(fixed),
                Err(e) => {
                    cx.fail(e);
                    return;
                }
            }
        }
        if let Some(pic) = self.picture() {
            Self::apply(cx, setup::with_layer_track(arena, pic, member, edit));
        }
    }

    pub(crate) fn commit_world_view(
        &mut self,
        cx: &mut AppletContext<'_>,
        id: EntityId,
        view: crate::three::View3D,
    ) {
        let arena = &cx.world.arena;
        if !world::is_world(arena, id) || !crate::three::scene::editable(arena, id) {
            return;
        }
        if let Some(time) = self.camera_time_3d(arena, id) {
            Self::apply(
                cx,
                crate::anim::motion::key_camera(
                    arena,
                    id,
                    time,
                    &view,
                    self.extras.world.shots.ease(),
                ),
            );
        } else if let Some(edit) = crate::three::set_view(arena, id, &view, &tr!("move-camera")) {
            Self::apply(cx, edit);
        }
    }

    pub(crate) fn world_return_ui(
        &mut self,
        ui: &Ui,
        viewport: Rect,
        cx: &mut AppletContext<'_>,
        theme: &Theme,
    ) {
        if !self
            .layer()
            .is_some_and(|id| world::owner(&cx.world.arena, id).is_some())
            || self.gesture.is_some()
            || self.transform.is_some()
            || self.warp.is_some()
            || self.files.dialog_open()
            || self.dialog.is_some()
            || self.doc().is_some_and(|doc| doc.playing.is_some())
        {
            return;
        }
        let gap = theme.space(Space::P8);
        let room = viewport.shrink(if self.ruler_bar {
            theme.space(Space::P32)
        } else {
            gap
        });
        let label = tr!("world-return");
        let button = ui::button("world-return", &label);
        let size = button.size(ui.painter(), theme, Density::of(ui));
        if size.x > room.width() || size.y > room.height() {
            return;
        }
        let rect = Rect::from_min_size(room.right_top() - egui::Vec2::X * size.x, size);
        crate::launchers::note(ui.ctx(), rect);
        if self.layer().is_some_and(|id| {
            self.extras.world.projected != Some(id)
                && !crate::three::is_3d(&cx.world.arena, id)
                && self.world_source(&cx.world.arena, id) == Some(id)
        }) {
            let name = tr!("world-guide");
            let hint = tr!("world-guide-help");
            let guide =
                ui::toggle_button("world-guide", &name, !self.extras.world.hide_guide).hint(&hint);
            let size = guide.size(ui.painter(), theme, Density::of(ui));
            let mut at = rect.left_top() - egui::Vec2::X * (gap + size.x);
            if at.x < room.left() {
                at = rect.right_bottom() + egui::vec2(-size.x, gap);
            }
            let slot = Rect::from_min_size(at, size);
            if room.contains_rect(slot) {
                crate::launchers::note(ui.ctx(), slot);
                if guide.show_at(ui, slot, theme).clicked() {
                    self.extras.world.hide_guide ^= true;
                }
            }
        }
        if button.show_at(ui, rect, theme).clicked() {
            self.enter_world(cx);
        }
    }
}
