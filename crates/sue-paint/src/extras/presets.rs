//! Workspace choices and the way back to an unsaved arrangement.

use std::collections::VecDeque;

use sue_wm::AppletContext;
use sue_wm::dock::{Holder, Row, Side, Target};

use super::Workspace;
use crate::dock::{Dock, Palette, TIMELINE_HEIGHT};
use crate::studio::{Panels, SuePaint};

/// One source for the Workspace menu, Manage Workspaces, shortcut
/// settings and the command palette. The command name is saved data.
pub(crate) struct Preset {
    pub command: &'static str,
    pub label: &'static str,
    pub command_label: &'static str,
    pub detail: &'static str,
    pub icon: Palette,
    arrange: fn(&mut Dock),
}

impl Preset {
    pub(crate) fn title(&self) -> String {
        sue_lang::text("paint", self.label)
    }
}

pub(crate) const PRESETS: [Preset; 5] = [
    Preset {
        command: "window.workspace.preset.illustration",
        label: "workspace-illustration",
        command_label: "workspace-switch-illustration",
        detail: "workspace-detail-illustration",
        icon: Palette::Color,
        arrange: |_| {},
    },
    Preset {
        command: "window.workspace.preset.comics",
        label: "workspace-comics",
        command_label: "workspace-switch-comics",
        detail: "workspace-detail-comics",
        icon: Palette::Material,
        arrange: comics,
    },
    Preset {
        command: "window.workspace.preset.animation",
        label: "workspace-animation",
        command_label: "workspace-switch-animation",
        detail: "workspace-detail-animation",
        icon: Palette::Timeline,
        arrange: animation,
    },
    Preset {
        command: "window.workspace.preset.lettering",
        label: "workspace-lettering",
        command_label: "workspace-switch-lettering",
        detail: "workspace-detail-lettering",
        icon: Palette::ToolProperty,
        arrange: lettering,
    },
    Preset {
        command: "window.workspace.preset.concept_art",
        label: "workspace-concept-art",
        command_label: "workspace-switch-concept-art",
        detail: "workspace-detail-concept-art",
        icon: Palette::SubView,
        arrange: concept_art,
    },
];

/// Set a palette's share of its column without assuming a particular
/// column number in this style.
fn share(dock: &mut Dock, palette: Palette, weight: f32) {
    if let Some((Holder::Column(side, column), group)) = dock.find(palette) {
        let columns = match side {
            Side::Left => &mut dock.left,
            Side::Right => &mut dock.right,
        };
        columns[column].groups[group].weight = weight;
    }
}

/// Put materials above the layer list with the navigator one tab away.
fn comics(dock: &mut Dock) {
    dock.put(
        Palette::Material,
        Target::Join {
            anchor: Palette::Navigator,
            before: true,
        },
    );
    dock.put(
        Palette::LayerProperty,
        Target::Join {
            anchor: Palette::Layer,
            before: false,
        },
    );
    dock.choose(Palette::Layer);
    share(dock, Palette::Material, 0.46);
    share(dock, Palette::Layer, 0.54);
}

fn animation(dock: &mut Dock) {
    dock.row_folded[Row::Bottom.index()] = false;
    dock.row_hidden[Row::Bottom.index()] = false;
    dock.bottom_height = dock.bottom_height.max(TIMELINE_HEIGHT);
    dock.put(
        Palette::Cels,
        Target::Join {
            anchor: Palette::Layer,
            before: false,
        },
    );
    dock.choose(Palette::Layer);
}

/// Leave room for the Text tool's long property list without switching
/// tools or ending a selection on the page.
fn lettering(dock: &mut Dock) {
    dock.iconize(Palette::BrushGrid);
    dock.put(
        Palette::SubTool,
        Target::Join {
            anchor: Palette::ToolProperty,
            before: false,
        },
    );
    dock.choose(Palette::ToolProperty);
    dock.choose(Palette::ColorSet);
    share(dock, Palette::ToolProperty, 0.68);
    share(dock, Palette::ColorSet, 0.32);
}

/// A tall reference beside the canvas and a larger color wheel.
fn concept_art(dock: &mut Dock) {
    dock.iconize(Palette::BrushGrid);
    dock.put(
        Palette::LayerProperty,
        Target::Join {
            anchor: Palette::Layer,
            before: false,
        },
    );
    dock.choose(Palette::Layer);
    dock.choose(Palette::SubView);
    share(dock, Palette::SubView, 0.54);
    share(dock, Palette::Layer, 0.46);
    share(dock, Palette::Color, 0.40);
}

/// The last switches in this layout style. These are workspace lines,
/// never a copy of any picture, and never added to the registered list.
#[derive(Default)]
pub(crate) struct WorkspaceTrail {
    pub(crate) preset: Option<&'static str>,
    back: VecDeque<(Workspace, Option<&'static str>)>,
}

impl WorkspaceTrail {
    pub(crate) fn can_return(&self) -> bool {
        !self.back.is_empty()
    }
}

impl SuePaint {
    /// Only a registered workspace can replace shortcuts, units and the
    /// order of the tools. Remember those as well when about to pick a
    /// registered one.
    pub(crate) fn remember_workspace(
        &mut self,
        registered: Option<(usize, &sue_rice::RiceSchema)>,
    ) {
        let mut space = self.workspace_now(self.current_workspace.as_deref().unwrap_or_default());
        if let Some((index, rice)) = registered {
            space.lines.extend(self.workspace_settings_lines(rice));
            let next = self.workspaces.get(index);
            if next.is_some_and(|next| super::keeps_tools(&next.lines)) {
                space.lines.extend(self.workspace_tool_lines());
            }
            // Reload on an unchanged workspace should not consume Back.
            if self.workspaces.get(index) == Some(&space) {
                return;
            }
        }
        let entry = (space, self.workspace_trail.preset);
        let back = &mut self.workspace_trail.back;
        if back.back() != Some(&entry) {
            if back.len() >= 32 {
                back.pop_front();
            }
            back.push_back(entry);
        }
    }

    pub(crate) fn previous_workspace(&mut self, cx: &mut AppletContext<'_>) {
        let Some((space, preset)) = self.workspace_trail.back.pop_back() else {
            return;
        };
        self.reveal_desktop_layout();
        self.apply_layout(&space.lines);
        self.apply_workspace_settings(&space.lines, cx);
        self.workspace_trail.preset = preset;
        self.current_workspace = self
            .workspaces
            .iter()
            .find(|known| !space.name.is_empty() && known.name == space.name)
            .map(|known| known.name.clone());
        self.refresh_workspace_menu();
    }

    pub(crate) fn use_preset(&mut self, command: &str) {
        let Some(preset) = PRESETS.iter().find(|preset| preset.command == command) else {
            return;
        };
        self.reveal_desktop_layout();
        let mut dock = self.style_layout();
        (preset.arrange)(&mut dock);
        dock.locked = self
            .hidden_all
            .as_ref()
            .map_or(self.dock.locked, |(_, saved)| saved.locked);
        let panels = Panels::default();
        if self.workspace_trail.preset != Some(preset.command)
            || self.dock.to_lines() != dock.to_lines()
            || self.panels != panels
            || self.menus_hidden
        {
            self.remember_workspace(None);
        }
        self.dock_trail = crate::dock::Trail::default();
        self.hidden_all = None;
        self.dock = dock;
        self.panels = panels;
        self.panels_seen = panels;
        self.menus_hidden = false;
        self.current_workspace = None;
        self.workspace_trail.preset = Some(preset.command);
        self.refresh_workspace_menu();
    }
}
