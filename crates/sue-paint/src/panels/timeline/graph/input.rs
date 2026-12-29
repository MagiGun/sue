//! Plot navigation, frame scrubbing and non-destructive drag preview.

use super::group::{Grip, Hold, Marquee};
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
    /// The studio's Delete shortcut goes to the chosen keys while the
    /// plot has the keyboard, and never to the drawing.
    pub(crate) fn take_delete(&mut self, focus: Option<egui::Id>) -> bool {
        self.erase = self.open && focus.is_some() && focus == self.plot;
        self.erase
    }

    pub(super) fn delete(&mut self, source: Source<'_>, action: &mut Action) {
        if let Some(edit) = source.delete(&self.chosen()) {
            action.edit = Some(edit);
            self.selected = None;
            self.group.times.clear();
        }
    }

    fn pick(&mut self, source: Source<'_>, pick: Pick, action: &mut Action) {
        self.selected = Some(pick);
        action.frame = Some(source.snap(crate::anim::frame_index(pick.time, source.rate) as f64));
    }

    fn scrub(&mut self, source: Source<'_>, frame: f64, action: &mut Action) {
        let frame = source.snap(frame);
        let pick = Pick::key(source.time(frame));
        if self.group.times.is_empty() && pick.index(source.keys()).is_some() {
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
        self.plot = Some(response.id);
        let erase = std::mem::take(&mut self.erase);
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
            if self.idle() && !self.cancelled {
                if erase {
                    self.delete(source, action);
                }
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
        let reach = group::reach(ui);
        // Shift and Ctrl choose keys, as they do on the tracks. Without
        // them a drag on empty space scrubs, unless choosing is held on.
        let extend = ui.input(|i| i.modifiers.shift || i.modifiers.command || i.modifiers.ctrl);
        let choosing = extend || self.group.picking;
        if response.hovered()
            && self.idle()
            && let Some(pos) = ui.ctx().pointer_hover_pos()
        {
            navigate(ui, view, plot, pos);
            let point = view.hit(plot, pos, source, self.handled(), reach);
            let side = self.group.side_at((plot, *view), source, pos, reach);
            ui.ctx()
                .set_cursor_icon(if point.is_some() && !source.read_only() {
                    CursorIcon::Grab
                } else if let Some(side) = side.filter(|_| point.is_none()) {
                    side.cursor()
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
            let hit = view.hit(plot, at, source, self.handled(), reach);
            if let Some(pick) = hit.filter(|pick| choosing && pick.side.is_none()) {
                self.toggle(pick.time);
            } else if let Some(pick) = hit {
                self.group.times.clear();
                self.pick(source, pick, action);
            } else if response.double_clicked() && plot.contains(at) && !source.read_only() {
                self.group.times.clear();
                self.selected = source.add(point, action);
            } else {
                if !extend {
                    self.group.times.clear();
                }
                self.scrub(source, point[0], action);
            }
        }
        if response.drag_started_by(button)
            && let Some(origin) = ui.input(|i| i.pointer.press_origin()).or(pos)
        {
            response.request_focus();
            let revision = source.entity.revision();
            let hold = |grip| Hold {
                grip,
                revision,
                origin,
                op: None,
            };
            if let Some(pick) = view.hit(plot, origin, source, self.handled(), reach) {
                if pick.side.is_some() || !self.group.holds(pick.time) {
                    if extend && pick.side.is_none() && !self.chosen().contains(&pick.time) {
                        self.toggle(pick.time);
                    } else {
                        self.group.times.clear();
                    }
                }
                self.pick(source, pick, action);
                let several = !self.group.times.is_empty();
                if !source.read_only() && several {
                    self.group.hold = Some(hold(Grip::Key(pick.time)));
                } else if !source.read_only() {
                    self.pending = Some(Pending {
                        pick,
                        revision,
                        origin: Some(origin),
                        drag: None,
                    });
                }
            } else if let Some(side) = self.group.side_at((plot, *view), source, origin, reach) {
                self.group.hold = Some(hold(side));
            } else if choosing && plot.expand(3.0).contains(origin) {
                // Shift adds to a group chosen before, not to the one key
                // that is only marked because the playhead stands on it.
                let kept = if ui.input(|i| i.modifiers.shift) {
                    self.group.times.clone()
                } else {
                    Vec::new()
                };
                self.group.marquee = Some(Marquee {
                    from: origin,
                    to: origin,
                    kept,
                });
            } else {
                self.scrubbing = true;
            }
        }
        if (response.dragged_by(button) || response.drag_stopped_by(button))
            && let Some(pos) = pos
        {
            // Shift makes fine value adjustments possible without a very
            // tall palette.
            let fine = if ui.input(|i| i.modifiers.shift) {
                0.1
            } else {
                1.0
            };
            if self.scrubbing {
                self.scrub(source, view.point(plot, pos)[0], action);
            } else if let Some(marquee) = &mut self.group.marquee {
                marquee.to = pos;
            } else if let Some(hold) = &mut self.group.hold {
                ui.ctx().set_cursor_icon(hold.grip.cursor());
                let a = view.point(plot, hold.origin);
                let b = view.point(plot, pos);
                let delta = [b[0] - a[0], (b[1] - a[1]) * fine];
                hold.op = source.group_op(&self.group.times, hold.grip, delta);
            } else if let Some(pending) = &mut self.pending
                && let Some(origin) = pending.origin
                && let Some(start) = source.point(source.keys(), pending.pick)
            {
                ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
                // Keep the initial grab offset.
                let a = view.point(plot, origin);
                let b = view.point(plot, pos);
                let point = [start[0] + (b[0] - a[0]), start[1] + (b[1] - a[1]) * fine];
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
            if self.group.marquee.is_some() {
                let times = self.group.shown(plot, *view, source);
                self.group.marquee = None;
                self.choose_keys(times);
            }
            if let Some(hold) = self.group.hold.take()
                && let Some(op) = hold.op
            {
                self.commit_group(source, hold.grip, op, action);
            }
        }
    }

    fn idle(&self) -> bool {
        self.pending.is_none() && !self.group.busy() && !self.scrubbing
    }

    /// The key whose handles are drawn: a group has none.
    fn handled(&self) -> Option<Pick> {
        self.selected.filter(|_| self.group.times.is_empty())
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
            self.group.times.clear();
            self.pick(source, Pick::key(key.time), action);
            return;
        }
        if pressed(Hotkey::Enter) && !source.read_only() {
            self.group.times.clear();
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
            self.delete(source, action);
            return;
        }
        if source.read_only() || self.selected.is_none() {
            if dx != 0 {
                self.scrub(source, f64::from(source.frame) + f64::from(dx), action);
            }
            return;
        }
        let Some(pick) = self.selected else { return };
        if !self.group.times.is_empty() {
            let step = if modifiers.shift { 0.1 } else { 1.0 };
            let delta = [f64::from(dx), f64::from(dy) * step * source.step()];
            let grip = Grip::Key(pick.time);
            if (dx != 0 || dy != 0)
                && let Some(op) = source.group_op(&self.group.times, grip, delta)
            {
                self.commit_group(source, grip, op, action);
            }
            return;
        }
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
