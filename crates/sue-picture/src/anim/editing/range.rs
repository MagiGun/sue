//! Edit exposures and layer or camera curves as one range. The clipboard
//! keeps one row per source track, including rows without a cel.

use super::*;
use crate::anim::{self, motion, setup};
use crate::doc;
use motion::range as movement;
use std::collections::{BTreeMap, BTreeSet};
use sue_model::{SequenceEdit, picture};

mod copied;
pub mod sheet;

/// Extra passes inserted immediately after the picked frames.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cycle {
    /// Number of additional passes.
    pub copies: u32,
    /// Reverse every other pass, showing the turnaround frame once.
    pub ping_pong: bool,
}

impl Cycle {
    /// Frames in one additional pass.
    #[must_use]
    pub fn stride(self, span: u32) -> u32 {
        if self.ping_pong && span > 1 {
            span - 1
        } else {
            span
        }
    }

    /// Frames the operation would insert.
    #[must_use]
    pub fn extra(self, span: u32) -> u32 {
        self.stride(span).saturating_mul(self.copies)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Cels,
    Layer,
    Camera,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Target {
    kind: Kind,
    layer: Option<EntityId>,
}

fn target(track: &Track) -> Option<Target> {
    let (kind, layer) = match track.kind.as_str() {
        CELS => (Kind::Cels, anim::track_folder(track)),
        setup::LAYER => (Kind::Layer, Some(setup::track_layer(track)?)),
        setup::CAMERA => (Kind::Camera, Some(anim::track_folder(track)?)),
        _ => return None,
    };
    Some(Target { kind, layer })
}

/// Whole-layer commands can change a pose as well as the placement.
/// Consult its skeleton and World camera even when the target track
/// was resolved through the graph rather than a timeline row.
#[must_use]
pub fn layer_editable(arena: &Arena, layer: EntityId) -> bool {
    if crate::figure::of_layer(arena, layer).is_some() && !motion::figure::editable(arena, layer) {
        return false;
    }
    let picture_id = picture::picture_of(arena, layer);
    let parents = doc::folders_around(arena, layer);
    if !std::iter::once(layer)
        .chain(parents.iter().copied())
        .chain(picture_id)
        .all(|id| {
            arena
                .get_by_id(id)
                .is_ok_and(|entity| !picture::is_locked(entity))
        })
    {
        return false;
    }
    let Some(page) = picture_id else {
        return true;
    };
    let Some(active) = anim::timeline(arena, page) else {
        return true;
    };
    // Pixels and layer identities are shared between takes. This check also
    // runs while building menus, so skip the named picker and walk each row
    // once. Only a locked legacy cel row without a folder needs a clip scan.
    let on_path = |id| id == layer || id == page || parents.contains(&id);
    let allowed = |seq: &Sequence| {
        seq.tracks.iter().filter(|row| row.locked).all(|row| {
            let folder = anim::track_folder(row);
            !folder.is_some_and(on_path)
                && !setup::track_layer(row).is_some_and(on_path)
                && (row.kind != CELS
                    || folder.is_some()
                    || !row.clips().iter().filter_map(anim::key_cel).any(on_path))
        })
    };
    allowed(active)
        && arena
            .relations()
            .targets(page, setup::OTHER_TIMELINE)
            .into_iter()
            .all(|aside| anim::timeline(arena, aside).is_some_and(allowed))
}

/// Whether the row and all the layers that control it allow an edit.
#[must_use]
pub fn editable(arena: &Arena, track: &Track) -> bool {
    let Some(target) = target(track) else {
        return false;
    };
    !track.locked
        && target.layer.is_none_or(|layer| {
            if crate::figure::of_layer(arena, layer).is_some() {
                return motion::figure::editable(arena, layer);
            }
            std::iter::once(layer)
                .chain(doc::folders_around(arena, layer))
                .all(|id| {
                    arena
                        .get_by_id(id)
                        .is_ok_and(|entity| !picture::is_locked(entity))
                })
        })
}

#[derive(Clone, Debug)]
struct Row {
    target: Target,
    /// Sparse exposure runs, starting with the held cel or an explicit
    /// blank. Clip properties also keep named cels that are not drawn yet.
    runs: Vec<(u32, Clip)>,
    keys: Vec<motion::CopiedKey>,
}

/// A clipboard holding timeline references and curve data, never pixels.
#[derive(Clone, Debug, Default)]
pub struct Frames {
    span: u32,
    rate: Option<Rate>,
    rows: Vec<Row>,
}

impl Frames {
    /// A quick menu check. The paste itself checks the live layer links,
    /// track locks and destination types before copying any drawing.
    #[must_use]
    pub fn has_copied_cels(&self) -> bool {
        self.span > 0
            && self
                .rows
                .iter()
                .all(|row| row.target.kind == Kind::Cels && row.target.layer.is_some())
            && self.rows.iter().any(|row| {
                row.runs
                    .iter()
                    .any(|(_, clip)| anim::key_cel(clip).is_some())
            })
    }

    /// Whether it has neither cel exposures nor animation keys.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.span == 0
            || self
                .rows
                .iter()
                .all(|row| row.runs.is_empty() && row.keys.is_empty())
    }
}

fn validate(sequence: &Sequence, length: u32, selection: &Selection) -> Result<(), String> {
    if selection.span() == 0
        || selection.end > length
        || selection.tracks.is_empty()
        || selection
            .tracks
            .iter()
            .any(|&i| sequence.tracks.get(i).and_then(target).is_none())
    {
        return Err(tr!("timeline-select-frames"));
    }
    Ok(())
}

fn holds(track: &Track, frame: u32, rate: Rate, picture: EntityId) -> Clip {
    // Read the same key as cel_at, including older edits whose start is
    // a flick either side of the nominal frame boundary.
    let index = track
        .clips()
        .partition_point(|clip| anim::key_frame(clip, rate) <= frame);
    index.checked_sub(1).map_or_else(
        || key_clip(None, frame, picture, rate),
        |i| track.clips()[i].clone(),
    )
}

fn runs(track: &Track, selection: &Selection, rate: Rate, picture: EntityId) -> Vec<(u32, Clip)> {
    let mut runs = vec![(0, holds(track, selection.start, rate, picture))];
    for clip in track.clips() {
        let frame = crate::anim::key_frame(clip, rate);
        if frame >= selection.end {
            break;
        }
        if frame > selection.start {
            runs.push((frame - selection.start, clip.clone()));
        }
    }
    runs
}

/// Copy selected motion and exposure runs, retaining blank rows for
/// alignment. A locked track can be read but cannot be a destination.
pub fn copy(arena: &Arena, picture: EntityId, selection: &Selection) -> Result<Frames, String> {
    let sequence = timeline(arena, picture).ok_or_else(|| tr!("timeline-select-frames"))?;
    validate(sequence, length(arena, picture), selection)?;
    let rate = sequence.rate;
    let mut rows = Vec::with_capacity(selection.tracks.len());
    for &index in &selection.tracks {
        let track = &sequence.tracks[index];
        let target = target(track).ok_or_else(|| tr!("timeline-select-frames"))?;
        let runs = if target.kind == Kind::Cels {
            runs(track, selection, rate, picture)
        } else {
            Vec::new()
        };
        let keys = target.layer.map_or_else(Vec::new, |layer| {
            movement::copy(arena, layer, rate, selection.start..selection.end)
        });
        rows.push(Row { target, runs, keys });
    }
    Ok(Frames {
        span: selection.span(),
        rate: Some(rate),
        rows,
    })
}

/// One timeline operation. For a paste the frame is the playhead and the
/// selection names the destination tracks.
#[derive(Clone, Copy, Debug)]
pub enum Operation<'a> {
    /// Remove what was copied to the clipboard.
    Cut,
    /// Clear the selected frames.
    Delete,
    /// Move the selection on its own tracks to this frame.
    Move(u32),
    /// Reuse the selected drawings on their own tracks, leaving motion alone.
    CopyCels(u32),
    /// Paste the copied rows from this frame.
    Paste(u32, &'a Frames),
    /// Paste exposures onto animation folders using independent drawings.
    PasteCopies(u32, &'a Frames),
    /// Insert one or more passes after the selection.
    Repeat(Cycle),
}

impl Operation<'_> {
    fn label(self) -> String {
        match self {
            Self::Cut => tr!("cut-frames"),
            Self::Delete => tr!("delete-frames"),
            Self::Move(_) => tr!("timeline-move-frames"),
            Self::CopyCels(_) => tr!("timeline-copy-cels"),
            Self::Paste(..) => tr!("paste-frames"),
            Self::PasteCopies(..) => tr!("paste-copied-cels"),
            Self::Repeat(_) => tr!("repeat-selection"),
        }
    }
}

/// Resolve a multi-row paste from a click back on the first source row
/// by its layer IDs. Track numbers can change after a reorder.
fn destinations(
    sequence: &Sequence,
    selection: &Selection,
    frames: Option<&Frames>,
) -> Result<Vec<usize>, String> {
    let Some(frames) = frames else {
        return Ok(selection.tracks.clone());
    };
    if frames.rows.len() == selection.tracks.len() {
        return Ok(selection.tracks.clone());
    }
    let fail = || tr!("timeline-incompatible-rows");
    if selection.tracks.len() != 1
        || frames.rows.first().map(|row| row.target)
            != target(&sequence.tracks[selection.tracks[0]])
    {
        return Err(fail());
    }
    frames
        .rows
        .iter()
        .map(|row| {
            if row.target.layer.is_none() {
                return Err(fail());
            }
            sequence
                .tracks
                .iter()
                .position(|track| target(track) == Some(row.target))
                .ok_or_else(fail)
        })
        .collect()
}

fn check_targets(
    arena: &Arena,
    sequence: &Sequence,
    indices: &[usize],
    frames: Option<&Frames>,
) -> Result<(), String> {
    let mut seen = BTreeSet::new();
    let mut tracks = BTreeSet::new();
    for (i, &index) in indices.iter().enumerate() {
        let track = &sequence.tracks[index];
        if !editable(arena, track) {
            return Err(tr!("timeline-locked-rows"));
        }
        let to = target(track).ok_or_else(|| tr!("timeline-select-frames"))?;
        if !tracks.insert(index) || to.layer.is_some_and(|id| !seen.insert(id)) {
            return Err(tr!("timeline-incompatible-rows"));
        }
        if let Some(frames) = frames {
            let row = &frames.rows[i];
            if row.target.kind != to.kind
                || (to.kind == Kind::Cels && row.target.layer != to.layer)
                || to
                    .layer
                    .is_some_and(|id| !motion::accepts(arena, id, &row.keys))
                || row.runs.iter().any(|(_, clip)| {
                    clip.properties.get(BLANK).and_then(Value::as_bool) != Some(true)
                        && (arena.get_by_id(clip.source).is_err()
                            || !anim::may_show(arena, sequence, index, clip.source))
                })
            {
                return Err(tr!("timeline-incompatible-rows"));
            }
        }
    }
    Ok(())
}

fn place(track: &mut Track, mut clip: Clip, frame: u32, rate: Rate, picture: EntityId) {
    clip.id = 0;
    clip.start = Time::from_frames(i64::from(frame), rate);
    if clip.properties.get(BLANK).and_then(Value::as_bool) == Some(true) {
        clip.source = picture;
    }
    track.clips_mut().push(clip);
}

fn durations(track: &mut Track, rate: Rate, length: u32) {
    track.sort();
    anim::update_holds(track, rate, length);
}

/// Replace exposure runs, restoring the old hold at the far edge.
fn overlay(
    track: &mut Track,
    range: std::ops::Range<u32>,
    runs: &[(u32, Clip)],
    rate: Rate,
    length: u32,
    picture: EntityId,
) {
    let after = holds(track, range.end, rate, picture);
    let restore = range.end < length
        && !track
            .clips()
            .iter()
            .any(|clip| anim::key_frame(clip, rate) == range.end);
    track
        .clips_mut()
        .retain(|clip| !range.contains(&crate::anim::key_frame(clip, rate)));
    if restore {
        place(track, after, range.end, rate, picture);
    }
    if runs.is_empty() {
        place(
            track,
            key_clip(None, range.start, picture, rate),
            range.start,
            rate,
            picture,
        );
    } else {
        for (offset, clip) in runs {
            place(track, clip.clone(), range.start + offset, rate, picture);
        }
    }
    durations(track, rate, length);
}

/// A diamond identifies one layer and one exact frame. Keep this sparse:
/// selecting two rows must never take keys from a row between them.
pub type Keyframes = BTreeSet<(EntityId, u32)>;

/// Check every destination, including keys earlier or later than the
/// grabbed one. Copies must not replace another selected source.
#[must_use]
pub fn shifted_keys(
    keys: &Keyframes,
    length: u32,
    offset: i64,
    duplicate: bool,
) -> Option<Keyframes> {
    keys.iter()
        .map(|&(layer, frame)| {
            let to = u32::try_from(i64::from(frame).checked_add(offset)?).ok()?;
            (frame < length && to < length && !(duplicate && keys.contains(&(layer, to))))
                .then_some((layer, to))
        })
        .collect()
}

/// One transaction for a whole keyframe gesture. Prepare one edit per
/// layer so multiple keys on the same curve cannot overwrite each other.
pub fn drag_keyframes(
    arena: &Arena,
    picture: EntityId,
    keys: &Keyframes,
    offset: i64,
    duplicate: bool,
) -> Result<Option<Edit>, String> {
    if offset == 0 || keys.is_empty() {
        return Ok(None);
    }
    let sequence = timeline(arena, picture).ok_or_else(|| tr!("timeline-select-frames"))?;
    let targets = shifted_keys(keys, length(arena, picture), offset, duplicate)
        .ok_or_else(|| tr!("timeline-keys-drop"))?;
    let time = |frame: u32| Time::from_frames(i64::from(frame), sequence.rate);
    let mut layers = BTreeMap::<EntityId, Vec<_>>::new();
    // Translation preserves the sorted order of (layer, frame) pairs.
    for (&(layer, from), (_, to)) in keys.iter().zip(targets) {
        layers
            .entry(layer)
            .or_default()
            .push((time(from), time(to)));
    }
    let label = match (duplicate, keys.len()) {
        (true, 1) => tr!("duplicate-keyframe"),
        (false, 1) => tr!("move-keyframe"),
        (true, _) => tr!("timeline-duplicate-keys"),
        (false, _) => tr!("timeline-move-keys"),
    };
    let mut edit = Edit::new(label);
    for (layer, mut times) in layers {
        let writable = if let Some(strip) = anim::audio::mix::strip_of(sequence, layer) {
            !strip.locked(sequence)
        } else {
            let row = setup::track_of_layer(sequence, layer)
                .or_else(|| anim::track_of(sequence, layer))
                .ok_or_else(|| tr!("timeline-incompatible-rows"))?;
            editable(arena, &sequence.tracks[row]) && layer_editable(arena, layer)
        };
        if !writable {
            return Err(tr!("timeline-locked-rows"));
        }
        let available = motion::key_times(arena, layer);
        if times
            .iter()
            .any(|(from, _)| available.binary_search(from).is_err())
        {
            return Err(tr!("no-keyframe-on-this-frame"));
        }
        if offset > 0 {
            times.reverse();
        }
        if let Some(changed) = motion::drag_keys(arena, layer, &times, duplicate) {
            edit = edit.then(changed);
        }
    }
    Ok((!edit.is_empty()).then_some(edit))
}

/// Check an Alt-drag before drawing its preview. A copy must leave all
/// its source frames intact and fit on the existing timeline.
pub fn can_copy_cels(
    arena: &Arena,
    sequence: &Sequence,
    length: u32,
    selection: &Selection,
    to: u32,
) -> Result<(), String> {
    validate(sequence, length, selection)?;
    if to > length - selection.span()
        || (to < selection.end && to + selection.span() > selection.start)
    {
        return Err(tr!("timeline-copy-cels-range"));
    }
    if selection
        .tracks
        .iter()
        .any(|&i| sequence.tracks[i].kind != CELS)
    {
        return Err(tr!("timeline-incompatible-rows"));
    }
    check_targets(arena, sequence, &selection.tracks, None)?;
    let mut assigned = false;
    for &index in &selection.tracks {
        let track = &sequence.tracks[index];
        // A key can displace a locked drawing held from an earlier frame.
        for start in [selection.start, to] {
            let span = start..start + selection.span();
            for (_, cel, _) in anim::visible_keys(track, sequence.rate, span) {
                let Some(cel) = cel else { continue };
                let Ok(entity) = arena.get_by_id(cel) else {
                    return Err(tr!("timeline-incompatible-rows"));
                };
                if picture::is_locked(entity) {
                    return Err(tr!("timeline-locked-rows"));
                }
                assigned |= start == selection.start;
            }
        }
    }
    if !assigned {
        return Err(tr!("duplicate-cel-no-drawing"));
    }
    Ok(())
}

/// A single assignment holds to the next key. A selected span includes
/// its holds and blanks and restores what followed the destination.
fn copy_cels(
    arena: &Arena,
    picture: EntityId,
    sequence: &Sequence,
    length: u32,
    selection: &Selection,
    to: u32,
) -> Result<Option<Edit>, String> {
    if to == selection.start {
        return Ok(None);
    }
    can_copy_cels(arena, sequence, length, selection, to)?;
    let rate = sequence.rate;
    let mut out = sequence.clone();
    for &index in &selection.tracks {
        let track = &mut out.tracks[index];
        let source = runs(track, selection, rate, picture);
        if source
            .iter()
            .filter_map(|(_, clip)| anim::key_cel(clip))
            .any(|cel| {
                arena.get_by_id(cel).is_err() || !anim::may_show(arena, sequence, index, cel)
            })
        {
            return Err(tr!("timeline-incompatible-rows"));
        }
        if selection.span() == 1 {
            let clip = &source[0].1;
            if anim::key_cel(clip).is_some() {
                track
                    .clips_mut()
                    .retain(|old| anim::key_frame(old, rate) != to);
                place(track, clip.clone(), to, rate, picture);
                durations(track, rate, length);
            }
        } else {
            overlay(
                track,
                to..to + selection.span(),
                &source,
                rate,
                length,
                picture,
            );
        }
    }
    let label = Operation::CopyCels(to).label();
    Ok(SequenceEdit::between(picture, &label, sequence, &out)
        .map(|change| Edit::new(label).then(change)))
}

fn repeat_cels(
    track: &mut Track,
    selection: &Selection,
    cycle: Cycle,
    picture: EntityId,
    rate: Rate,
    length: u32,
) {
    let original = runs(track, selection, rate, picture);
    let span = selection.span();
    let stride = cycle.stride(span);
    let skip = span - stride;
    let added = cycle.extra(span);
    let after = holds(track, selection.end, rate, picture);
    let restore = selection.end < length
        && !track
            .clips()
            .iter()
            .any(|clip| anim::key_frame(clip, rate) == selection.end);
    for clip in track.clips_mut() {
        let frame = anim::key_frame(clip, rate);
        if frame >= selection.end {
            clip.start = Time::from_frames(i64::from(frame) + i64::from(added), rate);
        }
    }
    if restore {
        place(track, after, selection.end + added, rate, picture);
    }
    for pass in 0..cycle.copies {
        let reverse = cycle.ping_pong && pass.is_multiple_of(2);
        let start = selection.end + pass * stride;
        for (index, (offset, clip)) in original.iter().enumerate() {
            let end = original.get(index + 1).map_or(span, |(offset, _)| *offset);
            let (from, until) = if reverse {
                (span - end, span - *offset)
            } else {
                (*offset, end)
            };
            if until > skip {
                place(
                    track,
                    clip.clone(),
                    start + from.saturating_sub(skip),
                    rate,
                    picture,
                );
            }
        }
    }
    durations(track, rate, length + added);
}

/// A layer that runs through the insertion stays visible during the new
/// frames. Explicit gaps, trims and split boundaries remain intentional.
pub(in crate::anim) fn extend(track: &mut Track, at: u32, added: u32, rate: Rate) {
    // Use rounded frame boundaries. At 13 fps adding two four-frame
    // durations would leave a full-length clip one flick short.
    let end = Time::from_frames(i64::from(at) + i64::from(added), rate);
    let at = Time::from_frames(i64::from(at), rate);
    let duration = end - at;
    for clip in track.clips_mut() {
        if clip.start >= at {
            clip.start = clip.start + duration;
        } else if clip.end() >= at {
            clip.duration = clip.duration + duration;
        }
    }
}

/// Standalone folder clips gate playback of every cel beneath them.
/// Follow the old sheet end once per ancestor, leaving intentionally
/// edited boundaries to the artist and explicitly selected rows to the
/// ordinary range operation.
fn extend_ancestors(
    arena: &Arena,
    sequence: &mut Sequence,
    indices: &[usize],
    length: u32,
    new_length: u32,
) -> Result<(), String> {
    if new_length <= length {
        return Ok(());
    }
    let ancestors: BTreeSet<_> = indices
        .iter()
        .map(|&i| &sequence.tracks[i])
        .filter(|track| track.kind == CELS)
        .filter_map(anim::track_folder)
        .flat_map(|folder| doc::folders_around(arena, folder))
        .collect();
    cover_ancestors(arena, sequence, &ancestors, indices, length, new_length)
}

// New scan tracks do not exist in the arena yet. Let their intended
// parents use the same coverage check as a retimed exposure.
pub(in crate::anim) fn cover_ancestors(
    arena: &Arena,
    sequence: &mut Sequence,
    ancestors: &BTreeSet<EntityId>,
    indices: &[usize],
    length: u32,
    new_length: u32,
) -> Result<(), String> {
    if ancestors.is_empty() {
        return Ok(());
    }
    let rate = sequence.rate;
    let old_end = Time::from_frames(i64::from(length), rate);
    let new_end = Time::from_frames(i64::from(new_length), rate);
    for (i, track) in sequence.tracks.iter_mut().enumerate() {
        let Some(layer) = setup::track_layer(track) else {
            continue;
        };
        if !ancestors.contains(&layer)
            || indices.contains(&i)
            || !setup::standalone_layer(arena, layer)
        {
            continue;
        }
        if !editable(arena, track) {
            return Err(tr!("timeline-locked-rows"));
        }
        match track.clips() {
            [clip] if clip.start == Time::ZERO && clip.end() >= new_end => continue,
            [clip]
                if clip.source == layer
                    && clip.start == Time::ZERO
                    && clip.source_in == Time::ZERO
                    && clip.end() == old_end =>
            {
                extend(track, length, new_length - length, rate)
            }
            _ => return Err(tr!("sheet-trimmed-ancestor", name = track.name.as_str())),
        }
    }
    Ok(())
}

/// Check the whole selection before offering to repeat it. A span that
/// starts and ends between two keys can still contain a visible tween.
pub fn can_repeat(arena: &Arena, picture: EntityId, selection: &Selection) -> Result<(), String> {
    let sequence = timeline(arena, picture).ok_or_else(|| tr!("timeline-select-frames"))?;
    let length = length(arena, picture);
    validate(sequence, length, selection)?;
    check_targets(arena, sequence, &selection.tracks, None)?;
    if length.saturating_add(selection.span().saturating_sub(1).max(1)) > 100_000 {
        return Err(tr!("timeline-too-long"));
    }
    let visible = selection.tracks.iter().any(|&index| {
        let track = &sequence.tracks[index];
        if track.kind == CELS {
            return true;
        }
        let Some(layer) = target(track).and_then(|target| target.layer) else {
            return false;
        };
        let Some(animation) = arena
            .get_by_id(layer)
            .ok()
            .and_then(|entity| entity.ext::<sue_model::Animation>())
        else {
            return false;
        };
        movement::channels(arena, layer)
            .iter()
            .filter_map(|name| animation.channel(name))
            .any(|curve| {
                curve.keys().first().is_some_and(|key| {
                    crate::anim::frame_index(key.time, sequence.rate) < i64::from(selection.end)
                }) && curve.keys().last().is_some_and(|key| {
                    crate::anim::frame_index(key.time, sequence.rate) >= i64::from(selection.start)
                })
            })
    });
    if visible {
        Ok(())
    } else {
        Err(tr!("timeline-select-frames"))
    }
}

/// Prepare the entire operation before committing any part of it. Undo
/// holds the modified rows, affected curves and any newly copied layers.
pub fn change(
    arena: &Arena,
    picture: EntityId,
    selection: &Selection,
    operation: Operation<'_>,
) -> Result<Option<Edit>, String> {
    let sequence = timeline(arena, picture).ok_or_else(|| tr!("timeline-select-frames"))?;
    let length = length(arena, picture);
    validate(sequence, length, selection)?;
    let moved;
    let mut destination = match operation {
        Operation::CopyCels(to) => {
            return copy_cels(arena, picture, sequence, length, selection, to);
        }
        Operation::PasteCopies(at, frames) => {
            if !frames.has_copied_cels() || at >= length {
                return Err(tr!("paste-copied-cels-selection"));
            }
            Some((at, frames))
        }
        Operation::Paste(at, frames) => Some((at, frames)),
        Operation::Move(at) => {
            if at == selection.start {
                return Ok(None);
            }
            moved = copy(arena, picture, selection)?;
            Some((at, &moved))
        }
        _ => None,
    };
    if destination.is_some_and(|(_, frames)| frames.is_empty()) {
        return Ok(None);
    }
    let frames = destination.map(|(_, frames)| frames);
    let indices = destinations(sequence, selection, frames).map_err(|reason| {
        if matches!(operation, Operation::PasteCopies(..)) {
            tr!("paste-copied-cels-selection")
        } else {
            reason
        }
    })?;
    if let Operation::Repeat(cycle) = operation {
        if cycle.copies == 0 {
            return Ok(None);
        }
        can_repeat(arena, picture, selection)?;
    } else if !matches!(operation, Operation::PasteCopies(..)) {
        check_targets(arena, sequence, &indices, frames)?;
    }
    let new_length = match operation {
        Operation::Repeat(cycle) => length.saturating_add(cycle.extra(selection.span())),
        _ => destination.map_or(length, |(at, frames)| {
            length.max(at.saturating_add(frames.span))
        }),
    };
    if new_length > 100_000 {
        return Err(tr!("timeline-too-long"));
    }
    let rate = sequence.rate;
    let label = operation.label();
    let mut edit = Edit::new(&label);
    let remapped;
    if let Operation::PasteCopies(at, frames) = operation {
        let (layers, copies) = copied::prepare(arena, picture, sequence, &indices, at, frames)?;
        edit = edit.then(layers);
        remapped = copies;
        destination = Some((at, &remapped));
    }
    let remove = matches!(
        operation,
        Operation::Cut | Operation::Delete | Operation::Move(_)
    );
    // Moving and pasting keys within the current length leaves every
    // sequence clip intact. Skip copying even the selected rows then.
    let mut out = (new_length > length || indices.iter().any(|&i| sequence.tracks[i].kind == CELS))
        .then(|| sequence.clone());
    if let Some(sequence) = &mut out {
        extend_ancestors(arena, sequence, &indices, length, new_length)?;
    }
    for (row, index) in indices.into_iter().enumerate() {
        if let Some(sequence) = &mut out {
            let track = &mut sequence.tracks[index];
            if let Operation::Repeat(cycle) = operation {
                if track.kind == CELS {
                    repeat_cels(track, selection, cycle, picture, rate, length);
                } else {
                    extend(track, selection.end, new_length - length, rate);
                }
            } else if track.kind == CELS {
                if remove {
                    overlay(
                        track,
                        selection.start..selection.end,
                        &[],
                        rate,
                        length,
                        picture,
                    );
                }
                if let Some((at, frames)) = destination {
                    overlay(
                        track,
                        at..at + frames.span,
                        &frames.rows[row].runs,
                        rate,
                        new_length,
                        picture,
                    );
                }
            } else if new_length > length {
                extend(track, length, new_length - length, rate);
            }
        }
        let Some(layer) = target(&sequence.tracks[index]).and_then(|target| target.layer) else {
            continue;
        };
        let motion = if let Operation::Repeat(cycle) = operation {
            movement::repeat(arena, layer, rate, selection, cycle, length)
        } else {
            let paste = destination.map(|(at, frames)| movement::Paste {
                at,
                rate: frames.rate.unwrap_or(rate),
                keys: &frames.rows[row].keys,
            });
            movement::replace(
                arena,
                layer,
                rate,
                remove.then_some(selection.start..selection.end),
                paste,
                &label,
            )
        };
        if let Some(motion) = motion {
            edit = edit.then(motion);
        }
    }
    if let Some(out) = out
        && let Some(changed) = SequenceEdit::between(picture, &label, sequence, &out)
    {
        edit = edit.then(changed);
    }
    if new_length != length {
        edit = edit.then(SetProperty::new(picture, LENGTH, i64::from(new_length)));
    }
    Ok((!edit.is_empty()).then_some(edit))
}

#[cfg(test)]
mod tests;
