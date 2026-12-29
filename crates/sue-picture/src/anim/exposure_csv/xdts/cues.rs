//! Timeline-owned sheet annotations. They have no audio or render semantics.
//! Keep explicit continuation rows and the exact camera strings, including
//! empty positions. A missing row means no instruction on that frame.

use super::*;
use crate::doc::Edit;
use serde_json::{Map, Value};
use sue_model::{Sequence, SequenceEdit};

mod wire;

// A native sequence property follows timeline switches, undo, and .sue I/O.
// It holds just the two sparse fields, never a copy of drawing assignments.
pub(super) const PROPERTY: &str = "anim.xdts.cues";
const MAX_TRACKS: usize = 4096;
const MAX_RECORDS: usize = 100_000;
type Extra = Map<String, Value>;

/// Dialogue and camera fields in an XDTS exposure sheet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CueKind {
    /// A speaker followed by optional dialogue text.
    Dialogue,
    /// Direction, position, magnification, angle and rotation center.
    Camera,
}

impl CueKind {
    fn limit(self) -> usize {
        match self {
            Self::Dialogue => 2,
            Self::Camera => 7,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
struct Cell {
    // Empty data arrays are distinct from an absent row.
    values: Vec<String>,
    frame_extra: Extra,
    data_extra: Extra,
}

impl Cell {
    fn continues(&self) -> bool {
        self.values.first().is_some_and(|s| s == HOLD)
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
struct Column {
    extra: Extra,
    rows: BTreeMap<u32, Cell>,
}

impl Column {
    // Recreate an interrupted line at the far side of a range. For a
    // plain camera continuation keep its start tuple. When this row has
    // its own parameters, retain those strings instead of interpolating.
    fn restore_start(&mut self, at: u32, kind: CueKind) -> Result<(), String> {
        if !self.rows.get(&at).is_some_and(Cell::continues) {
            return Ok(());
        }
        let first = self
            .rows
            .range(..at)
            .rev()
            .map(|(_, c)| c)
            .find(|c| !c.continues())
            .ok_or_else(invalid)?;
        let mut values = first.values.clone();
        let cell = self.rows.get_mut(&at).ok_or_else(invalid)?;
        if kind == CueKind::Camera && cell.values.len() > 1 {
            values.truncate(1);
            values.extend_from_slice(&cell.values[1..]);
        }
        cell.values = values;
        Ok(())
    }

    fn check(&self, kind: CueKind) -> Result<(), String> {
        let mut next = None;
        for (&at, cue) in &self.rows {
            if cue.values.len() > kind.limit()
                || (cue.continues()
                    && (next != Some(at) || (kind == CueKind::Dialogue && cue.values.len() != 1)))
                || cue
                    .values
                    .first()
                    .is_some_and(|s| matches!(s.as_str(), TICK | REVERSE | BLANK))
            {
                return Err(tr!("xdts-cue-cell", frame = at + 1));
            }
            next = (!cue.values.is_empty()).then_some(at + 1);
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
struct Lane {
    // A heading can reserve a column without any corresponding track.
    header: Option<Extra>,
    names: Vec<String>,
    field: Option<Extra>,
    tracks: BTreeMap<usize, Column>,
}

/// A read-only view decoded once per timeline revision. All indices are
/// zero-based. The only document state is the sequence's own property.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cues {
    dialogue: Lane,
    camera: Lane,
}

fn invalid() -> String {
    tr!("xdts-cues")
}

impl Cues {
    fn lane(&self, kind: CueKind) -> &Lane {
        match kind {
            CueKind::Dialogue => &self.dialogue,
            CueKind::Camera => &self.camera,
        }
    }

    fn lane_mut(&mut self, kind: CueKind) -> &mut Lane {
        match kind {
            CueKind::Dialogue => &mut self.dialogue,
            CueKind::Camera => &mut self.camera,
        }
    }

    /// All reserved headings, including empty and repeated names.
    #[must_use]
    pub fn names(&self, kind: CueKind) -> &[String] {
        &self.lane(kind).names
    }

    /// The exact strings on this row, without resolving continuations.
    #[must_use]
    pub fn cell(&self, kind: CueKind, track: usize, frame: u32) -> Option<&[String]> {
        let row = self.lane(kind).tracks.get(&track)?.rows.get(&frame)?;
        (!row.values.is_empty()).then_some(&row.values)
    }

    /// Populated rows in increasing frame order, including continuations.
    pub fn cells(&self, kind: CueKind, track: usize) -> impl Iterator<Item = (u32, &[String])> {
        self.records(kind, track)
            .filter(|(_, values)| !values.is_empty())
    }

    /// Stored rows including explicit empty data arrays, in frame order.
    pub fn records(&self, kind: CueKind, track: usize) -> impl Iterator<Item = (u32, &[String])> {
        self.lane(kind)
            .tracks
            .get(&track)
            .into_iter()
            .flat_map(|column| &column.rows)
            .map(|(&frame, row)| (frame, row.values.as_slice()))
    }

    /// Number of retained extension properties on the heading, field,
    /// track, frame and instruction. None means that object is absent.
    /// This exposes no opaque values or mutable document data.
    #[must_use]
    pub fn extension_counts(&self, kind: CueKind, track: usize, frame: u32) -> [Option<usize>; 5] {
        let lane = self.lane(kind);
        let column = lane.tracks.get(&track);
        let row = column.and_then(|column| column.rows.get(&frame));
        [
            lane.header.as_ref().map(Extra::len),
            lane.field.as_ref().map(Extra::len),
            column.map(|column| column.extra.len()),
            row.map(|cell| cell.frame_extra.len()),
            row.filter(|cell| !cell.values.is_empty())
                .map(|cell| cell.data_extra.len()),
        ]
    }

    pub(super) fn has_columns(&self) -> bool {
        !self.dialogue.names.is_empty() || !self.camera.names.is_empty()
    }

    pub(super) fn check_length(&self, length: u32) -> Result<(), String> {
        for lane in [&self.dialogue, &self.camera] {
            for track in lane.tracks.values() {
                if track
                    .rows
                    .last_key_value()
                    .is_some_and(|(&at, _)| at >= length)
                {
                    return Err(tr!("xdts-cue-cut"));
                }
            }
        }
        Ok(())
    }

    // Only explicit source tracks replace timing. Names without a track
    // reserve their slots. An omitted column or field keeps its native data.
    pub(super) fn overlay(&mut self, incoming: Self, duration: u32) -> Result<(), String> {
        for (kind, src) in [
            (CueKind::Dialogue, incoming.dialogue),
            (CueKind::Camera, incoming.camera),
        ] {
            let lane = self.lane_mut(kind);
            if let Some(extra) = src.header {
                lane.header.get_or_insert_default().extend(extra);
                lane.names
                    .splice(..src.names.len().min(lane.names.len()), src.names);
            }
            if let Some(extra) = src.field {
                lane.field.get_or_insert_default().extend(extra);
            }
            for (index, mut column) in src.tracks {
                let target = lane.tracks.entry(index).or_default();
                target.extra.extend(column.extra);
                // Do not turn a surviving suffix into a continuation of a
                // different line. A no-op import must leave it byte-identical.
                if !target.rows.range(..duration).eq(column.rows.iter()) {
                    // An external table may omit vendor data already held on
                    // native rows. Do not silently erase such annotations.
                    for (at, old) in target.rows.range(..duration) {
                        if (!old.frame_extra.is_empty() || !old.data_extra.is_empty())
                            && column.rows.get(at).is_none_or(|new| {
                                new.frame_extra != old.frame_extra
                                    || new.data_extra != old.data_extra
                            })
                        {
                            return Err(tr!("xdts-extra"));
                        }
                    }
                    target.restore_start(duration, kind)?;
                    column.rows.append(&mut target.rows.split_off(&duration));
                    target.rows = column.rows;
                }
            }
        }
        Ok(())
    }
}

/// Check a proposed duration before changing any settings.
///
/// # Errors
/// A cut would discard a cue or the local sheet is unreadable.
pub fn check_duration(sequence: &Sequence, length: u32) -> Result<(), String> {
    Cues::of(sequence)?.check_length(length)
}

fn change(
    arena: &Arena,
    picture: EntityId,
    apply: impl FnOnce(&mut Cues, u32) -> Result<(), String>,
) -> Result<Option<Edit>, String> {
    let sequence = anim::timeline(arena, picture)
        .ok_or_else(|| tr!("make-timeline-first-animation-timeline-new"))?;
    if arena.get_by_id(picture).is_ok_and(picture::is_locked) {
        return Err(tr!("timeline-locked-rows"));
    }
    let mut cues = Cues::of(sequence)?;
    let length = anim::length(arena, picture);
    cues.check_length(length)?;
    apply(&mut cues, length)?;
    let mut next = sequence.clone();
    cues.store(&mut next)?;
    let title = tr!("exposure-sheet");
    Ok(SequenceEdit::between(picture, &title, sequence, &next)
        .map(|delta| Edit::new(&title).then(delta)))
}

/// Rename a heading or append at the end, preserving existing track numbers.
///
/// # Errors
/// A missing or locked timeline, skipped track number or oversized sheet.
pub fn set_heading(
    arena: &Arena,
    picture: EntityId,
    kind: CueKind,
    track: usize,
    name: &str,
) -> Result<Option<Edit>, String> {
    change(arena, picture, |cues, _| {
        let lane = cues.lane_mut(kind);
        if track > lane.names.len() || track >= MAX_TRACKS || name.len() > MAX_BYTES {
            return Err(invalid());
        }
        if track == lane.names.len() {
            lane.header.get_or_insert_default();
            lane.names.push(name.to_owned());
        } else {
            name.clone_into(&mut lane.names[track]);
        }
        Ok(())
    })
}

/// Write the exact strings for one frame. An empty slice clears the
/// instruction. A following continuation resumes as a new line on clear.
///
/// # Errors
/// A missing or locked timeline, invalid track, frame or values, or an
/// edit that cannot retain unsupported metadata on a cleared instruction.
pub fn set_cue(
    arena: &Arena,
    picture: EntityId,
    kind: CueKind,
    track: usize,
    frame: u32,
    values: &[String],
) -> Result<Option<Edit>, String> {
    change(arena, picture, |cues, length| {
        let lane = cues.lane_mut(kind);
        if track >= lane.names.len()
            || values.len() > kind.limit()
            || values.iter().map(String::len).sum::<usize>() > MAX_BYTES
        {
            return Err(invalid());
        }
        if frame >= length {
            return Err(tr!("xdts-duration"));
        }
        if values.is_empty() {
            let Some(column) = lane.tracks.get_mut(&track) else {
                return Ok(());
            };
            let Some(cell) = column.rows.get(&frame) else {
                return Ok(());
            };
            if cell.values.is_empty() {
                return Ok(());
            }
            if !cell.data_extra.is_empty() {
                return Err(tr!("xdts-extra"));
            }
            let remove = cell.frame_extra.is_empty();
            column.restore_start(frame + 1, kind)?;
            if remove {
                column.rows.remove(&frame);
            } else if let Some(row) = column.rows.get_mut(&frame) {
                row.values.clear();
            }
        } else {
            lane.field.get_or_insert_default();
            let column = lane.tracks.entry(track).or_default();
            values.clone_into(&mut column.rows.entry(frame).or_default().values);
            column.check(kind)?;
        }
        Ok(())
    })
}

// Whole-timeline Insert / Delete Frame. Selected-track operations never
// touch these independent columns. Work on the candidate sequence only.
pub(in crate::anim) fn shift_cues(
    sequence: &mut Sequence,
    frame: u32,
    by: i64,
    length: u32,
) -> Result<(), String> {
    if sequence.properties.get(PROPERTY).is_none() {
        return Ok(());
    }
    let mut cues = Cues::of(sequence)?;
    let used: usize = cues
        .dialogue
        .tracks
        .values()
        .chain(cues.camera.tracks.values())
        .map(|track| track.rows.len())
        .sum();
    let mut remaining = MAX_RECORDS.saturating_sub(used);
    let start = frame.saturating_add(1);
    let count = u32::try_from(by.unsigned_abs()).map_err(|_| invalid())?;
    for kind in [CueKind::Dialogue, CueKind::Camera] {
        for column in cues.lane_mut(kind).tracks.values_mut() {
            if by < 0 {
                let end = start.saturating_add(count);
                // A continuation whose head is cut must remain an independent
                // instruction, even when a different line precedes the cut.
                if column
                    .rows
                    .range(start..end)
                    .any(|(_, c)| !c.frame_extra.is_empty() || !c.data_extra.is_empty())
                {
                    return Err(tr!("xdts-extra"));
                }
                if column.rows.range(start..end).any(|(_, c)| !c.continues()) {
                    column.restore_start(end, kind)?;
                }
                let suffix = column.rows.split_off(&end);
                drop(column.rows.split_off(&start));
                column
                    .rows
                    .extend(suffix.into_iter().map(|(at, cell)| (at - count, cell)));
            } else if by > 0 {
                let suffix = column.rows.split_off(&start);
                let continues = suffix.get(&start).is_some_and(Cell::continues);
                if continues {
                    // Bound new explicit rows over *all* tracks, before
                    // expanding a hold on a potentially very wide sheet.
                    remaining = remaining
                        .checked_sub(count as usize)
                        .ok_or_else(|| tr!("xdts-cue-size"))?;
                    for at in start..start.saturating_add(count) {
                        column.rows.insert(
                            at,
                            Cell {
                                values: vec![HOLD.to_owned()],
                                ..Default::default()
                            },
                        );
                    }
                }
                for (at, cell) in suffix {
                    column
                        .rows
                        .insert(at.checked_add(count).ok_or_else(invalid)?, cell);
                }
            }
        }
    }
    cues.check_length(length)?;
    cues.store(sequence)
}

/// Changes to an existing numbered column within a single field.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ColumnEdit {
    /// Move the column into the specified slot and shift intervening columns.
    MoveTo(usize),
    /// Remove only an empty column with no retained track or frame metadata.
    RemoveEmpty,
}

impl Cues {
    /// Whether removing this heading would keep all stored records and
    /// extensions. An explicit empty XDTS record can itself carry meaning.
    #[must_use]
    pub fn can_remove_empty(&self, kind: CueKind, track: usize) -> bool {
        let lane = self.lane(kind);
        track < lane.names.len()
            && lane
                .tracks
                .get(&track)
                .is_none_or(|column| column.rows.is_empty() && column.extra.is_empty())
            && (lane.names.len() > 1
                || (lane.header.as_ref().is_none_or(Extra::is_empty)
                    && lane.field.as_ref().is_none_or(Extra::is_empty)))
    }
}

/// Reorder headings with all their records or remove one empty heading.
/// Numbered slots are local to one field. The other field is unchanged.
///
/// # Errors
/// A missing or locked timeline, invalid slot or a nonempty column.
pub fn arrange_column(
    arena: &Arena,
    picture: EntityId,
    kind: CueKind,
    track: usize,
    action: ColumnEdit,
) -> Result<Option<Edit>, String> {
    change(arena, picture, |cues, _| {
        if action == ColumnEdit::RemoveEmpty && !cues.can_remove_empty(kind, track) {
            return Err(tr!("sheet-cue-protected"));
        }
        let lane = cues.lane_mut(kind);
        if track >= lane.names.len() {
            return Err(invalid());
        }
        let name = lane.names.remove(track);
        let column = lane.tracks.remove(&track);
        let dest = match action {
            ColumnEdit::MoveTo(to) if to <= lane.names.len() => {
                lane.names.insert(to, name);
                Some(to)
            }
            ColumnEdit::MoveTo(_) => return Err(invalid()),
            ColumnEdit::RemoveEmpty if lane.names.is_empty() => {
                *lane = Lane::default();
                return Ok(());
            }
            ColumnEdit::RemoveEmpty => None,
        };
        // Sparse tracks may skip a reserved heading completely. Shift by
        // slot, keeping the distinction between a blank and an absent track.
        let mut moved = BTreeMap::new();
        for (slot, data) in std::mem::take(&mut lane.tracks) {
            let slot = slot - usize::from(slot > track);
            let slot = slot + usize::from(dest.is_some_and(|n| n <= slot));
            moved.insert(slot, data);
        }
        if let (Some(slot), Some(data)) = (dest, column) {
            moved.insert(slot, data);
        }
        lane.tracks = moved;
        Ok(())
    })
}
