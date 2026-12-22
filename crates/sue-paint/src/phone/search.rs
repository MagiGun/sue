//! Search the commands already present in the Studio menu. Menu state
//! still decides whether each result can be run.

use egui::{Context, Id, Ui};
use sue_wm::icons::Icon;
use sue_wm::{AppletContext, Facts, MenuItem, Theme, ui};

use super::Sheet;
use crate::studio::SuePaint;

fn key(sheet: Sheet) -> Id {
    Id::unique(("sue-paint-phone-query", sheet))
}

pub(super) fn clear(ctx: &Context, sheet: Sheet) {
    ctx.data_mut(|data| data.remove::<String>(key(sheet)));
}

pub(super) fn query(ui: &mut Ui, theme: &Theme, sheet: Sheet) -> String {
    let id = key(sheet);
    let mut text = ui
        .data(|data| data.get_temp::<String>(id))
        .unwrap_or_default();
    let label = if sheet == Sheet::Palettes {
        tr!("studio-search-palettes")
    } else if sheet == Sheet::Tools {
        tr!("phone-search-tools")
    } else {
        tr!("phone-search-menu")
    };
    let width = ui.available_width();
    if ui::search_field(("phone-search", sheet), &mut text)
        .hint(&label)
        .label(&label)
        .width(width)
        .show(ui, theme)
        .changed()
    {
        ui.data_mut(|data| data.insert_temp(id, text.clone()));
    }
    text.trim().to_lowercase()
}

pub(super) fn matches(query: &str, name: &str) -> bool {
    if query.is_empty() {
        return true;
    }
    let name = name.to_lowercase();
    query.split_whitespace().all(|word| name.contains(word))
}

struct Found<'a> {
    name: &'a str,
    command: &'a str,
    path: String,
}

fn find<'a>(items: &'a [MenuItem], path: &str, query: &str, found: &mut Vec<Found<'a>>) {
    for item in items {
        match item {
            MenuItem::Action { label, command, .. } => {
                if matches(query, &format!("{path} {label} {command}")) {
                    found.push(Found {
                        name: label,
                        command,
                        path: path.to_owned(),
                    });
                }
            }
            MenuItem::Sub { label, items } => {
                find(items, &format!("{path} › {label}"), query, found)
            }
            MenuItem::Separator => {}
        }
    }
}

impl SuePaint {
    pub(super) fn filtered_menu(
        &self,
        ui: &mut Ui,
        cx: &AppletContext<'_>,
        theme: &Theme,
        query: &str,
        run: &mut Option<String>,
    ) {
        let mut found = Vec::new();
        for menu in &self.menus {
            find(&menu.items, &menu.title, query, &mut found);
        }
        if found.is_empty() {
            crate::dialogs::note(ui, &tr!("phone-no-command"), theme);
            return;
        }
        let facts = Facts::of(cx);
        for (index, item) in found.iter().enumerate() {
            let state = self.state(item.command, &facts);
            let mut row = ui::list_row(("phone-result", index, item.command), item.name)
                .detail(&item.path)
                .enabled(state.enabled);
            if state.checked == Some(true) {
                row = row.icon(Icon::Check);
            }
            if row.show(ui, theme).response.clicked() {
                *run = Some(item.command.to_owned());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mobile_sheet_search_matches_words_in_any_order() {
        assert!(matches("raster layer", "Layer › New Raster Layer"));
        assert!(matches("pén", "PÉN"));
        assert!(!matches("layer mask", "Layer › Merge Down"));
    }
}
