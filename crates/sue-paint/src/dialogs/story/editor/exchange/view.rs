//! A script file is always reviewed first. Only the selected proposals
//! are taken back to the normal proofreading view.

use std::path::Path;

use egui::{Align, Layout, RichText, Ui, vec2};
use sue_wm::ui::{
    Density, ListRow, ScrollView, Space, TextRole, button, checkbox, divider, dropdown, heading,
    text_field,
};
use sue_wm::{AppletContext, FilePick, FileType, ShellRequest, Theme};

use super::{Exchange, State, StoryEditor};

impl State {
    fn label(self) -> String {
        match self {
            Self::Ready => tr!("script-ready"),
            Self::Same => tr!("script-same"),
            Self::NoDraft => tr!("script-blank"),
            Self::Locked => tr!("script-locked"),
            Self::Stale => tr!("script-stale"),
            Self::Editing => tr!("script-editing"),
            Self::Other => tr!("script-other"),
        }
    }
}

impl Exchange {
    /// True while still reviewing. Returning to the editor does not keep
    /// an old file in memory or write any layer.
    pub(in crate::dialogs::story::editor) fn show(
        &mut self,
        ui: &mut Ui,
        editor: &mut StoryEditor,
        cx: &mut AppletContext<'_>,
        theme: &Theme,
        height: f32,
        folder: Option<&Path>,
    ) -> bool {
        let mut keep = true;
        ui.horizontal_wrapped(|ui| {
            if button("script-back", &tr!("script-back"))
                .show(ui, theme)
                .clicked()
            {
                keep = false;
            }
            let title = tr!("script-targets");
            text_field("script-tags", &mut self.targets)
                .hint(&title)
                .label(&title)
                .width(210.0)
                .show(ui, theme);
            for (import, label) in [(false, tr!("script-export")), (true, tr!("script-import"))] {
                if button(("script-file", import), &label)
                    .show(ui, theme)
                    .clicked()
                {
                    if !import && let Err(error) = super::table::targets(&self.targets) {
                        self.notice = Some(Err(error));
                        continue;
                    }
                    let recipient = Some(crate::studio::me_id());
                    let pick = if import {
                        FilePick::open(recipient, "story-script-import", &label)
                    } else {
                        FilePick::save(recipient, "story-script-export", &label, "Script.tsv")
                    };
                    cx.request(ShellRequest::PickFile(
                        pick.types(vec![
                            FileType::new(&tr!("script-tsv"), &["tsv", "tab"]),
                            FileType::new(&tr!("script-csv"), &["csv"]),
                        ])
                        .starting_in(folder.map(Path::to_path_buf)),
                    ));
                }
            }
        });
        crate::dialogs::note(ui, &tr!("script-instructions"), theme);
        if let Some(status) = &self.notice {
            let line = match status {
                Ok(message) => RichText::new(message).color(theme.text),
                Err(message) => RichText::new(message).color(theme.warning()),
            };
            ui.add(egui::Label::new(line.font(theme.text_font(TextRole::Caption))).wrap());
        }
        divider(ui, theme);
        ui.horizontal_wrapped(|ui| {
            let options: Vec<String> = self
                .choices()
                .iter()
                .map(|s| {
                    if s.is_empty() {
                        tr!("script-original")
                    } else {
                        s.clone()
                    }
                })
                .collect();
            let title = if self.sheet.is_some() {
                tr!("script-in-file")
            } else {
                tr!("script-on-layers")
            };
            ui.label(&title);
            if dropdown("script-language", &mut self.chosen, &options)
                .label(&title)
                .width(154.0)
                .enabled(options.len() > 1)
                .show(ui, theme)
                .changed()
            {
                self.review(editor, &cx.world.arena);
            }
            if (self.sheet.is_some() || self.proposals.is_empty())
                && button("script-saved", &tr!("script-saved"))
                    .show(ui, theme)
                    .clicked()
            {
                self.sheet = None;
                self.chosen = 0;
                self.notice = None;
                self.review(editor, &cx.world.arena);
            }
            let ready = self
                .proposals
                .iter()
                .filter(|p| p.state == State::Ready)
                .count();
            let selected = self.proposals.iter().filter(|p| p.selected).count();
            if checkbox(
                "script-all",
                &tr!("script-all"),
                ready > 0 && ready == selected,
            )
            .enabled(ready > 0)
            .show(ui, theme)
            .clicked()
            {
                for row in &mut self.proposals {
                    row.selected = row.state == State::Ready && ready != selected;
                }
            }
            if button("script-stage", &tr!("script-stage"))
                .enabled(selected > 0)
                .primary()
                .show(ui, theme)
                .clicked()
            {
                match self.stage(editor, &cx.world.arena) {
                    Ok(()) => keep = false,
                    Err(error) => {
                        self.notice = Some(Err(error));
                        self.review(editor, &cx.world.arena);
                    }
                }
            }
        });
        if self.proposals.is_empty() {
            return keep;
        }
        let count = self.proposals.iter().filter(|row| row.selected).count();
        let total = self.proposals.len();
        let skipped = self
            .proposals
            .iter()
            .filter(|row| row.state != State::Ready)
            .count();
        heading(
            ui,
            &tr!(
                "script-summary",
                selected = count,
                total = total,
                skipped = skipped
            ),
            theme,
        );
        let height = (height - 112.0)
            .min(ui.ctx().content_rect().height() * 0.4)
            .max(180.0);
        let width = ui.available_width();
        if width >= 560.0 {
            let gap = theme.space(Space::P12);
            let side = ((width - gap) * 0.46).floor();
            let column = Layout::top_down(Align::Min);
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                ui.allocate_ui_with_layout(vec2(side, height), column, |ui| {
                    ui.set_width(side);
                    self.list(ui, editor, height, theme);
                });
                let right = width - gap - side;
                ui.allocate_ui_with_layout(vec2(right, height), column, |ui| {
                    ui.set_width(right);
                    self.compare(ui, editor, height, theme);
                });
            });
        } else {
            self.list(ui, editor, height * 0.66, theme);
            self.compare(ui, editor, height, theme);
        }
        crate::dialogs::note(ui, &tr!("script-stage-help"), theme);
        keep
    }

    fn list(&mut self, ui: &mut Ui, editor: &StoryEditor, height: f32, theme: &Theme) {
        let row_height = ListRow::height(theme, Density::of(ui), true);
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = egui::Vec2::ZERO.y;
            ScrollView::vertical("script-review")
                .max_height(height)
                .show_rows(ui, theme, row_height, self.proposals.len(), |ui, range| {
                    for i in range {
                        let item = &mut self.proposals[i];
                        let title = item.entry.map_or_else(
                            || tr!("script-record", number = item.number),
                            |index| editor.entries[index].title(),
                        );
                        ui.horizontal(|ui| {
                            if checkbox(("script-include", i), &title, item.selected)
                                .bare()
                                .enabled(item.state == State::Ready)
                                .show(ui, theme)
                                .clicked()
                            {
                                item.selected = !item.selected;
                                self.inspecting = i;
                            }
                            let label = item.state.label();
                            if ListRow::new(("script-review-row", i), &title)
                                .selected(i == self.inspecting)
                                .detail(&label)
                                .show(ui, theme)
                                .response
                                .clicked()
                            {
                                self.inspecting = i;
                            }
                        });
                    }
                });
        });
    }

    fn compare(&self, ui: &mut Ui, editor: &StoryEditor, height: f32, theme: &Theme) {
        let Some(row) = self.proposals.get(self.inspecting) else {
            return;
        };
        let record = tr!("script-record", number = row.number);
        ui.label(
            RichText::new(if self.sheet.is_some() {
                format!("{record}, {}", row.state.label())
            } else {
                row.state.label()
            })
            .strong(),
        );
        let entry = row.entry.map(|at| &editor.entries[at]);
        let current = entry.map_or("", |entry| entry.original.as_str());
        let source = entry
            .map(|entry| entry.source())
            .filter(|source| *source != current && *source != row.text);
        let part = if source.is_some() { 0.16 } else { 0.29 };
        let fields = source
            .map(|words| (tr!("script-original"), words))
            .into_iter()
            .chain([
                (tr!("script-current"), current),
                (tr!("script-proposed"), row.text.as_str()),
            ]);
        for (heading_text, words) in fields {
            heading(ui, &heading_text, theme);
            ScrollView::vertical(("script-compare", self.inspecting, heading_text))
                .max_height(height * part)
                .show(ui, theme, |ui| {
                    ui.add(egui::Label::new(words).wrap().selectable(true));
                });
        }
    }
}
