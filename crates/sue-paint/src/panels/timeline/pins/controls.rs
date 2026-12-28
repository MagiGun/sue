//! Pose transport and numeric controls. Each drag in this dialog is
//! one local undo step, including drags on a numeric field.

use super::*;
use egui::{Key, Modifiers, RichText, Sense, Shape, Stroke, Ui, Vec2, pos2, vec2};
use std::time::Duration;
use sue_wm::Theme;
use sue_wm::ui::{self as wm_ui, TextRole, Tip};

fn button(ui: &mut Ui, theme: &Theme, id: &'static str, name: &str, enabled: bool) -> bool {
    wm_ui::button(id, name)
        .enabled(enabled)
        .show(ui, theme)
        .clicked()
}

fn caption(ui: &mut Ui, theme: &Theme, text: String) {
    ui.label(
        RichText::new(text)
            .font(theme.text_font(TextRole::Caption))
            .color(theme.text_muted()),
    );
}

fn choose(
    ui: &mut Ui,
    theme: &Theme,
    id: &'static str,
    names: &[String],
    current: usize,
    label: &str,
) -> usize {
    let mut index = current;
    let density = wm_ui::Density::of(ui);
    let width = density.number_box() + density.icon_button();
    let (rect, _) = ui.allocate_exact_size(vec2(width, density.row()), Sense::hover());
    wm_ui::dropdown(id, &mut index, names)
        .label(label)
        .show_at(ui, rect, theme);
    index
}

impl Form {
    fn toolbar(&mut self, ui: &mut Ui, theme: &Theme) {
        let editing =
            self.drag.is_none() && self.marker_drag.is_none() && self.number_drag.is_none();
        let empty = self.draft.rig.is_empty();
        ui.horizontal_wrapped(|ui| {
            for (bind, id, name) in [
                (true, "pins-bind", tr!("pins-bind")),
                (false, "pins-pose", tr!("pins-pose")),
            ] {
                if wm_ui::toggle_button(id, &name, self.draft.bind == bind)
                    .enabled(editing && (bind || !empty))
                    .show(ui, theme)
                    .clicked()
                {
                    self.draft.bind = bind;
                    self.playing = None;
                    self.error = None;
                }
            }
            if button(
                ui,
                theme,
                "pins-undo",
                &tr!("undo"),
                editing && !self.undo.is_empty(),
            ) {
                self.history(false);
            }
            if button(
                ui,
                theme,
                "pins-redo",
                &tr!("redo"),
                editing && !self.redo.is_empty(),
            ) {
                self.history(true);
            }
            if button(ui, theme, "pins-fit", &tr!("fit"), true) {
                self.preview.fit();
            }
            if wm_ui::checkbox("pins-solo", &tr!("pins-solo"), self.solo)
                .show(ui, theme)
                .clicked()
            {
                self.solo = !self.solo;
            }
            caption(
                ui,
                theme,
                tr!(
                    "pins-layer",
                    name = self.layer_name.clone(),
                    count = self.draft.rig.len()
                ),
            );
        });
    }

    fn field(&mut self, ui: &mut Ui, theme: &Theme) {
        let i = self.draft.index;
        let Some(pin) = self.draft.rig.pin(i, self.time()) else {
            return;
        };
        let mut point = if self.draft.bind { pin.from } else { pin.to };
        let mut changed = false;
        let mut stopped = false;
        for (axis, label) in [tr!("pins-x"), tr!("pins-y")].into_iter().enumerate() {
            let size = f64::from(self.draft.rig.size()[axis]);
            let rest = f64::from(pin.from[axis]);
            let range = if self.draft.bind {
                0.0..=size
            } else {
                (rest - 4. * size)..=(rest + 4. * size)
            };
            let mut value = f64::from(point[axis]);
            ui.label(if axis == 0 {
                tr!("pins-horizontal")
            } else {
                tr!("pins-vertical")
            });
            let response = wm_ui::number_field(
                ("pin-axis", i, self.draft.frame, self.draft.bind, axis),
                &mut value,
            )
            .range(range)
            .step(0.25)
            .speed(0.25)
            .decimals(2)
            .width(80.)
            .label(&label)
            .show(ui, theme);
            let response = wm_ui::tooltip(response, &Tip::new(&label), theme);
            if response.dragged() && self.number_drag.is_none() {
                self.number_drag = Some(self.draft.clone());
            }
            stopped |= response.drag_stopped();
            if response.changed() {
                point[axis] = value as f32;
                changed = true;
            }
        }
        if changed {
            let before = self.draft.clone();
            self.place(point);
            if self.number_drag.is_none() {
                self.remember(before);
            }
            ui.ctx().request_repaint();
        }
        if (stopped || !ui.input(|i| i.pointer.primary_down()))
            && let Some(before) = self.number_drag.take()
        {
            self.remember(before);
        }
    }

    fn inspector(&mut self, ui: &mut Ui, theme: &Theme) {
        if self.draft.rig.is_empty() {
            return;
        }
        ui.horizontal_wrapped(|ui| {
            let names: Vec<_> = (1..=self.draft.rig.len())
                .map(|n| tr!("pins-label", number = n))
                .collect();
            self.draft.index = choose(
                ui,
                theme,
                "pin-index",
                &names,
                self.draft.index,
                &tr!("anim-pins"),
            );
            self.field(ui, theme);
            if !self.draft.bind {
                let names = [
                    tr!("keyframe-smooth"),
                    tr!("keyframe-linear"),
                    tr!("keyframe-hold"),
                ];
                let i = Ease::ALL
                    .iter()
                    .position(|ease| *ease == self.ease())
                    .unwrap_or(0);
                let next = choose(
                    ui,
                    theme,
                    "pin-ease",
                    &names,
                    i,
                    &tr!("keyframe-interpolation"),
                );
                if next != i
                    && let Some(&ease) = Ease::ALL.get(next)
                {
                    self.ease = ease;
                    let before = self.draft.clone();
                    let time = self.time();
                    self.draft.rig.set_ease(self.draft.index, time, ease);
                    self.remember(before);
                }
            }
            if button(ui, theme, "pins-remove", &tr!("pins-remove"), true) {
                self.remove();
            }
        });
        if !self.draft.bind {
            let keyed = self.draft.rig.ease(self.draft.index, self.time()).is_some();
            ui.horizontal_wrapped(|ui| {
                if button(ui, theme, "pins-key", &tr!("pins-key"), true) {
                    self.key(false, false);
                }
                if button(ui, theme, "pins-key-all", &tr!("pins-key-all"), true) {
                    self.key(true, false);
                }
                if button(ui, theme, "pins-rest", &tr!("pins-rest"), true) {
                    self.key(false, true);
                }
                if button(ui, theme, "pins-clear", &tr!("pins-clear"), keyed) {
                    self.delete_key();
                }
            });
        }
    }

    fn keyboard(&mut self, ui: &Ui, now: f64) {
        if ui.ctx().text_edit_focused()
            || self.drag.is_some()
            || self.marker_drag.is_some()
            || self.number_drag.is_some()
            || !ui.is_enabled()
        {
            return;
        }
        let modifiers = ui.input(|i| i.modifiers);
        let press = |key| ui.input_mut(|i| i.consume_key(modifiers, key));
        if modifiers.command {
            if press(Key::Z) {
                self.history(modifiers.shift);
            } else if press(Key::Y) {
                self.history(true);
            }
        } else if modifiers == Modifiers::NONE {
            if press(Key::Space) {
                self.toggle_play(now);
            }
            if press(Key::F) {
                self.preview.fit();
            }
            if press(Key::ArrowLeft) {
                self.seek(self.draft.frame.saturating_sub(1));
            }
            if press(Key::ArrowRight) {
                self.seek(self.draft.frame.saturating_add(1));
            }
            if press(Key::Home) {
                self.seek(0);
            }
            if press(Key::End) {
                self.seek(self.length - 1);
            }
            if self.playing.is_none() && press(Key::Delete) {
                if self.draft.bind {
                    self.remove();
                } else {
                    self.delete_key();
                }
            }
        }
    }

    fn scrub(&mut self, ui: &Ui, response: &egui::Response, strip: egui::Rect, keys: &[u32]) {
        let last = self.length - 1;
        let frame = |x: f32| {
            let t = ((x - strip.left()) / strip.width().max(1.)).clamp(0., 1.);
            (last as f32 * t).round() as u32
        };
        let nearby = |x: f32| {
            let at = keys.partition_point(|&key| key < frame(x));
            keys[at.saturating_sub(1)..(at + 1).min(keys.len())]
                .iter()
                .copied()
                .filter_map(|key| {
                    let distance =
                        (strip.left() + strip.width() * key as f32 / last.max(1) as f32 - x).abs();
                    (distance <= 7.).then_some((key, distance))
                })
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .map(|(key, _)| key)
        };
        if !self.draft.bind
            && self.playing.is_none()
            && response.drag_started()
            && let Some(key) = ui
                .input(|i| i.pointer.press_origin())
                .and_then(|pos| nearby(pos.x))
        {
            self.marker_drag = Some((key, self.draft.clone()));
        }
        if self.marker_drag.is_some()
            && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape))
        {
            if let Some((_, before)) = self.marker_drag.take() {
                self.draft = before;
            }
            self.error = None;
            self.preview.invalidate();
            return;
        }
        if (response.dragged() || response.clicked() || response.drag_stopped())
            && let Some(pos) = response.interact_pointer_pos()
        {
            response.request_focus();
            let to = frame(pos.x);
            if self.marker_drag.is_some() {
                self.drag_key(to);
            } else if response.clicked() {
                self.seek(nearby(pos.x).unwrap_or(to));
            } else {
                self.seek(to);
            }
        }
        if response.drag_stopped()
            && let Some((_, before)) = self.marker_drag.take()
        {
            self.remember(before);
        } else if !ui.input(|i| i.pointer.any_down())
            && let Some((_, before)) = self.marker_drag.take()
        {
            self.draft = before;
            self.error = None;
            self.preview.invalidate();
        }
    }

    fn transport(&mut self, ui: &mut Ui, theme: &Theme, now: f64) {
        let frames = self.key_frames();
        let prev = frames
            .iter()
            .copied()
            .rev()
            .find(|&frame| frame < self.draft.frame);
        let next = frames
            .iter()
            .copied()
            .find(|&frame| frame > self.draft.frame);
        ui.horizontal_wrapped(|ui| {
            let play = if self.playing.is_some() {
                tr!("board-pause")
            } else {
                tr!("play")
            };
            if button(
                ui,
                theme,
                "pins-play",
                &play,
                !self.draft.rig.is_empty() && self.length > 1,
            ) {
                self.toggle_play(now);
            }
            if button(ui, theme, "pins-prev", &tr!("pins-prev"), prev.is_some())
                && let Some(frame) = prev
            {
                self.seek(frame);
            }
            if button(ui, theme, "pins-next", &tr!("pins-next"), next.is_some())
                && let Some(frame) = next
            {
                self.seek(frame);
            }
            let mut frame = f64::from(self.draft.frame + 1);
            if wm_ui::number_field("pins-frame", &mut frame)
                .range(1.0..=f64::from(self.length))
                .step(1.)
                .speed(0.25)
                .decimals(0)
                .width(76.)
                .label(&tr!("frame"))
                .show(ui, theme)
                .changed()
            {
                self.seek((frame.round() as u32).saturating_sub(1));
            }
            caption(
                ui,
                theme,
                tr!(
                    "pins-frame",
                    frame = self.draft.frame + 1,
                    total = self.length
                ),
            );
        });
        let density = wm_ui::Density::of(ui);
        let (strip, response) = ui.allocate_exact_size(
            vec2(ui.available_width().max(density.min_hit()), density.row()),
            Sense::click_and_drag(),
        );
        response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::Canvas, true, tr!("pins-frame-tip"))
        });
        let marker = crate::canvas::marks::ring_small(theme);
        let horizontal = strip.shrink(marker + theme.space(wm_ui::Space::P4));
        let last = self.length - 1;
        self.scrub(ui, &response, horizontal, &frames);
        let x =
            |frame: u32| horizontal.left() + horizontal.width() * frame as f32 / last.max(1) as f32;
        let painter = ui.painter();
        painter.rect_filled(strip, theme.corner(wm_ui::Radius::Sm), theme.surface(0));
        painter.hline(horizontal.x_range(), strip.center().y, theme.hairline());
        let edge = Stroke::new(theme.hairline().width, theme.text);
        let tick = Stroke::new(edge.width, theme.border_strong_on(theme.surface(0)));
        let tick_top = strip.top() + theme.space(wm_ui::Space::P2);

        let beat = self.rate.as_f64().round().max(1.) as u32;
        let every = beat.max(self.length.div_ceil(80));
        for frame in (0..self.length).step_by(every as usize) {
            painter.vline(x(frame), tick_top..=tick_top + marker, tick);
        }
        let movement = self.movement_frame();
        let mut previous = f32::NEG_INFINITY;
        for &frame in frames.iter() {
            if self
                .marker_drag
                .as_ref()
                .is_some_and(|(from, _)| *from == frame)
            {
                continue;
            }
            let center = pos2(x(frame), strip.center().y);
            if center.x - previous < 3. && movement != frame {
                continue;
            }
            previous = center.x;
            let a = Vec2::X * marker;
            let b = Vec2::Y * marker;
            let color = if movement == frame {
                theme.focus()
            } else {
                theme.text_muted()
            };
            painter.add(Shape::convex_polygon(
                vec![center - b, center + a, center + b, center - a],
                color,
                edge,
            ));
        }
        if let Some((from, _)) = &self.marker_drag {
            let target = if *from == self.draft.frame {
                *from
            } else {
                movement
            };
            let center = pos2(x(target), strip.center().y);
            let raised = marker + Theme::STRONG_STROKE / 2.;
            let a = Vec2::X * raised;
            let b = Vec2::Y * raised;
            painter.add(Shape::convex_polygon(
                vec![center - b, center + a, center + b, center - a],
                theme.focus(),
                edge,
            ));
        }
        painter.vline(
            x(self.draft.frame),
            strip.y_range(),
            theme.selected_stroke(),
        );
        wm_ui::tooltip(response, &Tip::new(&tr!("pins-frame-tip")), theme);
    }

    pub(crate) fn ui(&mut self, ui: &mut Ui, theme: &Theme, arena: &Arena) {
        let now = ui.input(|i| i.time);
        self.tick(now);
        self.keyboard(ui, now);
        self.toolbar(ui, theme);
        self.transport(ui, theme, now);
        self.canvas(ui, theme, arena);
        let movement = self.movement_frame();
        if !self.draft.bind && movement != self.draft.frame {
            caption(
                ui,
                theme,
                tr!("actor-timing-pose-held", frame = movement + 1),
            );
        }
        ui.add_enabled_ui(self.playing.is_none(), |ui| self.inspector(ui, theme));
        if let Some(reason) = &self.error {
            ui.label(RichText::new(reason).color(theme.warning()));
        } else {
            let help = if self.playing.is_some() {
                tr!("pins-play-tip")
            } else if self.draft.bind {
                tr!("pins-place-tip")
            } else {
                tr!("pins-pose-tip")
            };
            caption(ui, theme, help);
        }
        if self.new_timeline {
            caption(ui, theme, tr!("pins-new-timeline"));
        }
        if self.playing.is_some() {
            ui.ctx().request_repaint_after(Duration::from_secs_f64(
                1.0 / self.rate.as_f64().clamp(1., 60.),
            ));
        }
    }
}
