//! A sheet replaces the named columns in full. Frame numbers are one
//! based. Empty cells and omitted frames hold the previous key.
//! A lowercase x starts a blank, and 'x names a drawing called x.

pub mod xdts;

use super::{
    BLANK, Edit, LENGTH, editing::range::editable, folders, key_cel, key_frame, length, timeline,
    track_folder, track_name, update_holds,
};
use std::collections::{BTreeMap, BTreeSet};
use sue_core::{Arena, EntityId, Rate, Time, txn::SetProperty};
use sue_io::DelimitedFormat;
use sue_model::{Clip, Sequence, SequenceEdit, Track};

#[cfg(test)]
mod tests;

/// Maximum input and output size. Bound file reads before parsing.
pub const MAX_SHEET_BYTES: usize = 16 * 1024 * 1024;
const MAX_CELLS: usize = 1_000_000;

fn too_large() -> String {
    tr!("exposure-csv-large")
}

fn formula(text: &str) -> bool {
    text.trim_start().starts_with(['=', '+', '-', '@'])
}

fn guarded(text: &str) -> bool {
    text == "x" || text.starts_with(['\'', '\t', '\n', '\r']) || formula(text)
}

fn label(text: &str) -> Result<String, String> {
    if text.trim().is_empty() || text.contains('\0') {
        return Err(tr!("exposure-csv-unnamed"));
    }
    // Quoting a CSV field alone does not prevent spreadsheet formulas.
    // Use the same text escape as Sue's script tables.
    Ok(if guarded(text) {
        format!("'{text}")
    } else {
        text.to_owned()
    })
}

fn literal(text: &str) -> Result<&str, String> {
    if formula(text) {
        return Err(tr!("exposure-csv-formula"));
    }
    Ok(text
        .strip_prefix('\'')
        .filter(|raw| guarded(raw))
        .unwrap_or(text))
}

// None records an ambiguous name. Never silently choose the first layer.
fn register<K: Ord, T>(index: &mut BTreeMap<K, Option<T>>, key: K, value: T) {
    index
        .entry(key)
        .and_modify(|slot| *slot = None)
        .or_insert(Some(value));
}

struct Names<'a> {
    folders: BTreeMap<String, Option<usize>>,
    cels: BTreeMap<Option<EntityId>, BTreeMap<&'a str, Option<EntityId>>>,
}

impl<'a> Names<'a> {
    fn new(arena: &'a Arena, picture: EntityId, sequence: &Sequence) -> Self {
        let mut names = Self {
            folders: BTreeMap::new(),
            cels: BTreeMap::new(),
        };
        for index in folders(sequence) {
            let track = &sequence.tracks[index];
            register(&mut names.folders, track_name(arena, track), index);
            names.cels.entry(track_folder(track)).or_default();
        }
        // Index direct children once, including folder cels, just as
        // anim::cels does. Unlinked tracks may refer to any picture layer.
        for info in crate::doc::layers(arena, picture) {
            let Ok(entity) = arena.get_by_id(info.id) else {
                continue;
            };
            if let Some(all) = names.cels.get_mut(&None) {
                register(all, entity.name(), info.id);
            }
            if let Some(parent) = crate::doc::folder_of(arena, info.id)
                && let Some(pool) = names.cels.get_mut(&Some(parent))
            {
                register(pool, entity.name(), info.id);
            }
        }
        names
    }

    fn folder(&self, name: &str) -> Result<usize, String> {
        match self.folders.get(name) {
            Some(Some(index)) => Ok(*index),
            Some(None) => Err(tr!("exposure-csv-ambiguous-folder", folder = name)),
            None => Err(tr!("exposure-csv-missing-folder", folder = name)),
        }
    }

    fn cel(&self, track: &Track, folder: &str, frame: u32, name: &str) -> Result<EntityId, String> {
        match self
            .cels
            .get(&track_folder(track))
            .and_then(|pool| pool.get(name))
        {
            Some(Some(id)) => Ok(*id),
            Some(None) => Err(tr!(
                "exposure-csv-ambiguous-cel",
                folder = folder,
                cel = name,
                frame = frame
            )),
            None => Err(tr!(
                "exposure-csv-missing-cel",
                folder = folder,
                cel = name,
                frame = frame
            )),
        }
    }
}

fn write_row(out: &mut Vec<u8>, row: Vec<String>) -> Result<(), String> {
    // Preserve the LF record terminator used in earlier Sue files and
    // timing scripts. Quoted names can contain CRLF of their own.
    let mut bytes = DelimitedFormat::csv().write_rows(&[row]);
    if bytes.ends_with(b"\r\n") {
        bytes.truncate(bytes.len() - 2);
        bytes.push(b'\n');
    }
    if out.len().saturating_add(bytes.len()) > MAX_SHEET_BYTES {
        return Err(too_large());
    }
    out.extend_from_slice(&bytes);
    Ok(())
}

/// The current timeline as an editable UTF-8 CSV. Include every frame
/// where practical. On long projects, omit rows consisting only of holds
/// except for the final row identifying the duration.
///
/// # Errors
/// Missing timeline, ambiguous names, invalid assignments or size limit.
pub fn sheet_csv(arena: &Arena, picture: EntityId) -> Result<Vec<u8>, String> {
    let sequence = timeline(arena, picture)
        .ok_or_else(|| tr!("make-timeline-first-animation-timeline-new"))?;
    let length = length(arena, picture);
    let names = Names::new(arena, picture, sequence);
    let mut columns = Vec::new();
    let mut header = vec!["Frame".to_owned()];
    for index in folders(sequence) {
        let track = &sequence.tracks[index];
        let name = track_name(arena, track);
        names.folder(&name)?;
        header.push(label(&name)?);
        columns.push((name, track, 0_usize));
    }
    if columns.is_empty() {
        return Err(tr!("exposure-csv-no-folders"));
    }
    let width = header.len();
    let mut out = Vec::new();
    write_row(&mut out, header)?;
    let sparse = (length as usize + 1).saturating_mul(width) > MAX_CELLS;
    let mut frames = BTreeSet::from([length - 1]);
    if sparse {
        for (_, track, _) in &columns {
            for clip in track.clips() {
                frames.insert(key_frame(clip, sequence.rate));
            }
        }
        if (frames.len() + 1).saturating_mul(width) > MAX_CELLS {
            return Err(too_large());
        }
    }
    for frame in (0..length).filter(|frame| !sparse || frames.contains(frame)) {
        let mut row = Vec::with_capacity(width);
        row.push((frame + 1).to_string());
        for (folder, track, cursor) in &mut columns {
            let value = match track.clips().get(*cursor) {
                Some(clip) if key_frame(clip, sequence.rate) == frame => {
                    *cursor += 1;
                    if let Some(id) = key_cel(clip) {
                        let entity = arena
                            .get_by_id(id)
                            .map_err(|_| tr!("exposure-csv-invalid-key"))?;
                        let name = entity.name();
                        if names.cel(track, folder, frame + 1, name)? != id {
                            return Err(tr!("exposure-csv-invalid-key"));
                        }
                        label(name)?
                    } else {
                        "x".to_owned()
                    }
                }
                _ => String::new(),
            };
            row.push(value);
        }
        write_row(&mut out, row)?;
    }
    if columns
        .iter()
        .any(|(_, track, cursor)| *cursor != track.clips().len())
    {
        return Err(tr!("exposure-csv-invalid-key"));
    }
    Ok(out)
}

/// Use the original clip for an unchanged key, so an unrelated
/// spreadsheet edit leaves clip IDs, notes and planned drawings intact.
fn replace(
    track: &mut Track,
    rate: Rate,
    length: u32,
    picture: EntityId,
    entries: Vec<(u32, Option<EntityId>)>,
) {
    let old = std::mem::take(track.clips_mut());
    let mut clips = old.into_iter().peekable();
    for (frame, cel) in entries {
        while clips
            .next_if(|clip| key_frame(clip, rate) < frame)
            .is_some()
        {}
        let clip = clips
            .next_if(|clip| key_frame(clip, rate) == frame && key_cel(clip) == cel)
            .unwrap_or_else(|| {
                let at = Time::from_frames(i64::from(frame), rate);
                let mut clip = Clip::new(cel.unwrap_or(picture), at, Time::from_frames(1, rate));
                if cel.is_none() {
                    clip.properties.set(BLANK, true);
                }
                clip
            });
        track.clips_mut().push(clip);
    }
    update_holds(track, rate, length);
}

/// Prepare a single reversible edit for an entire CSV. Each named
/// folder takes its keys from the sheet. Omitted folders are unchanged.
/// A validated sheet that already matches the picture needs no undo step.
///
/// # Errors
/// Invalid records, ambiguous or missing names, locked rows or size limits.
/// No part of the sheet is committed here.
pub fn from_sheet_csv(
    arena: &Arena,
    picture: EntityId,
    bytes: &[u8],
) -> Result<Option<Edit>, String> {
    if bytes.len() > MAX_SHEET_BYTES {
        return Err(too_large());
    }
    if bytes.contains(&0) || std::str::from_utf8(bytes).is_err() {
        return Err(tr!("exposure-csv-encoding"));
    }
    let sequence = timeline(arena, picture)
        .ok_or_else(|| tr!("make-timeline-first-animation-timeline-new"))?;
    let mut rows = DelimitedFormat::csv()
        .read_rows_checked(bytes, MAX_CELLS)
        .map_err(|_| tr!("exposure-csv-malformed"))?
        .into_iter()
        .filter(|row| row.len() != 1 || !row[0].trim().is_empty());
    let header = rows.next().ok_or_else(|| tr!("exposure-csv-header"))?;
    if header.len() < 2 || !header[0].trim().eq_ignore_ascii_case("Frame") {
        return Err(tr!("exposure-csv-header"));
    }
    let names = Names::new(arena, picture, sequence);
    let mut selected = BTreeSet::new();
    let mut columns = Vec::new();
    for name in &header[1..] {
        let name = literal(name)?;
        if name.trim().is_empty() {
            return Err(tr!("exposure-csv-header"));
        }
        let index = names.folder(name)?;
        if !selected.insert(index) {
            return Err(tr!("exposure-csv-duplicate-folder", folder = name));
        }
        if !editable(arena, &sequence.tracks[index]) {
            return Err(tr!("exposure-csv-locked", folder = name));
        }
        columns.push((index, name, Vec::new()));
    }
    let mut ordered = BTreeMap::new();
    for (offset, row) in rows.enumerate() {
        if row.len() != header.len() {
            return Err(tr!(
                "exposure-csv-width",
                row = offset + 2,
                columns = header.len()
            ));
        }
        let number = row[0].trim();
        let frame = number
            .parse::<u32>()
            .ok()
            .filter(|n| (1..=100_000).contains(n) && number.bytes().all(|b| b.is_ascii_digit()))
            .ok_or_else(|| tr!("exposure-csv-frame", row = offset + 2))?;
        if ordered.insert(frame, row).is_some() {
            return Err(tr!("exposure-csv-duplicate-frame", frame = frame));
        }
    }
    let old_length = length(arena, picture);
    let last = ordered
        .last_key_value()
        .ok_or_else(|| tr!("exposure-csv-empty"))?
        .0;
    let new_length = old_length.max(*last);
    for (frame, row) in ordered {
        for ((index, folder, entries), value) in columns.iter_mut().zip(&row[1..]) {
            let cel = match value.as_str() {
                "" => continue,
                "x" => None,
                name => Some(names.cel(&sequence.tracks[*index], folder, frame, literal(name)?)?),
            };
            entries.push((frame - 1, cel));
        }
    }

    let mut next = sequence.clone();
    for (index, _, entries) in columns {
        if old_length == new_length
            && sequence.tracks[index]
                .clips()
                .iter()
                .map(|clip| (key_frame(clip, sequence.rate), key_cel(clip)))
                .eq(entries.iter().copied())
        {
            continue;
        }
        replace(
            &mut next.tracks[index],
            sequence.rate,
            new_length,
            picture,
            entries,
        );
    }
    let title = tr!("exposure-sheet");
    let mut edit = Edit::new(&title);
    if let Some(change) = SequenceEdit::between(picture, &title, sequence, &next) {
        edit = edit.then(change);
    } else if new_length == old_length {
        return Ok(None);
    }
    if new_length != old_length {
        edit = edit.then(SetProperty::new(picture, LENGTH, i64::from(new_length)));
    }
    Ok(Some(edit))
}

/// The timing formats in File > Import and Export animation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SheetFormat {
    /// Sue's round-trip spreadsheet format.
    Csv,
    /// Digital exposure sheet for animation production.
    Xdts,
}

impl SheetFormat {
    /// Read and write according to the actual suffix chosen in the
    /// platform picker. Mobile pickers sometimes rename a download.
    ///
    /// # Errors
    /// The extension is not a timing format.
    pub fn of(path: &std::path::Path) -> Result<Self, String> {
        match path.extension().and_then(|s| s.to_str()) {
            Some(ext) if ext.eq_ignore_ascii_case("xdts") => Ok(Self::Xdts),
            Some(ext) if ext.eq_ignore_ascii_case("csv") => Ok(Self::Csv),
            _ => Err(tr!("sheet-extension")),
        }
    }

    /// Maximum accepted bytes before parsing a timing sheet.
    #[must_use]
    pub const fn limit(self) -> usize {
        match self {
            Self::Csv => MAX_SHEET_BYTES,
            Self::Xdts => xdts::MAX_BYTES,
        }
    }

    /// The file bytes and count of drawing marks the target cannot carry.
    ///
    /// # Errors
    /// The sheet cannot be represented or a drawing cannot be resolved.
    pub fn encode(self, arena: &Arena, picture: EntityId) -> Result<(Vec<u8>, usize), String> {
        match self {
            Self::Csv => sheet_csv(arena, picture).map(|v| (v, 0)),
            Self::Xdts => xdts::export_with_report(arena, picture),
        }
    }

    /// Validate every reference before preparing one reversible edit.
    ///
    /// # Errors
    /// The sheet is malformed or targets unavailable or protected layers.
    pub fn decode(
        self,
        arena: &Arena,
        picture: EntityId,
        bytes: &[u8],
    ) -> Result<Option<Edit>, String> {
        match self {
            Self::Csv => from_sheet_csv(arena, picture, bytes),
            Self::Xdts => xdts::import(arena, picture, bytes),
        }
    }
}
