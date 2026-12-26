//! A shortcut-only view of the registered key maps. Recording, removing,
//! resetting and taking a key from another command all edit one draft.

/// Text from the language database's settings namespace.
macro_rules! tr {
    ($($arg:tt)*) => { sue_lang::tr!("settings", $($arg)*) };
}

use std::collections::{BTreeMap, HashSet};

use egui::Ui;
use sue_rice::{Keybind, Keybinds, RiceSchema, RiceValue, SetRiceValues};
use sue_wm::ui::{self, ScrollView, Space, TextRole, Tip};
use sue_wm::{AppletContext, KeyCommand, KeyGroup, KeyMap, RiceEdit, Theme};

use super::{Edit, Settings, Table};
use crate::settings::words;

/// Keep the proposed settings out of the live key dispatcher. Multiple
/// edits to commands in the same sparse setting must see each other.
#[derive(Debug)]
struct Draft {
    preview: RiceSchema,
    original: BTreeMap<String, RiceValue>,
}

impl Draft {
    fn new(live: &RiceSchema) -> Self {
        Self {
            preview: live.clone(),
            original: BTreeMap::new(),
        }
    }

    fn stage(&mut self, path: String, value: RiceValue) -> Result<(), sue_rice::RiceError> {
        let old = self.preview.set(&path, value.clone())?;
        if *self.original.entry(path.clone()).or_insert(old) == value {
            self.original.remove(&path);
        }
        Ok(())
    }

    fn transaction(&self, live: &RiceSchema) -> Result<SetRiceValues, String> {
        let mut values = Vec::new();
        for (path, old) in &self.original {
            // A reload or an undo since this edit must not silently lose
            // a binding, especially one sharing a sparse setting.
            if live.get(path).as_ref() != Some(old) {
                return Err(tr!("keys-changed-externally"));
            }
            if let Some(value) = self.preview.get(path) {
                values.push((path.clone(), value));
            }
        }
        Ok(SetRiceValues::new(tr!("keyboard-shortcuts"), values))
    }
}

#[derive(Debug, Default)]
pub(in crate::settings) struct Editor {
    query: String,
    key_only: bool,
    category: Option<(String, usize)>,
    toggled: HashSet<(String, usize)>,
    expanded: HashSet<String>,
    // A row found by key stays visible while its key changes, including
    // any conflicts that the new key introduces.
    pinned: Option<(String, String)>,
    draft: Option<Draft>,
}

pub(super) fn category_title(map: &KeyMap, group: &KeyGroup) -> String {
    if map.title == group.title {
        map.title.clone()
    } else {
        format!("{} / {}", map.title, group.title)
    }
}

impl Editor {
    pub(in crate::settings) fn dirty(&self) -> bool {
        self.draft.is_some()
    }

    pub(super) fn expanded(&self, id: &str) -> bool {
        self.expanded.contains(id)
    }

    pub(super) fn toggle(&mut self, id: &str) {
        if !self.expanded.remove(id) {
            self.expanded.insert(id.to_owned());
        }
    }

    pub(super) fn includes(&self, map: &KeyMap, index: usize) -> bool {
        self.category
            .as_ref()
            .is_none_or(|(id, group)| id == &map.id && *group == index)
    }

    pub(super) fn pin(&mut self, map: &KeyMap, command: &KeyCommand) {
        self.pinned = Some((map.id.clone(), command.command.clone()));
    }

    pub(super) fn matches(
        &self,
        needle: &str,
        chord: Option<Keybind>,
        map: &KeyMap,
        command: &KeyCommand,
        keys: &Keybinds,
    ) -> bool {
        needle.is_empty()
            || self
                .pinned
                .as_ref()
                .is_some_and(|(id, name)| id == &map.id && name == &command.command)
            || chord.is_some_and(|key| super::has_press(keys, &key))
            || (!self.key_only
                && (command.label.to_lowercase().contains(needle)
                    || command.command.to_lowercase().contains(needle)))
    }

    pub(super) fn group(
        &mut self,
        ui: &mut Ui,
        (id, index): (&str, usize),
        title: &str,
        theme: &Theme,
        recording: &mut Option<(String, Option<usize>)>,
    ) -> bool {
        let key = (id.to_owned(), index);
        let open = (self.category.is_some() || !self.query.trim().is_empty())
            ^ self.toggled.contains(&key);
        let row = ui::tree_row(("shortcut-category", id, index), title)
            .expanded(open)
            .show(ui, theme);
        let help = if open {
            tr!("fold-close-hint")
        } else {
            tr!("fold-open-hint")
        };
        if ui::tooltip(row.response, &Tip::new(title).help(&help), theme).clicked() || row.toggled {
            *recording = None;
            if !self.toggled.remove(&key) {
                self.toggled.insert(key);
            }
        }
        open
    }

    fn filters(&mut self, ui: &mut Ui, maps: &[KeyMap], theme: &Theme) -> bool {
        let search = tr!("keys-search");
        let response = ui::search_field("shortcut-search", &mut self.query)
            .hint(&search)
            .label(&search)
            .show(ui, theme);
        let mut changed = response.changed();
        ui::tooltip(
            response,
            &Tip::new(&search).help(&tr!("keys-search-hint")),
            theme,
        );
        let mut labels = vec![tr!("keys-all")];
        let mut categories = vec![None];
        for map in maps {
            for (index, group) in map.groups.iter().enumerate() {
                labels.push(category_title(map, group));
                categories.push(Some((map.id.clone(), index)));
            }
        }
        let mut selected = categories
            .iter()
            .position(|key| *key == self.category)
            .unwrap_or_default();
        let width = ui.available_width().min(theme.space(Space::P48) * 6.0);
        ui.horizontal_wrapped(|ui| {
            let category = tr!("keys-category");
            let response = ui::dropdown("shortcut-category", &mut selected, &labels)
                .width(width)
                .label(&category)
                .show(ui, theme);
            ui::tooltip(
                response,
                &Tip::new(&category).help(&tr!("keys-category-hint")),
                theme,
            );
            if categories[selected] != self.category {
                self.category = categories[selected].clone();
                changed = true;
            }
            if ui::toggle_button("shortcut-key-only", &tr!("keys-only"), self.key_only)
                .hint(&tr!("keys-only-hint"))
                .show(ui, theme)
                .clicked()
            {
                self.key_only = !self.key_only;
                changed = true;
            }
        });
        if changed {
            self.pinned = None;
            self.toggled.clear();
        }
        changed
    }
}

impl Settings {
    fn finish_shortcuts(&mut self, cx: &mut AppletContext<'_>, apply: bool) {
        self.recording = None;
        self.error = None;
        self.notice = None;
        if apply && let Some(draft) = &self.key_editor.draft {
            let result = draft.transaction(cx.rice()).and_then(|batch| {
                // As in AppletContext::edit_rice, the edit belongs to Sue,
                // even when a document's history is currently in focus.
                let transaction = RiceEdit(batch);
                match cx.sue_history.as_deref_mut() {
                    Some(sue) => sue.apply(cx.world, transaction),
                    None => cx.apply(transaction),
                }
                .map_err(|error| error.to_string())
            });
            if let Err(error) = result {
                self.error = Some(error);
                return;
            }
        }
        self.key_editor.draft = None;
        self.key_editor.pinned = None;
    }

    /// Keep the filters, Apply and Cancel outside the scrolling tree.
    pub(in crate::settings) fn shortcut_page(&mut self, ui: &mut Ui, cx: &mut AppletContext<'_>) {
        let theme = cx.theme;
        ui.horizontal_wrapped(|ui| {
            words(
                ui,
                &tr!("keyboard-shortcuts"),
                TextRole::Heading,
                false,
                theme,
            );
            if ui::button("shortcut-apply", &tr!("keys-apply"))
                .primary()
                .enabled(self.key_editor.dirty() && self.recording.is_none())
                .hint(&tr!("keys-apply-hint"))
                .show(ui, theme)
                .clicked()
            {
                self.finish_shortcuts(cx, true);
            }
            if ui::button("shortcut-cancel", &tr!("keys-cancel"))
                .enabled(
                    self.key_editor.dirty() || self.recording.is_some() || self.error.is_some(),
                )
                .hint(&tr!("keys-cancel-hint"))
                .show(ui, theme)
                .clicked()
            {
                self.finish_shortcuts(cx, false);
            }
        });
        let maps = &cx.catalog.keymaps;
        if self.key_editor.filters(ui, maps, theme) {
            self.recording = None;
        }
        if let Some(error) = &self.error {
            words(ui, error, TextRole::Body, false, theme);
        } else {
            let hint = if self.recording.is_some() {
                tr!("keys-recording")
            } else if self.key_editor.dirty() {
                tr!("keys-pending")
            } else {
                tr!("keys-instructions")
            };
            words(ui, &hint, TextRole::Caption, true, theme);
        }
        ui.add_space(theme.space(Space::P4));
        let needle = self.key_editor.query.trim().to_lowercase();
        let mut draft = self.key_editor.draft.take();
        let rice = draft
            .as_ref()
            .map_or_else(|| cx.rice(), |draft| &draft.preview);
        let salt = (
            "shortcut-list",
            &needle,
            self.key_editor.category.clone(),
            self.key_editor.key_only,
        );
        let mut edit = None;
        ScrollView::vertical(salt).show(ui, theme, |ui| {
            ui.set_max_width(ui.available_width() - theme.space(Space::P16));
            ui.spacing_mut().item_spacing.y = egui::Vec2::ZERO.y;
            let mut found = false;
            for map in maps {
                if self
                    .key_editor
                    .category
                    .as_ref()
                    .is_some_and(|(id, _)| id != &map.id)
                {
                    continue;
                }
                let table = Table {
                    map,
                    maps,
                    rice,
                    theme,
                    dedicated: true,
                };
                let (shown, action) = self.key_groups(ui, &table, &needle);
                found |= shown;
                if action.is_some() {
                    edit = action;
                }
            }
            if !found {
                words(ui, &tr!("keys-no-match"), TextRole::Body, true, theme);
            }
        });
        if let Some(Edit::Set(path, value)) = edit {
            let proposed = draft.get_or_insert_with(|| Draft::new(cx.rice()));
            self.error = proposed
                .stage(path, value)
                .err()
                .map(|error| error.to_string());
        }
        self.key_editor.draft = draft.filter(|draft| !draft.original.is_empty());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sue_wm::shortcuts::{self, SparseKeys};

    fn bind(draft: &mut Draft, command: &str, chords: &str) {
        let (path, value) = shortcuts::bind(
            &draft.preview,
            "sue_paint_keys",
            command,
            &chords.parse().unwrap(),
        );
        draft.stage(path, value).unwrap();
    }

    #[test]
    fn shortcut_draft_preserves_other_sparse_bindings_and_undoes_together() {
        let mut live = RiceSchema::parse(sue_rice::DEFAULT_RICE).unwrap();
        let original = live.to_suerice();
        let mut draft = Draft::new(&live);
        bind(&mut draft, "tool.pick.brush", "B");
        bind(&mut draft, "tool.pick.airbrush", "U");
        bind(&mut draft, "tool.brush", "");
        // Reset Brush alone. The other command in .custom keeps its key.
        bind(&mut draft, "tool.pick.brush", "");
        assert_eq!(live.to_suerice(), original);
        let batch = draft.transaction(&live).unwrap();
        assert_eq!(batch.len(), 2);
        let mut history = sue_core::UndoStack::new();
        history.apply(&mut live, batch).unwrap();
        let sparse = SparseKeys::read(&live, "sue_paint_keys");
        assert!(sparse.get("tool.pick.brush").is_none());
        assert_eq!(sparse.get("tool.pick.airbrush").unwrap().to_string(), "U");
        assert!(
            live.get_keybind("sue_paint_keys.tool_brush")
                .unwrap()
                .is_empty()
        );
        let edited = live.to_suerice();
        assert!(history.undo(&mut live).unwrap());
        assert_eq!(live.to_suerice(), original);
        assert!(history.redo(&mut live).unwrap());
        assert_eq!(live.to_suerice(), edited);
    }

    #[test]
    fn shortcut_draft_drops_no_ops_and_refuses_stale_changes() {
        let mut live = RiceSchema::parse(sue_rice::DEFAULT_RICE).unwrap();
        let mut draft = Draft::new(&live);
        bind(&mut draft, "tool.brush", "R");
        bind(&mut draft, "tool.brush", "B");
        assert!(draft.transaction(&live).unwrap().is_empty());
        bind(&mut draft, "tool.pick.airbrush", "Q");
        live.set(
            "sue_paint_keys.custom",
            RiceValue::Text("unknown=F8".into()),
        )
        .unwrap();
        assert!(draft.transaction(&live).is_err());
        assert_eq!(live.get_str("sue_paint_keys.custom"), Some("unknown=F8"));
    }

    #[test]
    fn named_and_recorded_arrows_share_search_warnings_and_reassignment() {
        use crate::settings::keys::{Holder, finds, others, resolve, take_from};

        let mut rice = RiceSchema::parse(sue_rice::DEFAULT_RICE).unwrap();
        let section = "sue_paint_keys";
        let commands = ["tool.rotate", "brush.bigger"]
            .into_iter()
            .map(|name| KeyCommand {
                command: name.into(),
                label: name.into(),
                defaults: Keybinds::default(),
            })
            .collect();
        let map = KeyMap {
            section: section.into(),
            groups: vec![KeyGroup {
                title: "Tools".into(),
                commands,
            }],
            ..Default::default()
        };
        let recorded = shortcuts::chord_text(egui::Modifiers::NONE, egui::Key::ArrowLeft);
        let arrow: Keybind = recorded.parse().unwrap();
        let named: Keybind = "Left".parse().unwrap();
        for (command, keys) in [
            ("tool.rotate", "Left or R".parse().unwrap()),
            ("brush.bigger", Keybinds::one(arrow)),
        ] {
            let (path, value) = shortcuts::bind(&rice, section, command, &keys);
            rice.set(&path, value).unwrap();
        }
        let resolved = resolve(&rice, &map, &[]);
        let rotate = Holder::Command("tool.rotate".into());
        assert_eq!(
            others(&resolved, "brush.bigger", &arrow),
            std::slice::from_ref(&rotate)
        );
        let editor = Editor {
            key_only: true,
            ..Default::default()
        };
        let brush = map.find("brush.bigger").unwrap();
        let keys = Keybinds::one(arrow);
        assert!(editor.matches("left", Some(named), &map, brush, &keys));
        assert!(finds("left", "", "", "", &keys));
        let Some(Edit::Set(path, value)) = take_from(&rice, &map, &[], &rotate, &arrow) else {
            panic!("the arrow can be taken from Rotate");
        };
        rice.set(&path, value).unwrap();
        assert_eq!(rice.get_keybind(&path).unwrap().to_string(), "R");
        assert!(resolve(&rice, &map, &[]).conflicts.is_empty());
    }

    #[test]
    fn shortcut_filter_can_narrow_b_to_keys_in_one_category() {
        let map = KeyMap {
            id: "paint".into(),
            ..Default::default()
        };
        let command = KeyCommand {
            command: "tool.brush".into(),
            label: "Brush".into(),
            defaults: "B".parse().unwrap(),
        };
        let mut editor = Editor::default();
        let b = "b".parse().ok();
        let unbound = Keybinds::default();
        assert!(editor.matches("b", b, &map, &command, &unbound));
        editor.key_only = true;
        assert!(!editor.matches("b", b, &map, &command, &unbound));
        assert!(editor.matches("b", b, &map, &command, &command.defaults));
        editor.category = Some((map.id.clone(), 1));
        assert!(!editor.includes(&map, 0));
        assert!(editor.includes(&map, 1));
        assert!(!editor.includes(&KeyMap::default(), 1));
        editor.pin(&map, &command);
        assert!(editor.matches("b", b, &map, &command, &unbound));
    }
}
