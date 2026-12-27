//! Contact ownership is local to the canvas. A platform can send pen
//! touches without mouse emulation when another touch landed first.
//! Use that pen's own positions, and leave its pressure packets intact.

use crate::studio::SuePaint;
use crate::studio_mode::Gestures;
use egui::{Event, Modifiers, PointerButton, Pos2, Rect, TouchPhase, Vec2};
use sue_wm::AppletContext;

impl SuePaint {
    pub(crate) fn clear_canvas_contacts(&mut self) {
        self.touches.clear();
        self.touch_gesture = None;
        self.touch.finger = false;
        self.touch.pen = None;
        self.pressure = None;
    }

    /// Drop only a pending touch edit. A previously lifted stroke can
    /// still be settling and must reach the undo stack.
    pub(crate) fn interrupt_canvas_contacts(&mut self, cx: &mut AppletContext<'_>) {
        if !self.touches.is_empty() {
            self.abandon_touch(cx);
            self.clear_canvas_contacts();
            self.pen_stream.clear();
        }
    }

    /// The edge bar's Escape follows the active edit first. In
    /// particular, cancelling a transform must preserve its selection.
    pub(crate) fn touch_escape(&mut self, cx: &mut AppletContext<'_>) {
        self.touch.release();
        self.sheet = None;
        if self.transform.is_some() {
            self.finish_transform(cx, false);
        } else if self.warp.is_some() {
            self.finish_warp(cx, false);
        } else if self.placed_here(cx) {
            self.chrome.placed = None;
        } else if !self.polyline.is_empty()
            || self.figure_draft.bend.is_some()
            || !self.curve_points.is_empty()
            || self.select_turn.is_some()
        {
            self.polyline.clear();
            self.polyline_for = None;
            self.figure_draft = Default::default();
            self.curve_points.clear();
            self.select_turn = None;
        } else {
            self.run("select.none", cx);
        }
    }

    pub(super) fn accept_contact(&mut self, id: u64, cx: &mut AppletContext<'_>) -> bool {
        if self.touch.pen.is_some() {
            // Another contact cannot take over a stylus drag.
            return false;
        }
        // Pressure alone is ambiguous on multi-touch displays. Reserve
        // exclusive ownership for tools the host positively identified.
        if sue_platform::stylus::touch_is_pen(id) == Some(true) {
            self.interrupt_canvas_contacts(cx);
            self.touch.pen = Some(id);
        }
        true
    }
}

/// Translate a single identified stylus into the same path as the
/// primary pointer. Ignore the duplicate mouse events until its lift.
pub(super) fn pen_event(phase: TouchPhase, pos: Pos2, modifiers: Modifiers) -> Option<Event> {
    match phase {
        TouchPhase::Start | TouchPhase::End => Some(Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed: phase == TouchPhase::Start,
            modifiers,
        }),
        TouchPhase::Move => Some(Event::PointerMoved(pos)),
        TouchPhase::Cancel => None,
    }
}

/// The two contacts belonging to this canvas. A finger on a palette
/// or a contact left over in the window after a focus loss is neither
/// a pivot nor part of the distance between the fingers.
#[derive(Clone, Copy)]
pub(super) struct Pair {
    center: Pos2,
    span: Vec2,
}

impl Pair {
    pub(super) fn read(touches: &[(u64, Pos2)]) -> Option<Self> {
        let &[(_, a), (_, b)] = touches else {
            return None;
        };
        Some(Self {
            center: a.lerp(b, 0.5),
            span: b - a,
        })
    }

    /// A fast gesture may report its final positions only on lift. If
    /// both fingers lift together, measure both endpoints before removing
    /// either. Leave the original positions intact for tap travel.
    pub(super) fn at_lift(
        touches: &[(u64, Pos2)],
        id: u64,
        pos: Pos2,
        remaining: &[Event],
    ) -> Option<Self> {
        let &[a, b] = touches else { return None };
        let mut pair = [a, b];
        let first = usize::from(a.0 != id);
        pair[first].1 = pos;
        let other = &mut pair[1 - first];
        for event in remaining {
            let Event::Touch { id, phase, pos, .. } = *event else {
                continue;
            };
            if phase == TouchPhase::Start {
                break;
            }
            if id.0 == other.0 {
                match phase {
                    TouchPhase::End => other.1 = pos,
                    TouchPhase::Cancel => return None,
                    _ => {}
                }
                break;
            }
        }
        Self::read(&pair)
    }

    /// Measure once per batch, also flushing just before the count
    /// changes. This keeps the final move in a move-and-lift batch and
    /// avoids interpreting one half of a swipe as a rotation.
    pub(super) fn advance(
        previous: Option<Self>,
        current: Option<Self>,
        paint: &mut SuePaint,
        viewport: Rect,
        size: [u32; 2],
        gestures: Gestures,
        covered: &impl Fn(Pos2) -> bool,
    ) {
        let (Some(was), Some(now)) = (previous, current) else {
            return;
        };
        if !viewport.contains(now.center) || covered(now.center) {
            return;
        }
        if let Some(doc) = paint.doc_mut() {
            now.apply(was, &mut doc.view, viewport, size, gestures);
        }
    }

    fn apply(
        self,
        was: Self,
        view: &mut crate::view::View,
        viewport: Rect,
        size: [u32; 2],
        gestures: Gestures,
    ) {
        if gestures.swipe {
            view.pan += self.center - was.center;
        }
        let length = self.span.length();
        let old_length = was.span.length();
        // The direction at coincident fingertips is undefined.
        if length < 2.0 || old_length < 2.0 {
            return;
        }
        let scale = length / old_length;
        if gestures.pinch && (scale - 1.).abs() > 1e-4 {
            view.zoom_at(viewport, size, self.center, scale);
        }
        let turn = self.span.angle() - was.span.angle();
        if gestures.rotate && turn.abs() > 1e-4 {
            view.set_rotation_at(
                viewport,
                size,
                self.center,
                view.rotation + turn.to_degrees(),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{pos2, vec2};

    #[test]
    fn pan_zoom_and_rotation_follow_the_same_point_under_both_fingers() {
        let room = Rect::from_min_size(pos2(40., 35.), vec2(310., 550.));
        let size = [480, 640];
        let mut view = crate::view::View::default();
        view.fit(room, size);
        view.flip_h = true;
        let before = [(1, pos2(88., 120.)), (2, pos2(168., 120.))];
        let after = [(1, pos2(122., 78.)), (2, pos2(122., 238.))];
        let anchors = before.map(|(_, p)| view.to_picture(room, size, p));
        let all = Gestures {
            finger_draws: false,
            swipe: true,
            pinch: true,
            rotate: true,
        };
        Pair::read(&after)
            .unwrap()
            .apply(Pair::read(&before).unwrap(), &mut view, room, size, all);
        for (pixel, (_, point)) in anchors.into_iter().zip(after) {
            assert!(point.distance(view.to_screen(room, size, pixel)) < 0.001);
        }
        assert_eq!(view.rotation, 90.);
        let turned = view;
        let together = [(1, pos2(122., 158.)), (2, pos2(122., 158.))];
        Pair::read(&together).unwrap().apply(
            Pair::read(&after).unwrap(),
            &mut view,
            room,
            size,
            all,
        );
        assert_eq!(view, turned);
    }
}
