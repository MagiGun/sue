//! A portable layout contains only the dock, its style and palette
//! switches. Local workspace files may also carry shortcuts, commands
//! and Quick Access sets. They never enter this format.

use std::io::{self, Read};
use std::path::Path;

use sue_wm::keepsakes::{Keepsake, KeepsakeSource, file_name};
use sue_wm::{AppletContext, FilePick, FileType, ShellRequest, Theme};

use super::{
    PRESETS, WORKSPACES_FILE, Workspace, panels_from, panels_line, workspaces_from, workspaces_text,
};
use crate::dialogs::{Dialog, note};
use crate::studio::{SuePaint, me_id};

const EXT: &str = "sueworkspace";
const HEADER: &str = "Sue Workspace 1";
const LIMIT: usize = 64 * 1024;
const NAME_LIMIT: usize = 180;

fn safe_name(name: &str) -> bool {
    let stem = name
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end()
        .to_ascii_uppercase();
    let device = matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CLOCK$" | "CONIN$" | "CONOUT$"
    ) || ["COM", "LPT"].into_iter().any(|prefix| {
        stem.strip_prefix(prefix).is_some_and(|n| {
            n.len() == 1 && n.as_bytes()[0].is_ascii_digit() || matches!(n, "¹" | "²" | "³")
        })
    });
    !device
        && !name.is_empty()
        && name.trim() == name
        && !name.starts_with('.')
        && !name.ends_with('.')
        && name.len() <= NAME_LIMIT
        && name
            .chars()
            .all(|ch| ch.is_alphanumeric() || " _-+.()'’&".contains(ch))
}

fn io_error(error: io::Error) -> String {
    tr!("workspace-transfer-io", error = crate::why(&error))
}

/// Append without rewriting previous sections or silently replacing a
/// registration made by another instance while this profile was open.
fn register(
    folder: &Path,
    style: &str,
    known: &[Workspace],
    space: &Workspace,
) -> Result<(), String> {
    let path = folder.join(crate::layout_style::file_for(style, WORKSPACES_FILE));
    let mut text = match sue_platform::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => String::new(),
        Err(error) => return Err(io_error(error)),
    };
    if workspaces_from(&text) != known {
        return Err(tr!("workspace-transfer-changed"));
    }
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    text.push_str(&workspaces_text(std::slice::from_ref(space)));
    sue_platform::fs::create_dir_all(folder).map_err(io_error)?;
    sue_platform::write_atomic(&path, text.as_bytes()).map_err(io_error)
}

/// Keep the exact validated layout until confirmation. The file can be
/// moved or replaced while the question is open.
#[derive(Clone, Debug)]
pub(crate) struct Preview {
    space: Workspace,
    name: String,
    summary: String,
    switch: bool,
}

impl Preview {
    pub(crate) fn show(&mut self, ui: &mut egui::Ui, theme: &Theme) {
        ui.strong(&self.name);
        if self.space.name != self.name {
            ui.label(tr!(
                "workspace-transfer-copy",
                name = self.space.name.as_str()
            ));
        }
        ui.label(&self.summary);
        note(ui, &tr!("workspace-transfer-private"), theme);
        if sue_wm::ui::checkbox(
            "workspace-switch",
            &tr!("workspace-transfer-switch"),
            self.switch,
        )
        .show(ui, theme)
        .clicked()
        {
            self.switch = !self.switch;
        }
        if self.switch {
            note(ui, &tr!("workspace-transfer-back"), theme);
        }
    }
}

impl SuePaint {
    pub(crate) fn pick_workspace_file(&self, cx: &mut AppletContext<'_>, import: bool) {
        let pick = if import {
            FilePick::open(
                Some(me_id()),
                "workspace-import",
                &tr!("workspace-import-title"),
            )
        } else {
            let name = self
                .current_workspace
                .clone()
                .or_else(|| {
                    PRESETS
                        .iter()
                        .find(|preset| Some(preset.command) == self.workspace_trail.preset)
                        .map(|preset| preset.title())
                })
                .filter(|name| safe_name(name))
                .unwrap_or_else(|| tr!("workspace"));
            FilePick::save(
                Some(me_id()),
                "workspace-export",
                &tr!("workspace-export-title"),
                &format!("{name}.{EXT}"),
            )
        };
        cx.request(ShellRequest::PickFile(pick.types(vec![FileType::new(
            &tr!("workspace-transfer-type"),
            &[EXT],
        )])));
    }

    fn transfer_name(&self, original: &str) -> String {
        let taken: std::collections::HashSet<_> = self
            .workspaces
            .iter()
            .map(|space| space.name.trim().to_lowercase())
            .chain(PRESETS.iter().map(|preset| preset.title().to_lowercase()))
            .collect();
        let mut name = original.to_owned();
        let mut number = 2;
        while taken.contains(&name.to_lowercase()) {
            let suffix = format!(" ({number})");
            let end = original.floor_char_boundary(NAME_LIMIT - suffix.len());
            name = format!("{}{suffix}", original[..end].trim_end());
            number += 1;
        }
        name
    }

    fn portable_workspace(&self, name: &str) -> Result<String, String> {
        if !safe_name(name) {
            return Err(tr!("workspace-transfer-name"));
        }
        let (panels, dock) = self
            .hidden_all
            .as_ref()
            .map_or((&self.panels, &self.dock), |(panels, dock)| (panels, dock));
        self.portable_text(name, panels, self.strip_as_tab, &dock.to_lines())
    }

    /// A workspace file: only the layout style, the palette switches and
    /// the dock in `lines`, checked as an import would.
    fn portable_text(
        &self,
        name: &str,
        panels: &crate::studio::Panels,
        strip_as_tab: bool,
        lines: &[String],
    ) -> Result<String, String> {
        let dock = Self::read_layout(lines, &self.style_layout())
            .ok_or_else(|| tr!("workspace-transfer-invalid"))?;
        let mut lines = vec![format!("style {}", self.layout_style), panels_line(panels)];
        if strip_as_tab {
            lines.push("strip tab".to_owned());
        }
        lines.extend(dock.to_lines());
        let text = format!("{HEADER}\n[{name}]\n{}\n", lines.join("\n"));
        self.preview_workspace(&text)?;
        Ok(text)
    }

    /// The registered workspaces as files Import Workspace takes, for the
    /// person's own copy of their things. A name the file format refuses
    /// is spelled with plain signs.
    pub(crate) fn keep_workspaces(&self, kept: &mut Vec<Keepsake>) {
        for space in &self.workspaces {
            let plain: String = space
                .name
                .chars()
                .map(|sign| {
                    if sign.is_alphanumeric() || " _-+()'&".contains(sign) {
                        sign
                    } else {
                        '_'
                    }
                })
                .collect();
            let name = file_name(&plain);
            let text = space
                .lines
                .iter()
                .find_map(|line| panels_from(line))
                .ok_or_else(|| tr!("workspace-transfer-invalid"))
                .and_then(|panels| {
                    let strip = space.lines.iter().any(|line| line == "strip tab");
                    self.portable_text(&name, &panels, strip, &space.lines)
                });
            // One it cannot write is still in Sue Paint's own folder.
            if let Ok(text) = text {
                kept.push(Keepsake {
                    group: tr!("keep-workspaces"),
                    back: tr!("keep-workspaces-back"),
                    name: format!("{name}.{EXT}"),
                    count: 1,
                    source: KeepsakeSource::Bytes(text.into_bytes()),
                });
            }
        }
    }

    pub(crate) fn preview_workspace(&self, text: &str) -> Result<Preview, String> {
        let invalid = || tr!("workspace-transfer-invalid");
        if text.len() > LIMIT || text.lines().count() > 256 {
            return Err(invalid());
        }
        let mut input = text.lines();
        if input.next() != Some(HEADER) {
            return Err(tr!("workspace-transfer-version"));
        }
        let name = input
            .next()
            .and_then(|line| line.strip_prefix('[')?.strip_suffix(']'))
            .filter(|name| safe_name(name))
            .ok_or_else(|| tr!("workspace-transfer-name"))?;
        let lines: Vec<String> = input.map(str::to_owned).collect();
        let [style, switches, dock_lines @ ..] = lines.as_slice() else {
            return Err(invalid());
        };
        if style.strip_prefix("style ") != Some(self.layout_style) {
            return Err(tr!("workspace-transfer-style"));
        }
        panels_from(switches).ok_or_else(invalid)?;
        let dock_lines = match dock_lines {
            [first, rest @ ..] if first == "strip tab" => rest,
            _ => dock_lines,
        };
        // The local reader tolerates unknown lines, old syntax and bad
        // geometry. A transfer must instead match the writer exactly.
        if dock_lines.iter().any(|line| {
            line.len() > 2048
                || !line.is_ascii()
                || line.strip_prefix("float-tabs ").is_some_and(|group| {
                    !group
                        .split_once(':')
                        .and_then(|(n, _)| n.parse::<f32>().ok())
                        .is_some_and(|n| n > 0.0 && n <= 1.0e6)
                })
        }) {
            return Err(invalid());
        }
        let dock = Self::read_layout(dock_lines, &self.style_layout()).ok_or_else(invalid)?;
        if dock.to_lines() != dock_lines {
            return Err(invalid());
        }
        Ok(Preview {
            space: Workspace {
                name: name.to_owned(),
                lines,
            },
            name: self.transfer_name(name),
            summary: tr!(
                "workspace-transfer-layout",
                left = dock.left.len(),
                right = dock.right.len(),
                floating = dock.floating.len() + dock.windows.len(),
                icons = dock.iconized.len()
            ),
            switch: true,
        })
    }

    pub(crate) fn workspace_file_picked(
        &mut self,
        cx: &mut AppletContext<'_>,
        path: &Path,
        import: bool,
    ) {
        let result = (|| {
            if !path
                .extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case(EXT))
            {
                return Err(tr!("workspace-transfer-type-error"));
            }
            if import {
                let mut text = String::new();
                sue_platform::fs::open(path)
                    .map_err(io_error)?
                    .take(LIMIT as u64 + 1)
                    .read_to_string(&mut text)
                    .map_err(io_error)?;
                self.dialog = Some(Dialog::WorkspaceImport(self.preview_workspace(&text)?));
            } else {
                let name = path
                    .file_stem()
                    .and_then(|name| name.to_str())
                    .unwrap_or_default();
                let text = self.portable_workspace(name)?;
                sue_platform::write_atomic(path, text.as_bytes()).map_err(io_error)?;
                cx.notify(tr!("workspace-transfer-exported", name = name));
            }
            Ok(())
        })();
        if let Err(error) = result {
            cx.fail(error);
        }
    }

    pub(crate) fn accept_workspace_file(
        &mut self,
        cx: &mut AppletContext<'_>,
        mut preview: Preview,
    ) {
        if preview.space.lines[0] != format!("style {}", self.layout_style)
            || preview.name != self.transfer_name(&preview.space.name)
        {
            cx.fail(tr!("workspace-transfer-changed"));
            return;
        }
        let Some(folder) = crate::colorsets::folder(cx) else {
            cx.fail(tr!("sue-paint-has-no-data-folder"));
            return;
        };
        preview.space.name.clone_from(&preview.name);
        if let Err(error) = register(&folder, self.layout_style, &self.workspaces, &preview.space) {
            cx.fail(error);
            return;
        }
        self.workspaces.push(preview.space);
        if preview.switch {
            self.remember_workspace(None);
            self.use_workspace(self.workspaces.len() - 1);
        } else {
            self.refresh_workspace_menu();
        }
        cx.notify(tr!("workspace-transfer-imported", name = preview.name));
    }
}

#[cfg(test)]
mod tests;
