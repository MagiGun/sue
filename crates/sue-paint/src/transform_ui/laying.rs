//! Laying the pieces of a transform in for real once the hand lets go.
//! What is small is done at once; what is large is worked out by a
//! worker while the pieces stay to be seen as their ghost, so the canvas
//! never waits, whether the box rests or OK was pressed.

use std::sync::OnceLock;

use sue_core::txn::{RasterEdit, ReplaceComponent};
use sue_core::{Arena, EntityId, JobHandle, JobPool};
use sue_wm::{AppletContext, ArenaEdit};

use super::extend::Frame;
use super::{Handle, Shown, TransformPrefs, TransformSession};
use crate::doc;
use crate::studio::{Gesture, SuePaint};
use crate::transform::{Carried, Kept, Placement, Quad, Render, Rendered};

/// Pixels a frame may lay for each core of the computer, and at most.
const AT_ONCE: u64 = 512 * 1024;
const MOST_AT_ONCE: u64 = 4 << 20;

/// One layer being transformed.
#[derive(Clone, Debug)]
pub(crate) struct Part {
    pub layer: EntityId,
    pub offset: [i64; 2],
    /// What moves, and the layer without it.
    pub carried: Carried,
}

impl Part {
    /// The piece's rectangle in picture pixels.
    pub(super) fn picture_rect(&self) -> [f32; 4] {
        let [ox, oy] = self.offset.map(|value| value as f32);
        let [x0, y0, x1, y1] = self.carried.rect().map(|value| value as f32);
        [x0 + ox, y0 + oy, x1 + ox, y1 + oy]
    }

    pub(super) fn piece_size(&self) -> [u32; 2] {
        let [x0, y0, x1, y1] = self.carried.rect();
        [x1 - x0, y1 - y0]
    }

    /// `rect` of the layer in picture pixels.
    fn seen(&self, rect: [u32; 4]) -> [i64; 4] {
        let [x0, y0, x1, y1] = rect.map(i64::from);
        let [ox, oy] = self.offset;
        [x0 + ox, y0 + oy, x1 + ox, y1 + oy]
    }
}

/// The pieces being laid in by a worker, and what they will show.
#[derive(Debug)]
pub(super) struct Pending {
    target: Shown,
    work: Work,
}

/// A worker laying pieces in.
pub(super) struct Work(JobHandle<Vec<Rendered>>);

impl std::fmt::Debug for Work {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(out, "Work({})", self.0.label())
    }
}

/// The one worker that lays pieces in.
fn worker() -> &'static JobPool {
    static WORKER: OnceLock<JobPool> = OnceLock::new();
    WORKER.get_or_init(|| JobPool::new(1))
}

/// The parts of the picture an edit changed.
#[derive(Default)]
struct Changed(Vec<[i64; 4]>);

impl Changed {
    fn add(&mut self, rect: [i64; 4]) {
        self.0.push(rect);
    }

    /// Shows them. Where one round them all is hardly larger than all of
    /// them together, that one.
    fn show(self, paint: &mut SuePaint, arena: &Arena) {
        let area = |[x0, y0, x1, y1]: [u32; 4]| u64::from(x1 - x0) * u64::from(y1 - y0);
        let rects: Vec<[u32; 4]> = (self.0.iter())
            .map(|rect| rect.map(|v| v.clamp(0, i64::from(u32::MAX)) as u32))
            .filter(|[x0, y0, x1, y1]| x0 < x1 && y0 < y1)
            .collect();
        let Some(round) = rects.iter().copied().reduce(|a, b| {
            [
                a[0].min(b[0]),
                a[1].min(b[1]),
                a[2].max(b[2]),
                a[3].max(b[3]),
            ]
        }) else {
            return;
        };
        let Some(doc) = paint.docs.get_mut(paint.active) else {
            return;
        };
        let apart = (rects.iter().copied().map(area)).fold(0, u64::saturating_add);
        if area(round) <= apart.saturating_mul(3) / 2 {
            doc.compositor.refresh(arena, round);
        } else {
            for rect in rects {
                doc.compositor.refresh(arena, rect);
            }
        }
    }
}

impl TransformSession {
    /// What the settings and the box ask for now.
    fn wanted(&self, prefs: &TransformPrefs) -> Shown {
        (
            self.quad(),
            self.points(),
            prefs.keep_original,
            prefs.interpolation,
        )
    }

    /// The box and the lattice are where they began.
    pub(crate) fn at_rest(&self) -> bool {
        let [x0, y0, x1, y1] = self.rect;
        let start: Quad = [[x0, y0], [x1, y0], [x1, y1], [x0, y1]];
        let near = |(a, b): (&[f32; 2], &[f32; 2])| {
            (a[0] - b[0]).abs() < 1e-3 && (a[1] - b[1]).abs() < 1e-3
        };
        self.quad().iter().zip(&start).all(near)
            && self.mesh.as_ref().is_none_or(|mesh| mesh.to == mesh.from)
    }

    /// Where part `index`'s piece goes, in its layer's pixels.
    fn placement(&self, index: usize) -> Placement {
        match &self.mesh {
            Some(mesh) => Placement::Bend(self.parts[index].bent(mesh)),
            None => Placement::Quad(self.local_quad(index, &self.quad())),
        }
    }

    /// The work of laying every piece in, on layers that cover `frames`.
    fn renders(&self, arena: &Arena, target: &Shown, frames: &[Frame]) -> Option<Vec<Render>> {
        let render = |(index, (part, frame)): (usize, (&Part, &Frame))| {
            let raster = doc::raster(arena, part.layer)?;
            let placement = self.placement(index);
            let render = part.carried.render(raster, placement, target.3);
            Some(if *frame == Frame::new(part.carried.size()) {
                render
            } else {
                render.grown(frame.origin, frame.size)
            })
        };
        self.parts
            .iter()
            .zip(frames)
            .enumerate()
            .map(render)
            .collect()
    }

    /// The layers a transform leaves cover this much, or `None` where
    /// that is more than Sue makes.
    fn frames(&self) -> Option<Vec<Frame>> {
        let quad = self.quad();
        (0..self.parts.len())
            .map(|index| self.destination(index, &quad).ok())
            .collect()
    }

    /// Leaves on the layers only what stays of them: with `original` all
    /// of it.
    fn bare_parts(&mut self, arena: &mut Arena, original: bool, changed: &mut Changed) {
        self.await_stop();
        for part in &mut self.parts {
            if let Some(raster) = doc::raster_mut(arena, part.layer) {
                for rect in part.carried.bare(raster, original) {
                    changed.add(part.seen(rect));
                }
            }
        }
        self.shown = None;
    }

    /// Stops the worker. Nothing it made is used.
    fn let_go(&mut self) {
        if let Some(pending) = self.pending.take() {
            pending.work.0.cancel();
            self.stopping = Some(pending.work);
        }
    }

    /// Waits until a stopped worker reads the layers no more: written
    /// while it does, they would be copied first.
    fn await_stop(&mut self) {
        if let Some(work) = self.stopping.take() {
            let _ = work.0.wait();
        }
    }

    /// Hands the work to the worker, unless it is at it already.
    fn ask_worker(&mut self, target: &Shown, renders: Vec<Render>) {
        if self.pending.as_ref().is_some_and(|p| p.target == *target) {
            return;
        }
        self.let_go();
        let work = worker().spawn("Transform", move |job| {
            // One core stays the interface's.
            let threads = sue_core::cores().saturating_sub(1).max(1);
            let made: Option<Vec<Rendered>> = (renders.iter())
                .map(|render| render.run(threads, &|| job.is_cancelled()))
                .collect();
            // The layers are this thread's no more: they can be written.
            drop(renders);
            made.ok_or_else(|| "stopped".to_owned())
        });
        self.pending = Some(Pending {
            target: target.clone(),
            work: Work(work),
        });
    }

    /// What the worker made for `target`, once it is done with it, or
    /// when `wait` says so at any rate.
    fn made(&mut self, target: &Shown, wait: bool) -> Option<Vec<Rendered>> {
        let pending = self.pending.as_mut()?;
        if pending.target != *target || !(wait || pending.work.0.is_finished()) {
            return None;
        }
        self.pending.take()?.work.0.wait().ok()
    }

    /// Puts what was made for `target` on the layers.
    fn put_parts(
        &mut self,
        arena: &mut Arena,
        target: Shown,
        made: Vec<Rendered>,
        changed: &mut Changed,
    ) {
        self.await_stop();
        for (part, made) in self.parts.iter_mut().zip(made) {
            if let Some(raster) = doc::raster_mut(arena, part.layer)
                && let Some(rect) = part.carried.put(raster, made)
            {
                changed.add(part.seen(rect));
            }
        }
        self.bare = None;
        self.shown = Some(target);
    }
}

/// Whether so much can be laid between two frames.
fn at_once(renders: &[Render]) -> bool {
    let most = (AT_ONCE * sue_core::threads_to_share() as u64).min(MOST_AT_ONCE);
    renders.iter().map(Render::cost).sum::<u64>() <= most
}

impl SuePaint {
    /// Shows the layers with the pieces where the box puts them. While a
    /// handle is dragged the layers show only what stays of them, once,
    /// and the pieces are a ghost; let go, the pieces are laid in for
    /// real, now or by the worker. Only what a piece covered or covers is
    /// composited again.
    pub(crate) fn transform_preview(&mut self, cx: &mut AppletContext<'_>) {
        let keep = self.transform_prefs.keep_original;
        let dragging = matches!(
            self.gesture,
            Some(Gesture::Transform { handle, .. }) if handle != Handle::Pivot
        );
        let Some(session) = self.transform.as_mut() else {
            return;
        };
        if session.vector.is_some() {
            if session.preview_lines(cx, dragging, keep)
                && let Some(doc) = self.docs.get_mut(self.active)
            {
                doc.compositor
                    .refresh(&cx.world.arena, [0, 0, u32::MAX, u32::MAX]);
            }
            return;
        }
        let target = session.wanted(&self.transform_prefs);
        let mut changed = Changed::default();
        let arena = &mut cx.world.arena;
        // Past a layer's edge the ghost stays to be seen until OK: only
        // then does the layer grow.
        let ending = session.ending.is_some();
        if dragging || (session.exceeds_layer() && !ending) {
            session.let_go();
            if session.bare != Some(keep) {
                session.bare_parts(arena, keep, &mut changed);
                session.bare = Some(keep);
            }
        } else if session.at_rest() {
            session.let_go();
            if session.bare.is_some() || session.shown.as_ref() != Some(&target) {
                session.bare_parts(arena, true, &mut changed);
                session.bare = None;
                session.shown = Some(target);
            }
        } else if session.bare.is_some() || session.shown.as_ref() != Some(&target) {
            if session.bare != Some(keep) {
                session.bare_parts(arena, keep, &mut changed);
                session.bare = Some(keep);
            }
            let asked = (session.pending.as_ref()).is_some_and(|p| p.target == target);
            if !asked
                && let Some(frames) = session.frames()
                && let Some(renders) = session.renders(arena, &target, &frames)
            {
                if at_once(&renders) && !ending {
                    let threads = sue_core::threads_to_share();
                    let made: Option<Vec<Rendered>> = (renders.iter())
                        .map(|render| render.run(threads, &|| false))
                        .collect();
                    drop(renders);
                    session.let_go();
                    if let Some(made) = made {
                        session.put_parts(arena, target.clone(), made, &mut changed);
                    }
                } else {
                    session.ask_worker(&target, renders);
                }
            }
            if !ending && let Some(made) = session.made(&target, false) {
                session.put_parts(arena, target, made, &mut changed);
            }
        }
        changed.show(self, &cx.world.arena);
        self.transform_ended(cx);
    }

    /// OK: ends the transform at once, or as soon as a large one is laid
    /// in, while its ghost stays to be seen.
    pub(crate) fn accept_transform(&mut self, cx: &mut AppletContext<'_>) {
        let Some(session) = &self.transform else {
            return;
        };
        let label = self.transform_label(session.free);
        let target = session.wanted(&self.transform_prefs);
        let laid = session.bare.is_none() && session.shown.as_ref() == Some(&target);
        let arena = &cx.world.arena;
        let small = || {
            let frames = session.frames()?;
            Some(at_once(&session.renders(arena, &target, &frames)?))
        };
        if session.vector.is_some() || laid || session.at_rest() || small() != Some(false) {
            self.finish_transform(cx, true);
            return;
        }
        self.gesture = None;
        if let Some(session) = &mut self.transform {
            session.ending = Some(label);
        }
        self.transform_preview(cx);
    }

    /// Ends a transform whose OK was pressed once its pieces are ready.
    fn transform_ended(&mut self, cx: &mut AppletContext<'_>) {
        let ready = self.transform.as_mut().is_some_and(|session| {
            let done = |p: &mut Pending| crate::studio::later::at_once() || p.work.0.is_finished();
            session.ending.is_some() && session.pending.as_mut().is_none_or(done)
        });
        if ready {
            self.finish_transform(cx, true);
        }
    }

    /// Anything else that is to be done finds a transform whose OK was
    /// pressed ended.
    pub(crate) fn settle_transform(&mut self, cx: &mut AppletContext<'_>) {
        if (self.transform.as_ref()).is_some_and(|session| session.ending.is_some()) {
            self.finish_transform(cx, true);
        }
    }

    /// Ends the transform now: keeps it as one undo step for every layer
    /// it changed (the selection moves with it), or puts the layers back.
    pub(crate) fn finish_transform(&mut self, cx: &mut AppletContext<'_>, keep: bool) {
        let Some(mut session) = self.transform.take() else {
            return;
        };
        self.gesture = None;
        let label = if session.mesh.is_some() {
            tr!("mesh-transformation")
        } else {
            (session.ending.take()).unwrap_or_else(|| self.transform_label(session.free))
        };
        self.move_lift = false;
        if session.vector.is_some() {
            self.finish_lines_transform(cx, session, keep);
            return;
        }
        let mut changed = Changed::default();
        let target = session.wanted(&self.transform_prefs);
        let frames = session.frames();
        if keep && frames.is_none() {
            cx.fail(tr!("transform-limit"));
        }
        let Some(frames) = frames.filter(|_| keep && !session.at_rest()) else {
            session.let_go();
            session.bare_parts(&mut cx.world.arena, true, &mut changed);
            changed.show(self, &cx.world.arena);
            return;
        };
        let laid = session.bare.is_none() && session.shown.as_ref() == Some(&target);
        if !laid {
            let made = session.made(&target, true).or_else(|| {
                session.let_go();
                let arena = &mut cx.world.arena;
                session.bare_parts(arena, target.2, &mut changed);
                let threads = sue_core::threads_to_share();
                let renders = session.renders(arena, &target, &frames)?;
                let run = |render: &Render| render.run(threads, &|| false);
                renders.iter().map(run).collect()
            });
            let Some(made) = made else {
                session.bare_parts(&mut cx.world.arena, true, &mut changed);
                changed.show(self, &cx.world.arena);
                cx.fail(tr!("transform-limit"));
                return;
            };
            session.put_parts(&mut cx.world.arena, target, made, &mut changed);
        }
        let selection = session
            .selected
            .then(|| session.sent_selection(self))
            .flatten()
            .and_then(|moved| self.doc_mut()?.move_selection(Some(moved), &label));
        let mut grew = false;
        crate::launchers::one_step(cx, label.clone(), |cx| {
            for (part, frame) in session.parts.into_iter().zip(frames) {
                let Part {
                    layer,
                    offset,
                    mut carried,
                } = part;
                if frame != Frame::new(carried.size()) {
                    // Past the layer's edges (the canvas's, for most
                    // layers): the layer grows to keep all of it, as Clip
                    // Studio Paint keeps what is moved off the canvas, so
                    // moving it back brings it back.
                    let Some(raster) = doc::raster_mut(&mut cx.world.arena, layer) else {
                        continue;
                    };
                    let grown = raster.clone();
                    carried.bare(raster, true);
                    frame.place(cx, layer, offset, grown, &label);
                    grew = true;
                    continue;
                }
                let kept = doc::raster(&cx.world.arena, layer).and_then(|now| carried.keep(now));
                match kept {
                    Some(Kept::Patches(patches)) => {
                        cx.record(ArenaEdit(RasterEdit::new(layer, label.clone(), patches)));
                    }
                    Some(Kept::Before(before)) => {
                        cx.record(ArenaEdit(ReplaceComponent::new(
                            layer,
                            before,
                            label.clone(),
                        )));
                    }
                    None => {}
                }
            }
            if let Some(moved) = selection {
                cx.record(ArenaEdit(moved));
            }
        });
        if grew {
            changed = Changed(vec![[0, 0, i64::MAX, i64::MAX]]);
        }
        changed.show(self, &cx.world.arena);
    }
}

impl TransformSession {
    /// The selection where the box or the lattice puts it.
    fn sent_selection(&self, paint: &SuePaint) -> Option<crate::select::Selection> {
        let selection = paint.doc()?.selection.as_ref()?;
        let from = self.rect.map(|v| v as i64);
        let to = match &self.mesh {
            Some(mesh) => {
                let corner = [self.rect[0], self.rect[1]];
                let from: Vec<[f32; 2]> = (mesh.from.iter())
                    .map(|[x, y]| [x - corner[0], y - corner[1]])
                    .collect();
                let faces = [mesh.columns, mesh.rows];
                Placement::Bend(crate::warp::lattice_faces(faces, &from, &mesh.to))
            }
            None => Placement::Quad(self.quad()),
        };
        Some(selection.sent(from, &to))
    }
}
