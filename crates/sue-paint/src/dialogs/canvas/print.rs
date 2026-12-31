//! The paper geometry here is the geometry in the print PDF. The
//! thumbnail is for positioning only and reuses the Page Manager cache.

use egui::{Align, CornerRadius, Id, Layout, Rect, Sense, Stroke, StrokeKind, Ui, Vec2, vec2};
use sue_wm::icons::Icon;
use sue_wm::ui::{Density, Space, icon_button};
use sue_wm::{AppletContext, Theme};

use crate::dialogs::{Outcome, note, preflight};
use crate::pages::publishing::PageSpec;
use crate::print::{self, PrintSettings};
use crate::story;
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

    /// The same page on the right half of a booklet's side.
    fn over(mut self) -> Self {
        self.rect = self.rect.translate(Vec2::X * self.paper.x / 2.0);
        self
    }

    /// Draws the paper with this page on it, and `beside` on its other
    /// half (a booklet's side has two).
    fn draw(
        &self,
        ui: &mut Ui,
        theme: &Theme,
        texture: Option<egui::TextureId>,
        beside: Option<(Self, Option<egui::TextureId>)>,
        folded: bool,
    ) {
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
        let painter = ui.painter().with_clip_rect(paper.intersect(ui.clip_rect()));
        crate::dialogs::paper_preview(&painter, paper, paper, None);
        let pages = beside
            .iter()
            .map(|(page, texture)| (page.rect, *texture))
            .chain([(self.rect, texture)]);
        for (rect, texture) in pages {
            let ink =
                Rect::from_min_size(paper.min + rect.min.to_vec2() * scale, rect.size() * scale);
            if let Some(texture) = texture {
                crate::dialogs::picture_preview(&painter, ink, texture);
            }
            painter.rect_stroke(
                ink,
                CornerRadius::ZERO,
                theme.hairline(),
                StrokeKind::Inside,
            );
        }
        if folded {
            painter.vline(paper.center().x, paper.y_range(), theme.hairline());
        }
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
    // The page at an index as the Page Manager numbers it.
    let numbers = book.map_or_else(Vec::new, |(_, pages, _)| {
        story::numbers(&cx.world.arena, pages)
    });
    let page_of = |at: usize| {
        tr!(
            "publishing-preview-index",
            page = numbers
                .get(at)
                .copied()
                .map_or_else(String::new, story::number_text),
            total = numbers.last().map_or(1, |[_, last]| *last)
        )
    };
    // The page beside it on a booklet's side, and whether `page` itself
    // lies on the right.
    let mut beside = None;
    let mut right = false;
    let folded = settings.folded();
    if settings.all_pages
        && let Some((story, pages, current)) = book
        && pages.len() > 1
    {
        let key = preview_key(story, active);
        at = ui
            .data(|store| store.get_temp::<usize>(key))
            .unwrap_or(*current)
            .min(pages.len() - 1);
        // A booklet turns from side to side, by the first page on each.
        let sides = if folded {
            print::booklet(pages.len(), story::bound_right(&cx.world.arena, *story))
        } else {
            Vec::new()
        };
        let first = |side: &[Option<usize>; 2]| side.iter().flatten().min().copied();
        let side = sides.iter().position(|side| side.contains(&Some(at)));
        let (label, before, after) = if let Some(side) = side {
            let sheet = side / 2 + 1;
            let label = if side % 2 == 0 {
                tr!("print-booklet-front", sheet = sheet)
            } else {
                tr!("print-booklet-back", sheet = sheet)
            };
            let near = |side: Option<usize>| sides.get(side?).and_then(first);
            (label, near(side.checked_sub(1)), near(Some(side + 1)))
        } else {
            (
                page_of(at),
                at.checked_sub(1),
                Some(at + 1).filter(|next| *next < pages.len()),
            )
        };
        ui.horizontal(|ui| {
            for (salt, icon, name, to) in [
                (
                    "print-previous",
                    Icon::ChevronLeft,
                    tr!("publishing-prev"),
                    before,
                ),
                (
                    "print-next",
                    Icon::ChevronRight,
                    tr!("publishing-next"),
                    after,
                ),
            ] {
                if salt == "print-next" {
                    ui.label(&label);
                }
                let button = icon_button(salt, icon, &name).enabled(to.is_some()).quiet();
                if button.show(ui, theme).clicked()
                    && let Some(to) = to
                {
                    at = to;
                }
            }
        });
        if let Some(side) = sides.iter().find(|side| side.contains(&Some(at))) {
            right = side[1] == Some(at);
            beside = side[usize::from(!right)].map(|other| pages[other]);
        }
        page = pages[at];
        ui.data_mut(|data| data.insert_temp(key, at));
    } else if book.is_some_and(|(_, pages, _)| pages.len() > 1) {
        ui.label(page_of(at));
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
    let on = |spec: PageSpec, right: bool| {
        let place = Placement::of(spec, settings);
        if right { place.over() } else { place }
    };
    let place = on(spec, right);
    let beside = beside.and_then(|other| {
        let spec = PageSpec::read(&cx.world.arena, other)?;
        let texture = paint.page_texture(other, cx).map(|(id, _)| id);
        Some((on(spec, !right), texture))
    });
    let texture = paint.page_texture(page, cx).map(|(id, _)| id);
    place.draw(ui, theme, texture, beside, folded);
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
    // What was ticked for a book does not reach a single picture.
    let used = |settings: &PrintSettings| PrintSettings {
        all_pages: settings.all_pages && count > 1,
        ..*settings
    };
    if width < 540. {
        super::print_controls(ui, settings, printing, &paint.proof_settings, count, theme);
        sheet(paint, ui, &used(settings), book.as_ref(), cx, theme);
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
                sheet(paint, ui, &used(settings), book.as_ref(), cx, theme);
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
            used(settings),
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
