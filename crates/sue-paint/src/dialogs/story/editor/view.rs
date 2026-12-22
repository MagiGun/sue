//! A scrollable list, the selected text on its original page, and
//! original and draft wording together. The page image is shared with
//! the Page Manager. The outlined draft moves as the user types.

use egui::{Align, Layout, Rect, RichText, Sense, Stroke, StrokeKind, Ui, Vec2, vec2};
use sue_wm::icons::Icon;
use sue_wm::ui::{
    Density, ListRow, Radius, ScrollView, Space, TextRole, button, heading, icon_button,
    search_field, text_field,
};
use sue_wm::{AppletContext, Theme};

use super::{Entry, StoryEditor};
use crate::dialogs::Outcome;
use crate::studio::SuePaint;

impl SuePaint {
    pub(in crate::dialogs) fn story_editor_ui(
        &mut self,
        ui: &mut Ui,
        editor: &mut StoryEditor,
        cx: &mut AppletContext<'_>,
        room: Vec2,
        theme: &Theme,
    ) -> Outcome {
        if let Some(mut styles) = editor.styles.take() {
            if styles.show(ui, editor, cx, theme) {
                editor.styles = Some(styles);
            }
            return Outcome::Open;
        }
        if let Some(mut exchange) = editor.exchange.take() {
            if exchange.show(ui, editor, cx, theme, room.y, self.last_dir.as_deref()) {
                editor.exchange = Some(exchange);
            }
            return Outcome::Open;
        }
        editor.toolbar(ui, theme);
        sue_wm::ui::divider(ui, theme);
        let gap = theme.space(Space::P12);
        let width = ui.available_width();
        let height = room
            .y
            .min(ui.ctx().content_rect().height() * 0.53)
            .max(240.0);
        let column = Layout::top_down(Align::Min);
        // At narrow sizes share the first column between the list and
        // map. At phone width the list moves above the text instead.
        if width < 440.0 {
            editor.list(ui, 120.0, theme);
            editor.words(ui, height, theme);
        } else {
            let wide = width >= 720.0;
            let list = (width * if wide { 0.26 } else { 0.36 }).floor();
            let map = if wide { (width * 0.30).floor() } else { 0.0 };
            let edit = width - list - map - if wide { gap * 2.0 } else { gap };
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                ui.allocate_ui_with_layout(vec2(list, height), column, |ui| {
                    ui.set_width(list);
                    if wide {
                        editor.list(ui, height, theme);
                    } else {
                        editor.list(ui, height * 0.54, theme);
                        let image = self.page_texture(editor.entries[editor.current].page, cx);
                        editor.map(ui, image, height * 0.42, theme);
                    }
                });
                if wide {
                    ui.allocate_ui_with_layout(vec2(map, height), column, |ui| {
                        ui.set_width(map);
                        let image = self.page_texture(editor.entries[editor.current].page, cx);
                        editor.map(ui, image, height, theme);
                    });
                }
                ui.allocate_ui_with_layout(vec2(edit, height), column, |ui| {
                    ui.set_width(edit);
                    editor.words(ui, height, theme);
                });
            });
        }
        sue_wm::ui::divider(ui, theme);
        let (languages, styles) = editor.summary(ui, theme);
        if styles {
            editor.lettering(cx);
        } else if languages {
            editor.exchange = Some(Box::new(super::exchange::Exchange::new(
                editor,
                &cx.world.arena,
            )));
        }
        Outcome::Open
    }
}

impl StoryEditor {
    fn toolbar(&mut self, ui: &mut Ui, theme: &Theme) {
        let density = Density::of(ui);
        let here = tr!("story-replace-here");
        let all = tr!("story-replace-all");
        let controls = [&here, &all]
            .into_iter()
            .map(|text| {
                button("story-button-size", text)
                    .size(ui.painter(), theme, density)
                    .x
            })
            .sum::<f32>()
            + density.icon_button() * 3.0
            + ui.spacing().item_spacing.x * 6.0;
        let width = ((ui.available_width() - controls) * 0.5)
            .floor()
            .clamp(120.0, 340.0);
        ui.horizontal_wrapped(|ui| {
            let search = search_field("story-find", &mut self.find)
                .width(width)
                .hint(&tr!("story-find"))
                .label(&tr!("story-find"))
                .show(ui, theme);
            if ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::F)) {
                search.request_focus();
            }
            if search.changed()
                && !self.entries[self.current]
                    .draft
                    .content
                    .contains(&self.find)
            {
                self.navigate(false);
            }
            let found = self
                .entries
                .iter()
                .any(|e| e.draft.content.contains(&self.find));
            let enter =
                search.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
            for (back, icon, name, keys, modifiers) in [
                (
                    true,
                    Icon::ChevronUp,
                    tr!("story-previous"),
                    "Shift+F3",
                    egui::Modifiers::SHIFT,
                ),
                (
                    false,
                    Icon::ChevronDown,
                    tr!("story-next"),
                    "F3",
                    egui::Modifiers::NONE,
                ),
            ] {
                let clicked = icon_button(("story-step", back), icon, &name)
                    .enabled(found)
                    .shortcut(keys)
                    .show(ui, theme)
                    .clicked();
                if clicked
                    || (!back && enter)
                    || ui.input_mut(|i| i.consume_key(modifiers, egui::Key::F3))
                {
                    self.navigate(back);
                    if enter {
                        search.request_focus();
                    }
                }
            }
            text_field("story-replace", &mut self.replacement)
                .width(width)
                .hint(&tr!("story-replace"))
                .label(&tr!("story-replace"))
                .show(ui, theme);
            let ready = !self.find.is_empty() && self.find != self.replacement;
            for (all, label, hint) in [
                (false, here, tr!("story-replace-here-hint")),
                (true, all, tr!("story-replace-all-hint")),
            ] {
                let enabled = ready
                    && self.entries.iter().enumerate().any(|(i, row)| {
                        (all || i == self.current)
                            && !row.locked
                            && row.draft.content.contains(&self.find)
                    });
                if button(("story-replace", all), &label)
                    .hint(&hint)
                    .enabled(enabled)
                    .show(ui, theme)
                    .clicked()
                {
                    self.replace(all);
                }
            }
            if icon_button("story-undo", Icon::Undo, &tr!("story-undo-replace"))
                .enabled(!self.previous.is_empty())
                .show(ui, theme)
                .clicked()
            {
                self.undo_replacement();
            }
        });
    }

    fn summary(&self, ui: &mut Ui, theme: &Theme) -> (bool, bool) {
        let changed = self.entries.iter().filter(|row| row.changed()).count();
        let review = self
            .entries
            .iter()
            .filter(|row| row.changed() && row.needs_review())
            .count();
        let locked = self.entries.iter().filter(|row| row.locked).count();
        ui.horizontal_wrapped(|ui| {
            let languages = button("story-languages", &tr!("script-languages"))
                .show(ui, theme)
                .clicked();
            let styles = button("story-lettering", &tr!("lettering-styles"))
                .show(ui, theme)
                .clicked();
            if !self.find.is_empty() {
                let mut count = 0;
                let mut editable = 0;
                for row in &self.entries {
                    let matches = row.matches(&self.find);
                    count += matches;
                    if !row.locked {
                        editable += matches;
                    }
                }
                ui.label(
                    RichText::new(tr!("story-find-count", count = count, editable = editable))
                        .strong(),
                );
                ui.separator();
            }
            ui.label(tr!(
                "story-change-count",
                changed = changed,
                total = self.entries.len()
            ));
            if locked > 0 {
                ui.label(
                    RichText::new(tr!("story-locked-count", count = locked))
                        .color(theme.text_muted()),
                );
            }
            if review > 0 {
                ui.label(
                    RichText::new(tr!("story-review-count", count = review)).color(theme.warning()),
                );
            }
            (languages, styles)
        })
        .inner
    }

    fn list(&mut self, ui: &mut Ui, height: f32, theme: &Theme) {
        let heading_height = heading(ui, &tr!("story-layers"), theme).rect.height();
        let room = height - heading_height - ui.spacing().item_spacing.y;
        let line = ListRow::height(theme, Density::of(ui), true);
        let reveal = std::mem::take(&mut self.reveal);
        let mut chosen = None;
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = Vec2::ZERO.y;
            ScrollView::vertical("story-entries")
                .max_height(room)
                .show_rows(ui, theme, line, self.entries.len(), |ui, range| {
                    if reveal {
                        let delta = self.current as f32 - range.start as f32;
                        let position = ui.cursor().min + Vec2::Y * (delta * line);
                        ui.scroll_to_rect(
                            Rect::from_min_size(position, vec2(ui.available_width(), line)),
                            None,
                        );
                    }
                    for at in range {
                        let entry = &self.entries[at];
                        let detail = entry.title();
                        let text = entry
                            .draft
                            .content
                            .lines()
                            .find(|s| !s.trim().is_empty())
                            .map_or_else(
                                || tr!("story-empty"),
                                |s| s.trim().chars().take(160).collect(),
                            );
                        let mut item = ListRow::new(("story-layer", entry.layer), &text)
                            .selected(self.current == at)
                            .detail(&detail);
                        if entry.locked {
                            item = item.icon(Icon::Lock);
                        } else if entry.changed() && entry.needs_review() {
                            item = item.icon(Icon::Warning);
                        } else if entry.changed() {
                            item = item.icon(Icon::Edit);
                        } else if entry.hidden {
                            item = item.icon(Icon::EyeOff);
                        }
                        let hits = entry.matches(&self.find);
                        let note = hits.to_string();
                        if hits > 0 {
                            item = item.note(&note).mark(theme.border_active);
                        }
                        if item.show(ui, theme).response.clicked() {
                            chosen = Some(at);
                        }
                    }
                });
        });
        if let Some(at) = chosen {
            self.select(at);
        }
    }

    fn words(&mut self, ui: &mut Ui, height: f32, theme: &Theme) {
        let entry = &mut self.entries[self.current];
        let layer = entry.layer.to_u128();
        ui.label(RichText::new(entry.title()).strong());
        let font = if entry.draft.font.is_empty() {
            tr!("default-font-inter")
        } else {
            entry.draft.font.clone()
        };
        let size = entry.draft.size.round() as u32;
        let mut details = vec![format!("{font}, {size}{}", tr!("px"))];
        if !entry.language.selected.is_empty() {
            details.insert(
                0,
                tr!("script-language", tag = entry.language.selected.as_str()),
            );
        }
        if entry.draft.vertical {
            details.push(tr!("story-vertical"));
        }
        if entry.hidden {
            details.push(tr!("story-hidden"));
        }
        if entry.staged.is_some() {
            details.push(tr!("lettering-staged"));
        }
        heading(ui, &details.join(", "), theme);
        heading(ui, &tr!("story-original"), theme);
        let original = highlight(entry.source(), &self.find, theme);
        ScrollView::vertical(("story-source", layer))
            .max_height(height * 0.18)
            .show(ui, theme, |ui| {
                ui.add(egui::Label::new(original).wrap().selectable(true));
            });
        ui.horizontal(|ui| {
            ui.label(RichText::new(tr!("story-draft")).strong());
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if button("story-reset", &tr!("story-reset"))
                    .enabled(entry.changed())
                    .show(ui, theme)
                    .clicked()
                {
                    self.previous.clear();
                    entry.reset();
                }
            });
        });
        ScrollView::vertical(("story-edit", layer))
            .max_height(height * 0.32)
            .show(ui, theme, |ui| {
                let before = entry
                    .draft
                    .has_ranges()
                    .then(|| entry.draft.content.clone());
                let response = text_field(("story-words", layer), &mut entry.draft.content)
                    .lines(5)
                    .label(&tr!("story-draft"))
                    .enabled(!entry.locked)
                    .show(ui, theme);
                if response.changed() {
                    self.previous.clear();
                    if let Some(before) = before {
                        entry.draft.follow_edit(&before);
                    }
                    entry.updated();
                }
            });
        entry.feedback(ui, theme);
    }

    fn map(
        &mut self,
        ui: &mut Ui,
        texture: Option<(egui::TextureId, [u32; 2])>,
        height: f32,
        theme: &Theme,
    ) {
        let title = heading(ui, &tr!("story-page-preview"), theme);
        let room = vec2(
            ui.available_width(),
            height - title.rect.height() - ui.spacing().item_spacing.y,
        );
        let (frame, response) = ui.allocate_exact_size(room, Sense::CLICK);
        ui.painter()
            .rect_filled(frame, egui::CornerRadius::ZERO, theme.void);
        let active = &self.entries[self.current];
        let [w, h] = active.size.map(|side| side.max(1) as f32);
        let padding = theme.space(Space::P8);
        let available = frame.shrink(padding);
        let scale = (available.width() / w)
            .min(available.height() / h)
            .max(0.001);
        let page = Rect::from_center_size(frame.center(), vec2(w, h) * scale);
        let painter = ui.painter_at(page);
        crate::dialogs::paper_preview(&painter, page, page, texture.map(|(id, _)| id));
        let mut chosen = None;
        for (at, entry) in self
            .entries
            .iter()
            .enumerate()
            .filter(|(_, row)| row.page == active.page)
        {
            let [x0, y0, x1, y1] = entry.page_box().unwrap_or_else(|| {
                let [x, y] = entry.draft.at;
                let [dx, dy] = entry.offset.map(|v| v as f32);
                [x + dx, y + dy, x + dx, y + dy]
            });
            let rect = Rect::from_min_max(
                page.min + vec2(x0, y0) * scale,
                page.min + vec2(x1, y1) * scale,
            )
            .expand(Theme::STRONG_STROKE + theme.hairline().width * 0.5);
            if !rect.intersects(page) {
                continue;
            }
            if response.hover_pos().is_some_and(|p| rect.contains(p)) {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            if response.clicked()
                && response
                    .interact_pointer_pos()
                    .is_some_and(|p| rect.contains(p))
            {
                chosen = Some(at);
            }
            story_outline(&painter, rect, at == self.current, entry, theme);
        }
        if let Some(at) = chosen {
            self.select(at);
        }
    }
}

/// The two edges keep the selection visible on both light and dark artwork.
fn story_outline(painter: &egui::Painter, rect: Rect, current: bool, entry: &Entry, theme: &Theme) {
    let corner = theme.corner(Radius::Xs);
    let hair = theme.hairline().width;
    if current {
        let ink = if entry.needs_review() {
            theme.warning()
        } else {
            egui::Color32::BLACK
        };
        let outline =
            if sue_wm::ui::contrast(ink, egui::Color32::WHITE) >= sue_wm::ui::EDGE_CONTRAST {
                egui::Color32::WHITE
            } else {
                egui::Color32::BLACK
            };
        let surround = Theme::STRONG_STROKE + hair * 2.0;
        painter.rect_stroke(
            rect,
            corner,
            Stroke::new(surround, outline),
            StrokeKind::Middle,
        );
        painter.rect_stroke(
            rect,
            corner,
            Stroke::new(Theme::STRONG_STROKE, ink),
            StrokeKind::Middle,
        );
    } else {
        painter.rect_stroke(
            rect,
            corner,
            Stroke::new(hair, egui::Color32::from_black_alpha(100)),
            StrokeKind::Inside,
        );
    }
}

/// The immutable wording remains legible even after replacing a word.
/// Highlight exact occurrences there for comparison with the draft.
fn highlight(text: &str, find: &str, theme: &Theme) -> egui::text::LayoutJob {
    use egui::text::{LayoutJob, TextFormat};
    let normal = TextFormat {
        font_id: theme.text_font(TextRole::Body),
        color: theme.text,
        ..Default::default()
    };
    let match_style = TextFormat {
        color: theme.selection_text,
        background: theme.selection,
        ..normal.clone()
    };
    let mut job = LayoutJob::default();
    let mut end = 0;
    if !find.is_empty() {
        for (at, word) in text.match_indices(find) {
            job.append(&text[end..at], 0.0, normal.clone());
            job.append(word, 0.0, match_style.clone());
            end = at + word.len();
        }
    }
    job.append(&text[end..], 0.0, normal);
    job
}

impl Entry {
    fn feedback(&self, ui: &mut Ui, theme: &Theme) {
        let mut notes = Vec::new();
        if self.stale {
            notes.push(tr!("story-text-conflict"));
        } else if self.locked {
            notes.push(tr!("story-text-protected"));
        }
        if let Some(measured) = self.measured {
            if measured.missing > 0 {
                notes.push(tr!("story-text-missing", count = measured.missing));
            } else if measured.bounds.is_none() {
                notes.push(tr!("story-no-ink"));
            }
        }
        if self.clipped() {
            notes.push(tr!("story-text-clipped"));
        }
        if self.outgrew_fit() {
            notes.push(tr!("lettering-changed"));
        }
        if self.lost_readings() {
            notes.push(tr!("story-readings-removed"));
        }
        if !notes.is_empty() {
            let label = RichText::new(notes.join(" "))
                .font(theme.text_font(TextRole::Caption))
                .color(theme.warning());
            ui.add(egui::Label::new(label).wrap());
        }
    }
}
