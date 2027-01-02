//! The Object tool edits the border of the picked panels, including
//! panels that share the same frame folder.

use crate::{
    brush::AntiAlias,
    color, doc,
    manga::{
        self,
        style::{self, Style},
    },
    studio::SuePaint,
};
use egui::{Id, Ui};
use sue_wm::{
    AppletContext, Theme,
    ui::{Density, dropdown, heading, number_field, property_grid, text_field},
};

impl SuePaint {
    pub(in crate::panels::tool_property) fn frame_line_properties(
        &mut self,
        ui: &mut Ui,
        cx: &mut AppletContext<'_>,
        theme: &Theme,
    ) -> bool {
        if self.toolbox.current().mode != 0 {
            return false;
        }
        let arena = &cx.world.arena;
        let Some(layer) = self.layer() else {
            return false;
        };
        let Ok(source) = arena.get_by_id(layer) else {
            return false;
        };
        if source.class() != manga::FRAME {
            return false;
        }
        let Some((_, picked)) = self.picked_panels(arena) else {
            return false;
        };
        let Some(&first) = picked.first() else {
            return false;
        };
        let before = style::read(source, first + 1)[first];
        ui.spacing_mut().item_spacing.y = Density::of(ui).gap();
        heading(ui, &tr!("frame-border"), theme);
        let alignment = [tr!("none"), tr!("all"), tr!("frame-horizontal-adjacent")];
        let mut index = usize::from(self.frame_alignment);
        let label = tr!("frame-keep-gutters");
        ui.label(&label);
        if dropdown("sue-paint-frame-alignment", &mut index, &alignment)
            .label(&label)
            .width(ui.available_width())
            .show(ui, theme)
            .changed()
        {
            self.frame_alignment = index as u8;
        }
        if let Err(reason) = self.drawable(arena) {
            crate::dialogs::note(ui, &reason, theme);
            return true;
        }
        if let Some(picture) = self.picture() {
            let parents = doc::folders_around(arena, layer);
            if !parents.is_empty()
                && let Some(parent) = doc::layers(arena, picture)
                    .into_iter()
                    .find(|info| parents.contains(&info.id) && (info.locked || !info.style.visible))
            {
                let reason = if parent.locked {
                    tr!("is-locked", name = parent.name)
                } else {
                    tr!("is-hidden", name = parent.name)
                };
                crate::dialogs::note(ui, &reason, theme);
                return true;
            }
        }
        // Keep a dragged field's draft in its widget until release. A
        // drag makes one undo step and one redraw of the full-size layer.
        let key = Id::unique(("sue-paint-frame-style", layer, &picked));
        let mut line = ui
            .data(|data| data.get_temp::<Style>(key))
            .unwrap_or(before);
        line_rows(ui, key, &mut line, theme);
        if line != before && ui.input(|input| input.pointer.any_down()) {
            ui.data_mut(|data| data.insert_temp(key, line));
        } else {
            ui.data_mut(|data| data.remove::<Style>(key));
            if line != before {
                self.change_frame_style(cx, layer, &picked, before, line);
            }
        }
        true
    }
}

fn line_rows(ui: &mut Ui, key: Id, line: &mut Style, theme: &Theme) {
    let label = tr!("brush-size-2");
    let mut width = f64::from(line.width);
    let row = property_grid().row(ui, theme, &label);
    if number_field("sue-paint-frame-width", &mut width)
        .range(0.0..=200.0)
        .decimals(1)
        .suffix(&tr!("px"))
        .label(&label)
        .show_at(ui, row.field(), theme)
        .changed()
    {
        line.width = width as f32;
    }
    let label = tr!("anti-aliasing");
    let row = property_grid().row(ui, theme, &label);
    let levels = AntiAlias::ALL;
    let mut level = levels
        .iter()
        .enumerate()
        .min_by(|(_, a), (_, b)| {
            (a.edge() - line.edge)
                .abs()
                .total_cmp(&(b.edge() - line.edge).abs())
        })
        .map_or(0, |(index, _)| index);
    if dropdown(
        "sue-paint-frame-antialias",
        &mut level,
        &levels.map(AntiAlias::label),
    )
    .label(&label)
    .show_at(ui, row.field(), theme)
    .changed()
    {
        line.edge = levels[level].edge();
    }
    let label = tr!("line-color");
    ui.horizontal(|ui| {
        super::super::name_cell(ui, &label, theme);
        let [r, g, b] = line.color;
        let mut rgba = [r, g, b, 255];
        let pick = sue_wm::color_button(ui, "sue-paint-frame-color", &mut rgba, false, theme);
        if pick.changed || pick.released {
            line.color = [rgba[0], rgba[1], rgba[2]];
        }
        let mut hex = ui
            .data(|data| data.get_temp::<String>(key))
            .unwrap_or_else(|| color::hex(line.color));
        let field = text_field("sue-paint-frame-color-hex", &mut hex)
            .label(&tr!("hex-code-of", name = label))
            .width(ui.available_width())
            .show(ui, theme);
        if field.changed()
            && let Some(rgb) = color::parse_hex(&hex)
        {
            line.color = rgb;
        }
        if field.has_focus() {
            ui.data_mut(|data| data.insert_temp(key, hex));
        } else {
            ui.data_mut(|data| data.remove::<String>(key));
        }
    });
}
