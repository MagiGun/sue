//! The Color Set palette, its settings menu, and Color History.
//!
//! A set is a grid of cells. A click on a color paints with it, a double
//! click opens Color Settings on it, a right click has Add, Replace,
//! Delete, Change Color Name and Edit Color; a click on an empty cell puts
//! the drawing color there. Dragging a swatch moves it in the set. The
//! wrench opens the set's menu: a new set (asked for its name), rename,
//! copy, delete, a standard set added again, Edit Color Sets, and the
//! swatch size.

mod project;

use std::path::Path;

use egui::{Id, Rect, Sense, StrokeKind, Ui, UiBuilder, pos2, vec2};
use sue_io::palettes::Kind;
use sue_wm::ui::{self, Density, MenuEvent, MenuRequest, Radius, Space, TextRole};
use sue_wm::{AppletContext, ShellRequest, Theme};
use sue_wm::{ItemState, MenuItem};

use crate::colorsets::{self, ClsError, Standard};
use crate::dialogs::ColorTarget;
use crate::dock::Palette;
use crate::panels::tearable;
use crate::studio::SuePaint;

/// Small swatches, in control heights.
const SMALL: f32 = 0.6;
/// Large swatches, in control heights.
const LARGE: f32 = 1.6;

/// What a frame of the palette asked for, done once it is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Act {
    /// Paint with the color of a cell, and pick it.
    Pick(usize),
    /// Put the drawing color into a cell.
    Put(usize),
    /// The color of a cell becomes the drawing color, in the set and in
    /// every layer of the picture.
    Everywhere(usize),
    /// Add the drawing color to the set.
    Add,
    /// Empty a cell.
    Delete(usize),
    /// Ask for a cell's name.
    Name(usize),
    /// Open Color Settings on a cell.
    Edit(usize),
    /// Move a cell to another place.
    Move(usize, usize),
    /// Open Color Settings on the main (`false`) or sub color.
    Settings(bool),
    /// Make the main (`false`) or sub color the drawing color.
    Choose(bool),
}

impl SuePaint {
    /// Follow a finder result through the usual click action. A stale
    /// result must never put paint into a cell that has since been cleared.
    pub(super) fn pick_found_color(
        &mut self,
        set: usize,
        cell: usize,
        expected: [u8; 3],
        cx: &mut AppletContext<'_>,
    ) -> bool {
        if self
            .color_sets
            .sets
            .get(set)
            .and_then(|set| set.cells.get(cell))
            .and_then(Option::as_ref)
            .is_none_or(|swatch| swatch.rgb != expected)
        {
            return false;
        }
        self.set_tab = 0;
        self.project_colors.showing = false;
        self.color_sets.current = set;
        self.color_set_act(Act::Pick(cell), cx);
        self.tool_palettes.reveal_color = Some((set, cell));
        true
    }

    pub(crate) fn color_set_panel(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        cx: &mut AppletContext<'_>,
        theme: &Theme,
    ) {
        // Color History tears off; Material is never a tab here at all.
        let own = (
            Palette::ColorSet.title(),
            Palette::ColorSet.symbol(),
            true,
            None,
        );
        let tabs = [own, tearable(Palette::ColorHistory)];
        let (body, tab) = self.torn_header(ui, rect, &tabs, self.set_tab.min(1), theme);
        self.set_tab = tab;
        self.color_set_body(ui, body, cx, theme);
    }

    /// The Color Set palette's tab showing (`set_tab`: 0 the set, 1 Color
    /// History), in `body`.
    pub(crate) fn color_set_body(
        &mut self,
        ui: &mut Ui,
        body: Rect,
        cx: &mut AppletContext<'_>,
        theme: &Theme,
    ) {
        let body = body.shrink(theme.space(Space::P8));
        let editing = self.set_tab != 1;
        if editing && self.project_colors.showing {
            self.project_colors_body(ui, body, cx, theme);
            return;
        }
        let density = Density::of(ui);
        let line = density.control_height();
        let gap = theme.space(Space::P4);
        let mut grid = body;
        if editing {
            self.color_sets.load(colorsets::folder(cx).as_deref());
            let top = Rect::from_min_size(body.min, vec2(body.width(), line));
            self.color_set_bar(ui, top, cx, theme);
            let bottom = Rect::from_min_max(pos2(body.left(), body.bottom() - line), body.max);
            grid = Rect::from_min_max(
                pos2(body.left(), top.bottom() + gap),
                pos2(body.right(), bottom.top() - gap),
            );
            let act = self.color_set_footer(ui, bottom, theme);
            if let Some(act) = act {
                self.color_set_act(act, cx);
            }
        }
        let act = self.color_set_grid(ui, grid, editing, theme);
        if let Some(act) = act {
            self.color_set_act(act, cx);
        }
    }

    /// The row over the set: which set, its menu, import and export.
    fn color_set_bar(&mut self, ui: &mut Ui, row: Rect, cx: &mut AppletContext<'_>, theme: &Theme) {
        let density = Density::of(ui);
        let button = density.icon_button().min(row.height());
        let gap = theme.space(Space::P2);
        let icons_at = |index: f32| {
            Rect::from_min_size(
                pos2(
                    row.right() - (3.0 - index) * (button + gap) + gap,
                    row.center().y - button / 2.0,
                ),
                vec2(button, button),
            )
        };
        let names: Vec<String> = self
            .color_sets
            .sets
            .iter()
            .map(|set| set.name.clone())
            .collect();
        let mut current = self.color_sets.current.min(names.len().saturating_sub(1));
        let project = icons_at(-1.0);
        let room = project.left() - row.left() > button * 2.0;
        let end = if room {
            project.left()
        } else {
            icons_at(0.0).left()
        };
        let pick = Rect::from_min_max(row.min, pos2(end - gap, row.bottom()));
        let mut inner = ui.new_child(UiBuilder::new().max_rect(pick));
        let response = ui::dropdown("sue-paint-color-set", &mut current, &names)
            .label(&tr!("color-set"))
            .width(pick.width())
            .show(&mut inner, theme);
        let response = ui::tooltip(response, &ui::Tip::new(&tr!("color-set")), theme);
        if response.changed() {
            self.color_sets.current = current;
            self.color_sets.selected = None;
        }
        if room
            && ui::icon_button(
                "sue-project-color-switch",
                sue_wm::icons::Icon::Link,
                &tr!("project-colors"),
            )
            .show_at(ui, project, theme)
            .clicked()
        {
            self.show_project_colors(&cx.world.arena, None);
            return;
        }
        let menu_button = ui::icon_button(
            "sue-paint-color-set-menu",
            sue_wm::icons::Icon::Wrench,
            &tr!("color-set-settings"),
        )
        .selected(self.set_menu)
        .show_at(ui, icons_at(0.0), theme);
        if menu_button.clicked() {
            self.set_menu = !self.set_menu;
            if self.set_menu {
                self.color_ui.set_menu.open();
            } else {
                self.color_ui.set_menu.close();
            }
        }
        let me = || sue_wm::AppletId::new(crate::studio::ID).expect("a valid id");
        if ui::icon_button(
            "sue-paint-color-set-import",
            sue_wm::icons::Icon::Import,
            &tr!("import-color-set-files"),
        )
        .show_at(ui, icons_at(1.0), theme)
        .clicked()
        {
            cx.request(ShellRequest::PickFile(
                sue_wm::FilePick::open(Some(me()), "colorset-import", &tr!("import-a-color-set"))
                    .extensions(colorsets::FILES),
            ));
        }
        if ui::icon_button(
            "sue-paint-color-set-export",
            sue_wm::icons::Icon::Export,
            &tr!("export-color-set-gimp-gpl"),
        )
        .show_at(ui, icons_at(2.0), theme)
        .clicked()
        {
            let name = names
                .get(current)
                .cloned()
                .unwrap_or_else(|| tr!("my-colors"));
            cx.request(ShellRequest::PickFile(
                sue_wm::FilePick::save(
                    Some(me()),
                    "colorset-export",
                    &tr!("export-the-color-set"),
                    &format!("{name}.gpl"),
                )
                .types(palette_types()),
            ));
        }
        if self.set_menu {
            self.color_set_menu(ui, menu_button.rect, cx, theme);
        }
    }

    /// The set's settings menu, under the wrench.
    fn color_set_menu(
        &mut self,
        ui: &mut Ui,
        button: Rect,
        cx: &mut AppletContext<'_>,
        theme: &Theme,
    ) {
        let standards = Standard::ALL
            .iter()
            .enumerate()
            .map(|(index, standard)| MenuItem::action(standard.name(), format!("standard.{index}")))
            .collect();
        let items = [
            MenuItem::action(tr!("new-color-set-ellipsis"), "new"),
            MenuItem::action(tr!("rename-color-set-ellipsis"), "rename"),
            MenuItem::action(tr!("duplicate-this-set"), "duplicate"),
            MenuItem::action(tr!("delete-this-set"), "delete").note(tr!("the-last-set-stays")),
            MenuItem::Separator,
            MenuItem::sub(tr!("add-standard-set"), standards),
            MenuItem::action(tr!("color-set-from-layer"), "pixel.set_from_layer"),
            MenuItem::action(tr!("color-set-from-picture"), "pixel.set_from_picture"),
            MenuItem::action(tr!("edit-color-sets-ellipsis"), "edit"),
            MenuItem::Separator,
            MenuItem::action(tr!("small-swatches"), "small"),
            MenuItem::action(tr!("medium-swatches"), "medium"),
            MenuItem::action(tr!("large-swatches"), "large"),
            MenuItem::Separator,
            MenuItem::action(tr!("project-colors"), "color.project.show"),
            MenuItem::action(tr!("project-color-copy"), "color.project.copy"),
            MenuItem::action(tr!("project-color-copy-set"), "color.project.copy_set"),
        ];
        let tile = self.color_sets.tile;
        let many = self.color_sets.sets.len() > 1;
        let selected = self
            .color_sets
            .picked()
            .and_then(|i| self.color_sets.cells().get(i))
            .is_some_and(Option::is_some);
        let state = |command: &str| match command {
            "delete" if !many => ItemState::off(),
            "color.project.copy" if !selected => ItemState::off(),
            "small" => ItemState::check(tile > 0.0 && tile < 1.0),
            "medium" => ItemState::check(tile <= 0.0),
            "large" => ItemState::check(tile > 1.0),
            _ => ItemState::on(),
        };
        let event = self.color_ui.set_menu.show(
            ui.ctx(),
            &MenuRequest {
                id: Id::unique("sue-paint-color-set-settings"),
                anchor: button.left_bottom(),
                owner: button,
                items: &items,
                state: &state,
                density: Density::of(ui),
            },
            theme,
        );
        let picked = match event {
            MenuEvent::Open | MenuEvent::Previous | MenuEvent::Next => return,
            MenuEvent::Closed => None,
            MenuEvent::Picked(command) => Some(command),
        };
        self.set_menu = false;
        let Some(command) = picked else {
            return;
        };
        if command.starts_with("color.project.") || command.starts_with("pixel.") {
            self.run(&command, cx);
            return;
        }
        let sets = &mut self.color_sets;
        let current = sets.current;
        // The swatch size is kept as a share of a control's height, so it
        // follows the interface's scale and density.
        match command.as_str() {
            "new" => self.open_set_name(None),
            "rename" => self.open_set_name(Some(current)),
            "edit" => self.open_edit_sets(),
            "duplicate" => {
                sets.duplicate(current);
            }
            "delete" => {
                self.ask_delete_set(cx, current, false);
                return;
            }
            "small" => sets.tile = SMALL,
            "medium" => sets.tile = 0.0,
            "large" => sets.tile = LARGE,
            other => {
                if let Some(standard) = other
                    .strip_prefix("standard.")
                    .and_then(|index| index.parse::<usize>().ok())
                    .and_then(|index| Standard::ALL.get(index))
                {
                    sets.add_standard(*standard);
                }
            }
        }
        self.save_color_sets(cx);
    }

    /// The side of a swatch in a grid `width` wide.
    fn swatch_side(&self, ui: &Ui, width: f32) -> f32 {
        let line = Density::of(ui).control_height();
        let tile = self.color_sets.tile;
        let side = if tile <= 0.0 {
            width / 8.0
        } else if tile <= LARGE {
            line * tile
        } else {
            // A size kept in points (Sue 0.0.75's swatch sizes).
            tile
        };
        let minimum = if self.on_touch_sheet(ui) {
            Density::Touch.control_height()
        } else {
            line * SMALL
        };
        side.max(minimum).floor()
    }

    /// The cells (or Color History's colors) in `area`, scrolled when they
    /// are more than it holds.
    fn color_set_grid(
        &mut self,
        ui: &mut Ui,
        area: Rect,
        editing: bool,
        theme: &Theme,
    ) -> Option<Act> {
        let cells: Vec<colorsets::Cell> = if editing {
            self.color_sets.cells().to_vec()
        } else {
            self.recent
                .colors()
                .iter()
                .map(|rgb| Some(colorsets::Swatch::of(*rgb)))
                .collect()
        };
        if cells.is_empty() {
            let mut inner = ui.new_child(UiBuilder::new().max_rect(area));
            let text = if editing {
                tr!("empty-set-add-drawing-color")
            } else {
                tr!("colors-you-paint-show-here")
            };
            inner.label(
                egui::RichText::new(text)
                    .font(theme.text_font(TextRole::Caption))
                    .color(theme.text_muted()),
            );
            return None;
        }
        let side = self.swatch_side(ui, area.width());
        let columns = ((area.width() / side).floor() as usize).max(1);
        let cell = (area.width() / columns as f32).floor();
        let rows = cells.len().div_ceil(columns);
        let gap = theme.hairline().width;
        let picked = if editing {
            self.color_sets.picked()
        } else {
            None
        };
        let dragging = self.color_ui.dragging.filter(|_| editing);
        let set = self.color_sets.current;
        let mut act = None;
        let mut drop_on = None;
        let mut inner = ui.new_child(UiBuilder::new().max_rect(area));
        let salt = if editing { "set" } else { "history" };
        let reveal = if editing {
            self.tool_palettes.reveal_color.take()
        } else {
            None
        };
        ui::ScrollView::vertical(("sue-paint-swatches", salt)).show(&mut inner, theme, |ui| {
            let (grid, _) =
                ui.allocate_exact_size(vec2(area.width(), rows as f32 * cell), Sense::hover());
            for (index, swatch) in cells.iter().enumerate() {
                let (column, row) = (index % columns, index / columns);
                let rect = Rect::from_min_size(
                    pos2(
                        grid.left() + column as f32 * cell,
                        grid.top() + row as f32 * cell,
                    ),
                    vec2(cell - gap, cell - gap),
                );
                if reveal == Some((set, index)) {
                    ui.scroll_to_rect_animation(
                        rect,
                        Some(egui::Align::Center),
                        egui::style::ScrollAnimation::none(),
                    );
                }
                // Every swatch drags: within a set to move it, and from a
                // set or the history onto a command bar.
                let response = ui.interact(
                    rect,
                    super::panel_id(ui, Id::unique(("sue-paint-swatch", salt, set, index))),
                    Sense::click_and_drag(),
                );
                if !ui.is_rect_visible(rect) {
                    continue;
                }
                let radius = theme.radius(Radius::Xs);
                match swatch {
                    Some(swatch) => {
                        let [r, g, b] = swatch.rgb;
                        sue_wm::swatch(ui, rect, [r, g, b, u8::MAX], theme);
                    }
                    None => {
                        sue_wm::checker_fill(ui.painter(), rect, radius, rect.width() / 4.0);
                        ui.painter().rect_stroke(
                            rect,
                            radius,
                            theme.hairline(),
                            StrokeKind::Inside,
                        );
                    }
                }
                let chosen = picked == Some(index);
                if chosen || response.hovered() || drop_on == Some(index) {
                    let stroke = if chosen {
                        theme.selected_stroke()
                    } else {
                        egui::Stroke {
                            color: theme.border_strong(),
                            ..theme.hairline()
                        }
                    };
                    ui.painter()
                        .rect_stroke(rect, radius, stroke, StrokeKind::Inside);
                }
                ui::focus_ring(ui, &response, radius, theme);
                if dragging.is_some() && response.contains_pointer() {
                    drop_on = Some(index);
                }
                let tip_name = match swatch {
                    Some(swatch) => swatch.label(),
                    None => tr!("empty-cell"),
                };
                let help = match (swatch, editing) {
                    (Some(_), true) => tr!("swatch-help"),
                    (None, _) => tr!("empty-cell-help"),
                    (Some(_), false) => String::new(),
                };
                // Named, so assistive technology (and a test) finds it.
                response.widget_info(|| {
                    egui::WidgetInfo::selected(
                        egui::Role::Button,
                        true,
                        picked == Some(index),
                        &tip_name,
                    )
                });
                let response = ui::tooltip(response, &ui::Tip::new(&tip_name).help(&help), theme);
                if response.drag_started()
                    && let Some(swatch) = swatch
                {
                    if editing {
                        self.color_ui.dragging = Some(index);
                    }
                    egui::DragAndDrop::set_payload(
                        ui.ctx(),
                        crate::bar_items::ColorDrag(swatch.rgb),
                    );
                }
                if response.double_clicked() && swatch.is_some() && editing {
                    act = Some(Act::Edit(index));
                } else if response.clicked() {
                    act = Some(match swatch {
                        Some(_) => Act::Pick(index),
                        None => Act::Put(index),
                    });
                }
                if editing {
                    let filled = swatch.is_some();
                    let items = [
                        MenuItem::action(tr!("add-color"), "add"),
                        MenuItem::action(tr!("replace-color"), "replace"),
                        MenuItem::action(tr!("replace-color-everywhere"), "everywhere"),
                        MenuItem::action(tr!("delete-color"), "delete"),
                        MenuItem::Separator,
                        MenuItem::action(tr!("change-color-name-ellipsis"), "name"),
                        MenuItem::action(tr!("edit-color-ellipsis"), "edit"),
                    ];
                    let state = |command: &str| match command {
                        "delete" | "name" | "edit" | "everywhere" if !filled => ItemState::off(),
                        _ => ItemState::on(),
                    };
                    if let Some(command) = ui::context_menu(ui, &response, &items, &state, theme) {
                        act = match command.as_str() {
                            "add" => Some(Act::Add),
                            "replace" => Some(Act::Put(index)),
                            "everywhere" => Some(Act::Everywhere(index)),
                            "delete" => Some(Act::Delete(index)),
                            "name" => Some(Act::Name(index)),
                            "edit" => Some(Act::Edit(index)),
                            _ => None,
                        };
                    }
                }
            }
        });
        if let Some(from) = dragging
            && ui.input(|input| input.pointer.any_released())
        {
            self.color_ui.dragging = None;
            if let Some(to) = drop_on.filter(|to| *to != from) {
                act = Some(Act::Move(from, to));
            }
        }
        act
    }

    /// Under the set: the main and sub color, and adding, replacing and
    /// deleting with the drawing color.
    fn color_set_footer(&mut self, ui: &mut Ui, row: Rect, theme: &Theme) -> Option<Act> {
        let density = Density::of(ui);
        let side = density.icon().min(row.height());
        let gap = theme.space(Space::P4);
        let mut act = None;
        let radius = theme.radius(Radius::Xs);
        for (index, (rgb, sub)) in [(self.main, false), (self.sub, true)]
            .into_iter()
            .enumerate()
        {
            let rect = Rect::from_min_size(
                pos2(
                    row.left() + index as f32 * (side + gap),
                    row.center().y - side / 2.0,
                ),
                vec2(side, side),
            );
            let [r, g, b] = rgb;
            sue_wm::swatch(ui, rect, [r, g, b, u8::MAX], theme);
            if sub == self.sub_active && !self.transparent {
                ui.painter().rect_stroke(
                    rect,
                    radius,
                    theme.selected_stroke(),
                    StrokeKind::Outside,
                );
            }
            let response = ui.interact(
                rect,
                super::panel_id(ui, Id::unique(("sue-paint-set-drawing-color", sub))),
                Sense::click(),
            );
            ui::focus_ring(ui, &response, radius, theme);
            let name = if sub {
                tr!("sub-color")
            } else {
                tr!("main-color")
            };
            let response = ui::tooltip(
                response,
                &ui::Tip::new(&name).help(&tr!("double-click-for-color-settings")),
                theme,
            );
            if response.double_clicked() {
                act = Some(Act::Settings(sub));
            } else if response.clicked() {
                act = Some(Act::Choose(sub));
            }
        }
        let button = density.icon_button().min(row.height());
        let at = |index: f32| {
            Rect::from_min_size(
                pos2(
                    row.right() - (3.0 - index) * (button + gap) + gap,
                    row.center().y - button / 2.0,
                ),
                vec2(button, button),
            )
        };
        let has = self.color_sets.picked().filter(|cell| {
            self.color_sets
                .cells()
                .get(*cell)
                .is_some_and(Option::is_some)
        });
        if ui::icon_button(
            "sue-paint-set-add",
            sue_wm::icons::Icon::Plus,
            &tr!("add-the-drawing-color"),
        )
        .show_at(ui, at(0.0), theme)
        .clicked()
        {
            act = Some(Act::Add);
        }
        let picked = self.color_sets.picked();
        if ui::icon_button(
            "sue-paint-set-replace",
            sue_wm::icons::Icon::Replace,
            &tr!("replace-picked-swatch-drawing-color"),
        )
        .enabled(picked.is_some())
        .show_at(ui, at(1.0), theme)
        .clicked()
            && let Some(cell) = picked
        {
            act = Some(Act::Put(cell));
        }
        if ui::icon_button(
            "sue-paint-set-delete",
            sue_wm::icons::Icon::Delete,
            &tr!("delete-the-picked-swatch"),
        )
        .enabled(has.is_some())
        .show_at(ui, at(2.0), theme)
        .clicked()
            && let Some(cell) = has
        {
            act = Some(Act::Delete(cell));
        }
        act
    }

    /// Does what the palette asked for, and keeps the sets when they
    /// changed.
    fn color_set_act(&mut self, act: Act, cx: &mut AppletContext<'_>) {
        let drawing = self.drawing_color();
        let sets = &mut self.color_sets;
        let changed = match act {
            Act::Pick(cell) => {
                let rgb = if self.set_tab == 1 {
                    self.recent.colors().get(cell).copied()
                } else {
                    sets.selected = Some(cell);
                    sets.cells()
                        .get(cell)
                        .and_then(Option::as_ref)
                        .map(|swatch| swatch.rgb)
                };
                if let Some(rgb) = rgb {
                    self.set_drawing_color(rgb);
                    self.transparent = false;
                }
                false
            }
            Act::Put(cell) => sets.put(cell, drawing),
            Act::Everywhere(cell) => {
                // The set follows the picture.
                let swatch = sets.cells().get(cell).and_then(Option::as_ref);
                let from = swatch.map(|swatch| swatch.rgb);
                let changed = sets.put(cell, drawing);
                if let Some(from) = from {
                    self.replace_everywhere(cx, from, drawing);
                }
                changed
            }
            Act::Add => sets.add_color(drawing).is_some(),
            Act::Delete(cell) => sets.delete_color(cell),
            Act::Move(from, to) => sets.move_color(from, to),
            Act::Name(cell) => {
                self.open_color_name(cell);
                false
            }
            Act::Edit(cell) => {
                let set = sets.current;
                self.open_color_settings(ColorTarget::Cell(set, cell));
                false
            }
            Act::Settings(sub) => {
                self.open_color_settings(if sub {
                    ColorTarget::Sub
                } else {
                    ColorTarget::Main
                });
                false
            }
            Act::Choose(sub) => {
                self.sub_active = sub;
                self.transparent = false;
                self.hex = crate::color::hex(self.drawing_color());
                false
            }
        };
        if changed {
            self.save_color_sets(cx);
        }
    }

    /// File, a color set brought in: a palette file of any kind, or the
    /// palette of a picture, becomes a new set, named as the file names it
    /// (else after the file).
    pub(crate) fn import_color_set(&mut self, cx: &mut AppletContext<'_>, path: &Path) {
        let bytes = match sue_platform::fs::read(path) {
            Ok(bytes) => bytes,
            Err(error) => {
                cx.fail(tr!("cannot-read-it", error = crate::why(&error)));
                return;
            }
        };
        self.color_set_in(cx, path, &bytes);
    }

    /// A palette file opened or dropped on Sue: a new set, and where it is.
    pub(crate) fn open_palette(&mut self, cx: &mut AppletContext<'_>, path: &Path, bytes: &[u8]) {
        let before = self.color_sets.sets.len();
        self.color_set_in(cx, path, bytes);
        if self.color_sets.sets.len() > before
            && let Some(set) = self.color_sets.set()
        {
            self.set_tab = 0;
            self.project_colors.showing = false;
            cx.notify(tr!(
                "color-set-made",
                name = set.name.clone(),
                count = set.filled()
            ));
        }
    }

    /// The palette in `bytes`, the file `path`, as a new set.
    fn color_set_in(&mut self, cx: &mut AppletContext<'_>, path: &Path, bytes: &[u8]) {
        self.color_sets.load(colorsets::folder(cx).as_deref());
        let clip = path
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("cls"));
        let imported = if clip || bytes.starts_with(b"SLCC") {
            match colorsets::import_cls(bytes) {
                Ok(imported) => imported,
                Err(ClsError::NotAColorSet | ClsError::Cut) => {
                    cx.fail(tr!("not-a-color-set-file"));
                    return;
                }
            }
        } else {
            let extension = path.extension().unwrap_or_default().to_string_lossy();
            match sue_io::palettes::read(&extension, bytes) {
                Ok(palette) => palette.into(),
                Err(error) => {
                    cx.fail(tr!("cannot-read-it", error = crate::why(&error)));
                    return;
                }
            }
        };
        if imported.cells.iter().all(Option::is_none) {
            cx.fail(tr!("no-colors-in-that-file"));
            return;
        }
        let name = imported.name.unwrap_or_else(|| {
            path.file_stem().map_or_else(
                || tr!("imported"),
                |stem| stem.to_string_lossy().into_owned(),
            )
        });
        self.color_sets.add_set(&name, imported.cells);
        self.save_color_sets(cx);
    }

    /// The set showing, written out as the kind of palette that `path`
    /// ends in, a GIMP palette if none.
    pub(crate) fn export_color_set(&mut self, cx: &mut AppletContext<'_>, path: &Path) {
        let Some(set) = self.color_sets.set() else {
            return;
        };
        let extension = path.extension().unwrap_or_default().to_string_lossy();
        let kind = Kind::of(&extension).unwrap_or(Kind::Gimp);
        let written = colorsets::export(set, kind).and_then(|bytes| {
            sue_platform::write_atomic(path, &bytes).map_err(|error| error.to_string())
        });
        match written {
            Ok(()) => cx.saved(path, kind_name(kind)),
            Err(error) => cx.fail(tr!("cannot-write-it", error = crate::why(&error))),
        }
    }
}

/// What a kind of palette file is called.
fn kind_name(kind: Kind) -> String {
    match kind {
        Kind::Gimp => tr!("gimp-palette"),
        Kind::Hex => tr!("palette-hex"),
        Kind::Jasc | Kind::Riff => tr!("palette-pal"),
        Kind::Table => tr!("palette-act"),
        Kind::Exchange => tr!("palette-ase"),
        Kind::Photoshop => tr!("palette-aco"),
    }
}

/// The kinds of file a set is written as, GIMP's first.
fn palette_types() -> Vec<sue_wm::FileType> {
    Kind::ALL
        .into_iter()
        // Of the two kinds that end in .pal the text one is written.
        .filter(|kind| Kind::of(kind.extension()) == Some(*kind))
        .map(|kind| sue_wm::FileType::new(&kind_name(kind), &[kind.extension()]))
        .collect()
}
