//! The Tool palette: a button for every entry of the toolbox, in its
//! order, then the main and sub colors as overlapping squares, the
//! transparent color and the swap.
//!
//! A button is dragged to another place to reorder the palette; a sub
//! tool dragged from the Sub Tool palette and let go between two buttons
//! becomes a tool of its own there, or let go on a button joins that
//! tool. The arrangement is kept in the data folder as a tool layout
//! (`tools.suetools`, `docs/tool-layout-format.md`), so it comes back
//! next time and can be exported, shared and imported.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use egui::{Color32, Id, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use sue_wm::icons::Icon as WmIcon;
use sue_wm::ui::{Density, Radius, Space};
use sue_wm::{AppletContext, Theme};

use crate::color;
use crate::panels::tool_property::is_liquify_mode;
use crate::studio::SuePaint;
use crate::tools::layout::ToolLayout;
use crate::tools::{Tool, ToolSlot};

/// The file in Sue Paint's data folder that keeps the tool palette's
/// arrangement between runs.
pub(crate) const TOOLS_FILE: &str = "tools.suetools";

/// The Tool palette's own menu (Clip Studio Paint's, without what Sue
/// Paint does by dragging: Change Order is a drag of a button).
pub(crate) const TOOL_MENU: &[&str] = &[
    "tool_palette.settings",
    "tool_palette.delete",
    "tool_palette.restore",
    "tool_palette.reset",
    "tool_palette.import",
    "tool_palette.export",
    "tool_palette.color_icon",
];

/// The Sub Tool palette's own menu.
pub(crate) const SUB_TOOL_MENU: &[&str] = &[
    "sub_tool.find",
    "sub_tool.duplicate",
    "sub_tool.rename",
    "sub_tool.delete",
    "sub_tool.reset",
    "sub_tool.new_group",
    "sub_tool.rename_group",
    "sub_tool.import",
    "sub_tool.export",
    "sub_tool.export_group",
    "sub_tool.detail",
];

/// Tool Property's and Sub Tool Detail's own menu.
pub(crate) const PROPERTY_MENU: &[&str] = &[
    "sub_tool.find",
    "sub_tool.detail",
    "sub_tool.lock",
    "sub_tool.reset",
    "sub_tool.save_default",
    "sub_tool.export",
    "sub_tool.categories",
];

/// What is being dragged between the tool palettes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ToolDrag {
    /// Tool palette entry `.0`.
    Slot(usize),
    /// Sub tool `index` of tool palette entry `slot`.
    Sub { slot: usize, index: usize },
}

/// `true` if tool palette entry `slot` is Liquify: Blend sub tools that
/// all liquify.
pub(crate) fn slot_is_liquify(slot: &ToolSlot) -> bool {
    slot.kind == Tool::Blend && slot.subs().iter().all(|sub| is_liquify_mode(sub.mode))
}

/// The icon of tool palette entry `slot` in Sue's icon set, which icon
/// packs replace by name.
pub(crate) fn slot_wm_icon(slot: &ToolSlot) -> WmIcon {
    if slot_is_liquify(slot) {
        return WmIcon::ToolLiquify;
    }
    match slot.kind {
        Tool::Zoom => WmIcon::ToolZoom,
        Tool::Hand => WmIcon::ToolHand,
        Tool::MoveLayer => WmIcon::ToolMoveLayer,
        Tool::Select => WmIcon::ToolSelect,
        Tool::AutoSelect => WmIcon::ToolAutoSelect,
        Tool::Eyedropper => WmIcon::ToolEyedropper,
        Tool::Pen => WmIcon::ToolPen,
        Tool::Pencil => WmIcon::ToolPencil,
        Tool::Brush => WmIcon::ToolBrush,
        Tool::Airbrush => WmIcon::ToolAirbrush,
        Tool::Decoration => WmIcon::ToolDecoration,
        Tool::Eraser => WmIcon::ToolEraser,
        Tool::Blend => WmIcon::ToolBlend,
        Tool::Fill => WmIcon::ToolFill,
        Tool::Gradient => WmIcon::ToolGradient,
        Tool::Figure => WmIcon::ToolFigure,
        Tool::Text => WmIcon::ToolText,
        Tool::Balloon => WmIcon::ToolBalloon,
        Tool::Frame => WmIcon::ToolFrame,
        Tool::Ruler => WmIcon::ToolRuler,
        Tool::CorrectLine => WmIcon::ToolCorrectLine,
        Tool::Operation => WmIcon::ToolOperation,
    }
}

/// What a tool palette button says when the pointer rests on it: its
/// name, and its key when it has one (`Pen (P)`).
pub(crate) fn slot_tip(slot: &ToolSlot) -> String {
    let name = crate::localize(&slot.name);
    match slot.key {
        Some(key) => format!("{name} ({key})"),
        None => name,
    }
}

/// The line a tooltip ends with that names the keys stepping to the
/// previous and the next (`name` says what they step), or nothing when
/// neither has a key.
pub(crate) fn step_keys(previous: &str, next: &str, name: &str) -> String {
    if previous.is_empty() && next.is_empty() {
        return String::new();
    }
    let keys = [previous, next]
        .into_iter()
        .filter(|keys| !keys.is_empty())
        .collect::<Vec<_>>()
        .join(" / ");
    format!("\n{name}: {keys}")
}

/// Where a drag over the tool palette would land: onto button `.0`
/// (`true`), or before it (`false`). Past the last button it lands
/// before `buttons.len()`.
fn landing(buttons: &[(usize, Rect)], pointer: Pos2, horizontal: bool) -> Option<(usize, bool)> {
    let along = |at: Pos2| if horizontal { at.x } else { at.y };
    let across = |rect: Rect| {
        if horizontal {
            rect.x_range()
        } else {
            rect.y_range()
        }
    };
    for (index, rect) in buttons {
        if rect.contains(pointer) {
            let range = across(*rect);
            let t = (along(pointer) - range.min) / range.span().max(1.0);
            return Some(match t {
                t if t < 0.25 => (*index, false),
                t if t > 0.75 => (*index + 1, false),
                _ => (*index, true),
            });
        }
    }
    let last = buttons.last()?;
    let nearest = buttons
        .iter()
        .min_by(|a, b| {
            a.1.center()
                .distance(pointer)
                .total_cmp(&b.1.center().distance(pointer))
        })
        .copied()
        .unwrap_or(*last);
    let after = along(pointer) > along(nearest.1.center());
    Some((nearest.0 + usize::from(after), false))
}

impl SuePaint {
    /// Clip Studio Paint's tool palette: a button for each entry of the
    /// toolbox in its order (lit while it is out; a click takes it out),
    /// then the main, sub and transparent color chips. The buttons flow
    /// as a wrapped grid into whatever shape the palette has: one column
    /// at [`TOOL_COLUMN_WIDTH`](sue_wm::ui::TOOL_COLUMN_WIDTH), two a
    /// button wider, a row when it lies sideways. Buttons that find no
    /// room go behind a "more" button at the flow's end.
    pub(crate) fn tool_strip(
        &mut self,
        ui: &mut Ui,
        strip: Rect,
        cx: &mut AppletContext<'_>,
        theme: &Theme,
    ) {
        ui.painter()
            .rect_filled(strip, egui::CornerRadius::ZERO, theme.panel);
        let count = self.toolbox.slots().len();
        let current = self.toolbox.current_slot();
        let show_colors = cx
            .rice()
            .get_bool(crate::panels::TOOL_COLOR_ICON)
            .unwrap_or(true);
        // What the dock gives the palette when it lays it snug.
        TOOL_CELLS.store(count, Ordering::Relaxed);
        TOOL_CHIPS.store(show_colors, Ordering::Relaxed);
        let grid = ToolGrid::new(tool_room(strip), count, show_colors);
        let horizontal = grid.columns > 1;
        let places: Vec<(usize, Rect)> = grid.buttons.clone();
        let dragging = egui::DragAndDrop::payload::<ToolDrag>(ui.ctx()).map(|drag| *drag);
        let steps = step_keys(
            &self.command_keys("tool.previous", cx.rice()),
            &self.command_keys("tool.next", cx.rice()),
            &tr!("previous-and-next-tool"),
        );
        for (index, rect) in &places {
            let slot = &self.toolbox.slots()[*index];
            let tip = format!("{}{steps}", slot_tip(slot));
            // Under the button, a sense of drags only: the button above
            // takes the clicks (egui finds the topmost of each kind).
            let grip = ui.interact(
                *rect,
                Id::unique(("sue-paint-tool-drag", *index)),
                Sense::drag(),
            );
            let response = tool_button(
                ui,
                ("sue-paint-tool", *index),
                *rect,
                (slot_wm_icon(slot), &slot_tip(slot)),
                *index == current,
                theme,
            );
            let response = response.on_hover_text(&tip);
            if response.clicked() {
                self.toolbox.pick_slot(*index);
            }
            if grip.drag_started() {
                egui::DragAndDrop::set_payload(ui.ctx(), ToolDrag::Slot(*index));
            }
        }
        if let Some(more) = grid.more {
            self.more_tools(ui, more, places.len(), theme);
        }
        // The mouse wheel over the palette steps through the tools.
        if ui.rect_contains_pointer(strip) && dragging.is_none() {
            let delta = ui.input(|input| input.smooth_scroll_delta);
            let along = if delta.y.abs() >= delta.x.abs() {
                delta.y
            } else {
                delta.x
            };
            let step = ui.data_mut(|data| {
                let kept = data.get_temp_mut_or_default::<f32>(Id::unique("sue-paint-tool-wheel"));
                *kept += along;
                let notch = theme.space(Space::P24);
                if kept.abs() >= notch {
                    let step = -kept.signum();
                    *kept = 0.0;
                    step
                } else {
                    0.0
                }
            });
            if step != 0.0 {
                self.step_tool(step > 0.0);
            }
        }
        // A drag over the palette: where it would land, and the landing.
        let pointer = ui.ctx().pointer_latest_pos();
        let gap = theme.space(Space::P2);
        if let (Some(drag), Some(pointer)) = (dragging, pointer)
            && strip.contains(pointer)
            && let Some((at, onto)) = landing(&places, pointer, horizontal)
        {
            let released = ui.ctx().input(|input| input.pointer.any_released());
            let mark = theme.focus_stroke();
            let onto = onto && matches!(drag, ToolDrag::Sub { .. });
            if onto {
                if let Some((_, rect)) = places.iter().find(|(index, _)| *index == at) {
                    ui.painter().rect_stroke(
                        *rect,
                        theme.radius(Radius::Md),
                        mark,
                        StrokeKind::Inside,
                    );
                }
            } else {
                let edge = places
                    .iter()
                    .find(|(index, _)| *index == at)
                    .map(|(_, rect)| (*rect, false))
                    .or_else(|| places.last().map(|(_, rect)| (*rect, true)));
                if let Some((rect, after)) = edge {
                    let painter = ui.painter();
                    if horizontal {
                        let x = if after { rect.right() } else { rect.left() };
                        painter.vline(x, rect.y_range(), mark);
                    } else {
                        let y = if after { rect.bottom() } else { rect.top() };
                        painter.hline(rect.x_range(), y, mark);
                    }
                }
            }
            if released {
                egui::DragAndDrop::clear_payload(ui.ctx());
                match drag {
                    ToolDrag::Slot(from) => {
                        let to = if at > from { at - 1 } else { at };
                        self.toolbox.move_slot(from, to);
                    }
                    ToolDrag::Sub { slot, index } if onto => {
                        let group = self.toolbox.slots()[at].groups().len().saturating_sub(1);
                        self.toolbox.move_sub(slot, index, at, group, usize::MAX);
                    }
                    ToolDrag::Sub { slot, index } => {
                        if let Some(made) = self.toolbox.promote_sub(slot, index, at) {
                            self.toolbox.pick_slot(made);
                        }
                    }
                }
            }
        }
        let _ = gap;
        // What is being dragged follows the pointer.
        if let (Some(drag), Some(pointer)) = (dragging, pointer) {
            self.drag_ghost(ui, drag, pointer, theme);
        }
        if let Some(chips) = grid.chips {
            self.color_chips(ui, chips, theme);
        }
    }

    /// The "more" button at the end of a Tool palette too small for all
    /// its buttons: the tools from `first` on, in a popover.
    fn more_tools(&mut self, ui: &mut Ui, rect: Rect, first: usize, theme: &Theme) {
        let response = tool_button(
            ui,
            "sue-paint-tool-more",
            rect,
            (WmIcon::More, &tr!("more-tools")),
            self.toolbox.current_slot() >= first,
            theme,
        )
        .on_hover_text(tr!("more-tools"));
        let open_id = Id::unique("sue-paint-tool-more-open");
        let mut open = ui.data(|data| data.get_temp::<bool>(open_id).unwrap_or(false));
        if response.clicked() {
            open = !open;
        }
        let count = self.toolbox.slots().len();
        let mut picked = None;
        sue_wm::ui::popover(
            ui.ctx(),
            Id::unique("sue-paint-tool-more-list"),
            rect,
            &mut open,
            theme,
            |ui| {
                let side = sue_wm::ui::TOOL_BUTTON;
                let columns = 4.min(count - first).max(1);
                let rows = (count - first).div_ceil(columns);
                let (area, _) = ui.allocate_exact_size(
                    vec2(columns as f32 * side, rows as f32 * side),
                    Sense::hover(),
                );
                for index in first..count {
                    let at = index - first;
                    let cell = Rect::from_min_size(
                        area.min + vec2((at % columns) as f32 * side, (at / columns) as f32 * side),
                        egui::Vec2::splat(side),
                    );
                    let slot = &self.toolbox.slots()[index];
                    let tip = slot_tip(slot);
                    if tool_button(
                        ui,
                        ("sue-paint-tool-more", index),
                        cell,
                        (slot_wm_icon(slot), &tip),
                        index == self.toolbox.current_slot(),
                        theme,
                    )
                    .on_hover_text(tip)
                    .clicked()
                    {
                        picked = Some(index);
                    }
                }
            },
        );
        if let Some(index) = picked {
            self.toolbox.pick_slot(index);
            open = false;
        }
        ui.data_mut(|data| data.insert_temp(open_id, open));
    }

    /// What a drag between the tool palettes carries, drawn at the pointer
    /// over everything: the tool's icon, or the sub tool's name.
    fn drag_ghost(&self, ui: &Ui, drag: ToolDrag, pointer: Pos2, theme: &Theme) {
        let painter = ui.ctx().layer_painter(egui::LayerId::new(
            egui::Order::Tooltip,
            Id::unique("sue-paint-tool-drag-ghost"),
        ));
        let pad = theme.space(Space::P4);
        let (icon, text) = match drag {
            ToolDrag::Slot(index) => match self.toolbox.slots().get(index) {
                Some(slot) => (slot_wm_icon(slot), crate::localize(&slot.name)),
                None => return,
            },
            ToolDrag::Sub { slot, index } => {
                match self.toolbox.slots().get(slot).and_then(|entry| {
                    entry
                        .subs()
                        .get(index)
                        .map(|sub| (slot_wm_icon(entry), sub))
                }) {
                    Some((icon, sub)) => (icon, crate::localize(&sub.name)),
                    None => return,
                }
            }
        };
        let font = theme.text_font(sue_wm::ui::TextRole::Caption);
        let galley = painter.layout_no_wrap(text, font, theme.text);
        let side = Density::Compact.icon();
        // Around the icon and the name: `pad` inside, a wider step from the
        // pointer, so the hand does not hide it.
        let (wide, double) = (theme.space(Space::P12), theme.space(Space::P8));
        let size = vec2(
            side + wide + galley.size().x,
            side.max(galley.size().y) + double,
        );
        let rect = Rect::from_min_size(pointer + egui::Vec2::splat(wide), size);
        painter.rect_filled(rect, theme.radius(Radius::Md), theme.surface(3));
        painter.rect_stroke(
            rect,
            theme.radius(Radius::Md),
            theme.hairline(),
            StrokeKind::Inside,
        );
        sue_wm::icons::paint(
            &painter,
            Rect::from_min_size(rect.min + vec2(pad, pad), egui::Vec2::splat(side)),
            icon,
            theme.text,
        );
        painter.galley(
            pos2(
                rect.left() + side + double,
                rect.center().y - galley.size().y / 2.0,
            ),
            galley,
            theme.text,
        );
    }

    /// Reads the tool palette's kept arrangement once, then writes it
    /// again whenever it changed (Settings, Remember Palette Layout).
    pub(crate) fn keep_tools(&mut self, cx: &mut AppletContext<'_>) {
        let remember = cx
            .rice()
            .get_bool(crate::extras::REMEMBER_LAYOUT)
            .unwrap_or(true);
        let Some(folder) = crate::colorsets::folder(cx).filter(|_| remember) else {
            return;
        };
        let file = folder.join(TOOLS_FILE);
        if !self.tool_palettes.loaded {
            self.tool_palettes.loaded = true;
            if let Ok(bytes) = sue_platform::fs::read(&file) {
                let (layout, _) = ToolLayout::parse(&String::from_utf8_lossy(&bytes));
                if !layout.tools.is_empty() {
                    // What it cannot follow (a sub tool made last time and
                    // not kept) is left where Sue Paint puts it.
                    let _ = self.toolbox.arrange(&layout);
                }
            }
            self.tool_palettes.kept = Some(self.toolbox.layout());
            return;
        }
        let now = self.toolbox.layout();
        if self.tool_palettes.kept.as_ref() == Some(&now) {
            return;
        }
        let written = sue_platform::fs::create_dir_all(&folder)
            .and_then(|()| sue_platform::fs::write(&file, now.to_text()));
        if let Err(error) = written {
            cx.fail(tr!(
                "cannot-keep-the-palettes-settings",
                error = crate::why(&error)
            ));
        }
        self.tool_palettes.kept = Some(now);
    }

    /// The color chips in `rect` (two tool buttons long, see
    /// [`ChipPlaces`]): the main color's square over the sub color's, the
    /// transparent color's checker and the swap beside each other. A click
    /// picks which one brushes use, a double click opens Color Settings on
    /// it.
    pub(super) fn color_chips(&mut self, ui: &mut Ui, rect: Rect, theme: &Theme) {
        let rect = sue_wm::ui::snap_rect(rect);
        let places = ChipPlaces::new(rect);
        let edge = |chosen: bool| {
            if chosen {
                theme.selected_stroke()
            } else {
                Stroke::new(sue_wm::ui::hairline_width(), theme.border)
            }
        };
        let salt = (rect.min.x as i32, rect.min.y as i32);
        let chip = |ui: &mut Ui, at: Rect, rgb: [u8; 3], chosen: bool, tip: &str| {
            let response = ui.interact(
                at,
                Id::unique(("sue-paint-color-chip", tip, salt)),
                Sense::click(),
            );
            let [r, g, b] = rgb;
            ui.painter().rect(
                at,
                theme.radius(Radius::Xs),
                Color32::from_rgb(r, g, b),
                edge(chosen),
                StrokeKind::Inside,
            );
            response.widget_info(|| {
                egui::WidgetInfo::selected(egui::Role::RadioButton, true, chosen, tip)
            });
            sue_wm::ui::focus_ring(ui, &response, theme.radius(Radius::Xs), theme);
            response.on_hover_text(tip)
        };
        // The sub color first, so the main one lies over it and takes the
        // clicks where they overlap.
        let sub = chip(
            ui,
            places.sub,
            self.sub,
            self.sub_active && !self.transparent,
            &tr!("sub-color"),
        );
        let main = chip(
            ui,
            places.main,
            self.main,
            !self.sub_active && !self.transparent,
            &tr!("main-color"),
        );
        if sub.clicked() {
            self.sub_active = true;
            self.transparent = false;
            self.hex = color::hex(self.sub);
        }
        if main.clicked() {
            self.sub_active = false;
            self.transparent = false;
            self.hex = color::hex(self.main);
        }
        if main.double_clicked() || sub.double_clicked() {
            self.open_color_settings(if sub.double_clicked() {
                crate::dialogs::ColorTarget::Sub
            } else {
                crate::dialogs::ColorTarget::Main
            });
        }
        // The swap: its icon, hit all over its own cell.
        let swap = ui.interact(
            places.swap_hit,
            Id::unique(("sue-paint-color-swap", salt)),
            Sense::click(),
        );
        let round = theme.radius(Radius::Xs);
        if swap.hovered() {
            ui.painter()
                .rect_filled(places.swap_hit, round, theme.fill_hover());
        }
        let ink = if swap.hovered() {
            theme.text
        } else {
            theme.text_muted()
        };
        sue_wm::icons::paint(ui.painter(), places.swap, WmIcon::ColorSwap, ink);
        let name = tr!("swap-main-and-sub-color-values");
        swap.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &name));
        sue_wm::ui::focus_ring(ui, &swap, round, theme);
        if swap.on_hover_text(&name).clicked() {
            std::mem::swap(&mut self.main, &mut self.sub);
            self.hex = color::hex(self.drawing_color());
        }
        // The transparent color: a checker; brushes erase with it on.
        let response = ui
            .interact(
                places.clear_hit,
                Id::unique(("sue-paint-transparent", salt)),
                Sense::click(),
            )
            .on_hover_text(tr!("transparent-color"));
        let transparent = self.transparent;
        response.widget_info(|| {
            egui::WidgetInfo::selected(
                egui::Role::CheckBox,
                true,
                transparent,
                tr!("transparent-color"),
            )
        });
        let clear = places.clear;
        sue_wm::checker_fill(ui.painter(), clear, round, theme.space(Space::P2) * 1.5);
        ui.painter()
            .rect_stroke(clear, round, edge(self.transparent), StrokeKind::Inside);
        sue_wm::ui::focus_ring(ui, &response, round, theme);
        if response.clicked() {
            self.transparent = !self.transparent;
        }
    }
}

/// Where the color chips go in their block: the main and sub colors 24
/// square, the sub one 8 right of and 16 under the main one so they
/// overlap by 8, and under them (beside them in a block wider than tall)
/// the transparent color's 16 point checker and the 16 point swap icon,
/// each in a cell of its own a whole 24 points long. No two places are hit
/// together but the main color over the sub one, where the main one takes
/// the click.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ChipPlaces {
    /// The main color.
    pub main: Rect,
    /// The sub color, under the main one.
    pub sub: Rect,
    /// The transparent color's checker.
    pub clear: Rect,
    /// Where a click takes the transparent color.
    pub clear_hit: Rect,
    /// The swap icon.
    pub swap: Rect,
    /// Where a click swaps the colors.
    pub swap_hit: Rect,
}

impl ChipPlaces {
    /// The chip places in `block`: laid down a column, or along a row when
    /// `block` is wider than tall.
    pub(crate) fn new(block: Rect) -> Self {
        let wide = block.width() > block.height();
        // Laid as in a column, 32 across and 64 down, then turned.
        let (across, down) = if wide {
            (block.height(), block.width())
        } else {
            (block.width(), block.height())
        };
        let inset = vec2(
            ((across - CHIPS_ACROSS) / 2.0).max(0.0),
            ((down - CHIPS_DOWN) / 2.0).max(0.0),
        );
        let place = |x: f32, y: f32, w: f32, h: f32| {
            let (x, y) = (x + inset.x, y + inset.y);
            if wide {
                Rect::from_min_size(block.min + vec2(y, x), vec2(h, w))
            } else {
                Rect::from_min_size(block.min + vec2(x, y), vec2(w, h))
            }
        };
        let chip = Space::P24.pt();
        let small = Space::P16.pt();
        let half = CHIPS_ACROSS / 2.0;
        let low = chip + small;
        let clear_hit = place(0.0, low, half, CHIPS_DOWN - low);
        let swap_hit = place(half, low, half, CHIPS_DOWN - low);
        Self {
            main: place(0.0, 0.0, chip, chip),
            sub: place(CHIPS_ACROSS - chip, small, chip, chip),
            clear: Rect::from_center_size(clear_hit.center(), egui::Vec2::splat(small)),
            clear_hit,
            swap: Rect::from_center_size(swap_hit.center(), egui::Vec2::splat(small)),
            swap_hit,
        }
    }
}

/// How wide the color chips are laid in a column: a tool button.
const CHIPS_ACROSS: f32 = sue_wm::ui::TOOL_BUTTON;

/// How far down the color chips reach in a column: two tool buttons.
const CHIPS_DOWN: f32 = sue_wm::ui::TOOL_BUTTON * 2.0;

/// The tool after (`forward`) or before tool `current` of `count` in
/// the Tool palette's order, wrapping round at the ends.
pub(crate) fn stepped_slot(current: usize, count: usize, forward: bool) -> usize {
    if count == 0 {
        return 0;
    }
    let current = current.min(count - 1);
    if forward {
        (current + 1) % count
    } else {
        (current + count - 1) % count
    }
}

impl SuePaint {
    /// Takes out the next tool of the Tool palette (`forward`) or the
    /// one before it, wrapping round.
    pub(crate) fn step_tool(&mut self, forward: bool) {
        let count = self.toolbox.slots().len();
        let next = stepped_slot(self.toolbox.current_slot(), count, forward);
        self.toolbox.pick_slot(next);
    }
}

/// How many tools the tool palette showed last, and whether its color
/// chips were on: what [`snug`] lays it out for.
static TOOL_CELLS: AtomicUsize = AtomicUsize::new(0);
static TOOL_CHIPS: AtomicBool = AtomicBool::new(true);

/// Where the tool palette laid in `strip` has its buttons: along a row,
/// after its grip and before its menu button at the right end.
fn tool_room(strip: Rect) -> Rect {
    if crate::dock::Palette::Tools.sideways(strip) {
        let menu = Density::Compact.icon_button() + Space::P4.pt();
        Rect::from_min_max(
            pos2(strip.left() + crate::dock::GRIP, strip.top()),
            pos2(strip.right() - menu, strip.bottom()),
        )
    } else {
        strip
    }
}

/// The length along its row (`sideways`) or column the tool palette
/// needs at `across` thick, for every button and the color chips;
/// `None` before it was first drawn.
pub(crate) fn snug(across: f32, sideways: bool) -> Option<f32> {
    let count = TOOL_CELLS.load(Ordering::Relaxed);
    let chips = TOOL_CHIPS.load(Ordering::Relaxed);
    if count == 0 || across <= 0.0 {
        return None;
    }
    let fits = |length: f32| {
        let strip = if sideways {
            Rect::from_min_size(Pos2::ZERO, vec2(length, across))
        } else {
            Rect::from_min_size(Pos2::ZERO, vec2(across, length))
        };
        let grid = ToolGrid::new(tool_room(strip), count, chips);
        grid.more.is_none() && (grid.chips.is_some() || !chips)
    };
    // From one button's length up, a button at a time, then back to the
    // point it first fits.
    let side = sue_wm::ui::TOOL_BUTTON;
    let most = side * (count + 4) as f32 + crate::dock::GRIP + side * 2.0;
    let mut length = side;
    while !fits(length) {
        length += side;
        if length > most {
            return None;
        }
    }
    let mut less = length - 1.0;
    while less > 0.0 && fits(less) {
        length = less;
        less -= 1.0;
    }
    Some(length)
}

/// A tool button: [`TOOL_BUTTON`](sue_wm::ui::TOOL_BUTTON) square with a
/// [`TOOL_ICON`](sue_wm::ui::TOOL_ICON) icon, the chosen one in the
/// `active` fill. `name` is what it tells assistive technology (the
/// tooltip may say more).
fn tool_button(
    ui: &Ui,
    salt: impl std::hash::Hash + std::fmt::Debug,
    rect: Rect,
    (icon, name): (WmIcon, &str),
    chosen: bool,
    theme: &Theme,
) -> egui::Response {
    let rect = sue_wm::ui::snap_rect(rect);
    let response = ui.interact(rect, Id::unique(salt), Sense::click());
    let fill = if chosen {
        theme.fill_selected()
    } else if response.hovered() {
        theme.fill_hover()
    } else {
        Color32::TRANSPARENT
    };
    let radius = theme.radius(Radius::Md);
    ui.painter().rect_filled(rect, radius, fill);
    let side = sue_wm::ui::TOOL_ICON;
    let ink = if chosen || response.hovered() {
        theme.text
    } else {
        theme.text_muted()
    };
    sue_wm::icons::paint(
        ui.painter(),
        sue_wm::ui::snap_rect(Rect::from_center_size(
            rect.center(),
            egui::Vec2::splat(side),
        )),
        icon,
        ink,
    );
    sue_wm::ui::focus_ring(ui, &response, radius, theme);
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, chosen, name));
    response
}

/// Where the Tool palette's buttons, its "more" button and its color
/// chips go in a palette of some shape: a grid of
/// [`TOOL_BUTTON`](sue_wm::ui::TOOL_BUTTON) cells, as many columns as fit
/// with [`Space::P4`] around, filled row by row; the chips follow the last
/// button, a space on (in their own row unless the grid is one row).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ToolGrid {
    /// The columns of the grid.
    pub columns: usize,
    /// Each button shown: its place in the toolbox and its rect.
    pub buttons: Vec<(usize, Rect)>,
    /// The "more" button, when some buttons found no room.
    pub more: Option<Rect>,
    /// The color chips, when they are on and found room.
    pub chips: Option<Rect>,
}

/// How many button cells the color chips take, along the row or down
/// the column.
const CHIP_CELLS: f32 = 2.0;

impl ToolGrid {
    pub(crate) fn new(strip: Rect, count: usize, chips: bool) -> Self {
        let side = sue_wm::ui::TOOL_BUTTON;
        // A margin of 4 where the room allows, less in a row only a
        // button high (the top row beside the command bar).
        let inset = |length: f32| ((length - side) / 2.0).clamp(0.0, Space::P4.pt());
        let area = strip.shrink2(egui::vec2(inset(strip.width()), inset(strip.height())));
        let columns = ((area.width() / side).floor() as usize).max(1);
        let rows = ((area.height() / side).floor() as usize).max(1);
        let left = area.left() + (area.width() - columns as f32 * side).max(0.0) / 2.0;
        let top = if rows == 1 {
            area.top() + (area.height() - side).max(0.0) / 2.0
        } else {
            area.top()
        };
        let cell = |at: usize| {
            Rect::from_min_size(
                pos2(
                    left + (at % columns) as f32 * side,
                    top + (at / columns) as f32 * side,
                ),
                egui::Vec2::splat(side),
            )
        };
        let gap = Space::P8.pt();
        let chips_long = side * CHIP_CELLS;
        // The chips' place after `used` cells: in the same row when the
        // grid is one row, else at the start of the next row. They take
        // two cells: along the row in a grid of one row or of two columns
        // and more, down the column in a grid one column wide.
        let chips_after = |used: usize| -> Option<Rect> {
            if rows == 1 {
                let at = cell(used.max(1) - 1);
                let rect =
                    Rect::from_min_size(pos2(at.right() + gap, at.top()), vec2(chips_long, side));
                (rect.right() <= area.right() + 0.5).then_some(rect)
            } else {
                let last_row = (used.max(1) - 1) / columns;
                let size = if columns >= 2 {
                    vec2(chips_long, side)
                } else {
                    vec2(side, chips_long)
                };
                let rect =
                    Rect::from_min_size(pos2(left, top + (last_row + 1) as f32 * side + gap), size);
                (rect.bottom() <= area.bottom() + 0.5).then_some(rect)
            }
        };
        let fits = |at: usize| {
            cell(at).bottom() <= area.bottom() + 0.5 && cell(at).right() <= area.right() + 0.5
        };
        let all = (0..count).all(fits);
        if all {
            return Self {
                columns,
                buttons: (0..count).map(|at| (at, cell(at))).collect(),
                more: None,
                chips: if chips { chips_after(count) } else { None },
            };
        }
        // Not all fit: the chips keep their place first, then as many
        // buttons as fit before a "more" button.
        let mut room = (0..count).take_while(|at| fits(*at)).count();
        let mut chip_rect = None;
        if chips {
            while room > 1 {
                if let Some(rect) = chips_after(room) {
                    chip_rect = Some(rect);
                    break;
                }
                room -= 1;
            }
        }
        let shown = room.saturating_sub(1);
        Self {
            columns,
            buttons: (0..shown).map(|at| (at, cell(at))).collect(),
            more: (room > 0).then(|| cell(shown)),
            chips: chip_rect,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn column(count: usize) -> Vec<(usize, Rect)> {
        (0..count)
            .map(|index| {
                (
                    index,
                    Rect::from_min_size(pos2(0.0, index as f32 * 30.0), vec2(30.0, 28.0)),
                )
            })
            .collect()
    }

    #[test]
    fn a_drag_lands_before_on_or_after_a_button() {
        let buttons = column(4);
        // The top quarter of a button: before it; its middle: onto it;
        // its bottom quarter: after it.
        assert_eq!(landing(&buttons, pos2(15.0, 31.0), false), Some((1, false)));
        assert_eq!(landing(&buttons, pos2(15.0, 44.0), false), Some((1, true)));
        assert_eq!(landing(&buttons, pos2(15.0, 57.0), false), Some((2, false)));
        // Past the last button: at the end.
        assert_eq!(
            landing(&buttons, pos2(15.0, 400.0), false),
            Some((4, false))
        );
        assert_eq!(landing(&[], pos2(0.0, 0.0), false), None);
    }

    #[test]
    fn stepping_through_the_tools_wraps_round() {
        assert_eq!(stepped_slot(0, 3, true), 1);
        assert_eq!(stepped_slot(2, 3, true), 0);
        assert_eq!(stepped_slot(0, 3, false), 2);
        assert_eq!(stepped_slot(1, 3, false), 0);
        assert_eq!(stepped_slot(0, 0, true), 0);
    }

    #[test]
    fn the_color_chips_are_big_enough_to_hit_and_never_hit_together() {
        // The tool column, two columns and a row: each lays the chips in
        // its own shape.
        let strips = [vec2(40.0, 900.0), vec2(72.0, 900.0), vec2(900.0, 40.0)];
        for size in strips {
            let grid = ToolGrid::new(Rect::from_min_size(Pos2::ZERO, size), 20, true);
            let block = grid.chips.expect("room for the chips");
            let places = ChipPlaces::new(block);
            let hits = [places.main, places.clear_hit, places.swap_hit];
            for hit in hits {
                assert!(block.expand(0.5).contains_rect(hit), "{size:?} {hit:?}");
                assert!(hit.width().max(hit.height()) >= 24.0, "{size:?} {hit:?}");
                assert!(hit.width().min(hit.height()) >= 16.0, "{size:?} {hit:?}");
            }
            assert_eq!(places.main.size(), vec2(24.0, 24.0));
            assert_eq!(places.sub.size(), vec2(24.0, 24.0));
            for (at, one) in hits.iter().enumerate() {
                for other in &hits[at + 1..] {
                    assert!(!one.intersects(other.shrink(0.5)), "{one:?} {other:?}");
                }
                if at > 0 {
                    assert!(!one.intersects(places.sub.shrink(0.5)), "{one:?}");
                }
            }
            // The sub color shows a whole 24 points beside or under the
            // main one, and they overlap by 8.
            let overlap = places.main.intersect(places.sub);
            assert!((overlap.width().min(overlap.height()) - 8.0).abs() < 0.5);
            assert!(places.clear.width() == 16.0 && places.swap.width() == 16.0);
            assert!(places.clear_hit.contains_rect(places.clear));
            assert!(places.swap_hit.contains_rect(places.swap));
        }
    }

    #[test]
    fn the_tool_grid_reflows_to_its_shape() {
        let column = ToolGrid::new(Rect::from_min_size(Pos2::ZERO, vec2(40.0, 900.0)), 20, true);
        assert_eq!(column.columns, 1);
        assert_eq!(column.buttons.len(), 20);
        let two = ToolGrid::new(Rect::from_min_size(Pos2::ZERO, vec2(72.0, 900.0)), 20, true);
        assert_eq!(two.columns, 2);
        let row = ToolGrid::new(Rect::from_min_size(Pos2::ZERO, vec2(900.0, 40.0)), 20, true);
        assert_eq!(row.buttons.len(), 20);
        assert!(
            row.buttons
                .iter()
                .all(|(_, rect)| rect.top() == row.buttons[0].1.top())
        );
        // The chips never lie over a button, and a short palette shows a
        // "more" button instead of cutting one off.
        for grid in [&column, &two, &row] {
            let chips = grid.chips.expect("room for the chips");
            assert!(
                grid.buttons
                    .iter()
                    .all(|(_, rect)| !rect.intersects(chips.shrink(0.5)))
            );
        }
        // A row only a button high, as the top row beside the command bar.
        let thin = ToolGrid::new(Rect::from_min_size(Pos2::ZERO, vec2(400.0, 32.0)), 20, true);
        assert!(!thin.buttons.is_empty() && thin.more.is_some());
        assert!(thin.buttons.iter().all(|(_, rect)| rect.bottom() <= 32.0));
        let short = ToolGrid::new(Rect::from_min_size(Pos2::ZERO, vec2(40.0, 300.0)), 20, true);
        assert!(short.more.is_some());
        let chips = short.chips.expect("the chips keep their place");
        assert!(chips.bottom() <= 300.0);
        assert!(short.buttons.iter().all(|(_, rect)| rect.bottom() <= 300.0));
    }

    #[test]
    fn every_slot_has_an_icon_of_the_set_and_a_tip() {
        let toolbox = crate::tools::Toolbox::default();
        for slot in toolbox.slots() {
            let icon = slot_wm_icon(slot);
            assert!(sue_wm::icons::Icon::from_name(icon.name()).is_some());
            assert!(!slot_tip(slot).is_empty());
        }
        let liquify = toolbox
            .slots()
            .iter()
            .find(|slot| slot.name == "Liquify")
            .expect("Liquify is a tool");
        assert_eq!(slot_wm_icon(liquify), WmIcon::ToolLiquify);
    }
}
