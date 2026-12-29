//! The strip belongs to the safe page rectangle. It never floats over a stroke.

use egui::{Align2, Rect, Role, Sense, Ui, Vec2, WidgetInfo, pos2, vec2};
use sue_wm::Theme;
use sue_wm::icons::{self, Icon, IconStyle};
use sue_wm::ui::{self, Radius, TextRole, Tip};

use crate::phone::Sheet;
use crate::studio::SuePaint;
use crate::studio_mode::tool_glyph;
use crate::tools::Tool;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Key {
    Brush,
    Eraser,
    Size,
    Color,
    Layers,
    More,
}

const ROW: [Key; 6] = [
    Key::Brush,
    Key::Eraser,
    Key::Size,
    Key::Color,
    Key::Layers,
    Key::More,
];

// Fifty points still give a finger 45 pixels at the default 0.9 scale.
const TARGET: f32 = 50.0;
const SLIDERS: f32 = 304.0;

pub(super) fn shows_more(width: f32) -> bool {
    width >= TARGET * ROW.len() as f32
}

pub(super) struct Layout {
    pub canvas: Rect,
    pub band: Rect,
    pub sliders: Option<Rect>,
    slots: [Option<Rect>; ROW.len()],
}

impl Layout {
    pub(super) fn new(full: Rect, sliders: bool) -> Self {
        let width = full.width();
        // More moves into the header. Size also lives on the third
        // tab of Tool Property. Give up these shortcuts first at high zoom.
        let count = if shows_more(width) {
            ROW.len()
        } else {
            ((width / TARGET) as usize).clamp(4, ROW.len() - 1)
        };
        let inline =
            sliders && full.height() >= 125.0 && width >= TARGET * ROW.len() as f32 + SLIDERS;
        let above = sliders && !inline && width >= 236.0 && full.height() >= width.max(460.0);
        let row: f32 = if full.height() < 440.0 { 60.0 } else { 72.0 };
        let row = row.min(full.height().max(0.0) * 0.4);
        let top = full.bottom() - row;
        let mut band = full;
        band.min.y = top - if above { 56.0 } else { 0.0 };
        let mut canvas = full;
        canvas.max.y = band.top();
        let cell = if inline {
            ((width - SLIDERS) / count as f32)
                .min(width * 0.09)
                .clamp(TARGET, 96.0)
        } else {
            (width / count as f32).clamp(0.0, 108.0)
        };
        let buttons = cell * count as f32;
        let middle = if inline {
            (width - buttons).min(580.0)
        } else {
            0.0
        };
        let sliders = if inline {
            Some(Rect::from_center_size(band.center(), vec2(middle, row)))
        } else if above {
            Some(Rect::from_min_max(band.min, pos2(band.right(), top)))
        } else {
            None
        };
        let mut x = full.center().x - (buttons + middle) * 0.5;
        let slots = ROW.map(|key| {
            if (key == Key::More && count < 6) || (key == Key::Size && count < 5) {
                return None;
            }
            if key == Key::Color {
                x += middle;
            }
            let rect = Rect::from_min_size(pos2(x, top), vec2(cell, row));
            x += cell;
            Some(rect)
        });
        Self {
            canvas,
            band,
            sliders,
            slots,
        }
    }

    pub(super) fn buttons(&self) -> impl Iterator<Item = (Key, Rect)> {
        ROW.into_iter()
            .zip(self.slots)
            .filter_map(|(key, rect)| Some((key, rect?)))
    }
}

enum Mark {
    Glyph(Icon),
    Diameter(String),
    Ink,
}

impl SuePaint {
    /// A preset dragged onto the tool palette has its own unkeyed slot.
    /// The ordinary tool shortcut would instead return to the keyed family.
    /// Remember the slot and its identity without copying brush data.
    fn strip_tool(&mut self, ui: &Ui, key: Key) {
        type Prior = (usize, String, String, Option<sue_core::EntityId>);
        let id = ui.scope_id().with("simple-prior-brush");
        let prior = ui.data_mut(|data| data.remove_temp::<Prior>(id));
        let tool = self.toolbox.tool();
        if tool == Tool::Eraser {
            if let Some((at, name, preset, shared)) = prior
                && let Some(slot) = self.toolbox.slots().get(at)
                && slot.key.is_none()
                && slot.name == name
                && let Some(sub) = slot.subs().get(slot.picked())
                && sub.tool == self.drawing_tool
                && sub.name == preset
                && sub.shared_brush.as_ref().map(|source| source.id) == shared
            {
                self.toolbox.pick_slot(at);
                return;
            }
        } else {
            let slot = self.toolbox.current_entry();
            if tool.paints() {
                self.drawing_tool = tool;
                if slot.key.is_none() {
                    let sub = self.toolbox.current();
                    let prior = (
                        self.toolbox.current_slot(),
                        slot.name.clone(),
                        sub.name.clone(),
                        sub.shared_brush.as_ref().map(|source| source.id),
                    );
                    ui.data_mut(|data| data.insert_temp(id, prior));
                }
            }
            if key == Key::Brush {
                self.toggle_sheet(if super::PENS.contains(&tool) {
                    Sheet::Pens
                } else {
                    Sheet::Tools
                });
                return;
            }
        }
        self.swap_eraser();
    }

    pub(super) fn paint_strip(&mut self, ui: &Ui, layout: &Layout, theme: &Theme) {
        let erasing = self.toolbox.tool() == Tool::Eraser;
        let brush = if erasing {
            self.drawing_tool
        } else {
            self.toolbox.tool()
        };
        for (key, rect) in layout.buttons() {
            if !rect.is_positive() {
                continue;
            }
            let active = match key {
                Key::Brush => !erasing,
                Key::Eraser => erasing,
                Key::Size => self.sheet == Some(Sheet::ToolSettings),
                Key::Color => self.sheet == Some(Sheet::Color),
                Key::Layers => self.sheet == Some(Sheet::Layers),
                Key::More => self.sheet == Some(Sheet::More),
            };
            let (mark, caption) = match key {
                Key::Brush
                    if !erasing && crate::panels::slot_is_liquify(self.toolbox.current_entry()) =>
                {
                    (
                        Mark::Glyph(Icon::ToolLiquify),
                        crate::localize(&self.toolbox.current_entry().name),
                    )
                }
                Key::Brush if !erasing && self.toolbox.current_entry().key.is_none() => (
                    Mark::Glyph(tool_glyph(brush)),
                    crate::localize(&self.toolbox.current_entry().name),
                ),
                Key::Brush => (Mark::Glyph(tool_glyph(brush)), brush.label()),
                Key::Eraser => (Mark::Glyph(Icon::ToolEraser), tr!("eraser")),
                Key::Size if layout.sliders.is_some() => {
                    (Mark::Glyph(Icon::PaletteBrushSize), tr!("phone-size"))
                }
                Key::Size if self.has_brush_size() => {
                    let size = self.toolbox.current().tip.size;
                    let label = format!("{size:.1}");
                    (
                        Mark::Diameter(label.trim_end_matches(".0").to_owned()),
                        tr!("size-2"),
                    )
                }
                Key::Size => (
                    Mark::Glyph(Icon::PaletteToolProperty),
                    tr!("phone-settings"),
                ),
                Key::Color => (Mark::Ink, tr!("color-2")),
                Key::Layers => (Mark::Glyph(Icon::Layers), tr!("layers-3")),
                Key::More => (Mark::Glyph(Icon::More), tr!("simple-more")),
            };
            let name = match &mark {
                Mark::Diameter(size) => tr!("simple-size-pixels", size = size),
                _ if key == Key::Size && layout.sliders.is_some() => {
                    let size = format!("{:.1}", self.toolbox.current().tip.size);
                    tr!("simple-size-pixels", size = size.trim_end_matches(".0"))
                }
                _ if key == Key::Brush && erasing => tr!("simple-return-tool", tool = &caption),
                _ if key == Key::Brush => tr!("simple-choose-tool", tool = &caption),
                _ => caption.clone(),
            };
            let response = ui.interact(
                rect,
                ui.scope_id().with(("paint-strip", key)),
                Sense::click(),
            );
            response
                .widget_info(|| WidgetInfo::selected(Role::Button, ui.is_enabled(), active, &name));
            let painter = ui.painter_at(rect);
            let pressed = response.is_pointer_button_down_on();
            let radius = theme.radius(Radius::Lg) * 2.;
            // The drawing tool gets a solid, high contrast face. The ink
            // sample and brush diameter share their caption's entire target.
            let solid = active && !pressed && matches!(key, Key::Brush | Key::Eraser);
            let ink = if solid { theme.void } else { theme.text };
            let fill = if solid {
                theme.text
            } else if pressed || active {
                theme.fill_selected()
            } else if response.hovered() {
                theme.fill_hover()
            } else {
                theme.panel
            };
            let face = rect.shrink(3.0);
            if face.is_positive() {
                painter.rect_filled(face, radius, fill);
            }
            let room = (rect.width() - 7.0).max(0.0);
            let line = |label: &str, role| {
                painter.layout_no_wrap(label.to_owned(), theme.text_font(role), ink)
            };
            let mut text = line(&caption, TextRole::Title);
            if text.size().x > room {
                text = line(&caption, TextRole::BodyStrong);
                if key == Key::Brush && text.size().x > room {
                    text = line(&brush.label(), TextRole::BodyStrong);
                    if text.size().x > room {
                        text = line(&tr!("bar-tools"), TextRole::BodyStrong);
                    }
                }
            }
            let mut image = rect.shrink(5.0);
            if text.size().x <= room && image.height() >= text.size().y + 22.0 {
                image.max.y -= text.size().y;
                let at = pos2(rect.center().x - text.size().x * 0.5, image.bottom());
                painter.galley(at, text, ink);
            }
            let side = image.width().min(image.height()).clamp(0.0, 36.0);
            let icon = Rect::from_center_size(image.center(), Vec2::splat(side));
            let style = if solid {
                IconStyle::Solid
            } else {
                IconStyle::Line
            };
            match mark {
                Mark::Glyph(id) => icons::paint_styled(&painter, icon, id, style, ink),
                Mark::Ink => {
                    self.paint_swatch(&painter, icon.expand(2.0), theme, response.hovered())
                }
                Mark::Diameter(label) => {
                    let role = if line(&label, TextRole::Heading).size().x > room {
                        TextRole::Title
                    } else {
                        TextRole::Heading
                    };
                    painter.text(
                        image.center(),
                        Align2::CENTER_CENTER,
                        label,
                        theme.text_font(role),
                        ink,
                    );
                }
            }
            ui::focus_ring(ui, &response, radius, theme);
            if ui::tooltip(response, &Tip::new(&name), theme).clicked() {
                match key {
                    Key::Brush | Key::Eraser => self.strip_tool(ui, key),
                    Key::Size => {
                        self.tool_tab = if self.has_brush_size() { 2 } else { 1 };
                        self.toggle_sheet(Sheet::ToolSettings);
                    }
                    Key::Color => self.toggle_sheet(Sheet::Color),
                    Key::Layers => self.toggle_sheet(Sheet::Layers),
                    Key::More => self.toggle_sheet(Sheet::More),
                }
            }
        }
    }
}
