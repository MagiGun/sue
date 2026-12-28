//! Find settings, brushes, project artwork and local assets. The list
//! lives only as long as the search. Only metadata is indexed.

mod assets;

use egui::{Key, Modifiers, Ui};
use sue_wm::dock::{Holder, Row};
use sue_wm::icons::Icon;
use sue_wm::ui::{Density, Dialog, ListRow, ScrollView, Space};
use sue_wm::{AppletContext, Theme};

use crate::commands::subtool;
use crate::dock::Palette;
use crate::panels::tool::slot_wm_icon;
use crate::panels::tool_property::{Category, Reveal, Rows, Setting};
use crate::studio::SuePaint;

use assets::Asset;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Scope {
    #[default]
    All,
    Settings,
    SubTools,
    Artwork,
    Materials,
    Stamps,
    Colors,
}

impl Scope {
    fn choices() -> [(Self, String); 7] {
        [
            (Self::All, tr!("all")),
            (Self::Settings, tr!("find-tool-settings")),
            (Self::SubTools, tr!("sub-tools")),
            (Self::Artwork, tr!("find-asset-artwork")),
            (Self::Materials, tr!("find-asset-materials")),
            (Self::Stamps, tr!("find-asset-stamps")),
            (Self::Colors, tr!("find-asset-colors")),
        ]
    }
}

#[derive(Debug)]
enum Target {
    Setting(Setting),
    SubTool { slot: usize, index: usize },
    Asset(Asset),
}

#[derive(Debug)]
struct Entry {
    title: String,
    detail: String,
    icon: Icon,
    keys: Option<String>,
    target: Target,
    words: String,
}

impl Entry {
    fn setting(setting: Setting, sub: &str) -> Self {
        let category = setting.category.label();
        let (detail, icon, extra) = if setting.dynamics {
            (
                tr!("find-tool-inputs"),
                Icon::PressureCurve,
                tr!("find-tool-pressure"),
            )
        } else {
            let extra = match setting.id.as_str() {
                "stabilization" => tr!("smoothing"),
                "texture-paper" => tr!("find-tool-grain"),
                _ if setting.category == Category::StartEnd => tr!("find-tool-taper"),
                _ => String::new(),
            };
            (
                tr!("find-tool-setting", name = sub, category = category),
                Icon::Wrench,
                extra,
            )
        };
        let words = format!(
            "{} {category} {} {extra} {detail}",
            setting.label,
            setting.id.replace('-', " ")
        )
        .to_lowercase();
        Self {
            title: setting.label.clone(),
            detail,
            icon,
            keys: setting
                .checked
                .map(|on| if on { tr!("on") } else { tr!("off") }),
            target: Target::Setting(setting),
            words,
        }
    }

    fn in_scope(&self, scope: Scope) -> bool {
        scope == Scope::All
            || scope
                == match &self.target {
                    Target::Setting(_) => Scope::Settings,
                    Target::SubTool { .. } => Scope::SubTools,
                    Target::Asset(asset) => asset.scope(),
                }
    }
}

/// Exact names first, then names containing the words, then matches in
/// the category or group. Short spellings like "gpen" may still match
/// "G-pen" when there were no word matches.
fn matches(entries: &[Entry], query: &str, scope: Scope) -> Vec<usize> {
    let query = query.trim().to_lowercase();
    let terms: Vec<_> = query.split_whitespace().collect();
    let mut found: Vec<(i32, usize)> = entries
        .iter()
        .enumerate()
        .filter(|(_, entry)| entry.in_scope(scope))
        .filter(|(_, entry)| terms.iter().all(|&term| entry.words.contains(term)))
        .map(|(index, entry)| {
            let score = if terms.is_empty() {
                0
            } else {
                let name = entry.title.to_lowercase();
                if name == query {
                    3
                } else if name.starts_with(&query) {
                    2
                } else if terms.iter().all(|&term| name.contains(term)) {
                    1
                } else {
                    0
                }
            };
            (score, index)
        })
        .collect();
    if found.is_empty() && !query.is_empty() {
        found.extend(
            entries
                .iter()
                .enumerate()
                .filter(|(_, entry)| entry.in_scope(scope))
                .filter_map(|(index, entry)| {
                    sue_wm::fuzzy_score(&query, &entry.title).map(|score| (score, index))
                }),
        );
    }
    found.sort_by_key(|&(score, _)| std::cmp::Reverse(score));
    found.into_iter().map(|(_, index)| index).collect()
}

#[derive(Debug, Default)]
pub(super) struct Finder {
    query: String,
    scope: Scope,
    entries: Vec<Entry>,
    results: Vec<usize>,
    selected: usize,
    focused: bool,
}

impl Finder {
    fn show(&mut self, ui: &mut Ui, theme: &Theme) -> Option<usize> {
        let choosing_scope = egui::Popup::is_any_open(ui.ctx());
        let pressed = |key| {
            !choosing_scope
                && ui
                    .ctx()
                    .input_mut(|input| input.consume_key(Modifiers::NONE, key))
        };
        let up = pressed(Key::ArrowUp);
        let down = pressed(Key::ArrowDown);
        let enter = pressed(Key::Enter);
        let hint = tr!("find-tool-hint");
        let field = sue_wm::ui::search_field("sue-find-tool-field", &mut self.query)
            .label(&hint)
            .hint(&hint)
            .show(ui, theme);
        if field.has_focus() {
            self.focused = true;
        } else if !self.focused {
            field.request_focus();
        }
        let mut changed = field.changed();
        ui.horizontal(|ui| {
            let scopes = Scope::choices();
            let labels = scopes.each_ref().map(|(_, label)| label);
            let mut picked = scopes
                .iter()
                .position(|(scope, _)| self.scope == *scope)
                .unwrap_or(0);
            if sue_wm::ui::dropdown("sue-find-tool-scope", &mut picked, &labels)
                .label(&tr!("find-asset-scope"))
                .show(ui, theme)
                .changed()
            {
                self.scope = scopes[picked].0;
                changed = true;
                field.request_focus();
            }
            if changed {
                self.results = matches(&self.entries, &self.query, self.scope);
                self.selected = 0;
            }
            let count = self.results.len();
            let note = if count == 1 {
                tr!("find-asset-one")
            } else {
                tr!("find-asset-results", count = count)
            };
            ui.label(egui::RichText::new(note).color(theme.text_muted()));
        });
        let count = self.results.len();
        let height = ListRow::height(theme, Density::of(ui), true);
        let room = (ui.ctx().content_rect().height() - theme.space(Space::P48) * 4.0)
            .clamp(height * 2.0, height * 7.0);
        if count == 0 {
            ui.allocate_ui(egui::vec2(ui.available_width(), room), |ui| {
                ui.set_min_height(room);
                sue_wm::ui::empty_state("sue-find-tool-empty", &tr!("find-tool-empty"))
                    .icon(Icon::Search)
                    .detail(&tr!("find-tool-empty-hint"))
                    .show(ui, theme);
            });
            if enter {
                field.request_focus();
            }
            return None;
        }
        if down {
            self.selected = (self.selected + 1) % count;
        }
        if up {
            self.selected = (self.selected + count - 1) % count;
        }
        let mut choice = enter.then_some(self.results[self.selected]);
        ScrollView::vertical("sue-find-tool-results")
            .max_height(room)
            .show_rows(ui, theme, height, count, |ui, visible| {
                // Follow the keyboard even on wrapping from the first row
                // to the last in a library of thousands of imported tools.
                if changed || up || down || !self.focused {
                    let step = height + ui.spacing().item_spacing.y;
                    let y =
                        ui.cursor().top() + (self.selected as f32 - visible.start as f32) * step;
                    let at = egui::pos2(ui.cursor().left(), y);
                    let rect =
                        egui::Rect::from_min_size(at, egui::vec2(ui.available_width(), height));
                    ui.scroll_to_rect_animation(rect, None, egui::style::ScrollAnimation::none());
                }
                for index in visible {
                    let slot = self.results[index];
                    let item = &self.entries[slot];
                    let mut row = ListRow::new(("sue-find-tool", slot), &item.title)
                        .icon(item.icon)
                        .detail(&item.detail)
                        .selected(index == self.selected);
                    if let Some(keys) = &item.keys {
                        row = row.note(keys);
                    }
                    if let Target::Asset(Asset::Color { rgb: [r, g, b], .. }) = &item.target {
                        row = row.mark(egui::Color32::from_rgb(*r, *g, *b));
                    }
                    if row.show(ui, theme).response.clicked() {
                        choice = Some(slot);
                    }
                }
            });
        choice
    }
}

impl SuePaint {
    pub(crate) fn finding_tool_setting(&self) -> bool {
        self.tool_palettes.finder.is_some()
    }

    pub(crate) fn can_find_tool_setting(&self) -> bool {
        self.dialog.is_none()
            && self.tool_palettes.naming.is_none()
            && self.typing.is_none()
            && self.gesture.is_none()
            && self.transform.is_none()
            && self.warp.is_none()
            && !self.files.dialog_open()
    }

    pub(crate) fn find_tool_setting(&mut self) {
        if self.can_find_tool_setting() {
            self.sheet = None;
            self.tool_palettes.finder = Some(Finder::default());
        }
    }

    /// Open the result in its own place, including a rolled window or
    /// a side the person collapsed for more drawing room.
    pub(crate) fn show_search_result(&mut self, palette: Palette) {
        self.show_palette(palette);
        if self.touch.handheld {
            return;
        }
        self.roll(palette, false);
        match self.dock.find(palette) {
            Some((Holder::Column(side, _), _)) => {
                self.dock.hidden[side.index()] = false;
                self.dock.folded[side.index()] = false;
            }
            Some((Holder::Top, _)) => self.dock.row_hidden[Row::Top.index()] = false,
            Some((Holder::Bottom, _)) => self.dock.row_hidden[Row::Bottom.index()] = false,
            None => {}
        }
    }

    /// Collect the same rows Sub Tool Detail draws exactly once per search.
    /// A saved brush may have its own rows, name, group and shortcut.
    fn tool_entries(&mut self, ui: &mut Ui, cx: &AppletContext<'_>, theme: &Theme) -> Vec<Entry> {
        let mut found = Vec::new();
        let mut rows = Rows::search(&mut found, theme);
        let mut scratch = ui.new_child(egui::UiBuilder::new().invisible());
        let _ = self.sub_tool_rows(&mut scratch, &mut rows, self.toolbox.tool(), theme);
        let sub_name = crate::localize(&self.toolbox.current().name);
        let mut entries: Vec<_> = found
            .into_iter()
            .map(|setting| Entry::setting(setting, &sub_name))
            .collect();

        let keys = subtool::keys(cx.rice());
        for (slot, tool) in self.toolbox.slots().iter().enumerate() {
            let name = crate::localize(&tool.name);
            // Walk the groups once, even when a large imported library
            // has a different group for every few brushes.
            let mut groups = tool.groups().iter().flat_map(|group| {
                let label = crate::localize(&group.name);
                let detail = if label == name {
                    name.clone()
                } else {
                    tr!("find-tool-group", tool = name, group = label)
                };
                std::iter::repeat_n(detail, group.len)
            });
            let icon = slot_wm_icon(tool);
            for (index, sub) in tool.subs().iter().enumerate() {
                let title = crate::localize(&sub.name);
                let detail = groups.next().unwrap_or_else(|| name.clone());
                let command = subtool::command_name(sub.tool, &sub.name);
                entries.push(Entry {
                    words: format!("{title} {detail} {}", sub.name).to_lowercase(),
                    title,
                    detail,
                    icon,
                    keys: subtool::key_text(&keys, &command),
                    target: Target::SubTool { slot, index },
                });
            }
        }
        self.asset_entries(&mut entries, cx);
        entries
    }

    pub(super) fn tool_finder(
        &mut self,
        ctx: &egui::Context,
        cx: &mut AppletContext<'_>,
        theme: &Theme,
    ) {
        let Some(mut finder) = self.tool_palettes.finder.take() else {
            return;
        };
        if !self.can_find_tool_setting()
            || (!egui::Popup::is_any_open(ctx)
                && ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape)))
        {
            return;
        }
        let shown = Dialog::new(
            "sue-find-tool",
            &tr!("find-brush-settings-and-sub-tools"),
            theme,
        )
        .width(theme.space(Space::P48) * 10.0)
        .scrim_cancels()
        .enter_is_the_bodys()
        .show(ctx, |ui| {
            if finder.entries.is_empty() {
                finder.entries = self.tool_entries(ui, cx, theme);
                finder.results = (0..finder.entries.len()).collect();
            }
            finder.show(ui, theme)
        });
        if shown.answer.is_some() {
            return;
        }
        let Some(index) = shown.inner else {
            self.tool_palettes.finder = Some(finder);
            return;
        };
        self.tool_palettes.reveal = None;
        match finder.entries.swap_remove(index).target {
            Target::Setting(setting) => {
                self.tool_palettes.detail = Some(setting.category);
                self.tool_palettes.reveal = Some(Reveal {
                    setting,
                    scrolled: false,
                    until: ctx.input(|input| input.time) + 2.0,
                });
                self.show_search_result(Palette::SubToolDetail);
                ctx.request_repaint_after(std::time::Duration::from_secs(2));
            }
            Target::SubTool { slot, index } => {
                subtool::pick(&mut self.toolbox, slot, index);
                self.follow_found_sub_tool(ctx);
                self.show_search_result(Palette::SubTool);
            }
            Target::Asset(asset) => {
                if !self.open_found_asset(asset, ctx, cx) {
                    cx.fail(tr!("find-asset-unavailable"));
                }
            }
        }
        ctx.request_repaint();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finder_identifies_active_tip_colors_before_opening_the_setting() {
        let _english = sue_lang::scope(sue_lang::ENGLISH);
        for (state, expected) in [(true, "On"), (false, "Off")] {
            let entry = Entry::setting(
                Setting {
                    id: "tip-keep-colors".to_owned(),
                    label: tr!("tip-keep-colors"),
                    category: Category::BrushTip,
                    dynamics: false,
                    checked: Some(state),
                },
                "Vermilion",
            );
            assert_eq!(entry.keys.as_deref(), Some(expected));
        }
    }

    #[test]
    fn find_tool_matches_names_categories_and_pen_inputs() {
        let _english = sue_lang::scope(sue_lang::ENGLISH);
        let setting = |id: &str, label: &str, category, dynamics| {
            Entry::setting(
                Setting {
                    id: id.to_owned(),
                    category,
                    label: label.to_owned(),
                    dynamics,
                    checked: None,
                },
                "G-pen",
            )
        };
        let entries = [
            setting("opacity", "Opacity Dynamics", Category::Ink, true),
            setting("opacity", "Opacity", Category::Ink, false),
            setting(
                "stabilization",
                "Stabilization",
                Category::Correction,
                false,
            ),
            Entry {
                title: "G-pen".to_owned(),
                detail: "Pen".to_owned(),
                icon: Icon::Search,
                words: "g-pen inks".to_owned(),
                keys: None,
                target: Target::SubTool { slot: 1, index: 4 },
            },
        ];
        assert_eq!(matches(&entries, "OPACITY", Scope::All), [1, 0]);
        assert_eq!(matches(&entries, "tilt opacity", Scope::Settings), [0]);
        assert_eq!(
            matches(&entries, "smoothing correction", Scope::Settings),
            [2]
        );
        assert_eq!(matches(&entries, "gpen", Scope::SubTools), [3]);
        assert_eq!(matches(&entries, "inks", Scope::SubTools), [3]);
        assert!(matches(&entries, "opacity", Scope::SubTools).is_empty());
    }

    #[test]
    fn find_tool_reveals_folded_or_rolled_results_without_moving_them() {
        let mut paint = SuePaint::default();
        let palette = Palette::SubTool;
        let place = paint.dock.find(palette);
        let side = paint.dock.side_of(palette).unwrap().index();
        paint.dock.hidden[side] = true;
        paint.dock.folded[side] = true;
        paint.show_search_result(palette);
        assert!(!paint.dock.hidden[side] && !paint.dock.folded[side]);
        assert_eq!(paint.dock.find(palette), place);
        let detail = Palette::SubToolDetail;
        paint.dock.float(detail, egui::pos2(75.0, 32.0));
        let windows = paint.dock.floating.clone();
        paint.roll(detail, true);
        paint.show_search_result(detail);
        assert!(!paint.dock.rolled.contains(&detail));
        assert_eq!(paint.dock.floating, windows);
    }
}
