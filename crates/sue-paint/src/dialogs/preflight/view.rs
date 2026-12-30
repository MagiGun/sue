//! Page and issue navigation is shared between Preflight and Print.
//! On paper, jumping to another issue moves the sheet preview only.

use std::time::Duration;

use egui::{Id, RichText, Ui};
use sue_core::{Arena, EntityId};
use sue_wm::ui::{Density, ListRow, ScrollView, Space, TextRole, button, number_field};
use sue_wm::{AppletContext, Theme};

use super::{
    Preflight,
    checks::{Page, finished, mm},
};
use crate::dialogs::{Outcome, note};
use crate::print::PrintSettings;
use crate::studio::SuePaint;

impl Page {
    fn description(&self) -> String {
        let Some(spec) = self.spec else {
            return String::new();
        };
        let [w, h] = spec.pixels;
        let mut text = tr!(
            "preflight-source",
            w = w,
            h = h,
            dpi = spec.dpi.round() as u32
        );
        if let Some(trim) = spec.trim {
            let [width, height] = finished(spec);
            text.push('\n');
            text.push_str(&tr!(
                "preflight-finished",
                w = format!("{width:.1}"),
                h = format!("{height:.1}"),
                bleed = format!("{:.1}", mm(spec, trim[0]))
            ));
        }
        if let Some([w, h, ppi]) = self.printed {
            text.push('\n');
            text.push_str(&tr!("preflight-placement", w = w, h = h, ppi = ppi));
        }
        text
    }
}

impl Preflight {
    /// How many pages the book has.
    fn total(&self) -> usize {
        self.pages.last().map_or(0, |page| page.last)
    }

    fn count(&self) -> usize {
        self.pages.iter().map(|p| p.findings.len()).sum()
    }

    fn status(&self) -> String {
        let pages = self.pages.len();
        if self.scanned < pages {
            tr!("preflight-scanning", done = self.scanned, pages = pages)
        } else if self.waiting {
            tr!("webtoon-checking-fonts")
        } else {
            let count = self.count();
            let affected = self.pages.iter().filter(|p| !p.findings.is_empty()).count();
            tr!(
                "preflight-summary",
                pages = pages,
                affected = affected,
                count = count
            )
        }
    }

    pub(super) fn report(&self) -> String {
        let title = if self.placement.is_some_and(|(p, _)| p.is_some()) {
            tr!("preflight-print")
        } else {
            tr!("preflight-pdf")
        };
        let target = tr!("preflight-minimum", target = self.target.round() as u32);
        let mut lines = vec![title, target, self.status()];
        for page in &self.pages {
            lines.push(String::new());
            lines.push(tr!("publishing-bookmark", page = page.label()));
            if page.spec.is_some() {
                lines.push(page.description());
            }
            for finding in &page.findings {
                lines.push(format!("- {}", finding.message));
            }
        }
        lines.join("\n")
    }

    fn controls(
        &mut self,
        ui: &mut Ui,
        theme: &Theme,
        arena: &Arena,
        print: Option<PrintSettings>,
    ) {
        ui.horizontal_wrapped(|ui| {
            if print.is_none() && self.pages.len() > 1 {
                let mut number = self.page().number as f64;
                let label = tr!("preflight-page");
                ui.label(&label);
                number_field("preflight-page", &mut number)
                    .label(&label)
                    .range(1.0..=self.total() as f64)
                    .width(theme.space(Space::P8) * 10.)
                    .show(ui, theme);
                let number = number.round() as usize;
                let page = |page: &Page| (page.number..=page.last).contains(&number);
                self.select(self.pages.iter().position(page).unwrap_or(self.selected));
                ui.add_space(theme.space(Space::P8));
            }
            let label = tr!("preflight-minimum-label");
            ui.label(&label);
            number_field("preflight-ppi", &mut self.target)
                .label(&label)
                .range(1.0..=10_000.)
                .suffix(&tr!("preflight-ppi"))
                .width(theme.space(Space::P8) * 14.)
                .show(ui, theme);
        });
        self.advance(arena, print);
        if self.scanned < self.pages.len() {
            ui.ctx().request_repaint();
        } else if self.waiting {
            ui.ctx().request_repaint_after(Duration::from_millis(150));
        }
        ui.label(RichText::new(self.status()).font(theme.text_font(TextRole::BodyStrong)));
        ui.horizontal_wrapped(|ui| {
            let can_step = self.count() > usize::from(self.finding().is_some());
            for (id, label, forward) in [
                ("preflight-back", tr!("preflight-back"), false),
                ("preflight-next", tr!("preflight-next"), true),
            ] {
                if button(id, &label)
                    .enabled(can_step)
                    .show(ui, theme)
                    .clicked()
                {
                    self.step(forward);
                }
            }
            if button("preflight-copy", &tr!("preflight-copy"))
                .enabled(self.ready())
                .show(ui, theme)
                .clicked()
            {
                ui.ctx().copy_text(self.report());
            }
        });
    }

    fn details(&self, ui: &mut Ui, theme: &Theme) {
        let page = self.page();
        let title = if self.pages.len() == 1 {
            tr!("publishing-bookmark", page = page.label())
        } else {
            tr!(
                "publishing-preview-index",
                page = page.label(),
                total = self.total()
            )
        };
        ui.label(RichText::new(title).font(theme.text_font(TextRole::BodyStrong)));
        if page.spec.is_some() {
            note(ui, &page.description(), theme);
        }
        if let Some(finding) = self.finding() {
            ui.add_space(theme.space(Space::P8));
            note(
                ui,
                &tr!(
                    "preflight-index",
                    issue = self.issue + 1,
                    count = page.findings.len()
                ),
                theme,
            );
            ui.add(egui::Label::new(RichText::new(&finding.message).color(theme.warning())).wrap());
        } else if self.ready() {
            ui.colored_label(theme.success(), tr!("preflight-clear"));
        }
    }

    /// A book can have hundreds of lettering notes. Lay out only
    /// the visible rows and keep the selected one in view on a jump.
    fn list(&mut self, ui: &mut Ui, theme: &Theme, jump: bool) {
        let count = self.count();
        if count < 2 {
            return;
        }
        let mut picked = None;
        let height = ListRow::height(theme, Density::of(ui), true);
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = egui::Vec2::ZERO.y;
            ScrollView::vertical(("preflight-issues", self.source))
                .max_height(height * count.min(3) as f32)
                .always_bars(true)
                .show_rows(ui, theme, height, count, |ui, visible| {
                    if jump && self.finding().is_some() {
                        let before: usize = self.pages[..self.selected]
                            .iter()
                            .map(|p| p.findings.len())
                            .sum();
                        let offset = (before + self.issue) as f32 - visible.start as f32;
                        let pos = ui.cursor().min + egui::Vec2::Y * (offset * height);
                        ui.scroll_to_rect_animation(
                            egui::Rect::from_min_size(
                                pos,
                                egui::vec2(ui.available_width(), height),
                            ),
                            None,
                            egui::style::ScrollAnimation::none(),
                        );
                    }
                    let all = self.pages.iter().enumerate().flat_map(|(index, page)| {
                        page.findings
                            .iter()
                            .enumerate()
                            .map(move |(i, f)| (index, i, f))
                    });
                    for (index, i, finding) in all.skip(visible.start).take(visible.len()) {
                        let title = tr!("publishing-bookmark", page = self.pages[index].label());
                        if ListRow::new(("preflight-row", index, i), &title)
                            .detail(&finding.message)
                            .selected((self.selected, self.issue) == (index, i))
                            .show(ui, theme)
                            .response
                            .clicked()
                        {
                            picked = Some((index, i));
                        }
                    }
                });
        });
        if let Some((page, issue)) = picked {
            self.selected = page;
            self.issue = issue;
            ui.ctx().request_repaint();
        }
    }

    pub(in crate::dialogs) fn show(
        &mut self,
        paint: &mut SuePaint,
        ui: &mut Ui,
        cx: &mut AppletContext<'_>,
        theme: &Theme,
    ) -> Outcome {
        let arena = &cx.world.arena;
        if paint.picture() != Some(self.source) || arena.get_by_id(self.source).is_err() {
            return Outcome::Cancel;
        }
        note(ui, &tr!("preflight-pdf"), theme);
        let previous = (self.selected, self.issue, self.scanned);
        self.controls(ui, theme, arena, None);
        ui.add_space(theme.space(Space::P8));
        let inspect = |ui: &mut Ui, report: &mut Self| {
            let jump = previous != (report.selected, report.issue, report.scanned);
            report.list(ui, theme, jump);
            report.details(ui, theme);
            ui.add_space(theme.space(Space::P8));
            let label = if report.finding().is_some_and(|f| f.layer.is_some()) {
                tr!("preflight-show-layer")
            } else {
                tr!("preflight-show-page")
            };
            button("preflight-reveal", &label)
                .enabled(report.page().spec.is_some())
                .show(ui, theme)
                .clicked()
        };
        let reveal = if ui.available_width() < 520. {
            let reveal = inspect(ui, self);
            self.guide(ui, arena, theme);
            reveal
        } else {
            ui.columns(2, |columns| {
                self.guide(&mut columns[0], arena, theme);
                inspect(&mut columns[1], self)
            })
        };
        if reveal {
            self.reveal(paint, cx);
            Outcome::Ok
        } else {
            Outcome::Open
        }
    }
}

pub(in crate::dialogs) fn print_report(
    ui: &mut Ui,
    theme: &Theme,
    arena: &Arena,
    active: EntityId,
    settings: PrintSettings,
    state: &mut Option<Box<Preflight>>,
    preview: Option<Id>,
) {
    let label = if state.is_some() {
        tr!("preflight-hide")
    } else {
        tr!("preflight-start")
    };
    let toggle = ui
        .horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                button("print-preflight", &label).show(ui, theme).clicked()
            })
            .inner
        })
        .inner;
    if toggle {
        *state = if state.is_some() {
            None
        } else {
            Some(Box::new(Preflight::new(arena, active, settings.all_pages)))
        };
    }
    let Some(report) = state else { return };
    if report.source != active || report.all != settings.all_pages {
        let target = report.target;
        **report = Preflight::new(arena, active, settings.all_pages);
        report.target = target;
    }
    if let Some(key) = preview
        && let Some(index) = ui.data(|data| data.get_temp::<usize>(key))
    {
        report.select(index);
    }
    note(ui, &tr!("preflight-print"), theme);
    report.controls(ui, theme, arena, Some(settings));
    report.details(ui, theme);
    if let Some(key) = preview
        && ui.data(|data| data.get_temp::<usize>(key)) != Some(report.selected)
    {
        ui.data_mut(|data| data.insert_temp(key, report.selected));
        ui.ctx().request_repaint();
    }
}
