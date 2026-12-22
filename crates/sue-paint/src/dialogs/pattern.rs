//! Draft-only pattern editor. A single cached repeat preview, no changes
//! to the canvas while browsing motifs or cancelling the dialog.

use egui::{TextureHandle, TextureOptions, Ui};
use sue_core::EntityId;
use sue_model::picture;
use sue_wm::ui::{Radius, checkbox, dropdown, form_grid, slider};
use sue_wm::{AppletContext, Theme};

use super::{Dialog, Outcome, note, tip};
use crate::doc::pattern::{self, Motif, Pattern};
use crate::studio::SuePaint;

#[cfg(test)]
mod tests;

#[derive(Clone)]
pub(crate) struct PatternDialog {
    picture: EntityId,
    layer: Option<EntityId>,
    original: Option<Pattern>,
    draft: Pattern,
    preview: Option<(Pattern, TextureHandle)>,
}

impl std::fmt::Debug for PatternDialog {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PatternDialog")
            .field("picture", &self.picture)
            .field("layer", &self.layer)
            .field("draft", &self.draft)
            .finish_non_exhaustive()
    }
}

impl SuePaint {
    pub(crate) fn open_pattern(&mut self, edit: Option<(EntityId, Pattern)>) {
        let Some(picture) = self.picture() else {
            return;
        };
        let original = edit.map(|(_, pattern)| pattern);
        let opaque = |[r, g, b]: [u8; 3]| [r, g, b, 255];
        let draft = original.unwrap_or_else(|| Pattern {
            ink: opaque(self.main),
            paper: opaque(self.sub),
            ..Pattern::preset(Motif::Ribbon)
        });
        self.dialog = Some(Dialog::Pattern(PatternDialog {
            picture,
            layer: edit.map(|(id, _)| id).or_else(|| self.layer()),
            original,
            draft,
            preview: None,
        }));
    }

    pub(super) fn pattern_ok(&mut self, cx: &mut AppletContext<'_>, form: PatternDialog) {
        let arena = &cx.world.arena;
        if self.picture() != Some(form.picture)
            || self.layer() != form.layer
            || form
                .layer
                .is_some_and(|layer| picture::picture_of(arena, layer) != Some(form.picture))
        {
            cx.fail(tr!("pattern-canvas-changed"));
            return;
        }
        if let Some(original) = form.original {
            let Some(layer) = form.layer else { return };
            match pattern::revise(arena, layer, original, form.draft) {
                Ok(Some(edit)) => {
                    Self::apply(cx, edit);
                }
                Ok(None) => {}
                Err(error) => cx.fail(error),
            }
            return;
        }
        let selection = self.doc().and_then(|doc| doc.selection.as_ref());
        match pattern::create(arena, form.picture, form.layer, form.draft, selection) {
            Ok((edit, id)) => {
                if Self::apply(cx, edit)
                    && let Some(doc) = self.doc_mut()
                {
                    doc.layer = Some(id);
                    doc.picked.clear();
                    doc.mask_edit = false;
                }
            }
            Err(error) => cx.fail(error),
        }
    }
}

fn name(kind: Motif) -> String {
    match kind {
        Motif::Ribbon => tr!("pattern-ribbon"),
        Motif::Contours => tr!("pattern-contours"),
        Motif::Twill => tr!("pattern-twill"),
        Motif::Fans => tr!("pattern-fans"),
        Motif::Inlay => tr!("pattern-inlay"),
    }
}

fn settings(kind: Motif) -> (String, String) {
    match kind {
        Motif::Ribbon => (tr!("pattern-bands"), tr!("pattern-bend")),
        Motif::Contours => (tr!("pattern-levels"), tr!("pattern-turbulence")),
        Motif::Twill => (tr!("pattern-threads"), tr!("pattern-ribs")),
        Motif::Fans => (tr!("pattern-fan-count"), tr!("pattern-spread")),
        Motif::Inlay => (tr!("pattern-cells"), tr!("pattern-star")),
    }
}

impl PatternDialog {
    /// Auto Actions store only the repeat settings. Playing on a different
    /// picture uses that picture's insertion point and current selection.
    pub(crate) fn action(&self) -> String {
        let p = self.draft;
        format!(
            "pattern:{},{},{},{},{},{},{:08x},{:08x},{}",
            p.motif.key(),
            p.size,
            p.detail,
            p.weight,
            p.variation,
            p.seed,
            u32::from_be_bytes(p.ink),
            u32::from_be_bytes(p.paper),
            u8::from(p.transparent)
        )
    }

    pub(crate) fn replay(&mut self, text: &str) -> bool {
        let Some(settings) = action_settings(text) else {
            return false;
        };
        if self.original.is_some() {
            return false;
        }
        self.draft = settings;
        true
    }

    pub(super) fn title(&self) -> String {
        if self.original.is_some() {
            tr!("pattern-edit")
        } else {
            tr!("pattern-new")
        }
    }

    /// Preserve the artist's colors when switching drawing rules. Each
    /// motif supplies its own starting density, stroke and repeat size.
    fn choose(&mut self, motif: Motif) {
        self.draft = Pattern {
            ink: self.draft.ink,
            paper: self.draft.paper,
            transparent: self.draft.transparent,
            ..Pattern::preset(motif)
        };
    }

    pub(super) fn show(&mut self, ui: &mut Ui, theme: &Theme) -> Outcome {
        form_grid(ui, "sue-pattern-editor", theme, |form| {
            let label = tr!("pattern-motif");
            form.row(&label, |ui| {
                let choices = Motif::ALL.map(name);
                let mut selected = Motif::ALL
                    .iter()
                    .position(|kind| *kind == self.draft.motif)
                    .unwrap_or_default();
                let response = dropdown("sue-pattern-motif", &mut selected, &choices)
                    .label(&label)
                    .show(ui, theme);
                if response.changed()
                    && let Some(&motif) = Motif::ALL.get(selected)
                {
                    self.choose(motif);
                }
                tip(response, &label, "", theme);
            });

            let (detail, variation) = settings(self.draft.motif);
            let show_seed = matches!(self.draft.motif, Motif::Ribbon | Motif::Contours);
            let px = tr!("px");
            let pattern = &mut self.draft;
            for (key, label, field, range, suffix) in [
                (
                    "size",
                    tr!("pattern-repeat"),
                    &mut pattern.size,
                    pattern::SIZES,
                    px.as_str(),
                ),
                ("detail", detail, &mut pattern.detail, pattern::DETAILS, ""),
                (
                    "weight",
                    tr!("pattern-weight"),
                    &mut pattern.weight,
                    pattern::WEIGHTS,
                    " %",
                ),
                (
                    "variation",
                    variation,
                    &mut pattern.variation,
                    pattern::VARIATIONS,
                    " %",
                ),
                (
                    "seed",
                    tr!("pattern-seed"),
                    &mut pattern.seed,
                    pattern::SEEDS,
                    "",
                ),
            ] {
                if key == "seed" && !show_seed {
                    continue;
                }
                form.row(&label, |ui| {
                    let mut value = f64::from(*field);
                    let response = slider(
                        ("sue-pattern", key),
                        &mut value,
                        f64::from(*range.start())..=f64::from(*range.end()),
                    )
                    .decimals(0)
                    .name(&label)
                    .suffix(suffix)
                    .show(ui, theme);
                    if response.changed() {
                        *field = value.round() as u32;
                    }
                    tip(response, &label, "", theme);
                });
            }
            form.row(&tr!("pattern-ink"), |ui| {
                sue_wm::color_button(ui, "sue-pattern-ink", &mut pattern.ink, true, theme);
            });
            form.row(&tr!("pattern-paper"), |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.add_enabled_ui(!pattern.transparent, |ui| {
                        sue_wm::color_button(
                            ui,
                            "sue-pattern-paper",
                            &mut pattern.paper,
                            true,
                            theme,
                        );
                    });
                    if checkbox(
                        "sue-pattern-clear",
                        &tr!("pattern-clear"),
                        pattern.transparent,
                    )
                    .show(ui, theme)
                    .clicked()
                    {
                        pattern.transparent = !pattern.transparent;
                    }
                });
            });
        });
        self.repeat_preview(ui, theme);
        note(ui, &tr!("pattern-hint"), theme);
        Outcome::Open
    }

    fn repeat_preview(&mut self, ui: &mut Ui, theme: &Theme) {
        if self
            .preview
            .as_ref()
            .is_none_or(|(before, _)| *before != self.draft)
        {
            let image =
                egui::ColorImage::from_rgba_unmultiplied([WIDTH, HEIGHT], &preview(self.draft));
            let texture =
                ui.ctx()
                    .load_texture("sue-pattern-repeat", image, TextureOptions::LINEAR);
            self.preview = Some((self.draft, texture));
        }
        let Some((_, texture)) = &self.preview else {
            return;
        };
        let width = ui.available_width().min(WIDTH as f32);
        let size = egui::vec2(width, width * HEIGHT as f32 / WIDTH as f32);
        let response = ui
            .vertical_centered(|ui| ui.add(egui::Image::new(texture).fit_to_exact_size(size)))
            .inner;
        ui.painter().rect_stroke(
            response.rect,
            theme.radius(Radius::Xs),
            theme.hairline(),
            egui::StrokeKind::Outside,
        );
    }
}

const WIDTH: usize = 384;
const HEIGHT: usize = 144;

fn action_settings(text: &str) -> Option<Pattern> {
    if text.len() > 96 {
        return None;
    }
    let mut fields = text.split(',');
    let kind = fields.next()?;
    let motif = Motif::ALL.into_iter().find(|item| item.key() == kind)?;
    let mut number = |range: std::ops::RangeInclusive<u32>| {
        let n = fields.next()?.parse::<u32>().ok()?;
        range.contains(&n).then_some(n)
    };
    let color = |text: &str| {
        if text.len() != 8 || !text.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        Some(u32::from_str_radix(text, 16).ok()?.to_be_bytes())
    };
    let settings = Pattern {
        motif,
        size: number(pattern::SIZES)?,
        detail: number(pattern::DETAILS)?,
        weight: number(pattern::WEIGHTS)?,
        variation: number(pattern::VARIATIONS)?,
        seed: number(pattern::SEEDS)?,
        ink: color(fields.next()?)?,
        paper: color(fields.next()?)?,
        transparent: match fields.next()? {
            "1" => true,
            "0" => false,
            _ => return None,
        },
    };
    fields.next().is_none().then_some(settings)
}

/// Show half-size repeats over a transparency grid. Keep the drawing
/// bounded even while a color or size control is dragged.
fn preview(mut draft: Pattern) -> Vec<u8> {
    draft.size = draft
        .size
        .clamp(*pattern::SIZES.start(), *pattern::SIZES.end());
    let twice = draft.size < *pattern::SIZES.start() * 2;
    if !twice {
        draft.size = draft.size.div_ceil(2);
    }
    let tile = draft.pixels();
    let side = draft.size as usize;
    let stride = if twice { 2 } else { 1 };
    // Preserve the ink of very small repeats. Average premultiplied
    // samples across a pixel, wrapping both axes on an odd-sized tile.
    let mut repeat = Vec::with_capacity(side * side);
    for y in 0..side {
        for x in 0..side {
            let mut sum = [0u32; 4];
            for dy in 0..stride {
                for dx in 0..stride {
                    let at = (((y * stride + dy) % side) * side + (x * stride + dx) % side) * 4;
                    let alpha = u32::from(tile[at + 3]);
                    for i in 0..3 {
                        sum[i] += u32::from(tile[at + i]) * alpha;
                    }
                    sum[3] += alpha;
                }
            }
            repeat.push(sum);
        }
    }
    let max = (stride * stride * 255) as u32;
    let mut out = Vec::with_capacity(WIDTH * HEIGHT * 4);
    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            let paper = if (x / 9 + y / 9).is_multiple_of(2) {
                246
            } else {
                217
            };
            let sample = repeat[(y % side) * side + x % side];
            for value in &sample[..3] {
                out.push(((*value + paper * (max - sample[3]) + max / 2) / max) as u8);
            }
            out.push(255);
        }
    }
    out
}
