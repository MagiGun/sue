//! Generate independent, editable vector drawings inside one held exposure.
//! A plan retains correspondence and search data only. The original brush
//! records and paths are read again from the arena when rendering.
mod matching;
mod proof;
mod strokes;
#[cfg(test)]
mod tests;

use std::collections::HashSet;
use std::sync::Arc;

use sue_core::txn::SpawnEntity;
use sue_core::{Arena, CHILD, Entity, EntityId, Relation, ReversibleTransaction, Time, TxnError};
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
    pub fn weight(self, t: f32) -> f32 {
        let t = t.clamp(0., 1.);
        match self {
            Self::Linear => t,
            Self::EaseIn => t * t,
            Self::EaseOut => t * (2. - t),
            Self::Smooth => t * t * (3. - 2. * t),
        }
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

/// Correspondence for one stroke. The order of the first drawing is retained.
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
    /// One entry per stroke, indexed by [`Pair::from`].
    pub pairs: Vec<Pair>,
    picture: EntityId,
    folder: EntityId,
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
    track: usize,
    index: usize,
    frames: [u32; 2],
    ids: [EntityId; 2],
    ink: [EntityId; 2],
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
) -> Result<Span<'_>, String> {
    let invalid = || tr!("between-vector-gap");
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
        track,
        index,
        frames,
        ids,
        ink: [
            source_ink(arena, picture, ids[0])?,
            source_ink(arena, picture, ids[1])?,
        ],
    })
}

/// Match the cel held at `frame` to the drawing at the very next assignment.
///
/// # Errors
/// A locked, missing or unsupported drawing, a gap containing a blank,
/// or artwork that cannot be matched one stroke to one stroke.
pub fn plan(
    arena: &Arena,
    picture: EntityId,
    folder: EntityId,
    frame: u32,
) -> Result<Plan, String> {
    let span = span(arena, picture, folder, frame)?;
    let [first, last] = span.ids;
    let [start, end] = span.frames;
    let (lookup, pairs) = Lookup::new(arena, span.ink)?;
    Ok(Plan {
        picture,
        folder,
        start,
        end,
        first,
        last,
        pairs,
        lookup: Arc::new(lookup),
    })
}

/// A single undoable step and its new (frame, drawing) assignments in order.
pub type Generated = (Edit, Vec<(u32, EntityId)>);

// A prepared edit can wait behind another command. Refuse the first
// application if the timeline or a stroke changed while it waited.
// Undo restores the actual data, but gives the entities new revisions.
struct Unchanged(Option<u64>);

impl ReversibleTransaction<Arena> for Unchanged {
    fn label(&self) -> String {
        tr!("between-vector-create")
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

    fn paths(&self, from: usize) -> Option<(&matching::Path, &matching::Path)> {
        let pair = self.pairs.get(from)?;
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

    /// Exchange destinations, recomputing both orientations and clearing the
    /// two obsolete sets of anchors. An invalid swap leaves the plan alone.
    pub fn rematch(&mut self, from: usize, to: usize) -> bool {
        let Some(other) = self.pairs.iter().position(|pair| pair.to == to) else {
            return false;
        };
        let Some(pair) = self.pairs.get(from) else {
            return false;
        };
        if from == other {
            return false;
        }
        let Some(a) = self.lookup.pair(from, to) else {
            return false;
        };
        let Some(b) = self.lookup.pair(other, pair.to) else {
            return false;
        };
        self.pairs[from] = a;
        self.pairs[other] = b;
        true
    }

    /// A point in picture pixels at fraction `u` of the paired stroke's
    /// length. The last drawing respects reversal and a closed path's seam.
    #[must_use]
    pub fn point(&self, arena: &Arena, from: usize, last: bool, u: f32) -> Option<[f32; 2]> {
        let pair = self.pairs.get(from)?;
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
        Some(std::array::from_fn(|i| self.lookup.bounds[i] + delta[i]))
    }

    fn checked<'a>(&self, arena: &'a Arena) -> Result<Span<'a>, String> {
        let held = span(arena, self.picture, self.folder, self.start)?;
        if held.frames != [self.start, self.end]
            || held.ids != [self.first, self.last]
            || held.ink != self.lookup.ids
            || !self.lookup.current(arena)
        {
            return Err(tr!("between-vector-stale"));
        }
        self.lookup.check_pairs(&self.pairs)?;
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
        strokes::interpolate(&self.lookup, &self.pairs, &first, &last, t)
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
        if !(1..=MAX_FRAMES).contains(&frames.len())
            || frames.windows(2).any(|ab| ab[0] >= ab[1])
            || frames[0] <= self.start
            || frames[frames.len() - 1] >= self.end
        {
            return Err(tr!("between-vector-spacing"));
        }
        let [w, h] = self
            .canvas(arena)
            .ok_or_else(|| tr!("between-vector-budget"))?;
        if frames.len() > self.frame_limit(arena) {
            return Err(tr!("between-vector-budget"));
        }
        let [first, last] = self.lookup.lines(arena)?;
        // Insert a sibling above the first cel. Landing on a folder
        // would put the generated drawings inside the first key.
        let orders = doc::keys_above(arena, self.picture, Some(self.first), frames.len());
        let mut taken: HashSet<_> = anim::cels(arena, self.picture, self.folder)
            .into_iter()
            .filter_map(|id| arena.get_by_id(id).ok().map(|e| e.name().to_owned()))
            .collect();
        let before = arena
            .get_by_id(self.first)
            .map_err(|e| e.to_string())?
            .name();
        let label = tr!("between-vector-create");
        let mut edit = Edit::new(label.clone()).then(Unchanged(Some(arena.revision())));
        let mut created = Vec::with_capacity(frames.len());
        let mut clips = Vec::with_capacity(frames.len());
        let time = |frame: u32| Time::from_frames(i64::from(frame), held.sequence.rate);
        for ((index, &frame), order) in frames.iter().enumerate().zip(orders) {
            let t = timing.weight((frame - self.start) as f32 / (self.end - self.start) as f32);
            let lines = strokes::interpolate(&self.lookup, &self.pairs, &first, &last, t)?;
            let raster =
                vector::render(&lines, w, h).ok_or_else(|| tr!("the-lines-cannot-be-drawn"))?;
            let name = cels::in_between_name(before, &taken);
            taken.insert(name.clone());
            // Same geometry and raster as add_vector_lines, with distinct
            // order keys allocated for the whole run before any spawn.
            let cel = Entity::new(name, raster)
                .with_class(vector::CLASS)
                .with_ext(vector::to_geometry(&lines))
                .with_property(cels::drawing::PROPERTY, cels::drawing::Role::Between.name());
            let id = cel.id();
            edit = edit.then(
                SpawnEntity::new(cel)
                    .with_relation(Relation::new(self.picture, CHILD, id).ordered(order))
                    .with_relation(Relation::new(self.folder, doc::MEMBER, id)),
            );
            let until = frames.get(index + 1).copied().unwrap_or(self.end);
            clips.push(Clip::new(id, time(frame), time(until) - time(frame)));
            created.push((frame, id));
        }
        // Split only this hold. Keep the original clip's ID, its custom
        // properties and every unrelated key, label and track intact.
        let mut sequence = held.sequence.clone();
        let row = sequence.tracks[held.track].clips_mut();
        row[held.index].duration = time(frames[0]) - time(self.start);
        let at = held.index + 1;
        row.splice(at..at, clips);
        let changed = SequenceEdit::between(self.picture, label, held.sequence, &sequence)
            .ok_or_else(|| tr!("between-vector-stale"))?;
        Ok((edit.then(changed), created))
    }
}
