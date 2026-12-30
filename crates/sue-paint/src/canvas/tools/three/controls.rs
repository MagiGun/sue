//! The Object tool's compact figure controls. Pose and camera gestures
//! stay separate even when the model fills the entire canvas.

use egui::{Pos2, Rect, Sense, StrokeKind, Ui, Vec2, vec2};
use sue_core::EntityId;
use sue_wm::icons::Icon;
use sue_wm::ui::{self, Radius, TextRole};
use sue_wm::{AppletContext, Theme};

use super::FigureSight;
use super::camera;
use super::rig::Hit;
use crate::canvas::stage::{CameraBar, Stage};
use crate::figure;
use crate::launchers::{Button, Slot, touch::Kind};
use crate::studio::{Gesture, SuePaint};
use crate::studio_mode::PoseKey;
use crate::tools::{PICKS_3D, Tool};
use crate::view::{View, ZOOM_RANGE};

pub(crate) struct PoseControls {
    pub(crate) show_camera_bar: bool,
    camera: Option<(EntityId, u8)>,
    strip_press: Option<StripPress>,
    camera_menu: Option<EntityId>,
    // Each open tab has a unique canvas key, even for a second view
    // of the same picture. No return position crosses tab boundaries.
    previous: std::collections::HashMap<u64, View>,
    pub(super) parts: Option<(EntityId, Vec<usize>)>,
}

impl Default for PoseControls {
    fn default() -> Self {
        Self {
            show_camera_bar: true,
            camera: None,
            strip_press: None,
            camera_menu: None,
            previous: Default::default(),
            parts: None,
        }
    }
}

/// A handle below the canvas never enters the canvas contact list.
/// Keep its own contact so a different finger lifting cannot cancel it.
#[derive(Clone, Copy)]
struct StripPress {
    origin: Pos2,
    contact: Option<(egui::TouchDeviceId, egui::TouchId)>,
}

impl StripPress {
    fn read(input: &egui::InputState, strip: Rect) -> Option<Self> {
        let origin = input
            .pointer
            .press_origin()
            .filter(|p| strip.contains(*p))?;
        let contact = input.events.iter().find_map(|event| match event {
            egui::Event::Touch {
                device_id,
                id,
                phase: egui::TouchPhase::Start,
                pos,
                ..
            } if *pos == origin => Some((*device_id, *id)),
            _ => None,
        });
        let press = Self { origin, contact };
        (!press.lost(input, true)).then_some(press)
    }

    fn lost(self, input: &egui::InputState, starting: bool) -> bool {
        // A normal touch lift can also send PointerGone, after release.
        // A cancellation can send it alone, before a late pen release.
        let mut released = false;
        for event in &input.events {
            match event {
                egui::Event::Touch {
                    device_id,
                    id,
                    phase: egui::TouchPhase::Cancel,
                    ..
                } if self.contact == Some((*device_id, *id)) => return true,
                egui::Event::PointerGone if !released => return true,
                egui::Event::PointerButton {
                    button: egui::PointerButton::Primary,
                    pressed,
                    ..
                } if !released => {
                    if *pressed && !starting {
                        return true;
                    }
                    released = !*pressed;
                }
                _ => {}
            }
        }
        !released && !input.pointer.primary_down()
    }
}

impl PoseControls {
    pub(crate) fn arrange_world(&mut self) {
        self.camera = None;
    }

    pub(crate) fn camera(&self, layer: EntityId) -> Option<u8> {
        self.camera
            .filter(|(id, _)| *id == layer)
            .map(|(_, mode)| mode)
    }

    fn switch_view(&mut self, tab: u64, view: &mut View, focus: Option<View>) {
        if let Some(focused) = focus {
            self.previous.entry(tab).or_insert(*view);
            *view = focused;
        } else if let Some(previous) = self.previous.remove(&tab) {
            *view = previous;
        }
    }

    fn next(&self, model: EntityId, chosen: Option<usize>) -> Option<usize> {
        let (id, parts) = self.parts.as_ref()?;
        if model != *id || parts.len() < 2 {
            return None;
        }
        let current = chosen?;
        let index = parts.iter().position(|part| *part == current)?;
        Some(parts[(index + 1) % parts.len()])
    }
}

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
enum Action {
    Pose,
    Camera,
    Library,
    Key(PoseKey),
    Views,
    Orbit,
    Pan,
    Dolly,
    Look,
    Fly,
    Reset,
    Cycle,
    Focus,
    Restore,
    Pin,
    Left,
    Right,
    /// What Clip Studio's object launcher has: the pose mirrored, the
    /// pose let go, the figure put on the ground.
    Flip,
    Straight,
    Ground,
}

enum Control {
    Pick(Action),
    Camera(camera::Change),
}

const WORLD_CAMERA: [Action; 6] = [
    Action::Orbit,
    Action::Pan,
    Action::Dolly,
    Action::Look,
    Action::Fly,
    Action::Reset,
];
const CAMERA: [Action; 4] = [Action::Orbit, Action::Pan, Action::Dolly, Action::Reset];

impl Action {
    fn mode(self) -> Option<u8> {
        match self {
            Self::Orbit => Some(0),
            Self::Pan => Some(1),
            Self::Dolly => Some(2),
            Self::Look => Some(3),
            Self::Fly => Some(4),
            _ => None,
        }
    }

    fn id(self) -> &'static str {
        match self {
            Self::Pose => "figure.pose",
            Self::Camera => "figure.camera",
            Self::Library => "figure.library",
            Self::Key(_) => "figure.key",
            Self::Views => "figure.views",
            Self::Orbit => "figure.orbit",
            Self::Pan => "figure.pan",
            Self::Dolly => "figure.dolly",
            Self::Look => "world.look",
            Self::Fly => "world.fly",
            Self::Reset => "figure.camera-reset",
            Self::Cycle => "figure.cycle",
            Self::Focus => "figure.focus-hand",
            Self::Restore => "figure.restore-view",
            Self::Pin => "figure.pin",
            Self::Left => "figure.left",
            Self::Right => "figure.right",
            Self::Flip => "figure.flip",
            Self::Straight => "figure.reset",
            Self::Ground => "figure.object.ground",
        }
    }

    fn appearance(self, camera: Option<u8>, pinned: bool) -> (Icon, String, bool) {
        match self {
            Self::Pose => (Icon::ToolOperation, tr!("pose"), camera.is_none()),
            Self::Camera => (Icon::Cube, tr!("camera-view"), camera.is_some()),
            Self::Library => (Icon::MaterialPose, tr!("pose-lib-title"), false),
            Self::Key(state) => (state.icon(), tr!("key-figure"), state.keyed()),
            Self::Views => (Icon::Cube, tr!("views-3d-title"), false),
            Self::Orbit => (Icon::ToolRotateView, tr!("drag-orbit"), camera == Some(0)),
            Self::Pan => (Icon::ToolHand, tr!("drag-pan"), camera == Some(1)),
            Self::Dolly => (Icon::ToolZoom, tr!("drag-zoom"), camera == Some(2)),
            Self::Look => (Icon::ToolRotateView, tr!("world-look"), camera == Some(3)),
            Self::Fly => (Icon::Cube, tr!("world-fly"), camera == Some(4)),
            Self::Reset => (Icon::Reset, tr!("reset"), false),
            Self::Cycle => (Icon::Layers, tr!("pose-pick-next"), false),
            Self::Focus => (Icon::ZoomIn, tr!("pose-focus-hand"), false),
            Self::Restore => (Icon::ZoomOut, tr!("pose-restore-view"), true),
            Self::Pin => (
                Icon::Pin,
                if pinned {
                    tr!("unpin-joint")
                } else {
                    tr!("pin-joint")
                },
                pinned,
            ),
            Self::Left => (Icon::RotateLeft, tr!("pose-swivel-minus"), false),
            Self::Right => (Icon::RotateRight, tr!("pose-swivel-plus"), false),
            Self::Flip => (Icon::FlipHorizontal, tr!("flip-pose"), false),
            Self::Straight => (Icon::Reset, tr!("reset-pose"), false),
            Self::Ground => (Icon::ArrowDown, tr!("put-on-ground"), false),
        }
    }
}

impl SuePaint {
    /// Run before the canvas sees this frame's moves and releases. A
    /// cancelled preview must never become the next pen's undo step.
    pub(crate) fn check_camera_strip(
        &mut self,
        ui: &Ui,
        interrupted: bool,
        cx: &mut AppletContext<'_>,
    ) {
        let Some(press) = self.pose_controls.strip_press else {
            return;
        };
        let lost = interrupted || ui.input(|input| press.lost(input, false));
        if lost || ui.input(|input| input.pointer.primary_released()) {
            self.pose_controls.strip_press = None;
        }
        if lost
            && matches!(self.gesture, Some(Gesture::Orbit { start, grab: None, .. }) if start == press.origin)
        {
            self.cancel_drag_3d(cx);
        }
    }

    /// Reserve a fixed row before fitting the picture. In particular,
    /// a drag starting on a camera handle can never paint the model.
    pub(crate) fn touch_3d_kind(&self, arena: &sue_core::Arena) -> Option<Kind> {
        if self.toolbox.tool() != Tool::Operation
            || self.toolbox.current().mode != 0
            || self.toolbox.current().objects & PICKS_3D == 0
            || self.light_tool
            || self.surface_tool.move_objects
            || self.transform.is_some()
        {
            return None;
        }
        let layer = self.layer()?;
        if !crate::three::scene::editable(arena, layer) {
            return None;
        }
        // World Space has its own six controls and no model of its own.
        let model = crate::three::model_of(arena, layer)?;
        let painting = self.surface_tool.paint && self.surface_tool.model == Some(model);
        if !painting && arena.get_by_id(model).is_ok_and(figure::is_figure) {
            Some(Kind::Figure)
        } else {
            Some(Kind::Camera)
        }
    }

    /// A drag borrows the camera just for its duration. A tap selects
    /// an action, including one reached through More on a narrow screen.
    fn touch_3d_bar(
        &mut self,
        ui: &mut Ui,
        theme: &Theme,
        cx: &mut AppletContext<'_>,
        actions: &[Action],
        camera: Option<u8>,
        pinned: bool,
    ) -> Option<Control> {
        let mut slots = actions
            .iter()
            .map(|action| {
                let (icon, name, on) = action.appearance(camera, pinned);
                Slot::Button(Button::own(action.id(), icon, name).lit(on))
            })
            .collect::<Vec<_>>();
        if self.object_launcher && self.touch.actions?.is(Kind::Camera) {
            slots.extend(self.object_action_slots(cx));
        }
        if self.gesture.is_some() {
            for slot in &mut slots {
                if let Slot::Button(button) = slot {
                    button.enabled = false;
                }
            }
        }
        let band = self.touch.actions.as_mut()?;
        if ui.input(|i| i.pointer.primary_pressed()) && self.gesture.is_none() {
            self.pose_controls.strip_press = ui.input(|i| StripPress::read(i, band.rect));
        }
        let mut change = None;
        let clicked = band.show_with_handles(ui, &slots, theme, |ui, index, response| {
            if let Some(mode) = actions.get(index).and_then(|a| a.mode())
                && let Some(input) = camera::input(ui, mode, response)
                && (!matches!(input, camera::Change::Drag { .. })
                    || self.pose_controls.strip_press.is_some())
            {
                change = Some(input);
            }
        });
        if let Some(change) = change {
            return Some(Control::Camera(change));
        }
        let clicked = clicked?;
        let Some(id) = clicked.strip_prefix("launcher.") else {
            self.run(&clicked, cx);
            return None;
        };
        let action = actions.iter().copied().find(|a| a.id() == id)?;
        Some(if action == Action::Reset {
            Control::Camera(camera::Change::Reset)
        } else {
            Control::Pick(action)
        })
    }

    /// Returns true if the figure controls replace the generic raster
    /// launcher, including while an active gesture hides the buttons.
    pub(in crate::canvas) fn pose_controls_ui(
        &mut self,
        ui: &mut Ui,
        stage: &Stage,
        size: [u32; 2],
        cx: &mut AppletContext<'_>,
        theme: &Theme,
    ) -> bool {
        let viewport = stage.canvas;
        let open_menu = self.pose_controls.camera_menu.take();
        if !self.ready || self.transform.is_some() || self.warp.is_some() || self.light_tool {
            return false;
        }
        let Some(layer) = self.layer() else {
            return false;
        };
        let arena = &cx.world.arena;
        if !crate::three::scene::editable(arena, layer) {
            return false;
        }
        // A control that held keyboard focus before a modal opened must
        // not consume its navigation keys or edit the underlying picture.
        if self.dialog.is_some()
            || self.sheet.is_some()
            || self.files.dialog_open()
            || self.menubar.is_open()
            || self.checking_cels()
        {
            return true;
        }
        let touch = sue_wm::widgets::is_touch(ui.ctx());
        let area = viewport.shrink(if self.ruler_bar { 26.0 } else { 6.0 });
        let object = self.toolbox.tool() == Tool::Operation
            && self.toolbox.current().mode == 0
            && self.toolbox.current().objects & PICKS_3D != 0
            && !self.surface_tool.move_objects
            && !(self.surface_tool.paint
                && self.surface_tool.model == crate::three::model_of(arena, layer));
        let show = self.pose_controls.show_camera_bar;
        if !show && !touch {
            self.pose_controls.camera = None;
        }
        let camera = self.pose_controls.camera(layer);
        // A single direct drag is also useful while painting a material,
        // with another tool active, or on a model without a skeleton.
        let sight = if object {
            self.figure_sight(arena, layer)
        } else {
            None
        };
        let Some(sight) = sight else {
            let world = crate::three::world::is_world(arena, layer);
            if (!touch && !show) || self.hide > 0.8 {
                return false;
            }
            let selected = if world {
                camera
            } else {
                object.then_some(camera.unwrap_or(0))
            };
            let control = if touch && !world {
                if !self.touch.actions.is_some_and(|b| b.is(Kind::Camera)) {
                    return false;
                }
                self.touch_3d_bar(ui, theme, cx, &CAMERA, selected, false)
            } else if self.gesture.is_none() {
                if let Some(rect) = stage.camera_menu.filter(|_| world) {
                    let mut open = open_menu == Some(layer);
                    let picked = stage
                        .density
                        .scope(ui, |ui| camera_menu(ui, rect, selected, &mut open, theme));
                    self.pose_controls.camera_menu = open.then_some(layer);
                    picked
                } else if world {
                    stage.camera.as_ref().and_then(|bar| {
                        let draw = |ui: &Ui| {
                            toolbar(
                                ui,
                                Room::World(bar),
                                &WORLD_CAMERA,
                                selected,
                                false,
                                None,
                                theme,
                            )
                        };
                        if touch {
                            stage.density.scope(ui, |ui| draw(ui))
                        } else {
                            draw(ui)
                        }
                    })
                } else {
                    toolbar(ui, Room::Free(area), &CAMERA, selected, false, None, theme)
                }
            } else {
                None
            };
            match control {
                Some(Control::Camera(change)) => self.apply_camera_control(layer, change, size, cx),
                Some(Control::Pick(action)) if object => {
                    self.pose_controls.camera = action.mode().map(|mode| (layer, mode));
                }
                Some(Control::Pick(_)) if touch && !world => {
                    cx.notify(tr!("model-paint-camera-hint"));
                }
                _ => {}
            }
            if let Some(Gesture::Orbit {
                mode, grab: None, ..
            }) = self.gesture
            {
                draw_caption(ui, area, &camera_caption(mode), theme);
            }
            return object || (touch && !world);
        };
        if !sight.editable {
            return true;
        }
        let rig = if camera.is_none() {
            self.project_rig(&sight, viewport, size, cx)
        } else {
            None
        };
        let pins = cx
            .world
            .arena
            .get_by_id(sight.model)
            .map(figure::pins_of)
            .unwrap_or_default();
        let mut caption = None;
        if let Some(rig) = &rig
            && let Some(doc) = self.doc()
        {
            let view = doc.view;
            let screen =
                |point: Pos2| view.to_screen(viewport, size, point + Vec2::from(sight.offset));
            let hover = self.pointer.and_then(|point| {
                let local = view.to_picture(viewport, size, point) - Vec2::from(sight.offset);
                rig.hit(local)
            });
            let active = match self.gesture {
                Some(Gesture::Pose {
                    how: how @ 3..=5, ..
                }) => Some(Hit::Ring(usize::from(how - 3), [0.0; 3])),
                Some(Gesture::Pose {
                    how: how @ 12..=14, ..
                }) => Some(Hit::Tangent(usize::from(how - 12), [0.0; 3])),
                Some(Gesture::Pose { how: 11, .. }) => Some(Hit::Swivel),
                Some(Gesture::Pose { joint, .. }) => Some(Hit::Part(joint)),
                Some(_) => None,
                None => hover,
            };
            rig.paint_rig(
                &ui.painter().with_clip_rect(viewport),
                screen,
                &pins,
                active,
                theme,
            );
            if hover.is_some() && self.gesture.is_none() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
            }
            caption = rig.caption(active, sight.body.limits_enabled(self.figure_limits));
        }
        if self.hide > 0.8 {
            return true;
        }
        if let Some(Gesture::Orbit {
            mode, grab: None, ..
        }) = self.gesture
        {
            caption = Some(camera_caption(mode));
        } else if let Some(mode) = camera {
            caption = Some(camera_caption(mode));
        }
        if touch || self.gesture.is_some() {
            if let Some(label) = caption.as_deref() {
                draw_caption(ui, area, label, theme);
            }
            if !touch {
                return true;
            }
        }
        let next = self.pose_controls.next(sight.model, self.figure_joint);
        let limb = rig
            .as_ref()
            .and_then(|rig| rig.chosen)
            .and_then(|joint| figure::limb_of(&sight.body, joint));
        let pinned = limb.is_some_and(|limb| pins.contains(&limb[2]));
        let mut commands = Vec::new();
        if touch || show {
            commands.extend([Action::Pose, Action::Camera]);
        }
        if (touch && camera.is_some()) || (!touch && show) {
            commands.extend(CAMERA);
        }
        if camera.is_none()
            && (touch || show)
            && let Some(time) = self.timeline_time_3d(arena)
            && crate::anim::motion::figure::editable(arena, layer)
        {
            let timing = crate::anim::motion::figure::timing(arena, layer, time);
            commands.push(Action::Key(PoseKey::at(timing)));
        }
        let hand = rig
            .as_ref()
            .and_then(|r| hand_of(sight.body.kind, r.chosen?));
        if self
            .doc()
            .is_some_and(|doc| self.pose_controls.previous.contains_key(&doc.gpu_key))
        {
            commands.push(Action::Restore);
        } else if hand.is_some() {
            commands.push(Action::Focus);
        }
        if camera.is_none() {
            if next.is_some() {
                commands.push(Action::Cycle);
            }
            if limb.is_some() {
                commands.extend([Action::Pin, Action::Left, Action::Right]);
            }
            if touch || show {
                commands.push(Action::Library);
            }
        }
        if touch {
            commands.push(Action::Views);
        }
        // Last, so a phone keeps them under More.
        if camera.is_none() && (touch || show) {
            commands.extend([Action::Flip, Action::Ground, Action::Straight]);
        }
        let selected = if touch {
            if !self.touch.actions.is_some_and(|b| b.is(Kind::Figure)) {
                return true;
            }
            self.touch_3d_bar(ui, theme, cx, &commands, camera, pinned)
        } else {
            toolbar(
                ui,
                Room::Free(area),
                &commands,
                camera,
                pinned,
                caption.as_deref(),
                theme,
            )
        };
        let action = match selected {
            None => return true,
            Some(Control::Camera(change)) => {
                self.apply_camera_control(layer, change, size, cx);
                return true;
            }
            Some(Control::Pick(action)) => action,
        };
        match action {
            Action::Pose => self.pose_controls.camera = None,
            Action::Library => self.open_poses(cx),
            Action::Key(_) => self.key_figure(cx),
            Action::Views => self.open_3d_views(cx),
            Action::Camera | Action::Orbit => self.pose_controls.camera = Some((layer, 0)),
            Action::Pan => self.pose_controls.camera = Some((layer, 1)),
            Action::Dolly | Action::Look | Action::Fly => {
                self.pose_controls.camera = action.mode().map(|mode| (layer, mode))
            }
            Action::Reset => self.apply_camera_control(layer, camera::Change::Reset, size, cx),
            Action::Cycle => self.figure_joint = next,
            Action::Focus | Action::Restore => {
                self.pose_controls
                    .previous
                    .retain(|id, _| self.docs.iter().any(|doc| doc.gpu_key == *id));
                if let Some(doc) = self.docs.get_mut(self.active) {
                    let focus = if action == Action::Focus {
                        hand.and_then(|hand| focused_view(&sight, hand, doc.view, viewport, size))
                    } else {
                        None
                    };
                    self.pose_controls
                        .switch_view(doc.gpu_key, &mut doc.view, focus);
                    ui.ctx().request_repaint();
                }
            }
            Action::Pin => self.toggle_pin(cx),
            Action::Flip | Action::Straight | Action::Ground => self.run(action.id(), cx),
            Action::Left | Action::Right => {
                if let Some(limb) = limb {
                    self.step_swivel(
                        cx,
                        layer,
                        &sight,
                        limb,
                        if action == Action::Left { -5.0 } else { 5.0 },
                    );
                }
            }
        }
        true
    }

    fn step_swivel(
        &mut self,
        cx: &mut AppletContext<'_>,
        layer: EntityId,
        sight: &FigureSight,
        limb: [usize; 3],
        by: f32,
    ) {
        let keep = sight.body.limits_enabled(self.figure_limits);
        let changed = figure::swiveled(&sight.pose, &sight.body, limb, by, keep);
        if changed != sight.pose
            && let Some(edit) =
                self.pose_edit(&cx.world.arena, layer, &changed, &tr!("pose-swivel"))
        {
            Self::apply(cx, edit);
        }
    }
}

/// Wrist and first finger joint in the built-in rigs. Imported bone
/// numbers have no fixed meaning.
fn hand_of(kind: figure::Kind, joint: usize) -> Option<(usize, usize)> {
    match (kind, joint) {
        (figure::Kind::Body, 7 | 21..=35) => Some((7, 21)),
        (figure::Kind::Body, 10 | 36..=50) => Some((10, 36)),
        (figure::Kind::Hand, 0..=15) => Some((0, 1)),
        _ => None,
    }
}

/// Fit the complete hand, including fingers hidden at the current
/// zoom. Measuring in a unit viewer keeps rotation and mirrors intact.
fn focused_view(
    sight: &FigureSight,
    (wrist, first): (usize, usize),
    mut view: View,
    viewport: Rect,
    size: [u32; 2],
) -> Option<View> {
    view.zoom = 1.;
    view.pan = Vec2::ZERO;
    let bones = figure::bones(&sight.pose, &sight.body);
    let mut bounds = Rect::NOTHING;
    for id in std::iter::once(wrist).chain(first..first + 15) {
        let &(a, b) = bones.get(id)?;
        for p in [a, b] {
            let point = Pos2::from(sight.lens.project(p)?) + Vec2::from(sight.offset);
            let screen = view.to_screen(viewport, size, point);
            if !screen.is_finite() {
                return None;
            }
            bounds.extend_with(screen);
        }
    }
    // Rotation handles reach 92 points. On a short phone canvas
    // reserve a fraction instead, leaving the fixed action band free.
    let pad = (viewport.width().min(viewport.height()) * 0.24).min(112.);
    let room = viewport.shrink(pad);
    if !room.is_positive() || bounds.size().length_sq() < 1e-6 {
        return None;
    }
    let fit =
        (room.width() / bounds.width().max(0.001)).min(room.height() / bounds.height().max(0.001));
    view.zoom = fit.clamp(ZOOM_RANGE.0, ZOOM_RANGE.1);
    view.pan = (viewport.center() - bounds.center()) * view.zoom;
    view.fitted = true;
    Some(view)
}

fn camera_caption(mode: u8) -> String {
    let mode = match mode {
        1 => tr!("drag-pan"),
        2 => tr!("drag-zoom"),
        3 => tr!("world-look"),
        4 => tr!("world-fly"),
        _ => tr!("drag-orbit"),
    };
    tr!("pose-camera-active", mode = mode.as_str())
}

fn draw_caption(ui: &Ui, area: Rect, caption: &str, theme: &Theme) {
    let pad = vec2(theme.space(ui::Space::P8), theme.space(ui::Space::P4));
    let room = area.shrink2(pad);
    if !room.is_positive() {
        return;
    }
    let painter = ui.painter().with_clip_rect(area);
    let font = theme.text_font(TextRole::Caption);
    let text = painter.layout(caption.to_owned(), font, theme.text, room.width());
    let chip = Rect::from_min_size(area.min, text.size() + pad * 2.);
    if area.contains_rect(chip) {
        painter.rect_filled(chip, theme.corner(Radius::Lg), theme.panel);
        painter.galley(room.min, text, theme.text);
        let response = ui.interact(
            chip,
            ui.scope_id().with("sue-figure-caption"),
            Sense::hover(),
        );
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, caption));
    }
}

enum Room<'a> {
    Free(Rect),
    World(&'a CameraBar),
}

impl SuePaint {
    pub(in crate::canvas) fn world_camera_widths(
        ui: &Ui,
        theme: &Theme,
        density: ui::Density,
    ) -> [f32; 6] {
        WORLD_CAMERA.map(|action| {
            let (_, label, _) = action.appearance(None, false);
            ui::button(action.id(), &label)
                .size(ui.painter(), theme, density)
                .x
                .max(density.min_hit().max(30.))
        })
    }
}

/// A small Studio viewport has space for one row including the layer picker.
/// Keep the same direct camera gestures inside the expanded control.
fn camera_menu(
    ui: &Ui,
    rect: Rect,
    camera: Option<u8>,
    open: &mut bool,
    theme: &Theme,
) -> Option<Control> {
    let action = WORLD_CAMERA
        .iter()
        .copied()
        .find(|a| camera.is_some() && a.mode() == camera);
    let (icon, label, active) = action.unwrap_or(Action::Camera).appearance(camera, false);
    let side = ui::Density::Touch.min_hit();
    let id = ("world-camera-menu", ui.scope_id());
    let button = if rect.width() >= side * 1.8 {
        ui::toggle_button(id, &label, active)
            .hint(&tr!("world-camera-open"))
            .show_at(ui, rect, theme)
    } else {
        let caption = if active { label.clone() } else { tr!("view") };
        ui::icon_button(id, icon, &label)
            .caption(&caption)
            .selected(active)
            .show_at(ui, rect, theme)
    };
    sue_wm::cover::cover(ui.ctx(), ui.layer_id(), rect);
    if button.clicked() {
        *open = !*open;
    }
    if !*open {
        return None;
    }
    let picked = ui::popover(ui.ctx(), button.id.with("modes"), rect, open, theme, |ui| {
        ui::Density::Touch.scope(ui, |ui| {
            let pad = theme.space(ui::Space::P2);
            let gap = theme.space(ui::Space::P8);
            let width = (side * 6.).min(ui.ctx().content_rect().width() * 0.85);
            let rows = 2;
            let columns = WORLD_CAMERA.len() / rows;
            let height = side * rows as f32 + pad * 2.;
            let column_width = (width - pad * 2.) / columns as f32;
            let bounds = ui.allocate_space(vec2(width, height)).1;
            let cell = vec2(column_width, side);
            let buttons = std::array::from_fn(|i| {
                let pos = bounds.left_top()
                    + vec2(
                        pad + (i % columns) as f32 * cell.x,
                        pad + (i / columns) as f32 * side,
                    );
                Rect::from_min_size(pos, cell)
            });
            let bar = CameraBar { bounds, buttons };
            let response = toolbar(
                ui,
                Room::World(&bar),
                &WORLD_CAMERA,
                camera,
                false,
                None,
                theme,
            );
            ui.add_space(gap);
            let object = ui.allocate_space(vec2(width, side)).1;
            if ui::toggle_button("camera-return", &tr!("object"), camera.is_none())
                .hint(&tr!("world-arrange-help"))
                .show_at(ui, object, theme)
                .clicked()
            {
                return Some(Control::Pick(Action::Pose));
            }
            response
        })
    })
    .flatten();
    if picked.is_some() {
        *open = false;
    }
    picked
}

fn toolbar(
    ui: &Ui,
    place: Room<'_>,
    actions: &[Action],
    camera: Option<u8>,
    pinned: bool,
    caption: Option<&str>,
    theme: &Theme,
) -> Option<Control> {
    let area = match place {
        Room::Free(area) => area,
        Room::World(top) => top.bounds,
    };
    if actions.is_empty() {
        if let Some(caption) = caption {
            draw_caption(ui, area, caption, theme);
        }
        return None;
    }
    let density = ui::Density::of(ui);
    let side = density.min_hit().max(30.);
    let pad = if matches!(place, Room::World(_)) {
        0.
    } else {
        3.
    };
    let room = area.shrink(pad);
    if room.width() < side || room.height() < side {
        return None;
    }
    // Measure translated labels at the current text size. Wrap in a narrow
    // canvas before falling back to icons in a very short, tiled view.
    let items = actions
        .iter()
        .map(|&action| {
            let (icon, label, selected) = action.appearance(camera, pinned);
            let width = if matches!(action, Action::Pose | Action::Camera | Action::Pin)
                || WORLD_CAMERA.contains(&action)
            {
                ui::button(action.id(), &label)
                    .size(ui.painter(), theme, density)
                    .x
                    .max(side)
            } else {
                side
            };
            (action, icon, label, selected, width)
        })
        .collect::<Vec<_>>();
    // On a phone, keep the six camera actions in two balanced rows.
    let (bar, buttons) = if let Room::World(top) = place {
        (top.bounds, top.buttons.to_vec())
    } else {
        let layout = |compact: bool| {
            let mut at = room.min;
            let mut bounds = Rect::NOTHING;
            let mut buttons = Vec::with_capacity(items.len());
            for &(_, _, _, _, width) in &items {
                let width = if compact || width > room.width() {
                    side
                } else {
                    width
                };
                if at.x + width > room.right() {
                    at.x = room.left();
                    at.y += side;
                }
                let rect = Rect::from_min_size(at, vec2(width, side));
                bounds = bounds.union(rect);
                buttons.push(rect);
                at.x += width;
            }
            (bounds.expand(pad), buttons)
        };
        let (mut bar, mut buttons) = layout(false);
        if !area.contains_rect(bar) {
            (bar, buttons) = layout(true);
        }
        if !area.contains_rect(bar) {
            return None;
        }
        (bar, buttons)
    };
    let painter = ui.painter().with_clip_rect(area);
    let radius = theme.corner(Radius::Lg);
    painter.rect_filled(bar, radius, theme.panel);
    painter.rect_stroke(bar, radius, theme.hairline(), StrokeKind::Inside);
    sue_wm::cover::cover(ui.ctx(), ui.layer_id(), bar);
    let mut picked = None;
    for ((action, icon, label, selected, _), rect) in items.into_iter().zip(buttons) {
        if matches!(action, Action::Focus | Action::Restore) || WORLD_CAMERA.contains(&action) {
            crate::launchers::note_mark(ui.ctx(), action.id(), rect.center());
        }
        let id = ("sue-figure-control", action);
        let keys = match action {
            Action::Orbit | Action::Pan | Action::Dolly | Action::Look | Action::Fly => {
                tr!("pose-camera-keys")
            }
            _ => String::new(),
        };
        // Separate camera reset from neighboring drag handles.
        let mut rect = rect;
        if action == Action::Reset && matches!(place, Room::World(_)) {
            let gap = theme.space(ui::Space::P8);
            if rect.width() >= side + gap {
                rect.min.x += gap;
                let x = rect.left() - gap * 0.5;
                painter.vline(x, rect.y_range(), theme.hairline());
            }
        }
        let button = if rect.width() > side {
            let hint = match action {
                Action::Pose => tr!("pose-manipulate-hint"),
                Action::Camera => tr!("pose-camera-hint"),
                Action::Key(_) => tr!("figure-key-help"),
                Action::Orbit => tr!("pose-camera-orbit"),
                Action::Pan => tr!("pose-camera-pan"),
                Action::Dolly => tr!("pose-camera-zoom"),
                Action::Look => tr!("world-look-hint"),
                Action::Fly => tr!("world-fly-hint"),
                Action::Reset => tr!("pose-camera-reset"),
                _ => label.clone(),
            };
            let widget = if action == Action::Reset {
                ui::button(id, &label)
            } else {
                ui::toggle_button(id, &label, selected)
            };
            widget.hint(&hint).shortcut(&keys).show_at(ui, rect, theme)
        } else {
            let mut icon_button = ui::icon_button(id, icon, &label);
            if density == ui::Density::Touch && matches!(place, Room::World(_)) {
                icon_button = icon_button.caption(&label);
            }
            icon_button
                .min_icon_size(17.)
                .selected(selected)
                .shortcut(&keys)
                .show_at(ui, rect, theme)
        };
        if let Some(mode) = action.mode()
            && let Some(change) = camera::input(ui, mode, &button)
        {
            picked = Some(Control::Camera(change));
        } else if button.clicked() {
            picked = Some(if action == Action::Reset {
                Control::Camera(camera::Change::Reset)
            } else {
                Control::Pick(action)
            });
        }
    }
    if let Some(caption) = caption {
        let mut below = area;
        below.min.y = bar.bottom() + theme.space(ui::Space::P4);
        draw_caption(ui, below, caption, theme);
    }
    picked
}

#[cfg(test)]
mod focus_tests {
    use super::*;

    #[test]
    fn focus_keeps_each_tab_independent_and_restores_the_exact_view() {
        let mut controls = PoseControls::default();
        let original = View {
            zoom: 0.49,
            pan: vec2(12., -29.),
            rotation: 17.,
            flip_h: true,
            ..View::default()
        };
        let mut first = original;
        let mut other = View::default();
        controls.switch_view(
            1,
            &mut first,
            Some(View {
                zoom: 6.,
                ..original
            }),
        );
        controls.switch_view(2, &mut other, None);
        assert_eq!(other, View::default());
        assert_eq!(first.zoom, 6.);
        controls.switch_view(2, &mut other, Some(first));
        first.pan = Vec2::ZERO;
        controls.switch_view(1, &mut first, None);
        assert_eq!(first, original);
        assert_eq!(other.zoom, 6.);
        controls.switch_view(2, &mut other, None);
        assert_eq!(other, View::default());
    }

    #[test]
    fn wrist_or_finger_frames_the_whole_hand_on_phone_and_desktop() {
        let body = figure::Body::default();
        let size = [768, 1024];
        let sight = FigureSight {
            model: EntityId::new(),
            pose: body.standing(),
            lens: crate::three::Camera::new(&crate::three::View3D::default(), size, body.frame()),
            body,
            front: [0., 0., 1.],
            right: [1., 0., 0.],
            offset: [51., -12.],
            editable: true,
        };
        assert!(hand_of(figure::Kind::Imported, 7).is_none());
        assert!(hand_of(figure::Kind::Body, 6).is_none());
        assert_eq!(hand_of(figure::Kind::Hand, 15), Some((0, 1)));
        let bones = figure::bones(&sight.pose, &sight.body);
        for (joint, finger, room) in [(7, 35, vec2(320., 365.)), (10, 36, vec2(900., 700.))] {
            let view = View {
                zoom: 0.1,
                pan: vec2(-50., 130.),
                rotation: 41.,
                flip_h: true,
                ..View::default()
            };
            let viewport = Rect::from_min_size(egui::pos2(120., 43.), room);
            let hand = hand_of(sight.body.kind, joint).unwrap();
            assert_eq!(Some(hand), hand_of(sight.body.kind, finger));
            let focused = focused_view(&sight, hand, view, viewport, size).unwrap();
            assert!(focused.zoom > view.zoom && focused.flip_h);
            assert_eq!(focused.rotation, view.rotation);
            for id in std::iter::once(joint).chain(hand.1..hand.1 + 15) {
                for p in [bones[id].0, bones[id].1] {
                    let projected =
                        Pos2::from(sight.lens.project(p).unwrap()) + Vec2::from(sight.offset);
                    assert!(
                        viewport
                            .shrink(70.)
                            .contains(focused.to_screen(viewport, size, projected))
                    );
                }
            }
        }
    }
}
