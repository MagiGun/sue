//! An isolated preview keeps the paper, selection and undo history intact.
//! The full-size shadow is committed once, after the worker returns.

mod light;
#[cfg(test)]
mod tests;

use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::Duration;

use super::{Dialog, Footer, Outcome};
use crate::studio::SuePaint;
use egui::Ui;
use sue_core::{JobError, JobHandle, JobPool, RasterTile2D};
use sue_picture::shading::{
    Settings,
    layer::{self, Prepared},
};
use sue_wm::{AppletContext, Theme, ui};

struct Pending(JobHandle<RasterTile2D>);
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
    rendered: Option<RasterTile2D>,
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
        let settings = Settings {
            reach: default_reach(source.size()),
            ..Settings::default()
        };
        Self {
            light: light::Card::new(&source),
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
            accept: self.pending.is_none().then(|| tr!("shade-apply")),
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
                source.render(settings)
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
        if self.settings != before {
            self.error = None;
            ui.ctx().request_repaint();
        }
        Outcome::Open
    }
    pub(crate) fn action(&self) -> String {
        let Settings {
            angle,
            elevation,
            reach,
            strength,
            color: [r, g, b],
            detail,
            bands,
            regions,
        } = self.settings;
        format!(
            "shade:v1,{angle},{elevation},{reach},{strength},{r},{g},{b},{detail},{bands},{regions}"
        )
    }
    pub(crate) fn replay(&mut self, text: &str) -> bool {
        let Some(settings) = parse(text) else {
            return false;
        };
        self.settings = settings;
        true
    }
}

fn default_reach([w, h]: [u32; 2]) -> f32 {
    (w.min(h) as f32 / 12.).round().clamp(4., 384.)
}

fn parse(text: &str) -> Option<Settings> {
    if text.len() > 200 {
        return None;
    }
    let parts: Vec<_> = text.split(',').collect();
    let [
        "v1",
        angle,
        elevation,
        reach,
        strength,
        r,
        g,
        b,
        detail,
        bands,
        regions,
    ] = parts.as_slice()
    else {
        return None;
    };
    let number =
        |s: &str, lo: f32, hi: f32| s.parse::<f32>().ok().filter(|v| (lo..=hi).contains(v));
    let bands = bands.parse::<u8>().ok()?;
    if bands > 8 {
        return None;
    }
    Some(Settings {
        angle: number(angle, 0., 360.)?,
        elevation: number(elevation, 0., 90.)?,
        reach: number(reach, 1., 2048.)?,
        strength: number(strength, 0., 1.)?,
        color: [r.parse().ok()?, g.parse().ok()?, b.parse().ok()?],
        detail: number(detail, 0., 1.)?,
        bands,
        regions: regions.parse().ok()?,
    })
}

impl SuePaint {
    pub(crate) fn open_shading(&mut self, cx: &mut AppletContext<'_>) {
        let (Some(doc), Some(id)) = (self.doc(), self.layer()) else {
            return;
        };
        let arena = &cx.world.arena;
        match layer::prepare(arena, doc.picture, id, doc.selection.as_ref()) {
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
        {
            cx.fail(tr!("shade-changed"));
            return false;
        }
        match review.source.insert(&cx.world.arena, tile) {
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
            let [r, g, b] = settings.color;
            let mut rgba = [r, g, b, 255];
            if sue_wm::color_button(ui, "shade-color", &mut rgba, false, theme).changed {
                settings.color = [rgba[0], rgba[1], rgba[2]];
            }
        });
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
                    *settings = defaults;
                }
            });
        });
        form.wide(|ui| super::note(ui, &tr!("shade-note"), theme));
    });
}
