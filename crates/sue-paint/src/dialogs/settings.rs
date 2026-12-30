//! The settings dialogs: Keyboard Shortcuts (with
//! what the pen and the mouse do), Preferences and the workspaces.

use egui::{RichText, Ui};
use sue_wm::{AppletContext, Theme};

use sue_wm::ui::{ListRow, ScrollView, Space, form_grid, text_field};

use super::{Outcome, bare, note};
use crate::studio::SuePaint;

/// What the pen and mouse do, for the Keyboard Shortcuts dialog under
/// the keys Settings has: Clip Studio Paint's gestures.
pub(crate) const GESTURES: [(&str, &str); 13] = [
    ("Scroll", "Space+drag, middle drag"),
    ("Rotate the view", "Shift+Space+drag, Shift+wheel"),
    (
        "Zoom in / out by clicking",
        "Ctrl+Space+click / Alt+Space+click",
    ),
    ("Zoom", "Ctrl+wheel"),
    ("Pick a color", "Alt+click, right-click"),
    ("Pick the layer under the pointer", "Ctrl+Shift+click"),
    ("Move the layer (Object)", "Ctrl+drag"),
    ("A tool only while its key is held", "Hold the tool's key"),
    ("Change the brush size", "Ctrl+Alt+drag"),
    ("Straight line", "Shift+drag"),
    (
        "Selection: add / subtract / intersect",
        "Shift / Alt / Shift+Alt",
    ),
    ("Zoom tool: the other way", "Alt+click"),
    ("Command palette", "Command in the status bar"),
];

/// Register Workspace: its name, and whether it keeps the order of the
/// tools too.
pub(super) fn workspace_ui(
    ui: &mut Ui,
    name: &mut String,
    tools: &mut bool,
    theme: &Theme,
) -> Outcome {
    let mut entered = false;
    form_grid(ui, "sue-paint-workspace", theme, |form| {
        let label = bare(tr!("name"));
        form.row(&label, |ui| {
            let field = text_field("sue-paint-workspace-name", name)
                .label(&label)
                .show(ui, theme);
            // The name takes the keys from the start, as a person types it.
            if !field.has_focus() && ui.memory(|memory| memory.focused().is_none()) {
                field.request_focus();
            }
            // Enter in the field is OK (the field gives up the keyboard as
            // it takes the key, so either may be seen this frame).
            entered = (field.lost_focus() || field.has_focus())
                && ui.input(|input| input.key_pressed(egui::Key::Enter));
        });
        form.wide(|ui| {
            let label = tr!("workspace-keeps-tools");
            if sue_wm::ui::checkbox("sue-paint-workspace-tools", &label, *tools)
                .show(ui, theme)
                .clicked()
            {
                *tools = !*tools;
            }
        });
        form.wide(|ui| note(ui, &tr!("workspace-keeps"), theme));
    });
    if entered { Outcome::Ok } else { Outcome::Open }
}

/// Keyboard Shortcuts: the keys set now and the pen and mouse gestures.
pub(super) fn shortcuts_ui(
    ui: &mut Ui,
    cx: &AppletContext<'_>,
    size: egui::Vec2,
    change_keys: &mut bool,
    theme: &Theme,
) -> Outcome {
    let mut outcome = Outcome::Open;
    // Every command can be given a key, but the list shows the ones
    // that have one, as set now.
    let keys = {
        let section = crate::studio::KEYS_SECTION;
        let table = crate::studio::shortcut_table();
        let bound: Vec<sue_wm::shortcuts::Shortcut> = table
            .iter()
            .zip(sue_wm::shortcuts::resolve(cx.rice(), section, table))
            .filter(|(_, chords)| !chords.is_empty())
            .map(|(shortcut, _)| shortcut.clone())
            .collect();
        sue_wm::shortcuts::rows(cx.rice(), section, &bound)
    };
    egui::ScrollArea::vertical()
        .max_height(size.y - 90.0)
        .show(ui, |ui| {
            sue_wm::shortcuts::grid_ui(ui, "sue-paint-keys", &keys, theme);
            ui.add_space(theme.space(Space::P12));
            ui.label(
                RichText::new(tr!("with-the-pen-and-mouse"))
                    .color(theme.text)
                    .strong(),
            );
            let gestures: Vec<(String, String)> = GESTURES
                .iter()
                .map(|(what, how)| (crate::localize(what), crate::localize(how)))
                .collect();
            sue_wm::shortcuts::grid_ui(ui, "sue-paint-gestures", &gestures, theme);
        });
    crate::dialogs::button_row(ui, |ui| {
        if ui.button(tr!("close")).clicked() {
            outcome = Outcome::Cancel;
        }
        if ui
            .button(tr!("change-shortcuts-ellipsis"))
            .on_hover_text(tr!("settings-keymaps-any-number-keys-each"))
            .clicked()
        {
            *change_keys = true;
            outcome = Outcome::Cancel;
        }
    });
    outcome
}

impl SuePaint {
    /// Try a built-in layout or manage registered workspaces.
    pub(super) fn workspaces_ui(
        &mut self,
        ui: &mut Ui,
        cx: &mut AppletContext<'_>,
        theme: &Theme,
    ) -> Outcome {
        let mut outcome = Outcome::Open;
        let mut chosen = None;
        let mut preset_choice = None;
        let mut gone = None;
        let name = bare(tr!("name"));
        let step = theme.space(Space::P48);
        let room = (ui.ctx().content_rect().height() - step * 4.0).clamp(step * 2.0, step * 8.0);
        ScrollView::vertical("sue-paint-workspaces")
            .max_height(room)
            .auto_shrink(false, true)
            .show(ui, theme, |ui| {
                ui.strong(tr!("workspace-built-ins"));
                for preset in &crate::extras::PRESETS {
                    let row = ListRow::new(("workspace-preset", preset.command), &preset.title())
                        .icon(preset.icon.symbol())
                        .detail(&sue_lang::text("paint", preset.detail))
                        .selected(self.workspace_trail.preset == Some(preset.command))
                        .show(ui, theme);
                    if row.response.clicked() {
                        preset_choice = Some(preset.command);
                    }
                }
                ui.add_space(theme.space(Space::P12));
                ui.strong(tr!("workspace-registered"));
                for (index, space) in self.workspaces.iter_mut().enumerate() {
                    ui.horizontal(|ui| {
                        let salt = ("sue-paint-workspace-row", index);
                        let buttons = ui.available_width() / 3.0;
                        text_field(salt, &mut space.name)
                            .label(&name)
                            .width(ui.available_width() - buttons)
                            .show(ui, theme);
                        if ui.button(tr!("use")).clicked() {
                            chosen = Some(index);
                        }
                        if ui.button(tr!("delete")).clicked() {
                            gone = Some(index);
                        }
                    });
                }
                if self.workspaces.is_empty() {
                    note(ui, &tr!("workspace-register-hint"), theme);
                }
            });
        if let Some(command) = preset_choice {
            self.use_preset(command);
            outcome = Outcome::Ok;
        }
        if let Some(index) = chosen {
            self.pick_workspace(index, cx);
            outcome = Outcome::Ok;
        }
        if let Some(index) = gone {
            self.workspaces.remove(index);
        }
        ui.add_space(theme.space(Space::P16));
        super::button_row(ui, |ui| {
            if ui.button(tr!("close")).clicked() {
                outcome = Outcome::Ok;
            }
            if self.workspace_trail.can_return() && ui.button(tr!("workspace-back")).clicked() {
                self.previous_workspace(cx);
                outcome = Outcome::Ok;
            }
        });
        outcome
    }

    /// Keeps the workspace as it is now under `name`.
    pub(super) fn workspace_ok(&mut self, cx: &mut AppletContext<'_>, name: &str, tools: bool) {
        let name = if name.trim().is_empty() {
            tr!("workspace")
        } else {
            name.trim().to_owned()
        };
        let mut space = self.workspace_now(&name);
        space.lines.extend(self.workspace_settings_lines(cx.rice()));
        if tools {
            space.lines.extend(self.workspace_tool_lines());
        }
        match self.workspaces.iter().position(|known| known.name == name) {
            Some(index) => self.workspaces[index] = space,
            None => self.workspaces.push(space),
        }
        self.save_extras(cx);
    }
}
