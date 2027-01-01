//! Tool Property for picked lines of an endless canvas (the Object tool):
//! their colors, width, opacity and brush, and whether they get thicker
//! with the box round them. As on a vector layer a change shows on the
//! lines while its control is dragged and is kept as one step when it is
//! let go.

use std::sync::Arc;

use egui::Ui;
use sue_picture::endless::restyle::Restyle;
use sue_wm::Theme;
use sue_wm::ui::{Density, Tip, checkbox, dropdown, heading, slider, text_field, tooltip};

use super::lines::{SHAPES_FROM, row_label};
use crate::canvas::engine::brush_of;
use crate::dialogs::note;
use crate::studio::SuePaint;

/// What a control asks for, and whether it is let go.
type Asked = Option<(Restyle, bool)>;

impl SuePaint {
    /// The Object tool's rows on an endless canvas: the picked lines'
    /// settings, or how to pick them. `false` when it is another tool or
    /// another kind of picture.
    pub(super) fn endless_line_properties(
        &mut self,
        ui: &mut Ui,
        arena: &sue_core::Arena,
        theme: &Theme,
    ) -> bool {
        let sub = self.toolbox.current();
        if sub.tool != crate::tools::Tool::Operation || sub.mode != 0 || !self.endless(arena) {
            return false;
        }
        heading(ui, &tr!("editing-vector"), theme);
        let caption = |ui: &mut Ui, text: String| {
            ui.label(
                egui::RichText::new(text)
                    .font(theme.text_font(sue_wm::ui::TextRole::Caption))
                    .color(theme.text_muted()),
            );
        };
        let wide = |ui: &mut Ui, id: &str, name: &str, on: &mut bool, hint: Option<&str>| {
            // As wide as the palette, a long name cut short in a narrow
            // one.
            let (place, _) = ui.allocate_exact_size(
                egui::vec2(ui.available_width(), Density::of(ui).row()),
                egui::Sense::hover(),
            );
            let response = checkbox(id, name, *on).show_at(ui, place, theme);
            if response.clicked() {
                *on = !*on;
            }
            let tip = Tip::new(name);
            let tip = hint.map_or(tip, |hint| Tip::new(name).help(hint));
            tooltip(response, &tip, theme);
        };
        wide(
            ui,
            "sue-paint-lines-thicken",
            &tr!("adjust-line-thickness-when-scaling"),
            &mut self.line_thicken,
            None,
        );
        let Some(look) = self.endless_picked_look() else {
            caption(ui, tr!("endless-object-hint"));
            return true;
        };
        caption(ui, tr!("lines-picked", count = look.count));
        if let Err(reason) = self.drawable(arena) {
            note(ui, &reason, theme);
            return true;
        }
        let mut asked: Asked = None;
        let colors = [
            Some((tr!("main-color"), look.color)),
            look.sub.map(|sub| (tr!("sub-color"), sub)),
        ];
        for (slot, color) in colors.into_iter().enumerate() {
            let Some((name, color)) = color else {
                continue;
            };
            if let Some((color, keep)) = self.endless_color_row(ui, slot, &name, color, theme) {
                let restyle = if slot == 0 {
                    Restyle {
                        main: Some(color),
                        ..Restyle::default()
                    }
                } else {
                    Restyle {
                        sub: Some(color),
                        ..Restyle::default()
                    }
                };
                asked = Some((restyle, keep));
            }
        }
        let name = tr!("use-drawing-color");
        let button = sue_wm::ui::button("sue-paint-lines-drawing-color", &name).show(ui, theme);
        let hint = tr!("use-drawing-color-hint");
        let tip = Tip::new(&name).help(&hint);
        if tooltip(button, &tip, theme).clicked() {
            let restyle = Restyle {
                main: Some(crate::color::unit(self.drawing_color())),
                ..Restyle::default()
            };
            asked = Some((restyle, true));
        }
        if let Some(size) = look.size {
            let mut size = size.clamp(0.1, 2000.0);
            let label = tr!("brush-size");
            let row = sue_wm::ui::property_grid().row(ui, theme, &label);
            let response = slider("sue-paint-lines-size", &mut size, 0.5..=200.0)
                .name(&label)
                .logarithmic()
                .decimals(1)
                .suffix(&tr!("px"))
                .show_at(ui, row.field(), theme);
            if (response.changed() || response.drag_stopped())
                && let Some(size) = self.endless_size(size, self.line_ratio && look.count > 1)
            {
                let restyle = Restyle {
                    size: Some(size),
                    ..Restyle::default()
                };
                asked = Some((restyle, !response.dragged()));
            }
            tooltip(
                response,
                &Tip::new(&label).help(&tr!("endless-brush-size-hint")),
                theme,
            );
            if look.count > 1 {
                wide(
                    ui,
                    "sue-paint-lines-ratio",
                    &tr!("endless-in-proportion"),
                    &mut self.line_ratio,
                    Some(&tr!("endless-in-proportion-hint")),
                );
            }
        }
        let mut percent = f64::from(look.opacity) * 100.0;
        let label = tr!("opacity");
        let row = sue_wm::ui::property_grid().row(ui, theme, &label);
        let response = slider("sue-paint-lines-opacity", &mut percent, 0.0..=100.0)
            .name(&label)
            .decimals(0)
            .suffix(&tr!("percent"))
            .show_at(ui, row.field(), theme);
        if response.changed() || response.drag_stopped() {
            let restyle = Restyle {
                opacity: Some((percent / 100.0) as f32),
                ..Restyle::default()
            };
            asked = Some((restyle, !response.dragged()));
        }
        tooltip(response, &Tip::new(&label), theme);
        if look.size.is_some()
            && let Some(brush) = self.endless_brush_row(ui, look.brush.as_deref(), theme)
        {
            asked = Some((brush, true));
        }
        if let Some((restyle, keep)) = asked {
            self.endless_restyle(restyle, keep);
        }
        true
    }

    /// The row of one color: a swatch with the wheel, and the hex code.
    /// The color asked for and whether it is to be kept.
    fn endless_color_row(
        &mut self,
        ui: &mut Ui,
        slot: usize,
        name: &str,
        color: [f32; 3],
        theme: &Theme,
    ) -> Option<([f32; 3], bool)> {
        let rgb = color.map(|value| (value.clamp(0.0, 1.0) * 255.0).round() as u8);
        // The code follows the lines unless it is being typed.
        let kept = egui::Id::unique(("sue-paint-lines-hex-field", slot));
        let typing = ui
            .data(|data| data.get_temp::<egui::Id>(kept))
            .is_some_and(|id| ui.memory(|memory| memory.has_focus(id)));
        if !typing && crate::color::parse_hex(&self.line_hex[slot]) != Some(rgb) {
            self.line_hex[slot] = crate::color::hex(rgb);
        }
        let mut asked = None;
        ui.horizontal(|ui| {
            row_label(ui, name, theme);
            let mut rgba = [rgb[0], rgb[1], rgb[2], 255];
            let id = ("sue-paint-lines-color", slot);
            let pick = sue_wm::color_button(ui, id, &mut rgba, false, theme);
            if pick.changed || pick.released {
                let color = crate::color::unit([rgba[0], rgba[1], rgba[2]]);
                asked = Some((color, !pick.dragging));
            }
            let label = tr!("hex-code-of", name = name.to_owned());
            let field = text_field(("sue-paint-lines-hex", slot), &mut self.line_hex[slot])
                .label(&label)
                .show(ui, theme);
            ui.data_mut(|data| data.insert_temp(kept, field.id));
            // A whole code recolors the lines at once, as typed.
            if field.changed()
                && let Some(code) = crate::color::parse_hex(&self.line_hex[slot])
                && code != rgb
            {
                asked = Some((crate::color::unit(code), true));
            }
            tooltip(field, &Tip::new(&label).help(&tr!("hex-code-hint")), theme);
        });
        asked
    }

    /// The brush of a pen, pencil, brush or airbrush sub tool for the
    /// picked lines, `now` being the name of the one the first has.
    fn endless_brush_row(&self, ui: &mut Ui, now: Option<&str>, theme: &Theme) -> Option<Restyle> {
        let subs: Vec<_> = SHAPES_FROM
            .iter()
            .flat_map(|tool| self.toolbox.subs(*tool).iter())
            .filter(|sub| !sub.tip.eraser && sub.brush_rows.pixel.is_none())
            .collect();
        let mut names = vec![tr!("brush-shape-as-drawn")];
        names.extend(subs.iter().map(|sub| crate::localize(&sub.name)));
        let mut chosen = now
            .and_then(|now| subs.iter().position(|sub| sub.name == now))
            .map_or(0, |at| at + 1);
        let was = chosen;
        let mut asked = None;
        ui.horizontal(|ui| {
            row_label(ui, &tr!("brush-shape"), theme);
            let response = dropdown("sue-paint-lines-shape", &mut chosen, &names)
                .label(&tr!("brush-shape"))
                .show(ui, theme);
            if response.changed()
                && chosen != was
                && let Some(sub) = chosen.checked_sub(1).and_then(|at| subs.get(at))
                && let Some(brush) = brush_of(sub, false, false)
            {
                asked = Some(Restyle {
                    brush: Some(Arc::new(brush)),
                    ..Restyle::default()
                });
            }
            tooltip(
                response,
                &Tip::new(&tr!("brush-shape")).help(&tr!("brush-shape-hint")),
                theme,
            );
        });
        asked
    }
}
