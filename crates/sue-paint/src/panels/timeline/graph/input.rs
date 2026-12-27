//! Plot navigation, frame scrubbing and non-destructive drag preview.

use super::*;
use egui::{CursorIcon, Key as Hotkey, PointerButton, Sense, Vec2};

fn navigate(ui: &Ui, view: &mut View, plot: Rect, at: Pos2) {
    let (delta, modifiers) = ui.input(|input| (input.smooth_scroll_delta, input.modifiers));
    if delta == Vec2::ZERO {
        return;
    }
    if modifiers.shift {
        view.pan(plot, Vec2::X * (delta.x + delta.y));
    } else {
        let factor = f64::from((delta.x + delta.y) * 0.004).exp();
        let factors = if modifiers.alt || at.x < plot.left() {
            [1.0, factor]
        } else if modifiers.command || at.y < plot.top() {
            [factor, 1.0]
        } else {
            [factor; 2]
        };
        view.zoom(View::fractions(plot, at), factors);
    }
    ui.input_mut(|input| input.smooth_scroll_delta = Vec2::ZERO);
}

impl Graph {
    fn pick(&mut self, source: Source<'_>, pick: Pick, action: &mut Action) {
        self.selected = Some(pick);
        action.frame = Some(source.snap(crate::anim::frame_index(pick.time, source.rate) as f64));
    }

    fn scrub(&mut self, source: Source<'_>, frame: f64, action: &mut Action) {
        let frame = source.snap(frame);
        let pick = Pick::key(source.time(frame));
        if pick.index(source.keys()).is_some() {
            self.selected = Some(pick);
        }
        action.frame = Some(frame);
    }

    pub(super) fn input(
        &mut self,
        ui: &mut Ui,
        (area, plot): (Rect, Rect),
        view: &mut View,
        source: Source<'_>,
        action: &mut Action,
        theme: &Theme,
    ) {
        let unit = theme.text_font(TextRole::Caption).size;
        let hit = Rect::from_min_max(pos2(area.left(), plot.top() - unit * 1.5), area.max);
        let response = ui.interact(hit, ui.scope_id().with("curve"), Sense::click_and_drag());
        response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::Canvas, true, tr!("graph-editor"))
        });
        if response.has_focus() && ui.is_enabled() {
            ui.memory_mut(|memory| {
                memory.set_focus_lock_filter(
                    response.id,
                    egui::EventFilter {
                        horizontal_arrows: true,
                        vertical_arrows: true,
                        ..Default::default()
                    },
                )
            });
            if wm_ui::focus_visible(ui.ctx()) {
                wm_ui::paint_focus_ring(
                    ui.painter(),
                    plot,
                    theme.radius(wm_ui::Radius::Xs),
                    1.0,
                    theme,
                );
            }
            if self.pending.is_none() && !self.scrubbing && !self.cancelled {
                self.keyboard(ui, source, view, action);
            }
        }
        if self.cancelled || !ui.is_enabled() {
            return;
        }
        let button = PointerButton::Primary;
        if response.dragged_by(PointerButton::Middle) {
            view.pan(plot, ui.input(|input| input.pointer.delta()));
            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
            return;
        }
        if response.hovered()
            && self.pending.is_none()
            && let Some(pos) = ui.ctx().pointer_hover_pos()
        {
            navigate(ui, view, plot, pos);
            let point = view.hit(plot, pos, source, self.selected);
            ui.ctx()
                .set_cursor_icon(if point.is_some() && !source.read_only() {
                    CursorIcon::Grab
                } else if pos.y < plot.top() {
                    CursorIcon::ResizeHorizontal
                } else {
                    CursorIcon::Crosshair
                });
        }
        let pos = response
            .interact_pointer_pos()
            .or_else(|| ui.input(|i| i.pointer.interact_pos()));
        if response.clicked_by(button)
            && let Some(at) = pos
        {
            response.request_focus();
            let point = view.point(plot, at);
            if let Some(pick) = view.hit(plot, at, source, self.selected) {
                self.pick(source, pick, action);
            } else if response.double_clicked() && plot.contains(at) && !source.read_only() {
                self.selected = source.add(point, action);
            } else {
                self.scrub(source, point[0], action);
            }
        }
        if response.drag_started_by(button)
            && let Some(origin) = ui.input(|i| i.pointer.press_origin()).or(pos)
        {
            response.request_focus();
            if let Some(pick) = view.hit(plot, origin, source, self.selected) {
                self.pick(source, pick, action);
                if !source.read_only() {
                    self.pending = Some(Pending {
                        pick,
                        revision: source.entity.revision(),
                        origin: Some(origin),
                        drag: None,
                    });
                }
            } else {
                self.scrubbing = true;
            }
        }
        if (response.dragged_by(button) || response.drag_stopped_by(button))
            && let Some(pos) = pos
        {
            if self.scrubbing {
                self.scrub(source, view.point(plot, pos)[0], action);
            } else if let Some(pending) = &mut self.pending
                && let Some(origin) = pending.origin
                && let Some(start) = source.point(source.keys(), pending.pick)
            {
                ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
                // Keep the initial grab offset. Shift makes fine value
                // adjustments possible without a very tall palette.
                let factor = if ui.input(|i| i.modifiers.shift) {
                    0.1
                } else {
                    1.0
                };
                let a = view.point(plot, origin);
                let b = view.point(plot, pos);
                let point = [start[0] + (b[0] - a[0]), start[1] + (b[1] - a[1]) * factor];
                pending.drag = if pos == origin {
                    None
                } else {
                    source.propose(pending.pick, point)
                };
            }
        }
        if response.drag_stopped_by(button) {
            self.scrubbing = false;
            if let Some(drag) = self.pending.take().and_then(|pending| pending.drag) {
                self.commit(source, drag, action);
            }
        }
    }

    fn keyboard(&mut self, ui: &Ui, source: Source<'_>, view: &mut View, action: &mut Action) {
        let modifiers = ui.input(|i| i.modifiers);
        if modifiers.command || modifiers.alt || modifiers.ctrl {
            return;
        }
        let pressed = |key| ui.input_mut(|i| i.consume_key(modifiers, key));
        if pressed(Hotkey::F) {
            *view = View::fit(source);
            return;
        }
        let keys = source.keys();
        let selected = self.selected.and_then(|pick| pick.index(keys));
        let jump = if pressed(Hotkey::Home) {
            keys.first()
        } else if pressed(Hotkey::End) {
            keys.last()
        } else if pressed(Hotkey::PageUp) {
            keys.get(selected.unwrap_or(keys.len()).saturating_sub(1))
        } else if pressed(Hotkey::PageDown) {
            keys.get(selected.map_or(0, |index| index + 1))
        } else {
            None
        };
        if let Some(key) = jump {
            self.pick(source, Pick::key(key.time), action);
            return;
        }
        if pressed(Hotkey::Enter) && !source.read_only() {
            self.selected = source.add(
                [
                    f64::from(source.frame),
                    source.current() * source.multiplier(),
                ],
                action,
            );
            return;
        }
        let dx = i32::from(pressed(Hotkey::ArrowRight)) - i32::from(pressed(Hotkey::ArrowLeft));
        let dy = i32::from(pressed(Hotkey::ArrowUp)) - i32::from(pressed(Hotkey::ArrowDown));
        if pressed(Hotkey::Delete) || pressed(Hotkey::Backspace) {
            if let Some(pick) = self.selected
                && let Some(edit) = source.delete(pick)
            {
                action.edit = Some(edit);
                self.selected = None;
            }
            return;
        }
        if source.read_only() || self.selected.is_none() {
            if dx != 0 {
                self.scrub(source, f64::from(source.frame) + f64::from(dx), action);
            }
            return;
        }
        let Some(pick) = self.selected else { return };
        if (dx != 0 || dy != 0)
            && let Some(mut point) = source.point(keys, pick)
        {
            let step = if modifiers.shift { 0.1 } else { 1.0 };
            point[0] += f64::from(dx) * if pick.side.is_some() { 0.1 * step } else { 1.0 };
            point[1] += f64::from(dy) * step * source.step();
            if let Some(drag) = source.propose(pick, point) {
                self.commit(source, drag, action);
            }
        }
    }
}
