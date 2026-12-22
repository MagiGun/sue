//! One model preparation, one render in flight and at most four retained
//! preview textures. Intermediate pointer positions never enter a queue.

use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use egui::{ColorImage, Context, TextureOptions};
use sue_core::{JobError, JobHandle, JobPool, RasterTile2D};

use super::{Inspector, Reference, RenderSource, View3D};

fn pool() -> &'static JobPool {
    static POOL: OnceLock<JobPool> = OnceLock::new();
    POOL.get_or_init(|| JobPool::new(1))
}

pub(super) fn preview_size(size: [u32; 2], expanded: bool, quick: bool) -> [u32; 2] {
    let longest = size[0].max(size[1]).max(1);
    let bound = if quick {
        160
    } else if expanded {
        520
    } else {
        310
    };
    let scale = bound.min(longest) as f32 / longest as f32;
    size.map(|side| (side as f32 * scale).round().max(1.) as u32)
}

#[derive(Clone, Copy)]
pub(super) struct Frame {
    index: usize,
    pub(super) view: View3D,
    expanded: bool,
    pub(super) quick: bool,
}

impl Frame {
    fn preview(self, source: &Reference, size: [u32; 2]) -> Option<ColorImage> {
        let reduced = preview_size(size, self.expanded, self.quick);
        let scale = reduced[1] as f32 / size[1].max(1) as f32;
        let mut camera = self.view;
        camera.fast = self.quick;
        if camera.line_width > 0. {
            camera.line_width = (camera.line_width * scale).max(0.8);
        }
        let tile = source.render(&camera, reduced)?;
        let bytes = tile.bytes()?;
        visible(bytes)
            .then(|| ColorImage::from_rgba_unmultiplied(reduced.map(|axis| axis as usize), bytes))
    }
}

fn visible(pixels: &[u8]) -> bool {
    pixels.as_chunks::<4>().0.iter().any(|p| p[3] != 0)
}

enum Rendered {
    Prepared(Arc<Reference>),
    Preview(Frame, Option<ColorImage>),
    Camera(RasterTile2D),
}

struct Pending(JobHandle<Rendered>);

impl Drop for Pending {
    fn drop(&mut self) {
        self.0.cancel();
    }
}

#[derive(Clone)]
pub(super) struct Work(Arc<Mutex<Pending>>);

impl Work {
    fn new(render: impl FnOnce() -> Result<Rendered, String> + Send + 'static) -> Self {
        let job = pool().spawn("all-sides-view", move |_| render());
        Self(Arc::new(Mutex::new(Pending(job))))
    }

    pub(super) fn prepare(input: RenderSource) -> Self {
        Self::new(move || {
            input
                .prepare()
                .map(|reference| Rendered::Prepared(Arc::new(reference)))
                .ok_or_else(|| tr!("cannot-draw-the-model"))
        })
    }

    pub(super) fn camera(source: Arc<Reference>, view: View3D, size: [u32; 2]) -> Self {
        Self::new(move || {
            let tile = source
                .render(&view, size)
                .ok_or_else(|| tr!("cannot-draw-the-model"))?;
            if tile.bytes().is_none_or(|bytes| !visible(bytes)) {
                return Err(tr!("views-3d-empty"));
            }
            Ok(Rendered::Camera(tile))
        })
    }
}

impl Inspector {
    pub(super) fn poll(&mut self, ctx: &Context) {
        let Some(work) = &self.work else { return };
        let done = work
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .0
            .try_take();
        let Some(done) = done else { return };
        self.work = None;
        match done {
            Ok(Rendered::Prepared(source)) => self.prepared(source),
            Ok(Rendered::Preview(frame, image)) => {
                // Keep showing the latest completed drag position as the
                // next one renders. Only an exact, settled match can apply.
                let pane = &mut self.panes[frame.index];
                pane.shown = Some(frame);
                pane.texture = image.map(|image| {
                    ctx.load_texture(
                        format!("sue-all-sides-{}", frame.index),
                        image,
                        TextureOptions::LINEAR,
                    )
                });
            }
            Ok(Rendered::Camera(tile)) => self.result = Some(tile),
            Err(error) => {
                self.error = Some(match error {
                    JobError::Failed(reason) => reason,
                    _ => tr!("cannot-draw-the-model"),
                });
                ctx.request_repaint();
            }
        }
    }

    pub(super) fn next_frame(&self, quick: bool) -> Option<Frame> {
        let choices = std::iter::once(self.chosen)
            .chain((0..self.panes.len()).filter(|&i| !quick && !self.expanded && i != self.chosen));
        for index in choices {
            let pane = &self.panes[index];
            let current = pane.shown.is_some_and(|frame| {
                frame.view == pane.view
                    && (quick || (!frame.quick && (frame.expanded || !self.expanded)))
            });
            if !current {
                return Some(Frame {
                    index,
                    view: pane.view,
                    expanded: self.expanded,
                    quick,
                });
            }
        }
        None
    }

    pub(super) fn schedule(&mut self, quick: bool) {
        let (Some(frame), Some(source)) = (self.next_frame(quick), &self.source) else {
            return;
        };
        let reference = Arc::clone(source);
        let size = self.target.size;
        self.work = Some(Work::new(move || {
            Ok(Rendered::Preview(frame, frame.preview(&reference, size)))
        }));
    }
}
