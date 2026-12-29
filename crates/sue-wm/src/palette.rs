//! The command palette (`Tab` or `/`): a centered floating search box that
//! filters every workspace action, mode and entity operation, fuzzily.

use egui::{Color32, Id, Key, Rect, Sense, TextEdit, Ui, UiBuilder, Vec2, pos2, vec2};

use crate::ui::{Layer, Space, TextRole, cap_centered_top, hairline_width, snap, snap_rect};
use crate::{PaletteEntry, Theme, widgets};

/// Width of the palette.
pub const WIDTH: f32 = 560.0;

/// Height of the search box.
const INPUT_HEIGHT: f32 = 36.0;

/// Height of a row.
const ROW: f32 = 28.0;

/// How many rows show at once; more scroll.
const SHOWN_ROWS: usize = 10;

/// Space between the palette's edge and its text.
const INSET: f32 = 12.0;

/// How well `query` matches `label`: every query character must appear in
/// order. Consecutive runs and word starts score higher. `None` if it does
/// not match.
#[must_use]
pub fn fuzzy_score(query: &str, label: &str) -> Option<i32> {
    let query: Vec<char> = query
        .chars()
        .filter(|ch| !ch.is_whitespace())
        .flat_map(char::to_lowercase)
        .collect();
    if query.is_empty() {
        return Some(0);
    }
    let label: Vec<char> = label.chars().flat_map(char::to_lowercase).collect();
    let mut score = 0;
    let mut at = 0;
    let mut previous: Option<usize> = None;
    for wanted in query {
        let found = (at..label.len()).find(|&index| label[index] == wanted)?;
        score += 1;
        if previous.is_some_and(|last| last + 1 == found) {
            score += 4;
        }
        if found == 0 || !label[found - 1].is_alphanumeric() {
            score += 3;
        }
        score -= i32::try_from(found - at).unwrap_or(i32::MAX).min(8) / 4;
        previous = Some(found);
        at = found + 1;
    }
    Some(score)
}

/// How well `query` finds `entry`; `None` if it does not. The words of the
/// query may come in any order: best all in the name, then together in
/// one alias, then in the name and the menu it lives in.
fn score(query: &str, entry: &PaletteEntry) -> Option<i32> {
    let needle = query.trim().to_lowercase();
    let words: Vec<&str> = needle.split_whitespace().collect();
    if words.is_empty() {
        return Some(0);
    }
    let name = entry.label.trim_end_matches("...").to_lowercase();
    let place = format!("{} {name}", entry.group.to_lowercase());
    let all_in = |text: &str| words.iter().all(|word| text.contains(word));
    let base = if name == needle {
        400
    } else if name.starts_with(&needle) {
        300
    } else if all_in(&name) {
        200
    } else if entry
        .aliases
        .split('|')
        .any(|alias| alias.to_lowercase().contains(&needle))
    {
        150
    } else if all_in(&place) {
        100
    } else {
        return None;
    };
    // A word found where one starts counts more; so does a short name.
    let starts = words
        .iter()
        .filter(|word| {
            place
                .split(|c: char| !c.is_alphanumeric())
                .any(|part| part.starts_with(**word))
        })
        .count();
    let length = i32::try_from(name.chars().count())
        .unwrap_or(i32::MAX)
        .min(80);
    Some(base + 25 * i32::try_from(starts).unwrap_or(0).min(3) - length / 4)
}

/// What the palette did this frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PaletteOutcome {
    /// Still open.
    Open,
    /// The entry at this index of the given entries was chosen.
    Run(usize),
    /// Dismissed.
    Dismissed,
}

/// An open command palette.
#[derive(Clone, Debug, PartialEq)]
pub struct Palette {
    query: String,
    selected: usize,
    closing: bool,
    focused: bool,
}

impl Palette {
    /// Opens empty.
    #[must_use]
    pub fn open() -> Self {
        Self {
            query: String::new(),
            selected: 0,
            closing: false,
            focused: false,
        }
    }

    /// Closes it.
    pub fn close(&mut self) {
        self.closing = true;
    }

    /// `true` once closed.
    #[must_use]
    pub fn is_gone(&self) -> bool {
        self.closing
    }

    /// Types `text` into the search box (scripted runs and tests).
    pub fn set_query(&mut self, text: &str) {
        text.clone_into(&mut self.query);
        self.selected = 0;
    }

    /// The entries matching the query, best first, as indices into `entries`.
    #[must_use]
    pub fn matches(&self, entries: &[PaletteEntry]) -> Vec<usize> {
        let mut scored: Vec<(i32, usize)> = entries
            .iter()
            .enumerate()
            .filter_map(|(index, entry)| score(&self.query, entry).map(|score| (score, index)))
            .collect();
        // Letters scattered through a name ("tl" for Toggle Timeline)
        // help only while no name has the words themselves.
        if scored.is_empty() {
            scored = entries
                .iter()
                .enumerate()
                .filter_map(|(index, entry)| {
                    fuzzy_score(&self.query, &entry.label).map(|score| (score, index))
                })
                .collect();
        }
        scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
        scored.into_iter().map(|(_, index)| index).collect()
    }

    /// Draws the palette: [`WIDTH`] wide, centered across `area`, its
    /// search box in the middle of the top third of `area`.
    pub fn ui(
        &mut self,
        ctx: &egui::Context,
        area: Rect,
        entries: &[PaletteEntry],
        theme: &Theme,
    ) -> PaletteOutcome {
        let width = WIDTH
            .min(area.width() - 2.0 * theme.dialog_margin())
            .max(240.0);
        let top = snap(area.top() + area.height() / 6.0 - INPUT_HEIGHT / 2.0);
        let matches = self.matches(entries);
        self.selected = self.selected.min(matches.len().saturating_sub(1));
        let mut outcome = PaletteOutcome::Open;
        let mut moved = false;
        if !self.closing {
            let (down, up, enter, escape) = ctx.input_mut(|input| {
                (
                    input.consume_key(egui::Modifiers::NONE, Key::ArrowDown),
                    input.consume_key(egui::Modifiers::NONE, Key::ArrowUp),
                    input.consume_key(egui::Modifiers::NONE, Key::Enter),
                    input.consume_key(egui::Modifiers::NONE, Key::Escape),
                )
            });
            if down && !matches.is_empty() {
                self.selected = (self.selected + 1) % matches.len();
                moved = true;
            }
            if up && !matches.is_empty() {
                self.selected = (self.selected + matches.len() - 1) % matches.len();
                moved = true;
            }
            if enter
                && let Some(index) = matches.get(self.selected)
                && !entries[*index].grayed
            {
                outcome = PaletteOutcome::Run(*index);
            }
            if escape {
                outcome = PaletteOutcome::Dismissed;
            }
        }
        egui::Area::new(Id::unique("sue-palette"))
            .order(Layer::Dialog.order())
            .fixed_pos(egui::pos2(snap(area.center().x - width / 2.0), top))
            .interactable(!self.closing)
            .show(ctx, |ui| {
                widgets::window_frame(theme).show(ui, |ui| {
                    ui.set_width(width);
                    ui.spacing_mut().item_spacing = Vec2::ZERO;
                    self.input_ui(ui, width, theme);
                    let (line, _) =
                        ui.allocate_exact_size(vec2(width, hairline_width()), Sense::hover());
                    ui.painter().rect_filled(snap_rect(line), 0.0, theme.border);
                    if matches.is_empty() {
                        let (row, _) = ui.allocate_exact_size(vec2(width, ROW), Sense::hover());
                        paint_text(
                            ui,
                            row.left() + INSET,
                            row.center().y,
                            tr!("nothing-matches"),
                            TextRole::Body,
                            theme.text_muted(),
                        );
                        return;
                    }
                    if let Some(index) = self.rows_ui(ui, width, entries, &matches, moved, theme) {
                        outcome = PaletteOutcome::Run(index);
                    }
                });
            });
        if !matches!(outcome, PaletteOutcome::Open) {
            self.close();
        }
        outcome
    }

    /// The search box: a row of [`INPUT_HEIGHT`] with the query in Title
    /// text.
    fn input_ui(&mut self, ui: &mut Ui, width: f32, theme: &Theme) {
        let (row, _) = ui.allocate_exact_size(vec2(width, INPUT_HEIGHT), Sense::hover());
        let size = TextRole::Title.size();
        let text = Rect::from_min_max(
            pos2(row.left() + INSET, cap_centered_top(row.center().y, size)),
            pos2(row.right() - INSET, row.bottom()),
        );
        let mut child = ui.new_child(UiBuilder::new().max_rect(text));
        let edit = TextEdit::singleline(&mut self.query)
            .hint_text(tr!("type-command-mode-entity-action"))
            .desired_width(text.width())
            .frame(egui::Frame::NONE)
            .margin(egui::Margin::ZERO)
            .font(theme.text_font(TextRole::Title));
        let response = child.add(edit);
        if !self.focused {
            response.request_focus();
            self.focused = true;
        }
        if response.changed() {
            self.selected = 0;
        }
    }

    /// The matching entries, at most [`SHOWN_ROWS`] at once and the rest
    /// scrolled to: the group in Caption muted in a column of its own,
    /// the name in Body, the shortcut at the right in Caption muted.
    /// Returns the entry clicked.
    fn rows_ui(
        &mut self,
        ui: &mut Ui,
        width: f32,
        entries: &[PaletteEntry],
        matches: &[usize],
        moved: bool,
        theme: &Theme,
    ) -> Option<usize> {
        let caption = theme.text_font(TextRole::Caption);
        // One width while typing, so the names do not shift about.
        let group_width = if entries.iter().any(|entry| !entry.group.is_empty()) {
            (width * 0.3).floor()
        } else {
            0.0
        };
        let mut clicked = None;
        let height = ROW * matches.len().min(SHOWN_ROWS) as f32;
        egui::ScrollArea::vertical()
            .id_salt("sue-palette-rows")
            .max_height(height)
            .min_scrolled_height(height)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing = Vec2::ZERO;
                for (row, index) in matches.iter().enumerate() {
                    let entry = &entries[*index];
                    let (rect, response) = ui.allocate_exact_size(vec2(width, ROW), Sense::click());
                    let rect = snap_rect(rect);
                    if response.hovered() && ui.input(|input| input.pointer.delta() != Vec2::ZERO) {
                        self.selected = row;
                    }
                    let chosen = row == self.selected;
                    if chosen {
                        ui.painter().rect_filled(rect, 0.0, theme.fill_selected());
                        if moved {
                            response.scroll_to_me(None);
                        }
                    }
                    if !ui.is_rect_visible(rect) {
                        continue;
                    }
                    let fill = if chosen {
                        theme.fill_selected()
                    } else {
                        theme.surface(1)
                    };
                    let soft = theme.text_muted_on(fill);
                    let mut x = rect.left() + INSET;
                    if group_width > 0.0 {
                        let mut job = egui::text::LayoutJob::simple_singleline(
                            entry.group.clone(),
                            caption.clone(),
                            soft,
                        );
                        job.wrap = egui::text::TextWrapping::truncate_at_width(group_width);
                        let galley = ui.painter().layout_job(job);
                        let top = cap_centered_top(rect.center().y, TextRole::Caption.size());
                        ui.painter().galley(pos2(snap(x), top), galley, soft);
                        x += group_width + Space::P12.pt();
                    }
                    let hint = (!entry.hint.is_empty()).then(|| {
                        ui.painter()
                            .layout_no_wrap(entry.hint.clone(), caption.clone(), soft)
                    });
                    let hint_width = hint.as_ref().map_or(0.0, |hint| hint.size().x + INSET);
                    let room = rect.right() - INSET - hint_width - x;
                    let ink = if entry.grayed { soft } else { theme.text };
                    let mut job = egui::text::LayoutJob::simple_singleline(
                        entry.label.clone(),
                        theme.text_font(TextRole::Body),
                        ink,
                    );
                    job.wrap = egui::text::TextWrapping::truncate_at_width(room.max(0.0));
                    let galley = ui.painter().layout_job(job);
                    let top = cap_centered_top(rect.center().y, TextRole::Body.size());
                    ui.painter().galley(pos2(snap(x), top), galley, ink);
                    if let Some(hint) = hint {
                        let top = cap_centered_top(rect.center().y, TextRole::Caption.size());
                        let left = snap(rect.right() - INSET - hint.size().x);
                        ui.painter().galley(pos2(left, top), hint, soft);
                    }
                    if response.clicked() && !entry.grayed {
                        clicked = Some(*index);
                    }
                }
            });
        clicked
    }
}

/// Paints `text` in `role` with its left end at `left`, its capitals
/// centered on `y`.
fn paint_text(ui: &Ui, left: f32, y: f32, text: impl ToString, role: TextRole, color: Color32) {
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_string(), role.font(), color);
    let top = cap_centered_top(y, role.size());
    ui.painter().galley(pos2(snap(left), top), galley, color);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(label: &str) -> PaletteEntry {
        PaletteEntry {
            label: label.to_owned(),
            command: label.to_owned(),
            ..PaletteEntry::default()
        }
    }

    #[test]
    fn alternate_names_find_the_same_action_once_and_keep_its_label() {
        let mut item = entry("Auto Paint Frames");
        item.aliases =
            "Frame Range | AutoFill | Color Pins | Speedfill | Multi Frame Fill".to_owned();
        let entries = [item, entry("AutoFill")];
        let mut p = Palette::open();
        for q in [
            "Color Pins",
            "speedfill",
            "Frame Range",
            "multi frame",
            "paint fr",
        ] {
            p.set_query(q);
            assert_eq!(p.matches(&entries), vec![0]);
        }
        p.set_query("autofill");
        assert_eq!(p.matches(&entries), vec![1, 0]);
        p.set_query("Pins speed");
        assert!(p.matches(&entries).is_empty());
        p.set_query("");
        assert_eq!(p.matches(&entries), vec![0, 1]);
        assert_eq!(entries[0].label, "Auto Paint Frames");
    }

    #[test]
    fn words_find_a_command_by_its_name_and_by_its_menu() {
        let at = |group: &str, label: &str| PaletteEntry {
            group: group.to_owned(),
            ..entry(label)
        };
        let entries = [
            at("File", "Save As..."),
            at("Layer › Layer Mask", "Delete Mask"),
            at("Layer", "Delete Layer"),
            at("Layer › Ruler", "Delete"),
            at("File", "Save"),
            at("View", "Autosave Marks"),
        ];
        let mut palette = Palette::open();
        let mut found = |query: &str| {
            palette.set_query(query);
            palette.matches(&entries)
        };
        // The very name first, then the names that start with it.
        assert_eq!(found("save"), [4, 0, 5]);
        assert_eq!(found("Save As..."), [0]);
        // Any order; the name before the menu.
        assert_eq!(found("layer delete"), [2, 3, 1]);
        assert_eq!(found("ruler delete"), [3]);
        // Scattered letters only when nothing has the words.
        assert_eq!(found("dlmsk"), [1]);
        assert!(found("zebra").is_empty());
    }

    #[test]
    fn fuzzy_matching_prefers_word_starts_and_runs() {
        assert!(fuzzy_score("tl", "Toggle Timeline").is_some());
        assert!(fuzzy_score("xyz", "Toggle Timeline").is_none());
        assert!(
            fuzzy_score("time", "Toggle Timeline").unwrap()
                > fuzzy_score("time", "Mode: Image Tools").unwrap_or(-1)
        );
        let mut palette = Palette::open();
        let entries = [
            entry("New Document"),
            entry("New Paint Layer"),
            entry("Reset Camera"),
        ];
        palette.set_query("paint");
        assert_eq!(palette.matches(&entries), [1]);
        palette.set_query("");
        assert_eq!(palette.matches(&entries).len(), 3);
    }
}
