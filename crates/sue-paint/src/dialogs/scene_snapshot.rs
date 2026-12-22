//! Render the selected source layers once. The modal can be cancelled
//! during rendering and shows the actual result before any edit.

use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::Duration;

use egui::{ColorImage, TextureHandle, TextureOptions, Ui};
use sue_core::{JobError, JobHandle, JobPool};
use sue_wm::ui::Space;
use sue_wm::{AppletContext, Theme};

use super::{Dialog, Footer, Outcome};
use crate::studio::SuePaint;
use crate::three::scene::{ScenePlan, SceneSnapshot};

/// Only one render can consume its working budget at a time. The
/// renderer itself uses the compositor's existing shared band workers.
fn renders() -> &'static JobPool {
    static POOL: OnceLock<JobPool> = OnceLock::new();
    POOL.get_or_init(|| JobPool::new(1))
}

struct Work {
    job: JobHandle<(SceneSnapshot, ColorImage)>,
    result: Option<SceneSnapshot>,
}

impl Drop for Work {
    fn drop(&mut self) {
        self.job.cancel();
    }
}

#[derive(Clone)]
pub(crate) struct Review {
    summary: String,
    work: Arc<Mutex<Work>>,
    preview: Option<TextureHandle>,
    error: Option<String>,
}

impl std::fmt::Debug for Review {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SceneSnapshot")
            .field("ready", &self.preview.is_some())
            .finish_non_exhaustive()
    }
}

impl Review {
    fn new(plan: ScenePlan, name: &str) -> Result<Self, String> {
        if renders().threads() == 0 {
            return Err(tr!("scene-snapshot-worker"));
        }
        let [width, height] = plan.size();
        let summary = tr!(
            "scene-snapshot-summary",
            count = plan.count(),
            name = name,
            width = width,
            height = height
        );
        let job = renders().spawn("scene-snapshot", move |job| {
            let result = plan.render(|fraction| {
                job.set_progress(fraction * 0.97);
                !job.is_cancelled()
            })?;
            let scale = (480. / width.max(height) as f32).min(1.);
            let small = [width, height].map(|side| (side as f32 * scale).round().max(1.) as u32);
            let pixels = result
                .raster()
                .bytes()
                .ok_or_else(|| tr!("cannot-draw-the-model"))?;
            let reduced;
            let bytes = if small == [width, height] {
                pixels
            } else {
                reduced = crate::doc::resize_rgba(pixels, [width, height], small);
                &reduced
            };
            let image = ColorImage::from_rgba_unmultiplied(small.map(|side| side as usize), bytes);
            Ok((result, image))
        });
        Ok(Self {
            summary,
            work: Arc::new(Mutex::new(Work { job, result: None })),
            preview: None,
            error: None,
        })
    }

    pub(super) fn footer(&self) -> Footer {
        if self.error.is_some() {
            return Footer::close();
        }
        Footer {
            accept: self.preview.is_some().then(|| tr!("scene-snapshot-add")),
            cancel: Some(tr!("cancel")),
            ..Footer::default()
        }
    }

    pub(super) fn show(&mut self, ui: &mut Ui, theme: &Theme) -> Outcome {
        let unit = theme.space(Space::P8);
        ui.label(&self.summary);
        ui.add_space(unit);
        if self.preview.is_none() && self.error.is_none() {
            // The worker never holds this lock. Poll without waiting.
            let mut work = self.work.lock().unwrap_or_else(PoisonError::into_inner);
            match work.job.try_take() {
                Some(Ok((snapshot, image))) => {
                    work.result = Some(snapshot);
                    self.preview = Some(ui.ctx().load_texture(
                        "sue-scene-preview",
                        image,
                        TextureOptions::LINEAR,
                    ));
                    // Enable the acceptance button on the next frame.
                    ui.ctx().request_repaint();
                }
                Some(Err(error)) => {
                    self.error = Some(match error {
                        JobError::Failed(reason) => reason,
                        _ => tr!("scene-snapshot-failed"),
                    });
                    ui.ctx().request_repaint();
                }
                None => {
                    let percent = (work.job.progress() * 100.).round() as u32;
                    ui.label(tr!("scene-snapshot-progress", percent = percent));
                    ui.ctx().request_repaint_after(Duration::from_millis(50));
                }
            }
        }
        if let Some(texture) = &self.preview {
            let size = texture.size_vec2();
            let scale = (ui.available_width() / size.x).min(unit * 36. / size.y);
            ui.vertical_centered(|ui| {
                ui.add(egui::Image::new(texture).fit_to_exact_size(size * scale));
            });
        }
        ui.add_space(unit);
        if let Some(error) = &self.error {
            ui.label(error);
        } else {
            ui.label(tr!("scene-snapshot-note"));
        }
        Outcome::Open
    }
}

impl SuePaint {
    pub(crate) fn open_scene_snapshot(&mut self, cx: &mut AppletContext<'_>) {
        let arena = &cx.world.arena;
        let (Some(doc), Some(camera)) = (self.doc(), self.layer()) else {
            return;
        };
        let Ok(layer) = arena.get_by_id(camera) else {
            return;
        };
        match ScenePlan::new(arena, doc.picture, camera, &doc.picked)
            .and_then(|plan| Review::new(plan, layer.name()))
        {
            Ok(review) => self.dialog = Some(Dialog::SceneSnapshot(review)),
            Err(error) => cx.fail(error),
        }
    }

    pub(super) fn place_scene_snapshot(&mut self, cx: &mut AppletContext<'_>, review: Review) {
        let Some(result) = review
            .work
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .result
            .take()
        else {
            return;
        };
        let (Some(doc), Some(camera)) = (self.doc(), self.layer()) else {
            return;
        };
        match result.into_edit(&cx.world.arena, doc.picture, camera, &doc.picked) {
            Ok((edit, _)) => {
                Self::apply(cx, edit);
            }
            Err(error) => cx.fail(error),
        }
    }
}
