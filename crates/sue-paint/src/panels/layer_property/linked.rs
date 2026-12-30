//! Local placement and source controls for project artwork.

use egui::Ui;
use sue_core::Value;
use sue_model::picture;
use sue_wm::{AppletContext, Theme};

use super::{caption, grid_row};
use crate::{doc, studio::SuePaint};

impl SuePaint {
    pub(super) fn artwork_settings(
        &mut self,
        ui: &mut Ui,
        info: &doc::LayerInfo,
        cx: &mut AppletContext<'_>,
        theme: &Theme,
    ) {
        let id = info.id;
        let arena = &cx.world.arena;
        let Ok(entity) = arena.get_by_id(id) else {
            return;
        };
        let place = doc::Placement::of(entity);
        let generated = doc::pattern::is_pattern(entity);
        let settings = doc::pattern::Pattern::of(entity);
        let movie = crate::movie::of_layer(arena, id).is_some();
        let source = doc::linked::source(arena, id);
        let can_relink = self.copied_source(arena).is_some();
        if let Some(from) = source {
            if doc::linked::artwork(arena, from).is_some()
                && let Some(page) = picture::picture_of(arena, from)
                && let (Ok(page), Ok(layer)) = (arena.get_by_id(page), arena.get_by_id(from))
            {
                let path = tr!("linked-origin", page = page.name(), layer = layer.name());
                ui.add(egui::Label::new(&path).truncate())
                    .on_hover_text(&path);
                if sue_wm::ui::button("sue-linked-source", &tr!("linked-go"))
                    .show(ui, theme)
                    .clicked()
                {
                    self.run("layer.link.source", cx);
                    return;
                }
            } else {
                let warning = if doc::material_image(arena, id).is_some() {
                    tr!("linked-missing")
                } else {
                    tr!("linked-missing-both")
                };
                ui.add(egui::Label::new(egui::RichText::new(warning).color(theme.danger())).wrap());
            }
        }
        ui.add_enabled_ui(!info.locked, |ui| {
            if let Some(pattern) = settings {
                if sue_wm::ui::button("sue-pattern-edit", &tr!("pattern-edit-ellipsis"))
                    .show(ui, theme)
                    .clicked()
                {
                    self.open_pattern(Some((id, pattern)));
                }
            } else if generated {
                caption(ui, &tr!("pattern-unavailable"), theme);
            }
            for (axis, key, label) in [
                (0, doc::MATERIAL_X, tr!("linked-center-x")),
                (1, doc::MATERIAL_Y, tr!("linked-center-y")),
            ] {
                let mut value = f64::from(place.at[axis]);
                let row = grid_row(ui, &label, theme);
                let response = sue_wm::ui::number_field(("sue-linked-center", key), &mut value)
                    .decimals(1)
                    .suffix(&tr!("px"))
                    .label(&label)
                    .show_at(ui, row.field(), theme);
                self.live_property(cx, &response, id, key, Value::Float(value));
            }
            self.effect_slider(
                ui,
                cx,
                id,
                (doc::MATERIAL_SCALE, 1.0),
                &tr!("scale"),
                1.0..=800.0,
                (100.0, " %"),
                theme,
            );
            self.effect_slider(
                ui,
                cx,
                id,
                (doc::MATERIAL_ANGLE, 0.0),
                &tr!("angle"),
                -180.0..=180.0,
                (1.0, "°"),
                theme,
            );
            if movie {
                return;
            }
            Self::effect_switch(ui, cx, id, doc::MATERIAL_TILE, false, &tr!("tile"), theme);
            if generated {
                if let Some(pattern) = settings
                    && sue_wm::ui::button("sue-pattern-embed", &tr!("pattern-embed"))
                        .show(ui, theme)
                        .on_hover_text(tr!("pattern-embed-tip"))
                        .clicked()
                {
                    match doc::pattern::embed(&cx.world.arena, id, pattern) {
                        Ok(edit) => {
                            Self::apply(cx, edit);
                        }
                        Err(error) => cx.fail(error),
                    }
                }
                return;
            }
            if source.is_some()
                && sue_wm::ui::button("sue-linked-detach", &tr!("linked-detach"))
                    .show(ui, theme)
                    .clicked()
            {
                self.run("layer.link.detach", cx);
            }
            if can_relink {
                if sue_wm::ui::button("sue-linked-relink", &tr!("linked-relink"))
                    .show(ui, theme)
                    .clicked()
                {
                    self.run("layer.link.relink", cx);
                }
            } else {
                caption(ui, &tr!("linked-copy-first"), theme);
            }
        });
    }
}
