//! An isolated preview keeps the paper, selection and undo history intact.
//! The full-size shadow is committed once, after the worker returns.

mod light;
#[cfg(test)]
mod tests;

use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::Duration;

use super::{Dialog, Footer, Outcome};
use crate::panels::ramp;
use crate::ramp::Look;
use crate::studio::SuePaint;
use egui::Ui;
use sue_core::{JobError, JobHandle, JobPool};
use sue_picture::shading::{
    Settings,
    layer::{self, Prepared, Rendered},
};
use sue_wm::{AppletContext, Theme, ui};

struct Pending(JobHandle<Rendered>);
impl Drop for Pending {
    fn drop(&mut self) {
        self.0.cancel();
    }
}

#[derive(Clone)]
pub(crate) struct Review {
    source: Prepared,
    revision: u64,
    light: light::Card,
    settings: Settings,
    pending: Option<Arc<Mutex<Pending>>>,
    rendered: Option<Rendered>,
    variation: bool,
    error: Option<String>,
}
impl std::fmt::Debug for Review {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Shading")
            .field("settings", &self.settings)
            .field("working", &self.pending.is_some())
            .finish_non_exhaustive()
    }
}
impl Review {
    fn new(source: Prepared, revision: u64) -> Self {
        let settings = source.settings().unwrap_or_else(|| Settings {
            reach: default_reach(source.size()),
            ..Settings::default()
        });
        let variation = source.edited();
        Self {
            light: light::Card::new(&source, variation),
            variation,
            source,
            revision,
            settings,
            pending: None,
            rendered: None,
            error: None,
        }
    }
    pub(super) fn footer(&self) -> Footer {
        Footer {
            accept: self.pending.is_none().then(|| {
                if self.variation {
                    tr!("shade-variation")
                } else if self.source.shadow().is_some() {
                    tr!("shade-relight")
                } else {
                    tr!("shade-apply")
                }
            }),
            cancel: Some(tr!("cancel")),
            ..Footer::default()
        }
    }
    pub(super) fn started(&mut self) -> bool {
        if self.rendered.is_some() {
            return false;
        }
        if self.pending.is_none() {
            static WORKERS: OnceLock<JobPool> = OnceLock::new();
            let pool = WORKERS.get_or_init(|| JobPool::new(1));
            let settings = self.settings;
            let source = self.source.clone();
            let job = pool.spawn("paint-shade", move |job| {
                if job.is_cancelled() {
                    return Err(tr!("shade-failed"));
                }
                source.generate(settings)
            });
            self.error = None;
            self.pending = Some(Arc::new(Mutex::new(Pending(job))));
        }
        true
    }

    pub(super) fn show(&mut self, ui: &mut Ui, theme: &Theme) -> Outcome {
        if let Some(work) = &self.pending {
            let result = work
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .0
                .try_take();
            match result {
                None => {
                    super::note(ui, &tr!("shade-working"), theme);
                    ui.ctx().request_repaint_after(Duration::from_millis(32));
                    return Outcome::Invalid;
                }
                Some(Ok(tile)) => {
                    self.pending = None;
                    self.rendered = Some(tile);
                    return Outcome::Ok;
                }
                Some(Err(error)) => {
                    self.pending = None;
                    self.error = Some(match error {
                        JobError::Failed(msg) => msg,
                        _ => tr!("shade-failed"),
                    });
                    ui.ctx().request_repaint();
                }
            }
        }
        if let Some(message) = self.error.as_deref() {
            super::note(ui, message, theme);
        }
        let before = self.settings;
        self.light.show(ui, &mut self.settings, theme);
        let original_reach = default_reach(self.source.size());
        controls(ui, &mut self.settings, original_reach, theme);
        if self.source.edited() {
            super::note(ui, &tr!("shade-light-keep"), theme);
        } else if self.source.shadow().is_some() {
            if ui::checkbox("shade-keep", &tr!("shade-keep"), self.variation)
                .show(ui, theme)
                .clicked()
            {
                self.variation = !self.variation;
                self.light = light::Card::new(&self.source, self.variation);
            }
        } else if self.source.grouping() > 0 {
            super::note(
                ui,
                &tr!("shade-wrap-flats", count = self.source.grouping()),
                theme,
            );
        } else {
            super::note(ui, &tr!("shade-note"), theme);
        }
        if self.settings != before {
            self.error = None;
            ui.ctx().request_repaint();
        }
        Outcome::Open
    }
    pub(crate) fn action(&self) -> String {
        let mode = if self.variation { "keep," } else { "" };
        format!("shade:{mode}{}", self.settings.recipe())
    }
    pub(crate) fn replay(&mut self, text: &str) -> bool {
        let keep = text.strip_prefix("keep,");
        let Some(settings) = parse(keep.unwrap_or(text)) else {
            return false;
        };
        self.settings = settings;
        self.variation = self.source.edited() || (keep.is_some() && self.source.shadow().is_some());
        self.light = light::Card::new(&self.source, self.variation);
        true
    }
}

fn default_reach([w, h]: [u32; 2]) -> f32 {
    (w.min(h) as f32 / 12.).round().clamp(4., 384.)
}

fn parse(text: &str) -> Option<Settings> {
    Settings::from_recipe(text)
}

impl SuePaint {
    pub(crate) fn open_shading(&mut self, cx: &mut AppletContext<'_>) {
        let (Some(doc), Some(id)) = (self.doc(), self.layer()) else {
            return;
        };
        let arena = &cx.world.arena;
        let picked = self.picked_layers(arena);
        match layer::prepare_picked(arena, doc.picture, id, &picked, doc.selection.as_ref()) {
            Ok(source) => {
                self.dialog = Some(Dialog::Shade(Box::new(Review::new(
                    source,
                    arena.revision(),
                ))))
            }
            Err(message) => cx.fail(message),
        }
    }
    pub(super) fn shade_ok(&mut self, cx: &mut AppletContext<'_>, review: &mut Review) -> bool {
        let Some(tile) = review.rendered.take() else {
            return false;
        };
        if review.revision != cx.world.arena.revision()
            || self.layer() != Some(review.source.layer())
            || self.picture() != Some(review.source.picture())
            || !review.source.matches_input(
                &self.picked_layers(&cx.world.arena),
                self.doc().and_then(|doc| doc.selection.as_ref()),
            )
        {
            cx.fail(tr!("shade-changed"));
            return false;
        }
        match review.source.apply(&cx.world.arena, tile, review.variation) {
            Ok((edit, id)) => {
                if Self::apply(cx, edit)
                    && let Some(doc) = self.doc_mut()
                {
                    doc.layer = Some(id);
                    doc.picked.clear();
                    doc.mask_edit = false;
                    return true;
                }
            }
            Err(message) => cx.fail(message),
        }
        false
    }
}

/// One shadow color for all, or each color's own. Its own color covers
/// what is under it, so it starts at full strength.
fn from_each(settings: &mut Settings, own: bool) {
    settings.ramp = own.then(Look::default);
    settings.strength = if own {
        1.0
    } else {
        Settings::default().strength
    };
}

fn controls(ui: &mut Ui, settings: &mut Settings, reach: f32, theme: &Theme) {
    let defaults = Settings {
        reach,
        ..Settings::default()
    };
    let cel = tr!("shade-cel");
    let soft = tr!("shade-soft");
    let photo = tr!("shade-photo");
    ui::form_grid(ui, "shade-controls", theme, |form| {
        form.row(&tr!("shade-style"), |ui| {
            let mut choice = if settings.bands > 0 {
                0
            } else if !settings.regions && settings.detail > 0. {
                2
            } else {
                1
            };
            if ui::dropdown("shade-style", &mut choice, &[cel, soft, photo])
                .label(&tr!("shade-style"))
                .show(ui, theme)
                .changed()
            {
                let (bands, regions, detail) = match choice {
                    0 => (2, true, 0.),
                    1 => (0, true, 0.),
                    _ => (0, false, 0.52),
                };
                settings.bands = bands;
                settings.regions = regions;
                settings.detail = detail;
            }
        });
        let mut bands = f32::from(settings.bands);
        for (key, name, value, default, max, suffix) in [
            (
                "direction",
                tr!("shade-angle"),
                &mut settings.angle,
                defaults.angle,
                360.,
                "°",
            ),
            (
                "elevation",
                tr!("shade-elevation"),
                &mut settings.elevation,
                defaults.elevation,
                90.,
                "°",
            ),
            (
                "reach",
                tr!("shade-reach"),
                &mut settings.reach,
                defaults.reach,
                2048.,
                " px",
            ),
            (
                "strength",
                tr!("shade-strength"),
                &mut settings.strength,
                defaults.strength,
                1.,
                "%",
            ),
            ("bands", tr!("shade-bands"), &mut bands, 2., 8., ""),
            (
                "detail",
                tr!("shade-detail"),
                &mut settings.detail,
                defaults.detail,
                1.,
                "%",
            ),
        ] {
            if key == "bands" && *value == 0. {
                continue;
            }
            let factor = if max == 1. { 100. } else { 1. };
            let min = if matches!(key, "reach" | "bands") {
                1.
            } else {
                0.
            };
            form.row(&name, |ui| {
                let mut raw = f64::from(*value * factor);
                let slider = ui::slider(("shade", key), &mut raw, min..=f64::from(max * factor))
                    .name(&name)
                    .default_value(f64::from(default * factor))
                    .suffix(suffix)
                    .decimals(0);
                let slider = if key == "reach" {
                    slider.logarithmic()
                } else {
                    slider
                };
                if slider.show(ui, theme).changed() {
                    *value = raw.round() as f32 / factor;
                }
            });
        }
        settings.bands = bands as u8;
        form.row(&tr!("shade-color"), |ui| {
            let mut own = usize::from(settings.ramp.is_some());
            let names = [tr!("shade-one-color"), tr!("shade-own-colors")];
            let response = ui::dropdown("shade-source", &mut own, &names)
                .label(&tr!("shade-color"))
                .show(ui, theme);
            let changed = response.changed();
            ui::tooltip(
                response,
                &ui::Tip::new(&tr!("shade-color")).help(&tr!("shade-own-help")),
                theme,
            );
            if changed {
                from_each(settings, own == 1);
            }
        });
        if let Some(look) = &mut settings.ramp {
            form.row(&tr!("ramp-start"), |ui| {
                let width = ui.available_width();
                ramp::start_menu(ui, look, width, theme);
            });
            for bar in ramp::LookBar::all(*look) {
                form.row(&bar.name, |ui| {
                    let mut value = bar.value;
                    let response = bar.slider(&mut value).show(ui, theme);
                    let changed = response.changed();
                    ui::tooltip(response, &ui::Tip::new(&bar.name).help(&bar.help), theme);
                    if changed {
                        bar.put(look, value);
                    }
                });
            }
        } else {
            form.row(&tr!("color-2"), |ui| {
                let [r, g, b] = settings.color;
                let mut rgba = [r, g, b, 255];
                if sue_wm::color_button(ui, "shade-color", &mut rgba, false, theme).changed {
                    settings.color = [rgba[0], rgba[1], rgba[2]];
                }
            });
        }
        form.wide(|ui| {
            ui.horizontal_wrapped(|ui| {
                if ui::checkbox("shade-regions", &tr!("shade-region"), settings.regions)
                    .show(ui, theme)
                    .clicked()
                {
                    settings.regions = !settings.regions;
                }
                if ui::button("shade-reset", &tr!("shade-reset"))
                    .show(ui, theme)
                    .clicked()
                {
                    let own = settings.ramp.is_some();
                    *settings = defaults;
                    from_each(settings, own);
                }
            });
        });
    });
}
