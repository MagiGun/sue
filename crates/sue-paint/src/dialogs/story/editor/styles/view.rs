//! One bounded raster of the current proposal, refreshed on edits only.

use egui::{
    Color32, CornerRadius, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Ui, Vec2, vec2,
};
use sue_wm::ui::{
    self, Space, TextRole, button, checkbox, dropdown, heading, number_field, text_field,
};
use sue_wm::{AppletContext, Theme};

use super::{Entry, Lettering, Look, Review, StoryEditor, Workshop, fit};
use crate::dialogs::note;

#[derive(Clone)]
pub(super) struct Proof {
    result: Review,
    texture: egui::TextureHandle,
    outline: Option<Rect>,
    light_ink: bool,
}

impl std::fmt::Debug for Proof {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Lettering proof")
            .field(&self.result)
            .finish()
    }
}

impl Proof {
    fn new(ctx: &egui::Context, draft: &Lettering, result: Review) -> Self {
        const WIDTH: u32 = 640;
        const HEIGHT: u32 = 320;
        let size = vec2(WIDTH as f32, HEIGHT as f32);
        let frame = result.frame;
        let framed = frame.is_finite() && frame.is_positive() && draft.path.is_empty();
        let mut region = result
            .measure
            .bounds
            .map(fit::rect)
            .filter(|r| r.is_finite() && r.is_positive())
            .unwrap_or_else(|| Rect::from_center_size(Pos2::from(draft.at), Vec2::ONE));
        if framed {
            region = region.union(frame)
        }
        let scale = ((size.x - 28.) / region.width())
            .min((size.y - 28.) / region.height())
            .min(6.);
        let point = |p: Pos2| (size * 0.5).to_pos2() + (p - region.center()) * scale;
        let outline = framed.then(|| Rect::from_min_max(point(frame.min), point(frame.max)));
        let [r, g, b] = draft.rgb.map(u32::from);
        let light_ink = 3 * r + 6 * g + b > 1500;
        let mut pixels = vec![0; (WIDTH * HEIGHT * 4) as usize];
        if result.measure.bounds.is_some() && scale.is_finite() && scale > 0. {
            let path: Vec<[f32; 2]> = draft
                .path
                .iter()
                .map(|&p| point(Pos2::from(p)).into())
                .collect();
            let mut spec = draft.spec();
            spec.at = point(Pos2::from(spec.at)).into();
            spec.size *= scale;
            spec.path = &path;
            let _ = sue_type::raster::draw_runs(&mut pixels, WIDTH, HEIGHT, &spec, &draft.runs());
        }
        let image =
            egui::ColorImage::from_rgba_unmultiplied([WIDTH as usize, HEIGHT as usize], &pixels);
        let texture = ctx.load_texture("lettering-preview", image, egui::TextureOptions::LINEAR);
        Self {
            result,
            texture,
            outline,
            light_ink,
        }
    }

    fn lettering_picture(&self, ui: &mut Ui, theme: &Theme) {
        let size = self.texture.size_vec2();
        let width = ui
            .available_width()
            .clamp(1., size.x.min(ui::Density::Regular.row() * 18.5));
        let (area, _) = ui.allocate_exact_size(size * (width / size.x), Sense::hover());
        let painter = ui.painter_at(area);
        let paper = if self.light_ink {
            Color32::from_gray(36)
        } else {
            Color32::WHITE
        };
        painter.rect_filled(area, CornerRadius::ZERO, paper);
        if let Some(outline) = self.outline {
            let map = |p: Pos2| area.min + p.to_vec2() * (area.width() / size.x);
            let color = if self.result.overset {
                let warning = theme.warning();
                if ui::contrast(warning, paper) >= ui::EDGE_CONTRAST {
                    warning
                } else if self.light_ink {
                    Color32::WHITE
                } else {
                    Color32::BLACK
                }
            } else {
                Color32::from_rgb(36, 139, 183)
            };
            painter.rect_stroke(
                Rect::from_min_max(map(outline.min), map(outline.max)),
                CornerRadius::ZERO,
                Stroke::new(Theme::STRONG_STROKE, color),
                StrokeKind::Inside,
            );
        }
        painter.image(
            self.texture.id(),
            area,
            Rect::from_min_size(Pos2::ZERO, Vec2::ONE),
            crate::panels::run_button::UNTINTED,
        );
    }
}

fn pixels(
    ui: &mut Ui,
    theme: &Theme,
    label: &str,
    value: &mut f32,
    range: std::ops::RangeInclusive<f64>,
) -> bool {
    let mut number = f64::from(*value);
    let width = (ui.available_width() - 98.).clamp(52., 154.);
    ui::form_row(ui, label, width, theme, |ui| {
        number_field(("lettering", label), &mut number)
            .label(label)
            .suffix(&tr!("px"))
            .speed(if *range.end() > 4096. { 1. } else { 0.25 })
            .range(range)
            .decimals(1)
            .width(84.)
            .show(ui, theme);
    });
    let changed = number as f32 != *value;
    *value = number as f32;
    changed
}

fn summary(look: &Look) -> String {
    let mut names = vec![if look.font.is_empty() {
        tr!("default-font-inter")
    } else {
        look.font.clone()
    }];
    for (on, name) in [
        (look.style.bold, tr!("bold")),
        (look.style.italic, tr!("italic")),
        (look.style.underline, tr!("underline")),
        (look.style.strike, tr!("strike-through")),
    ] {
        if on {
            names.push(name)
        }
    }
    names.push(crate::color::hex(look.rgb));
    names.join(", ")
}

impl Workshop {
    fn save_style(&mut self, entry: &Entry, cx: &AppletContext<'_>) -> Result<(), String> {
        let mut next = self.shelf.clone();
        let (draft, result) = self.proposed(entry);
        if self.target.shrink && !result.safe(true) {
            return Err(tr!("lettering-check-preview"));
        }
        next.add(&self.name, Look::of(&draft))?;
        self.shelf
            .replace(crate::colorsets::folder(cx).as_deref(), next)?;
        self.select(self.shelf.0.len());
        self.name.clear();
        Ok(())
    }

    fn remove_style(&mut self, cx: &AppletContext<'_>) -> Result<(), String> {
        let mut next = self.shelf.clone();
        next.0.remove(self.selected - 1);
        self.shelf
            .replace(crate::colorsets::folder(cx).as_deref(), next)?;
        self.select(0);
        Ok(())
    }

    fn presets(&mut self, ui: &mut Ui, entry: &Entry, cx: &AppletContext<'_>, theme: &Theme) {
        heading(ui, &tr!("lettering-presets"), theme);
        let mut selected = self.selected;
        let current = tr!("lettering-draft");
        let options: Vec<&str> = std::iter::once(current.as_str())
            .chain(self.shelf.0.iter().map(|(name, _)| name.as_str()))
            .collect();
        let changed = dropdown("lettering-preset", &mut selected, &options)
            .label(&tr!("lettering-presets"))
            .width(ui.available_width().max(1.))
            .enabled(options.len() > 1)
            .show(ui, theme)
            .changed();
        if changed {
            self.select(selected)
        }
        ui.horizontal_wrapped(|ui| {
            let label = tr!("lettering-name");
            text_field("lettering-name", &mut self.name)
                .hint(&label)
                .label(&label)
                .width((ui.available_width() - 112.).clamp(82., 190.))
                .show(ui, theme);
            if button("lettering-save", &tr!("lettering-save"))
                .enabled(!self.name.trim().is_empty())
                .show(ui, theme)
                .clicked()
            {
                self.notice = Some(
                    self.save_style(entry, cx)
                        .map_or_else(|message| message, |_| tr!("lettering-saved")),
                );
            }
        });
        if self.selected > 0 {
            let name = if self.removing {
                tr!("lettering-confirm")
            } else {
                tr!("lettering-remove")
            };
            if button("lettering-remove", &name).show(ui, theme).clicked() {
                if self.removing {
                    self.notice = self.remove_style(cx).err();
                } else {
                    self.removing = true
                }
            }
        }
        let mut look = self.look.clone();
        if self.keep_ink {
            look.rgb = self.source.rgb
        }
        note(ui, &summary(&look), theme);
        let leading = if look.leading > 0. { look.leading } else { 1. };
        note(
            ui,
            &tr!(
                "lettering-spacing",
                tracking = format!("{:.2}", look.tracking),
                leading = format!("{leading:.2}")
            ),
            theme,
        );
        let size = pixels(
            ui,
            theme,
            &tr!("lettering-size"),
            &mut self.look.size,
            1.0..=4096.,
        );
        if size {
            self.proof = None
        }
        if self.selected > 0
            && checkbox("lettering-ink", &tr!("lettering-ink"), self.keep_ink)
                .show(ui, theme)
                .clicked()
        {
            self.keep_ink = !self.keep_ink;
            self.proof = None;
        }
    }

    fn fitting(&mut self, ui: &mut Ui, theme: &Theme) {
        if !self.source.path.is_empty() {
            note(ui, &tr!("lettering-curve"), theme);
            return;
        }
        ui::divider(ui, theme);
        let target = &mut self.target;
        let mut changed = false;
        if target.balloon.is_some() {
            if checkbox(
                "lettering-balloon",
                &tr!("lettering-balloon"),
                target.use_balloon,
            )
            .show(ui, theme)
            .clicked()
            {
                target.use_balloon = !target.use_balloon;
                changed = true;
            }
        } else {
            heading(ui, &tr!("lettering-box"), theme);
        }
        if target.use_balloon {
            changed |= pixels(
                ui,
                theme,
                &tr!("lettering-padding"),
                &mut target.padding,
                0.0..=1024.,
            );
        } else {
            changed |= pixels(
                ui,
                theme,
                &tr!("width-2"),
                &mut target.size.x,
                1.0..=100_000.,
            );
            changed |= pixels(
                ui,
                theme,
                &tr!("height-2"),
                &mut target.size.y,
                1.0..=100_000.,
            );
        }
        changed |= pixels(
            ui,
            theme,
            &tr!("lettering-minimum"),
            &mut target.minimum,
            1.0..=4096.,
        );
        if checkbox("lettering-shrink", &tr!("lettering-shrink"), target.shrink)
            .show(ui, theme)
            .clicked()
        {
            target.shrink = !target.shrink;
            changed = true;
        }
        if changed {
            self.proof = None;
            self.notice = None;
        }
    }

    fn preview(&mut self, ui: &mut Ui, entry: &Entry, theme: &Theme) {
        if self
            .proof
            .as_ref()
            .is_none_or(|proof| proof.result.font_pending && sue_wm::fonts::ready())
        {
            let (draft, result) = self.proposed(entry);
            self.proof = Some(Proof::new(ui.ctx(), &draft, result));
        }
        let Some(proof) = &self.proof else { return };
        let result = proof.result;
        let size = |v: f32| format!("{v:.1}");
        heading(
            ui,
            &tr!(
                "lettering-size-change",
                before = size(self.source.size),
                after = size(result.size)
            ),
            theme,
        );
        proof.lettering_picture(ui, theme);
        if self.source.path.is_empty() {
            let [w, h]: [f32; 2] = result.frame.size().into();
            note(
                ui,
                &tr!(
                    "lettering-outline",
                    width = w.max(0.).floor() as u32,
                    height = h.max(0.).floor() as u32
                ),
                theme,
            );
        }
        let mut messages = Vec::new();
        if entry.locked {
            messages.push(tr!("story-text-protected"))
        }
        if result.font_pending {
            messages.push(tr!("lettering-fonts"));
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(200));
        } else if result.font_missing {
            messages.push(tr!("lettering-no-font"))
        }
        if result.measure.missing > 0 {
            messages.push(tr!("story-text-missing", count = result.measure.missing))
        }
        if result.measure.bounds.is_none() {
            messages.push(tr!("story-no-ink"))
        }
        if result.clipped {
            messages.push(tr!("story-text-clipped"))
        }
        if self.source.path.is_empty() && result.overset {
            messages.push(if self.target.shrink {
                tr!("lettering-limit")
            } else {
                tr!("lettering-overset")
            });
        }
        if result.small && self.source.path.is_empty() {
            messages.push(tr!("lettering-small"))
        }
        if !messages.is_empty() {
            ui.add(
                egui::Label::new(
                    RichText::new(messages.join(" "))
                        .font(theme.text_font(TextRole::Caption))
                        .color(theme.warning()),
                )
                .wrap(),
            );
        }
    }

    pub(in crate::dialogs::story::editor) fn show(
        &mut self,
        ui: &mut Ui,
        editor: &mut StoryEditor,
        cx: &AppletContext<'_>,
        theme: &Theme,
    ) -> bool {
        let entry = &editor.entries[editor.current];
        let mut keep = true;
        let mut reset = false;
        ui.horizontal_wrapped(|ui| {
            if button("lettering-back", &tr!("script-back"))
                .show(ui, theme)
                .clicked()
            {
                keep = false
            }
            ui.label(RichText::new(tr!("lettering-styles")).strong());
            ui.label(entry.title());
            if entry.staged.is_some()
                && button("lettering-reset", &tr!("lettering-reset"))
                    .show(ui, theme)
                    .clicked()
            {
                reset = true;
            }
        });
        ui::divider(ui, theme);
        let room = ui.available_width();
        if room < 580. {
            self.presets(ui, entry, cx, theme);
            self.fitting(ui, theme);
            self.preview(ui, entry, theme);
        } else {
            let left = (room * 0.39).clamp(264., 340.);
            let gap = theme.space(Space::P16);
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                ui.vertical(|ui| {
                    ui.set_width(left);
                    self.presets(ui, entry, cx, theme);
                    self.fitting(ui, theme);
                });
                ui.vertical(|ui| {
                    ui.set_width(room - left - gap);
                    self.preview(ui, entry, theme);
                });
            });
        }
        if let Some(message) = &self.notice {
            note(ui, message, theme)
        }
        ui::divider(ui, theme);
        let enabled = !entry.locked
            && self
                .proof
                .as_ref()
                .is_some_and(|proof| proof.result.safe(self.target.shrink));
        let mut stage = false;
        ui.horizontal_wrapped(|ui| {
            stage = button("lettering-stage", &tr!("lettering-stage"))
                .primary()
                .enabled(enabled)
                .show(ui, theme)
                .clicked();
            note(ui, &tr!("lettering-instructions"), theme);
        });
        if reset {
            let entry = &mut editor.entries[editor.current];
            if let Some(staged) = entry.staged.take() {
                staged.before.put(&mut entry.draft);
                entry.updated();
            }
            return false;
        }
        if stage {
            match self.stage(editor, &cx.world.arena) {
                Ok(()) => return false,
                Err(message) => self.notice = Some(message),
            }
        }
        keep
    }
}
