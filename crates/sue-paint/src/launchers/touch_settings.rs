//! Selection launcher editing on touch screens. Only the list scrolls.
//! Tap a row to select it, then use the same fixed buttons for each move.

use std::sync::Arc;

use egui::{Id, Rect, Ui, UiBuilder, pos2, vec2};
use sue_wm::icons::Icon;
use sue_wm::ui::{self, Density, RowAction, ScrollView};
use sue_wm::{AppletContext, Menu, Theme};

use super::{SEPARATOR, menu_commands, name_of, note};

fn default_items() -> Vec<String> {
    super::touch::selection_items(super::default_items())
}
use crate::studio::SuePaint;

const ROW: f32 = Density::Touch.control_height();
const GAP: f32 = 6.0;

#[derive(Clone, Default)]
struct Editor {
    adding: bool,
    selected: usize,
    reveal: bool,
    confirm_reset: bool,
    /// Keep menu traversal and translation out of idle frames. This
    /// cache lives only while this particular settings sheet is open.
    choices: Option<Arc<[Choice]>>,
}

struct Choice {
    command: String,
    title: String,
    menu: String,
    searchable: String,
}

impl Choice {
    fn new(menus: &[Menu], command: String, menu: String) -> Self {
        let title = name_of(menus, &command);
        let searchable = format!("{menu} {title} {command}").to_lowercase();
        Self {
            command,
            title,
            menu,
            searchable,
        }
    }

    fn offered(&self, items: &[String], query: &str) -> bool {
        !items.contains(&self.command)
            && query
                .split_whitespace()
                .all(|word| self.searchable.contains(word))
    }
}

enum Edit {
    Up,
    Down,
    Remove,
    Append(String),
    Restore,
}

impl Editor {
    /// Operate on the original file order, including unrecognized names
    /// and repeated separators. Only an explicit restore replaces it.
    fn apply(&mut self, items: &mut Vec<String>, edit: Edit) -> bool {
        let i = self.selected;
        self.selected = match edit {
            Edit::Up if i > 0 && i < items.len() => {
                items.swap(i, i - 1);
                i - 1
            }
            Edit::Down if i + 1 < items.len() => {
                items.swap(i, i + 1);
                i + 1
            }
            Edit::Remove if i < items.len() => {
                items.remove(i);
                i.min(items.len().saturating_sub(1))
            }
            Edit::Append(command) if command == SEPARATOR || !items.contains(&command) => {
                items.push(command);
                items.len() - 1
            }
            Edit::Restore => {
                *items = default_items();
                0
            }
            _ => return false,
        };
        self.confirm_reset = false;
        self.adding = false;
        self.reveal = true;
        true
    }
}

pub(super) fn show(paint: &mut SuePaint, ui: &mut Ui, cx: &mut AppletContext<'_>, theme: &Theme) {
    let ctx = ui.ctx();
    let screen = ctx.content_rect();
    // Include the scrim: tapping outside dismisses the sheet and must
    // never start a selection underneath it.
    note(ctx, screen);
    let key = Id::unique("touch-launcher-editor");
    let mut editor = ctx.data(|d| d.get_temp::<Editor>(key)).unwrap_or_default();
    let mut items = super::touch::selection_items(paint.launcher_items(cx));
    editor.selected = editor.selected.min(items.len().saturating_sub(1));
    let back = ctx.input(|i| i.key_pressed(egui::Key::Escape));
    let title = tr!("selection-launcher-settings");
    let sheet = ui::Sheet::new("touch-selection-settings", &title, theme)
        .touch_header()
        .max_width(720.0)
        .palette_height(screen.height().min(620.0))
        .show(ctx, |ui| {
            Density::Touch.scope(ui, |ui| {
                editor.draw(
                    ui,
                    theme,
                    &paint.menus,
                    &items,
                    &mut paint.launcher_set.search,
                )
            })
        });
    if sheet.dismissed || back {
        paint.launcher_set.settings = false;
        paint.launcher_set.search.clear();
        ctx.data_mut(|d| d.remove::<Editor>(key));
        return;
    }
    if let Some(edit) = sheet.inner
        && editor.apply(&mut items, edit)
    {
        // Restoring the factory set should also restore the desktop order.
        let saved = if items == default_items() {
            super::default_items()
        } else {
            items
        };
        paint.set_launcher_items(saved, cx);
        ctx.request_repaint();
    }
    ctx.data_mut(|d| d.insert_temp(key, editor));
}

fn cell(row: Rect, count: usize, index: usize) -> Rect {
    let step = (row.width() + GAP) / count as f32;
    Rect::from_min_size(
        pos2(row.left() + index as f32 * step, row.top()),
        vec2(step - GAP, ROW),
    )
}

struct Layout {
    tabs: Rect,
    extra: Rect,
    list: Rect,
    actions: Rect,
}

impl Layout {
    fn new(body: Rect, adding: bool) -> Self {
        let mut tabs = Rect::from_min_size(body.min, vec2(body.width(), ROW));
        // In short landscape the tabs and search or reset controls
        // share one line. Leave enough room for the menu names.
        let extra = if body.width() >= 560.0 {
            let right = cell(tabs, 2, 1);
            tabs = cell(tabs, 2, 0);
            right
        } else {
            tabs.translate(vec2(0., ROW + GAP))
        };
        let mut actions = body;
        actions.min.y = body.bottom() - ROW;
        let mut list = body;
        list.min.y = extra.bottom() + GAP;
        if !adding {
            list.max.y = actions.top() - GAP;
        }
        Self {
            tabs,
            extra,
            list,
            actions,
        }
    }
}

impl Editor {
    fn draw(
        &mut self,
        ui: &mut Ui,
        theme: &Theme,
        menus: &[Menu],
        items: &[String],
        search: &mut String,
    ) -> Option<Edit> {
        let body = ui.available_rect_before_wrap();
        let tabs = Layout::new(body, self.adding).tabs;
        let labels = [tr!("launcher-on-it"), tr!("launcher-to-add")];
        if let Some(picked) = ui::segmented(
            "touch-launcher-pages",
            &labels,
            Some(usize::from(self.adding)),
        )
        .full_width()
        .show_at(ui, tabs, theme)
        .picked
        {
            self.adding = picked == 1;
            self.confirm_reset = false;
            self.reveal = true;
        }
        let layout = Layout::new(body, self.adding);
        let mut inner = ui.new_child(
            UiBuilder::new()
                .id_salt("touch-launcher-list")
                .max_rect(layout.list)
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        inner.set_clip_rect(ui.clip_rect().intersect(layout.list));
        inner.spacing_mut().item_spacing.y = 0.0;
        if self.adding {
            let hint = tr!("add-a-command");
            ui::search_field("touch-launcher-search", search)
                .label(&hint)
                .hint(&hint)
                .show_at(ui, layout.extra, theme);
            let choices = self.choices.get_or_insert_with(|| {
                menu_commands(menus)
                    .into_iter()
                    .map(|(command, menu)| Choice::new(menus, command, menu))
                    .collect()
            });
            return catalog(&mut inner, theme, choices, items, search);
        }
        if self.confirm_reset {
            // Confirm on the opposite side to avoid accidental double taps.
            if ui::button("touch-launcher-confirm", &tr!("launcher-restore-default"))
                .primary()
                .show_at(ui, cell(layout.extra, 2, 0), theme)
                .clicked()
            {
                return Some(Edit::Restore);
            }
            if ui::button("touch-launcher-keep", &tr!("cancel"))
                .show_at(ui, cell(layout.extra, 2, 1), theme)
                .clicked()
            {
                self.confirm_reset = false;
            }
        } else {
            if button(
                ui,
                theme,
                cell(layout.extra, 2, 0),
                "launcher-add-separator",
                Icon::Minus,
                true,
            ) {
                return Some(Edit::Append(SEPARATOR.to_owned()));
            }
            if button(
                ui,
                theme,
                cell(layout.extra, 2, 1),
                "launcher-restore-default",
                Icon::Reset,
                items != default_items(),
            ) {
                self.confirm_reset = true;
            }
        }
        if items.is_empty() {
            if ui::button("touch-launcher-empty", &tr!("add-a-command"))
                .icon(Icon::Plus)
                .full_width()
                .show(&mut inner, theme)
                .clicked()
            {
                self.adding = true;
                self.confirm_reset = false;
            }
            return None;
        }
        let reveal = std::mem::take(&mut self.reveal);
        ScrollView::vertical("touch-launcher-items")
            .min_scrolled_height(0.0)
            .show(&mut inner, theme, |ui| {
                for (index, item) in items.iter().enumerate() {
                    let selected = index == self.selected;
                    let (title, icon) = if item == SEPARATOR {
                        (tr!("launcher-separator"), Icon::Minus)
                    } else {
                        (name_of(menus, item), icon(item))
                    };
                    let row = ui::list_row(("launcher-current", index, item), &title)
                        .icon(icon)
                        .selected(selected)
                        .note(&(index + 1).to_string())
                        .show(ui, theme)
                        .response;
                    if selected && reveal {
                        row.scroll_to_me(None);
                    }
                    if row.clicked() {
                        self.selected = index;
                        self.confirm_reset = false;
                    }
                }
            });
        let last = self.selected + 1 >= items.len();
        let actions = [
            ("move-up", Icon::ArrowUp, self.selected > 0, Edit::Up),
            ("move-down", Icon::ArrowDown, !last, Edit::Down),
            ("remove", Icon::Close, true, Edit::Remove),
        ];
        for (i, (key, icon, enabled, edit)) in actions.into_iter().enumerate() {
            if button(
                ui,
                theme,
                cell(layout.actions, 3, i),
                key,
                icon,
                enabled && !self.confirm_reset,
            ) {
                return Some(edit);
            }
        }
        None
    }
}

fn icon(command: &str) -> Icon {
    crate::commands::registry()
        .find(command)
        .and_then(|(command, _)| Icon::from_name(command.icon))
        .unwrap_or(Icon::Question)
}

fn button(
    ui: &Ui,
    theme: &Theme,
    rect: Rect,
    key: &'static str,
    icon: Icon,
    enabled: bool,
) -> bool {
    let label = tr!(key);
    let id = ("touch-launcher-action", key);
    if matches!(icon, Icon::ArrowUp | Icon::ArrowDown | Icon::Close) && rect.width() < 120. {
        return ui::icon_button(id, icon, &label)
            .min_icon_size(22.)
            .enabled(enabled)
            .show_at(ui, rect, theme)
            .clicked();
    }
    let with_icon = ui::button(id, &label).icon(icon);
    if with_icon.size(ui.painter(), theme, Density::Touch).x <= rect.width() {
        return with_icon
            .enabled(enabled)
            .show_at(ui, rect, theme)
            .clicked();
    }
    let plain = ui::button(id, &label);
    if plain.size(ui.painter(), theme, Density::Touch).x <= rect.width() {
        return plain.enabled(enabled).show_at(ui, rect, theme).clicked();
    }
    ui::icon_button(id, icon, &label)
        .min_icon_size(22.0)
        .enabled(enabled)
        .show_at(ui, rect, theme)
        .clicked()
}

fn catalog(
    ui: &mut Ui,
    theme: &Theme,
    choices: &[Choice],
    items: &[String],
    search: &str,
) -> Option<Edit> {
    let query = search.trim().to_lowercase();
    let offered: Vec<_> = choices
        .iter()
        .filter(|choice| choice.offered(items, &query))
        .collect();
    if offered.is_empty() {
        ui.label(tr!("phone-no-command"));
        return None;
    }
    let detail = ui.available_width() < 430.0 && ui.available_height() > 220.0;
    let height = ui::ListRow::height(theme, Density::Touch, detail);
    let add = tr!("add-to-launcher");
    let actions = [RowAction::new(Icon::Plus, &add)];
    ScrollView::vertical(("touch-launcher-catalog", &query))
        .min_scrolled_height(0.0)
        .show_rows(ui, theme, height, offered.len(), |ui, range| {
            let mut pick = None;
            for index in range {
                let item = offered[index];
                let row = ui::list_row(("launcher-option", &item.command), &item.title)
                    .icon(icon(&item.command))
                    .actions(&actions);
                let row = if detail {
                    row.detail(&item.menu)
                } else {
                    row.note(&item.menu)
                };
                let shown = row.show(ui, theme);
                if shown.action.is_some() || shown.response.clicked() {
                    pick = Some(Edit::Append(item.command.clone()));
                }
            }
            pick
        })
        .inner
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::launchers::{selection_from, selection_text};

    #[test]
    fn compact_sheet_keeps_commands_and_actions_in_reach() {
        // The body excludes the frame, title, drag handle and padding.
        for size in [vec2(302., 471.), vec2(622., 238.)] {
            let body = Rect::from_min_size(pos2(9., 70.), size);
            let current = Layout::new(body, false);
            let more = Layout::new(body, true);
            assert_eq!(current.tabs, more.tabs);
            assert!(current.list.height() >= 3.0 * ROW);
            assert!(more.list.height() >= current.list.height() + ROW);
            assert_eq!(more.list.bottom(), body.bottom());
            for (row, count) in [(current.tabs, 2), (current.extra, 2), (current.actions, 3)] {
                assert!(body.contains_rect(row));
                assert!(!row.intersects(current.list));
                for index in 0..count {
                    let target = cell(row, count, index);
                    assert!(target.width() >= 44.0 && target.height() >= 44.0);
                }
            }
            assert!(!current.tabs.intersects(current.extra));
        }
    }

    #[test]
    fn edit_preserves_unknown_commands_and_repeated_separators() {
        let mut items = selection_from("future.action\n-\nedit.crop\n-\n");
        let mut editor = Editor {
            selected: 2,
            ..Default::default()
        };
        assert!(editor.apply(&mut items, Edit::Up));
        assert_eq!(editor.selected, 1);
        assert_eq!(items[1], "edit.crop");
        assert!(editor.apply(&mut items, Edit::Down));
        assert_eq!(editor.selected, 2);
        assert!(!editor.apply(&mut items, Edit::Append("edit.crop".to_owned())));
        assert!(editor.apply(&mut items, Edit::Append(SEPARATOR.to_owned())));
        assert_eq!(editor.selected, 4);
        assert!(!editor.apply(&mut items, Edit::Down));
        let saved = selection_from(&selection_text(&items));
        assert_eq!(saved, ["future.action", "-", "edit.crop", "-", "-"]);
        assert!(editor.apply(&mut items, Edit::Remove));
        assert_eq!(editor.selected, 3);
        assert!(editor.apply(&mut items, Edit::Restore));
        assert_eq!(items, default_items());
        assert_eq!(editor.selected, 0);
    }

    #[test]
    fn command_search_accepts_words_in_any_order_and_omits_existing_buttons() {
        let choice = Choice {
            command: "edit.transform.scale".to_owned(),
            menu: "Edit".to_owned(),
            title: "Scale and Rotate".to_owned(),
            searchable: "edit scale and rotate edit.transform.scale".to_owned(),
        };
        assert!(choice.offered(&[], "rotate edit.transform"));
        assert!(!choice.offered(&[], "rotate unknown"));
        assert!(!choice.offered(std::slice::from_ref(&choice.command), "rotate"));
    }
}
