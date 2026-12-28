//! A sweep is only a guide until release. Keep all the marks from
//! one pass together in the review's existing undo history.
use super::*;
use crate::canvas::marks;
use egui::{Event, Key, Modifiers, PointerButton, Pos2, Rect, Response};
use pins::track::sweep::{MAX_POINTS, targets};

#[derive(Clone, Default)]
pub(super) struct Trail {
    area: Option<Rect>,
    points: Vec<Pos2>,
    pub(super) notice: Option<String>,
}

impl Trail {
    pub(super) fn active(&self) -> bool {
        self.area.is_some()
    }

    pub(super) fn cancel(&mut self) {
        self.area = None;
        self.points.clear();
        self.notice = None;
    }

    fn push(&mut self, rect: Rect, p: Pos2) -> bool {
        if !rect.contains(p) {
            return false;
        }
        if self.points.last() != Some(&p) {
            if self.points.len() == MAX_POINTS {
                return false;
            }
            self.points.push(p);
        }
        true
    }

    pub(super) fn drag(
        &mut self,
        ui: &Ui,
        response: &Response,
        area: Rect,
        theme: &Theme,
    ) -> Option<Vec<Pos2>> {
        if response.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
        }
        let primary = PointerButton::Primary;
        let bounds = response.rect.intersect(ui.clip_rect());
        let start = response.drag_started_by(primary);
        let stop = response.drag_stopped_by(primary);
        if start {
            self.cancel();
            let origin = ui.input(|i| i.pointer.press_origin())?;
            if self.push(bounds, origin) {
                self.area = Some(area);
            }
        }
        let before = self.area?;
        // Never join a stroke across a lost drag, a resize or an excursion
        // outside the proof. Escape here leaves the review itself open.
        if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape))
            || before != area
            || !(response.dragged_by(primary) || stop)
        {
            self.cancel();
            return None;
        }
        // Include intermediate motion events on a fast curve. The pointer
        // may have crossed a fold and returned between two repaints.
        let valid = ui.input(|i| {
            let events = &i.events;
            let from = if start {
                events
                    .iter()
                    .rposition(|e| matches!(e, Event::PointerButton { pressed: true, .. }))
                    .map_or(0, |n| n + 1)
            } else {
                0
            };
            for event in &events[from..] {
                match event {
                    Event::PointerMoved(p) if !self.push(bounds, *p) => return false,
                    Event::PointerButton {
                        pos,
                        button,
                        pressed: false,
                        ..
                    } if *button == primary => {
                        return self.push(bounds, *pos);
                    }
                    _ => {}
                }
            }
            true
        });
        if !valid
            || response
                .interact_pointer_pos()
                .is_some_and(|p| !self.push(bounds, p))
        {
            self.cancel();
            return None;
        }
        if stop {
            self.area = None;
            return Some(std::mem::take(&mut self.points));
        }
        if self.points.len() > 1 {
            marks::guide(&ui.painter_at(bounds), self.points.clone(), false, theme);
        }
        None
    }
}

impl Review {
    pub(super) fn add_sweep(&mut self, arena: &Arena, path: &[[f32; 2]]) {
        let drawing = &self.run.drawings()[self.current];
        let pins = self.run.pins();
        // While this drawing is waiting for its turn in the incremental
        // pass, a pin from another drawing may still arrive here.
        if self.current >= self.run.processed()
            && pins
                .pins
                .iter()
                .any(|pin| !pin.marks.iter().any(|m| m.ink == drawing.ink))
        {
            self.view.sweep.notice = Some(tr!("color-pins-sweep-wait"));
            return;
        }
        let Some(points) = targets(arena, drawing, pins, path) else {
            self.view.sweep.notice = Some(tr!("color-pins-sweep-limit"));
            return;
        };
        if points.is_empty() {
            self.view.sweep.notice = Some(tr!("color-pins-sweep-none"));
            return;
        }
        let mut updated = pins.clone();
        for at in points {
            let mark = Mark {
                ink: drawing.ink,
                at,
            };
            if updated.add(mark, self.color, self.swatch, false).is_none() {
                break;
            }
        }
        self.select(arena, None);
        self.change(updated);
    }
}
