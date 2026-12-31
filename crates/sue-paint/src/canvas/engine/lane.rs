//! Successive raster contacts. The newest contact stays in Gesture so
//! snapping, pressure, the pen clock and cancellation run as usual. Only
//! the oldest stroke may have workers or a snapshot of the target.

use super::{EngineStroke, Gesture, SuePaint, Tool, doc, is_blender};
use egui::{Context, Event, LayerId, PointerButton, Pos2};
use std::collections::VecDeque;
use std::sync::Arc;
use sue_brush::worker::Landing;
use sue_core::{Arena, JobPool};
use sue_wm::AppletContext;

// Enough for a burst of taps or several minutes of pen input. Back
// pressure at either limit preserves every contact in the same order.
const CONTACTS: usize = 32;
const SAMPLES: usize = 65_536;

#[derive(Debug, Default)]
pub(crate) struct Lane {
    pub(super) earlier: VecDeque<Box<EngineStroke>>,
    #[cfg(test)]
    pool: Option<Arc<JobPool>>,
}

impl Lane {
    pub(super) fn pool(&self) -> Arc<JobPool> {
        #[cfg(test)]
        if let Some(pool) = &self.pool {
            return Arc::clone(pool);
        }
        crate::composite::share_brush_pool()
    }

    fn room(&self, last: &EngineStroke) -> bool {
        self.earlier.len() < CONTACTS
            && self
                .earlier
                .iter()
                .map(Box::as_ref)
                .chain([last])
                .filter(|stroke| stroke.copies.is_empty())
                .map(|stroke| stroke.raw.len())
                .sum::<usize>()
                < SAMPLES
    }
}

impl EngineStroke {
    /// Start a waiting contact only after its predecessor has written
    /// the target and recorded its edit. Reuse exactly the input that
    /// would have gone to a worker, including any correction on lift.
    fn start_waiting(&mut self, arena: &Arena, pool: Arc<JobPool>) {
        if !self.copies.is_empty() {
            return;
        }
        debug_assert!(self.keep.is_none() && self.plane.is_none());
        self.origin_revision = arena.revision();
        if let Some(canvas) = &mut self.canvas {
            canvas.snapshot = doc::raster(arena, self.target).cloned();
        }
        self.copies = Self::start(
            pool,
            &self.brush,
            self.settings,
            &self.transforms,
            self.canvas.as_ref(),
        );
        for copy in &mut self.copies {
            copy.worker.push_all(&self.raw);
        }
    }

    pub(super) fn land_later(&mut self, arena: &Arena) {
        if self.lay.is_none()
            && let Some(copy) = self.copies.first_mut()
            && let Some(raster) = doc::raster(arena, self.target)
        {
            copy.worker.commit_without_last_preview();
            copy.worker.settle(Landing {
                raster: raster.clone(),
                layer: self.target,
                label: self.label.clone(),
            });
        }
        self.ending = true;
    }
}

impl SuePaint {
    /// A lifted stroke can now also precede a pen which is still down.
    pub(crate) fn engine_pending(&self) -> bool {
        self.engine_ending() || !self.extras.strokes.earlier.is_empty()
    }

    /// Finish against the current document and its undo history before
    /// an operation outside the canvas can change either of them.
    pub(crate) fn engine_before_edit(&mut self, cx: &mut AppletContext<'_>) {
        if self.engine_pending() {
            self.engine_settle(cx);
        }
        self.finish_later(cx);
    }

    /// A press outside this view can go directly to a palette or a tab
    /// before canvas input runs. Keep that ordering barrier. The actual
    /// hit and tool are checked again by the canvas after layout.
    pub(crate) fn engine_barrier(&self, ctx: &Context, layer: LayerId) -> bool {
        let mut presses = Vec::<Pos2>::new();
        let barrier = ctx.input(|input| {
            for event in &input.events {
                match event {
                    Event::PointerButton {
                        pressed: true,
                        button: PointerButton::Primary,
                        pos,
                        ..
                    }
                    | Event::Touch {
                        phase: egui::TouchPhase::Start,
                        pos,
                        ..
                    } => presses.push(*pos),
                    Event::PointerButton { pressed: true, .. }
                    | Event::Key { pressed: true, .. }
                    | Event::Text(_)
                    | Event::Paste(_)
                    | Event::Cut => return true,
                    _ => {}
                }
            }
            input.pointer.any_pressed() && presses.is_empty()
        });
        barrier
            || presses
                .iter()
                .any(|&p| !self.viewport.contains(p) || sue_wm::cover::covered(ctx, layer, p))
    }

    /// Stay on the same ordinary raster. A selection owns a full mask,
    /// and anti-overflow reads reference layers at the press.
    pub(in crate::canvas) fn engine_can_follow(&self, arena: &Arena) -> bool {
        let Some(Gesture::Engine(previous)) = &self.gesture else {
            return false;
        };
        let Some(doc) = self.doc() else { return false };
        let sub = self.toolbox.current();
        previous.ending
            && previous.picture == doc.picture
            && doc.layer == Some(previous.layer)
            && previous.target == previous.layer
            && previous.plane.is_none()
            && previous.keep.is_none()
            && previous
                .lay
                .as_ref()
                .is_none_or(|lay| lay.targets.len() == 1)
            && !self.light_tool
            && self.transform.is_none()
            && self.warp.is_none()
            && self.extras.world.projected.is_none()
            && !doc.mask_edit
            && doc.quick_mask.is_none()
            && doc.selection.is_none()
            && doc.playing.is_none()
            && doc.window.is_none()
            && !self.tiled
            && sub.brush_rows.overflow.is_none()
            && (matches!(
                self.toolbox.tool(),
                Tool::Pen
                    | Tool::Pencil
                    | Tool::Brush
                    | Tool::Airbrush
                    | Tool::Eraser
                    | Tool::Decoration
            ) || is_blender(sub))
            && (!(sub.tip.eraser || self.transparent || sub.tool == Tool::Eraser)
                || !super::behaviours_of(sub).all_layers)
            && !crate::vector::is_vector(arena, previous.layer)
    }

    /// A sustained burst can outpace even the input queue. In that case
    /// commit just enough of the oldest work to admit the next Down.
    /// Each iteration removes one whole lifted stroke.
    pub(super) fn engine_make_room(&mut self, cx: &mut AppletContext<'_>) {
        while let Some(Gesture::Engine(last)) = &self.gesture
            && !self.extras.strokes.room(last)
            && let Some(oldest) = self.extras.strokes.earlier.pop_front()
        {
            self.engine_end(*oldest, cx);
            self.engine_next(cx);
        }
    }

    /// Start just one successor. Its first poll belongs to the next
    /// frame so an inline pool cannot spend several slices in this one.
    pub(super) fn engine_next(&mut self, cx: &mut AppletContext<'_>) {
        let pool = self.extras.strokes.pool();
        let stroke = if let Some(first) = self.extras.strokes.earlier.front_mut() {
            first
        } else if let Some(Gesture::Engine(current)) = &mut self.gesture {
            current
        } else {
            return;
        };
        stroke.start_waiting(&cx.world.arena, pool);
        if stroke.ending {
            stroke.land_later(&cx.world.arena);
        }
        if stroke.lay.is_none()
            && let Some(doc) = self.docs.get_mut(self.active)
        {
            let shown =
                crate::composite::BrushLive::new(stroke.layer, Arc::clone(&stroke.copies[0].live));
            doc.compositor
                .set_live(&cx.world.arena, Some(Arc::new(shown)));
        }
    }

    /// Called only at an ordering barrier (for example Undo or Close).
    pub(super) fn engine_drain(&mut self, cx: &mut AppletContext<'_>) {
        while let Some(mut earlier) = self.extras.strokes.earlier.pop_front() {
            earlier.start_waiting(&cx.world.arena, self.extras.strokes.pool());
            self.engine_end(*earlier, cx);
        }
        if let Some(Gesture::Engine(current)) = &mut self.gesture
            && current.copies.is_empty()
        {
            current.start_waiting(&cx.world.arena, self.extras.strokes.pool());
        }
    }
}

#[cfg(test)]
mod tests;
