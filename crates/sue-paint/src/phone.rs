//! The sheets Sue Paint's touch layouts (Simple Mode and Studio Mode)
//! bring up from the bottom of the screen, one at a time: the tools, the
//! sub tools, the layers, the color, the timeline, the reference pictures,
//! the navigator, the materials and the menus. They are the same palettes
//! the desktop layout docks; only where they sit changes. Each is Sue's
//! own sheet (`sue_wm::ui::Sheet`): drag it down, tap beside it or press
//! Escape to send it away.

mod pages;
mod palettes;
mod search;

use egui::{Ui, Vec2};
use sue_wm::icons::Icon;
use sue_wm::ui::{self, Density};
use sue_wm::{AppletContext, Theme};

use crate::studio::SuePaint;
use crate::studio_mode::tool_glyph;
use crate::tools::Tool;

/// A tile of the Tools or Pens sheet: its icon, name, whether it can be
/// used and is lit, and the tool palette entry (or tool) it picks.
type SheetTile = (Icon, String, bool, bool, Result<usize, Tool>);

/// What a sheet shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Sheet {
    /// The complete palette list, including user-closed palettes.
    Palettes,
    /// An actual dock palette shown in the compact workspace.
    Desktop(crate::dock::Palette),
    /// Studio Mode's Menu: home, Simple Mode, Settings, then the menus.
    Menu,
    /// Every tool, as a grid.
    Tools,
    /// Sub tools and their properties.
    ToolSettings,
    /// Layers.
    Layers,
    /// The color wheel and the color set.
    Color,
    /// The animation timeline.
    Timeline,
    /// The navigator.
    Navigator,
    /// The current layer's settings.
    LayerProperty,
    /// The materials.
    Materials,
    /// The reference pictures (Sub View).
    Reference,
    /// Simple Mode's "..." menu.
    More,
    /// Simple Mode's pens and brushes.
    Pens,
}

impl Sheet {
    fn adjustable(self) -> bool {
        matches!(
            self,
            Self::Layers
                | Self::Desktop(_)
                | Self::Color
                | Self::ToolSettings
                | Self::Navigator
                | Self::Reference
                | Self::LayerProperty
        )
    }
    fn state(self) -> egui::Id {
        egui::Id::unique(("paint-touch-panel", self))
    }
    fn side(screen: egui::Rect) -> bool {
        screen.width() >= 550. && screen.width() > screen.height() * 1.12
    }

    /// The sheet's title.
    fn title(self) -> String {
        match self {
            Self::Palettes => tr!("studio-all-palettes"),
            Self::Desktop(p) => p.title(),
            Self::Menu => tr!("menus-2"),
            Self::Tools => tr!("keys-group-tools"),
            Self::ToolSettings => tr!("tool-settings"),
            Self::Layers => tr!("layers-3"),
            Self::Color => tr!("color-2"),
            Self::Timeline => tr!("timeline"),
            Self::Navigator => tr!("navigator"),
            Self::LayerProperty => tr!("studio-layer-property"),
            Self::Materials => tr!("start-manage-materials"),
            Self::Reference => tr!("simple-reference"),
            Self::More => tr!("simple-more"),
            Self::Pens => tr!("simple-pens"),
        }
    }

    /// Use the safe screen height. The space still left for the canvas
    /// between two rows of commands is tiny in phone landscape. The
    /// sheet caps the request to what actually fits below its own title.
    fn share(self, height: f32) -> Option<f32> {
        match self {
            Self::Palettes | Self::Menu | Self::More | Self::Tools | Self::Pens => None,
            Self::Reference | Self::Navigator => Some((height * 0.64).clamp(240.0, 500.0)),
            _ => Some((height * 0.76).clamp(270.0, 660.0)),
        }
    }
}

impl SuePaint {
    pub(crate) fn simple_sheet(&self, cx: &AppletContext<'_>) -> bool {
        self.bare
            && cx.view.form_factor != sue_platform::FormFactor::Desktop
            && !crate::simple::studio_mode(cx)
    }

    /// The open sheet owns input. Do not show a piece of a disabled
    /// toolbar behind a side panel or on the edges of an expanded one.
    pub(crate) fn side_palette_open(&self, ui: &Ui) -> bool {
        self.sheet.is_some_and(Sheet::adjustable) && Sheet::side(ui.ctx().content_rect())
    }

    /// Fitted pictures stay visible when a palette opens. Manual zoom
    /// still applies to the visible region and closing restores the room.
    pub(crate) fn beside_palette(&self, ui: &Ui, mut canvas: egui::Rect) -> egui::Rect {
        let Some(sheet) = self.sheet.filter(|s| s.adjustable()) else {
            return canvas;
        };
        let screen = ui.ctx().content_rect();
        if let Some((was, panel)) =
            ui.data(|d| d.get_temp::<(egui::Rect, egui::Rect)>(sheet.state().with("room")))
            && was == screen
        {
            if Self::palette_beside(screen, panel) {
                canvas.max.x = (panel.left() - 2.)
                    .min(canvas.right())
                    .max(canvas.left() + 1.);
            } else if panel.top() - canvas.top() >= 92. {
                canvas.max.y = (panel.top() - 2.).min(canvas.bottom());
            }
        }
        canvas
    }

    fn palette_beside(screen: egui::Rect, panel: egui::Rect) -> bool {
        Sheet::side(screen)
            && panel.left() > screen.left() + 120.
            && (screen.right() - panel.right()).abs() <= 2.
    }

    pub(crate) fn toggle_sheet(&mut self, sheet: Sheet) {
        self.sheet = if self.sheet == Some(sheet) {
            None
        } else {
            Some(sheet)
        };
    }

    /// The parent dock may be visible under the sheet. Keep its tab
    /// selection, density and drag handlers independent of the overlay.
    pub(crate) fn on_touch_sheet(&self, ui: &Ui) -> bool {
        self.sheet.is_some()
            && ui.layer_id().order == egui::Order::Foreground
            && Density::of(ui) == Density::Touch
    }

    /// The currently open sheet. A command one of its rows runs goes
    /// to `run` after the modal has closed.
    pub(crate) fn phone_sheet(
        &mut self,
        ui: &mut Ui,
        _area: egui::Rect,
        sheet: Sheet,
        cx: &mut AppletContext<'_>,
        theme: &Theme,
        run: &mut Option<String>,
    ) {
        let screen = ui.ctx().content_rect();
        let expanded = ui
            .data(|d| d.get_temp::<bool>(sheet.state()))
            .unwrap_or(false);
        let side = Sheet::side(screen);
        let compact = sheet.adjustable() && !expanded;
        let simple = self.simple_sheet(cx);
        let width = if side && compact {
            (screen.width() * 0.45).clamp(322., 452.)
        } else {
            752.
        };
        let height = if compact && side {
            Some(screen.height())
        } else if compact && simple && sheet == Sheet::Layers {
            // Keep three complete rows on a short phone, five on a tall
            // one. The host still caps this to the available safe area.
            Some((screen.height() * 0.54 - 68.).clamp(330., 520.))
        } else if compact {
            let fraction = if sheet == Sheet::Layers { 0.49 } else { 0.59 };
            Some((screen.height() * fraction - 60.).clamp(225., 520.))
        } else if sheet.adjustable() {
            Some(screen.height())
        } else {
            sheet.share(screen.height())
        };
        let title = self.page_title(ui.ctx(), sheet);
        let mut host = ui::Sheet::new(("sue-paint-sheet", sheet), &title, theme)
            .touch_header()
            .max_width(width);
        if simple {
            host = host.large_touch_header();
        }
        if sheet.adjustable() {
            host = host.expandable(expanded, side);
        }
        if let Some(height) = height {
            host = host.palette_height(height);
        }
        let shown = host.show(ui.ctx(), |ui| {
            Density::Touch.scope(ui, |ui| {
                if height.is_some() {
                    let body = ui.available_rect_before_wrap();
                    if body.is_positive() {
                        self.sheet_palette(ui, body, sheet, cx, theme);
                    }
                } else {
                    self.sheet_list(ui, sheet, cx, theme, run);
                }
            });
        });
        if shown.toggle_expansion {
            ui.data_mut(|d| d.insert_temp(sheet.state(), !expanded));
            ui.ctx().request_repaint();
        }
        if compact {
            // Use the actual rendered sheet edge instead of predicting
            // theme margins. Do not reframe the canvas during a drag.
            let key = sheet.state().with("room");
            if !ui.input(|i| i.pointer.any_down())
                && ui.data(|d| d.get_temp::<(egui::Rect, egui::Rect)>(key))
                    != Some((screen, shown.rect))
            {
                ui.data_mut(|d| d.insert_temp(key, (screen, shown.rect)));
                ui.ctx().request_repaint();
            }
        } else {
            ui.data_mut(|d| d.remove::<(egui::Rect, egui::Rect)>(sheet.state().with("room")));
        }
        // A modal palette covers the entire canvas, including the clear
        // part above the sheet. Let the active pose drag reach the canvas.
        if shown.dismissed || Self::dropping_pose(ui.ctx()) {
            self.sheet = None;
        }
        // A row that ran a command, or a tile that picked a tool, closes
        // the sheet it was on.
        if run.is_some() && matches!(sheet, Sheet::Menu | Sheet::More) {
            self.sheet = None;
        }
        if self.sheet != Some(sheet) {
            if sheet == Sheet::ToolSettings && self.tool_tab == 3 {
                self.tool_tab = 1;
            }
            ui.data_mut(|d| {
                d.remove::<bool>(sheet.state());
                d.remove::<(egui::Rect, egui::Rect)>(sheet.state().with("room"));
            });
            search::clear(ui.ctx(), sheet);
            pages::reset(ui.ctx(), sheet);
        }
    }

    /// A palette on its sheet, in `body`.
    fn sheet_palette(
        &mut self,
        ui: &mut Ui,
        body: egui::Rect,
        sheet: Sheet,
        cx: &mut AppletContext<'_>,
        theme: &Theme,
    ) {
        match sheet {
            Sheet::Layers | Sheet::Color | Sheet::ToolSettings => {
                self.touch_pages(ui, body, sheet, cx, theme)
            }
            Sheet::Timeline => self.timeline_panel(ui, body, cx, theme),
            Sheet::Reference => self.sub_view(ui, body, cx, theme),
            Sheet::Navigator => self.navigator(ui, body, cx, theme),
            Sheet::Materials => self.material_panel(ui, body, cx, theme),
            Sheet::LayerProperty => {
                let info = self.layer_info(&cx.world.arena);
                self.layer_property(ui, info.as_ref(), cx, theme);
            }
            Sheet::Desktop(p) => self.mobile_desktop_palette(ui, body, p, cx, theme),
            Sheet::Palettes | Sheet::Menu | Sheet::More | Sheet::Tools | Sheet::Pens => {}
        }
    }

    /// A sheet that is a list or a grid.
    fn sheet_list(
        &mut self,
        ui: &mut Ui,
        sheet: Sheet,
        cx: &mut AppletContext<'_>,
        theme: &Theme,
        run: &mut Option<String>,
    ) {
        match sheet {
            Sheet::Palettes => self.palette_browser(ui, theme),
            Sheet::Menu => {
                let query = search::query(ui, theme, sheet);
                if query.is_empty() {
                    self.studio_menu(ui, cx, theme, run);
                } else {
                    self.filtered_menu(ui, cx, theme, &query, run);
                }
            }
            Sheet::More => {
                if let Some(command) = self.simple_more(ui, cx, theme) {
                    *run = Some(command);
                }
            }
            Sheet::Tools | Sheet::Pens => self.tool_tiles(ui, sheet, theme),
            _ => {}
        }
    }

    /// The Tools sheet (the tool palette itself, Liquify and any sub tool
    /// made into a tool among them) or the Pens sheet, as tiles.
    fn tool_tiles(&mut self, ui: &mut Ui, sheet: Sheet, theme: &Theme) {
        let current = self.toolbox.current_slot();
        let kind = self.toolbox.current_entry().kind;
        let tiles: Vec<SheetTile> = if sheet == Sheet::Pens {
            crate::simple::PENS
                .iter()
                .map(|tool| {
                    let lit = *tool == kind;
                    (
                        tool_glyph(*tool),
                        tool.label(),
                        tool.available(),
                        lit,
                        Err(*tool),
                    )
                })
                .collect()
        } else {
            self.toolbox
                .slots()
                .iter()
                .enumerate()
                .map(|(at, slot)| {
                    let icon = if crate::panels::slot_is_liquify(slot) {
                        Icon::ToolLiquify
                    } else {
                        tool_glyph(slot.kind)
                    };
                    let name = crate::localize(&slot.name);
                    (icon, name, slot.kind.available(), at == current, Ok(at))
                })
                .collect()
        };
        let query = if sheet == Sheet::Tools {
            search::query(ui, theme, sheet)
        } else {
            String::new()
        };
        let tiles: Vec<_> = tiles
            .into_iter()
            .filter(|(_, name, ..)| search::matches(&query, name))
            .collect();
        if tiles.is_empty() {
            crate::dialogs::note(ui, &tr!("phone-no-tool"), theme);
            return;
        }
        let gap = theme.space(ui::Space::P8);
        let (columns, size) = tool_grid(ui.available_width(), gap, tiles.len());
        let mut picked = None;
        for (row, chunk) in tiles.chunks(columns).enumerate() {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for (offset, (icon, name, available, lit, picks)) in chunk.iter().enumerate() {
                    let index = row * columns + offset;
                    if ui::tile(("sue-paint-sheet-tool", index), name)
                        .icon(*icon)
                        .enabled(*available)
                        .selected(*lit)
                        .size(size)
                        .show(ui, theme)
                        .clicked()
                    {
                        picked = Some(*picks);
                    }
                }
            });
        }
        if sheet == Sheet::Pens
            && ui::button("phone-pens-settings", &tr!("tool-settings"))
                .icon(Icon::PaletteToolProperty)
                .full_width()
                .show(ui, theme)
                .clicked()
        {
            self.tool_tab = 1;
            self.sheet = Some(Sheet::ToolSettings);
        }
        if let Some(picks) = picked {
            self.remember_touch_brush();
            match picks {
                Ok(slot) => self.toolbox.pick_slot(slot),
                Err(tool) => self.toolbox.pick(tool),
            }
            self.sheet = None;
        }
    }

    /// Sue Paint's menus as a tree, each menu folded under its title.
    pub(crate) fn menu_list(
        &mut self,
        ui: &mut Ui,
        cx: &AppletContext<'_>,
        theme: &Theme,
        run: &mut Option<String>,
    ) {
        let facts = sue_wm::Facts::of(cx);
        let menus = self.menus.clone();
        for menu in &menus {
            let open = folded_row(ui, &menu.title, 0, theme);
            if open {
                menu_items(
                    ui,
                    &menu.items,
                    1,
                    &|command| self.state(command, &facts),
                    theme,
                    run,
                );
            }
        }
    }
}

/// Fit three tools even on a 320-point phone while using all the
/// horizontal space. The last partial row keeps the others' tile size.
fn tool_grid(width: f32, gap: f32, count: usize) -> (usize, Vec2) {
    let columns = (((width + gap) / (86.0 + gap)).floor() as usize).clamp(1, count.clamp(1, 8));
    let width = ((width - gap * (columns - 1) as f32) / columns as f32)
        .floor()
        .clamp(1.0, 132.0);
    (
        columns,
        Vec2::new(width, if width < 100.0 { 72.0 } else { 80.0 }),
    )
}

/// A row that folds what is under it: `title` at `depth`, open or shut
/// as it was left. Returns whether it is open.
fn folded_row(ui: &mut Ui, title: &str, depth: usize, theme: &Theme) -> bool {
    let id = ui.scope_id().with(("sue-paint-touch-fold", title, depth));
    let open = ui.data(|data| data.get_temp::<bool>(id)).unwrap_or(false);
    let row = ui::tree_row(("sue-paint-touch-fold", title, depth), title)
        .depth(depth)
        .expanded(open)
        .show(ui, theme);
    if row.toggled || row.response.clicked() {
        ui.data_mut(|data| data.insert_temp(id, !open));
    }
    open
}

/// `items` as rows at `depth`, submenus folded.
fn menu_items(
    ui: &mut Ui,
    items: &[sue_wm::MenuItem],
    depth: usize,
    state: &dyn Fn(&str) -> sue_wm::ItemState,
    theme: &Theme,
    run: &mut Option<String>,
) {
    for item in items {
        match item {
            sue_wm::MenuItem::Action {
                label,
                command,
                shortcut,
                ..
            } => {
                let now = state(command);
                let mut row = ui::tree_row(("sue-paint-touch-item", command), label)
                    .depth(depth)
                    .enabled(now.enabled)
                    .row(|row| row.note(shortcut));
                if now.checked == Some(true) {
                    row = row.icon(Icon::Check);
                }
                if row.show(ui, theme).response.clicked() {
                    *run = Some(command.clone());
                }
            }
            sue_wm::MenuItem::Sub { label, items } => {
                if folded_row(ui, label, depth, theme) {
                    menu_items(ui, items, depth + 1, state, theme, run);
                }
            }
            sue_wm::MenuItem::Separator => {
                ui::divider(ui, theme);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mobile_sheet_tools_fill_the_row_and_keep_finger_sized_targets() {
        for width in [286.0, 302.0, 372.0, 622.0, 734.0] {
            let (count, size) = tool_grid(width, 8.0, 36);
            assert!(count >= 3);
            assert!(size.x >= 44.0 && size.y >= 44.0);
            let used = size.x * count as f32 + 8.0 * (count - 1) as f32;
            assert!(used <= width && used > width - count as f32 - 0.1);
        }
        assert_eq!(tool_grid(286.0, 8.0, 9).0, 3);
        assert!(Sheet::Menu.share(320.0).is_none());
        assert!(Sheet::Layers.share(320.0).unwrap() >= 240.0);
    }
}
