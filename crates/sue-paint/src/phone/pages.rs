//! The palettes on a phone have page buttons rather than draggable dock
//! tabs. The body underneath owns its scrolling. Page choices here do
//! not tear off a desktop palette or change a saved workspace.

use egui::{Context, Id, Rect, Ui, pos2, vec2};
use sue_wm::icons::Icon;
use sue_wm::ui::{self, Density, Space};
use sue_wm::{AppletContext, Theme};

use super::Sheet;
use crate::panels::child;
use crate::studio::SuePaint;

fn page_id(sheet: Sheet) -> Id {
    Id::unique(("sue-paint-touch-page", sheet))
}

pub(super) fn reset(ctx: &Context, sheet: Sheet) {
    ctx.data_mut(|data| data.remove::<usize>(page_id(sheet)));
}

fn choices(sheet: Sheet) -> Vec<(Icon, String)> {
    match sheet {
        Sheet::Layers => vec![
            (Icon::Layers, tr!("layers-3")),
            (Icon::More, tr!("phone-actions")),
            (Icon::LayerProperty, tr!("phone-properties")),
            (Icon::History, tr!("history")),
            (Icon::Cel, tr!("phone-cels")),
        ],
        Sheet::Color => vec![
            (Icon::PaletteColorWheel, tr!("phone-wheel")),
            (Icon::PaletteColorSliders, tr!("phone-sliders")),
            (Icon::PaletteColorSet, tr!("phone-swatches")),
            (Icon::PaletteColorHistory, tr!("history")),
            (Icon::PaletteIntermediate, tr!("phone-mix")),
            (Icon::PaletteApproximate, tr!("phone-shades")),
        ],
        Sheet::ToolSettings => vec![
            (Icon::PaletteSubTools, tr!("phone-presets")),
            (Icon::PaletteToolProperty, tr!("phone-settings")),
            (Icon::PaletteBrushSize, tr!("phone-size")),
            (Icon::Wrench, tr!("phone-detail")),
        ],
        _ => Vec::new(),
    }
}

fn page(ctx: &Context, sheet: Sheet) -> usize {
    ctx.data(|data| data.get_temp::<usize>(page_id(sheet)))
        .unwrap_or(0)
}

fn tab_rect(row: Rect, gap: f32, index: usize, count: usize) -> Rect {
    let width = (row.width() - gap * (count - 1) as f32) / count as f32;
    let left = row.left() + index as f32 * (width + gap);
    Rect::from_min_size(pos2(left, row.top()), vec2(width, row.height()))
}

/// Try icon and title, then the title, then a full-size symbol. The
/// current page is also named in the sheet heading on a narrow display.
fn tabs(
    ui: &mut Ui,
    body: Rect,
    sheet: Sheet,
    selected: usize,
    simple: bool,
    theme: &Theme,
) -> (Rect, usize) {
    let actions = choices(sheet);
    let gap = theme.space(Space::P4);
    let height = Density::Touch.control_height()
        + if simple && body.height() >= 270. {
            theme.space(Space::P8)
        } else if simple && body.height() >= 240. {
            theme.space(Space::P4)
        } else {
            0.
        };
    let row = Rect::from_min_size(body.min, vec2(body.width(), height));
    let mut chosen = selected.min(actions.len().saturating_sub(1));
    let all_labels = !simple
        && actions.iter().enumerate().all(|(index, (_, name))| {
            ui::toggle_button(("phone-tab", sheet, index), name, false)
                .size(ui.painter(), theme, Density::Touch)
                .x
                <= tab_rect(row, gap, index, actions.len()).width()
        });
    for (index, (icon, name)) in actions.iter().enumerate() {
        let rect = tab_rect(row, gap, index, actions.len());
        let id = ("phone-tab", sheet, index);
        let button = ui::toggle_button(id, name, index == selected);
        let response = if simple {
            ui::icon_button(id, *icon, name)
                .min_icon_size(theme.space(Space::P24))
                .strong_caption(name)
                .selected(index == selected)
                .show_at(ui, rect, theme)
        } else if all_labels {
            let both = ui::toggle_button(id, name, index == selected).icon(*icon);
            if both.size(ui.painter(), theme, Density::Touch).x <= rect.width()
                && rect.width() >= 112.0
            {
                both.show_at(ui, rect, theme)
            } else {
                button.show_at(ui, rect, theme)
            }
        } else {
            ui::icon_button(id, *icon, name)
                .selected(index == selected)
                .show_at(ui, rect, theme)
        };
        if response.clicked() {
            chosen = index;
        }
    }
    (
        Rect::from_min_max(pos2(body.left(), row.bottom() + gap), body.max),
        chosen,
    )
}

impl SuePaint {
    pub(super) fn page_title(&self, ctx: &Context, sheet: Sheet) -> String {
        let title = sheet.title();
        let selected = if sheet == Sheet::ToolSettings {
            usize::from(self.tool_tab)
        } else {
            page(ctx, sheet)
        };
        if let Some((_, label)) = choices(sheet).get(selected)
            && label != &title
        {
            return tr!("phone-active-page", title = title, page = label);
        }
        title
    }

    pub(super) fn touch_pages(
        &mut self,
        ui: &mut Ui,
        body: Rect,
        sheet: Sheet,
        cx: &mut AppletContext<'_>,
        theme: &Theme,
    ) {
        let selected = if sheet == Sheet::ToolSettings {
            usize::from(self.tool_tab)
        } else {
            page(ui.ctx(), sheet)
        };
        let (body, chosen) = tabs(ui, body, sheet, selected, self.simple_sheet(cx), theme);
        if !body.is_positive() {
            return;
        }
        if sheet == Sheet::ToolSettings {
            self.tool_tab = chosen as u8;
            match chosen {
                3 => self.touch_detail(ui, body, cx, theme),
                2 if !self.has_brush_size() => {
                    let mut inner = child(ui, body, "touch-no-size");
                    crate::dialogs::note(&mut inner, &tr!("phone-no-size"), theme);
                    if ui::button("phone-open-settings", &tr!("phone-open-settings"))
                        .full_width()
                        .show(&mut inner, theme)
                        .clicked()
                    {
                        self.tool_tab = 1;
                    }
                }
                _ => self.tool_panel_body(ui, body, cx, theme),
            }
            return;
        }
        if chosen != selected {
            ui.data_mut(|data| data.insert_temp(page_id(sheet), chosen));
        }
        let mut inner = child(ui, body, "touch-palette-body");
        match (sheet, chosen) {
            (Sheet::Layers, 0) => self.touch_layer_list(&mut inner, body, cx, theme),
            (Sheet::Layers, 1) => {
                if self.touch_layer_actions(&mut inner, body, cx, theme) {
                    reset(ui.ctx(), sheet);
                }
            }
            (Sheet::Layers, 2) => {
                let current = self.layer_info(&cx.world.arena);
                self.layer_property(&mut inner, current.as_ref(), cx, theme);
            }
            (Sheet::Layers, 3) => self.history_tab(&mut inner, body, cx, theme),
            (Sheet::Layers, 4) => self.cels_tab(&mut inner, body, cx, theme),
            (Sheet::Color, 0) => self.color_wheel(&mut inner, body, theme),
            (Sheet::Color, 1) => self.color_sliders(&mut inner, theme),
            (Sheet::Color, 2 | 3) => {
                let previous = std::mem::replace(&mut self.set_tab, (chosen - 2) as u8);
                self.color_set_body(&mut inner, body, cx, theme);
                self.set_tab = previous;
            }
            (Sheet::Color, 4) => self.intermediate_colors(&mut inner, body, theme),
            (Sheet::Color, 5) => self.touch_shades(&mut inner, body, cx, theme),
            _ => {}
        }
    }

    /// Colors to shade with: those near the drawing color, or the ramp of
    /// one. A seventh page would leave the buttons too small to press.
    fn touch_shades(&mut self, ui: &mut Ui, body: Rect, cx: &mut AppletContext<'_>, theme: &Theme) {
        let names = [tr!("phone-nearby"), tr!("ramp-name")];
        let ramp = self.color_ui.ramp.on_phone;
        let picked = ui::segmented("phone-shades", &names, Some(usize::from(ramp)))
            .full_width()
            .show(ui, theme)
            .picked;
        let ramp = picked.map_or(ramp, |index| index == 1);
        self.color_ui.ramp.on_phone = ramp;
        let top = ui.min_rect().bottom() + theme.space(Space::P8);
        let body = Rect::from_min_max(pos2(body.left(), top.min(body.bottom())), body.max);
        if ramp {
            self.ramp_panel(ui, body, cx, theme);
        } else {
            self.approximate_colors(ui, body, theme);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mobile_sheet_touch_pages_fit_small_phones_and_tablets() {
        for width in [320.0, 375.0, 640.0, 820.0, 1180.0] {
            let row =
                Rect::from_min_size(egui::Pos2::ZERO, vec2(f32::min(width, 752.0) - 18.0, 44.0));
            for sheet in [Sheet::Layers, Sheet::ToolSettings, Sheet::Color] {
                let count = choices(sheet).len();
                for index in 0..count {
                    let rect = tab_rect(row, 4.0, index, count);
                    assert!(rect.width() >= 44.0 && rect.height() >= 44.0);
                    assert!(rect.right() <= row.right() + 0.01);
                }
            }
        }
    }
}
