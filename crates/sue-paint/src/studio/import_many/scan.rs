//! Optional preparation of paper animation. The ordinary sequence importer
//! stays in charge of naming, timing, holds and the single undo step.

mod pegs;
mod prepare;
#[cfg(test)]
mod tests;

use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::Duration;

use egui::{ColorImage, Rect, Sense, TextureHandle, TextureOptions, Ui, pos2};
use sue_core::{JobError, JobHandle, JobPool};
use sue_wm::Theme;
use sue_wm::ui::{Space, button, checkbox, dropdown, form_grid, number_field};

use crate::dialogs::{Outcome, note};
use prepare::Review;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Margin {
    Top,
    Bottom,
    Left,
    Right,
}

#[derive(Clone, Copy, Debug)]
struct Options {
    register: bool,
    margin: Margin,
    depth: f64,
    clear_pegs: bool,
    ink: bool,
    paper: f64,
    dust: bool,
    speck: f64,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            register: true,
            margin: Margin::Bottom,
            depth: 20.,
            clear_pegs: false,
            ink: false,
            paper: 245.,
            dust: false,
            speck: 2.,
        }
    }
}

struct Checking(JobHandle<Review>);

impl Drop for Checking {
    fn drop(&mut self) {
        self.0.cancel();
    }
}

#[derive(Clone)]
struct Ready {
    result: Arc<Review>,
    index: usize,
    skip: bool,
    preview: Option<TextureHandle>,
}

#[derive(Clone, Default)]
struct Session {
    options: Options,
    work: Option<Arc<Mutex<Checking>>>,
    ready: Option<Ready>,
    error: Option<String>,
}

/// Only a size and an empty option in an ordinary import. A running
/// review holds the input files' fitted pixels, never a document copy.
#[derive(Clone)]
pub(super) struct Scan {
    canvas: [u32; 2],
    session: Option<Box<Session>>,
}

impl std::fmt::Debug for Scan {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Scan")
            .field("canvas", &self.canvas)
            .field("enabled", &self.session.is_some())
            .finish()
    }
}

impl Scan {
    pub fn new(canvas: [u32; 2]) -> Self {
        Self {
            canvas,
            session: None,
        }
    }

    /// A further drop can change the first drawing and the common fit.
    pub fn invalidate(&mut self) {
        if let Some(session) = self.session.as_mut() {
            session.work = None;
            session.ready = None;
            session.error = None;
        }
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        paths: &[PathBuf],
        exposure: f32,
        theme: &Theme,
    ) -> Outcome {
        if checkbox("scan-enable", &tr!("scan-prepare"), self.session.is_some())
            .show(ui, theme)
            .clicked()
        {
            self.session = self.session.is_none().then(Box::default);
        }
        let Some(session) = self.session.as_mut() else {
            return Outcome::Open;
        };
        if session.work.is_some() {
            session.poll(ui);
        }
        if let Some(ready) = &mut session.ready {
            ready.show(ui, theme, paths);
            if button("scan-back", &tr!("scan-back"))
                .show(ui, theme)
                .clicked()
            {
                session.ready = None;
            } else if ready.result.approved(ready.skip) {
                return Outcome::Open;
            }
        } else if session.work.is_none() {
            session.settings(ui, theme);
            if session.options.register
                && let Some(file) = paths.first().and_then(|p| p.file_name())
            {
                note(
                    ui,
                    &tr!("scan-reference", file = file.to_string_lossy()),
                    theme,
                );
            }
            if let Some(error) = &session.error {
                ui.colored_label(theme.danger(), error);
            }
            let options = session.options;
            if button("scan-check", &tr!("scan-check"))
                .enabled(options.register || options.ink || options.dust)
                .show(ui, theme)
                .clicked()
            {
                session.start(paths, self.canvas, exposure);
                ui.ctx().request_repaint();
            }
            note(ui, &tr!("scan-check-first"), theme);
        }
        // Require a completed review and affirmative consent to omit
        // failures, including when Enter is used in place of the button.
        Outcome::Invalid
    }

    pub fn checked(&self, count: usize, size: Option<[u32; 2]>) -> Result<Option<&Review>, String> {
        let Some(session) = &self.session else {
            return Ok(None);
        };
        let ready = session
            .ready
            .as_ref()
            .ok_or_else(|| tr!("scan-check-first"))?;
        if size != Some(self.canvas)
            || count != ready.result.frames.len()
            || !ready.result.approved(ready.skip)
        {
            return Err(tr!("scan-check-first"));
        }
        Ok(Some(&ready.result))
    }
}

impl Session {
    fn settings(&mut self, ui: &mut Ui, theme: &Theme) {
        let op = &mut self.options;
        let toggle = |ui: &mut Ui, key: &'static str, label: String, on: &mut bool| {
            if checkbox(key, &label, *on).show(ui, theme).clicked() {
                *on = !*on;
            }
        };
        toggle(ui, "scan-register", tr!("scan-register"), &mut op.register);
        if op.register {
            note(ui, &tr!("scan-mark-help"), theme);
            form_grid(ui, "scan-pegs", theme, |grid| {
                let edge = tr!("scan-edge");
                grid.row(&edge, |ui| {
                    let marks = [Margin::Top, Margin::Bottom, Margin::Left, Margin::Right];
                    let labels = [
                        tr!("scan-top"),
                        tr!("scan-bottom"),
                        tr!("scan-left"),
                        tr!("scan-right"),
                    ];
                    let mut chosen = marks
                        .iter()
                        .position(|side| *side == op.margin)
                        .unwrap_or(1);
                    if dropdown("scan-margin", &mut chosen, &labels)
                        .label(&edge)
                        .show(ui, theme)
                        .changed()
                    {
                        op.margin = marks[chosen];
                    }
                });
                let label = tr!("scan-depth");
                grid.row(&label, |ui| {
                    number_field("scan-depth", &mut op.depth)
                        .label(&label)
                        .range(5.0..=35.0)
                        .decimals(0)
                        .suffix("%")
                        .show(ui, theme);
                });
            });
            toggle(ui, "scan-clear", tr!("scan-clear"), &mut op.clear_pegs);
        }
        toggle(ui, "scan-ink", tr!("scan-ink"), &mut op.ink);
        toggle(ui, "scan-dust", tr!("scan-dust"), &mut op.dust);
        if op.dust || op.ink {
            form_grid(ui, "scan-cleanup", theme, |grid| {
                let white = tr!("scan-paper");
                grid.row(&white, |ui| {
                    number_field("scan-white", &mut op.paper)
                        .label(&white)
                        .range(96.0..=255.0)
                        .decimals(0)
                        .show(ui, theme);
                });
                if op.dust {
                    let label = tr!("scan-speck");
                    grid.row(&label, |ui| {
                        number_field("scan-speck", &mut op.speck)
                            .label(&label)
                            .range(1.0..=8.0)
                            .decimals(0)
                            .suffix(&tr!("puppet-pixels"))
                            .show(ui, theme);
                    });
                }
            });
        }
    }

    fn start(&mut self, paths: &[PathBuf], canvas: [u32; 2], exposure: f32) {
        static POOL: OnceLock<JobPool> = OnceLock::new();
        let pool = POOL.get_or_init(|| JobPool::new(1));
        let paths = paths.to_vec();
        let options = self.options;
        let language = sue_lang::current();
        let handle = pool.spawn("scan-registration", move |job| {
            let _language = sue_lang::scope(&language);
            let read = |path: &std::path::Path| super::read_cel(path, exposure);
            prepare::prepare(&paths, canvas, options, read, |fraction| {
                job.set_progress(fraction);
                !job.is_cancelled()
            })
        });
        self.error = None;
        self.work = Some(Arc::new(Mutex::new(Checking(handle))));
    }

    fn poll(&mut self, ui: &mut Ui) {
        let Some(work) = &self.work else { return };
        let mut work = work.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(result) = work.0.try_take() else {
            let percent = (work.0.progress() * 100.0).round() as u32;
            ui.label(tr!("scan-progress", percent = percent));
            ui.ctx().request_repaint_after(Duration::from_millis(50));
            return;
        };
        drop(work);
        self.work = None;
        match result {
            Ok(result) => {
                let index = result.frames.iter().position(Result::is_err).unwrap_or(0);
                self.ready = Some(Ready {
                    result: Arc::new(result),
                    index,
                    skip: false,
                    preview: None,
                });
            }
            Err(JobError::Failed(reason)) => self.error = Some(reason),
            Err(_) => self.error = Some(tr!("scan-job-failed")),
        }
        ui.ctx().request_repaint();
    }
}

impl Ready {
    fn show(&mut self, ui: &mut Ui, theme: &Theme, paths: &[PathBuf]) {
        let total = self.result.frames.len();
        let failed = self.result.rejected;
        if let Some(fit) = &self.result.fit {
            let percent = (fit.scale * 1000.0).round() / 10.0;
            note(
                ui,
                &tr!("scan-shared-fit", count = total - failed, percent = percent),
                theme,
            );
        }
        let before = self.index;
        ui.horizontal_wrapped(|ui| {
            if button("scan-prev", &tr!("scan-previous"))
                .enabled(self.index > 0)
                .show(ui, theme)
                .clicked()
            {
                self.index -= 1;
            }
            if button("scan-next", &tr!("scan-next"))
                .enabled(self.index + 1 < total)
                .show(ui, theme)
                .clicked()
            {
                self.index += 1;
            }
            if failed > 0
                && button("scan-problem", &tr!("scan-next-issue"))
                    .show(ui, theme)
                    .clicked()
                && let Some(i) = (1..=total)
                    .map(|n| (self.index + n) % total)
                    .find(|&i| self.result.frames[i].is_err())
            {
                self.index = i;
            }
        });
        if before != self.index {
            self.preview = None;
        }
        let file = paths[self.index]
            .file_name()
            .unwrap_or_default()
            .to_string_lossy();
        ui.label(tr!(
            "scan-item",
            at = self.index + 1,
            total = total,
            file = file
        ));
        match &self.result.frames[self.index] {
            Err(reason) => {
                ui.colored_label(theme.danger(), reason);
            }
            Ok(frame) => {
                let size = [frame.tile.width(), frame.tile.height()];
                if let Some(pose) = frame.pose {
                    let percent = (pose.confidence * 100.0).round() as u32;
                    let angle = format!("{:.2}", pose.angle.to_degrees());
                    let dx = format!("{:.1}", pose.shift[0]);
                    let dy = format!("{:.1}", pose.shift[1]);
                    note(
                        ui,
                        &tr!(
                            "scan-adjustment",
                            percent = percent,
                            angle = angle,
                            x = dx,
                            y = dy
                        ),
                        theme,
                    );
                }
                if frame.dust > 0 {
                    note(ui, &tr!("scan-removed", count = frame.dust), theme);
                }
                let texture = self.preview.get_or_insert_with(|| {
                    let scale = (480. / size[0] as f32).min(280. / size[1] as f32).min(1.);
                    let small = size.map(|n| (n as f32 * scale).round().max(1.) as u32);
                    let bytes = frame.tile.bytes().expect("prepared RGBA8");
                    let reduced = crate::doc::resize_rgba(bytes, size, small);
                    let image =
                        ColorImage::from_rgba_unmultiplied(small.map(|s| s as usize), &reduced);
                    ui.ctx()
                        .load_texture("scan-review", image, TextureOptions::LINEAR)
                });
                let extent = texture.size_vec2();
                let scale =
                    (ui.available_width() / extent.x).min(theme.space(Space::P8) * 20.0 / extent.y);
                let (rect, _) = ui.allocate_exact_size(extent * scale, Sense::hover());
                sue_wm::checker_fill(ui.painter(), rect, 0., theme.space(Space::P8));
                ui.painter().image(
                    texture.id(),
                    rect,
                    Rect::from_min_max(pos2(0., 0.), pos2(1., 1.)),
                    crate::panels::run_button::UNTINTED,
                );
                if let Some(fit) = &self.result.fit {
                    for &[x, y] in &fit.centres {
                        let at = rect.left_top()
                            + egui::vec2(
                                rect.width() * x as f32 / size[0] as f32,
                                rect.height() * y as f32 / size[1] as f32,
                            );
                        ui.painter().circle_stroke(
                            at,
                            theme.space(Space::P4),
                            theme.selected_stroke(),
                        );
                    }
                }
            }
        }
        if failed == total {
            ui.colored_label(theme.danger(), tr!("scan-none-ready"));
        } else if failed > 0
            && checkbox("scan-skip", &tr!("scan-skip", count = failed), self.skip)
                .show(ui, theme)
                .clicked()
        {
            self.skip = !self.skip;
        }
    }
}
