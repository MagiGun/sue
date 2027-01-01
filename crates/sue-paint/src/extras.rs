//! Palettes that keep work at hand: Auto Actions (menu commands recorded
//! and played back), the Item Bank (sub tools kept to add again), Info
//! (what is under the pointer) and registered workspaces (palette layouts
//! by name), each kept in Sue Paint's data folder, with the palette layout
//! as it was last left.

use std::path::Path;

use sue_wm::AppletContext;

pub(crate) use crate::panels::auto_action::AutoActions;
pub(crate) use crate::panels::item_bank::Item;
use crate::studio::{Panels, SuePaint};

mod presets;
pub(crate) mod transfer;
pub(crate) use presets::{PRESETS, WorkspaceTrail};

/// The Sue Paint Guide (Help), as headings (`# `) and paragraphs.
#[must_use]
pub(crate) fn guide() -> Vec<String> {
    [
        tr!("starting"),
        tr!("file-new-makes-illustration-comic-webtoon"),
        tr!("tools"),
        tr!("tool-strip-left-holds-tools-sub"),
        tr!("alt-picks-color-while-drawing-space"),
        tr!("layers"),
        tr!("raster-layers-hold-pixels-vector-layers"),
        tr!("colors"),
        tr!("colors-set-the-main-color-x-switches"),
        tr!("selections"),
        tr!("selection-tools-make-selection-launcher-under"),
        tr!("pages-and-books"),
        tr!("comic-story-pages-story-menu-adds"),
        tr!("animation-2"),
        tr!("animation-timeline-new-timeline-starts-animation"),
        tr!("repeating-work"),
        tr!("auto-actions-navigator-palette-records-menu"),
        tr!("exporting"),
        tr!("file-export-writes-png-jpeg-jpeg"),
    ]
    .map(String::from)
    .to_vec()
}

/// What Help, Check for Updates says.
#[must_use]
pub(crate) fn updates() -> Vec<String> {
    vec![
        tr!("this-is-sue", value = sue_core::SUE_VERSION),
        tr!("new-versions-are-published-as-releases"),
        "https://github.com/MagiGun/sue/releases".to_owned(),
        tr!("sue-never-downloads-installs-anything-itself"),
    ]
}

/// Named sections of lines: `[name]` then its lines.
pub(crate) fn sections(text: &str) -> Vec<(String, Vec<String>)> {
    let mut out: Vec<(String, Vec<String>)> = Vec::new();
    for line in text.lines() {
        let line = line.trim_end();
        if let Some(name) = line
            .strip_prefix('[')
            .and_then(|rest| rest.strip_suffix(']'))
        {
            out.push((name.to_owned(), Vec::new()));
        } else if !line.is_empty()
            && let Some((_, lines)) = out.last_mut()
        {
            lines.push(line.to_owned());
        }
    }
    out
}

pub(crate) fn write_sections<'a>(items: impl Iterator<Item = (&'a str, Vec<String>)>) -> String {
    let mut out = String::new();
    for (name, lines) in items {
        out.push('[');
        out.push_str(name);
        out.push_str("]\n");
        for line in lines {
            out.push_str(&line);
            out.push('\n');
        }
    }
    out
}

/// What the Information, Item Bank, Auto Action, Sub View and Material
/// palettes keep besides the older fields of `SuePaint`.
#[derive(Debug, Default)]
pub(crate) struct Extras {
    /// Distinguish new marks even when the host reports the same time for both.
    pub stroke_serial: u64,
    /// The picture the last stroke was drawn on and where in it the
    /// stroke ended: a click with Shift draws on from there.
    pub stroke_end: Option<(sue_core::EntityId, [f32; 2])>,
    /// Strokes that lifted before the current contact.
    pub strokes: crate::canvas::engine::Lane,
    /// Filtering and favorites in the 3D Tool Property palette.
    pub world: crate::panels::tool_property::world::WorldTools,
    pub figure_controls: crate::panels::figure_controls::Sections,
    /// What the Information palette shows.
    pub info: crate::panels::InfoOptions,
    /// The Item Bank's pictures, PNG files in its folder.
    pub pictures: Vec<std::path::PathBuf>,
    /// Thumbnails of the Item Bank's pictures.
    pub bank_thumbs: crate::panels::item_bank::Thumbs,
    /// The frame the Item Bank was last drawn in.
    pub bank_drawn: Option<u64>,
    /// Whether the current layer has pixels, as of its id and revision.
    pub layer_drawn: std::cell::Cell<Option<(sue_core::EntityId, u64, bool)>>,
    /// The Material palette's view: its folder, search, size and picks.
    pub material: crate::panels::MaterialView,
    /// The library keys of the favorite materials, as of the last frame
    /// the Material palette drew.
    pub material_favorites: Vec<String>,
}

/// The file in Sue Paint's data folder that keeps the palette layout
/// between runs (never inside a document), for the default layout style
/// (another style keeps `layout.<id>.txt`, `layout_style::file_for`).
const LAYOUT_FILE: &str = "layout.txt";

/// The file the Auto Action sets are kept in.
pub(crate) const AUTO_FILE: &str = "auto_actions.txt";

/// The file of the last canvas the New dialog made, one preset line.
const LAST_CANVAS_FILE: &str = "last_canvas.txt";

/// The file the registered workspaces are kept in, a section each.
const WORKSPACES_FILE: &str = "workspaces.txt";

/// The word of a workspace's lines that keep keyboard shortcuts.
const KEYS_WORD: &str = "keys";

/// Its line for the keys of commands that ship without one.
const SPARSE_WORD: &str = sue_wm::shortcuts::SPARSE_KEY;

/// The word of a workspace's lines that keep the order of the tools.
const TOOLS_WORD: &str = "tools";

/// The word of a workspace's line that keeps the unit of lengths.
const UNIT_WORD: &str = "unit";

/// Whether a workspace's `lines` keep the order of the tools.
pub(crate) fn keeps_tools(lines: &[String]) -> bool {
    lines.iter().any(|line| line == TOOLS_WORD)
}

/// Chords as one word of a workspace line: `Ctrl+E or F7`, or `none`.
fn chords_word(chords: &sue_rice::Keybinds) -> String {
    if chords.is_empty() {
        "none".to_owned()
    } else {
        chords.to_string()
    }
}

/// Chords as [`chords_word`] wrote them.
fn read_chords(text: &str) -> Option<sue_rice::Keybinds> {
    text.trim().parse().ok()
}

/// The file the default workspace is kept in (Use Current Workspace as
/// Default), one section as `workspaces.txt` has.
const DEFAULT_FILE: &str = "default_workspace.txt";

/// The rice key: Sue Paint opens with its palettes where they were left.
pub(crate) const REMEMBER_LAYOUT: &str = "sue_paint.remember_layout";

/// How long the layout stays the same before it is written (seconds), so
/// moving a window writes it once.
const LAYOUT_SETTLE: f64 = 0.5;

fn remember_layout(cx: &AppletContext<'_>) -> bool {
    cx.rice().get_bool(REMEMBER_LAYOUT).unwrap_or(true)
}

/// A palette layout kept by name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Workspace {
    pub name: String,
    pub lines: Vec<String>,
}

// ----- The lines a layout or workspace is kept as -------------------------
//
// These lines are a file format (docs/paint-workspace-files.md), never
// interface text: they are written in English whatever the language, and
// read in English.

/// The word before the ten palette switches.
const PANELS_WORD: &str = "panels";
/// The word before whether the menu bar shows (1) or not (0).
const MENUS_WORD: &str = "menus";
/// The word before the layout style a workspace was made in.
const STYLE_WORD: &str = "style";
/// The word before how the strip opens its palettes (`tab` or `popup`).
const STRIP_WORD: &str = "strip";
/// Panels as a line of flags.
#[must_use]
pub(crate) fn panels_line(panels: &Panels) -> String {
    let flags = [
        panels.command_bar,
        panels.tool,
        panels.sub_tool,
        panels.tool_property,
        panels.brush_size,
        panels.color,
        panels.color_set,
        panels.navigator,
        panels.layer,
        panels.timeline,
    ];
    let bits: String = flags.iter().map(|on| if *on { '1' } else { '0' }).collect();
    format!("{PANELS_WORD} {bits}")
}

/// Panels from [`panels_line`].
#[must_use]
pub(crate) fn panels_from(line: &str) -> Option<Panels> {
    let bits = line.strip_prefix(PANELS_WORD)?.strip_prefix(' ')?;
    if bits.len() != 10 || !bits.chars().all(|c| c == '0' || c == '1') {
        return None;
    }
    let bits: Vec<bool> = bits.chars().map(|c| c == '1').collect();
    Some(Panels {
        command_bar: bits[0],
        tool: bits[1],
        sub_tool: bits[2],
        tool_property: bits[3],
        brush_size: bits[4],
        color: bits[5],
        color_set: bits[6],
        navigator: bits[7],
        layer: bits[8],
        timeline: bits[9],
    })
}

/// Whether the menu bar shows, from a `menus` line.
fn menus_from(line: &str) -> Option<bool> {
    match line.strip_prefix(MENUS_WORD)?.strip_prefix(' ')? {
        "1" => Some(true),
        "0" => Some(false),
        _ => None,
    }
}

pub(crate) fn read(folder: Option<&Path>, file: &str) -> Option<String> {
    sue_platform::fs::read_to_string(folder?.join(file)).ok()
}

pub(crate) fn write(folder: Option<&Path>, file: &str, text: &str) -> Result<(), String> {
    let folder = folder.ok_or(tr!("sue-paint-has-no-data-folder"))?;
    sue_platform::fs::create_dir_all(folder)
        .and_then(|()| sue_platform::fs::write(folder.join(file), text))
        .map_err(|error| error.to_string())
}

/// Workspaces from a `workspaces.txt` text.
pub(crate) fn workspaces_from(text: &str) -> Vec<Workspace> {
    sections(text)
        .into_iter()
        .map(|(name, lines)| Workspace { name, lines })
        .collect()
}

pub(crate) fn workspaces_text(spaces: &[Workspace]) -> String {
    write_sections(
        spaces
            .iter()
            .map(|space| (space.name.as_str(), space.lines.clone())),
    )
}

impl SuePaint {
    /// Reads the auto actions, the item bank and the workspaces, once.
    pub(crate) fn load_extras(&mut self, cx: &AppletContext<'_>) {
        if self.auto.loaded {
            return;
        }
        self.auto.loaded = true;
        let folder = crate::colorsets::folder(cx);
        self.auto
            .load(read(folder.as_deref(), AUTO_FILE).as_deref());
        self.item_bank = read(folder.as_deref(), "item_bank.txt")
            .map(|text| text.lines().filter_map(Item::from_line).collect())
            .unwrap_or_default();
        self.extras.figure_controls.load(folder.as_deref());
        self.extras.info = read(folder.as_deref(), crate::panels::InfoOptions::FILE)
            .map(|text| crate::panels::InfoOptions::from_text(&text))
            .unwrap_or_default();
        self.extras.material.sorting =
            read(folder.as_deref(), crate::panels::MaterialSorting::FILE)
                .and_then(|text| crate::panels::MaterialSorting::of_word(text.trim()))
                .unwrap_or_default();
        self.extras.pictures = crate::panels::bank_pictures(folder.as_deref());
        self.canvas_presets = read(folder.as_deref(), "canvas_presets.txt")
            .map(|text| {
                text.lines()
                    .filter_map(crate::dialogs::CanvasPreset::from_line)
                    .collect()
            })
            .unwrap_or_default();
        self.last_canvas = read(folder.as_deref(), LAST_CANVAS_FILE)
            .and_then(|text| crate::dialogs::CanvasPreset::from_line(text.trim_end()));
        // The brush tips made from pictures, in the materials location.
        if let Some(entries) = crate::materials::location(cx)
            .and_then(|folder| sue_platform::list_dir(&folder.join("tips"), true).ok())
        {
            for entry in entries {
                let path = entry.path;
                let name = path
                    .file_stem()
                    .map(|stem| stem.to_string_lossy().into_owned())
                    .unwrap_or_default();
                if let Some(shape) = sue_platform::fs::read(&path)
                    .ok()
                    .and_then(|bytes| sue_io::decode_png(&bytes).ok())
                    .and_then(|decoded| {
                        let tile = decoded.tile;
                        crate::brush::TipShape::from_imported_rgba(
                            &name,
                            tile.bytes()?,
                            tile.width(),
                            tile.height(),
                        )
                    })
                {
                    crate::brush::register_shape(shape);
                }
            }
        }
        self.load_command_bar(folder.as_deref());
        self.layout_style = crate::layout_style::current(cx.rice()).id;
        self.load_style_files(folder.as_deref(), remember_layout(cx));
    }

    /// Reads the layout style in use's workspaces, its default workspace
    /// and, when `remember`, its palettes where they were left (else where
    /// people chose as the default, else the style's own arrangement).
    fn load_style_files(&mut self, folder: Option<&Path>, remember: bool) {
        let style = self.layout_style;
        let file = |name: &str| crate::layout_style::file_for(style, name);
        self.workspaces = read(folder, &file(WORKSPACES_FILE))
            .map(|text| workspaces_from(&text))
            .unwrap_or_default();
        self.default_workspace = read(folder, &file(DEFAULT_FILE))
            .and_then(|text| workspaces_from(&text).into_iter().next());
        self.current_workspace = None;
        self.workspace_trail = WorkspaceTrail::default();
        self.hidden_all = None;
        self.refresh_workspace_menu();
        let kept = remember
            .then(|| read(folder, &file(LAYOUT_FILE)))
            .flatten()
            .map(|text| text.lines().map(str::to_owned).collect::<Vec<String>>());
        if let Some(lines) = kept {
            self.apply_layout(&lines);
        } else if let Some(space) = self.default_workspace.clone() {
            self.apply_layout(&space.lines);
        } else {
            self.dock = self.style_layout();
            self.panels = Panels::default();
        }
        self.layout_kept = read(folder, &file(LAYOUT_FILE))
            .map(|text| text.lines().map(str::to_owned).collect())
            .unwrap_or_else(|| self.workspace_now("").lines);
    }

    /// Follows the setting `sue_paint.layout_style` (changed in Settings,
    /// by the Window menu or by undo): the palettes as they are now are
    /// kept for the style left, and the new style's come back.
    pub(crate) fn follow_layout_style(&mut self, cx: &mut AppletContext<'_>) {
        let wanted = crate::layout_style::current(cx.rice()).id;
        if wanted != self.layout_style && self.auto.loaded {
            let folder = crate::colorsets::folder(cx);
            self.switch_layout_style(wanted, folder.as_deref(), remember_layout(cx));
        }
    }

    /// Changes to the layout style `id`: writes the palettes as they are
    /// for the style in use, then lays out `id`'s as they were left (kept
    /// for this run, else in its files), else its default workspace, else
    /// its own arrangement; its workspaces fill Window, Workspace.
    pub(crate) fn switch_layout_style(
        &mut self,
        id: &'static str,
        folder: Option<&Path>,
        remember: bool,
    ) {
        if id == self.layout_style {
            return;
        }
        let lines = self.workspace_now("").lines;
        let text: String = lines.iter().map(|line| format!("{line}\n")).collect();
        if remember {
            let _ = write(
                folder,
                &crate::layout_style::file_for(self.layout_style, LAYOUT_FILE),
                &text,
            );
        }
        self.kept_styles
            .retain(|(style, _)| *style != self.layout_style);
        self.kept_styles.push((self.layout_style, lines));
        self.layout_style = id;
        let kept = self
            .kept_styles
            .iter()
            .find(|(style, _)| *style == id)
            .map(|(_, lines)| lines.clone());
        self.load_style_files(folder, remember);
        if let Some(lines) = kept {
            self.apply_layout(&lines);
        }
        self.layout_kept = self.workspace_now("").lines;
    }

    /// Writes the palette layout to the data folder once it has stayed the
    /// same a moment, when Settings say to remember it.
    pub(crate) fn keep_layout(&mut self, ctx: &egui::Context, cx: &mut AppletContext<'_>) {
        if self.dock.dragging() || ctx.input(|i| i.pointer.primary_down()) {
            return;
        }
        let changed = self.observe_layout(ctx.input(|i| i.pointer.primary_released()));
        if !remember_layout(cx) {
            self.layout_changed = None;
            self.dock_trail.request_save_when_enabled();
            return;
        }
        let now = ctx.input(|input| input.time);
        if changed {
            self.layout_changed = Some(now);
        }
        let Some(since) = self.layout_changed else {
            return;
        };
        if now - since < LAYOUT_SETTLE {
            let left = LAYOUT_SETTLE - (now - since).max(0.0);
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(left + 0.01));
            return;
        }
        self.layout_changed = None;
        let lines = self.workspace_now("").lines;
        if lines == self.layout_kept {
            return;
        }
        let text: String = lines.iter().map(|line| format!("{line}\n")).collect();
        let folder = crate::colorsets::folder(cx);
        let file = crate::layout_style::file_for(self.layout_style, LAYOUT_FILE);
        if let Err(error) = write(folder.as_deref(), &file, &text) {
            cx.fail(tr!(
                "cannot-keep-the-palettes-settings",
                error = crate::why(&error)
            ));
        }
        self.layout_kept = lines;
    }

    /// Remembers `made` as the last canvas the New dialog made, for the
    /// next New dialog to open with.
    pub(crate) fn keep_last_canvas(
        &mut self,
        cx: &mut AppletContext<'_>,
        made: crate::dialogs::CanvasPreset,
    ) {
        let folder = crate::colorsets::folder(cx);
        if let Err(error) = write(folder.as_deref(), LAST_CANVAS_FILE, &made.to_line()) {
            cx.fail(tr!(
                "cannot-keep-the-palettes-settings",
                error = crate::why(&error)
            ));
        }
        self.last_canvas = Some(made);
    }

    /// Writes the auto actions, the item bank and the workspaces.
    pub(crate) fn save_extras(&mut self, cx: &mut AppletContext<'_>) {
        let folder = crate::colorsets::folder(cx);
        let bank: String = self
            .item_bank
            .iter()
            .map(|item| item.to_line() + "\n")
            .collect();
        let spaces = workspaces_text(&self.workspaces);
        let spaces_file = crate::layout_style::file_for(self.layout_style, WORKSPACES_FILE);
        let written = write(folder.as_deref(), AUTO_FILE, &self.auto.to_text())
            .and_then(|()| self.save_command_bar(folder.as_deref()))
            .and_then(|()| write(folder.as_deref(), "item_bank.txt", &bank))
            .and_then(|()| {
                let presets: String = self
                    .canvas_presets
                    .iter()
                    .map(crate::dialogs::CanvasPreset::to_line)
                    .collect();
                write(folder.as_deref(), "canvas_presets.txt", &presets)
            })
            .and_then(|()| write(folder.as_deref(), &spaces_file, &spaces));
        if let Err(error) = written {
            cx.fail(tr!(
                "cannot-keep-the-palettes-settings",
                error = crate::why(&error)
            ));
        }
        self.refresh_workspace_menu();
    }

    /// Shows the presets and the registered workspaces in Window,
    /// Workspace, and the one in use in Reload.
    pub(crate) fn refresh_workspace_menu(&mut self) {
        let names: Vec<String> = self
            .workspaces
            .iter()
            .map(|space| space.name.clone())
            .collect();
        crate::menus::set_workspaces_in_use(
            &mut self.menus,
            &names,
            self.current_workspace.as_deref(),
        );
        self.bound.invalidate();
    }

    /// The current palette layout as a workspace named `name`: the dock's
    /// lines, the palette switches, the menu bar, the layout style, how
    /// the strip opens its palettes, and the command bar's items. While
    /// Hide All Palettes hides them, the palettes as they were.
    pub(crate) fn workspace_now(&self, name: &str) -> Workspace {
        let (panels, dock) = self
            .hidden_all
            .as_ref()
            .map_or((&self.panels, &self.dock), |(panels, dock)| (panels, dock));
        let mut lines = dock.to_lines();
        lines.push(panels_line(panels));
        lines.push(format!("{MENUS_WORD} {}", u8::from(!self.menus_hidden)));
        lines.push(format!("{STYLE_WORD} {}", self.layout_style));
        if self.strip_as_tab {
            lines.push(format!("{STRIP_WORD} tab"));
        }
        lines.extend(self.bar_workspace_lines());
        Workspace {
            name: name.to_owned(),
            lines,
        }
    }

    /// Use Current Workspace as Default: the palettes as they are now are
    /// where Reset to Default goes back to, kept in the data folder.
    pub(crate) fn set_default_workspace(&mut self, cx: &mut AppletContext<'_>) {
        let current = self.workspace_now(&tr!("workspace"));
        let target = crate::layout_style::file_for(self.layout_style, DEFAULT_FILE);
        let written = write(
            crate::colorsets::folder(cx).as_deref(),
            &target,
            &workspaces_text(std::slice::from_ref(&current)),
        );
        // This run uses the new default whether or not the file was saved.
        self.default_workspace.replace(current);
        if let Err(problem) = written {
            let why = crate::why(&problem);
            cx.fail(tr!("cannot-keep-the-palettes-settings", error = why));
        } else {
            cx.notify(tr!("default-workspace-saved"));
        }
    }

    /// Lays the palettes out as workspace `index` says; it becomes the one
    /// checked in Window, Workspace.
    pub(crate) fn use_workspace(&mut self, index: usize) {
        if let Some(space) = self.workspaces.get(index).cloned() {
            self.apply_layout(&space.lines);
            self.workspace_trail.preset = None;
            self.current_workspace = Some(space.name);
            self.refresh_workspace_menu();
        }
    }

    /// Picks workspace `index`, as Window, Workspace does: its palettes
    /// ([`Self::use_workspace`]) with the keyboard shortcuts and the unit
    /// it keeps.
    pub(crate) fn pick_workspace(&mut self, index: usize, cx: &mut AppletContext<'_>) {
        if let Some(lines) = self.workspaces.get(index).map(|space| space.lines.clone()) {
            self.reveal_desktop_layout();
            self.remember_workspace(Some((index, cx.rice())));
            self.use_workspace(index);
            self.apply_workspace_settings(&lines, cx);
        }
    }

    /// Reload: the workspace in use as it was registered.
    pub(crate) fn reload_workspace(&mut self, cx: &mut AppletContext<'_>) {
        if let Some(index) = self
            .current_workspace
            .as_ref()
            .and_then(|name| self.workspaces.iter().position(|space| space.name == *name))
        {
            self.pick_workspace(index, cx);
        }
    }

    /// What a registered workspace keeps besides the palettes and the bars,
    /// as Clip Studio Paint's Register Workspace says it does: the keyboard
    /// shortcuts (`keys` alone, then `keys <command> <chords>` for each
    /// shortcut set otherwise than Sue Paint's own, and `keys custom
    /// <keys>` for the keys given to commands that ship without one) and
    /// the unit lengths are shown in (`unit mm`).
    pub(crate) fn workspace_settings_lines(&self, rice: &sue_rice::RiceSchema) -> Vec<String> {
        let section = crate::studio::KEYS_SECTION;
        let mut lines = vec![KEYS_WORD.to_owned()];
        for shortcut in crate::studio::shortcut_table() {
            let setting = sue_wm::shortcuts::setting(section, shortcut.command);
            if let Some(now) = rice.get_keybind(&setting)
                && now != shortcut.chords
            {
                lines.push(format!(
                    "{KEYS_WORD} {} {}",
                    shortcut.command,
                    chords_word(&now)
                ));
            }
        }
        let sparse = sue_wm::shortcuts::SparseKeys::read(rice, section);
        if !sparse.is_empty() {
            lines.push(format!("{KEYS_WORD} {SPARSE_WORD} {sparse}"));
        }
        lines.push(format!("{UNIT_WORD} {}", self.extras.info.unit.word()));
        lines
    }

    /// The order and the groups of the tools and sub tools, for a workspace
    /// registered with them: `tools` alone, then `tools <line>` for each
    /// line of a tool layout after its first. Only names and places, never
    /// a sub tool's settings.
    pub(crate) fn workspace_tool_lines(&self) -> Vec<String> {
        let layout = self.toolbox.layout().to_text();
        let mut lines = vec![TOOLS_WORD.to_owned()];
        lines.extend(
            layout
                .lines()
                .skip(1)
                .map(|line| format!("{TOOLS_WORD} {line}")),
        );
        lines
    }

    /// Orders the tools as a workspace's `lines` say
    /// ([`Self::workspace_tool_lines`]), if it keeps them. A sub tool made
    /// since goes to the end of its tool.
    fn apply_workspace_tools(&mut self, lines: &[String]) {
        if !keeps_tools(lines) {
            return;
        }
        let mut text = vec![crate::tools::layout::HEADER];
        let prefix = format!("{TOOLS_WORD} ");
        text.extend(lines.iter().filter_map(|line| line.strip_prefix(&prefix)));
        let (layout, _) = crate::tools::layout::ToolLayout::parse(&text.join("\n"));
        self.toolbox.rearrange(&layout);
    }

    /// Sets the keyboard shortcuts and the unit a workspace's `lines` keep
    /// ([`Self::workspace_settings_lines`]), each a setting change Sue's
    /// history can take back, and orders the tools if they are among them.
    /// A workspace kept without them (registered before they were) leaves
    /// all as they are.
    pub(crate) fn apply_workspace_settings(
        &mut self,
        lines: &[String],
        cx: &mut AppletContext<'_>,
    ) {
        if lines.iter().any(|line| line == KEYS_WORD) {
            let section = crate::studio::KEYS_SECTION;
            let mut kept: Vec<(&str, &str)> = Vec::new();
            for line in lines {
                if let Some(rest) = line.strip_prefix(&format!("{KEYS_WORD} "))
                    && let Some((command, chords)) = rest.split_once(' ')
                {
                    kept.push((command, chords));
                }
            }
            let mut edits = Vec::new();
            for shortcut in crate::studio::shortcut_table() {
                let setting = sue_wm::shortcuts::setting(section, shortcut.command);
                let Some(now) = cx.rice().get_keybind(&setting) else {
                    continue;
                };
                let wanted = kept
                    .iter()
                    .find(|(command, _)| *command == shortcut.command)
                    .and_then(|(_, chords)| read_chords(chords))
                    .unwrap_or_else(|| shortcut.chords.clone());
                if now != wanted {
                    edits.push((setting, sue_rice::RiceValue::Keybind(wanted)));
                }
            }
            let sparse_setting = sue_wm::shortcuts::sparse_setting(section);
            let wanted = kept
                .iter()
                .find(|(command, _)| *command == SPARSE_WORD)
                .map_or("", |(_, keys)| *keys);
            if cx
                .rice()
                .get_str(&sparse_setting)
                .is_some_and(|now| now != wanted)
            {
                edits.push((sparse_setting, sue_rice::RiceValue::Text(wanted.to_owned())));
            }
            for (setting, value) in edits {
                if let Err(error) = cx.edit_rice(sue_rice::SetRiceValue::new(setting, value)) {
                    cx.fail(tr!(
                        "cannot-keep-the-palettes-settings",
                        error = crate::why(&error)
                    ));
                    break;
                }
            }
        }
        let unit = lines
            .iter()
            .filter_map(|line| line.strip_prefix(&format!("{UNIT_WORD} ")))
            .find_map(|word| crate::panels::Unit::from_word(word.trim()));
        if let Some(unit) = unit
            && unit != self.extras.info.unit
        {
            self.set_info(cx, |info| info.unit = unit);
        }
        self.apply_workspace_tools(lines);
    }

    /// The snapshot tour's routes into these palettes:
    /// `extras/show/<palette key>` shows a palette where the layout has
    /// it.
    pub(crate) fn extras_navigate(&mut self, target: &str) -> bool {
        use sue_wm::dock::DockPanel;
        match target.strip_prefix("extras/show/") {
            Some(key) => match crate::dock::Palette::named(key) {
                Some(palette) => {
                    self.show_palette(palette);
                    true
                }
                None => false,
            },
            None => false,
        }
    }

    /// Lays the palettes out as [`Self::workspace_now`]'s `lines` say (or
    /// such lines in another language); palettes the lines lack go where
    /// the layout style in use has them.
    pub(crate) fn apply_layout(&mut self, lines: &[String]) {
        self.dock_trail = crate::dock::Trail::default();
        self.hidden_all = None;
        if let Some(dock) = Self::read_layout(lines, &self.style_layout()) {
            self.dock = dock;
        }
        let mut bar = crate::bar_items::WorkspaceBar::default();
        self.strip_as_tab = false;
        for line in lines {
            if let Some(panels) = panels_from(line) {
                self.panels = panels;
            } else if let Some(shown) = menus_from(line) {
                self.menus_hidden = !shown;
            } else if let Some(how) = line.strip_prefix(&format!("{STRIP_WORD} ")) {
                self.strip_as_tab = how == "tab";
            } else {
                bar.read(line);
            }
        }
        bar.apply(self);
        // The saved active tabs outrank a newly visible palette.
        self.panels_seen = self.panels;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::Tool;

    #[test]
    fn auto_actions_items_and_panels_round_trip_as_text() {
        let sets = AutoActions::builtin();
        assert_eq!(AutoActions::parse(&AutoActions::write(&sets)), sets);
        // Auto Actions keep what the registry flags as recordable.
        let flags = |name| crate::commands::registry().flags(name);
        assert!(flags("canvas.flip_h").has(sue_wm::Flags::RECORDABLE));
        assert!(!flags("file.open").has(sue_wm::Flags::RECORDABLE));
        assert!(!flags("auto.play").has(sue_wm::Flags::RECORDABLE));
        let item = Item::of(&Tool::Pen.sub_tools()[0]);
        assert_eq!(
            Item::from_line(&item.to_line()).map(|back| back.name),
            Some(item.name.clone())
        );
        let panels = Panels {
            timeline: false,
            tool: false,
            ..Panels::default()
        };
        assert_eq!(panels_from(&panels_line(&panels)), Some(panels));
    }

    #[test]
    fn workspace_lines_are_the_same_in_every_language() {
        let mut paint = SuePaint::default();
        paint.panels.navigator = false;
        paint.menus_hidden = true;
        paint
            .bar
            .items
            .push(crate::bar_items::Slot::command("layer.new"));
        let english = {
            let _english = sue_lang::scope(sue_lang::ENGLISH);
            paint.workspace_now("Inking").lines
        };
        for language in ["de", "fr", "ar", "ja"] {
            let _scope = sue_lang::scope(language);
            let lines = paint.workspace_now("Inking").lines;
            assert_eq!(lines, english, "{language}");
            // Read back in that language: the same palettes and bar.
            let mut back = SuePaint::default();
            back.apply_layout(&lines);
            assert_eq!(back.panels, paint.panels, "{language}");
            assert!(back.menus_hidden, "{language}");
            assert_eq!(back.bar, paint.bar, "{language}");
            assert_eq!(back.workspace_now("Inking").lines, lines, "{language}");
        }
        assert!(english.contains(&"panels 1111111011".to_owned()));
        assert!(english.contains(&"menus 0".to_owned()));
        assert!(english.contains(&"style classic".to_owned()));
        assert!(english.contains(&"bar command layer.new".to_owned()));
    }

    #[test]
    fn an_emptied_workspace_stays_empty() {
        let mut paint = SuePaint::default();
        for &palette in <crate::dock::Palette as sue_wm::dock::DockPanel>::all() {
            paint.close_palette(palette);
        }
        let lines = paint.workspace_now("Empty").lines;
        let mut back = SuePaint::default();
        back.apply_layout(&lines);
        for &palette in <crate::dock::Palette as sue_wm::dock::DockPanel>::all() {
            assert!(!back.palette_showing(palette), "{palette:?} came back");
        }
        assert_eq!(back.workspace_now("Empty").lines, lines);
    }
}
