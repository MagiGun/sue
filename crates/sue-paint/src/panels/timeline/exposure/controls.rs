//! The sheet's fixed controls. Narrow layouts move block commands into
//! one menu, keeping the name field and two-tap selection within reach.

use super::grid::{Choice, Grid};
use super::{Cell, Command, State};
use crate::anim::editing::range::Cycle;
use egui::{Event, Key, Rect, Sense, Ui, pos2, vec2};
use sue_wm::Theme;
use sue_wm::icons::Icon;
use sue_wm::ui::{self as wm, Density, ScrollView, Space};

impl State {
    pub(super) fn summary(&self) -> String {
        tr!(
            "timeline-repeat-source",
            first = *self.rows().start() + 1,
            last = *self.rows().end() + 1,
            count = self.columns().count()
        )
    }
}

impl Grid<'_> {
    pub(super) fn controls(
        &self,
        ui: &mut Ui,
        theme: &Theme,
        state: &mut State,
        choice: &mut Choice,
    ) {
        let Some(picked) = self.tracks.get(state.columns()) else {
            if state.cues.count() == 0 {
                ui.label(tr!("sheet-no-columns"));
            }
            return;
        };
        let writable = picked.iter().all(|&track| self.editable(track));
        let single = picked.len() == 1;
        let multiple = state.anchor.row != state.cursor.row;
        if !state.dragging
            && ui.memory(|m| m.focused().is_none())
            && !egui::Popup::is_any_open(ui.ctx())
        {
            self.shortcuts(ui, state, choice, writable);
        }
        let side = Density::of(ui).control_height();
        let gap = theme.space(Space::P4);
        let width = ui.available_width();
        let wide = width >= 444. + side * 3.;
        let (row, _) = ui.allocate_exact_size(vec2(width, side), Sense::hover());
        let mut right = row.right();
        let mut take = |w: f32| {
            let rect = Rect::from_min_size(pos2(right - w, row.top()), vec2(w, side));
            right -= w + gap;
            rect
        };
        let more = if wide {
            wm::button("sheet-timing", &tr!("motion-timing"))
                .icon(Icon::ChevronDown)
                .show_at(ui, take(94.), theme)
        } else {
            wm::icon_button("sheet-actions", Icon::More, &tr!("sheet-actions")).show_at(
                ui,
                take(side),
                theme,
            )
        };
        if wide {
            if wm::icon_button("sheet-paste", Icon::Paste, &tr!("sheet-paste"))
                .enabled(writable && self.paste)
                .show_at(ui, take(side), theme)
                .clicked()
            {
                choice.command = Some(Command::Paste);
            }
            choice.copy = wm::icon_button("sheet-copy", Icon::Copy, &tr!("copy-frames"))
                .show_at(ui, take(side), theme)
                .clicked()
                || choice.copy;
            if wm::button("sheet-blank", &tr!("sheet-blank"))
                .enabled(writable)
                .show_at(ui, take(64.), theme)
                .clicked()
            {
                choice.command = Some(Command::Blank);
            }
            if wm::button("sheet-fill", &tr!("sheet-fill"))
                .hint(&tr!("sheet-fill-tip"))
                .enabled(writable && multiple)
                .show_at(ui, take(82.), theme)
                .clicked()
            {
                choice.command = Some(Command::FillDown);
            }
        }
        let assign = take(side);
        let range_width = (theme.space(Space::P48) + side).min(width * 0.32);
        let range = Rect::from_min_size(row.min, vec2(range_width, side));
        if wm::toggle_button("sheet-extend", &tr!("sheet-extend"), state.extend)
            .hint(&tr!("sheet-extend-tip"))
            .show_at(ui, range, theme)
            .clicked()
        {
            state.extend = !state.extend;
        }
        let entry = Rect::from_min_max(
            pos2(range.right() + gap, row.top()),
            pos2(right, row.bottom()),
        );
        let hint = if !writable {
            tr!("sheet-locked")
        } else if !single {
            tr!("sheet-one-column")
        } else {
            tr!("sheet-cel-name")
        };
        let input = wm::text_field("sheet-name", &mut state.entry)
            .label(&tr!("sheet-cel-name"))
            .hint(&hint)
            .enabled(single && writable)
            .show_at(ui, entry, theme);
        if std::mem::take(&mut state.focus_entry) && single && writable {
            input.request_focus();
        }
        let submitted =
            (input.has_focus() || input.lost_focus()) && ui.input(|i| i.key_pressed(Key::Enter));
        input.on_hover_text(tr!("sheet-name-tip"));
        let ready = single && writable && !state.entry.trim().is_empty();
        let pressed = wm::icon_button("sheet-assign", Icon::Check, &tr!("sheet-assign"))
            .enabled(ready)
            .show_at(ui, assign, theme)
            .clicked();
        if ready && (submitted || pressed) {
            choice.command = Some(Command::Name(state.entry.clone()));
        }
        egui::Popup::menu(&more).show(|ui| {
            let width = ui.ctx().content_rect().width().min(260.) - theme.space(Space::P16);
            ui.set_width(width);
            let max = (ui.ctx().content_rect().height() * 0.64).max(side * 2.);
            ScrollView::vertical("sheet-options")
                .max_height(max)
                .auto_shrink(false, true)
                .show(ui, theme, |ui| {
                    let action = |ui: &mut Ui, name: String, enabled: bool, tip: String| {
                        let button = wm::button(("sheet-item", &name), &name)
                            .ghost()
                            .full_width()
                            .enabled(enabled)
                            .hint(&tip);
                        if button.show(ui, theme).clicked() {
                            ui.close();
                            true
                        } else {
                            false
                        }
                    };
                    if !wide {
                        if action(ui, tr!("copy-frames"), true, String::new()) {
                            choice.copy = true;
                        }
                        if action(
                            ui,
                            tr!("sheet-paste"),
                            self.paste && writable,
                            String::new(),
                        ) {
                            choice.command = Some(Command::Paste);
                        }
                        if action(
                            ui,
                            tr!("sheet-fill"),
                            writable && multiple,
                            tr!("sheet-fill-tip"),
                        ) {
                            choice.command = Some(Command::FillDown);
                        }
                        if action(ui, tr!("blank-cel"), writable, String::new()) {
                            choice.command = Some(Command::Blank);
                        }
                    }
                    if action(ui, tr!("hold-previous"), writable, String::new()) {
                        choice.command = Some(Command::Hold);
                    }
                    ui.separator();
                    for (count, name) in [
                        (1, tr!("sheet-ones")),
                        (2, tr!("sheet-twos")),
                        (3, tr!("sheet-threes")),
                    ] {
                        if action(ui, name, writable, tr!("sheet-step-tip")) {
                            choice.command = Some(Command::Step(count));
                        }
                    }
                    ui.separator();
                    for (ping_pong, name) in [
                        (false, tr!("repeat-selection")),
                        (true, tr!("timeline-ping-pong")),
                    ] {
                        if action(ui, name, writable, tr!("timeline-repeat-help")) {
                            choice.command = Some(Command::Repeat(Cycle {
                                copies: 1,
                                ping_pong,
                            }));
                        }
                    }
                });
        });
    }

    fn shortcuts(&self, ui: &Ui, state: &mut State, choice: &mut Choice, writable: bool) {
        ui.input(|i| {
            let command = i.modifiers.command;
            if (command && i.key_pressed(Key::C))
                || i.events.iter().any(|e| matches!(e, Event::Copy))
            {
                choice.copy = true;
            } else if writable
                && self.paste
                && ((command && i.key_pressed(Key::V))
                    || i.events.iter().any(|e| matches!(e, Event::Paste(_))))
            {
                choice.command = Some(Command::Paste);
            } else if writable && i.key_pressed(Key::Delete) {
                // A single cell loses its assignment, as on the timeline.
                // Clearing a selected block still leaves a bounded gap.
                choice.command = Some(if state.anchor == state.cursor {
                    Command::Hold
                } else {
                    Command::Blank
                });
            } else if !command && !i.modifiers.alt {
                if let Some(key) = [
                    Key::ArrowUp,
                    Key::ArrowDown,
                    Key::ArrowLeft,
                    Key::ArrowRight,
                    Key::Home,
                    Key::End,
                ]
                .into_iter()
                .find(|&k| i.key_pressed(k))
                {
                    state.move_by(key, i.modifiers.shift, self.tracks.len(), self.length);
                    choice.picked = true;
                } else if writable && (i.key_pressed(Key::Enter) || i.key_pressed(Key::F2)) {
                    state.focus_entry = true;
                }
            }
        });
    }

    pub(super) fn footer(
        &self,
        ui: &mut Ui,
        theme: &Theme,
        state: &mut State,
        choice: &mut Choice,
    ) {
        let side = Density::of(ui).control_height();
        let gap = theme.space(Space::P4);
        let width = ui.available_width();
        let (row, _) = ui.allocate_exact_size(vec2(width, side), Sense::hover());
        let button_width = ((width - 3. * gap) / 4.).min(76.);
        let first = Rect::from_min_size(row.min, vec2(button_width, side));
        let locate = first.translate(egui::Vec2::X * (button_width + gap));
        let close = Rect::from_min_size(pos2(row.right() - button_width, row.top()), first.size());
        let mut index = f64::from(state.cursor.row + 1);
        if wm::number_field(("sheet-frame", self.picture), &mut index)
            .range(1.0..=f64::from(self.length))
            .step(1.)
            .speed(0.2)
            .decimals(0)
            .label(&tr!("frame"))
            .show_at(ui, first, theme)
            .changed()
        {
            let row = (index.round() as u32)
                .saturating_sub(1)
                .min(self.length.saturating_sub(1));
            state.pick(
                Cell {
                    col: state.cursor.col,
                    row,
                },
                false,
            );
            choice.picked = true;
            state.reveal = true;
        }
        let find = if button_width < 76. {
            tr!("go-to-frame-go")
        } else {
            tr!("sheet-find-frame")
        };
        if wm::button("sheet-locate", &find)
            .show_at(ui, locate, theme)
            .on_hover_text(tr!("sheet-find-frame"))
            .clicked()
        {
            state.reveal = true;
        }
        let cues = close.translate(-egui::Vec2::X * (button_width + gap));
        if wm::button("sheet-cues", &tr!("sheet-cues"))
            .show_at(ui, cues, theme)
            .on_hover_text(tr!("sheet-cues-tip"))
            .clicked()
        {
            state.cues.open(0, state.cursor.row, false);
        }
        let summary = Rect::from_min_max(
            pos2(locate.right() + gap, row.top()),
            pos2(cues.left() - gap, row.bottom()),
        );
        if summary.width() > side {
            let text = if state.cursor != state.anchor {
                state.summary()
            } else {
                tr!(
                    "pins-frame",
                    frame = state.cursor.row + 1,
                    total = self.length
                )
            };
            let needed = ui
                .painter()
                .layout_no_wrap(
                    text.clone(),
                    theme.text_font(wm::TextRole::Body),
                    theme.text,
                )
                .size()
                .x;
            let compact = if needed > summary.width() {
                if state.anchor.row != state.cursor.row {
                    tr!(
                        "sheet-span",
                        first = *state.rows().start() + 1,
                        last = *state.rows().end() + 1
                    )
                } else {
                    format!("{}/{}", state.cursor.row + 1, self.length)
                }
            } else {
                text.clone()
            };
            ui.place(summary, egui::Label::new(&compact).truncate())
                .on_hover_text(text);
        }
        choice.close = wm::button("sheet-close", &tr!("close"))
            .show_at(ui, close, theme)
            .clicked();
        if state.reveal {
            ui.ctx().request_repaint();
        }
    }
}
