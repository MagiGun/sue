//! Check the cuts at output size and read the strip in a device-shaped
//! viewport. The preview and lettering measurements belong to this dialog.

mod layout;
mod reader;
mod review;

#[cfg(test)]
mod tests;

use egui::{RichText, Ui};
use sue_core::EntityId;
use sue_model::picture;
use sue_wm::ui::{Space, TextRole, dropdown, form_grid, number_field};
use sue_wm::{AppletContext, Theme};

use super::assets::{SCREENS, WebtoonDisplay};
use super::{Dialog, Outcome, bare, note};
use crate::studio::SuePaint;
pub(crate) use layout::Layout;
use reader::Reader;
use review::Review;

#[derive(Clone, Debug)]
pub(crate) struct Webtoon {
    canvas: EntityId,
    revision: u64,
    source: [u32; 2],
    cut: u32,
    width: u32,
    screen: usize,
    guides: bool,
    review: Review,
    after_cut: u32,
    reader: Reader,
}

impl SuePaint {
    pub(crate) fn open_export_webtoon(&mut self, cx: &AppletContext<'_>) {
        let Some(canvas) = self.picture() else { return };
        let arena = &cx.world.arena;
        let Some(source) = arena.get_by_id(canvas).ok().and_then(picture::size) else {
            return;
        };
        let (cut, width) = self.webtoon;
        self.dialog = Some(Dialog::Webtoon(Box::new(Webtoon {
            canvas,
            revision: arena.revision(),
            source,
            cut,
            width,
            screen: WebtoonDisplay::of(cx.rice()).screen,
            guides: true,
            review: Review::read(arena, canvas, source),
            after_cut: 0,
            reader: Reader::default(),
        })));
    }

    pub(super) fn accept_webtoon(&mut self, cx: &mut AppletContext<'_>, form: Box<Webtoon>) {
        if self.picture() != Some(form.canvas)
            || cx
                .world
                .arena
                .get_by_id(form.canvas)
                .ok()
                .and_then(picture::size)
                != Some(form.source)
        {
            cx.fail(tr!("webtoon-canvas-changed"));
        } else if form.layout().is_none() {
            cx.fail(tr!("webtoon-size-invalid"));
            self.dialog = Some(Dialog::Webtoon(form));
        } else {
            self.ask_export_webtoon(cx, form.cut, form.width);
        }
    }
}

impl Webtoon {
    fn layout(&self) -> Option<Layout> {
        Layout::new(self.source, self.cut, self.width)
    }

    pub(super) fn show(&mut self, ui: &mut Ui, cx: &AppletContext<'_>, theme: &Theme) -> Outcome {
        let arena = &cx.world.arena;
        if self.revision != arena.revision() || self.review.fonts_changed() {
            let Some(size) = arena.get_by_id(self.canvas).ok().and_then(picture::size) else {
                return Outcome::Cancel;
            };
            self.source = size;
            self.review = Review::read(arena, self.canvas, size);
            self.revision = arena.revision();
            self.reader = Reader::default();
        }
        if ui.available_width() < theme.space(Space::P8) * 72.0 {
            self.settings(ui, theme);
            self.preview(ui, arena, theme);
        } else {
            ui.columns(2, |columns| {
                self.settings(&mut columns[0], theme);
                self.preview(&mut columns[1], arena, theme);
            });
        }
        Outcome::Open
    }

    fn settings(&mut self, ui: &mut Ui, theme: &Theme) {
        let before = (self.cut, self.width);
        form_grid(ui, "sue-paint-webtoon", theme, |form| {
            for (id, label, value, range) in [
                ("split", tr!("split-every"), &mut self.cut, layout::CUT),
                (
                    "webtoon-width",
                    tr!("output-width"),
                    &mut self.width,
                    layout::WIDTH,
                ),
            ] {
                form.row(&label, |ui| {
                    let mut pixels = f64::from(*value);
                    number_field(("sue-paint-story", id), &mut pixels)
                        .range(f64::from(*range.start())..=f64::from(*range.end()))
                        .label(&label)
                        .suffix(&tr!("px"))
                        .show(ui, theme);
                    *value = pixels.round() as u32;
                });
            }
            let label = bare(tr!("webtoon-read-on"));
            form.row(&label, |ui| {
                let names = SCREENS.map(|(_, key, _)| sue_lang::text("paint", key));
                dropdown("webtoon-reader-screen", &mut self.screen, &names)
                    .label(&label)
                    .width(ui.available_width())
                    .show(ui, theme);
            });
            form.wide(|ui| {
                if sue_wm::ui::checkbox(
                    "webtoon-guide-cuts",
                    &tr!("webtoon-guide-cuts"),
                    self.guides,
                )
                .show(ui, theme)
                .clicked()
                {
                    self.guides = !self.guides;
                }
            });
        });
        if before != (self.cut, self.width) {
            self.after_cut = 0;
        }
        let Some(layout) = self.layout() else {
            warning(ui, tr!("webtoon-size-invalid"), theme);
            return;
        };
        ui.add_space(theme.space(Space::P8));
        let [width, height] = layout.size;
        let count = layout.pieces();
        if count == 1 {
            ui.label(tr!("webtoon-summary-one", width = width, height = height));
        } else {
            ui.label(tr!(
                "webtoon-summary",
                count = count,
                width = width,
                height = self.cut
            ));
            if !height.is_multiple_of(self.cut) {
                note(
                    ui,
                    &tr!("webtoon-last", width = width, height = height % self.cut),
                    theme,
                );
            }
            note(
                ui,
                &tr!("webtoon-strip", width = width, height = height),
                theme,
            );
        }
        let scale = format!(
            "{:.2}",
            100.0 * f64::from(width) / f64::from(self.source[0])
        );
        let scale = scale.trim_end_matches('0').trim_end_matches('.');
        match width.cmp(&self.source[0]) {
            std::cmp::Ordering::Greater => {
                warning(ui, tr!("webtoon-upscale", scale = scale), theme)
            }
            std::cmp::Ordering::Less => note(ui, &tr!("webtoon-downscale", scale = scale), theme),
            std::cmp::Ordering::Equal => note(ui, &tr!("webtoon-original"), theme),
        }
        let mib = (width * self.cut.min(height) * 4).div_ceil(1 << 20);
        if mib >= 64 {
            warning(ui, tr!("webtoon-large-piece", size = mib), theme);
        }
        if count >= 1000 {
            warning(ui, tr!("webtoon-many-files", count = count), theme);
        }
        let hit = self.review.next_cut(layout, self.after_cut);
        if hit.is_some() || self.review.has_warnings() {
            ui.add_space(theme.space(Space::P8));
            ui.label(
                RichText::new(tr!("webtoon-preview-warn"))
                    .font(theme.text_font(TextRole::BodyStrong)),
            );
        }
        if let Some((number, name)) = hit {
            warning(ui, tr!("webtoon-cut-text", name = name), theme);
            if sue_wm::ui::button(
                "webtoon-next-cut",
                &tr!("webtoon-check-cut", number = number),
            )
            .show(ui, theme)
            .clicked()
            {
                self.after_cut = number;
                self.guides = true;
                self.reader.jump = Some(number);
            }
        }
        self.review.warnings(ui, theme);
    }

    fn preview(&mut self, ui: &mut Ui, arena: &sue_core::Arena, theme: &Theme) {
        let Some(layout) = self.layout() else { return };
        ui.vertical_centered(|ui| {
            ui.label(
                RichText::new(tr!("webtoon-reader")).font(theme.text_font(TextRole::BodyStrong)),
            );
            self.show_reader(ui, arena, layout, theme);
            note(ui, &tr!("webtoon-reader-help"), theme);
        });
    }
}

fn warning(ui: &mut Ui, text: String, theme: &Theme) {
    ui.add(
        egui::Label::new(
            RichText::new(text)
                .font(theme.text_font(TextRole::Caption))
                .color(theme.warning()),
        )
        .wrap(),
    );
}
