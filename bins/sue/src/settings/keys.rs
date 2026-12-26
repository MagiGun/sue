//! Keyboard Shortcuts: a studio's commands grouped as its menus are, each
//! with its keys as chips, a search by the command's name or its key, and
//! a mark on every row whose key another command holds too, with an offer
//! to take the key from the other one.
//!
//! Every command can be given a key, whether or not it ships with one:
//! the key goes where `sue_wm::shortcuts::bind` says (the command's own
//! setting, or the studio's setting for commands without a default).

/// Text from the language database's `settings` namespace.
macro_rules! tr {
    ($($arg:tt)*) => { sue_lang::tr!("settings", $($arg)*) };
}

mod editor;
pub(super) use editor::Editor;

use egui::{RichText, Ui};
use std::collections::{HashMap, HashSet};
use sue_rice::{Keybind, Keybinds, RiceParameter, RiceSchema, RiceValue};
use sue_wm::shortcuts::{self, Conflict, SparseKeys};
use sue_wm::ui::{self, Space, Tip};
use sue_wm::{AppletContext, KeyCommand, KeyGroup, KeyMap};

use super::{Edit, Settings};

/// Sue's own keys (the `[keys]` section): run before any studio's.
pub(super) const SUE_KEYS: &str = "keys";

/// The id of the key map of Sue's own keys.
pub(crate) const SUE_KEYMAP: &str = "sue";

/// Sue's own keys as a key map of one group, in the language in use: one
/// row per setting of `[keys]`, each a command named by its setting's key
/// (`command_palette` is `keys.command_palette`), so its rows look, search
/// and warn like a studio's.
pub(crate) fn sue_keymap(rice: &RiceSchema) -> KeyMap {
    let commands = rice
        .entries()
        .iter()
        .filter(|entry| entry.section() == SUE_KEYS)
        .filter_map(|entry| {
            let RiceParameter::Keybind { value } = entry.parameter() else {
                return None;
            };
            let name = entry.path().strip_prefix("keys.")?;
            let defaults = match super::default_of(entry.path()) {
                Some(RiceValue::Keybind(shipped)) => shipped,
                _ => value.clone(),
            };
            Some(KeyCommand {
                command: name.to_owned(),
                label: super::label_of(entry),
                defaults,
            })
        })
        .collect();
    KeyMap {
        id: SUE_KEYMAP.to_owned(),
        title: tr!("sue"),
        section: SUE_KEYS.to_owned(),
        groups: vec![KeyGroup {
            title: tr!("sue"),
            commands,
        }],
    }
}

/// Who holds a key: a command of the key map shown, or a command of
/// another (one of Sue's own keys under a studio's, a studio's command
/// under Sue's own).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Holder {
    /// A command of the key map.
    Command(String),
    /// A command of the key map `map`.
    Other {
        /// That key map's id.
        map: String,
        /// The command.
        command: String,
    },
}

/// The keys of a key map as they are set now.
pub(super) struct Resolved {
    /// Each command once, with its chords, in the map's order.
    pub rows: Vec<(String, Keybinds)>,
    /// The chords held by more than one command (a command of the map
    /// and another of it, or of a key map it meets).
    pub conflicts: Vec<Conflict>,
}

/// Parts the map's id from the command's in the name of a command of
/// another key map.
const OTHER: char = '\u{1f}';

/// The name a holder of a key goes by.
fn holder_of(name: &str) -> Holder {
    match name.split_once(OTHER) {
        Some((map, command)) => Holder::Other {
            map: map.to_owned(),
            command: command.to_owned(),
        },
        None => Holder::Command(name.to_owned()),
    }
}

/// Each command of `map` once, with its chords as set now.
fn rows_of(rice: &RiceSchema, map: &KeyMap) -> Vec<(String, Keybinds)> {
    let sparse = SparseKeys::read(rice, &map.section);
    let mut rows = Vec::new();
    let mut seen = HashSet::new();
    for command in map.commands() {
        if !seen.insert(&command.command) {
            continue;
        }
        let chords = shortcuts::chords_among(
            rice,
            &map.section,
            &command.command,
            &command.defaults,
            &sparse,
        );
        rows.push((command.command.clone(), chords));
    }
    rows
}

/// Resolves `map` against `rice` and the key maps of `maps` it meets: a
/// studio's keys meet Sue's own (which run first, so a press of one never
/// reaches the studio), and Sue's own meet every studio's. Two studios
/// never meet: only one of them is in front.
pub(super) fn resolve(rice: &RiceSchema, map: &KeyMap, maps: &[KeyMap]) -> Resolved {
    let rows = rows_of(rice, map);
    let mine = map.section == SUE_KEYS;
    let mut all: Vec<(String, Keybinds)> = rows.clone();
    for other in maps {
        if other.id == map.id || !(mine || other.section == SUE_KEYS) {
            continue;
        }
        all.extend(
            rows_of(rice, other)
                .into_iter()
                .map(|(command, chords)| (format!("{}{OTHER}{command}", other.id), chords)),
        );
    }
    let borrowed: Vec<(&str, Keybinds)> = all
        .iter()
        .map(|(name, chords)| (name.as_str(), chords.clone()))
        .collect();
    let mut conflicts = shortcuts::conflicts_among(&borrowed);
    // Only a chord a command of this map holds is this map's business.
    conflicts.retain(|conflict| conflict.commands.iter().any(|name| !name.contains(OTHER)));
    Resolved { rows, conflicts }
}

/// The others that hold `chord` besides `me`.
pub(super) fn others(resolved: &Resolved, me: &str, chord: &Keybind) -> Vec<Holder> {
    resolved
        .conflicts
        .iter()
        .filter(|conflict| {
            conflict.commands.iter().any(|name| name == me)
                && shortcuts::same_press(&conflict.chord, chord)
        })
        .flat_map(|conflict| conflict.commands.iter())
        .filter(|name| name.as_str() != me)
        .map(|name| holder_of(name))
        .collect()
}

/// Search for the same press the dispatcher and conflict warnings use.
fn has_press(chords: &Keybinds, key: &Keybind) -> bool {
    chords
        .chords()
        .iter()
        .any(|chord| shortcuts::same_press(chord, key))
}

/// What `holder` is called, in the language in use: a command of `map` by
/// its name, one of another key map with whose it is.
pub(super) fn holder_label(holder: &Holder, map: &KeyMap, maps: &[KeyMap]) -> String {
    match holder {
        Holder::Command(command) => map
            .find(command)
            .map_or_else(|| command.clone(), |found| found.label.clone()),
        Holder::Other { map: id, command } => {
            let Some(other) = maps.iter().find(|other| &other.id == id) else {
                return command.clone();
            };
            let name = other
                .find(command)
                .map_or_else(|| command.clone(), |found| found.label.clone());
            if other.section == SUE_KEYS {
                tr!("keys-sue-key", name = name)
            } else {
                tr!(
                    "keys-studio-key",
                    name = name,
                    studio = other.title.as_str()
                )
            }
        }
    }
}

/// The edit that takes `chord` from `holder` (a command of `map`, or of
/// another key map of `maps`).
pub(super) fn take_from(
    rice: &RiceSchema,
    map: &KeyMap,
    maps: &[KeyMap],
    holder: &Holder,
    chord: &Keybind,
) -> Option<Edit> {
    let (map, command) = match holder {
        Holder::Command(command) => (map, command),
        Holder::Other { map: id, command } => (maps.iter().find(|other| &other.id == id)?, command),
    };
    let (_, chords) = rows_of(rice, map)
        .into_iter()
        .find(|(name, _)| name == command)?;
    let mut left = Keybinds::default();
    for kept in chords.chords() {
        if !shortcuts::same_press(kept, chord) {
            left.push(*kept);
        }
    }
    let (path, value) = shortcuts::bind(rice, &map.section, command, &left);
    Some(Edit::Set(path, value))
}

/// `true` when `needle` (lower case) finds the command `label` (`name`)
/// with `chords` in the group `group`.
pub(super) fn finds(needle: &str, group: &str, label: &str, name: &str, chords: &Keybinds) -> bool {
    needle.is_empty()
        || label.to_lowercase().contains(needle)
        || name.to_lowercase().contains(needle)
        || group.to_lowercase().contains(needle)
        || (!chords.is_empty() && needle.parse().is_ok_and(|key| has_press(chords, &key)))
}

/// The dedicated editor reads the proposed settings. Inline rows in
/// the global search read the live ones. Both use the same controls.
struct Table<'a> {
    map: &'a KeyMap,
    maps: &'a [KeyMap],
    rice: &'a RiceSchema,
    theme: &'a sue_wm::Theme,
    dedicated: bool,
}

impl Settings {
    pub(super) fn keys_ui(
        &mut self,
        ui: &mut Ui,
        id: &str,
        needle: &str,
        cx: &mut AppletContext<'_>,
    ) {
        let Some(map) = cx.catalog.keymap(id) else {
            return;
        };
        super::words(
            ui,
            &tr!("keys-inline"),
            ui::TextRole::Caption,
            true,
            cx.theme,
        );
        let table = Table {
            map,
            maps: &cx.catalog.keymaps,
            rice: cx.rice(),
            theme: cx.theme,
            dedicated: false,
        };
        if let (_, Some(edit)) = self.key_groups(ui, &table, needle) {
            self.apply(cx, edit);
        }
    }

    /// Expand matching categories on search. A user can still collapse an
    /// individual group without losing the current search.
    fn key_groups(&mut self, ui: &mut Ui, table: &Table<'_>, needle: &str) -> (bool, Option<Edit>) {
        let Table {
            map,
            maps,
            rice,
            theme,
            dedicated,
        } = *table;
        let resolved = resolve(rice, map, maps);
        let chord = needle.parse::<Keybind>().ok();
        let chords: HashMap<_, _> = resolved
            .rows
            .iter()
            .map(|(key, chords)| (key.as_str(), chords))
            .collect();
        let mut found = false;
        let mut edit = None;
        for (index, group) in map.groups.iter().enumerate() {
            if dedicated && !self.key_editor.includes(map, index) {
                continue;
            }
            let shown: Vec<_> = group
                .commands
                .iter()
                .filter_map(|command| {
                    let keys = *chords.get(command.command.as_str())?;
                    let matches = if dedicated {
                        self.key_editor.matches(needle, chord, map, command, keys)
                    } else {
                        finds(needle, &group.title, &command.label, &command.command, keys)
                    };
                    matches.then_some((command, keys))
                })
                .collect();
            if shown.is_empty() {
                continue;
            }
            found = true;
            let held_twice = shown
                .iter()
                .filter(|(command, _)| {
                    resolved
                        .conflicts
                        .iter()
                        .any(|conflict| conflict.commands.contains(&command.command))
                })
                .count();
            let mut title = if dedicated {
                editor::category_title(map, group)
            } else {
                group.title.clone()
            };
            if held_twice != 0 {
                title = tr!(
                    "keys-group-held-twice",
                    group = title.as_str(),
                    count = held_twice
                );
            }
            let key = (map.id.as_str(), index);
            if dedicated {
                if !self
                    .key_editor
                    .group(ui, key, &title, theme, &mut self.recording)
                {
                    continue;
                }
            } else if map.groups.len() > 1
                && !self.fold(
                    ui,
                    &format!("keys/{}/{}", map.id, group.title),
                    &title,
                    needle.is_empty(),
                    theme,
                )
            {
                continue;
            }
            ui.push_id(key, |ui| {
                for (command, keys) in shown {
                    if let Some(next) = self.key_row(ui, table, &resolved, command, keys) {
                        self.recording = None;
                        if dedicated {
                            self.key_editor.pin(map, command);
                        }
                        edit = Some(next);
                    }
                }
            });
        }
        (found, edit)
    }

    fn key_row(
        &mut self,
        ui: &mut Ui,
        table: &Table<'_>,
        resolved: &Resolved,
        command: &KeyCommand,
        chords: &Keybinds,
    ) -> Option<Edit> {
        let Table {
            map,
            maps,
            rice,
            theme,
            dedicated,
        } = *table;
        let name = command.command.as_str();
        let recording_id = format!("{}#{name}", map.section);
        let recording = self
            .recording
            .as_ref()
            .filter(|(known, _)| known == &recording_id)
            .map(|(_, index)| *index);
        let set = |keys: &Keybinds| {
            let (path, value) = shortcuts::bind(rice, &map.section, name, keys);
            Edit::Set(path, value)
        };
        let remove = |index| {
            let mut next = chords.clone();
            next.remove(index);
            set(&next)
        };
        let mut edit = None;
        let expanded = dedicated && self.key_editor.expanded(&recording_id);
        let width = ui.available_width();
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = theme.space(Space::P4);
            if dedicated {
                let row = ui::tree_row(("shortcut-command", name), &command.label)
                    .depth(1)
                    .expanded(expanded)
                    .row(|row| {
                        row.width(if width < theme.space(Space::P48) * 8.0 {
                            width
                        } else {
                            width * 0.50
                        })
                    })
                    .show(ui, theme);
                let help = tr!("keys-details-hint");
                let tip = Tip::new(&command.label).help(&help);
                if ui::tooltip(row.response, &tip, theme).clicked() || row.toggled {
                    self.key_editor.toggle(&recording_id);
                    self.recording = None;
                }
            } else {
                ui.label(
                    RichText::new(&command.label)
                        .size(theme.ui_size)
                        .color(theme.text),
                );
            }
            for (index, chord) in chords.chords().iter().enumerate() {
                let on = recording == Some(Some(index));
                let text = if on {
                    tr!("press-keys-ellipsis")
                } else {
                    chord.to_string()
                };
                let take = tr!("take-this-shortcut-away");
                let chip = ui::chip(("sue-key", name, index), &text, on)
                    .removable(&take)
                    .show(ui, theme);
                if chip.removed {
                    edit = Some(remove(index));
                } else {
                    let help = tr!("click-then-press-shortcut-put-here");
                    let shown = chord.to_string();
                    let tip = Tip::new(&command.label).shortcut(&shown).help(&help);
                    if ui::tooltip(chip.response, &tip, theme).clicked() {
                        self.recording = Some((recording_id.clone(), Some(index)));
                    }
                }
            }
            if chords.is_empty() && recording.is_none() {
                ui.label(RichText::new(tr!("none")).color(theme.muted));
            }
            let help = tr!("add-another-shortcut-as-many-as");
            if recording == Some(None) {
                ui::chip(("sue-key-new", name), &tr!("press-keys-ellipsis"), true).show(ui, theme);
            } else {
                let add = if dedicated {
                    ui::button(("sue-key-add", name), &tr!("keys-add"))
                        .ghost()
                        .hint(&help)
                        .show(ui, theme)
                } else {
                    ui::icon_button(("sue-key-add", name), sue_wm::icons::Icon::Plus, &help)
                        .show(ui, theme)
                };
                if add.clicked() {
                    self.recording = Some((recording_id.clone(), None));
                }
            }
        });
        if expanded {
            for (index, chord) in chords.chords().iter().enumerate() {
                ui.horizontal_wrapped(|ui| {
                    ui.add_space(theme.space(Space::P32));
                    ui.label(chord.to_string());
                    if ui::button(("shortcut-edit", name, index), &tr!("keys-edit"))
                        .hint(&tr!("click-then-press-shortcut-put-here"))
                        .show(ui, theme)
                        .clicked()
                    {
                        self.recording = Some((recording_id.clone(), Some(index)));
                    }
                    if ui::button(("shortcut-remove", name, index), &tr!("keys-remove"))
                        .hint(&tr!("take-this-shortcut-away"))
                        .show(ui, theme)
                        .clicked()
                    {
                        edit = Some(remove(index));
                    }
                });
            }
            ui.horizontal_wrapped(|ui| {
                ui.add_space(theme.space(Space::P32));
                if ui::button(("shortcut-reset", name), &tr!("settings-reset"))
                    .enabled(chords != &command.defaults)
                    .hint(&tr!("keys-reset-hint"))
                    .show(ui, theme)
                    .clicked()
                {
                    edit = Some(set(&command.defaults));
                }
                let defaults = if command.defaults.is_empty() {
                    tr!("none")
                } else {
                    command.defaults.to_string()
                };
                ui.label(RichText::new(tr!("keys-default", keys = defaults)).color(theme.muted));
            });
        }
        // A key held by another command too: say which, and offer to take
        // it from the other one.
        for chord in chords.chords() {
            for other in others(resolved, name, chord) {
                let who = holder_label(&other, map, maps);
                ui.horizontal_wrapped(|ui| {
                    let (_, mark) = ui.allocate_space(egui::Vec2::splat(
                        theme.text_size(sue_wm::ui::TextRole::Caption)
                            + theme.space(sue_wm::ui::Space::P2),
                    ));
                    sue_wm::icons::paint(
                        ui.painter(),
                        mark,
                        sue_wm::icons::Icon::Warning,
                        theme.text,
                    );
                    ui.label(
                        RichText::new(tr!(
                            "keys-held-twice",
                            chord = chord.to_string(),
                            other = who.as_str()
                        ))
                        .size(theme.small_size)
                        .color(theme.text),
                    );
                    let offer = tr!(
                        "keys-take-from",
                        chord = chord.to_string(),
                        other = who.as_str()
                    );
                    let help = tr!("keys-take-from-hint");
                    if sue_wm::ui::button(("sue-key-take", name, who.as_str(), chord), &offer)
                        .ghost()
                        .hint(&help)
                        .show(ui, theme)
                        .clicked()
                    {
                        edit = take_from(rice, map, maps, &other, chord);
                    }
                });
            }
        }
        if edit.is_some() {
            self.notice = None;
            return edit;
        }
        if let Some(index) = recording
            && let Some(next) = self.record_chord(chords, index)
        {
            let (path, value) = shortcuts::bind(rice, &map.section, name, &next);
            // Taken already: the information line says by what, at once.
            if !dedicated
                && let Some(chord) = next.chords().iter().find(|chord| !chords.contains(chord))
            {
                let mut after = rice.clone();
                if after.set(&path, value.clone()).is_ok() {
                    let now = resolve(&after, map, maps);
                    let held: Vec<String> = others(&now, name, chord)
                        .iter()
                        .map(|other| holder_label(other, map, maps))
                        .collect();
                    self.notice = (!held.is_empty()).then(|| {
                        tr!(
                            "keys-taken-notice",
                            chord = chord.to_string(),
                            command = command.label.as_str(),
                            others = held.join(", ")
                        )
                    });
                }
            }
            return Some(Edit::Set(path, value));
        }
        None
    }
}
