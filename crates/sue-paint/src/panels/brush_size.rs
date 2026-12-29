//! The brush size palette and the brush size sliders column.

use egui::{Align2, Id, Rect, Sense, Stroke, Ui, pos2};
use sue_wm::Theme;
use sue_wm::ui::{Radius, ScrollView, Space};

use crate::dock::Palette;
use crate::panels::{child, header, tall_slider};
use crate::studio::SuePaint;
use crate::tools::Tool;

/// Brush Size's sizes, Clip Studio Paint's steps from a hair to a broom.
const SIZES: [f32; 40] = [
    0.7, 1.0, 1.5, 2.0, 2.5, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 10.0, 12.0, 15.0, 17.0, 20.0, 25.0,
    30.0, 40.0, 50.0, 60.0, 70.0, 80.0, 100.0, 120.0, 150.0, 170.0, 200.0, 250.0, 300.0, 400.0,
    500.0, 600.0, 700.0, 800.0, 1000.0, 1200.0, 1500.0, 1700.0, 2000.0,
];

/// A cell of the Brush Size grid: a dot over its number.
const CELL: egui::Vec2 = egui::Vec2::new(32.0, 40.0);

/// A size as Brush Size writes it under its dot.
fn size_text(size: f32) -> String {
    if size.fract() == 0.0 {
        format!("{size:.0}")
    } else {
        format!("{size}")
    }
}

impl SuePaint {
    /// `true` when the tool out has a brush size these palettes set: the
    /// tools that paint, Fill, Gradient, Blend and the selection pens.
    pub(crate) fn has_brush_size(&self) -> bool {
        let sub = self.toolbox.current();
        let tool = sub.tool;
        tool.paints()
            || matches!(tool, Tool::Fill | Tool::Gradient | Tool::Blend)
            || (tool == Tool::Select && sub.mode >= 4)
    }

    /// Brush Size: Clip Studio Paint's grid of sizes, each a dot of its
    /// size (up to the cell) over its number; a click takes it. A locked
    /// sub tool shows its size and takes none.
    pub(super) fn brush_size_grid(&mut self, ui: &mut Ui, body: Rect, theme: &Theme) {
        // Without a brush size the dock gives the room away
        // (`dock::give_room_away`) and nothing is drawn.
        if !self.has_brush_size() || !body.is_positive() {
            return;
        }
        // Keep the dots and their numbers together. Let a short grid
        // use square cells when it would otherwise lose a whole row.
        let minimum = if self.on_touch_sheet(ui) {
            sue_wm::ui::Density::Touch.control_height()
        } else {
            CELL.x
        };
        let rows = (body.height() / minimum).floor().max(1.0);
        let height = (body.height() / rows).clamp(minimum, CELL.y.max(minimum));
        let cell = egui::vec2(minimum, height);
        let view = Rect::from_min_size(
            body.min,
            egui::vec2(body.width(), (height * rows).min(body.height())),
        );
        let mut inner = child(ui, view, "size-grid");
        ScrollView::vertical("sue-paint-brush-sizes")
            .min_scrolled_height(0.0)
            .fades(false)
            .always_bars(true)
            .on(theme.panel)
            .show(&mut inner, theme, |ui| self.size_cells(ui, cell, theme));
    }

    fn size_cells(&mut self, ui: &mut Ui, cell: egui::Vec2, theme: &Theme) {
        let locked = self.toolbox.current().locked;
        let columns = ((ui.available_width() / cell.x).floor() as usize).max(1);
        let high = SIZES.len().div_ceil(columns) as f32 * cell.y;
        let (body, _) =
            ui.allocate_exact_size(egui::vec2(ui.available_width(), high), Sense::hover());
        let left = body.left() + ((body.width() - columns as f32 * cell.x) / 2.0).max(0.0);
        let now = self.toolbox.current().tip.size;
        let mut take = None;
        let painter = ui.painter();
        for (index, size) in SIZES.iter().enumerate() {
            let (row, column) = (index / columns, index % columns);
            // Keep equal hit targets. Snapping the edges to device pixels
            // can make adjacent 44-point buttons alternately wider and
            // narrower on a fractional scale. Only snap the artwork.
            let target = Rect::from_min_size(
                pos2(
                    left + column as f32 * cell.x,
                    body.top() + row as f32 * cell.y,
                ),
                cell,
            );
            let rect = sue_wm::ui::snap_rect(target);
            if !ui.is_rect_visible(target) {
                continue;
            }
            let response = ui.interact(
                target,
                super::panel_id(ui, Id::unique(("sue-paint-size-cell", index))),
                if locked {
                    Sense::hover()
                } else {
                    Sense::click()
                },
            );
            let name = tr!("brush-size-of", size = size_text(*size));
            let chosen = (now - size).abs() < 0.01;
            response.widget_info(|| {
                egui::WidgetInfo::selected(egui::Role::ListItem, !locked, chosen, &name)
            });
            let radius = theme.radius(Radius::Md);
            let fill = if chosen {
                Some(theme.fill_selected())
            } else if response.hovered() && !locked {
                Some(theme.fill_hover())
            } else {
                None
            };
            if let Some(fill) = fill {
                painter.rect_filled(rect, radius, fill);
            }
            // The dot centered in the cell above its number, which sits
            // on the cell's bottom.
            let number = theme.space(Space::P12);
            let dot = Rect::from_min_max(rect.min, pos2(rect.right(), rect.bottom() - number))
                .shrink(theme.space(Space::P4));
            // Sizes up to 30 grow; larger ones fill the cell.
            let extent = (size / 30.0).clamp(0.0, 1.0).sqrt() * dot.height().min(dot.width()) * 0.5;
            painter.circle_filled(dot.center(), extent.max(0.8), theme.text);
            painter.text(
                pos2(rect.center().x, rect.bottom() - theme.space(Space::P2)),
                Align2::CENTER_BOTTOM,
                size_text(*size),
                egui::FontId::proportional(sue_wm::ui::MIN_TEXT_SIZE),
                // The chosen size reads on its fill in every preset.
                if chosen {
                    theme.text
                } else {
                    fill.map_or_else(|| theme.text_muted(), |fill| theme.text_muted_on(fill))
                },
            );
            sue_wm::ui::focus_ring(ui, &response, radius, theme);
            if response.clicked() {
                take = Some(*size);
            }
        }
        if let Some(size) = take
            && let Some(sub) = self.toolbox.settings_mut()
        {
            sub.tip.size = size;
        }
    }

    /// Clip Studio Paint's Tool Sliders: the brush size and opacity as two
    /// tall sliders side by side, their values above them.
    pub(crate) fn size_column(&mut self, ui: &mut Ui, rect: Rect, theme: &Theme) {
        ui.painter()
            .rect_filled(rect, egui::CornerRadius::ZERO, theme.panel);
        ui.painter()
            .vline(rect.right(), rect.y_range(), theme.hairline());
        let (body, _) = header(
            ui,
            rect,
            &[(tr!("tool-sliders"), Palette::BrushSize.symbol(), true)],
            0,
            theme,
        );
        if !self.has_brush_size() {
            return;
        }
        let locked = self.toolbox.current().locked;
        let tip = self.toolbox.current().tip;
        let half = body.width() / 2.0;
        let label = theme.space(Space::P32) - theme.space(Space::P2);
        let lanes = [
            Rect::from_min_max(body.min, pos2(body.left() + half, body.bottom())),
            Rect::from_min_max(pos2(body.left() + half, body.top()), body.max),
        ];
        let disc_side = theme.space(Space::P24) + theme.space(Space::P2);
        let value_font = egui::FontId::proportional(sue_wm::ui::BRUSH_SIZE_NUMBER);
        // Size, from small at the bottom to large at the top, its value in
        // a disc as Clip Studio Paint shows it.
        let (low, high) = (0.5_f32.ln(), 1000.0_f32.ln());
        let disc = pos2(lanes[0].center().x, lanes[0].top() + label / 2.0);
        let plate = |at: egui::Pos2| Rect::from_center_size(at, egui::Vec2::splat(disc_side));
        ui.painter().rect(
            plate(disc),
            theme.radius(Radius::Md),
            theme.surface(3),
            Stroke::new(theme.hairline().width, theme.border),
            egui::StrokeKind::Inside,
        );
        ui.painter().text(
            disc,
            Align2::CENTER_CENTER,
            format!("{:.1}\npx", tip.size),
            value_font.clone(),
            theme.text,
        );
        let at = (tip.size.max(0.5).ln() - low) / (high - low);
        let size = tall_slider(ui, lanes[0], label, at, false, "sue-paint-tool-size", theme)
            .map(|t| (low + t * (high - low)).exp());
        // Opacity, its value in a disc as Clip Studio Paint shows it.
        let disc = pos2(lanes[1].center().x, lanes[1].top() + label / 2.0);
        ui.painter()
            .rect_filled(plate(disc), theme.radius(Radius::Md), theme.text);
        ui.painter().text(
            disc,
            Align2::CENTER_CENTER,
            format!("{:.0}\n%", tip.opacity * 100.0),
            value_font,
            theme.panel,
        );
        let opacity = tall_slider(
            ui,
            lanes[1],
            label,
            tip.opacity,
            true,
            "sue-paint-tool-opacity",
            theme,
        );
        if locked {
            return;
        }
        if let Some(sub) = self.toolbox.settings_mut() {
            if let Some(size) = size {
                sub.tip.size = size;
            }
            if let Some(opacity) = opacity {
                sub.tip.opacity = opacity;
            }
        }
    }
}
