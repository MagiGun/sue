//! The keys that work everywhere in Sue.

use sue_platform::time::Instant;

use super::{Shell, ShellIo, split};
use crate::{AppletId, AppletRole, ShellRequest, keys};

/// The command a studio makes a new file with.
const NEW_FILE: &str = "file.new";

impl Shell {
    /// The workspace (the first studio) and the keys of its New command,
    /// which work on Sue START too.
    pub(super) fn start_new_key(io: &ShellIo<'_>) -> Option<(AppletId, sue_rice::Keybinds)> {
        let manifest = io.applets.with_role(AppletRole::Studio).next()?;
        let applet = io.applets.get(&manifest.id)?;
        let hint = applet
            .commands()
            .into_iter()
            .find(|entry| entry.command == NEW_FILE)?
            .hint;
        let keys = hint.parse::<sue_rice::Keybinds>().ok()?;
        (!keys.chords().is_empty()).then(|| (manifest.id.clone(), keys))
    }

    /// The chords the open studio or tool uses itself: they stay with it,
    /// so Sue's keys that share them do nothing while it is open.
    pub(super) fn reserved_keys(&self, io: &ShellIo<'_>) -> Vec<sue_rice::Keybind> {
        self.page
            .as_ref()
            .and_then(|page| io.applets.get(page))
            .map(|applet| applet.reserved_keys())
            .unwrap_or_default()
    }

    /// The chord a menu or the palette shows for one of Sue's keys (its
    /// chords, then those of its alternative): the first that works where
    /// Sue is now, or nothing when the open studio or tool keeps them all.
    pub(super) fn shown_key(
        reserved: &[sue_rice::Keybind],
        binds: &[&sue_rice::Keybinds],
    ) -> String {
        binds
            .iter()
            .flat_map(|bind| bind.chords())
            .find(|chord| !reserved.contains(chord))
            .map(ToString::to_string)
            .unwrap_or_default()
    }

    pub(super) fn global_keys(&mut self, ctx: &egui::Context, io: &mut ShellIo<'_>, now: Instant) {
        if io.applets.captures_keys() {
            return;
        }
        let keymap = self.config.keymap.clone();
        let typing = ctx.text_edit_focused();
        let reserved = self.reserved_keys(io);
        let take = |input: &mut egui::InputState, bind: &sue_rice::Keybinds| {
            keys::consume_except(input, bind, &reserved)
        };
        let (undo, redo, settings, open, save, quit) = ctx.input_mut(|input| {
            let redo = take(input, &keymap.redo) || take(input, &keymap.redo_alt);
            (
                take(input, &keymap.undo),
                redo,
                take(input, &keymap.open_settings),
                take(input, &keymap.open_file),
                take(input, &keymap.save),
                take(input, &keymap.quit),
            )
        });
        if undo {
            self.undo(io, false);
        }
        if redo {
            self.undo(io, true);
        }
        if settings {
            self.handle(ShellRequest::OpenSettings(None), io, now);
        }
        if open {
            // The page opens files its own way first.
            let handled = match self.page.clone() {
                Some(page) => {
                    let view = self.view(now, 0.0);
                    let theme = self.theme.clone();
                    let _language = sue_lang::scope(&crate::applet_language(&io.world.rice, &page));
                    let (applets, mut cx) = split(io, &theme, view);
                    applets
                        .get_mut(&page)
                        .is_some_and(|applet| applet.command("file.open", &mut cx))
                }
                None => false,
            };
            if !handled {
                io.requests
                    .push(ShellRequest::Command("file.open".to_owned()));
            }
        }
        if save {
            // The page saves its own way first (Sue Paint writes the
            // picture's .clip); else the project is saved.
            let handled = match self.page.clone() {
                Some(page) => {
                    let view = self.view(now, 0.0);
                    let theme = self.theme.clone();
                    let _language = sue_lang::scope(&crate::applet_language(&io.world.rice, &page));
                    let (applets, mut cx) = split(io, &theme, view);
                    applets
                        .get_mut(&page)
                        .is_some_and(|applet| applet.command("file.save", &mut cx))
                }
                None => false,
            };
            if !handled {
                io.requests
                    .push(ShellRequest::Command("file.save".to_owned()));
            }
        }
        if quit {
            io.requests
                .push(ShellRequest::Command("app.quit".to_owned()));
        }
        // On Sue START the workspace's New key still makes a new file:
        // the studio opens and asks for it.
        if self.page.is_none()
            && let Some((studio, keys)) = Self::start_new_key(io)
            && ctx.input_mut(|input| keys::consume_except(input, &keys, &[]))
        {
            let view = self.view(now, 0.0);
            let theme = self.theme.clone();
            let _language = sue_lang::scope(&crate::applet_language(&io.world.rice, &studio));
            let (applets, mut cx) = split(io, &theme, view);
            if let Some(applet) = applets.get_mut(&studio) {
                applet.command(NEW_FILE, &mut cx);
            }
            self.open(studio, io.applets);
        }
        if typing || self.palette.is_some() {
            return;
        }
        let (palette, escape) = ctx.input_mut(|input| {
            (
                take(input, &keymap.command_palette) || take(input, &keymap.command_palette_alt),
                self.window.is_some()
                    && self.window_appear.target() > 0.0
                    && input.key_pressed(egui::Key::Escape),
            )
        });
        if palette {
            self.open_palette();
        }
        if escape {
            self.close_window();
        }
    }
}
