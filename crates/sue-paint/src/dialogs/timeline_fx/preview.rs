//! A single bounded proof of the current frame. Native pixels are
//! processed before sampling, as they are on the full canvas.

use super::*;
use egui::{ColorImage, Rect, Sense, TextureHandle, TextureOptions, Ui, pos2, vec2};
use sue_model::picture::LayerStyle;

#[derive(Clone, Default)]
pub(super) struct Preview {
    seen: Option<(u64, u32, Option<fx::Sample>)>,
    image: Option<TextureHandle>,
    hidden: bool,
}

impl std::fmt::Debug for Preview {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Effect preview")
            .field("seen", &self.seen)
            .finish()
    }
}

impl Form {
    fn update_preview(&mut self, ui: &Ui, arena: &Arena) {
        let Some(view) = self.view(arena) else {
            return;
        };
        let sample = view
            .fx
            .iter()
            .find(|(id, _)| *id == self.layer)
            .map(|pair| pair.1);
        let seen = (arena.revision(), self.frame, sample);
        if self.preview.seen == Some(seen) {
            return;
        }
        self.preview.hidden = std::iter::once(self.layer)
            .chain(crate::doc::folders_around(arena, self.layer))
            .any(|layer| {
                view.hidden.contains(&layer)
                    || !arena.get_by_id(layer).is_ok_and(|entity| {
                        let style = LayerStyle::of(entity);
                        style.visible && !style.draft
                    })
            });
        let Some((pixels, size)) =
            composite::preview_frame(arena, self.picture, [600, 400], &view, None)
        else {
            self.preview = Preview::default();
            return;
        };
        let image = ColorImage::from_rgba_unmultiplied(size.map(|n| n as usize), &pixels);
        if let Some(texture) = &mut self.preview.image {
            texture.set(image, TextureOptions::LINEAR);
        } else {
            self.preview.image = Some(ui.ctx().load_texture(
                "timeline-effects",
                image,
                TextureOptions::LINEAR,
            ));
        }
        self.preview.seen = Some(seen);
    }

    pub(super) fn proof(
        &mut self,
        ui: &mut Ui,
        theme: &Theme,
        arena: &Arena,
        fit_height: Option<f32>,
    ) {
        self.update_preview(ui, arena);
        let height = fit_height.unwrap_or_else(|| (ui.available_width() * 0.64).clamp(132., 210.));
        let (area, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
        response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::Canvas, true, tr!("timeline-fx-proof"))
        });
        let painter = ui.painter();
        painter.rect_filled(area, theme.corner(wm::Radius::Md), theme.surface(0));
        if let Some(image) = &self.preview.image {
            let size = image.size_vec2();
            let scale = (area.width() / size.x).min(area.height() / size.y);
            painter.image(
                image.id(),
                Rect::from_center_size(area.center(), size * scale),
                Rect::from_min_max(pos2(0., 0.), pos2(1., 1.)),
                crate::panels::run_button::UNTINTED,
            );
        }
        if self.preview.hidden {
            controls::caption(ui, theme, &tr!("timeline-fx-hidden"));
        }
        if wm::checkbox("fx-compare", &tr!("timeline-fx-compare"), self.compare)
            .show(ui, theme)
            .clicked()
        {
            self.compare = !self.compare;
            ui.ctx().request_repaint();
        }
    }
}
