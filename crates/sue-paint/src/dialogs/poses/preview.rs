//! Single worker for all pose-library previews. While artists scrub a
//! clip, requests coalesce to the latest frame. Only visible gallery
//! tiles request work. Nothing retains a document or a full-size raster.
use crate::figure::{Body, Kind, Pose};
use crate::three::View3D;
use crate::three::paint::{Reference, RenderSource};
use egui::{ColorImage, TextureHandle, TextureOptions, Ui};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::Duration;
use sue_core::{JobHandle, JobPool};

pub(super) fn default_angles(kind: Kind) -> [f32; 2] {
    match kind {
        Kind::Hand => [200., 12.],
        Kind::Head => [8., 4.],
        Kind::Body | Kind::Imported => [323., 6.],
    }
}

pub(super) fn pool() -> &'static JobPool {
    static JOBS: OnceLock<JobPool> = OnceLock::new();
    JOBS.get_or_init(|| JobPool::new(1))
}

/// A cloned dialog shares the worker ticket but never waits for a job.
pub(super) struct Ticket<T>(Arc<Mutex<Pending<T>>>);
struct Pending<T>(JobHandle<T>);

impl<T> Drop for Pending<T> {
    fn drop(&mut self) {
        self.0.cancel();
    }
}
impl<T> Clone for Ticket<T> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}
impl<T> std::fmt::Debug for Ticket<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Ticket").finish_non_exhaustive()
    }
}
impl<T> Ticket<T> {
    pub(super) fn new(job: JobHandle<T>) -> Self {
        Self(Arc::new(Mutex::new(Pending(job))))
    }
    pub(super) fn take(&self, ui: &Ui) -> Option<Result<T, String>> {
        let mut pending = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(result) = pending.0.try_take() {
            ui.ctx().request_repaint();
            Some(result.map_err(|error| match error {
                sue_core::JobError::Failed(why) => why,
                _ => tr!("pose-lib-stopped"),
            }))
        } else {
            ui.ctx().request_repaint_after(Duration::from_millis(24));
            None
        }
    }
}

#[derive(Clone, Debug, Copy, PartialEq, Eq)]
enum Key {
    Figure(u64),
    Entry(usize, usize),
}

#[derive(Clone, Default)]
pub(super) struct Cache {
    job: Option<(Key, Ticket<ColorImage>)>,
    prepare: Option<Ticket<Arc<Reference>>>,
    model: Option<Arc<Reference>>,
    unavailable: bool,
    hero: Option<(u64, TextureHandle)>,
    failed: Option<u64>,
    small: std::collections::VecDeque<((usize, usize), Option<TextureHandle>)>,
}
impl std::fmt::Debug for Cache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Preview")
            .field("tiles", &self.small.len())
            .finish_non_exhaustive()
    }
}

impl Cache {
    pub(super) fn from_source(source: Option<RenderSource>) -> Self {
        let prepare = source.filter(|_| pool().threads() != 0).map(|source| {
            Ticket::new(pool().spawn("pose-reference", move |_| {
                source
                    .prepare()
                    .map(Arc::new)
                    .ok_or_else(|| tr!("cannot-draw-the-model"))
            }))
        });
        Self {
            prepare,
            ..Self::default()
        }
    }

    pub(super) fn idle(&self) -> bool {
        self.job.is_none() && self.prepare.is_none()
    }

    pub(super) fn shows(&self, id: u64) -> bool {
        self.hero.as_ref().is_some_and(|(key, _)| *key == id)
    }

    pub(super) fn poll(&mut self, ui: &Ui) {
        if let Some(ticket) = &self.prepare
            && let Some(result) = ticket.take(ui)
        {
            self.prepare = None;
            self.unavailable = result.is_err();
            self.model = result.ok();
        }
        let Some((key, job)) = self.job.as_ref() else {
            return;
        };
        let Some(result) = job.take(ui) else { return };
        let texture = result.ok().map(|image| {
            ui.ctx()
                .load_texture("pose-library", image, TextureOptions::LINEAR)
        });
        match *key {
            Key::Figure(id) => {
                if let Some(texture) = texture {
                    self.hero = Some((id, texture));
                    self.failed = None;
                } else {
                    self.failed = Some(id);
                }
            }
            Key::Entry(category, at) => {
                // 48 RGBA thumbnails of 132 x 144 px use under 3.5 MiB.
                if self.small.len() == 48 {
                    self.small.pop_front();
                }
                self.small.push_back(((category, at), texture));
            }
        }
        self.job = None;
    }

    fn start(&mut self, ui: &Ui, key: Key, body: Body, pose: &Pose, angle: [f32; 2]) {
        if !self.idle() || pool().threads() == 0 || self.unavailable {
            return;
        }
        let model = match key {
            Key::Figure(_) => self.model.clone(),
            Key::Entry(..) => None,
        };
        let pose = pose.clone();
        let job = pool().spawn("pose-preview", move |job| {
            if job.is_cancelled() {
                return Err(tr!("pose-lib-stopped"));
            }
            let [yaw, pitch] = angle;
            let size = match key {
                Key::Figure(_) => [360, 400],
                Key::Entry(..) => [132, 144],
            };
            let body = Body {
                place: Default::default(),
                ..body
            };
            let view = View3D {
                yaw,
                pitch,
                distance: if body.kind == Kind::Hand { 3.4 } else { 3.65 },
                follow_light: true,
                style: 0,
                ..View3D::default()
            };
            let image = if let Some(reference) = model {
                let posed = reference
                    .with_pose(&pose)
                    .ok_or_else(|| tr!("cannot-draw-the-model"))?;
                posed.render(&posed.fit(view, size), size)
            } else {
                let buffers = crate::figure::render(&pose, &body, &view, size);
                crate::three::draw(&buffers, &view)
            }
            .ok_or_else(|| tr!("cannot-draw-the-model"))?;
            let bytes = image.bytes().ok_or_else(|| tr!("cannot-draw-the-model"))?;
            Ok(ColorImage::from_rgba_unmultiplied(
                size.map(|side| side as usize),
                bytes,
            ))
        });
        self.job = Some((key, Ticket::new(job)));
        ui.ctx().request_repaint_after(Duration::from_millis(24));
    }

    pub(super) fn figure(
        &mut self,
        ui: &Ui,
        id: u64,
        body: Body,
        pose: &Pose,
        angle: [f32; 2],
    ) -> (Option<&TextureHandle>, bool, bool) {
        let ready = self.hero.as_ref().is_some_and(|(key, _)| *key == id);
        let failed = self.unavailable || self.failed == Some(id) || pool().threads() == 0;
        if !ready && !failed {
            self.start(ui, Key::Figure(id), body, pose, angle);
        }
        (self.hero.as_ref().map(|(_, t)| t), ready, failed)
    }

    pub(super) fn tile(
        &mut self,
        ui: &Ui,
        key: (usize, usize),
        kind: Kind,
        pose: &Pose,
    ) -> Option<&TextureHandle> {
        if let Some(index) = self.small.iter().position(|(k, _)| *k == key) {
            return self.small[index].1.as_ref();
        }
        let body = Body {
            kind,
            guides: false,
            ..Body::default()
        };
        self.start(
            ui,
            Key::Entry(key.0, key.1),
            body,
            pose,
            default_angles(kind),
        );
        None
    }
}

#[test]
fn timed_library_applies_the_preview_only_at_its_original_frame() {
    use crate::anim::motion::figure::sample;
    crate::scan::tests::with_actor(true, |paint, cx, target| {
        let time = target.time.unwrap();
        let before = sample(&cx.world.arena, target.layer, time).unwrap();
        let mut library = super::Library::new(paint, &cx.world.arena, None, None).unwrap();
        assert_eq!(library.base, before.pose);
        assert_eq!(library.body.place, before.place);
        library.selected = Some(0);
        library.amount = 50.;
        let pose = library.target().unwrap();
        assert_ne!(pose, before.pose);
        library.result = Some(pose.clone());
        // Simulate the completed thumbnail without starting a worker.
        let texture = egui::Context::default().load_texture(
            "preview",
            ColorImage::from_rgb([1, 1], &[0; 3]),
            TextureOptions::LINEAR,
        );
        library.cache.hero = Some((library.revision, texture));
        assert!(library.changed());
        let depth = cx.history.depth();
        paint.doc_mut().unwrap().frame += 1;
        paint.use_pose_library(cx, library.clone());
        assert_eq!(cx.history.depth(), depth);
        paint.doc_mut().unwrap().frame -= 1;
        paint.use_pose_library(cx, library);
        assert_eq!(cx.history.depth(), depth + 1);
        let saved = sample(&cx.world.arena, target.layer, time).unwrap();
        assert_eq!(saved.pose, pose);
        assert_eq!(saved.place, before.place);
        assert!(cx.undo(false).unwrap());
        assert_eq!(sample(&cx.world.arena, target.layer, time).unwrap(), before);
    });
}
