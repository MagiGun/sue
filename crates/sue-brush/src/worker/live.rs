//! What the compositor shows of a stroke that is not in its layer yet:
//! the coverage of a round tip and the ink it lays, or, for a stroke
//! with paint behaviours (dabs, mixing, pictures, paper), the layer's
//! own pixels with the stroke laid on them.

use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError, RwLock};

use crate::buffer::{AREA, TILE, TileKey};
use crate::raster::PixelRect;
use crate::raster::kernel::{Ink, paint_row};

use super::bands::Bands;

/// A hasher for tile keys: two small integers mixed by one multiply, as
/// a lookup happens for every pixel the compositor shows.
#[derive(Clone, Copy, Debug, Default)]
struct KeyHasher(u64);

impl Hasher for KeyHasher {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.0 =
                (self.0.rotate_left(5) ^ u64::from(byte)).wrapping_mul(0x51_7C_C1_B7_27_22_0A_95);
        }
    }

    fn write_i32(&mut self, value: i32) {
        self.0 =
            (self.0.rotate_left(29) ^ u64::from(value as u32)).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    }
}

type Tiles = HashMap<TileKey, Arc<[u16]>, BuildHasherDefault<KeyHasher>>;
type PixelTiles = HashMap<TileKey, Arc<[u8]>, BuildHasherDefault<KeyHasher>>;

#[derive(Debug, Default)]
struct Shown {
    tiles: Tiles,
    /// A stroke with paint behaviours: the layer's pixels with the stroke
    /// laid on them, straight RGBA8, tile by tile, exactly as the merge
    /// lays them.
    pixels: PixelTiles,
    bounds: Option<PixelRect>,
    ended: bool,
}

/// Puts `fresh` in `held`, or takes out what shows nothing any more.
/// What was there stays in `fresh`, for the caller to free once nobody
/// waits for the view.
fn swap<T: ?Sized>(
    held: &mut HashMap<TileKey, Arc<T>, BuildHasherDefault<KeyHasher>>,
    fresh: &mut [(TileKey, Option<Arc<T>>)],
) {
    for (key, tile) in fresh {
        *tile = match tile.take() {
            Some(tile) => held.insert(*key, tile),
            None => held.remove(key),
        };
    }
}

/// A stroke's coverage as the compositor reads it while the pen is down:
/// the tiles the worker has laid, combined, and the ink they lay. The
/// worker updates the tiles that changed after each update; the
/// compositor reads any pixel at any time. Once the stroke is merged into
/// its layer (or given up) it is [ended](Self::end) and shows nothing.
#[derive(Debug)]
pub struct LiveView {
    ink: Ink,
    /// The interface reads this in every frame, so nobody holds it for
    /// longer than it takes to swap a few handles: pixels are copied and
    /// freed without it.
    shown: RwLock<Shown>,
    /// The tiles shown anew since [`LiveView::take_fresh`] was asked.
    fresh: Mutex<std::collections::BTreeSet<TileKey>>,
    /// Samples the stroke has laid, and about how many pixels of work
    /// they were.
    laid: AtomicU64,
    work: AtomicU64,
    /// Displayed work that the worker must still commit on lift.
    provisional: AtomicU64,
}

impl LiveView {
    /// A view of a stroke that lays `ink`, showing nothing yet.
    #[must_use]
    pub fn new(ink: Ink) -> Self {
        Self {
            ink,
            shown: RwLock::new(Shown::default()),
            fresh: Mutex::default(),
            laid: AtomicU64::new(0),
            work: AtomicU64::new(0),
            provisional: AtomicU64::new(0),
        }
    }

    /// The stroke laid `samples` more, about `work` pixels of work.
    pub(crate) fn went_on(&self, samples: u64, work: u64, provisional: Option<u64>) {
        self.work.fetch_add(work, Ordering::Relaxed);
        // A partial slice has no new preview yet. Retain the last estimate.
        if let Some(pixels) = provisional {
            self.provisional.store(pixels, Ordering::Relaxed);
        }
        self.laid.fetch_add(samples, Ordering::Release);
    }

    pub(super) fn provisional(&self) -> u64 {
        self.provisional.load(Ordering::Relaxed)
    }

    /// How many samples the stroke has laid so far, and about how many
    /// pixels of work they were: how far the worker is, for an interface
    /// that shows it is still busy.
    #[must_use]
    pub fn progress(&self) -> (u64, u64) {
        (
            self.laid.load(Ordering::Acquire),
            self.work.load(Ordering::Relaxed),
        )
    }

    /// The ink the stroke lays.
    #[must_use]
    pub const fn ink(&self) -> Ink {
        self.ink
    }

    /// Takes the coverage of tiles `keys` from `bands`.
    pub(crate) fn show(&self, bands: &Bands, keys: &[TileKey]) {
        let mut fresh = Vec::with_capacity(keys.len());
        for &key in keys {
            let mut coverage = vec![0_u16; AREA];
            let any = bands.tile_coverage(key, &mut coverage) && coverage.iter().any(|&c| c > 0);
            fresh.push((key, any.then(|| Arc::<[u16]>::from(coverage))));
        }
        let bounds = bands.bounds();
        self.replace(bounds, |shown| swap(&mut shown.tiles, &mut fresh));
        self.is_fresh(keys.iter().copied());
    }

    /// Changes what is shown, unless the stroke has ended.
    fn replace(&self, bounds: Option<PixelRect>, change: impl FnOnce(&mut Shown)) {
        let mut shown = self.shown.write().unwrap_or_else(PoisonError::into_inner);
        if !shown.ended {
            change(&mut shown);
            shown.bounds = bounds;
        }
    }

    /// The compositor shows `keys` again. Said once they are shown.
    fn is_fresh(&self, keys: impl Iterator<Item = TileKey>) {
        let mut fresh = self.fresh.lock().unwrap_or_else(PoisonError::into_inner);
        fresh.extend(keys);
    }

    /// Takes the laid pixels of tiles: each `(key, pixels)`, where
    /// `pixels` holds [`AREA`] straight RGBA8 pixels row by row, or `None`
    /// for a tile that shows the layer as it is again.
    pub(crate) fn show_pixels(
        &self,
        tiles: Vec<(TileKey, Option<Box<[u8]>>)>,
        bounds: Option<PixelRect>,
    ) {
        let mut tiles: Vec<(TileKey, Option<Arc<[u8]>>)> = tiles
            .into_iter()
            .map(|(key, pixels)| (key, pixels.map(Into::into)))
            .collect();
        self.replace(bounds, |shown| swap(&mut shown.pixels, &mut tiles));
        self.is_fresh(tiles.iter().map(|(key, _)| *key));
    }

    /// Stops showing the stroke: from now on it covers nothing.
    pub fn end(&self) {
        drop(self.end_apart());
    }

    /// [`Self::end`]. What it showed goes with what this answers, on the
    /// thread that drops it: a stroke over a huge canvas is thousands of
    /// tiles to free, longer than a frame has.
    #[must_use = "drop it where nobody waits"]
    pub fn end_apart(&self) -> impl Send + 'static + use<> {
        let mut shown = self.shown.write().unwrap_or_else(PoisonError::into_inner);
        let ended = Shown {
            ended: true,
            ..Shown::default()
        };
        std::mem::replace(&mut *shown, ended)
    }

    /// The tiles the worker has shown anew since the last call, in
    /// order: what the compositor shows again. The worker says so after
    /// every slice it lays, before its job is through.
    #[must_use]
    pub fn take_fresh(&self) -> Vec<TileKey> {
        let mut fresh = self.fresh.lock().unwrap_or_else(PoisonError::into_inner);
        std::mem::take(&mut *fresh).into_iter().collect()
    }

    /// `true` when the view shows laid pixels (a stroke with paint
    /// behaviours), not coverage and one ink.
    #[must_use]
    pub fn shows_pixels(&self) -> bool {
        !self
            .shown
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .pixels
            .is_empty()
    }

    /// The laid pixel shown at layer pixel `(x, y)`, straight RGBA8, or
    /// `None` where the view shows no laid pixels.
    #[must_use]
    pub fn pixel(&self, x: i64, y: i64) -> Option<[u8; 4]> {
        let (Ok(x), Ok(y)) = (i32::try_from(x), i32::try_from(y)) else {
            return None;
        };
        let key = TileKey::of_pixel(x, y);
        let shown = self.shown.read().unwrap_or_else(PoisonError::into_inner);
        shown.pixels.get(&key).map(|tile| {
            let [ox, oy] = key.origin();
            let i = (((y - oy) * TILE + (x - ox)) * 4) as usize;
            [tile[i], tile[i + 1], tile[i + 2], tile[i + 3]]
        })
    }

    /// `true` once [`Self::end`] was called.
    #[must_use]
    pub fn is_ended(&self) -> bool {
        self.shown
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .ended
    }

    /// The layer pixels the stroke may cover, or `None` while it covers
    /// nothing (and once it ended).
    #[must_use]
    pub fn bounds(&self) -> Option<PixelRect> {
        self.shown
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .bounds
    }

    /// The coverage shown at layer pixel `(x, y)`.
    #[must_use]
    pub fn coverage(&self, x: i64, y: i64) -> u16 {
        let (Ok(x), Ok(y)) = (i32::try_from(x), i32::try_from(y)) else {
            return 0;
        };
        let key = TileKey::of_pixel(x, y);
        let shown = self.shown.read().unwrap_or_else(PoisonError::into_inner);
        shown.tiles.get(&key).map_or(0, |tile| {
            let [ox, oy] = key.origin();
            tile[((y - oy) * TILE + (x - ox)) as usize]
        })
    }

    /// Writes the coverage shown in tile `key` into `out` (row by row,
    /// [`AREA`] values) and answers `true`, or leaves `out` alone and
    /// answers `false` when the tile covers nothing. One read of the view
    /// for a whole tile, for a caller that lays the stroke itself (a mask,
    /// a selection, symmetry copies).
    pub fn tile_coverage(&self, key: TileKey, out: &mut [u16]) -> bool {
        let shown = self.shown.read().unwrap_or_else(PoisonError::into_inner);
        match shown.tiles.get(&key) {
            Some(tile) if out.len() >= AREA => {
                out[..AREA].copy_from_slice(tile);
                true
            }
            _ => false,
        }
    }

    /// Writes the laid pixels shown in tile `key` into `out` ([`AREA`]
    /// straight RGBA8 pixels, row by row) and answers `true`, or leaves
    /// `out` alone and answers `false` where the view shows no laid
    /// pixels. One read of a whole tile, for a compositor on the GPU.
    pub fn tile_pixels(&self, key: TileKey, out: &mut [u8]) -> bool {
        let shown = self.shown.read().unwrap_or_else(PoisonError::into_inner);
        match shown.pixels.get(&key) {
            Some(tile) if out.len() >= AREA * 4 => {
                out[..AREA * 4].copy_from_slice(tile);
                true
            }
            _ => false,
        }
    }

    /// The stroke as it is now over the layer pixels `rect`, for a
    /// compositor that reads many of them: one read of the view, where
    /// [`Self::over`] asks for each pixel and waits its turn among all
    /// the threads that do.
    #[must_use]
    pub fn still(&self, rect: PixelRect) -> Still {
        let shown = self.shown.read().unwrap_or_else(PoisonError::into_inner);
        // Only where the stroke is.
        let rect = shown.bounds.map(|bounds| PixelRect {
            x0: rect.x0.max(bounds.x0),
            y0: rect.y0.max(bounds.y0),
            x1: rect.x1.min(bounds.x1),
            y1: rect.y1.min(bounds.y1),
        });
        let Some(rect) = rect.filter(|rect| rect.x0 < rect.x1 && rect.y0 < rect.y1) else {
            return Still {
                ink: self.ink,
                first: [0, 0],
                columns: 0,
                coverage: Vec::new(),
                pixels: Vec::new(),
            };
        };
        let first = [rect.x0.div_euclid(TILE), rect.y0.div_euclid(TILE)];
        let last = [
            (rect.x1 - 1).div_euclid(TILE),
            (rect.y1 - 1).div_euclid(TILE),
        ];
        let keys = (first[1]..=last[1])
            .flat_map(|y| (first[0]..=last[0]).map(move |x| [x * TILE, y * TILE]))
            .map(|[x, y]| TileKey::of_pixel(x, y));
        let pixels = if shown.pixels.is_empty() {
            Vec::new()
        } else {
            keys.clone()
                .map(|key| shown.pixels.get(&key).cloned())
                .collect()
        };
        Still {
            ink: self.ink,
            first,
            columns: last[0] - first[0] + 1,
            coverage: keys.map(|key| shown.tiles.get(&key).cloned()).collect(),
            pixels,
        }
    }

    /// Layer pixel `(x, y)` with the stroke on it: `under` (straight RGBA
    /// from 0 to 1) with the ink laid by the coverage there, through the
    /// same row kernel the merge uses, so what is shown is what the merge
    /// lays (but for the merge's rounding to the layer's bytes).
    #[must_use]
    pub fn over(&self, x: i64, y: i64, under: [f32; 4]) -> [f32; 4] {
        if let Some(pixel) = self.pixel(x, y) {
            return pixel.map(|v| f32::from(v) / 255.0);
        }
        let coverage = self.coverage(x, y);
        if coverage == 0 {
            return under;
        }
        let mut pixel = under;
        paint_row(&mut pixel, &[coverage], self.ink);
        pixel
    }
}

/// A stroke as [`LiveView`] showed it at one moment, over a part of its
/// layer (see [`LiveView::still`]): read without a lock, from as many
/// threads as there are.
#[derive(Clone, Debug)]
pub struct Still {
    ink: Ink,
    /// The first tile held, and how many there are in a row.
    first: [i32; 2],
    columns: i32,
    /// Row by row from the first tile; none where the stroke lays nothing.
    coverage: Vec<Option<Arc<[u16]>>>,
    /// The same for laid pixels; empty for a stroke of one ink.
    pixels: Vec<Option<Arc<[u8]>>>,
}

impl Still {
    /// The tile layer pixel `(x, y)` is in, by its place in the lists, and
    /// the pixel's place in it.
    #[inline]
    fn place(&self, x: i32, y: i32) -> Option<(usize, usize)> {
        let (tx, ty) = (
            x.div_euclid(TILE) - self.first[0],
            y.div_euclid(TILE) - self.first[1],
        );
        if tx < 0 || ty < 0 || tx >= self.columns {
            return None;
        }
        let tile = (ty * self.columns + tx) as usize;
        let at = (y.rem_euclid(TILE) * TILE + x.rem_euclid(TILE)) as usize;
        (tile < self.coverage.len()).then_some((tile, at))
    }

    /// As [`LiveView::over`].
    #[must_use]
    pub fn over(&self, x: i64, y: i64, under: [f32; 4]) -> [f32; 4] {
        let (Ok(x), Ok(y)) = (i32::try_from(x), i32::try_from(y)) else {
            return under;
        };
        let Some((tile, at)) = self.place(x, y) else {
            return under;
        };
        if let Some(Some(pixels)) = self.pixels.get(tile) {
            return [0, 1, 2, 3].map(|c| f32::from(pixels[at * 4 + c]) / 255.0);
        }
        let coverage = self.coverage[tile].as_ref().map_or(0, |tile| tile[at]);
        if coverage == 0 {
            return under;
        }
        let mut pixel = under;
        paint_row(&mut pixel, &[coverage], self.ink);
        pixel
    }

    /// Lays the stroke on `row`, the layer's own straight RGBA8 pixels
    /// from `(x, y)` to the right, as the merge will.
    pub fn lay_row(&self, x: i32, y: i32, row: &mut [u8]) {
        let count = (row.len() / 4) as i32;
        let mut done = 0;
        while done < count {
            let at = x + done;
            let span = (TILE - at.rem_euclid(TILE)).min(count - done);
            if let Some((tile, from)) = self.place(at, y) {
                let to = &mut row[done as usize * 4..(done + span) as usize * 4];
                let from = from..from + span as usize;
                if let Some(Some(pixels)) = self.pixels.get(tile) {
                    to.copy_from_slice(&pixels[from.start * 4..from.end * 4]);
                } else if let Some(coverage) = &self.coverage[tile] {
                    let coverage = &coverage[from];
                    if coverage.iter().any(|cover| *cover > 0) {
                        paint_row(to, coverage, self.ink);
                    }
                }
            }
            done += span;
        }
    }

    /// Whether the stroke lays anything on the layer pixels `rect`.
    #[must_use]
    pub fn touches(&self, rect: PixelRect) -> bool {
        (rect.y0.div_euclid(TILE)..=(rect.y1 - 1).div_euclid(TILE)).any(|ty| {
            (rect.x0.div_euclid(TILE)..=(rect.x1 - 1).div_euclid(TILE)).any(|tx| {
                self.place(tx * TILE, ty * TILE).is_some_and(|(tile, _)| {
                    self.coverage[tile].is_some()
                        || self.pixels.get(tile).is_some_and(Option::is_some)
                })
            })
        })
    }
}
