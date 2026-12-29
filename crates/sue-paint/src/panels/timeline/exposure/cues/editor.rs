//! One frame or heading at a time. Keep the commit controls in view
//! even on a phone with the software keyboard open.

use super::{Action, Camera, Cues, Dialogue, Draft, Editor, HOLD, Panel};
use egui::{Rect, Sense, Ui, vec2};
use sue_wm::{
    Theme,
    ui::{self as wm, Density, ScrollView, Space},
};

impl Editor {
    fn dirty(&self, data: &Cues) -> bool {
        match &self.draft {
            Draft::Add(name) => !name.trim().is_empty(),
            Draft::Rename(name) => name != &data.names(self.kind)[self.track],
            Draft::Cell { values, hold } => {
                let original = data
                    .cell(self.kind, self.track, self.frame)
                    .unwrap_or_default();
                if *hold {
                    original.first().is_none_or(|s| s != HOLD)
                        || original.get(1..) != values.get(1..)
                } else {
                    values.as_slice() != original
                }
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
                    self.cell_form(ui, theme, panel, length);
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

    fn cell_form(&mut self, ui: &mut Ui, theme: &Theme, panel: &Panel, length: u32) {
        let data = &panel.data;
        let dirty = self.dirty(data);
        let mut index = self.index(data);
        let mut frame = f64::from(self.frame + 1);
        let mut add = false;
        let add_title = tr!("sheet-cue-add-column");
        let hold_title = tr!("sheet-cue-continue");
        let measure = |label: &str| {
            ui.painter()
                .layout_no_wrap(
                    label.to_owned(),
                    theme.text_font(wm::TextRole::Body),
                    theme.text,
                )
                .size()
                .x
        };
        let side = Density::of(ui).control_height();
        let add_width = measure(&add_title) + theme.space(Space::P16) * 2.;
        let inline = ui.available_width()
            > add_width.max(measure(&hold_title) + side) + side * 5. + theme.space(Space::P16);
        let mut change_hold = false;
        let previous = self.frame > 0 && data.cell(self.kind, self.track, self.frame - 1).is_some();
        let continuing = matches!(self.draft, Draft::Cell { hold: true, .. });
        let toggle = |ui: &mut Ui| {
            wm::checkbox("sheet-cue-continue", &hold_title, continuing)
                .enabled(previous || continuing)
                .show(ui, theme)
                .clicked()
        };
        let add_column = |ui: &mut Ui| {
            wm::button("sheet-cue-new", &add_title)
                .enabled(!dirty)
                .show(ui, theme)
                .clicked()
        };
        wm::form_grid(ui, "sheet-cue-target", theme, |grid| {
            let label = tr!("sheet-cue-column");
            grid.row(&label, |ui| {
                let mut width = ui.available_width();
                if inline {
                    width -= add_width + ui.spacing().item_spacing.x;
                }
                wm::dropdown("sheet-cue-track", &mut index, panel.titles.as_ref())
                    .label(&label)
                    .width(width)
                    .enabled(!dirty)
                    .show(ui, theme);
                if inline {
                    add = add_column(ui);
                }
            });
            if !inline {
                add = grid.wide(add_column);
            }
            let label = tr!("frame");
            grid.row(&label, |ui| {
                wm::number_field("sheet-cue-frame", &mut frame)
                    .range(1.0..=f64::from(length))
                    .step(1.)
                    .speed(0.2)
                    .decimals(0)
                    .label(&label)
                    .enabled(!dirty)
                    .show(ui, theme);
                if inline {
                    change_hold = toggle(ui);
                }
            });
        });
        if !inline {
            change_hold = toggle(ui);
        }
        let frame = (frame.round() as u32)
            .saturating_sub(1)
            .min(length.saturating_sub(1));
        if add {
            *self = Self::add(self.kind, frame);
            return;
        }
        if index != self.index(data) || frame != self.frame {
            *self = Self::cell(data, index, frame);
        }
        let Draft::Cell { values, hold } = &mut self.draft else {
            return;
        };
        if change_hold {
            *hold = !*hold;
        }
        if *hold && self.kind == Dialogue {
            ui.label(tr!("sheet-cue-continued"));
            return;
        }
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
                        3
                    } else {
                        1
                    };
                    let mut empty = String::new();
                    let field = values.get_mut(i).unwrap_or(&mut empty);
                    let changed = wm::text_field(("sheet-cue-field", index, frame, i), field)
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
