//! One frame or heading at a time. Keep the commit controls in view
//! even on a phone with the software keyboard open.

use super::{Action, Camera, Cues, Dialogue, Draft, Editor, HOLD, Panel, reading};
use egui::{Rect, Sense, Ui, vec2};
use sue_wm::{
    Theme,
    icons::Icon,
    ui::{self as wm, Density, ScrollView, Space},
};

#[derive(Clone, Copy)]
pub(super) enum Browse {
    Cell(usize, u32),
    Add,
    Toggle,
}

fn room(ui: &Ui, theme: &Theme) -> f32 {
    // The vertical scroller can reserve part of the right edge. Do not
    // offer that space to a button, even while a scrollbar is fading.
    let clip = ui.clip_rect().right() - ui.cursor().left();
    (ui.available_width().min(clip) - theme.space(Space::P4)).max(1.)
}

fn row(ui: &mut Ui, theme: &Theme) -> Rect {
    let size = vec2(room(ui, theme), Density::of(ui).control_height());
    ui.allocate_exact_size(size, Sense::hover()).0
}

impl Editor {
    fn typed(&self, data: &Cues) -> bool {
        let Draft::Cell { values, .. } = &self.draft else {
            return false;
        };
        let original = data
            .cell(self.kind, self.track, self.frame)
            .unwrap_or_default();
        if original.first().is_some_and(|s| s == HOLD) {
            values.first().is_none_or(|v| !v.is_empty()) || values.get(1..) != original.get(1..)
        } else {
            values.as_slice() != original
        }
    }

    // Recheck after drawing the fields. A click and a text commit can
    // arrive in the same pass. Keep the typed draft in that case.
    pub(super) fn browse(&mut self, panel: &Panel, next: Browse, length: u32) -> bool {
        let data = &panel.data;
        if !matches!(self.draft, Draft::Cell { .. }) {
            return false;
        }
        match next {
            Browse::Toggle => {
                if self.typed(data) {
                    return false;
                }
                let Draft::Cell { hold, .. } = &mut self.draft else {
                    return false;
                };
                if !*hold
                    && (self.frame == 0
                        || data.cell(self.kind, self.track, self.frame - 1).is_none())
                {
                    return false;
                }
                *hold = !*hold;
            }
            _ if self.dirty(data) => return false,
            Browse::Cell(index, frame) if index < panel.count() && frame < length => {
                *self = Self::cell(data, index, frame);
            }
            Browse::Add => *self = Self::add(self.kind, self.frame),
            _ => return false,
        }
        true
    }

    fn dirty(&self, data: &Cues) -> bool {
        match &self.draft {
            Draft::Add(name) => !name.trim().is_empty(),
            Draft::Rename(name) => name != &data.names(self.kind)[self.track],
            Draft::Cell { hold, .. } => {
                let original_hold = data
                    .cell(self.kind, self.track, self.frame)
                    .and_then(|values| values.first())
                    .is_some_and(|s| s == HOLD);
                original_hold != *hold || self.typed(data)
            }
        }
    }

    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        theme: &Theme,
        panel: &Panel,
        length: u32,
    ) -> Action {
        let data = &panel.data;
        let side = Density::of(ui).control_height();
        let available = ui
            .available_height()
            .min(ui.clip_rect().bottom() - ui.cursor().top());
        let height = (available - side - ui.spacing().item_spacing.y).max(side);
        let cell = matches!(self.draft, Draft::Cell { .. });
        let mut arrangement = None;
        ScrollView::vertical(("sheet-cue-editor", cell))
            .max_height(height)
            .min_scrolled_height(0.)
            .auto_shrink(false, false)
            .show(ui, theme, |ui| {
                if cell {
                    wm::input::dropdown_wheel_on_focus(ui, |ui| {
                        self.cell_form(ui, theme, panel, length, height);
                    });
                } else {
                    self.heading_form(ui, theme, panel);
                    if matches!(self.draft, Draft::Rename(_)) {
                        arrangement = self.arrange(ui, theme, data);
                    }
                }
                ui.label(tr!("sheet-cue-note"));
            });

        let dirty = self.dirty(data);
        let clear = matches!(self.draft, Draft::Cell { .. })
            && data.cell(self.kind, self.track, self.frame).is_some();
        let width = ui.available_width();
        let gap = theme.space(Space::P4);
        let (row, _) = ui.allocate_exact_size(vec2(width, side), Sense::hover());
        let button = ((width - 2. * gap) / 3.).min(112.);
        let first = Rect::from_min_size(row.min, vec2(button, side));
        let last = first.translate(egui::Vec2::X * (width - button));
        if wm::button("sheet-cue-cancel", &tr!("cancel"))
            .show_at(ui, first, theme)
            .clicked()
        {
            return Action::Cancel;
        }
        if clear
            && wm::button("sheet-cue-clear", &tr!("clear"))
                .enabled(!dirty)
                .show_at(ui, last.translate(-egui::Vec2::X * (button + gap)), theme)
                .clicked()
        {
            return Action::Clear;
        }
        let submit = if matches!(self.draft, Draft::Add(_)) {
            tr!("sheet-cue-add")
        } else {
            tr!("sheet-cue-apply")
        };
        if wm::button("sheet-cue-apply", &submit)
            .primary()
            .enabled(dirty)
            .show_at(ui, last, theme)
            .clicked()
        {
            return Action::Apply;
        }
        arrangement.unwrap_or(Action::Stay)
    }

    fn arrange(&self, ui: &mut Ui, theme: &Theme, data: &Cues) -> Option<Action> {
        use crate::anim::xdts::ColumnEdit;
        let mut result = None;
        let ready = !self.dirty(data);
        let columns = data.names(self.kind).len();
        if columns > 1 {
            ui.horizontal_wrapped(|ui| {
                if wm::button("sheet-cue-left", &tr!("sheet-cue-move-left"))
                    .enabled(ready && self.track > 0)
                    .show(ui, theme)
                    .clicked()
                {
                    result = Some(Action::Arrange(ColumnEdit::MoveTo(
                        self.track.saturating_sub(1),
                    )));
                }
                if wm::button("sheet-cue-right", &tr!("sheet-cue-move-right"))
                    .enabled(ready && self.track + 1 < columns)
                    .show(ui, theme)
                    .clicked()
                {
                    result = Some(Action::Arrange(ColumnEdit::MoveTo(self.track + 1)));
                }
            });
        }
        let empty = data.can_remove_empty(self.kind, self.track);
        if wm::button("sheet-cue-delete", &tr!("sheet-cue-remove-empty"))
            .enabled(ready && empty)
            .show(ui, theme)
            .clicked()
        {
            result = Some(Action::Arrange(ColumnEdit::RemoveEmpty));
        }
        if !empty {
            ui.label(tr!("sheet-cue-protected"));
        }
        result
    }

    fn heading_form(&mut self, ui: &mut Ui, theme: &Theme, panel: &Panel) {
        let index = self.index(&panel.data);
        wm::form_grid(ui, "sheet-cue-heading", theme, |grid| {
            let name = match &mut self.draft {
                Draft::Add(name) => {
                    grid.section(&tr!("sheet-cue-add-column"));
                    let kinds = [tr!("sheet-cue-dialogue"), tr!("sheet-cue-camera")];
                    let mut kind = usize::from(self.kind == Camera);
                    let label = tr!("sheet-cue-type");
                    grid.row(&label, |ui| {
                        wm::dropdown("sheet-cue-kind", &mut kind, &kinds)
                            .label(&label)
                            .width(ui.available_width())
                            .show(ui, theme);
                    });
                    self.kind = if kind == 0 { Dialogue } else { Camera };
                    name
                }
                Draft::Rename(name) => {
                    grid.section(&tr!("rename"));
                    grid.wide(|ui| {
                        ui.add(egui::Label::new(panel.title(index)).truncate());
                    });
                    name
                }
                Draft::Cell { .. } => return,
            };
            let label = tr!("sheet-cue-heading");
            grid.row(&label, |ui| {
                wm::text_field("sheet-cue-name", name)
                    .label(&label)
                    .show(ui, theme);
            });
        });
    }

    fn target(&self, ui: &mut Ui, theme: &Theme, panel: &Panel, length: u32) -> Option<Browse> {
        let data = &panel.data;
        let mut index = self.index(data);
        let mut frame = f64::from(self.frame + 1);
        let dirty = self.dirty(data);
        let previous = self.frame > 0 && data.cell(self.kind, self.track, self.frame - 1).is_some();
        let continuing = matches!(self.draft, Draft::Cell { hold: true, .. });
        let density = Density::of(ui);
        let side = density.control_height();
        let gap = theme.space(Space::P4);
        let hold_title = tr!("sheet-cue-continue");
        let can_change = (previous || continuing) && !self.typed(data);
        let toggle =
            || wm::checkbox("sheet-cue-continue", &hold_title, continuing).enabled(can_change);
        let mut held_inline = false;
        let mut change_hold = false;
        let mut next = None;
        let mut add = false;
        wm::form_grid(ui, "sheet-cue-target", theme, |grid| {
            let label = tr!("sheet-cue-column");
            grid.row(&label, |ui| {
                let rect = row(ui, theme);
                let title = tr!("sheet-cue-add-column");
                let button = wm::button("sheet-cue-new", &title).enabled(!dirty);
                let natural = button.size(ui.painter(), theme, density).x;
                let full = rect.width() >= natural + gap + side * 3.5;
                let width = if full { natural } else { side };
                let button_rect =
                    Rect::from_min_max(egui::pos2(rect.right() - width, rect.top()), rect.max);
                let dropdown = Rect::from_min_max(
                    rect.min,
                    egui::pos2(button_rect.left() - gap, rect.bottom()),
                );
                wm::dropdown("sheet-cue-track", &mut index, panel.titles.as_ref())
                    .label(&label)
                    .enabled(!dirty)
                    .show_at(ui, dropdown, theme);
                add = if full {
                    button.show_at(ui, button_rect, theme).clicked()
                } else {
                    let response = wm::icon_button("sheet-cue-new", Icon::Plus, &title)
                        .enabled(!dirty)
                        .show_at(ui, button_rect, theme);
                    wm::tooltip(response, &wm::Tip::new(&title), theme).clicked()
                };
            });
            let label = tr!("frame");
            grid.row(&label, |ui| {
                let rect = row(ui, theme);
                let field = (rect.width() - 2. * (side + gap)).clamp(1., 94.);
                let first = Rect::from_min_size(rect.min, vec2(side, side));
                let entry =
                    Rect::from_min_size(rect.min + egui::Vec2::X * (side + gap), vec2(field, side));
                let last = first.translate(egui::Vec2::X * (side + 2. * gap + field));
                next = reading::arrows(
                    ui,
                    theme,
                    "sheet-cue-step",
                    [first, last],
                    panel.neighbors(self.index(data), self.frame),
                    !dirty,
                );
                wm::number_field("sheet-cue-frame", &mut frame)
                    .range(1.0..=f64::from(length))
                    .step(1.)
                    .speed(0.2)
                    .decimals(0)
                    .label(&label)
                    .enabled(!dirty)
                    .show_at(ui, entry, theme);
                let available = rect.right() - last.right() - 2. * gap;
                let size = toggle().size(ui.painter(), theme, density);
                held_inline = available >= size.x;
                if held_inline {
                    let hold_rect = Rect::from_min_size(
                        rect.min + egui::Vec2::X * (rect.width() - available),
                        size,
                    );
                    change_hold = toggle().show_at(ui, hold_rect, theme).clicked();
                }
            });
        });
        if !held_inline {
            change_hold = toggle().show(ui, theme).clicked();
        }
        let frame = next.unwrap_or_else(|| {
            (frame.round() as u32)
                .saturating_sub(1)
                .min(length.saturating_sub(1))
        });
        if add {
            Some(Browse::Add)
        } else if index != self.index(data) || frame != self.frame {
            Some(Browse::Cell(index, frame))
        } else if change_hold {
            Some(Browse::Toggle)
        } else {
            None
        }
    }

    fn cell_form(&mut self, ui: &mut Ui, theme: &Theme, panel: &Panel, length: u32, height: f32) {
        let next = self.target(ui, theme, panel, length);
        self.fields(ui, theme, panel, height);
        if let Some(next) = next
            && self.browse(panel, next, length)
        {
            ui.ctx().request_repaint();
        }
    }

    fn fields(&mut self, ui: &mut Ui, theme: &Theme, panel: &Panel, height: f32) {
        let index = self.index(&panel.data);
        let frame = self.frame;
        let Draft::Cell { values, hold } = &mut self.draft else {
            return;
        };
        if *hold {
            if let Some(start) = frame
                .checked_sub(1)
                .and_then(|row| panel.origin(index, row))
                && let Some(text) = panel.preview(index, start)
            {
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(tr!("sheet-cue-source", frame = start + 1))
                            .font(theme.text_font(wm::TextRole::Caption))
                            .color(theme.text_muted()),
                    )
                    .wrap(),
                );
                ui.add(egui::Label::new(text).wrap());
            }
            if self.kind == Dialogue {
                ui.add(egui::Label::new(tr!("sheet-cue-continued")).wrap());
                return;
            }
            ui.add(egui::Label::new(tr!("sheet-cue-camera-hold", frame = frame + 1)).wrap());
        }
        let one = Density::of(ui).control_height();
        let room_for_text = height - 4. * (one + theme.form_row_gap());
        let lines = (room_for_text / theme.line_height(wm::TextRole::Body))
            .floor()
            .clamp(3., 12.) as usize;
        let labels = match self.kind {
            Dialogue => vec![tr!("sheet-cue-speaker"), tr!("text")],
            Camera => vec![
                tr!("direction"),
                tr!("sheet-cue-x"),
                tr!("sheet-cue-y"),
                tr!("sheet-cue-zoom"),
                tr!("angle"),
                tr!("center-x"),
                tr!("center-y"),
            ],
        };
        wm::form_grid(ui, "sheet-cue-values", theme, |grid| {
            for (i, label) in labels.iter().enumerate().skip(usize::from(*hold)) {
                grid.row(label, |ui| {
                    let lines = if self.kind == Dialogue && i == 1 {
                        lines
                    } else {
                        1
                    };
                    let mut empty = String::new();
                    let field = values.get_mut(i).unwrap_or(&mut empty);
                    let width = room(ui, theme);
                    let changed = wm::text_field(("sheet-cue-field", index, frame, i), field)
                        .width(width)
                        .lines(lines)
                        .label(label)
                        .show(ui, theme)
                        .changed();
                    if changed && i >= values.len() {
                        values.resize(i, String::new());
                        values.push(empty);
                    }
                });
            }
        });
    }
}
