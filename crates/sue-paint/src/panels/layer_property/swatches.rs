//! Fill links are opt-in. The same RGB values on other layers never
//! change when a project swatch is edited.

use egui::{RichText, Ui};
use sue_wm::{AppletContext, Theme};

use crate::doc::{self, swatches};
use crate::studio::{SuePaint, swatches::rgb};

impl SuePaint {
    pub(super) fn fill_settings(
        &mut self,
        ui: &mut Ui,
        info: &doc::LayerInfo,
        cx: &mut AppletContext<'_>,
        theme: &Theme,
    ) {
        let arena = &cx.world.arena;
        let Ok(fill) = arena.get_by_id(info.id) else {
            return;
        };
        let link = swatches::link(fill);
        let frame = self.project_frame(arena);
        let shown = link
            .and_then(|id| swatches::animation::sample(arena, id, frame?.time()))
            .unwrap_or_else(|| swatches::fill_color(arena, fill));
        let [r, g, b] = rgb(shown);
        let alpha = (shown.alpha.clamp(0.0, 1.0) * 255.0).round() as u8;
        let hex = crate::color::hex([r, g, b]);
        let row = super::grid_row(ui, &hex, theme);
        sue_wm::swatch(ui, row.field(), [r, g, b, alpha], theme);
        if let Some(id) = link {
            if let Ok(entry) = arena.get_by_id(id)
                && swatches::color(arena, id).is_some()
            {
                ui.add(egui::Label::new(tr!("project-fill-linked", name = entry.name())).wrap());
            } else {
                ui.add(
                    egui::Label::new(
                        RichText::new(tr!("project-fill-missing")).color(theme.danger()),
                    )
                    .wrap(),
                );
            }
        } else {
            super::caption(ui, &tr!("project-fill-independent"), theme);
        }
        if sue_wm::ui::button("fill-show-colors", &tr!("project-colors"))
            .full_width()
            .show(ui, theme)
            .clicked()
        {
            self.show_project_colors(arena, link);
        }
        if info.locked {
            return;
        }
        if let Some(id) = link
            && frame.is_some()
            && swatches::color(arena, id).is_some()
            && sue_wm::ui::button("fill-animate-color", &tr!("swatch-time-open"))
                .icon(sue_wm::icons::Icon::Keyframes)
                .full_width()
                .show(ui, theme)
                .clicked()
        {
            self.show_color_keys(arena, Some(id));
            return;
        }
        if let Some(selected) = self.project_colors.selected
            && Some(selected) != link
            && let Ok(entry) = arena.get_by_id(selected)
            && swatches::color(arena, selected).is_some()
        {
            let name = tr!("project-fill-link-name", name = entry.name());
            if sue_wm::ui::button("fill-use-color", &name)
                .full_width()
                .show(ui, theme)
                .clicked()
            {
                self.run("color.project.link", cx);
                return;
            }
        }
        if link.is_some()
            && sue_wm::ui::button("fill-unlink-color", &tr!("project-color-unlink"))
                .full_width()
                .show(ui, theme)
                .clicked()
        {
            self.run("color.project.unlink", cx);
        }
    }
}
