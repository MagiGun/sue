//! The paper geometry here is the geometry in the print PDF. The
//! thumbnail is for positioning only and reuses the Page Manager cache.

use egui::{Align, CornerRadius, Id, Layout, Rect, Sense, Stroke, StrokeKind, Ui, Vec2, vec2};
use sue_wm::icons::Icon;
use sue_wm::ui::{Density, Space, icon_button};
use sue_wm::{AppletContext, Theme};

use crate::dialogs::{Outcome, note, preflight};
use crate::pages::publishing::PageSpec;
use crate::print::{self, PrintSettings};
use crate::studio::SuePaint;

struct Placement {
    paper: Vec2,
    rect: Rect,
    ppi: u32,
    clipped: bool,
}

impl Placement {
    fn of(spec: PageSpec, settings: &PrintSettings) -> Self {
        let ([w, h], [x, y, width, height]) = print::place(settings, spec.pixels, spec.dpi);
        let rect = Rect::from_min_size(egui::pos2(x, y), vec2(width, height));
        let ppi = (spec.pixels[0] as f32 * 72.0 / width.max(0.0001)).round() as u32;
        Self {
            paper: vec2(w, h),
            rect,
            ppi,
            clipped: x < -0.01 || y < -0.01,
        }
    }

    fn draw(&self, ui: &mut Ui, theme: &Theme, texture: Option<egui::TextureId>) {
        let row = Density::Regular.row();
        let height = (ui.ctx().content_rect().height() * 0.28).clamp(row * 4., row * 8.);
        let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
        ui.painter()
            .rect_filled(area, theme.control_radius, theme.pill);
        let well = area.shrink(theme.space(Space::P8));
        let scale = (well.width() / self.paper.x)
            .min(well.height() / self.paper.y)
            .max(0.);
        let paper = Rect::from_center_size(area.center(), self.paper * scale);
        let ink = Rect::from_min_size(
            paper.min + self.rect.min.to_vec2() * scale,
            self.rect.size() * scale,
        );
        let painter = ui.painter().with_clip_rect(paper.intersect(ui.clip_rect()));
        crate::dialogs::paper_preview(&painter, paper, ink, texture);
        painter.rect_stroke(
            ink,
            CornerRadius::ZERO,
            theme.hairline(),
            StrokeKind::Inside,
        );
        if self.clipped {
            painter.rect_stroke(
                paper,
                CornerRadius::ZERO,
                Stroke::new(Theme::STRONG_STROKE, theme.warning()),
                StrokeKind::Inside,
            );
        }
    }
}

type Story = (sue_core::EntityId, Vec<sue_core::EntityId>, usize);

fn preview_key(story: &sue_core::EntityId, active: sue_core::EntityId) -> Id {
    Id::unique(("print-preview", story, active))
}

fn sheet(
    paint: &mut SuePaint,
    ui: &mut Ui,
    settings: &PrintSettings,
    book: Option<&Story>,
    cx: &mut AppletContext<'_>,
    theme: &Theme,
) {
    let Some(active) = paint.picture() else {
        return;
    };
    let mut page = active;
    let mut at = book.map_or(0, |(_, _, active)| *active);
    if settings.all_pages
        && let Some((story, pages, current)) = book
        && pages.len() > 1
    {
        let key = preview_key(story, active);
        at = ui
            .data(|store| store.get_temp::<usize>(key))
            .unwrap_or(*current)
            .min(pages.len() - 1);
        ui.horizontal(|ui| {
            if icon_button("print-previous", Icon::ChevronLeft, &tr!("publishing-prev"))
                .enabled(at > 0)
                .quiet()
                .show(ui, theme)
                .clicked()
            {
                at = at.saturating_sub(1);
            }
            ui.label(tr!(
                "publishing-preview-index",
                page = at + 1,
                total = pages.len()
            ));
            if icon_button("print-next", Icon::ChevronRight, &tr!("publishing-next"))
                .enabled(at + 1 < pages.len())
                .quiet()
                .show(ui, theme)
                .clicked()
            {
                at = (at + 1).min(pages.len() - 1);
            }
        });
        page = pages[at];
        ui.data_mut(|data| data.insert_temp(key, at));
    } else if let Some((_, pages, _)) = book.filter(|(_, pages, _)| pages.len() > 1) {
        ui.label(tr!(
            "publishing-preview-index",
            page = at + 1,
            total = pages.len()
        ));
    } else {
        ui.label(tr!("publishing-layout"));
    }
    let Some(spec) = PageSpec::read(&cx.world.arena, page) else {
        note(
            ui,
            &tr!("publishing-page-unavailable", page = at + 1),
            theme,
        );
        return;
    };
    let place = Placement::of(spec, settings);
    let texture = paint.page_texture(page, cx).map(|(id, _)| id);
    place.draw(ui, theme, texture);
    let mm = |v: f32| (v * 25.4 / 72.0).round() as u32;
    note(
        ui,
        &tr!(
            "publishing-effective",
            w = mm(place.rect.width()),
            h = mm(place.rect.height()),
            ppi = place.ppi
        ),
        theme,
    );
    if place.clipped {
        ui.colored_label(theme.warning(), tr!("publishing-cropped"));
    }
}

pub(in crate::dialogs) fn print_ui(
    paint: &mut SuePaint,
    ui: &mut Ui,
    settings: &mut PrintSettings,
    printing: bool,
    cx: &mut AppletContext<'_>,
    theme: &Theme,
    report: &mut Option<Box<preflight::Preflight>>,
) -> Outcome {
    let width = ui.available_width();
    let book = paint.story_here(&cx.world.arena);
    let count = book.as_ref().map_or(1, |(_, pages, _)| pages.len());
    if width < 540. {
        super::print_controls(ui, settings, printing, &paint.proof_settings, count, theme);
        sheet(paint, ui, settings, book.as_ref(), cx, theme);
    } else {
        let gap = theme.space(Space::P16);
        let sheet_width = (width * 0.36).max(178.);
        let left = width - gap - sheet_width;
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            ui.allocate_ui_with_layout(Vec2::X * left, Layout::top_down(Align::Min), |ui| {
                ui.set_width(left);
                super::print_controls(ui, settings, printing, &paint.proof_settings, count, theme);
            });
            ui.allocate_ui_with_layout(Vec2::X * sheet_width, Layout::top_down(Align::Min), |ui| {
                ui.set_width(sheet_width);
                sheet(paint, ui, settings, book.as_ref(), cx, theme);
            });
        });
    }
    if let Some(active) = paint.picture() {
        let preview = book
            .as_ref()
            .filter(|(_, pages, _)| settings.all_pages && pages.len() > 1)
            .map(|(story, _, _)| preview_key(story, active));
        preflight::print_report(
            ui,
            theme,
            &cx.world.arena,
            active,
            *settings,
            report,
            preview,
        );
    }
    Outcome::Open
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn print_layout_flags_oversize_ink_and_reports_effective_ppi() {
        let page = PageSpec {
            pixels: [3600, 5400],
            dpi: 300.,
            trim: None,
        };
        let mut settings = PrintSettings::default();
        assert!(!Placement::of(page, &settings).clipped);
        settings.size = 1;
        let actual = Placement::of(page, &settings);
        assert!(actual.clipped);
        assert_eq!(actual.ppi, 300);
        settings.size = 2;
        settings.percent = 50.;
        let half = Placement::of(page, &settings);
        assert!(!half.clipped);
        assert_eq!(half.ppi, 600);
    }
}
