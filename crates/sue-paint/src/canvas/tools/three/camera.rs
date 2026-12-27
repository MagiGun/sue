//! The on-canvas handles enter the same camera gesture as a background
//! drag. They keep both the current tool and the selected joint intact.

use egui::{EventFilter, Key, Modifiers, PointerButton, Pos2, Response, Ui, Vec2, vec2};
use sue_core::EntityId;
use sue_wm::AppletContext;

use crate::studio::{Gesture, SuePaint};
use crate::three::View3D;

pub(super) enum Change {
    Drag { mode: u8, start: Pos2, now: Pos2 },
    Step { mode: u8, delta: Vec2 },
    Reset,
}

/// A click selects a mode. A drag only borrows it for this gesture.
/// The canvas then owns release, Escape and lost capture.
pub(super) fn input(ui: &Ui, mode: u8, button: &Response) -> Option<Change> {
    let drag = button.interact(egui::Sense::drag());
    if drag.drag_started_by(PointerButton::Primary)
        && let Some(start) = ui.input(|i| i.pointer.press_origin())
    {
        let now = drag.interact_pointer_pos().unwrap_or(start);
        return Some(Change::Drag { mode, start, now });
    }
    if button.clicked() {
        button.request_focus();
    }
    if !button.has_focus() {
        return None;
    }
    ui.memory_mut(|m| {
        m.set_focus_lock_filter(
            button.id,
            EventFilter {
                horizontal_arrows: true,
                vertical_arrows: true,
                ..Default::default()
            },
        );
    });
    ui.input_mut(|i| {
        if i.modifiers.any() || i.pointer.any_down() {
            return None;
        }
        if i.consume_key(Modifiers::NONE, Key::Home) {
            return Some(Change::Reset);
        }
        let mut steps = |key| i.count_and_consume_key(Modifiers::NONE, key) as f32;
        let x = steps(Key::ArrowRight) - steps(Key::ArrowLeft);
        let y = steps(Key::ArrowDown) - steps(Key::ArrowUp);
        let delta = if matches!(mode, 2 | 4) {
            Vec2::Y * (y - x)
        } else {
            vec2(x, y)
        } * 12.;
        (delta != Vec2::ZERO).then_some(Change::Step { mode, delta })
    })
}

pub(super) fn moved(base: View3D, mode: u8, delta: Vec2) -> View3D {
    let mut view = base;
    match mode {
        1 => {
            let scale = base.distance / 600.0;
            view.pan = [base.pan[0] - delta.x * scale, base.pan[1] + delta.y * scale];
        }
        3 => {
            if delta != Vec2::ZERO {
                view = crate::three::world::looking(
                    base,
                    base.yaw + delta.x * 0.35,
                    base.pitch + delta.y * 0.35,
                );
            }
        }
        4 => view.travel = (base.travel - delta.y * base.distance / 350.).clamp(-500., 500.),
        2 => view.distance = (base.distance * (delta.y / 200.0).exp()).clamp(0.6, 100.0),
        _ => {
            view.yaw = base.yaw - delta.x * 0.4;
            view.pitch = (base.pitch + delta.y * 0.4).clamp(-89.0, 89.0);
        }
    }
    view
}

/// View3D also contains the light and rendering controls. Reset only the
/// fields copied by scene::Match::Camera, to the new layer's defaults.
fn reset(base: View3D, kind: Option<crate::figure::Kind>) -> View3D {
    let home = kind.map(crate::three::figure_view).unwrap_or_default();
    crate::three::scene::Match::Camera.apply(home, base)
}

impl SuePaint {
    pub(super) fn start_camera_drag(
        &mut self,
        layer: EntityId,
        start: Pos2,
        mode: u8,
        cx: &AppletContext<'_>,
    ) {
        if let Some(base) = self.view3d_now(&cx.world.arena, layer) {
            self.gesture = Some(Gesture::Orbit {
                layer,
                start,
                base,
                before: Vec::new(),
                mode,
                grab: None,
            });
        }
    }

    pub(super) fn apply_camera_control(
        &mut self,
        layer: EntityId,
        change: Change,
        size: [u32; 2],
        cx: &mut AppletContext<'_>,
    ) {
        if self.gesture.is_some() || self.dragging_3d() {
            return;
        }
        let arena = &cx.world.arena;
        let Some(base) = self.view3d_now(arena, layer) else {
            return;
        };
        let (view, label) = match change {
            Change::Drag { mode, start, now } => {
                self.start_camera_drag(layer, start, mode, cx);
                self.orbit_drag(now, self.viewport, size, cx);
                return;
            }
            Change::Step { mode, delta } => (moved(base, mode, delta), tr!("move-camera")),
            Change::Reset => {
                let kind = crate::figure::of_layer(arena, layer)
                    .and_then(|id| arena.get_by_id(id).ok())
                    .map(|model| crate::figure::Body::of(model).kind);
                let home = if crate::three::world::is_world(arena, layer) {
                    crate::three::scene::Match::Camera.apply(crate::three::world::home(), base)
                } else {
                    reset(base, kind)
                };
                (home, tr!("pose-camera-reset"))
            }
        };
        if view == base {
            return;
        }
        let edit = if let Some(time) = self.camera_time_3d(arena, layer) {
            use crate::anim::motion;
            Some(crate::doc::Edit::new(&label).then(motion::key_camera(
                arena,
                layer,
                time,
                &view,
                self.extras.world.shots.for_camera(layer),
            )))
        } else {
            crate::three::set_view(arena, layer, &view, &label)
        };
        if let Some(edit) = edit {
            self.pose_controls.parts = None;
            Self::apply(cx, edit);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reset_keeps_the_look_and_uses_the_right_lens_for_each_layer() {
        use crate::figure::Kind;
        for kind in [
            None,
            Some(Kind::Body),
            Some(Kind::Hand),
            Some(Kind::Imported),
        ] {
            let home = View3D {
                style: 1,
                light: -70.,
                light_height: 20.,
                shadows: true,
                line_color: [15, 20, 200],
                follow_light: false,
                fog: 0.4,
                ..kind.map(crate::three::figure_view).unwrap_or_default()
            };
            let mut current = View3D {
                fov: 55.,
                manga: 0.5,
                ..home
            };
            for mode in 0..3 {
                current = moved(current, mode, Vec2::new(48., -25.));
            }
            assert_ne!(current.pan, home.pan);
            assert_ne!(current.distance, home.distance);
            assert_ne!(current.yaw, home.yaw);
            assert_eq!(reset(current, kind), home);
            assert_eq!(reset(home, kind), home);
        }
    }
}
