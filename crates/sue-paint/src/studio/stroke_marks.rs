//! Recognize an exact return to a saved state through ordinary brush
//! transactions. Display generations and undo depths cannot do that.
//!
//! The arena revision increases on every mutable access. A successful
//! single-raster stroke is the only operation for which we carry an
//! identity across that increase. Any gap, including another document,
//! causes a fresh identity. Project replacement drops the whole table.
//! The normal dirty test remains in force for every unconfirmed return.

use super::SuePaint;
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};
use sue_core::{Arena, EntityId, ReversibleTransaction, TxnError, txn::RasterEdit};
use sue_wm::{AppletContext, ArenaEdit, SueApplet};

/// The revision at which this state was first observed in this project.
/// Undo can revisit it under a newer revision. New branches never reuse it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Point(u64);

#[derive(Default)]
struct Visit {
    here: Option<(u64, Point)>,
    pending: bool,
}

impl Visit {
    fn at(&self, revision: u64) -> Point {
        self.here
            .filter(|(seen, _)| *seen == revision)
            .map_or(Point(revision), |(_, p)| p)
    }

    fn move_to(&mut self, revision: u64, point: Point) {
        self.here = Some((revision, point));
        self.pending = true;
    }
}

#[derive(Default)]
struct Track {
    saved: Option<Point>,
    visit: Arc<Mutex<Visit>>,
}

#[derive(Default)]
pub(crate) struct StrokeMarks(HashMap<EntityId, Track>);

/// A replay updates the shared visit only after the original transaction
/// succeeds. This covers menu, shortcut, touch and history-tree checkout.
struct Stroke {
    pixels: RasterEdit,
    visit: Arc<Mutex<Visit>>,
    before: Point,
    after: Point,
}

impl Stroke {
    fn replay(&mut self, arena: &mut Arena, forward: bool) -> Result<(), TxnError> {
        let revision = arena.revision();
        let (from, to) = if forward {
            self.pixels.apply(arena)?;
            (self.before, self.after)
        } else {
            self.pixels.revert(arena)?;
            (self.after, self.before)
        };
        if let Ok(mut visit) = self.visit.lock() {
            let next = arena.revision();
            let exact = revision.checked_add(1) == Some(next) && visit.at(revision) == from;
            visit.move_to(next, if exact { to } else { Point(next) });
        }
        Ok(())
    }
}

impl ReversibleTransaction<Arena> for Stroke {
    fn label(&self) -> String {
        self.pixels.label()
    }
    fn apply(&mut self, arena: &mut Arena) -> Result<(), TxnError> {
        self.replay(arena, true)
    }
    fn revert(&mut self, arena: &mut Arena) -> Result<(), TxnError> {
        self.replay(arena, false)
    }
    fn settle(&mut self, arena: &mut Arena) {
        self.pixels.settle(arena);
    }
    fn held(&self) -> usize {
        self.pixels.held()
    }
}

impl StrokeMarks {
    pub(super) fn checkpoint(&self, picture: EntityId, arena: &Arena) -> Point {
        let revision = arena.revision();
        self.0
            .get(&picture)
            .and_then(|track| track.visit.lock().ok())
            .map_or(Point(revision), |v| v.at(revision))
    }

    pub(super) fn saved(&mut self, picture: EntityId, point: Point, captured: u64, arena: &Arena) {
        let track = self.0.entry(picture).or_default();
        track.saved = Some(point);
        if let Ok(mut visit) = track.visit.lock()
            && visit.at(arena.revision()) == point
        {
            // A later undo could already have returned to a snapshot
            // whose write was still in flight. Recheck its new display.
            visit.pending = captured != arena.revision();
        }
    }

    pub(super) fn saved_now(&mut self, picture: EntityId, arena: &Arena) {
        self.saved(
            picture,
            self.checkpoint(picture, arena),
            arena.revision(),
            arena,
        );
    }

    pub(crate) fn pending(&self, picture: EntityId) -> bool {
        self.0
            .get(&picture)
            .is_some_and(|track| track.visit.lock().map_or(true, |v| v.pending))
    }

    fn record(&mut self, picture: EntityId, start: u64, end: u64, pixels: RasterEdit) -> Stroke {
        let track = self.0.entry(picture).or_default();
        let after = Point(end);
        let mut before = Point(start);
        if let Ok(mut visit) = track.visit.lock() {
            before = visit.at(start);
            visit.move_to(end, after);
        }
        Stroke {
            pixels,
            visit: Arc::clone(&track.visit),
            before,
            after,
        }
    }

    /// Only a replay with an unbroken revision chain can clear the mark.
    fn result(&self, picture: EntityId, arena: &Arena) -> Option<bool> {
        let track = self.0.get(&picture)?;
        let visit = track.visit.lock().ok()?;
        let (revision, point) = visit.here?;
        visit
            .pending
            .then_some(revision == arena.revision() && track.saved == Some(point))
    }

    fn consumed(&self, picture: EntityId) {
        if let Some(track) = self.0.get(&picture)
            && let Ok(mut visit) = track.visit.lock()
        {
            visit.pending = false;
        }
    }
}

impl SuePaint {
    pub(crate) fn record_brush(
        &mut self,
        cx: &mut AppletContext<'_>,
        picture: EntityId,
        start: Option<u64>,
        pixels: RasterEdit,
    ) {
        let arena = cx.arena();
        let end = arena.revision();
        if let Some(start) = start
            && start.checked_add(1) == Some(end)
            && self.picture() == Some(picture)
            && arena.relations().sources(pixels.id(), sue_core::CHILD) == [picture]
            && crate::doc::linked::artwork(arena, pixels.id()).is_some()
            && crate::story::story_of(arena, picture).is_none()
            && crate::anim::timeline(arena, picture).is_none()
        {
            let stroke = self.stroke_marks.record(picture, start, end, pixels);
            cx.record(ArenaEdit(stroke));
        } else {
            cx.record(ArenaEdit(pixels));
        }
    }

    /// Move a clean mark only after the canonical view has caught up.
    /// Keep reporting edits while a stroke or temporary preview is live.
    pub(super) fn settle_stroke_mark(&mut self, arena: &Arena) {
        let Some(picture) = self.picture() else {
            return;
        };
        let Some(restored) = self.stroke_marks.result(picture, arena) else {
            return;
        };
        let display = if restored {
            if self.gesture.is_some() || self.holds_preview() {
                return;
            }
            let Some(doc) = self
                .docs
                .iter_mut()
                .find(|doc| !doc.secondary && doc.picture == picture)
            else {
                return;
            };
            let screen = &mut doc.compositor;
            if doc.playing.is_some()
                || screen.live().is_some()
                || screen.showing_preview()
                || screen.settling()
                || screen.view().is_some_and(|v| v.blend_preview.is_some())
                || !screen.same_document(arena)
            {
                return;
            }
            screen.display().2
        } else {
            u64::MAX
        };
        self.clean.insert(picture, display);
        self.stroke_marks.consumed(picture);
    }
}

#[cfg(test)]
mod tests;
