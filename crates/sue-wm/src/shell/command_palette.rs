//! The command palette: its entries and its window.

use sue_platform::time::Instant;

use super::{Shell, ShellIo, split, templates};
use crate::palette::PaletteOutcome;
use crate::{AppletId, Facts, FilePick, PaletteEntry, ShellRequest, Theme};

/// What a palette entry does.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum PaletteAction {
    Request(Box<ShellRequest>),
    Undo(bool),
    Applet(AppletId, String),
}

fn entry(label: &str, hint: String) -> PaletteEntry {
    PaletteEntry {
        group: "Sue".to_owned(),
        label: label.to_owned(),
        command: label.to_owned(),
        hint,
        ..PaletteEntry::default()
    }
}

impl Shell {
    /// Every palette entry: Sue START, Sue's own actions, new files and the
    /// applets' own commands.
    fn palette_entries(&self, io: &ShellIo<'_>) -> Vec<(PaletteEntry, PaletteAction)> {
        let _language = sue_lang::scope(&crate::sue_language(&io.world.rice));
        let keymap = &self.config.keymap;
        let request = |req| PaletteAction::Request(Box::new(req));
        let command = |name: &str| request(ShellRequest::Command(name.to_owned()));
        let mut entries = vec![(
            entry(&tr!("go-to-the-hub"), String::new()),
            request(ShellRequest::Hub),
        )];
        entries.extend([
            (
                entry(&tr!("open-settings"), keymap.open_settings.to_string()),
                request(ShellRequest::OpenSettings(None)),
            ),
            (
                entry(&tr!("undo"), keymap.undo.to_string()),
                PaletteAction::Undo(false),
            ),
            (
                entry(&tr!("redo"), keymap.redo.to_string()),
                PaletteAction::Undo(true),
            ),
            (
                entry(&tr!("open-file"), keymap.open_file.to_string()),
                command("file.open"),
            ),
            (
                entry(&tr!("open-project"), String::new()),
                request(ShellRequest::PickFile(
                    FilePick::open(None, "open", &tr!("open-project")).extensions(&["sue"]),
                )),
            ),
            (
                entry(&tr!("save-project"), keymap.save.to_string()),
                command("file.save"),
            ),
            (
                entry(&tr!("save-project-as"), String::new()),
                command("file.save_as"),
            ),
        ]);
        if io.work.dir().is_some() {
            entries.push((
                entry(&tr!("recovery-points"), String::new()),
                request(ShellRequest::RecoveryPoints),
            ));
        }
        if crate::shared::possible() {
            entries.push((
                entry(&tr!("shared-folder-item"), String::new()),
                request(ShellRequest::Shared(crate::shared::SharedAsk::Window)),
            ));
        }
        entries.push((
            entry(&tr!("about-sue"), String::new()),
            request(ShellRequest::About),
        ));
        // Phones and tablets leave Sue the way they leave any app.
        if self.form_factor() == sue_platform::FormFactor::Desktop {
            entries.push((
                entry(&tr!("quit-sue"), keymap.quit.to_string()),
                command(crate::menubar::QUIT),
            ));
        }
        for (applet, template) in templates(io.applets, &io.world.rice) {
            entries.push((
                entry(
                    &tr!(
                        "new-file-kind",
                        category = template.category,
                        label = template.label
                    ),
                    String::new(),
                ),
                request(ShellRequest::Create {
                    applet,
                    key: template.key,
                }),
            ));
        }
        // A command the shell offers itself (Undo, Save) is not listed twice.
        let own: Vec<String> = entries
            .iter()
            .map(|(entry, _)| entry.label.to_lowercase())
            .collect();
        let facts = Facts {
            arena: &io.world.arena,
            history: &*io.history,
            rice: &io.world.rice,
        };
        for (manifest, applet) in io.applets.iter() {
            let _language = sue_lang::scope(&crate::applet_language(&io.world.rice, &manifest.id));
            for mut command in applet.commands() {
                if own.contains(&command.label.trim_end_matches("...").to_lowercase()) {
                    continue;
                }
                if command.group.is_empty() {
                    command.group = manifest.title();
                }
                command.grayed = !applet.command_ready(&command.command, &facts);
                let action = PaletteAction::Applet(manifest.id.clone(), command.command.clone());
                entries.push((command, action));
            }
        }
        entries
    }

    pub(super) fn palette_ui(
        &mut self,
        ctx: &egui::Context,
        io: &mut ShellIo<'_>,
        theme: &Theme,
        now: Instant,
    ) {
        if self.palette.is_none() {
            return;
        }
        // Read once as the palette opens: nothing changes behind it.
        if self.palette_rows.is_empty() {
            self.palette_rows = self.palette_entries(io);
        }
        let entries = std::mem::take(&mut self.palette_rows);
        let shown: Vec<PaletteEntry> = entries.iter().map(|(entry, _)| entry.clone()).collect();
        let area = self.page_rect;
        let outcome = self
            .palette
            .as_mut()
            .map_or(PaletteOutcome::Open, |palette| {
                palette.ui(ctx, area, &shown, theme)
            });
        self.touch();
        if outcome == PaletteOutcome::Open {
            self.palette_rows = entries;
        } else if let PaletteOutcome::Run(index) = outcome
            && let Some((_, action)) = entries.into_iter().nth(index)
        {
            match action {
                PaletteAction::Request(request) => {
                    if let Some(request) = self.handle(*request, io, now) {
                        io.requests.push(request);
                    }
                }
                PaletteAction::Undo(redo) => self.undo(io, redo),
                PaletteAction::Applet(id, command) => {
                    let view = self.view(now, 0.0);
                    let _language = sue_lang::scope(&crate::applet_language(&io.world.rice, &id));
                    let (applets, mut cx) = split(io, theme, view);
                    if let Some(applet) = applets.get_mut(&id)
                        && !applet.command(&command, &mut cx)
                    {
                        cx.fail(tr!("is-not-available", command = command));
                    }
                }
            }
        }
    }
}
