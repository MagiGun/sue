//! The Object tool's compact figure controls. Pose and camera gestures
//! stay separate even when the model fills the entire canvas.

use egui::{Align2, Pos2, Rect, StrokeKind, Ui, Vec2, vec2};
use sue_core::EntityId;
use sue_wm::icons::Icon;
use sue_wm::ui::{self, Radius, TextRole};
use sue_wm::{AppletContext, Theme};

use super::FigureSight;
use super::rig::Hit;
use crate::figure;
use crate::studio::{Gesture, SuePaint};
use crate::tools::{PICKS_3D, Tool};
use crate::view::{View, ZOOM_RANGE};

#[derive(Default)]
pub(crate) struct PoseControls {
    camera: Option<(EntityId, u8)>,
    // Each open tab has a unique canvas key, even for a second view
    // of the same picture. No return position crosses tab boundaries.
    previous: std::collections::HashMap<u64, View>,
    pub(super) parts: Option<(EntityId, Vec<usize>)>,
}

impl PoseControls {
    pub(super) fn camera(&self, layer: EntityId) -> Option<u8> {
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
    Views,
    Orbit,
    Pan,
    Dolly,
    Cycle,
    Focus,
    Restore,
    Pin,
    Left,
    Right,
}

impl Action {
    fn id(self) -> &'static str {
        match self {
            Self::Pose => "figure.pose",
            Self::Camera => "figure.camera",
            Self::Library => "figure.library",
            Self::Views => "figure.views",
            Self::Orbit => "figure.orbit",
            Self::Pan => "figure.pan",
            Self::Dolly => "figure.dolly",
            Self::Cycle => "figure.cycle",
            Self::Focus => "figure.focus-hand",
            Self::Restore => "figure.restore-view",
            Self::Pin => "figure.pin",
            Self::Left => "figure.left",
            Self::Right => "figure.right",
        }
    }

    fn appearance(self, camera: Option<u8>, pinned: bool) -> (Icon, String, bool) {
        match self {
            Self::Pose => (Icon::ToolOperation, tr!("pose"), camera.is_none()),
            Self::Camera => (Icon::Cube, tr!("camera-view"), camera.is_some()),
            Self::Library => (Icon::MaterialPose, tr!("pose-lib-title"), false),
            Self::Views => (Icon::Cube, tr!("views-3d-title"), false),
            Self::Orbit => (Icon::ToolRotateView, tr!("turn-camera"), camera == Some(0)),
            Self::Pan => (Icon::ToolHand, tr!("pan-camera"), camera == Some(1)),
            Self::Dolly => (Icon::ToolZoom, tr!("zoom-camera"), camera == Some(2)),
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
        }
    }
}

impl SuePaint {
    /// Reserve a fixed row before fitting the picture. No touch on
    /// a posing action can then become the start of a camera gesture.
    pub(crate) fn touch_figure(&self, arena: &sue_core::Arena) -> bool {
        if self.toolbox.tool() != Tool::Operation
            || self.toolbox.current().mode != 0
            || self.toolbox.current().objects & PICKS_3D == 0
            || self.light_tool
            || self.surface_tool.move_objects
            || self.transform.is_some()
        {
            return false;
        }
        let Some(layer) = self.layer() else {
            return false;
        };
        let Some(model) = figure::of_layer(arena, layer) else {
            return false;
        };
        crate::three::scene::editable(arena, layer)
            && !(self.surface_tool.paint && self.surface_tool.model == Some(model))
    }

    /// Returns true if the figure controls replace the generic raster
    /// launcher, including while an active gesture hides the buttons.
    pub(in crate::canvas) fn pose_controls_ui(
        &mut self,
        ui: &mut Ui,
        viewport: Rect,
        size: [u32; 2],
        cx: &mut AppletContext<'_>,
        theme: &Theme,
    ) -> bool {
        if !self.ready
            || self.toolbox.tool() != Tool::Operation
            || self.toolbox.current().mode != 0
            || self.toolbox.current().objects & PICKS_3D == 0
            || self.transform.is_some()
            || self.light_tool
            || self.surface_tool.move_objects
        {
            return false;
        }
        let Some(layer) = self.layer() else {
            return false;
        };
        let Some(sight) = self.figure_sight(&cx.world.arena, layer) else {
            return false;
        };
        if !sight.editable
            || self.surface_tool.paint && self.surface_tool.model == Some(sight.model)
        {
            return true;
        }
        let camera = self.pose_controls.camera(layer);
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
            caption = rig.caption(active);
        }
        let touch = sue_wm::widgets::is_touch(ui.ctx());
        if (!touch && self.gesture.is_some()) || self.hide > 0.8 {
            return true;
        }
        let next = self.pose_controls.next(sight.model, self.figure_joint);
        let limb = rig
            .as_ref()
            .and_then(|rig| rig.chosen)
            .and_then(|joint| figure::limb_of(&sight.body, joint));
        let pinned = limb.is_some_and(|limb| pins.contains(&limb[2]));
        let mut commands = vec![Action::Pose, Action::Camera];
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
        if camera.is_some() {
            commands.extend([Action::Orbit, Action::Pan, Action::Dolly]);
        } else {
            if next.is_some() {
                commands.push(Action::Cycle);
            }
            if limb.is_some() {
                commands.extend([Action::Pin, Action::Left, Action::Right]);
            }
        }
        let selected = if touch {
            use crate::launchers::{Button, Slot, touch::Kind};
            let Some(band) = self.touch.actions.as_mut().filter(|b| b.is(Kind::Figure)) else {
                return true;
            };
            if camera.is_none() {
                commands.push(Action::Library);
            }
            commands.push(Action::Views);
            let slots = commands
                .iter()
                .map(|action| {
                    let (icon, name, on) = action.appearance(camera, pinned);
                    let mut button = Button::own(action.id(), icon, name).lit(on);
                    button.enabled = self.gesture.is_none();
                    Slot::Button(button)
                })
                .collect::<Vec<_>>();
            band.show(ui, &slots, theme).and_then(|id| {
                let action = id.strip_prefix("launcher.")?;
                commands.iter().copied().find(|a| a.id() == action)
            })
        } else {
            let inset = if self.ruler_bar { 26.0 } else { 6.0 };
            toolbar(
                ui,
                viewport.shrink(inset),
                &commands,
                camera,
                pinned,
                caption.as_deref(),
                theme,
            )
        };
        let Some(action) = selected else {
            return true;
        };
        match action {
            Action::Pose => self.pose_controls.camera = None,
            Action::Library => self.open_poses(cx),
            Action::Views => self.open_3d_views(cx),
            Action::Camera | Action::Orbit => self.pose_controls.camera = Some((layer, 0)),
            Action::Pan => self.pose_controls.camera = Some((layer, 1)),
            Action::Dolly => self.pose_controls.camera = Some((layer, 2)),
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
        let changed = figure::swiveled(&sight.pose, &sight.body, limb, by, self.figure_limits);
        if changed != sight.pose
            && let Some(edit) =
                figure::set_pose(&cx.world.arena, layer, &changed, &tr!("pose-swivel"))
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

fn toolbar(
    ui: &Ui,
    area: Rect,
    actions: &[Action],
    camera: Option<u8>,
    pinned: bool,
    caption: Option<&str>,
    theme: &Theme,
) -> Option<Action> {
    let touch = ui::Density::of(ui) == ui::Density::Touch;
    let side = if touch { 44.0 } else { 30.0 };
    let pad = 3.0;
    let count = actions.len() as f32;
    let minimum = side * count + pad * 2.0;
    let vertical = area.width() < 500.0 && area.height() >= minimum;
    let labels = !vertical && area.width() >= minimum + 145.0;
    let name_pin = labels && area.width() >= minimum + 205.;
    let width = |action| {
        if name_pin && action == Action::Pin {
            if touch { 114.0 } else { 100.0 }
        } else if labels && matches!(action, Action::Pose | Action::Camera) {
            if touch { 88.0 } else { 78.0 }
        } else {
            side
        }
    };
    let length: f32 = actions.iter().copied().map(width).sum();
    let size = if vertical {
        vec2(side, length)
    } else {
        vec2(length, side)
    };
    let bar = Rect::from_min_size(area.min, size + Vec2::splat(pad) * 2.0);
    if !area.contains_rect(bar) {
        return None;
    }
    let painter = ui.painter().with_clip_rect(area);
    let radius = theme.corner(Radius::Lg);
    painter.rect_filled(bar, radius, theme.panel);
    painter.rect_stroke(bar, radius, theme.hairline(), StrokeKind::Inside);
    sue_wm::cover::cover(ui.ctx(), ui.layer_id(), bar);
    let mut at = bar.min + Vec2::splat(pad);
    let mut picked = None;
    for &action in actions {
        let size = vec2(width(action), side);
        let rect = Rect::from_min_size(at, size);
        let (icon, label, selected) = action.appearance(camera, pinned);
        if matches!(action, Action::Focus | Action::Restore) {
            crate::launchers::note_mark(ui.ctx(), action.id(), rect.center());
        }
        let id = ("sue-figure-control", action);
        let pressed = if labels && matches!(action, Action::Pose | Action::Camera)
            || name_pin && action == Action::Pin
        {
            let hint = match action {
                Action::Pose => tr!("pose-manipulate-hint"),
                Action::Camera => tr!("pose-camera-hint"),
                _ => label.clone(),
            };
            ui::toggle_button(id, &label, selected)
                .hint(&hint)
                .show_at(ui, rect, theme)
                .clicked()
        } else {
            ui::icon_button(id, icon, &label)
                .min_icon_size(if touch { 22.0 } else { 17.0 })
                .selected(selected)
                .show_at(ui, rect, theme)
                .clicked()
        };
        if pressed {
            picked = Some(action);
        }
        if vertical {
            at.y += size.y;
        } else {
            at.x += size.x;
        }
    }
    if let Some(caption) = caption {
        let font = theme.text_font(TextRole::Caption);
        let label = painter.layout_no_wrap(caption.to_owned(), font, theme.text);
        let size = label.size() + vec2(theme.space(ui::Space::P12), pad + pad);
        let at = if vertical {
            bar.right_top() + Vec2::X * theme.space(ui::Space::P4)
        } else {
            bar.left_bottom() + Vec2::Y * theme.space(ui::Space::P4)
        };
        let chip = Rect::from_min_size(at, size);
        if area.contains_rect(chip) {
            painter.rect_filled(chip, radius, theme.panel);
            painter.text(
                chip.center(),
                Align2::CENTER_CENTER,
                caption,
                theme.text_font(TextRole::Caption),
                theme.text,
            );
        }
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
