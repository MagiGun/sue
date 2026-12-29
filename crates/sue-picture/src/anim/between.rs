//! Generate independent, editable drawings inside one held exposure.
//! Vector and raster plans retain the correspondence and read the
//! original artwork from the arena when rendering.
mod extras;
mod matching;
mod proof;
pub mod raster;
mod strokes;
#[cfg(test)]
mod tests;

use std::collections::HashSet;
use std::sync::Arc;

use sue_core::txn::SpawnEntity;
use sue_core::{
    Arena, CHILD, Entity, EntityId, OrderKey, Relation, ReversibleTransaction, Time, TxnError,
};
use sue_model::{Clip, Sequence, SequenceEdit, picture};

use crate::anim::{self, cels, editing};
use crate::doc::{self, Edit};
use crate::vector::{self, Line};
use matching::Lookup;

/// Maximum drawings per operation, subject also to the drawing memory budget.
pub const MAX_FRAMES: usize = 48;
/// Maximum user-supplied feature pairs on one stroke.
pub const MAX_ANCHORS: usize = 16;
/// Maximum horizontal or vertical displacement at the midpoint, in picture pixels.
pub const MAX_OFFSET: f32 = doc::MAX_SIDE as f32;

/// Spacing within the gap. Each drawing is timed by its actual frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Timing {
    /// Even spacing.
    #[default]
    Linear,
    /// Start slowly.
    EaseIn,
    /// Arrive slowly.
    EaseOut,
    /// Slow at both drawings.
    Smooth,
}

impl Timing {
    /// Available spacing curves.
    pub const ALL: [Self; 4] = [Self::Linear, Self::EaseIn, Self::EaseOut, Self::Smooth];

    /// Map a fraction of the exposure interval to a fraction of the motion.
    #[must_use]
    pub fn weight(self, t: impl Into<f64>) -> f32 {
        let t = t.into().clamp(0., 1.);
        let weight = match self {
            Self::Linear => t,
            Self::EaseIn => t * t,
            Self::EaseOut => t * (2. - t),
            Self::Smooth => t * t * (3. - 2. * t),
        } as f32;
        // Slow arrivals on very long holds can round up to the final
        // key early. A 100% change must wait for the actual endpoint.
        if t < 1. {
            weight.min(1_f32.next_down())
        } else {
            weight
        }
    }

    /// Ease the exact frame ratio before rounding to the same precision
    /// as the switch. Preview and generation must agree on that frame.
    #[must_use]
    pub fn frame_weight(self, elapsed: u32, duration: u32) -> f32 {
        self.weight(f64::from(elapsed) / f64::from(duration.max(1)))
    }
}

/// One feature on each stroke and the arc of its motion.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Anchor {
    /// Fraction of the first stroke's length.
    pub from: f32,
    /// Fraction of the last stroke's length after orientation and seam alignment.
    pub to: f32,
    /// Added displacement at halfway in picture pixels. Zero at either drawing.
    pub offset: [f32; 2],
}

/// Correspondence for one stroke, stored in first-key order.
#[derive(Clone, Debug, PartialEq)]
pub struct Pair {
    /// Stroke index in the first cel.
    pub from: usize,
    /// Stroke index in the last cel. Use [`Plan::rematch`] to swap.
    pub to: usize,
    /// Traverse the last stroke backwards.
    pub reverse: bool,
    /// Ordered along both paths when sorted by `from`. The ends always match.
    pub anchors: Vec<Anchor>,
}

/// Adjustable pairing between two consecutive exposure starts.
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    /// First exposure start, zero-based.
    pub start: u32,
    /// Next exposure start, excluded from generation.
    pub end: u32,
    /// Original first drawing.
    pub first: EntityId,
    /// Original last drawing.
    pub last: EntityId,
    /// Genuine correspondences in first-key order. Edit anchors and
    /// direction here. Use [`Plan::unpair`] and [`Plan::rematch`] to
    /// change the number of matches.
    pub pairs: Vec<Pair>,
    /// Eased motion fraction at which one-sided ink changes drawings.
    pub switch_at: f32,
    /// Carry one-sided ink with the closest paired line on its own key.
    pub follow: bool,
    picture: EntityId,
    folder: EntityId,
    // Distinguish an intentional split from a truncated public pair list.
    pair_count: usize,
    lookup: Arc<Lookup>,
}

/// A small transparent proof. The viewport is the same at every fraction.
#[derive(Debug)]
pub struct Bitmap {
    /// Dimensions in pixels.
    pub size: [u32; 2],
    /// Straight RGBA8, left to right, top to bottom.
    pub rgba: Vec<u8>,
    /// The full viewport in picture pixels, [left, top, right, bottom],
    /// including any transparent margins outside the canvas.
    pub bounds: [f32; 4],
}

struct Span<'a> {
    sequence: &'a Sequence,
    picture: EntityId,
    folder: EntityId,
    track: usize,
    index: usize,
    frames: [u32; 2],
    ids: [EntityId; 2],
}

// Auto Paint Frames puts the original drawing and its linked flats in a
// cel folder. Interpolate the original lines only. Never infer that a
// second drawing, an arbitrary mask or an effect can be dropped.
fn source_ink(arena: &Arena, picture: EntityId, cel: EntityId) -> Result<EntityId, String> {
    if !doc::is_folder(arena, cel) {
        return Ok(cel);
    }
    let invalid = || tr!("between-vector-folder");
    let entry = arena.get_by_id(cel).map_err(|_| invalid())?;
    if picture::LayerStyle::of(entry) != picture::LayerStyle::default()
        || doc::mask_of(arena, cel).is_some()
        || !crate::effects::Effects::of(entry, 72.).is_plain()
        || anim::motion::keyframes_on(entry)
        || anim::is_animation_folder(arena, cel)
        || crate::three::world::owner(arena, cel).is_some()
    {
        return Err(invalid());
    }
    let mut only = None;
    let mut owner = None;
    for child in arena.relations().targets(cel, doc::MEMBER) {
        if arena.relations().sources(child, CHILD) != [picture]
            || arena.relations().sources(child, doc::MEMBER) != [cel]
        {
            return Err(invalid());
        }
        let entity = arena.get_by_id(child).map_err(|_| invalid())?;
        if anim::color_pins::is_pin_fill(entity) {
            let (source, _) = anim::color_pins::owner(entity).ok_or_else(invalid)?;
            if owner.replace(source).is_some_and(|id| id != source) {
                return Err(invalid());
            }
        } else if !vector::is_vector(arena, child) || only.replace(child).is_some() {
            return Err(invalid());
        }
    }
    let ink = only
        .filter(|&id| owner.is_none_or(|src| src == id))
        .ok_or_else(invalid)?;
    if !anim::color_pins::editable(arena, picture, ink) {
        return Err(tr!("timeline-locked-rows"));
    }
    Ok(ink)
}

fn span(
    arena: &Arena,
    picture: EntityId,
    folder: EntityId,
    frame: u32,
    invalid: impl Fn() -> String + Copy,
) -> Result<Span<'_>, String> {
    let sequence = anim::timeline(arena, picture).ok_or_else(invalid)?;
    let track = anim::track_of(sequence, folder).ok_or_else(invalid)?;
    let row = &sequence.tracks[track];
    if !anim::is_animation_folder(arena, folder)
        || arena.relations().sources(folder, CHILD) != [picture]
        || crate::three::world::owner(arena, folder).is_some()
        || sequence
            .tracks
            .iter()
            .filter(|t| t.kind == anim::CELS && anim::track_folder(t) == Some(folder))
            .count()
            != 1
    {
        return Err(invalid());
    }
    if !editing::range::editable(arena, row) {
        return Err(tr!("timeline-locked-rows"));
    }
    let clips = row.clips();
    let at = |clip: &Clip| anim::key_frame(clip, sequence.rate);
    let after = clips.partition_point(|clip| at(clip) <= frame);
    let index = after.checked_sub(1).ok_or_else(invalid)?;
    let first = &clips[index];
    let last = clips.get(after).ok_or_else(invalid)?;
    let frames = [at(first), at(last)];
    let [start, end] = frames;
    let ids = [
        anim::key_cel(first).ok_or_else(invalid)?,
        anim::key_cel(last).ok_or_else(invalid)?,
    ];
    if ids[0] == ids[1]
        || end.saturating_sub(start) < 2
        || end >= anim::length(arena, picture)
        || (index > 0 && at(&clips[index - 1]) == start)
        || clips.get(after + 1).is_some_and(|next| at(next) == end)
        || first.start != Time::from_frames(i64::from(start), sequence.rate)
        || last.start != Time::from_frames(i64::from(end), sequence.rate)
    {
        return Err(invalid());
    }
    for id in ids {
        if arena.relations().sources(id, CHILD) != [picture]
            || arena.relations().sources(id, doc::MEMBER) != [folder]
        {
            return Err(invalid());
        }
        // These drawings can also be shared by another timeline.
        if !anim::color_pins::editable(arena, picture, id) {
            return Err(tr!("timeline-locked-rows"));
        }
        for layer in std::iter::once(id).chain(doc::folders_around(arena, id)) {
            let style = picture::LayerStyle::of(arena.get_by_id(layer).map_err(|_| invalid())?);
            if !style.visible || style.opacity <= 0. {
                return Err(invalid());
            }
        }
    }
    Ok(Span {
        sequence,
        picture,
        folder,
        track,
        index,
        frames,
        ids,
    })
}

impl Span<'_> {
    fn ink(&self, arena: &Arena) -> Result<[EntityId; 2], String> {
        Ok([
            source_ink(arena, self.picture, self.ids[0])?,
            source_ink(arena, self.picture, self.ids[1])?,
        ])
    }

    fn check_frames(&self, frames: &[u32]) -> Result<(), String> {
        if !(1..=MAX_FRAMES).contains(&frames.len())
            || frames.windows(2).any(|ab| ab[0] >= ab[1])
            || frames[0] <= self.frames[0]
            || frames[frames.len() - 1] >= self.frames[1]
        {
            return Err(tr!("between-vector-spacing"));
        }
        Ok(())
    }

    // Assign names and order keys once for the whole batch. A cel
    // folder needs consecutive keys for its members and then its root.
    fn insert(
        &self,
        arena: &Arena,
        frames: &[u32],
        block: usize,
        label: String,
        mut draw: impl FnMut(u32, String, &[OrderKey]) -> Result<(Edit, EntityId), String>,
    ) -> Result<Generated, String> {
        let [start, end] = self.frames;
        let first = self.ids[0];
        let orders = doc::keys_above(arena, self.picture, Some(first), frames.len() * block);
        let mut taken: HashSet<_> = anim::cels(arena, self.picture, self.folder)
            .into_iter()
            .filter_map(|id| arena.get_by_id(id).ok().map(|e| e.name().to_owned()))
            .collect();
        let before = arena.get_by_id(first).map_err(|e| e.to_string())?.name();
        let guard = Unchanged(Some(arena.revision()), label.clone());
        let mut edit = Edit::new(label.clone()).then(guard);
        let mut created = Vec::with_capacity(frames.len());
        let mut clips = Vec::with_capacity(frames.len());
        let time = |frame: u32| Time::from_frames(i64::from(frame), self.sequence.rate);
        for ((index, &frame), keys) in frames.iter().enumerate().zip(orders.chunks_exact(block)) {
            let name = cels::in_between_name(before, &taken);
            taken.insert(name.clone());
            let (spawn, id) = draw(frame, name, keys)?;
            edit = edit.then(spawn);
            let until = frames.get(index + 1).copied().unwrap_or(end);
            clips.push(Clip::new(id, time(frame), time(until) - time(frame)));
            created.push((frame, id));
        }
        // Split only this hold. Keep the original clip's ID, its custom
        // properties and every unrelated key, label and track intact.
        let mut sequence = self.sequence.clone();
        let row = sequence.tracks[self.track].clips_mut();
        row[self.index].duration = time(frames[0]) - time(start);
        let at = self.index + 1;
        row.splice(at..at, clips);
        let changed = SequenceEdit::between(self.picture, label, self.sequence, &sequence)
            .ok_or_else(|| tr!("between-vector-stale"))?;
        Ok((edit.then(changed), created))
    }
}

/// Match the cel held at `frame` to the drawing at the very next assignment.
///
/// # Errors
/// A locked, missing or unsupported drawing, a gap containing a blank,
/// or artwork without a compatible pair of strokes.
pub fn plan(
    arena: &Arena,
    picture: EntityId,
    folder: EntityId,
    frame: u32,
) -> Result<Plan, String> {
    let span = span(arena, picture, folder, frame, || tr!("between-vector-gap"))?;
    let [first, last] = span.ids;
    let [start, end] = span.frames;
    let (lookup, pairs) = Lookup::new(arena, span.ink(arena)?)?;
    Ok(Plan {
        picture,
        folder,
        start,
        end,
        first,
        last,
        pair_count: pairs.len(),
        pairs,
        switch_at: 0.5,
        follow: true,
        lookup: Arc::new(lookup),
    })
}

/// A single undoable step and its new (frame, drawing) assignments in order.
pub type Generated = (Edit, Vec<(u32, EntityId)>);

// A prepared edit can wait behind another command. Refuse the first
// application if the timeline or a stroke changed while it waited.
// Undo restores the actual data, but gives the entities new revisions.
struct Unchanged(Option<u64>, String);

impl ReversibleTransaction<Arena> for Unchanged {
    fn label(&self) -> String {
        self.1.clone()
    }

    fn apply(&mut self, arena: &mut Arena) -> Result<(), TxnError> {
        if self.0.is_some_and(|revision| revision != arena.revision()) {
            return Err(TxnError::new(tr!("between-vector-stale")));
        }
        self.0 = None;
        Ok(())
    }

    fn revert(&mut self, _: &mut Arena) -> Result<(), TxnError> {
        Ok(())
    }
}

impl Plan {
    /// Original vector ink on each key, including in painted cel folders.
    #[must_use]
    pub fn ink_layers(&self) -> [EntityId; 2] {
        self.lookup.ids
    }

    /// Number of real strokes on each drawing, in native order.
    #[must_use]
    pub fn stroke_counts(&self) -> [usize; 2] {
        self.lookup.paths.each_ref().map(Vec::len)
    }

    /// Find a pair by the original stroke index in the first drawing.
    #[must_use]
    pub fn pair_index(&self, from: usize) -> Option<usize> {
        self.pairs.binary_search_by_key(&from, |p| p.from).ok()
    }

    fn paths(&self, from: usize) -> Option<(&matching::Path, &matching::Path)> {
        let pair = self.pairs.get(self.pair_index(from)?)?;
        Some((
            self.lookup.paths[0].get(from)?,
            self.lookup.paths[1].get(pair.to)?,
        ))
    }

    /// Both strokes are closed contours. Their seam endpoints stay joined.
    #[must_use]
    pub fn loop_pair(&self, from: usize) -> bool {
        self.paths(from).is_some_and(|(a, b)| a.closed && b.closed)
    }

    /// Both strokes are stationary pen marks with just one feature.
    #[must_use]
    pub fn dot_pair(&self, from: usize) -> bool {
        self.paths(from).is_some_and(|(a, b)| a.dot && b.dot)
    }

    /// Separate a match into a disappearing and an appearing stroke.
    /// Keep at least one real match to carry the motion between keys.
    pub fn unpair(&mut self, from: usize) -> bool {
        if self.pair_count < 2 || self.pairs.len() != self.pair_count {
            return false;
        }
        let Some(index) = self.pair_index(from) else {
            return false;
        };
        self.pairs.remove(index);
        self.pair_count -= 1;
        true
    }

    /// Restore an entire set of matches, including directions and guides.
    ///
    /// # Errors
    /// An empty, unordered, repeated or incompatible match list, or invalid
    /// guides, leaves the current matches unchanged.
    pub fn replace_pairs(&mut self, pairs: Vec<Pair>) -> Result<(), String> {
        self.lookup.check_pairs(&pairs)?;
        self.pair_count = pairs.len();
        self.pairs = pairs;
        Ok(())
    }

    fn check_pairs(&self) -> Result<(), String> {
        if self.pairs.len() != self.pair_count {
            return Err(tr!("between-invalid-pairs"));
        }
        self.lookup.check_pairs(&self.pairs)
    }

    /// Exchange destinations, trade an unmatched stroke for a matched one
    /// or join two free strokes. Only the changed pairs lose their anchors.
    /// Invalid or incompatible requests leave the whole plan alone.
    pub fn rematch(&mut self, from: usize, to: usize) -> bool {
        if self.pairs.len() != self.pair_count {
            return false;
        }
        let Some(chosen) = self.lookup.pair(from, to) else {
            return false;
        };
        let source = self.pair_index(from);
        let target = self.pairs.iter().position(|p| p.to == to);
        match (source, target) {
            (Some(i), Some(j)) if i != j => {
                let Some(other) = self.lookup.pair(self.pairs[j].from, self.pairs[i].to) else {
                    return false;
                };
                self.pairs[i] = chosen;
                self.pairs[j] = other;
            }
            (Some(i), None) => self.pairs[i] = chosen,
            (None, Some(j)) => {
                self.pairs[j] = chosen;
                self.pairs.sort_unstable_by_key(|p| p.from);
            }
            (None, None) => {
                let index = self.pairs.partition_point(|p| p.from < from);
                self.pairs.insert(index, chosen);
                self.pair_count += 1;
            }
            _ => return false,
        }
        true
    }

    /// A point in native order and direction, including one-sided ink.
    #[must_use]
    pub fn stroke_point(
        &self,
        arena: &Arena,
        index: usize,
        last: bool,
        u: f32,
    ) -> Option<[f32; 2]> {
        self.lookup.native_point(arena, index, last, u)
    }

    /// A point in picture pixels at fraction `u` of the paired stroke's
    /// length. The last drawing respects reversal and a closed path's seam.
    #[must_use]
    pub fn point(&self, arena: &Arena, from: usize, last: bool, u: f32) -> Option<[f32; 2]> {
        let pair = self.pairs.get(self.pair_index(from)?)?;
        self.lookup.point(arena, pair, last, u)
    }

    /// Ink bounds in picture pixels, expanded to include any bends.
    #[must_use]
    pub fn bounds(&self, arena: &Arena) -> Option<[f32; 4]> {
        self.lookup.current(arena).then_some(())?;
        let mut delta = [0_f32; 4];
        for anchor in self.pairs.iter().flat_map(|pair| &pair.anchors) {
            for (axis, &offset) in anchor.offset.iter().enumerate() {
                if !(-MAX_OFFSET..=MAX_OFFSET).contains(&offset) {
                    return None;
                }
                delta[axis] = delta[axis].min(offset);
                delta[axis + 2] = delta[axis + 2].max(offset);
            }
        }
        let bounds = self.follow_bounds(arena)?;
        Some(std::array::from_fn(|i| bounds[i] + delta[i]))
    }

    fn checked<'a>(&self, arena: &'a Arena) -> Result<Span<'a>, String> {
        let held = span(arena, self.picture, self.folder, self.start, || {
            tr!("between-vector-gap")
        })?;
        if held.frames != [self.start, self.end]
            || held.ids != [self.first, self.last]
            || held.ink(arena)? != self.lookup.ids
            || !self.lookup.current(arena)
        {
            return Err(tr!("between-vector-stale"));
        }
        if !(0.0..=1.0).contains(&self.switch_at) {
            return Err(tr!("between-switch-invalid"));
        }
        self.check_pairs()?;
        Ok(held)
    }

    /// Sample the corrected paths at an already eased fraction in 0..=1.
    /// Exact endpoints keep their original stroke order and input packets.
    ///
    /// # Errors
    /// Changed source drawings, invalid pairs, anchors or fraction.
    pub fn preview(&self, arena: &Arena, t: f32) -> Result<Vec<Line>, String> {
        self.checked(arena)?;
        if !(0.0..=1.0).contains(&t) {
            return Err(tr!("between-vector-spacing"));
        }
        let [first, last] = self.lookup.lines(arena)?;
        if t == 0. {
            return Ok(first);
        }
        if t == 1. {
            return Ok(last);
        }
        self.interpolate(arena, &first, &last, t)
    }

    /// Fit the whole canvas into the proof. Artwork outside the canvas
    /// remains editable through [`Self::preview`] and [`Self::bounds`].
    ///
    /// # Errors
    /// As [`Self::preview`], or invalid picture or preview dimensions.
    pub fn bitmap(&self, arena: &Arena, t: f32, size: [u32; 2]) -> Result<Bitmap, String> {
        let [width, height] = size;
        if width == 0 || height == 0 || width > 2048 || height > 2048 {
            return Err(tr!("between-vector-preview-size"));
        }
        let lines = self.preview(arena, t)?;
        let canvas = self
            .canvas(arena)
            .ok_or_else(|| tr!("between-vector-budget"))?;
        proof::render(&lines, canvas, size)
    }

    fn canvas(&self, arena: &Arena) -> Option<[u32; 2]> {
        arena
            .get_by_id(self.picture)
            .ok()
            .and_then(picture::size)
            .filter(|size| size.iter().all(|v| *v <= doc::MAX_SIDE))
    }

    /// How many new cels fit in this gap and the working memory budget.
    #[must_use]
    pub fn frame_limit(&self, arena: &Arena) -> usize {
        let Some([w, h]) = self.canvas(arena) else {
            return 0;
        };
        // Include the extra samples that round off each hand-adjusted bend.
        let curved: u64 = self
            .pairs
            .iter()
            .filter(|pair| pair.anchors.iter().any(|a| a.offset != [0.; 2]))
            .map(|pair| (pair.anchors.len() as u64 + 1) * 32 * 96)
            .sum();
        let bytes = u64::from(w) * u64::from(h) * 4 + self.lookup.geometry_bytes + curved;
        let capacity = (320 * 1024 * 1024 / bytes) as usize;
        let available = self.end.saturating_sub(self.start).saturating_sub(1) as usize;
        MAX_FRAMES.min(available).min(capacity)
    }

    /// Prepare all editable cels and their assignments together. Each frame
    /// is an absolute, zero-based start strictly inside the held exposure.
    ///
    /// # Errors
    /// Refuses unordered or excessive requests, any occupied assignment,
    /// unsupported artwork or changes since matching.
    pub fn generate(
        &self,
        arena: &Arena,
        frames: &[u32],
        timing: Timing,
    ) -> Result<Generated, String> {
        let held = self.checked(arena)?;
        held.check_frames(frames)?;
        let [w, h] = self
            .canvas(arena)
            .ok_or_else(|| tr!("between-vector-budget"))?;
        if frames.len() > self.frame_limit(arena) {
            return Err(tr!("between-vector-budget"));
        }
        let [first, last] = self.lookup.lines(arena)?;
        let label = tr!("between-vector-create");
        held.insert(arena, frames, 1, label.clone(), |frame, name, order| {
            let t = timing.frame_weight(frame - self.start, self.end - self.start);
            let lines = self.interpolate(arena, &first, &last, t)?;
            let raster =
                vector::render(&lines, w, h).ok_or_else(|| tr!("the-lines-cannot-be-drawn"))?;
            // Same geometry and raster as add_vector_lines, with distinct
            // order keys allocated for the whole run before any spawn.
            let cel = Entity::new(name, raster)
                .with_class(vector::CLASS)
                .with_ext(vector::to_geometry(&lines))
                .with_property(cels::drawing::PROPERTY, cels::drawing::Role::Between.name());
            let id = cel.id();
            let spawn = Edit::new(label.clone()).then(
                SpawnEntity::new(cel)
                    .with_relation(Relation::new(self.picture, CHILD, id).ordered(order[0].clone()))
                    .with_relation(Relation::new(self.folder, doc::MEMBER, id)),
            );
            Ok((spawn, id))
        })
    }
}
