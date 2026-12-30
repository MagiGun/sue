//! The copy sent for review: every page or frame as one flat picture,
//! made smaller, with the notes. No layers, no sound, nothing else of the
//! project.

use sue_core::txn::{SetProperty, SpawnEntity};
use sue_core::{
    Arena, CHILD, Entity, EntityId, OrderKey, PixelFormat, Properties, RasterTile2D, Relation,
    ReversibleTransaction, SueFile, Value,
};
use sue_model::{class, comments, picture};

use super::{COPY, EXPOSURES, Exposure, FRAME, NOTE, REMOVED, SHEET, about, exposures, frame_in};
use crate::composite::{FrameView, RenderOptions, flatten};
use crate::{anim, story};

/// The pictures of a copy made for review, by id, in the file's own
/// properties (`Text`): what tells such a file from a project.
pub const PICTURES: &str = "review.pictures";

/// How large a copy may be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// The longer side of a page or a still picture, in pixels.
    pub still: u32,
    /// The longer side of an animation's frames, in pixels.
    pub moving: u32,
    /// What all its pictures may take in memory, in bytes.
    pub bytes: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            still: 2400,
            moving: 1280,
            bytes: 384 << 20,
        }
    }
}

/// No picture is made smaller than this on its longer side to stay within
/// [`Limits::bytes`].
const SMALLEST: u32 = 480;

/// The pictures a file's own properties say it was made for review of.
/// Empty for any other file.
#[must_use]
pub fn copied_pictures(meta: &Properties) -> Vec<EntityId> {
    meta.get(PICTURES)
        .and_then(Value::as_str)
        .unwrap_or("")
        .split_whitespace()
        .filter_map(|id| id.parse().ok())
        .collect()
}

/// One page or picture to flatten.
struct Page {
    id: EntityId,
    size: [u32; 2],
    /// What it shows from which frame on; one entry for a still picture.
    views: Vec<(u32, Option<FrameView>)>,
    /// How many frames it has.
    frames: u32,
}

/// A copy of `picture` for review: with all its pages when it is a page
/// of a story. `go` is told how many pictures are made, of how many, and
/// stops the copy with an error.
///
/// # Errors
/// What `go` said, or why a picture cannot be made.
pub fn copy(
    arena: &Arena,
    picture: EntityId,
    limits: Limits,
    go: &mut dyn FnMut(usize, usize) -> Result<(), String>,
) -> Result<SueFile, String> {
    let story = story::story_of(arena, picture);
    let ids = story.map_or_else(|| vec![picture], |story| story::pages(arena, story));
    let pages: Vec<Page> = ids.iter().filter_map(|id| page(arena, *id)).collect();
    let total: usize = pages.iter().map(|page| page.views.len()).sum();
    if total == 0 {
        return Err(tr!("the-picture-has-no-size"));
    }
    let sizes = sizes(&pages, limits).ok_or_else(|| tr!("review-too-long"))?;

    let mut out = Arena::new();
    let mut parent = None;
    if let Some(story) = story {
        let from = arena.get_by_id(story).map_err(|error| error.to_string())?;
        let mut entity = Entity::empty(from.name(), story::STORY).with_id(story);
        *entity.properties_mut() = from.properties().clone();
        out.insert_keep_id(entity)
            .map_err(|error| error.to_string())?;
        parent = Some(story);
    }
    let orders = OrderKey::sequence(None, pages.len());
    let mut made = 0;
    for ((page, size), order) in pages.iter().zip(sizes).zip(orders) {
        put_page(&mut out, arena, page, size, &mut || {
            go(made, total)?;
            made += 1;
            Ok(())
        })?;
        if let Some(story) = parent {
            out.relate(Relation::new(story, CHILD, page.id).ordered(order))
                .map_err(|error| error.to_string())?;
        }
        put_notes(&mut out, arena, page.id)?;
    }
    go(total, total)?;
    let mut file = SueFile::new();
    file.set_arena(&out);
    let mut meta = Properties::new();
    let ids: Vec<EntityId> = pages.iter().map(|page| page.id).collect();
    meta.set(PICTURES, Value::Text(super::joined(&ids)));
    file.set_meta(&meta);
    Ok(file)
}

fn page(arena: &Arena, id: EntityId) -> Option<Page> {
    let size = picture::size(arena.get_by_id(id).ok()?)?;
    if anim::timeline(arena, id).is_none() {
        return Some(Page {
            id,
            size,
            views: vec![(0, None)],
            frames: 1,
        });
    }
    let frames = anim::length(arena, id);
    let mut views: Vec<(u32, Option<FrameView>)> = Vec::new();
    for frame in 0..frames {
        let view = anim::frame_view(arena, id, frame, None, None);
        if views.last().is_none_or(|(_, last)| *last != view) {
            views.push((frame, view));
        }
    }
    Some(Page {
        id,
        size,
        views,
        frames,
    })
}

/// The size each page is made at, or `None` when even small ones take
/// more than the limits allow.
fn sizes(pages: &[Page], limits: Limits) -> Option<Vec<[u32; 2]>> {
    let fit = |page: &Page, shrink: f64| {
        let side = page.size[0].max(page.size[1]);
        let most = if page.views.len() > 1 {
            limits.moving
        } else {
            limits.still
        };
        let wanted = (f64::from(side.min(most)) * shrink).max(f64::from(side.min(SMALLEST)));
        let scale = wanted / f64::from(side.max(1));
        page.size
            .map(|side| ((f64::from(side) * scale).round() as u32).max(1))
    };
    let cost = |shrink: f64| -> u64 {
        pages
            .iter()
            .map(|page| {
                let [width, height] = fit(page, shrink).map(u64::from);
                width * height * 4 * page.views.len() as u64
            })
            .sum()
    };
    let mut shrink = 1.0;
    while cost(shrink) > limits.bytes {
        shrink *= 0.9;
        if shrink < 0.05 {
            return None;
        }
    }
    Some(pages.iter().map(|page| fit(page, shrink)).collect())
}

/// Puts `page` flat, `size` large, into `out`.
fn put_page(
    out: &mut Arena,
    arena: &Arena,
    page: &Page,
    size: [u32; 2],
    go: &mut dyn FnMut() -> Result<(), String>,
) -> Result<(), String> {
    let from = arena
        .get_by_id(page.id)
        .map_err(|error| error.to_string())?;
    let options = RenderOptions {
        paper: true,
        drafts: false,
    };
    let small = |mut flat: RasterTile2D| -> Result<RasterTile2D, String> {
        // It is for looking at: 8 bits are enough, and half the file.
        flat.set_deep(false);
        if [flat.width(), flat.height()] == size {
            return Ok(flat);
        }
        let pixels = flat.bytes().unwrap_or_default();
        let pixels = crate::doc::resize_rgba(pixels, [flat.width(), flat.height()], size);
        RasterTile2D::from_bytes(size[0], size[1], PixelFormat::Rgba8, pixels)
            .map_err(|error| error.to_string())
    };
    let no_size = || tr!("the-picture-has-no-size");
    let mut flats = Vec::with_capacity(page.views.len());
    {
        let mut render = FrameView::export_renderer(arena, page.id, options);
        for (start, view) in &page.views {
            go()?;
            let flat = match view {
                Some(view) => render(view),
                None => flatten(arena, page.id, options),
            };
            flats.push((*start, small(flat.ok_or_else(no_size)?)?));
        }
    }

    let scale = f64::from(size[0]) / f64::from(page.size[0].max(1));
    let dpi = from
        .property(picture::DPI)
        .and_then(Value::as_f64)
        .unwrap_or(72.0);
    let mut entity = Entity::empty(from.name(), from.class())
        .with_id(page.id)
        .with_property(picture::WIDTH, i64::from(size[0]))
        .with_property(picture::HEIGHT, i64::from(size[1]))
        .with_property(picture::DPI, dpi * scale)
        .with_property(COPY, true);
    for key in [story::PAGE_BLEED, story::PAGE_INNER, story::SPREAD, REMOVED] {
        if let Some(value) = from.property(key) {
            entity.properties_mut().set(key, value.clone());
        }
    }
    let shown = pieces(arena, page.id);
    if !shown.is_empty() {
        entity
            .properties_mut()
            .set(EXPOSURES, Value::Text(write_exposures(&shown)));
    }
    out.insert_keep_id(entity)
        .map_err(|error| error.to_string())?;

    let mut edit = match anim::timeline(arena, page.id) {
        Some(sequence) => {
            let ends = flats
                .iter()
                .skip(1)
                .map(|(start, _)| *start)
                .chain([page.frames]);
            let frames = flats.iter().zip(ends).flat_map(|((start, flat), end)| {
                let name = (start + 1).to_string();
                (*start..end).map(move |_| Ok((name.clone(), flat.clone())))
            });
            let timing = anim::SequenceTiming {
                new_fps: sequence.rate,
                hold_identical: true,
                retained_bytes: None,
            };
            let name = from.name().to_owned();
            anim::import_sequence_at_rate(out, page.id, None, &name, frames, timing, "")?.0
        }
        None => {
            let (_, flat) = flats.pop().ok_or_else(no_size)?;
            let layer = Entity::new(from.name(), flat).with_class(class::LAYER);
            let id = layer.id();
            super::Edit::new("").then(SpawnEntity::new(layer).with_relation(
                Relation::new(page.id, CHILD, id).ordered(OrderKey::between(None, None)),
            ))
        }
    };
    edit.apply(out).map_err(|error| error.to_string())?;
    // The picture is there to look at, the marks go on the notes.
    for layer in picture::layers(out, page.id) {
        SetProperty::new(layer, picture::LOCKED, true)
            .apply(out)
            .map_err(|error| error.to_string())?;
    }
    Ok(())
}

/// What each frame of `picture` is about, as runs: what a note made on
/// the copy is tied to in the project.
fn pieces(arena: &Arena, picture: EntityId) -> Vec<Exposure> {
    let shown = exposures(arena, picture);
    let mut runs: Vec<Exposure> = Vec::new();
    let frames = shown.iter().map(|exposure| exposure.end).max().unwrap_or(0);
    for frame in 0..frames {
        let Some(exposure) = about(arena, &shown, frame, None) else {
            continue;
        };
        let offset = exposure.offset + (frame - exposure.start);
        if let Some(run) = runs.last_mut()
            && run.end == frame
            && (run.cel, run.take) == (exposure.cel, exposure.take)
            && run.offset + (run.end - run.start) == offset
        {
            run.end += 1;
            continue;
        }
        runs.push(Exposure {
            start: frame,
            end: frame + 1,
            offset,
            ..exposure
        });
    }
    runs
}

fn write_exposures(shown: &[Exposure]) -> String {
    let lines: Vec<String> = shown
        .iter()
        .map(|exposure| {
            format!(
                "{} {} {} {} {}",
                exposure.start, exposure.end, exposure.take, exposure.offset, exposure.cel
            )
        })
        .collect();
    lines.join("\n")
}

/// Puts the notes of `picture` into `out`, each with the frame it is on
/// now, for a drawing the copy does not show.
fn put_notes(out: &mut Arena, arena: &Arena, picture: EntityId) -> Result<(), String> {
    let shown = exposures(arena, picture);
    let animated = anim::timeline(arena, picture).is_some();
    let mut put = |from: EntityId, kind: &str, id: EntityId, frame: Option<u32>| {
        let mut entity = arena
            .get_by_id(id)
            .map_err(|error| error.to_string())?
            .clone();
        if let Some(frame) = frame {
            entity
                .properties_mut()
                .set(FRAME, Value::Int(i64::from(frame)));
        }
        let relation = arena
            .relations()
            .get(from, kind, id)
            .unwrap_or_else(|| Relation::new(from, kind, id));
        out.insert_keep_id(entity)
            .and_then(|_| out.relate(relation))
            .map(|_| ())
            .map_err(|error| error.to_string())
    };
    for note in arena.relations().targets(picture, NOTE) {
        let frame = animated.then(|| frame_in(arena, picture, note, &shown));
        put(picture, NOTE, note, frame)?;
        for reply in arena.relations().targets(note, comments::REPLY) {
            put(note, comments::REPLY, reply, None)?;
        }
        for sheet in arena.relations().targets(note, SHEET) {
            put(note, SHEET, sheet, None)?;
        }
    }
    Ok(())
}
