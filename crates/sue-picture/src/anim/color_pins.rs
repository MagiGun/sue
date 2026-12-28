//! Color pins for a sequence of ink drawings. Read each exposed raster
//! once and track closed regions locally. No pixels or generated fills
//! enter the project until the artist accepts the review.

mod commit;
mod limits;
mod settings;
#[cfg(test)]
mod tests;
pub mod track;

pub use commit::*;
pub use limits::{REVIEW_BYTES, ReviewError, editable, save_marks};
pub use settings::*;
use std::collections::{HashMap, HashSet};
use std::ops::RangeInclusive;

use crate::{anim, doc};
use sue_core::{Arena, EntityId};
use track::{Hit, Seed, Tracker, guidance::Guidance};

/// Maximum distinct drawings in one review. Holds cost only a single
/// drawing. The separate memory budget also accounts for cropped masks.
pub const MAX_DRAWINGS: usize = 512;

/// The first exposure of a unique ink drawing inside the requested range.
#[derive(Debug)]
pub struct Drawing {
    /// Absolute exposure frame, zero-based.
    pub frame: u32,
    /// Direct raster or the chosen line art inside a cel folder.
    pub ink: EntityId,
    /// Drawing name as seen on the timeline.
    pub name: String,
    /// Predictions, including unresolved and excluded pins.
    pub hits: Vec<Hit>,
    /// A held or reused cel anywhere in the timeline changes with this drawing.
    pub repeated: bool,
}

impl Drawing {
    /// True if one or more regions need review.
    #[must_use]
    pub fn uncertain(&self) -> bool {
        self.hits.iter().any(|h| h.problem.is_some())
    }
}

/// Immutable source identities plus a bounded, incremental review.
pub struct Review {
    revision: u64,
    picture: EntityId,
    folder: EntityId,
    pins: Pins,
    drawings: Vec<Drawing>,
    tracker: Tracker,
    guidance: Guidance,
    next: usize,
    budget: usize,
    skipped: usize,
    failure: Option<ReviewError>,
}

impl Review {
    /// Visit each drawing once in forward or reverse exposure order.
    /// Blank exposures never generate layers, and holds never duplicate one.
    pub fn new(
        arena: &Arena,
        page: EntityId,
        folder: EntityId,
        range: RangeInclusive<u32>,
        reverse: bool,
        pins: Pins,
    ) -> Result<Self, String> {
        Self::try_new(arena, page, folder, range, reverse, pins).map_err(|e| e.message())
    }

    /// As `new`, with a structured reason when a range exceeds capacity.
    /// Explicit ranges are never shortened on behalf of the caller.
    pub fn try_new(
        arena: &Arena,
        page: EntityId,
        folder: EntityId,
        range: RangeInclusive<u32>,
        reverse: bool,
        pins: Pins,
    ) -> Result<Self, ReviewError> {
        let (track, rate) = limits::editable_track(arena, page, folder)?;
        if range.is_empty() || *range.end() >= anim::length(arena, page) || !pins.valid() {
            return Err(tr!("color-pins-invalid").into());
        }
        let (start, end) = (*range.start(), *range.end());
        let mut drawings = Vec::<Drawing>::new();
        let mut skipped = 0;
        let mut seen = HashMap::new();
        let mut exposures = Vec::new();
        // Traverse the borrowed key slice, including a hold from the left.
        // Even a short selection in a long cut must not copy the whole track.
        let clips = track.clips();
        let until = clips.partition_point(|clip| anim::key_frame(clip, rate) <= end);
        let from = until - anim::visible_keys(track, rate, start..end + 1).len();
        let keys = &clips[from..until];
        for i in 0..keys.len() {
            let clip = &keys[if reverse { keys.len() - 1 - i } else { i }];
            let Some(cel) = anim::key_cel(clip) else {
                continue;
            };
            let frame = anim::key_frame(clip, rate).max(start);
            if let Some(&index) = seen.get(&cel) {
                if let Some(i) = index {
                    exposures.push((frame, i));
                }
                continue;
            }
            let Some(ink) = ink_for_cel(arena, cel) else {
                seen.insert(cel, None);
                skipped += 1;
                continue;
            };
            if drawings.len() >= MAX_DRAWINGS {
                return Err(ReviewError::Drawings(frame));
            }
            let name = arena
                .get_by_id(cel)
                .map(|e| e.name().to_owned())
                .unwrap_or_default();
            seen.insert(cel, Some(drawings.len()));
            exposures.push((frame, drawings.len()));
            drawings.push(Drawing {
                frame,
                ink,
                name,
                hits: Vec::new(),
                repeated: false,
            });
        }
        if drawings.is_empty() {
            return Err(tr!("color-pins-empty").into());
        }
        // Flag holds and reuse anywhere in the track, retaining only the
        // selected drawings. No extra data per frame outside the review.
        let mut exposed = HashSet::new();
        let length = anim::length(arena, page);
        for (i, clip) in clips.iter().enumerate() {
            let Some(index) = anim::key_cel(clip).and_then(|id| seen.get(&id).copied().flatten())
            else {
                continue;
            };
            let end = clips
                .get(i + 1)
                .map_or(length, |next| anim::key_frame(next, rate));
            drawings[index].repeated |=
                !exposed.insert(index) || end > anim::key_frame(clip, rate).saturating_add(1);
        }
        Ok(Self {
            revision: arena.revision(),
            picture: page,
            folder,
            guidance: Guidance::new(exposures.into(), &drawings, &pins),
            pins,
            drawings,
            tracker: Tracker::new(),
            next: 0,
            budget: REVIEW_BYTES,
            skipped,
            failure: None,
        })
    }

    /// Explicit instructions only. Predictions are never saved as anchors.
    #[must_use]
    pub fn pins(&self) -> &Pins {
        &self.pins
    }

    /// Unique drawings in processing order.
    #[must_use]
    pub fn drawings(&self) -> &[Drawing] {
        &self.drawings
    }

    /// Unsupported or ambiguous source drawings, never painted.
    #[must_use]
    pub fn skipped(&self) -> usize {
        self.skipped
    }

    /// Number of completed drawings.
    #[must_use]
    pub fn processed(&self) -> usize {
        self.next
    }

    /// True after successful completion.
    #[must_use]
    pub fn ready(&self) -> bool {
        self.failure.is_none() && self.next == self.drawings.len()
    }

    /// Never accept a new range or a save against a stale draft.
    #[must_use]
    pub fn current(&self, arena: &Arena) -> bool {
        self.revision == arena.revision()
    }

    /// The abort reason remains available until a fresh pass starts.
    #[must_use]
    pub fn failure(&self) -> Option<&ReviewError> {
        self.failure.as_ref()
    }

    /// A limit only affects predictions. Invalid source data does not
    /// permit either kind of edit.
    #[must_use]
    pub fn can_save_marks(&self) -> bool {
        !matches!(self.failure, Some(ReviewError::Rejected(_)))
    }

    /// Number of safe, nonempty regions.
    #[must_use]
    pub fn regions(&self) -> usize {
        self.drawings
            .iter()
            .flat_map(|d| &d.hits)
            .filter(|h| !h.spans.is_empty())
            .count()
    }

    /// Discard stale predictions when correcting a pin. Keep the
    /// exposure list and never retain full source frames.
    pub fn restart(&mut self, pins: Pins) -> Result<(), String> {
        if !pins.valid() {
            return Err(tr!("color-pins-invalid"));
        }
        // Recoloring the same marks does not change where ink closes.
        // Keep the shape history and all resolved spans, even mid-pass.
        if self.failure.is_none()
            && self.pins.gap == pins.gap
            && self.pins.pins.len() == pins.pins.len()
            && self
                .pins
                .pins
                .iter()
                .zip(&pins.pins)
                .all(|(a, b)| a.id == b.id && a.marks == b.marks && a.exclude == b.exclude)
        {
            self.pins = pins;
            return Ok(());
        }
        self.guidance.restart(&self.drawings, &pins);
        self.pins = pins;
        self.tracker = Tracker::new();
        self.next = 0;
        self.budget = REVIEW_BYTES;
        self.failure = None;
        for drawing in &mut self.drawings {
            drawing.hits.clear();
        }
        Ok(())
    }

    /// Analyze at most one distinct drawing per call. Return true on completion.
    pub fn step(&mut self, arena: &Arena) -> Result<bool, String> {
        if let Some(failure) = self.failure() {
            return Err(failure.message());
        }
        match self.analyze(arena) {
            Ok(done) => Ok(done),
            Err(failure) => {
                // A partial pass can neither paint nor supply positions to
                // the dialog. Drop pending guesses and spans immediately.
                self.guidance.restart(&self.drawings, &Pins::default());
                self.tracker = Tracker::new();
                for drawing in &mut self.drawings {
                    drawing.hits = Vec::new();
                }
                self.next = 0;
                let message = failure.message();
                self.failure = Some(failure);
                Err(message)
            }
        }
    }

    fn analyze(&mut self, arena: &Arena) -> Result<bool, ReviewError> {
        if !self.current(arena) {
            return Err(tr!("color-pins-changed").into());
        }
        if self.ready() {
            return Ok(true);
        }
        let drawing = &mut self.drawings[self.next];
        let source = doc::raster(arena, drawing.ink).ok_or_else(|| tr!("color-pins-changed"))?;
        let seeds: Vec<_> = self
            .pins
            .pins
            .iter()
            .filter_map(|pin| {
                let mark = pin.marks.iter().find(|m| m.ink == drawing.ink)?;
                Some(Seed {
                    id: pin.id,
                    x: mark.at[0],
                    y: mark.at[1],
                    exclude: pin.exclude,
                })
            })
            .collect();
        let rgba = source.bytes().ok_or_else(|| tr!("color-pins-empty"))?;
        if !self.pins.pins.is_empty() {
            let hits = self
                .tracker
                .step_guided(
                    rgba,
                    source.width(),
                    source.height(),
                    &seeds,
                    self.pins.gap,
                    Some(&mut self.guidance),
                )
                .ok_or(ReviewError::Ink(drawing.frame))?;
            for hit in &hits {
                self.budget = self
                    .budget
                    .checked_sub(cost(&hit.spans))
                    .ok_or(ReviewError::Masks(drawing.frame))?;
            }
            drawing.hits = hits;
            self.guidance
                .advance(&self.tracker, &mut self.drawings, &seeds);
        }
        self.next += 1;
        Ok(self.ready())
    }

    /// Build one reversible edit. Work only from the frozen review,
    /// never from the current layer or a different timeline.
    pub fn edit(&self, arena: &Arena, marks_only: bool) -> Result<doc::Edit, String> {
        if !self.current(arena) {
            return Err(tr!("color-pins-changed"));
        }
        if let Some(failure) = self.failure()
            && (!marks_only || !self.can_save_marks())
        {
            return Err(failure.message());
        }
        if marks_only {
            return save_marks(arena, self.picture, self.folder, &self.pins);
        }
        if !self.ready() {
            return Err(tr!("color-pins-changed"));
        }
        let changed = limits::change(arena, self.picture, self.folder, &self.pins)?;
        let mut edit = doc::Edit::new(tr!("color-pins-paint"));
        let mut fills = Vec::new();
        for drawing in &self.drawings {
            for h in &drawing.hits {
                if h.problem.is_some() || h.spans.is_empty() {
                    continue;
                }
                let p = self
                    .pins
                    .get(h.id)
                    .ok_or_else(|| tr!("color-pins-invalid"))?;
                if p.exclude {
                    continue;
                }
                fills.push(Fill {
                    ink: drawing.ink,
                    id: h.id,
                    color: p.color,
                    swatch: p.swatch,
                    spans: h.spans.clone(),
                });
            }
        }
        if fills.is_empty() {
            return Err(tr!("color-pins-no-regions"));
        }
        edit = edit.then(
            commit::prepare(arena, self.picture, &fills).ok_or_else(|| tr!("color-pins-locked"))?,
        );
        if let Some(step) = changed {
            edit = edit.then(step);
        }
        if edit.is_empty() {
            return Err(tr!("color-pins-no-change"));
        }
        Ok(edit)
    }
}

fn cost(spans: &[[u32; 3]]) -> usize {
    let Some([mut top, mut left, mut right]) = spans.first().copied() else {
        return 0;
    };
    let mut bottom = top;
    for &[y, x0, x1] in spans {
        top = top.min(y);
        bottom = bottom.max(y);
        left = left.min(x0);
        right = right.max(x1);
    }
    let area = (right - left) as usize;
    area.saturating_mul((bottom - top + 1) as usize)
        .saturating_add(std::mem::size_of_val(spans).saturating_mul(2))
}

impl Clone for Review {
    // Dialog copies restart the scan. The live tracker and cached spans
    // must not be shared with a recorded action or another window.
    fn clone(&self) -> Self {
        let drawings = self
            .drawings
            .iter()
            .map(|d| Drawing {
                frame: d.frame,
                ink: d.ink,
                name: d.name.clone(),
                hits: Vec::new(),
                repeated: d.repeated,
            })
            .collect();
        Self {
            revision: self.revision,
            picture: self.picture,
            folder: self.folder,
            pins: self.pins.clone(),
            guidance: self.guidance.fresh(&self.drawings, &self.pins),
            drawings,
            tracker: Tracker::new(),
            next: 0,
            budget: REVIEW_BYTES,
            skipped: self.skipped,
            failure: None,
        }
    }
}

/// A closed paintable region. The interior point is inside the
/// contour even when the centroid is in an eye highlight or another hole.
#[derive(Debug, Clone, Copy)]
pub struct Candidate {
    /// Suggested ink-local pin center in pixels.
    pub at: [f32; 2],
    /// Pixel bounds, right and bottom exclusive.
    pub bounds: [u32; 4],
    /// Exact area in unpainted pixels.
    pub area: u32,
}

/// Inspect up to 256 of the largest closed regions, using the same
/// boundary rules as the interactive tool. Never includes the exterior.
#[must_use]
pub fn candidates(arena: &Arena, ink: EntityId, gap: u32) -> Option<Vec<Candidate>> {
    let source = doc::raster(arena, ink)?;
    if gap > 3 || source.format() != sue_core::PixelFormat::Rgba8 {
        return None;
    }
    track::candidates(source.bytes()?, source.width(), source.height(), gap)
}
