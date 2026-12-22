//! Preview textures are rebuilt only when the reviewed steps change.

use egui::{TextureHandle, Ui, vec2};
use sue_wm::icons::Icon;
use sue_wm::{Theme, ui as wm};

use super::plan::{self, Plan, Row, SCHEMAS};
use super::{MAX_STEPS, Preview, Sample};
use crate::dialogs::note;

#[derive(Clone, Default)]
pub(super) struct Textures {
    before: Option<TextureHandle>,
    after: Option<TextureHandle>,
}

impl std::fmt::Debug for Textures {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Auto Action thumbnails")
    }
}

fn texture(ui: &Ui, sample: &Sample, plan: Option<&Plan>) -> TextureHandle {
    let mut pixels = sample.pixels.clone();
    if let Some(plan) = plan {
        plan.apply(
            &mut pixels,
            sample.size,
            sample.selection.as_ref(),
            [0, 0],
            sample.scale,
        );
    }
    let [width, height] = sample.size.map(|n| n as usize);
    // Neutral checks make white and black transparent artwork legible on
    // both themes and never enter the filter pipeline.
    for (n, pixel) in pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let check = if (n % width / 8 + n / width / 8) % 2 == 0 {
            176_u16
        } else {
            212
        };
        let alpha = u16::from(pixel[3]);
        for channel in &mut pixel[..3] {
            *channel = ((u16::from(*channel) * alpha + check * (255 - alpha) + 127) / 255) as u8;
        }
        pixel[3] = 255;
    }
    ui.ctx().load_texture(
        if plan.is_some() {
            "sue-auto-after"
        } else {
            "sue-auto-before"
        },
        egui::ColorImage::from_rgba_unmultiplied([width, height], &pixels),
        egui::TextureOptions::LINEAR,
    )
}

fn image(
    ui: &mut Ui,
    caption: &str,
    texture: &TextureHandle,
    theme: &Theme,
    zoom: Option<bool>,
) -> Option<[f32; 2]> {
    ui.vertical_centered(|ui| {
        note(ui, caption, theme);
        let [width, height] = texture.size().map(|n| n as f32);
        let limit = (ui.ctx().content_rect().height() * 0.195).clamp(72., 154.);
        let ratio = (ui.available_width() / width).min(limit / height);
        let image =
            egui::Image::new(texture).fit_to_exact_size(vec2(width * ratio, height * ratio));
        let Some(detail) = zoom else {
            ui.add(image);
            return None;
        };
        let response = ui
            .add(image.sense(egui::Sense::click()))
            .on_hover_cursor(if detail {
                egui::CursorIcon::ZoomOut
            } else {
                egui::CursorIcon::ZoomIn
            })
            .on_hover_text(if detail {
                tr!("auto-preview-fit")
            } else {
                tr!("auto-preview-zoom")
            });
        if !response.clicked() {
            return None;
        }
        let at = (response.interact_pointer_pos()? - response.rect.min) / response.rect.size();
        Some([at.x, at.y])
    })
    .inner
}

enum Change {
    Up(usize),
    Down(usize),
    Remove(usize),
}

fn step(
    ui: &mut Ui,
    theme: &Theme,
    index: usize,
    count: usize,
    row: &mut Row,
    change: &mut Option<Change>,
) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        let title = format!("{}. {}", index + 1, row.title.trim_end_matches("..."));
        let button = wm::Density::of(ui).icon_button();
        let room =
            (ui.available_width() - 3. * (button + ui.spacing().item_spacing.x) - 1.).max(52.);
        ui.allocate_ui_with_layout(
            vec2(room, button),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.set_min_width(room);
                if wm::checkbox(("auto-step", index), &title, row.checked)
                    .show(ui, theme)
                    .clicked()
                {
                    row.checked = !row.checked;
                    changed = true;
                }
            },
        );
        if wm::icon_button(("auto-up", index), Icon::ArrowUp, &tr!("move-up"))
            .enabled(index > 0)
            .show(ui, theme)
            .clicked()
        {
            *change = Some(Change::Up(index));
        }
        if wm::icon_button(("auto-down", index), Icon::ArrowDown, &tr!("move-down"))
            .enabled(index + 1 < count)
            .show(ui, theme)
            .clicked()
        {
            *change = Some(Change::Down(index));
        }
        if wm::icon_button(("auto-remove", index), Icon::Delete, &tr!("remove"))
            .show(ui, theme)
            .clicked()
        {
            *change = Some(Change::Remove(index));
        }
    });
    if !row.checked {
        return changed;
    }
    if let Some(problem) = &row.problem {
        note(ui, problem, theme);
    } else if let Some(spec) = row.index {
        for (param, field) in SCHEMAS[spec].fields.iter().enumerate() {
            let name = tr!(field.label);
            let mut value = f64::from(row.values[param]);
            if wm::slider(
                ("auto-parameter", index, param),
                &mut value,
                f64::from(field.min)..=f64::from(field.max),
            )
            .name(&name)
            .label(&name)
            .default_value(f64::from(field.initial))
            .decimals(if field.integer { 0 } else { 2 })
            .show(ui, theme)
            .changed()
            {
                row.values[param] = if field.integer { value.round() } else { value } as f32;
                changed = true;
            }
        }
        if row.dialog {
            note(ui, &tr!("auto-preview-dialog"), theme);
        }
    }
    changed
}

impl Preview {
    pub(crate) fn show(&mut self, ui: &mut Ui, theme: &Theme, arena: &sue_core::Arena) {
        let mut show_pages = false;
        ui.horizontal_wrapped(|ui| {
            ui.strong(tr!("auto-preview-name", name = self.name.as_str()));
            if let Some(book) = self.batch.as_mut() {
                if wm::checkbox("auto-book", &tr!("auto-book-toggle"), book.enabled)
                    .show(ui, theme)
                    .clicked()
                {
                    book.enabled = !book.enabled;
                    if !book.enabled
                        && let Ok(sample) = Sample::capture(arena, &self.target, None)
                    {
                        self.sample = sample;
                        self.textures = Textures::default();
                        book.showing = book
                            .pages
                            .iter()
                            .position(|p| {
                                p.layer.as_ref().is_ok_and(|t| t.layer == self.target.layer)
                            })
                            .unwrap_or(0);
                    }
                }
                show_pages = book.enabled;
                if show_pages {
                    let shown = &book.pages[book.showing];
                    note(ui, &shown.label, theme);
                    if !shown.checked {
                        note(ui, &tr!("auto-book-excluded"), theme);
                    }
                }
            }
            if !show_pages {
                note(ui, &self.scope, theme);
            }
        });
        let sample = &self.sample;
        let before = self
            .textures
            .before
            .get_or_insert_with(|| texture(ui, sample, None));
        let zoom = (sample.selection.is_none() && (sample.detail || sample.scale < 1.))
            .then_some(sample.detail);
        let mut clicked = None;
        ui.columns(2, |columns| {
            clicked = image(
                &mut columns[0],
                &tr!("auto-preview-before"),
                before,
                theme,
                zoom,
            );
            match &self.plan {
                Ok(plan) => {
                    let after = self
                        .textures
                        .after
                        .get_or_insert_with(|| texture(&columns[1], sample, Some(plan)));
                    let label = if sample.detail {
                        tr!("auto-preview-detail")
                    } else if sample.scale < 1. {
                        tr!("auto-preview-estimate")
                    } else {
                        tr!("auto-preview-after")
                    };
                    clicked = clicked.or(image(&mut columns[1], &label, after, theme, zoom));
                }
                Err(reason) => note(&mut columns[1], reason, theme),
            }
        });
        if let Some(point) = clicked {
            let source = self
                .batch
                .as_ref()
                .filter(|b| b.enabled)
                .and_then(|b| b.pages[b.showing].layer.as_ref().ok())
                .unwrap_or(&self.target);
            if let Ok(next) =
                Sample::capture_at(arena, source, None, (!sample.detail).then_some(point))
            {
                self.sample = next;
                self.textures = Textures::default();
                ui.ctx().request_repaint();
            }
        }
        if let Some(book) = self.batch.as_mut().filter(|b| b.enabled) {
            ui.horizontal_wrapped(|ui| {
                note(
                    ui,
                    &tr!("auto-book-layer", layer = book.name.as_str()),
                    theme,
                );
                for (all, key) in [(true, "auto-book-all"), (false, "auto-book-none")] {
                    if wm::button(key, &tr!(key)).show(ui, theme).clicked() {
                        for page in &mut book.pages {
                            page.checked = all && page.layer.is_ok();
                        }
                    }
                }
            });
            wm::ScrollView::vertical("auto-book-list")
                .max_height((ui.ctx().content_rect().height() - 434.).clamp(120., 260.))
                .auto_shrink(false, true)
                .show(ui, theme, |ui| {
                    for (i, page) in book.pages.iter_mut().enumerate() {
                        ui.horizontal_wrapped(|ui| match &page.layer {
                            Ok(target) => {
                                let room = (ui.available_width() - 96.).max(80.);
                                ui.allocate_ui_with_layout(
                                    vec2(room, wm::Density::of(ui).icon_button()),
                                    egui::Layout::left_to_right(egui::Align::Center),
                                    |ui| {
                                        ui.set_min_width(room);
                                        ui.style_mut().wrap_mode =
                                            Some(egui::TextWrapMode::Truncate);
                                        if wm::checkbox(
                                            ("auto-check-page", i),
                                            &page.label,
                                            page.checked,
                                        )
                                        .show(ui, theme)
                                        .clicked()
                                        {
                                            page.checked = !page.checked;
                                        }
                                    },
                                );
                                if wm::button(("auto-preview-page", i), &tr!("auto-book-show"))
                                    .enabled(i != book.showing)
                                    .show(ui, theme)
                                    .clicked()
                                    && let Ok(sample) = Sample::capture(arena, target, None)
                                {
                                    self.sample = sample;
                                    self.textures = Textures::default();
                                    book.showing = i;
                                    ui.ctx().request_repaint();
                                }
                            }
                            Err(reason) => note(ui, &format!("{}   {reason}", page.label), theme),
                        });
                    }
                });
            match book.validate() {
                Ok(()) => note(
                    ui,
                    &tr!(
                        if self.plan.as_ref().is_ok_and(|plan| plan.duplicate) {
                            "auto-book-copy"
                        } else {
                            "auto-book-info"
                        },
                        count = book.count(),
                        total = book.pages.len()
                    ),
                    theme,
                ),
                Err(reason) => note(ui, &reason, theme),
            }
            return;
        }
        let names: Vec<_> = SCHEMAS
            .iter()
            .map(|spec| plan::label(spec.command))
            .collect();
        let mut changed = false;
        let mut added = None;
        ui.horizontal(|ui| {
            let width = (ui.available_width() - 92.).max(72.);
            wm::dropdown("auto-add-kind", &mut self.add_index, &names)
                .label(&tr!("auto-preview-filter"))
                .width(width)
                .show(ui, theme);
            if wm::button("auto-add", &tr!("auto-preview-add"))
                .enabled(self.rows.len() < MAX_STEPS)
                .show(ui, theme)
                .clicked()
            {
                let command = SCHEMAS[self.add_index].command;
                let at = if command == "layer.duplicate" {
                    0
                } else {
                    self.rows.len()
                };
                self.rows.insert(at, Row::new(command, None, true, false));
                changed = true;
                added = Some(at);
            }
        });
        let count = self.rows.len();
        let mut change = None;
        wm::ScrollView::vertical("auto-preview-rows")
            .max_height((ui.ctx().content_rect().height() - 434.).clamp(120., 260.))
            .auto_shrink(false, true)
            .show(ui, theme, |ui| {
                for (index, row) in self.rows.iter_mut().enumerate() {
                    changed |= step(ui, theme, index, count, row, &mut change);
                    if added == Some(index) {
                        ui.scroll_to_cursor(Some(egui::Align::Center));
                    }
                }
            });
        if let Some(change) = change {
            match change {
                Change::Up(i) => self.rows.swap(i, i - 1),
                Change::Down(i) => self.rows.swap(i, i + 1),
                Change::Remove(i) => {
                    self.rows.remove(i);
                }
            }
            changed = true;
        }
        if changed {
            self.plan = Plan::compile(&self.rows);
            self.textures.after = None;
            self.saved = None;
            ui.ctx().request_repaint();
        }
        if let Some(saved) = &self.saved {
            note(ui, saved, theme);
        } else {
            note(ui, &tr!("auto-preview-note"), theme);
        }
    }
}
