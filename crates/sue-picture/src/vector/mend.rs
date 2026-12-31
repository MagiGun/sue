//! Painting the lines of a vector layer that changed again, and only
//! where they lie: the tiles under a changed line, before and after, are
//! painted from the lines that touch them, in order, so what is over and
//! under it there comes out as it was. The rest of the layer is neither
//! read nor written, however large it is and however many lines it has.
//!
//! A line that reads the picture under it (a mixing brush) can change all
//! along its way when anything under it does, so its whole way is painted
//! again with it, and so on until no such line is left at the edge.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Mutex;

use sue_brush::buffer::{TILE, TileKey, TileSet};
use sue_brush::paint::wet::{Backdrop, RasterBackdrop};
use sue_brush::raster::PixelRect;
use sue_brush::replay::{self, Dry, Picture};
use sue_core::txn::{RasterEdit, RasterPatch};
use sue_core::{Arena, EntityId, PixelFormat, RasterTile2D};
use sue_model::Geometry;

use super::edit::{LineEdit, diff};
use super::index::{Found, Near, Way, corridor, in_runs, line_boxes, replayable};
use super::store::{Library, library, some};
use super::{Line, step};
use crate::composite::split;
use crate::doc::{Edit, raster, raster_mut};

/// The side of a tile as the raster counts.
const SIDE: u32 = TILE as u32;

/// How many lines are worked out before they are laid: enough to keep
/// every processor busy, few enough to hold.
const BATCH: usize = 256;

/// The fewest lines worked out before they are laid.
const LEAST: usize = 8;

/// How many tiles are painted at a time when nothing ties them together.
const TILES: usize = 1024;

/// How many tiles across the window is a legacy line is painted in.
const WINDOW: i32 = 16;

/// A change of a vector layer's lines while it happens: the layer shows
/// each state it goes through, and in the end it is one step to undo or
/// nothing at all.
#[derive(Debug)]
pub struct Mend {
    layer: EntityId,
    /// The lines before it began.
    start: Geometry,
    /// The lines the layer shows.
    shown: Geometry,
    /// What the tiles that changed held before it began.
    before: BTreeMap<TileKey, RasterTile2D>,
}

impl Mend {
    /// Begins to change the lines of `layer`; `None` when it is not a
    /// vector layer with pixels.
    #[must_use]
    pub fn begin(arena: &Arena, layer: EntityId) -> Option<Self> {
        if !super::is_vector(arena, layer) || raster(arena, layer)?.format() != PixelFormat::Rgba8 {
            return None;
        }
        let start = in_runs(&super::geometry(arena, layer)).into_owned();
        Some(Self {
            layer,
            shown: start.clone(),
            start,
            before: BTreeMap::new(),
        })
    }

    /// The layer.
    #[must_use]
    pub const fn layer(&self) -> EntityId {
        self.layer
    }

    /// The lines as they were when it began.
    #[must_use]
    pub const fn start(&self) -> &Geometry {
        &self.start
    }

    /// The lines the layer shows now.
    #[must_use]
    pub const fn shown(&self) -> &Geometry {
        &self.shown
    }

    /// Whether the lines are not the ones it began with.
    #[must_use]
    pub fn is_changed(&self) -> bool {
        diff(&self.start, &self.shown).is_none_or(|hunks| !hunks.is_empty())
    }

    /// Makes `to` the lines of the layer and paints where they differ
    /// from the ones it showed. Answers the layer pixels that changed, as
    /// `[x0, y0, x1, y1]`, none over another. Nothing at all changes
    /// while one of `to` can not be painted again (its brush is not known,
    /// see [`replayable`]), so nothing of that line is lost.
    pub fn show(&mut self, arena: &mut Arena, to: Geometry) -> Vec<[u32; 4]> {
        let to = in_runs(&to).into_owned();
        if !replayable(&to) {
            return Vec::new();
        }
        let changed = {
            let Some(raster) = raster_mut(arena, self.layer) else {
                return Vec::new();
            };
            let size = [raster.width(), raster.height()];
            let tiles = if replayable(&self.shown) {
                dirty(&self.shown, &to, size)
            } else {
                // Where the lines that could not be painted lie is not
                // known: all of the layer.
                let mut keys = Vec::new();
                add_tiles(all_of(size), &mut keys);
                TileSet::new(keys)
            };
            let before = &mut self.before;
            let mut changed = Vec::new();
            repaint(&to, tiles, size, raster.is_deep(), |painted| {
                for (key, tile) in painted {
                    let Some(rect) = key_rect(*key, size) else {
                        continue;
                    };
                    let Some(was) = raster.cut(rect) else {
                        continue;
                    };
                    let Some(now) = tile.cut([0, 0, rect[2], rect[3]]) else {
                        continue;
                    };
                    if was != now {
                        write(raster, rect, &now);
                        before.entry(*key).or_insert(was);
                        changed.push(*key);
                    }
                }
            });
            changed.sort_unstable();
            rects(&changed, size)
        };
        if let Ok(entity) = arena.get_by_id_mut(self.layer) {
            entity.set_ext(Box::new(to.clone()));
        }
        self.shown = to;
        changed
    }

    /// Ends the change: one step named `label`, already in place, that
    /// undo takes back. No step when the lines are as they were: the
    /// layer is put back then, and the answer is what that changed, as
    /// from [`Self::show`].
    ///
    /// # Errors
    /// What [`Self::cancel`] answers, when nothing is kept.
    pub fn keep(self, arena: &mut Arena, label: &str) -> Result<Edit, Vec<[u32; 4]>> {
        if !self.is_changed() {
            return Err(self.cancel(arena));
        }
        let mut patches = Vec::new();
        if let Some(raster) = raster_mut(arena, self.layer) {
            let size = [raster.width(), raster.height()];
            patches = self
                .before
                .iter()
                .filter_map(|(key, before)| {
                    RasterPatch::capture_cut(raster, key_rect(*key, size)?, before)
                })
                .filter(|patch| !patch.is_same())
                .collect();
        }
        let pixels = (!patches.is_empty()).then(|| RasterEdit::new(self.layer, label, patches));
        let lines = LineEdit::new(self.layer, &self.shown, self.start);
        Ok(step(lines, pixels, label))
    }

    /// Puts the layer back as it was. Answers the layer pixels that
    /// changed, as [`Self::show`] does.
    pub fn cancel(self, arena: &mut Arena) -> Vec<[u32; 4]> {
        let mut changed = Vec::new();
        if let Some(raster) = raster_mut(arena, self.layer) {
            let size = [raster.width(), raster.height()];
            for (key, before) in &self.before {
                if let Some(rect) = key_rect(*key, size) {
                    write(raster, rect, before);
                }
            }
            let keys: Vec<TileKey> = self.before.keys().copied().collect();
            changed = rects(&keys, size);
        }
        if let Ok(entity) = arena.get_by_id_mut(self.layer) {
            entity.set_ext(Box::new(self.start));
        }
        changed
    }
}

/// The part of a layer of `size` tile `key` is, `[x, y, width, height]`.
pub(super) fn key_rect(key: TileKey, size: [u32; 2]) -> Option<[u32; 4]> {
    let [x, y] = key.origin().map(|v| u32::try_from(v).ok());
    let (x, y) = (x?, y?);
    (x < size[0] && y < size[1]).then(|| [x, y, SIDE.min(size[0] - x), SIDE.min(size[1] - y)])
}

/// `keys` (by row, then column) as rectangles of layer pixels, tiles side
/// by side in one, and rows that reach as far too.
fn rects(keys: &[TileKey], size: [u32; 2]) -> Vec<[u32; 4]> {
    let mut rows: Vec<[u32; 4]> = Vec::new();
    for key in keys {
        let Some([x, y, w, h]) = key_rect(*key, size) else {
            continue;
        };
        match rows.last_mut() {
            Some(last) if last[1] == y && last[2] == x => last[2] = x + w,
            _ => rows.push([x, y, x + w, y + h]),
        }
    }
    let mut out: Vec<[u32; 4]> = Vec::new();
    for row in rows {
        match out
            .iter_mut()
            .rev()
            .take(64)
            .find(|above| above[3] == row[1] && [above[0], above[2]] == [row[0], row[2]])
        {
            Some(above) => above[3] = row[3],
            None => out.push(row),
        }
    }
    out
}

/// Copies `from`, a cut of a raster like it, over `rect` of `raster`.
pub(super) fn write(raster: &mut RasterTile2D, rect: [u32; 4], from: &RasterTile2D) {
    let stride = raster.width() as usize * 4;
    let row = rect[2] as usize * 4;
    let Some(bytes) = from.bytes() else {
        return;
    };
    let Some((to, mut fine)) = raster.parts_mut_in(rect) else {
        return;
    };
    for line in 0..rect[3] as usize {
        let at = (rect[1] as usize + line) * stride + rect[0] as usize * 4;
        let there = line * row..(line + 1) * row;
        to[at..at + row].copy_from_slice(&bytes[there.clone()]);
        if let Some(fine) = &mut fine {
            match from.fine() {
                Some(part) => fine[at..at + row].copy_from_slice(&part[there]),
                None => fine[at..at + row].fill(0),
            }
        }
    }
}

/// The whole of a layer of `size` pixels.
const fn all_of(size: [u32; 2]) -> PixelRect {
    PixelRect {
        x0: 0,
        y0: 0,
        x1: size[0] as i32,
        y1: size[1] as i32,
    }
}

/// Adds the tiles `rect` lies in to `keys`.
fn add_tiles(rect: PixelRect, keys: &mut Vec<TileKey>) {
    let last = TileKey::of_pixel(rect.x1 - 1, rect.y1 - 1);
    let first = TileKey::of_pixel(rect.x0, rect.y0);
    for y in first.y..=last.y {
        keys.extend((first.x..=last.x).map(|x| TileKey { y, x }));
    }
}

/// The tiles the lines lie in that `a` and `b` do not share.
fn dirty(a: &Geometry, b: &Geometry, size: [u32; 2]) -> TileSet {
    let hunks = diff(a, b).unwrap_or_else(|| {
        // One of them has no line at all.
        vec![(0..super::count(a), 0..super::count(b))]
    });
    let mut keys = Vec::new();
    let mut add = |geometry: &Geometry, places: Vec<usize>| {
        if places.is_empty() {
            return;
        }
        let near = Near::new(geometry);
        for (at, line) in some(geometry, &places) {
            if let Some(found) = near.found(at) {
                corridor(&line, found.reach, all_of(size), &mut keys);
            }
        }
    };
    add(
        a,
        hunks.iter().flat_map(|(range, _)| range.clone()).collect(),
    );
    add(
        b,
        hunks.iter().flat_map(|(_, range)| range.clone()).collect(),
    );
    TileSet::new(keys)
}

/// Paints the lines of `geometry` that touch `tiles` there, from clear,
/// on a layer of `size`, and hands the tiles to `done`, some at a time.
fn repaint(
    geometry: &Geometry,
    mut tiles: TileSet,
    size: [u32; 2],
    deep: bool,
    mut done: impl FnMut(&[(TileKey, RasterTile2D)]),
) {
    let near = Near::new(geometry);
    let library = library(geometry);
    let mut joined = BTreeSet::new();
    let mut found = near.touching(&tiles);
    // Lines that read what is under them bring all of their way.
    loop {
        let reading: Vec<Found> = found
            .iter()
            .filter(|found| found.way.reads() && joined.insert(found.at))
            .copied()
            .collect();
        if reading.is_empty() {
            break;
        }
        let places: Vec<usize> = reading.iter().map(|found| found.at).collect();
        let mut keys: Vec<TileKey> = tiles.keys().collect();
        for ((_, line), found) in some(geometry, &places).iter().zip(&reading) {
            corridor(line, found.reach, all_of(size), &mut keys);
        }
        tiles = TileSet::new(keys);
        found = near.touching(&tiles);
    }
    if joined.is_empty() {
        for part in parts(&tiles) {
            let found = near.touching(&part);
            done(
                &painted(geometry, &library, &found, &part, (size, deep, 1), &|| {
                    false
                })
                .0,
            );
        }
        return;
    }
    // A brush may read a little past its own paint.
    for _ in 0..4 {
        let (out, missed) = painted(geometry, &library, &found, &tiles, (size, deep, 1), &|| {
            false
        });
        if missed.is_empty() {
            done(&out);
            return;
        }
        tiles = TileSet::new(tiles.keys().chain(missed));
        found = near.touching(&tiles);
    }
    done(
        &painted(geometry, &library, &found, &tiles, (size, deep, 1), &|| {
            false
        })
        .0,
    );
}

/// `tiles` in parts of about [`TILES`], each of tiles close together.
fn parts(tiles: &TileSet) -> Vec<TileSet> {
    if tiles.len() <= TILES {
        return vec![tiles.clone()];
    }
    let mut blocks: BTreeMap<[i32; 2], Vec<TileKey>> = BTreeMap::new();
    for key in tiles.keys() {
        let block = [key.y.div_euclid(32), key.x.div_euclid(32)];
        blocks.entry(block).or_default().push(key);
    }
    blocks.into_values().map(TileSet::new).collect()
}

/// The tiles being painted, and what a line asked for outside them.
struct Scratch {
    tiles: HashMap<TileKey, RasterTile2D>,
    size: [u32; 2],
    missed: Mutex<BTreeSet<TileKey>>,
}

impl Scratch {
    /// The scratch tile `key`, clear.
    fn clear(deep: bool) -> Option<RasterTile2D> {
        let mut tile = RasterTile2D::new(SIDE, SIDE, PixelFormat::Rgba8).ok()?;
        tile.set_deep(deep);
        Some(tile)
    }
}

impl Backdrop for Scratch {
    fn pixel(&self, x: i32, y: i32) -> [f32; 4] {
        if x < 0 || y < 0 || x >= self.size[0] as i32 || y >= self.size[1] as i32 {
            return [0.0; 4];
        }
        let key = TileKey::of_pixel(x, y);
        let Some(tile) = self.tiles.get(&key) else {
            self.missed
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .insert(key);
            return [0.0; 4];
        };
        let [x0, y0] = key.origin();
        RasterBackdrop {
            raster: tile,
            origin: [x0, y0],
        }
        .pixel(x, y)
    }
}

impl Picture for Scratch {
    fn tile(&mut self, key: TileKey) -> Option<&mut RasterTile2D> {
        self.tiles.get_mut(&key)
    }
}

/// The lines `found` painted on `tiles` from clear, in order, and the
/// tiles of the layer one of them read that are not among them. More
/// than 1 for `by` paints them as many times as large as they are, on
/// tiles of a layer of that `size`; only lines that are [`Way::Dry`] can
/// be. `stop` is asked now and then: once it says so, the rest is left
/// out.
pub(super) fn painted(
    geometry: &Geometry,
    library: &Library,
    found: &[Found],
    tiles: &TileSet,
    (size, deep, by): ([u32; 2], bool, u16),
    stop: &dyn Fn() -> bool,
) -> (Vec<(TileKey, RasterTile2D)>, BTreeSet<TileKey>) {
    let mut scratch = Scratch {
        tiles: tiles
            .keys()
            .filter(|key| key_rect(*key, size).is_some())
            .filter_map(|key| Some((key, Scratch::clear(deep)?)))
            .collect(),
        size,
        missed: Mutex::default(),
    };
    // A larger line takes as much more room while it is worked out.
    let batch = (BATCH / usize::from(by).pow(2)).max(LEAST);
    for batch in found.chunks(batch) {
        if stop() {
            break;
        }
        let places: Vec<usize> = batch.iter().map(|found| found.at).collect();
        let lines = some(geometry, &places);
        let lines: Vec<(Found, &Line)> = batch
            .iter()
            .zip(&lines)
            .map(|(found, (_, line))| (*found, line))
            .collect();
        for run in lines.chunk_by(|a, b| a.0.way == b.0.way && !a.0.way.reads()) {
            match run[0].0.way {
                Way::Dry => dry(library, run, tiles, &mut scratch, by),
                Way::Wet => wet(library, run[0].1, &mut scratch),
                Way::Legacy => legacy(run, tiles, &mut scratch, false),
                Way::LegacyWet => legacy(run, tiles, &mut scratch, true),
            }
        }
    }
    let missed = scratch
        .missed
        .into_inner()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut out: Vec<_> = scratch.tiles.into_iter().collect();
    out.sort_unstable_by_key(|(key, _)| *key);
    (out, missed)
}

/// Paints lines of the brush engine that do not mix, `by` times as large
/// as they are.
fn dry(
    library: &Library,
    lines: &[(Found, &Line)],
    tiles: &TileSet,
    scratch: &mut Scratch,
    by: u16,
) {
    let worked: Vec<Option<Dry>> = split(lines, |(_, line)| {
        let engine = line.engine.as_ref()?;
        let known = library.get(&engine.brush_hash)?;
        let (stored, preset) = (engine.stored(line), &known.brush.preset);
        if by == 1 {
            replay::dry(&stored, preset, known.resources(), Some(tiles)).ok()
        } else {
            replay::larger(&stored, preset, known.resources(), tiles, by).ok()
        }
    });
    // Which of them paint in each tile, in order.
    let mut over: HashMap<TileKey, Vec<&Dry>> = HashMap::new();
    for dry in worked.iter().flatten() {
        for key in dry.keys() {
            over.entry(*key).or_default().push(dry);
        }
    }
    let jobs: Vec<Mutex<(TileKey, &mut RasterTile2D, Vec<&Dry>)>> = scratch
        .tiles
        .iter_mut()
        .filter_map(|(key, tile)| Some(Mutex::new((*key, tile, over.remove(key)?))))
        .collect();
    split(&jobs, |job| {
        let mut job = job
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let (key, tile, dries) = &mut *job;
        for dry in dries.iter() {
            // The tile holds color, so this always works.
            let _ = dry.lay(*key, tile);
        }
    });
}

/// Paints a line of the brush engine that reads what is under it.
fn wet(library: &Library, line: &Line, scratch: &mut Scratch) {
    if let Some(engine) = &line.engine
        && let Some(known) = library.get(&engine.brush_hash)
    {
        // A line of another engine version paints nothing.
        let _ = replay::wet(
            &engine.stored(line),
            &known.brush.preset,
            known.resources(),
            scratch,
        );
    }
}

/// Paints lines of the legacy engine, one window of the layer at a time;
/// a line that reads what is under it (`reads`) in one window.
fn legacy(lines: &[(Found, &Line)], tiles: &TileSet, scratch: &mut Scratch, reads: bool) {
    let size = scratch.size;
    let mut windows: BTreeMap<[i32; 2], Vec<TileKey>> = BTreeMap::new();
    if reads {
        let (found, line) = &lines[0];
        let mut keys = Vec::new();
        corridor(line, found.reach, all_of(size), &mut keys);
        keys.retain(|key| tiles.has(*key));
        windows.insert([0, 0], keys);
    } else {
        for key in tiles.keys() {
            let window = [key.y.div_euclid(WINDOW), key.x.div_euclid(WINDOW)];
            windows.entry(window).or_default().push(key);
        }
    }
    let boxes: Vec<Vec<PixelRect>> = lines
        .iter()
        .map(|(found, line)| line_boxes(line, found.reach))
        .collect();
    let windows: Vec<TileSet> = windows.into_values().map(TileSet::new).collect();
    let tiles = &scratch.tiles;
    let done = split(&windows, |keys| {
        let touching: Vec<&Line> = lines
            .iter()
            .zip(&boxes)
            .filter(|(_, boxes)| boxes.iter().any(|rect| keys.meets(*rect)))
            .map(|((_, line), _)| *line)
            .collect();
        if touching.is_empty() {
            return Vec::new();
        }
        let part = keys.rect();
        let [x, y] = [part.x0, part.y0].map(|v| v.max(0) as u32);
        let width = (part.x1.max(0) as u32).min(size[0]).saturating_sub(x);
        let height = (part.y1.max(0) as u32).min(size[1]).saturating_sub(y);
        let deep = tiles.values().next().is_some_and(RasterTile2D::is_deep);
        let Ok(mut window) = RasterTile2D::new(width, height, PixelFormat::Rgba8) else {
            return Vec::new();
        };
        window.set_deep(deep);
        // Where a tile lies in the window.
        let place = |key: TileKey| {
            let [left, top, w, h] = key_rect(key, size)?;
            Some([left - x, top - y, w, h])
        };
        for key in keys.keys() {
            if let (Some(rect), Some(tile)) = (place(key), tiles.get(&key))
                && let Some(tile) = tile.cut([0, 0, rect[2], rect[3]])
            {
                write(&mut window, rect, &tile);
            }
        }
        let inside: BTreeSet<(u32, u32)> = keys
            .keys()
            .map(|key| (key.y.max(0) as u32, key.x.max(0) as u32))
            .collect();
        for line in touching {
            line.paint_part(&mut window, [x, y], size, &inside);
        }
        keys.keys()
            .filter_map(|key| {
                let rect = place(key)?;
                Some((key, rect, window.cut(rect)?))
            })
            .collect()
    });
    for (key, rect, part) in done.into_iter().flatten() {
        if let Some(tile) = scratch.tiles.get_mut(&key) {
            write(tile, [0, 0, rect[2], rect[3]], &part);
        }
    }
}
