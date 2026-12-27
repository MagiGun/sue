//! Touch-specific navigation over the same brush model and property rows
//! as Tool Property and Sub Tool Detail in the desktop workspace.

use egui::{Rect, Ui, pos2, vec2};
use sue_wm::icons::Icon;
use sue_wm::ui::{self, Density, Space, TextRole};
use sue_wm::{AppletContext, Theme};

use super::child;
use super::tool_property::Rows;
use crate::studio::SuePaint;

impl SuePaint {
    /// A long imported brush name may take the remaining room but can
    /// never push the lock, reset or detail buttons offscreen.
    pub(super) fn touch_tool_header(
        &mut self,
        ui: &mut Ui,
        name: &str,
        cx: &AppletContext<'_>,
        theme: &Theme,
    ) {
        let side = Density::Touch.icon_button();
        let gap = theme.space(Space::P4);
        let (_, bar) = ui.allocate_space(vec2(ui.available_width(), side));
        let split = bar.right() - side * 3.0 - gap * 2.0;
        let name_rect =
            Rect::from_min_max(bar.min, pos2((split - gap).max(bar.left()), bar.bottom()));
        let mut title = child(ui, name_rect, "touch-tool-name");
        title.centered_and_justified(|ui| {
            ui.add(
                egui::Label::new(
                    egui::RichText::new(name)
                        .font(theme.text_font(TextRole::BodyStrong))
                        .color(theme.text),
                )
                .truncate(),
            );
        });
        let controls = Rect::from_min_max(pos2(split, bar.top()), bar.max);
        let mut buttons = child(ui, controls, "touch-tool-buttons");
        buttons.spacing_mut().item_spacing.x = gap;
        buttons.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui::icon_button(
                "touch-tool-detail",
                Icon::Wrench,
                &tr!("open-sub-tool-detail"),
            )
            .show(ui, theme)
            .clicked()
            {
                if matches!(self.sheet, Some(crate::phone::Sheet::Desktop(_))) {
                    self.show_palette(crate::dock::Palette::SubToolDetail);
                } else {
                    self.tool_tab = 3;
                }
            }
            self.sub_tool_header_buttons(ui, cx.rice(), theme);
        });
    }

    /// A single category picker keeps the full width of the phone for
    /// setting labels, visibility buttons, sliders and editable values.
    pub(crate) fn touch_detail(
        &mut self,
        ui: &mut Ui,
        body: Rect,
        cx: &mut AppletContext<'_>,
        theme: &Theme,
    ) {
        let tool = self.toolbox.tool();
        let mut inner = child(ui, body, "touch-detail");
        let mut categories = Vec::new();
        {
            let mut census = Rows::census(&mut categories, theme);
            let mut scratch = inner.new_child(egui::UiBuilder::new().invisible());
            let _ = self.sub_tool_rows(&mut scratch, &mut census, tool, theme);
        }
        categories.sort();
        if categories.is_empty() {
            crate::dialogs::note(&mut inner, &tr!("sub-tool-has-no-settings"), theme);
            return;
        }
        let names: Vec<_> = categories.iter().map(|category| category.label()).collect();
        let mut index = categories
            .iter()
            .position(|category| Some(*category) == self.tool_palettes.detail)
            .unwrap_or(0);
        let line = Density::Touch.control_height();
        let gap = theme.space(Space::P4);
        let (_, bar) = inner.allocate_space(vec2(body.width(), line));
        let split = bar.right() - 2.0 * line - gap;
        let picker = Rect::from_min_max(bar.min, pos2(split - gap, bar.bottom()));
        ui::dropdown("touch-detail-category", &mut index, &names)
            .label(&tr!("phone-category"))
            .show_at(&mut inner, picker, theme);
        let chosen = categories[index];
        self.tool_palettes.detail = Some(chosen);
        let mut controls = child(
            &mut inner,
            Rect::from_min_max(pos2(split, bar.top()), bar.max),
            "touch-detail-controls",
        );
        controls.spacing_mut().item_spacing.x = gap;
        controls.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            self.sub_tool_header_buttons(ui, cx.rice(), theme);
        });
        if tool.paints() || crate::canvas::engine::is_blender(self.toolbox.current()) {
            self.brush_pad(&mut inner, None, cx, theme);
        }
        let now = ui.input(|input| input.time);
        let mut reveal = self
            .tool_palettes
            .reveal
            .take()
            .filter(|target| target.setting.category == chosen && target.until > now);
        let mut hidden = std::mem::take(&mut self.toolbox.current_mut().hidden);
        let enabled = !self.toolbox.current().locked;
        let defaults = self.sub_tool_defaults(&mut inner, tool, theme);
        let mut save = false;
        let command = ui::ScrollView::vertical(("touch-detail-rows", chosen as u8))
            .min_scrolled_height(0.0)
            .on(theme.panel)
            .show(&mut inner, theme, |ui| {
                ui.spacing_mut().item_spacing.y = Density::Touch.gap();
                if !enabled {
                    crate::dialogs::note(ui, &tr!("sub-tool-settings-locked"), theme);
                }
                let mut rows = Rows::detail(chosen, &mut hidden, reveal.as_mut(), enabled, theme)
                    .with_defaults(&defaults);
                let command = self.sub_tool_rows(ui, &mut rows, tool, theme);
                crate::dialogs::note(ui, &chosen.help(), theme);
                if ui::checkbox(
                    "touch-detail-headings",
                    &tr!("show-category-in-tool-property"),
                    self.tool_palettes.headings,
                )
                .show(ui, theme)
                .clicked()
                {
                    self.tool_palettes.headings = !self.tool_palettes.headings;
                }
                if tool.paints() {
                    save = ui::button("touch-detail-default", &tr!("save-all-settings-as-default"))
                        .full_width()
                        .enabled(enabled)
                        .show(ui, theme)
                        .clicked();
                }
                command
            })
            .inner;
        self.toolbox.current_mut().hidden = hidden;
        self.tool_palettes.reveal = reveal;
        if let Some(key) = command {
            self.run(key, cx);
        }
        if save {
            self.save_sub_tool_default(cx);
        }
    }
}
