//! A location guide for the selected page. Keep only one small image
//! in the dialog, without the draft layers shown in the Page Manager.

use egui::{CornerRadius, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, Vec2, vec2};
use sue_core::{Arena, EntityId};
use sue_wm::Theme;
use sue_wm::ui::{Density, Space};

use super::Preflight;
use crate::{composite, dialogs::note};

#[derive(Clone)]
pub(super) struct Preview {
    page: EntityId,
    texture: egui::TextureHandle,
}

impl std::fmt::Debug for Preview {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Preview")
            .field("page", &self.page)
            .finish_non_exhaustive()
    }
}

impl Preview {
    fn read(ui: &Ui, arena: &Arena, page: EntityId, [width, height]: [u32; 2]) -> Option<Self> {
        let scale = (512. / width.max(height) as f32).min(1.);
        let out = [width, height].map(|n| ((n as f32 * scale).round() as u32).max(1));
        let rgba = composite::preview_rows(
            arena,
            page,
            0..height,
            out,
            composite::RenderOptions {
                paper: true,
                drafts: false,
            },
        )?;
        let image = egui::ColorImage::from_rgba_unmultiplied(out.map(|n| n as usize), &rgba);
        let texture = ui
            .ctx()
            .load_texture("preflight", image, egui::TextureOptions::LINEAR);
        Some(Self { page, texture })
    }
}

impl Preflight {
    pub(super) fn guide(&mut self, ui: &mut Ui, arena: &Arena, theme: &Theme) {
        let Some(spec) = self.page().spec else { return };
        let page = self.page().id;
        if self.preview.as_ref().is_none_or(|p| p.page != page) {
            self.preview = Preview::read(ui, arena, page, spec.pixels);
        }
        let Some(preview) = &self.preview else { return };
        let row = Density::Regular.row();
        let height = (ui.ctx().content_rect().height() * 0.32).clamp(row * 5.5, row * 11.);
        let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
        let [w, h] = spec.pixels.map(|n| n as f32);
        let well = area.shrink(theme.space(Space::P8));
        let scale = (well.width() / w).min(well.height() / h).max(0.);
        let paper = Rect::from_center_size(area.center(), vec2(w, h) * scale);
        let rect = |[x, y, right, bottom]: [f32; 4]| {
            Rect::from_min_max(
                paper.min + vec2(x, y) * scale,
                paper.min + vec2(right, bottom) * scale,
            )
        };
        let painter = ui.painter().with_clip_rect(area.intersect(ui.clip_rect()));
        painter.rect_filled(area, theme.control_radius, theme.pill);
        painter.image(
            preview.texture.id(),
            paper,
            Rect::from_min_size(Pos2::ZERO, Vec2::ONE),
            crate::panels::run_button::UNTINTED,
        );
        let guide = theme.hairline_active();
        if let Some(trim) = spec.trim {
            let trim = rect(trim);
            painter.rect_stroke(
                trim,
                CornerRadius::ZERO,
                Stroke::new(Theme::STRONG_STROKE, theme.panel),
                StrokeKind::Middle,
            );
            painter.rect_stroke(trim, CornerRadius::ZERO, guide, StrokeKind::Middle);
        }
        if let Some(inner) = self.page().inner {
            let a = rect(inner);
            painter.extend(egui::Shape::dashed_line(
                &[
                    a.left_top(),
                    a.right_top(),
                    a.right_bottom(),
                    a.left_bottom(),
                    a.left_top(),
                ],
                guide,
                theme.space(Space::P4),
                theme.space(Space::P2),
            ));
        }
        if let Some(bounds) = self.finding().and_then(|f| f.bounds)
            && bounds.iter().all(|n| n.is_finite())
        {
            let surround = Theme::STRONG_STROKE + guide.width;
            let target = rect(bounds.map(|v| v as f32))
                .expand(surround)
                .intersect(area);
            if target.is_positive() {
                painter.rect_stroke(
                    target,
                    CornerRadius::ZERO,
                    Stroke::new(surround, theme.panel),
                    StrokeKind::Outside,
                );
                painter.rect_stroke(
                    target,
                    CornerRadius::ZERO,
                    Stroke::new(Theme::STRONG_STROKE, theme.warning()),
                    StrokeKind::Outside,
                );
            }
        }
        if spec.trim.is_some() {
            note(ui, &tr!("preflight-guides"), theme);
        }
    }
}
