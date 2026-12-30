//! Review notes: what a director or a friend marks on a page or a frame,
//! and the artist fixes and ticks off.
//!
//! A note is an ordinary comment ([`sue_model::comments`]) that the
//! picture names with an ordered [`NOTE`] relation, so it is never one of
//! the picture's layers: no export, no `.clip` or PSD file and no flat
//! picture can hold it. Its drawing is a *sheet*, a raster the note names
//! with [`SHEET`]; only the canvas shows it (`FrameView::review`).
//!
//! In an animation a note is tied to the drawing it is about: the cel,
//! which exposure of that cel, and how far into it. Retimed, the note
//! moves along ([`frame_of`]). Where no cel shows, or the cel is gone, it
//! keeps its frame.
//!
//! [`copy`] makes the small file that is sent for review (flat pictures
//! and the notes) and [`merge`] brings the notes of a returned one in.
//! Merging trusts no clock: every note remembers what its words and its
//! drawing were before, so it is known which side is the newer one, and
//! two that parted are both kept.

use sha2::{Digest, Sha256};
use sue_core::txn::{Batch, DespawnEntity, ReplaceComponent, SetProperty, SpawnEntity};
use sue_core::{Arena, Entity, EntityId, PixelFormat, RasterTile2D, Relation, StringBuffer, Value};
use sue_model::{comments, picture};

use crate::anim;

mod canvas;
mod copy;
mod merge;

pub(crate) use canvas::{Canvas, follow_canvas};
pub use copy::{Limits, PICTURES, copied_pictures, copy};
pub use merge::{Merged, merge};

/// The relation from a picture to each of its notes, in order.
pub const NOTE: &str = "sue.review.note";
/// The relation from a note to its drawing. Also the drawing's class.
pub const SHEET: &str = "sue.review.sheet";
/// The frame a note was made on, the first being 0 (`Int`).
pub const FRAME: &str = "review.frame";
/// The cel a note is about (`Entity`).
pub const CEL: &str = "review.cel";
/// Which exposure of that cel, the first being 0 (`Int`).
pub const TAKE: &str = "review.take";
/// How many frames into that exposure (`Int`).
pub const OFFSET: &str = "review.offset";
/// The size of the canvas a sheet was drawn on, as `width height`
/// (`Text`).
pub const SIZE: &str = "review.size";
/// Set on a picture of a copy made for review (`Bool`).
pub const COPY: &str = "review.copy";

/// The stamps of what a note's words were before (`Text`).
const TEXT_WAS: &str = "review.text_was";
/// The stamps of what a note's drawing was before (`Text`).
const SHEET_WAS: &str = "review.sheet_was";
/// How often Done was turned on or off (`Int`).
const DONE_TURNS: &str = "review.done_turns";
/// The notes taken away from a picture, by id (`Text`).
const REMOVED: &str = "review.removed";
/// The exposures of the picture a copy was made of (`Text`).
const EXPOSURES: &str = "review.exposures";
/// How many former states a note remembers.
const REMEMBERED: usize = 64;

type Edit = Batch<Arena>;

/// One note, read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Note {
    /// Its entity.
    pub id: EntityId,
    /// The picture it is on.
    pub picture: EntityId,
    /// The frame it is on now, in an animation.
    pub frame: Option<u32>,
    /// Who wrote it.
    pub author: String,
    /// What it says.
    pub text: String,
    /// It was fixed.
    pub done: bool,
    /// Its answers, in order.
    pub replies: Vec<comments::Note>,
    /// Its drawing.
    pub sheet: Option<EntityId>,
}

/// The notes of `picture`, by their frame, then as they were made.
#[must_use]
pub fn notes(arena: &Arena, picture: EntityId) -> Vec<Note> {
    let ids = arena.relations().targets(picture, NOTE);
    if ids.is_empty() {
        return Vec::new();
    }
    let shown = exposures(arena, picture);
    let mut notes: Vec<Note> = ids
        .into_iter()
        .filter_map(|id| {
            let thread = comments::thread(arena, id)?;
            Some(Note {
                id,
                picture,
                frame: anim::timeline(arena, picture)
                    .is_some()
                    .then(|| frame_in(arena, picture, id, &shown)),
                author: thread.first.author,
                text: thread.first.text,
                done: thread.resolved,
                replies: thread.replies,
                sheet: sheet_of(arena, id),
            })
        })
        .collect();
    notes.sort_by_key(|note| note.frame);
    notes
}

/// The picture note `id` is on.
#[must_use]
pub fn picture_of(arena: &Arena, id: EntityId) -> Option<EntityId> {
    arena.relations().sources(id, NOTE).first().copied()
}

/// The drawing of note `id`.
#[must_use]
pub fn sheet_of(arena: &Arena, id: EntityId) -> Option<EntityId> {
    arena
        .relations()
        .targets(id, SHEET)
        .into_iter()
        .find(|sheet| arena.get_by_id(*sheet).is_ok_and(is_sheet))
}

/// `true` for the drawing of a note.
#[must_use]
pub fn is_sheet(entity: &Entity) -> bool {
    entity.class() == SHEET
}

/// `true` when `picture` came in a copy made for review.
#[must_use]
pub fn is_copy(arena: &Arena, picture: EntityId) -> bool {
    arena
        .get_by_id(picture)
        .ok()
        .and_then(|entity| entity.property(COPY))
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

/// What a change of the notes of `picture` changes: each note, answer and
/// drawing with its revision, so whoever shows them knows when to look
/// again.
pub fn revisions(arena: &Arena, picture: EntityId, seen: &mut Vec<(EntityId, u64)>) {
    let mut see = |id| {
        if let Ok(entity) = arena.get_by_id(id) {
            seen.push((id, entity.revision()));
        }
    };
    for note in arena.relations().targets(picture, NOTE) {
        see(note);
        for reply in arena.relations().targets(note, comments::REPLY) {
            see(reply);
        }
        if let Some(sheet) = sheet_of(arena, note) {
            see(sheet);
        }
    }
}

// ----- Where a note is ------------------------------------------------------

/// A run of frames that shows one exposure of a cel, or a piece of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Exposure {
    /// Its first frame.
    start: u32,
    /// The frame after its last.
    end: u32,
    /// The cel.
    cel: EntityId,
    /// Which exposure of the cel it is, the first being 0.
    take: u32,
    /// How far into the exposure `start` is.
    offset: u32,
}

/// What `picture` shows when: read from its timeline, or in a copy made
/// for review from what the project it was made of showed.
fn exposures(arena: &Arena, picture: EntityId) -> Vec<Exposure> {
    let Ok(entity) = arena.get_by_id(picture) else {
        return Vec::new();
    };
    if let Some(text) = entity.property(EXPOSURES).and_then(Value::as_str) {
        return read_exposures(text);
    }
    let Some(sequence) = anim::timeline(arena, picture) else {
        return Vec::new();
    };
    let length = anim::length(arena, picture);
    let mut found = Vec::new();
    for track in anim::folders(sequence) {
        let keys = anim::keys(&sequence.tracks[track], sequence.rate);
        let first = found.len();
        for (index, (start, cel)) in keys.iter().enumerate() {
            let end = keys
                .get(index + 1)
                .map_or(length, |next| next.0.min(length));
            let Some(cel) = cel.filter(|_| *start < end) else {
                continue;
            };
            let take = found[first..]
                .iter()
                .filter(|known: &&Exposure| known.cel == cel)
                .count() as u32;
            found.push(Exposure {
                start: *start,
                end,
                cel,
                take,
                offset: 0,
            });
        }
    }
    found
}

fn read_exposures(text: &str) -> Vec<Exposure> {
    text.lines()
        .filter_map(|line| {
            let mut words = line.split(' ');
            let mut number = || words.next()?.parse::<u32>().ok();
            let (start, end, take, offset) = (number()?, number()?, number()?, number()?);
            Some(Exposure {
                start,
                end,
                cel: line.rsplit(' ').next()?.parse().ok()?,
                take,
                offset,
            })
        })
        .collect()
}

/// The exposure a note made at `frame` is about: the one of `layer` when
/// it is shown there (or of the folder cel it is in), else the one with
/// the shortest hold.
fn about(
    arena: &Arena,
    shown: &[Exposure],
    frame: u32,
    layer: Option<EntityId>,
) -> Option<Exposure> {
    let here = || {
        shown
            .iter()
            .filter(|exposure| (exposure.start..exposure.end).contains(&frame))
    };
    if let Some(layer) = layer {
        let mut around = vec![layer];
        around.extend(crate::doc::folders_around(arena, layer));
        if let Some(own) = here().find(|exposure| around.contains(&exposure.cel)) {
            return Some(*own);
        }
    }
    here()
        .min_by_key(|exposure| exposure.end - exposure.start)
        .copied()
}

/// The frame note `id` of `picture` is on now.
#[must_use]
pub fn frame_of(arena: &Arena, picture: EntityId, id: EntityId) -> u32 {
    frame_in(arena, picture, id, &exposures(arena, picture))
}

fn frame_in(arena: &Arena, picture: EntityId, id: EntityId, shown: &[Exposure]) -> u32 {
    let Ok(entity) = arena.get_by_id(id) else {
        return 0;
    };
    let number = |key: &str| {
        entity
            .property(key)
            .and_then(Value::as_i64)
            .and_then(|value| u32::try_from(value).ok())
            .unwrap_or(0)
    };
    let last = anim::length(arena, picture).saturating_sub(1);
    let kept = number(FRAME).min(last);
    let Some(cel) = entity.property(CEL).and_then(Value::as_entity) else {
        return kept;
    };
    let (take, offset) = (number(TAKE), number(OFFSET));
    // An exposure taken out of the timeline leaves the note on the one
    // closest to it. The pieces of one exposure (in a copy) are told
    // apart by how far into it they are.
    shown
        .iter()
        .filter(|exposure| exposure.cel == cel)
        .min_by_key(|exposure| {
            let end = exposure.offset + (exposure.end - exposure.start) - 1;
            let away = exposure.offset.saturating_sub(offset) + offset.saturating_sub(end);
            (exposure.take.abs_diff(take), away)
        })
        .map_or(kept, |exposure| {
            let into = offset.saturating_sub(exposure.offset);
            (exposure.start + into).min(exposure.end - 1)
        })
}

/// `true` when note `id` is about what `picture` shows at `frame`: its cel
/// is held there, or it is that very frame. Always so for a still picture.
#[must_use]
pub fn shows_at(arena: &Arena, picture: EntityId, id: EntityId, frame: u32) -> bool {
    if anim::timeline(arena, picture).is_none() {
        return true;
    }
    let shown = exposures(arena, picture);
    let at = frame_in(arena, picture, id, &shown);
    if at == frame {
        return true;
    }
    let cel = arena
        .get_by_id(id)
        .ok()
        .and_then(|entity| entity.property(CEL))
        .and_then(Value::as_entity);
    shown.iter().any(|exposure| {
        Some(exposure.cel) == cel
            && (exposure.start..exposure.end).contains(&at)
            && (exposure.start..exposure.end).contains(&frame)
    })
}

// ----- Writing notes --------------------------------------------------------

/// Who writes, and when (`YYYY-MM-DD`).
#[derive(Clone, Copy, Debug)]
pub struct By<'a> {
    /// The person's name.
    pub author: &'a str,
    /// The day.
    pub date: &'a str,
}

/// The edit that puts a new note on `picture`, at `frame` in an
/// animation, about the cel `layer` is or is in when that shows there.
/// Returns the note too.
#[must_use]
pub fn add(
    arena: &Arena,
    picture: EntityId,
    frame: u32,
    layer: Option<EntityId>,
    by: By<'_>,
    text: &str,
) -> (Edit, EntityId) {
    let mut note = comments::comment(by.author, by.date, text);
    note.set_name(tr!("review-note"));
    if anim::timeline(arena, picture).is_some() {
        let mut set = |key: &str, value: Value| {
            note.properties_mut().set(key, value);
        };
        set(FRAME, Value::Int(i64::from(frame)));
        if let Some(exposure) = about(arena, &exposures(arena, picture), frame, layer) {
            let offset = exposure.offset + (frame - exposure.start);
            set(CEL, Value::Entity(exposure.cel));
            set(TAKE, Value::Int(i64::from(exposure.take)));
            set(OFFSET, Value::Int(i64::from(offset)));
        }
    }
    let id = note.id();
    let order = arena.relations().next_order(picture, NOTE);
    let edit = Edit::new(tr!("review-note")).then(
        SpawnEntity::new(note).with_relation(Relation::new(picture, NOTE, id).ordered(order)),
    );
    (edit, id)
}

/// The edit that makes note `id` say `text`; `None` when it does already.
#[must_use]
pub fn set_text(arena: &Arena, id: EntityId, text: &str) -> Option<Edit> {
    let before = comments::note(arena, id)?.text;
    (before != text).then(|| {
        Edit::new(tr!("review-edit-note"))
            .then(SetProperty::new(
                id,
                TEXT_WAS,
                Value::Text(remember(arena, id, TEXT_WAS, &stamp(before.as_bytes()))),
            ))
            .then(ReplaceComponent::new(
                id,
                StringBuffer::from(text.to_owned()),
                tr!("review-edit-note"),
            ))
    })
}

/// The edit that ticks note `id` off, or takes the tick away.
#[must_use]
pub fn set_done(arena: &Arena, id: EntityId, done: bool) -> Edit {
    let turns = turns(arena, id);
    Edit::new(if done {
        tr!("review-done")
    } else {
        tr!("review-not-done")
    })
    .then(SetProperty::new(id, comments::RESOLVED, done))
    .then(SetProperty::new(id, DONE_TURNS, turns + 1))
}

/// The edit that answers note `id`.
#[must_use]
pub fn reply(arena: &Arena, id: EntityId, by: By<'_>, text: &str) -> Edit {
    let mut answer = comments::comment(by.author, by.date, text);
    answer.set_name(tr!("review-reply"));
    let reply = answer.id();
    let order = arena.relations().next_order(id, comments::REPLY);
    Edit::new(tr!("review-reply")).then(
        SpawnEntity::new(answer)
            .with_relation(Relation::new(id, comments::REPLY, reply).ordered(order)),
    )
}

/// The edit that takes note `id`, its answers and its drawing away. The
/// picture remembers that it did, so the note does not come back with a
/// file sent for review before.
#[must_use]
pub fn remove(arena: &Arena, picture: EntityId, id: EntityId) -> Edit {
    let mut gone = removed(arena, picture);
    gone.push(id);
    despawn(arena, id, Edit::new(tr!("review-delete-note"))).then(SetProperty::new(
        picture,
        REMOVED,
        Value::Text(joined(&gone)),
    ))
}

/// `edit` followed by taking away everything of `picture`'s notes, for
/// when the picture itself is taken away.
#[must_use]
pub fn with_notes_gone(arena: &Arena, picture: EntityId, edit: Edit) -> Edit {
    arena
        .relations()
        .targets(picture, NOTE)
        .into_iter()
        .fold(edit, |edit, note| despawn(arena, note, edit))
}

fn despawn(arena: &Arena, id: EntityId, mut edit: Edit) -> Edit {
    for reply in arena.relations().targets(id, comments::REPLY) {
        edit = edit.then(DespawnEntity::new(reply));
    }
    if let Some(sheet) = sheet_of(arena, id) {
        edit = edit.then(DespawnEntity::new(sheet));
    }
    edit.then(DespawnEntity::new(id))
}

// ----- The drawing of a note ------------------------------------------------

/// How a sheet lies on a canvas of `size`: how many of its pixels one
/// canvas pixel covers, across and down. `[1.0, 1.0]` on the canvas it was
/// drawn on.
#[must_use]
pub fn scale_on(sheet: &Entity, size: [u32; 2]) -> [f32; 2] {
    let drawn = drawn_on(sheet).unwrap_or(size);
    [0, 1].map(|axis| drawn[axis] as f32 / size[axis].max(1) as f32)
}

fn drawn_on(sheet: &Entity) -> Option<[u32; 2]> {
    let (width, height) = sheet.property(SIZE)?.as_str()?.split_once(' ')?;
    Some([width.parse().ok()?, height.parse().ok()?])
}

/// The edit that readies the drawing of note `id` for the pen: a sheet as
/// large as the picture, with what was drawn before on it. Returns the
/// sheet too.
///
/// # Errors
/// If the picture has no size or there is no memory for the sheet.
pub fn open_sheet(
    arena: &Arena,
    picture: EntityId,
    id: EntityId,
) -> Result<(Edit, EntityId), String> {
    let size = arena
        .get_by_id(picture)
        .ok()
        .and_then(picture::size)
        .ok_or_else(|| tr!("the-picture-has-no-size"))?;
    let edit = Edit::new(tr!("review-draw"));
    let drawn_size = Value::Text(format!("{} {}", size[0], size[1]));
    let Some(sheet) = sheet_of(arena, id) else {
        let blank = RasterTile2D::blank(size[0], size[1], PixelFormat::Rgba8)
            .map_err(|error| error.to_string())?;
        let entity = Entity::new(tr!("review-draw"), blank)
            .with_class(SHEET)
            .with_property(SIZE, drawn_size);
        let sheet = entity.id();
        let spawn = SpawnEntity::new(entity).with_relation(Relation::new(id, SHEET, sheet));
        return Ok((edit.then(spawn), sheet));
    };
    let before = remember(arena, id, SHEET_WAS, &sheet_stamp(arena, id));
    let whole = spread(arena, sheet, size).ok_or_else(|| tr!("the-picture-has-no-size"))?;
    Ok((
        edit.then(SetProperty::new(id, SHEET_WAS, Value::Text(before)))
            .then(ReplaceComponent::new(sheet, whole, tr!("review-draw")))
            .then(SetProperty::remove(sheet, picture::X))
            .then(SetProperty::remove(sheet, picture::Y))
            .then(SetProperty::new(sheet, SIZE, drawn_size)),
        sheet,
    ))
}

/// The edit that puts the pen down again: the sheet of note `id` keeps
/// only the part that was drawn on, and one with nothing on it goes.
/// `None` when there is nothing to do.
#[must_use]
pub fn close_sheet(arena: &Arena, id: EntityId) -> Option<Edit> {
    let sheet = sheet_of(arena, id)?;
    let edit = Edit::new(tr!("review-draw"));
    let raster = crate::doc::raster(arena, sheet)?;
    let Some((cut, [x, y])) = cut(raster) else {
        return Some(edit.then(DespawnEntity::new(sheet)));
    };
    if [cut.width(), cut.height()] == [raster.width(), raster.height()] {
        return None;
    }
    let [left, top] = picture::LayerStyle::of(arena.get_by_id(sheet).ok()?).offset;
    Some(
        edit.then(ReplaceComponent::new(sheet, cut, tr!("review-draw")))
            .then(SetProperty::new(sheet, picture::X, left + x))
            .then(SetProperty::new(sheet, picture::Y, top + y)),
    )
}

/// The drawn part of `raster` and where on it that lies; `None` when
/// nothing is drawn.
fn cut(raster: &RasterTile2D) -> Option<(RasterTile2D, [i64; 2])> {
    let [x0, y0, x1, y1] = ink(raster)?;
    let bytes = raster.bytes()?;
    let stride = raster.width() as usize * 4;
    let (width, height) = (x1 - x0, y1 - y0);
    let mut cut = Vec::with_capacity(width as usize * height as usize * 4);
    for y in y0..y1 {
        let at = y as usize * stride + x0 as usize * 4;
        cut.extend_from_slice(&bytes[at..at + width as usize * 4]);
    }
    let cut = RasterTile2D::from_bytes(width, height, PixelFormat::Rgba8, cut).ok()?;
    Some((cut, [i64::from(x0), i64::from(y0)]))
}

/// The part of `raster` something is drawn on.
fn ink(raster: &RasterTile2D) -> Option<[u32; 4]> {
    let bytes = raster.bytes()?;
    let stride = (raster.width() as usize * 4).max(1);
    let mut found: Option<[u32; 4]> = None;
    for (y, row) in bytes.chunks_exact(stride).enumerate() {
        let row = row.as_chunks::<4>().0;
        let Some(left) = row.iter().position(|pixel| pixel[3] > 0) else {
            continue;
        };
        let right = row.iter().rposition(|pixel| pixel[3] > 0).unwrap_or(left);
        let (left, right, y) = (left as u32, right as u32 + 1, y as u32);
        found = Some(found.map_or([left, y, right, y + 1], |[a, b, c, _]| {
            [a.min(left), b, c.max(right), y + 1]
        }));
    }
    found
}

/// The drawing on `sheet` laid out on a whole canvas of `size`.
fn spread(arena: &Arena, sheet: EntityId, size: [u32; 2]) -> Option<RasterTile2D> {
    let entity = arena.get_by_id(sheet).ok()?;
    let raster = crate::doc::raster(arena, sheet)?;
    let offset = picture::LayerStyle::of(entity).offset;
    let scale = scale_on(entity, size);
    let from = [raster.width(), raster.height()];
    let to = [0, 1].map(|axis| ((from[axis] as f32 / scale[axis]).round() as u32).max(1));
    let at = [0, 1].map(|axis| (offset[axis] as f32 / scale[axis]).round() as i64);
    let resized;
    let pixels = if to == from {
        raster.bytes()?
    } else {
        resized = crate::doc::resize_rgba(raster.bytes()?, from, to);
        &resized
    };
    let mut whole = RasterTile2D::blank(size[0], size[1], PixelFormat::Rgba8).ok()?;
    let out = whole.bytes_mut()?;
    for y in 0..to[1] {
        let row = i64::from(y) + at[1];
        let from_x = (-at[0]).clamp(0, i64::from(to[0]));
        let to_x = (i64::from(size[0]) - at[0]).clamp(from_x, i64::from(to[0]));
        if row < 0 || row >= i64::from(size[1]) || from_x == to_x {
            continue;
        }
        let source = (y as usize * to[0] as usize + from_x as usize) * 4;
        let target = (row as usize * size[0] as usize + (from_x + at[0]) as usize) * 4;
        let bytes = (to_x - from_x) as usize * 4;
        out[target..target + bytes].copy_from_slice(&pixels[source..source + bytes]);
    }
    Some(whole)
}

// ----- What a note was before -----------------------------------------------

/// A short stamp of `bytes`.
fn stamp(bytes: &[u8]) -> String {
    Sha256::digest(bytes)[..8]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// The stamp of a note's drawing: of its pixels and where they lie. A
/// note without one has the stamp every drawing starts from.
fn sheet_stamp(arena: &Arena, id: EntityId) -> String {
    let blank = || stamp(b"");
    let Some(sheet) = sheet_of(arena, id) else {
        return blank();
    };
    let (Ok(entity), Some(raster)) = (arena.get_by_id(sheet), crate::doc::raster(arena, sheet))
    else {
        return blank();
    };
    let (Some(bytes), Some([x0, y0, x1, y1])) = (raster.bytes(), ink(raster)) else {
        return blank();
    };
    // By the drawn part alone, so a sheet cut to it is the same drawing.
    let offset = picture::LayerStyle::of(entity).offset;
    let mut digest = Sha256::new();
    digest.update(format!(
        "{} {} {} {} {:?}",
        offset[0] + i64::from(x0),
        offset[1] + i64::from(y0),
        x1 - x0,
        y1 - y0,
        drawn_on(entity)
    ));
    let stride = raster.width() as usize * 4;
    for y in y0..y1 {
        let row = y as usize * stride;
        digest.update(&bytes[row + x0 as usize * 4..row + x1 as usize * 4]);
    }
    digest.finalize()[..8]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn text_of(arena: &Arena, id: EntityId, key: &str) -> String {
    arena
        .get_by_id(id)
        .ok()
        .and_then(|entity| entity.property(key))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned()
}

fn turns(arena: &Arena, id: EntityId) -> i64 {
    arena
        .get_by_id(id)
        .ok()
        .and_then(|entity| entity.property(DONE_TURNS))
        .and_then(Value::as_i64)
        .unwrap_or(0)
}

/// What `id` remembers under `key`, with `stamps` (one or more, by
/// spaces) added at the end.
fn remember(arena: &Arena, id: EntityId, key: &str, stamps: &str) -> String {
    let known = text_of(arena, id, key);
    let mut all: Vec<&str> = known.split_whitespace().collect();
    for stamp in stamps.split_whitespace() {
        all.retain(|old| *old != stamp);
        all.push(stamp);
    }
    all[all.len().saturating_sub(REMEMBERED)..].join(" ")
}

/// The notes taken away from `picture`.
fn removed(arena: &Arena, picture: EntityId) -> Vec<EntityId> {
    text_of(arena, picture, REMOVED)
        .split_whitespace()
        .filter_map(|id| id.parse().ok())
        .collect()
}

fn joined(ids: &[EntityId]) -> String {
    let ids: Vec<String> = ids.iter().map(ToString::to_string).collect();
    ids.join(" ")
}

#[cfg(test)]
mod tests;
