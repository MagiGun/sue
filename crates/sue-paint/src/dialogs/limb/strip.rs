//! The timing strip is a view of the same keys the timeline owns. Drag a
//! diamond to retime a pose or drag between diamonds to scrub.
use super::*;
use egui::{Key, Modifiers, PointerButton, Response, Sense, Shape, Stroke, pos2, vec2};
use std::time::Duration;
use sue_wm::{
    icons::Icon,
    ui::{self, Density, Space},
};

impl Review {
    fn seek(&mut self, frame: u32) {
        self.clock = None;
        self.draft.frame = frame.min(self.length - 1);
        self.warning = None;
    }

    pub(super) fn frames(&mut self) -> Arc<[u32]> {
        self.markers
            .get_or_insert_with(|| {
                let mut keys: Vec<_> = self
                    .draft
                    .rig
                    .times()
                    .into_iter()
                    .filter_map(|t| u32::try_from(anim::frame_index(t, self.rate)).ok())
                    .filter(|f| *f < self.length)
                    .collect();
                keys.dedup();
                keys.into()
            })
            .clone()
    }

    fn play(&mut self, now: f64) {
        if self.clock.take().is_some() || self.length <= 1 || self.draft.release {
            return;
        }
        if self.draft.mode == Mode::Bind && self.draft.ready() {
            self.mode(Mode::Pose);
        }
        if self.draft.frame == self.length - 1 {
            self.seek(0);
        }
        self.clock = Some((now, self.draft.frame));
    }

    pub(super) fn tick(&mut self, ui: &Ui, now: f64) {
        if let Some((start, frame)) = self.clock {
            let fps = self.rate.as_f64().max(1e-6);
            let elapsed = (now - start).max(0.) * fps;
            self.draft.frame =
                ((u64::from(frame) + elapsed as u64) % u64::from(self.length)) as u32;
            ui.ctx().request_repaint_after(Duration::from_secs_f64(
                ((1. - elapsed.fract()) / fps).max(1. / 120.),
            ));
        }
    }

    pub(super) fn shortcuts(&mut self, ui: &Ui, now: f64) {
        if ui.ctx().text_edit_focused()
            || self.grouping
            || self.card.drag.is_some()
            || self.scrub
            || !ui.is_enabled()
        {
            return;
        }
        let modifiers = ui.input(|i| i.modifiers);
        let key = |k| ui.input_mut(|i| i.consume_key(modifiers, k));
        if modifiers.command {
            if key(Key::Z) {
                self.recall(modifiers.shift);
            } else if key(Key::Y) {
                self.recall(true);
            }
        } else if modifiers == Modifiers::NONE {
            if key(Key::Space) {
                self.play(now);
            }
            if key(Key::F) {
                self.card.fit();
            }
            if key(Key::ArrowLeft) {
                self.seek(self.draft.frame.saturating_sub(1));
            }
            if key(Key::ArrowRight) {
                self.seek(self.draft.frame.saturating_add(1));
            }
            if key(Key::Home) {
                self.seek(0);
            }
            if key(Key::End) {
                self.seek(self.length - 1);
            }
            if self.draft.mode == Mode::Pose && self.clock.is_none() {
                if key(Key::K) {
                    self.pose(self.targets(), false);
                }
                if key(Key::R) {
                    self.flip();
                }
                if key(Key::Delete) {
                    self.remove_key();
                }
            }
        }
    }

    fn play_button(&mut self, ui: &mut Ui, theme: &Theme, now: f64) {
        let (icon, tip) = if self.clock.is_some() {
            (Icon::Pause, tr!("board-pause"))
        } else {
            (Icon::Play, tr!("play"))
        };
        if ui::icon_button("limb-play", icon, &tip)
            .enabled(self.length > 1)
            .show(ui, theme)
            .clicked()
        {
            self.play(now);
            ui.ctx().request_repaint();
        }
    }

    /// Playback and the entire scrub gesture stay in the fixed pane, even
    /// when the inspector is scrolled to the last joint setting.
    pub(super) fn scrub_row(&mut self, ui: &mut Ui, theme: &Theme, now: f64) {
        let frame = self.draft.frame;
        let frames = self.frames();
        ui.horizontal(|ui| {
            self.play_button(ui, theme, now);
            self.strip(ui, theme, &frames);
        });
        if frame != self.draft.frame {
            ui.ctx().request_repaint();
        }
    }

    pub(super) fn transport(&mut self, ui: &mut Ui, theme: &Theme, now: f64, split: bool) {
        let frames = self.frames();
        let frame = self.draft.frame;
        let keys = self.draft.mode == Mode::Pose && self.clock.is_none();
        let previous = frames
            .partition_point(|&f| f < frame)
            .checked_sub(1)
            .map(|i| frames[i]);
        let next = frames.get(frames.partition_point(|&f| f <= frame)).copied();
        if !split {
            self.strip(ui, theme, &frames);
        }
        ui.horizontal_wrapped(|ui| {
            if ui::icon_button("limb-prev", Icon::FramePrev, &tr!("limb-prev"))
                .enabled(self.draft.frame > 0)
                .show(ui, theme)
                .clicked()
            {
                self.seek(self.draft.frame.saturating_sub(1));
            }
            if !split {
                self.play_button(ui, theme, now);
            }
            if ui::icon_button("limb-next", Icon::FrameNext, &tr!("limb-next"))
                .enabled(self.draft.frame < self.length - 1)
                .show(ui, theme)
                .clicked()
            {
                self.seek(self.draft.frame + 1);
            }
            let mut n = f64::from(self.draft.frame) + 1.;
            if ui::number_field("limb-frame", &mut n)
                .range(1.0..=f64::from(self.length))
                .decimals(0)
                .step(1.)
                .speed(0.2)
                .label(&tr!("frame"))
                .width(theme.space(Space::P48) + theme.space(Space::P24))
                .show(ui, theme)
                .changed()
            {
                self.seek((n.round() as u32).saturating_sub(1));
            }
            if self.draft.mode == Mode::Pose {
                if ui::icon_button("limb-add", Icon::KeyframeAdd, &tr!("limb-key"))
                    .enabled(keys)
                    .show(ui, theme)
                    .clicked()
                {
                    self.pose(self.targets(), false);
                }
                if ui::icon_button("limb-delete", Icon::Delete, &tr!("delete-keyframe"))
                    .enabled(keys && frames.binary_search(&self.movement_frame()).is_ok())
                    .show(ui, theme)
                    .clicked()
                {
                    self.remove_key();
                }
            }
        });
        let movement = self.movement_frame();
        if self.draft.mode != Mode::Bind && movement != self.draft.frame {
            crate::dialogs::note(
                ui,
                &tr!("actor-timing-pose-held", frame = movement + 1),
                theme,
            );
        }
        if !frames.is_empty() {
            ui.horizontal_wrapped(|ui| {
                if ui::button("limb-back", &tr!("pins-prev"))
                    .enabled(previous.is_some())
                    .show(ui, theme)
                    .clicked()
                    && let Some(f) = previous
                {
                    self.seek(f);
                }
                if ui::button("limb-forward", &tr!("pins-next"))
                    .enabled(next.is_some())
                    .show(ui, theme)
                    .clicked()
                    && let Some(f) = next
                {
                    self.seek(f);
                }
                let progress = if split {
                    format!("{} / {}", self.draft.frame + 1, self.length)
                } else {
                    tr!(
                        "pins-frame",
                        frame = self.draft.frame + 1,
                        total = self.length
                    )
                };
                crate::dialogs::note(ui, &progress, theme);
            });
        }
        if frame != self.draft.frame {
            ui.ctx().request_repaint();
        }
    }

    fn strip(&mut self, ui: &mut Ui, theme: &Theme, frames: &[u32]) {
        let height = Density::of(ui).control_height();
        let (area, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click_and_drag());
        response
            .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Canvas, true, tr!("limb-strip")));
        let r = theme.space(Space::P4);
        let strip = area.shrink(2. * r);
        let dx = strip.width() / (self.length - 1).max(1) as f32;
        let x = |frame: u32| strip.left() + dx * frame as f32;
        if self.length > 1 && dx > 0. {
            self.scrub_strip(ui, &response, strip, dx, r, frames);
        }
        let y = strip.center().y;
        let p = ui.painter_at(area);
        p.rect_filled(area, theme.control_radius, theme.surface(0));
        p.hline(strip.x_range(), y, theme.hairline());
        let every = (self.rate.as_f64().round() as u32).max(self.length.div_ceil(80));
        for f in (0..self.length).step_by(every as usize) {
            p.vline(x(f), strip.top() - r..=strip.top(), theme.hairline());
        }
        let playhead = x(self.draft.frame);
        p.vline(playhead, area.y_range(), theme.selected_stroke());
        let movement = self.movement_frame();
        let mut last = f32::NEG_INFINITY;
        for &frame in frames {
            let x = x(frame);
            let selected = frame == movement;
            if !selected && x - last < theme.hairline().width {
                continue;
            }
            last = x;
            let radius = if selected { r * 1.5 } else { r };
            let points = vec![
                pos2(x - radius, y),
                pos2(x, y - radius),
                pos2(x + radius, y),
                pos2(x, y + radius),
            ];
            let fill = if selected {
                theme.border_active
            } else {
                theme.text_muted()
            };
            p.add(Shape::convex_polygon(
                points,
                fill,
                Stroke::new(theme.hairline().width, theme.text),
            ));
        }
    }

    fn scrub_strip(
        &mut self,
        ui: &Ui,
        response: &Response,
        strip: egui::Rect,
        step: f32,
        r: f32,
        frames: &[u32],
    ) {
        let primary = PointerButton::Primary;
        let last = self.length - 1;
        let frame_at = |x: f32| (((x - strip.left()) / step).round() as u32).min(last);
        let cursor = response
            .interact_pointer_pos()
            .or_else(|| ui.input(|i| i.pointer.interact_pos()));
        let clicked = response.clicked_by(primary);
        let started = response.drag_started_by(primary);
        let stopped = response.drag_stopped_by(primary);
        if (clicked || started)
            && let Some(origin) = if clicked {
                cursor
            } else {
                ui.input(|i| i.pointer.press_origin()).or(cursor)
            }
        {
            response.request_focus();
            let from = frame_at(origin.x);
            let near = frames.partition_point(|&f| f < from);
            let key = frames[near.saturating_sub(1)..(near + 1).min(frames.len())]
                .iter()
                .copied()
                .min_by_key(|&f| f.abs_diff(from))
                .filter(|f| {
                    (strip.left() + *f as f32 * step - origin.x).hypot(origin.y - strip.center().y)
                        <= r * 1.75
                });
            let frame = key.unwrap_or(from);
            self.seek(frame);
            if clicked {
                return;
            }
            self.scrub = true;
            if let Some(key) = key
                && self.draft.mode == Mode::Pose
            {
                self.moving_key = Some((key, self.draft.clone()));
            }
        }
        if self.scrub
            && (stopped || response.dragged_by(primary))
            && let Some(cursor) = cursor
        {
            let frame = frame_at(cursor.x);
            if let Some((from, before)) = self.moving_key.clone() {
                // The pressed diamond identifies an exact key, even when
                // it was authored between ticks in the graph editor.
                let to = if frame == from {
                    from
                } else {
                    before.rig.movement_frame(frame)
                };
                let mut revised = before.clone();
                if to != from && revised.rig.move_key(self.at(from), self.at(to)) {
                    revised.frame = frame;
                    self.draft = revised;
                    self.warning = None;
                    self.record(before, true);
                } else {
                    if self.draft != before {
                        self.draft = before;
                        self.invalidate();
                    }
                    if to != from {
                        self.warning = Some(tr!("limb-collision"));
                    } else {
                        self.seek(frame);
                    }
                    if stopped && self.grouping {
                        self.undo.pop_back();
                        self.grouping = false;
                    }
                }
            } else {
                self.seek(frame);
            }
            ui.ctx().request_repaint();
        }
    }
}
