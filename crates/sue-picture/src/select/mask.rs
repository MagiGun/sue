//! The mask of a selection, kept in tiles.
//!
//! A selection covers a whole picture, and most of it is one of two
//! things: nothing or everything. A [`Selection`] keeps such a tile as one
//! number and only the tiles its edge runs through as pixels, so what it
//! costs to make, change, copy and draw follows the length of its edge and
//! not the size of the picture.

use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use sue_core::{CoreError, PixelFormat, RasterTile2D};

use super::Op;
use crate::transform::{self, Placement};
use crate::warp;

/// The side of a tile in pixels.
pub(crate) const SIDE: u32 = 64;
const WIDE: usize = SIDE as usize;
const AREA: usize = WIDE * WIDE;

/// Pictures of more tiles than this are gone through on several threads.
const MANY: usize = 1024;

/// The coverage of a tile, 0 (out) to 255 (in) a pixel.
///
/// A tile that is the same everywhere is always an [`Self::Even`] one, and
/// what lies past the picture's edge in a [`Self::Mixed`] one is always 0:
/// two tiles that cover the same are equal.
#[derive(Clone, PartialEq, Eq, Hash)]
enum Cell {
    Even(u8),
    Mixed(Arc<[u8; AREA]>),
}

impl Cell {
    /// The tile of `pixels`, whose first `inner` columns and rows lie in
    /// the picture.
    fn of(pixels: &[u8; AREA], inner: [usize; 2]) -> Self {
        let first = pixels[0];
        let even = if inner == [WIDE; 2] {
            pixels.iter().all(|&v| v == first)
        } else {
            let mut rows = pixels.as_chunks::<WIDE>().0.iter().take(inner[1]);
            rows.all(|row| row[..inner[0]].iter().all(|&v| v == first))
        };
        if even {
            Self::Even(first)
        } else {
            Self::Mixed(Arc::new(*pixels))
        }
    }

    /// Its pixels.
    fn pixels(&self, inner: [usize; 2]) -> [u8; AREA] {
        match self {
            Self::Mixed(pixels) => **pixels,
            Self::Even(value) => {
                let mut out = [0; AREA];
                if inner == [WIDE; 2] {
                    out.fill(*value);
                } else {
                    for row in out.as_chunks_mut::<WIDE>().0.iter_mut().take(inner[1]) {
                        row[..inner[0]].fill(*value);
                    }
                }
                out
            }
        }
    }

    /// The pixel at column `x` and row `y` of it.
    fn at(&self, x: u32, y: u32) -> u8 {
        match self {
            Self::Even(value) => *value,
            Self::Mixed(pixels) => pixels[(y * SIDE + x) as usize],
        }
    }
}

/// A selection mask, 0 (out) to 255 (in) per pixel.
#[derive(Clone)]
pub struct Selection {
    width: u32,
    height: u32,
    /// Row by row from the top left.
    cells: Vec<Cell>,
    /// What [`Self::bounds`] found.
    bounds: OnceLock<Option<[u32; 4]>>,
}

impl std::fmt::Debug for Selection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Selection")
            .field("size", &self.size())
            .field("bounds", &self.bounds())
            .finish_non_exhaustive()
    }
}

impl PartialEq for Selection {
    fn eq(&self, other: &Self) -> bool {
        self.size() == other.size() && self.cells == other.cells
    }
}

impl Eq for Selection {}

impl std::hash::Hash for Selection {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.size().hash(state);
        self.cells.hash(state);
    }
}

/// The pixels `rect` of `pixels`, which are those of `wide`.
pub(crate) fn cut(pixels: &[u8], wide: [u32; 4], rect: [u32; 4]) -> Vec<u8> {
    let across = (wide[2] - wide[0]) as usize;
    let mut out = Vec::with_capacity((rect[2] - rect[0]) as usize * (rect[3] - rect[1]) as usize);
    for y in rect[1]..rect[3] {
        let from = (y - wide[1]) as usize * across + (rect[0] - wide[0]) as usize;
        out.extend_from_slice(&pixels[from..from + (rect[2] - rect[0]) as usize]);
    }
    out
}

/// How far `rect` reaches, grown by `by` pixels all round and held to a
/// picture of `size`.
fn around([x0, y0, x1, y1]: [u32; 4], by: f32, size: [u32; 2]) -> [u32; 4] {
    let by = by.max(0.0).ceil() as u32 + 1;
    [
        x0.saturating_sub(by),
        y0.saturating_sub(by),
        x1.saturating_add(by).min(size[0]),
        y1.saturating_add(by).min(size[1]),
    ]
}

/// A stretch of one row of a picture: from column `x0` to before `x1`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Run {
    /// The row.
    pub y: u32,
    /// Its first column.
    pub x0: u32,
    /// The column after its last.
    pub x1: u32,
}

impl Run {
    /// Where it lies in the samples of a picture `width` wide, `channels`
    /// a pixel.
    #[must_use]
    pub fn of(self, width: u32, channels: usize) -> std::ops::Range<usize> {
        let row = self.y as usize * width as usize;
        (row + self.x0 as usize) * channels..(row + self.x1 as usize) * channels
    }
}

/// What a selection is made of tile by tile ([`Selection::made_of`]).
pub(crate) enum Part {
    /// The same coverage everywhere.
    Even(u8),
    /// The coverage of each pixel, row by row.
    Pixels(Vec<u8>),
}

impl Selection {
    fn even(width: u32, height: u32, value: u8) -> Self {
        let count = width.div_ceil(SIDE) as usize * height.div_ceil(SIDE) as usize;
        Self {
            width,
            height,
            cells: vec![Cell::Even(value); count],
            bounds: OnceLock::new(),
        }
    }

    /// Nothing selected.
    #[must_use]
    pub fn new(width: u32, height: u32) -> Self {
        Self::even(width, height, 0)
    }

    /// Everything selected.
    #[must_use]
    pub fn all(width: u32, height: u32) -> Self {
        Self::even(width, height, 255)
    }

    fn columns(&self) -> usize {
        self.width.div_ceil(SIDE) as usize
    }

    /// The pixels `[x0, y0, x1, y1]` tile `index` covers of a picture
    /// `width` by `height`.
    fn rect_of(index: usize, width: u32, height: u32) -> [u32; 4] {
        let columns = width.div_ceil(SIDE).max(1) as usize;
        let (x, y) = (
            (index % columns) as u32 * SIDE,
            (index / columns) as u32 * SIDE,
        );
        [x, y, (x + SIDE).min(width), (y + SIDE).min(height)]
    }

    /// Runs `make` for every tile, with the pixels it covers and what it
    /// is now, and keeps what that gives.
    fn each_cell(&mut self, make: impl Fn([u32; 4], &Cell) -> Cell + Sync) {
        self.bounds = OnceLock::new();
        let (width, height, columns) = (self.width, self.height, self.columns().max(1));
        let threads = if self.cells.len() < MANY {
            1
        } else {
            sue_core::threads_to_share()
        };
        let rows = Mutex::new(self.cells.chunks_mut(columns).enumerate());
        let work = || {
            loop {
                let next = rows.lock().unwrap_or_else(PoisonError::into_inner).next();
                let Some((row, cells)) = next else {
                    return;
                };
                for (column, cell) in cells.iter_mut().enumerate() {
                    let rect = Self::rect_of(row * columns + column, width, height);
                    *cell = make(rect, cell);
                }
            }
        };
        std::thread::scope(|scope| {
            for _ in 1..threads {
                scope.spawn(work);
            }
            work();
        });
    }

    /// The selection whose tiles `make` gives, each for the pixels it
    /// covers.
    fn made(width: u32, height: u32, make: impl Fn([u32; 4]) -> Cell + Sync) -> Self {
        let mut out = Self::new(width, height);
        out.each_cell(|rect, _| make(rect));
        out
    }

    /// The selection `make` gives tile by tile, each for the pixels
    /// `[x0, y0, x1, y1]` it covers.
    pub(crate) fn made_of(width: u32, height: u32, make: impl Fn([u32; 4]) -> Part + Sync) -> Self {
        Self::made(width, height, |rect| match make(rect) {
            Part::Even(value) => Cell::Even(value),
            Part::Pixels(pixels) => {
                let mut rows = pixels.chunks((rect[2] - rect[0]) as usize);
                Self::cell_by_rows(rect, |_, row| {
                    if let Some(line) = rows.next() {
                        row.copy_from_slice(line);
                    }
                })
            }
        })
    }

    /// The selection with each pixel made from those at most `reach` round
    /// it: `work` is given the coverage of a rectangle and its width and
    /// height, and gives what it becomes. Where the rectangle ends, so
    /// does the picture, or what `work` makes there is not used. It has to
    /// leave a rectangle that is the same everywhere as it is.
    pub(crate) fn near(
        &self,
        reach: u32,
        work: impl Fn(Vec<u8>, [u32; 2]) -> Vec<u8> + Sync,
    ) -> Self {
        Self::made_of(self.width, self.height, |rect| {
            let wide = self.round(rect, reach);
            if let Some(value) = self.even_over(wide.map(i64::from)) {
                return Part::Even(value);
            }
            let size = [wide[2] - wide[0], wide[3] - wide[1]];
            let made = work(self.part(wide.map(i64::from)), size);
            Part::Pixels(cut(&made, wide, rect))
        })
    }

    /// `rect` with the pixels at most `reach` round it that are in the
    /// picture.
    pub(crate) fn round(&self, [x0, y0, x1, y1]: [u32; 4], reach: u32) -> [u32; 4] {
        [
            x0.saturating_sub(reach),
            y0.saturating_sub(reach),
            x1.saturating_add(reach).min(self.width),
            y1.saturating_add(reach).min(self.height),
        ]
    }

    /// The tile of the pixels `rect` whose rows `fill` writes: `fill(y,
    /// row)` gets a cleared row from column `rect[0]` on.
    fn cell_by_rows([x0, y0, x1, y1]: [u32; 4], mut fill: impl FnMut(u32, &mut [u8])) -> Cell {
        let inner = [(x1 - x0) as usize, (y1 - y0) as usize];
        let mut pixels = [0; AREA];
        for (y, row) in (y0..y1).zip(pixels.as_chunks_mut::<WIDE>().0) {
            fill(y, &mut row[..inner[0]]);
        }
        Cell::of(&pixels, inner)
    }

    /// The pixels of `raster` by their alpha, or by their value where that
    /// is all they have (a mask).
    #[must_use]
    pub fn from_alpha(raster: &RasterTile2D) -> Self {
        let (width, height) = (raster.width(), raster.height());
        let Some(bytes) = raster.bytes() else {
            return Self::all(width, height);
        };
        let channels = raster.format().channels();
        Self::made(width, height, |rect| {
            if raster.is_blank_over(rect) {
                return Cell::Even(0);
            }
            Self::cell_by_rows(rect, |y, row| {
                let from = (y as usize * width as usize + rect[0] as usize) * channels;
                let pixels = bytes[from..].chunks(channels);
                for (value, pixel) in row.iter_mut().zip(pixels) {
                    *value = pixel[channels - 1];
                }
            })
        })
    }

    /// A selection from a ready mask (one byte per pixel).
    #[must_use]
    pub fn from_mask(width: u32, height: u32, mask: impl AsRef<[u8]>) -> Option<Self> {
        let mask = mask.as_ref();
        (mask.len() == width as usize * height as usize)
            .then(|| Self::from_part(width, height, [0, 0, width, height], mask))
    }

    /// The selection of a picture `width` by `height` that covers the
    /// pixels `rect` (`[x0, y0, x1, y1]`, in the picture) as `part` says,
    /// one byte a pixel, and nothing else.
    #[must_use]
    pub fn from_part(width: u32, height: u32, rect: [u32; 4], part: &[u8]) -> Self {
        let [x0, y0, x1, y1] = rect;
        let across = x1.saturating_sub(x0) as usize;
        if across == 0 || y1 <= y0 || part.len() < across * (y1 - y0) as usize {
            return Self::new(width, height);
        }
        Self::made(width, height, |cell| {
            let (left, right) = (cell[0].max(x0), cell[2].min(x1));
            if left >= right || cell[1] >= y1 || cell[3] <= y0 {
                return Cell::Even(0);
            }
            Self::cell_by_rows(cell, |y, row| {
                if (y0..y1).contains(&y) {
                    let from = (y - y0) as usize * across + (left - x0) as usize;
                    let count = (right - left) as usize;
                    row[(left - cell[0]) as usize..][..count]
                        .copy_from_slice(&part[from..from + count]);
                }
            })
        })
    }

    /// The selection of a picture `width` by `height` that covers each
    /// pixel (`x`, `y`) of `runs` as `cover` says, and nothing else. The
    /// runs lie in the picture and go from its top left on.
    #[must_use]
    pub fn from_runs(
        width: u32,
        height: u32,
        runs: &[Run],
        cover: impl Fn(u32, u32) -> u8 + Sync,
    ) -> Self {
        debug_assert!(runs.is_sorted_by_key(|run| (run.y, run.x0)));
        Self::made(width, height, |[x0, y0, x1, y1]| {
            let first = runs.partition_point(|run| run.y < y0);
            let mut rest = &runs[first..];
            if rest.first().is_none_or(|run| run.y >= y1) {
                return Cell::Even(0);
            }
            Self::cell_by_rows([x0, y0, x1, y1], |y, row| {
                let (line, after) = rest.split_at(rest.partition_point(|run| run.y <= y));
                rest = after;
                let touched = &line[line.partition_point(|run| run.x1 <= x0)..];
                for run in touched.iter().take_while(|run| run.x0 < x1) {
                    for x in run.x0.max(x0)..run.x1.min(x1) {
                        row[(x - x0) as usize] = cover(x, y);
                    }
                }
            })
        })
    }

    /// Width and height.
    #[must_use]
    pub fn size(&self) -> [u32; 2] {
        [self.width, self.height]
    }

    /// Coverage at a pixel, 0 to 255 (0 outside the picture).
    #[must_use]
    pub fn value(&self, x: u32, y: u32) -> u8 {
        if x >= self.width || y >= self.height {
            return 0;
        }
        let index = (y / SIDE) as usize * self.columns() + (x / SIDE) as usize;
        self.cells[index].at(x % SIDE, y % SIDE)
    }

    /// Coverage at a pixel, 0 to 1 (0 outside the picture).
    #[must_use]
    pub fn at(&self, x: u32, y: u32) -> f32 {
        f32::from(self.value(x, y)) / 255.0
    }

    /// `true` if nothing is selected.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.cells.iter().all(|cell| *cell == Cell::Even(0))
    }

    /// The selected area's bounds `[x0, y0, x1, y1]`, if any.
    #[must_use]
    pub fn bounds(&self) -> Option<[u32; 4]> {
        *self.bounds.get_or_init(|| {
            let mut out: Option<[u32; 4]> = None;
            for (index, cell) in self.cells.iter().enumerate() {
                let [x0, y0, x1, y1] = Self::rect_of(index, self.width, self.height);
                let known =
                    out.is_some_and(|b| b[0] <= x0 && b[1] <= y0 && b[2] >= x1 && b[3] >= y1);
                if known {
                    continue;
                }
                let found = match cell {
                    Cell::Even(0) => continue,
                    Cell::Even(_) => [x0, y0, x1, y1],
                    Cell::Mixed(pixels) => {
                        let mut found = [x1, y1, x0, y0];
                        for (y, row) in (y0..y1).zip(pixels.as_chunks::<WIDE>().0) {
                            let Some(first) = row.iter().position(|&v| v > 0) else {
                                continue;
                            };
                            let last = row.iter().rposition(|&v| v > 0).unwrap_or(first);
                            found[0] = found[0].min(x0 + first as u32);
                            found[1] = found[1].min(y);
                            found[2] = found[2].max(x0 + last as u32 + 1);
                            found[3] = y + 1;
                        }
                        found
                    }
                };
                out = Some(out.map_or(found, |b| {
                    [
                        b[0].min(found[0]),
                        b[1].min(found[1]),
                        b[2].max(found[2]),
                        b[3].max(found[3]),
                    ]
                }));
            }
            out
        })
    }

    /// The coverage of the pixels `[x0, y0, x1, y1]`, one byte a pixel,
    /// row by row; 0 past the picture's edge.
    #[must_use]
    pub fn part(&self, [x0, y0, x1, y1]: [i64; 4]) -> Vec<u8> {
        let (across, down) = ((x1 - x0).max(0) as usize, (y1 - y0).max(0) as usize);
        let mut out = vec![0; across * down];
        let held = |v: i64, most: u32| v.clamp(0, i64::from(most)) as u32;
        let (left, right) = (held(x0, self.width), held(x1, self.width));
        let (top, bottom) = (held(y0, self.height), held(y1, self.height));
        if left >= right || top >= bottom {
            return out;
        }
        let columns = self.columns();
        for row in top / SIDE..=(bottom - 1) / SIDE {
            for column in left / SIDE..=(right - 1) / SIDE {
                let cell = &self.cells[row as usize * columns + column as usize];
                if *cell == Cell::Even(0) {
                    continue;
                }
                let (cx, cy) = (column * SIDE, row * SIDE);
                let (from, to) = (left.max(cx), right.min(cx + SIDE));
                for y in top.max(cy)..bottom.min(cy + SIDE) {
                    let at =
                        (i64::from(y) - y0) as usize * across + (i64::from(from) - x0) as usize;
                    let line = &mut out[at..at + (to - from) as usize];
                    match cell {
                        Cell::Even(value) => line.fill(*value),
                        Cell::Mixed(pixels) => {
                            let at = ((y - cy) * SIDE + (from - cx)) as usize;
                            line.copy_from_slice(&pixels[at..at + line.len()]);
                        }
                    }
                }
            }
        }
        out
    }

    /// The coverage of the whole picture, one byte a pixel, row by row:
    /// as large as the picture, so [`Self::part`] is better wherever a
    /// part will do.
    #[must_use]
    pub fn mask(&self) -> Vec<u8> {
        self.part([0, 0, i64::from(self.width), i64::from(self.height)])
    }

    /// The coverage of every pixel in `[x0, y0, x1, y1]` where the tiles
    /// tell that it is the same one, without looking at a pixel.
    #[must_use]
    pub fn even_over(&self, [x0, y0, x1, y1]: [i64; 4]) -> Option<u8> {
        let (w, h) = (i64::from(self.width), i64::from(self.height));
        let (left, right) = (x0.clamp(0, w), x1.clamp(0, w));
        let (top, bottom) = (y0.clamp(0, h), y1.clamp(0, h));
        if left >= right || top >= bottom {
            return Some(0);
        }
        // Past the edge nothing is selected.
        let mut all = (x0 < 0 || y0 < 0 || x1 > w || y1 > h).then_some(0);
        let side = i64::from(SIDE);
        for row in top / side..=(bottom - 1) / side {
            for column in left / side..=(right - 1) / side {
                let Cell::Even(value) = self.cells[row as usize * self.columns() + column as usize]
                else {
                    return None;
                };
                if *all.get_or_insert(value) != value {
                    return None;
                }
            }
        }
        all
    }

    /// How many bytes it takes.
    #[must_use]
    pub fn kept_bytes(&self) -> usize {
        let mixed = |cell: &&Cell| matches!(cell, Cell::Mixed(_));
        self.cells.len() * size_of::<Cell>() + self.cells.iter().filter(mixed).count() * AREA
    }

    /// Keeps of each pixel only the share of it that `other`, another
    /// selection of the same picture, has selected.
    pub fn hold_to(&mut self, other: &Self) {
        self.mix(
            other,
            |old, new| match (old, new) {
                (_, Cell::Even(255)) | (Cell::Even(0), _) => Some(old.clone()),
                (_, Cell::Even(0)) | (Cell::Even(255), _) => Some(new.clone()),
                _ => None,
            },
            held,
        );
    }

    /// Takes out of `mask`, one byte for each pixel of the picture, what
    /// is not selected.
    pub fn hold(&self, mask: &mut [u8]) {
        let width = self.width as usize;
        if width == 0 || mask.len() != width * self.height as usize {
            return;
        }
        let columns = self.columns();
        for (row, band) in mask.chunks_mut(width * WIDE).enumerate() {
            let cells = &self.cells[row * columns..(row + 1) * columns];
            for (y, line) in band.chunks_mut(width).enumerate() {
                for (cell, values) in cells.iter().zip(line.chunks_mut(WIDE)) {
                    match cell {
                        Cell::Even(255) => {}
                        Cell::Even(0) => values.fill(0),
                        cell => {
                            for (x, value) in values.iter_mut().enumerate() {
                                *value = held(*value, cell.at(x as u32, y as u32));
                            }
                        }
                    }
                }
            }
        }
    }

    /// The selection as a layer mask: gray pixels as bright as they are
    /// selected.
    ///
    /// # Errors
    /// If a raster cannot be that large.
    pub fn gray(&self) -> Result<RasterTile2D, CoreError> {
        self.laid(PixelFormat::Gray8, |value| [value])
    }

    /// The selection as a picture: `rgb` as opaque as it is selected.
    ///
    /// # Errors
    /// If a raster cannot be that large.
    pub fn painted(&self, [r, g, b]: [u8; 3]) -> Result<RasterTile2D, CoreError> {
        self.laid(PixelFormat::Rgba8, |value| [r, g, b, value])
    }

    /// A raster of `format` with `pixel(coverage)` where anything is
    /// selected.
    fn laid<const N: usize>(
        &self,
        format: PixelFormat,
        pixel: impl Fn(u8) -> [u8; N],
    ) -> Result<RasterTile2D, CoreError> {
        let mut raster = RasterTile2D::blank(self.width, self.height, format)?;
        let mut bytes = self.bounds().and_then(|area| raster.bytes_mut_in(area));
        for (index, cell) in self.cells.iter().enumerate() {
            let Some(bytes) = bytes.as_deref_mut().filter(|_| *cell != Cell::Even(0)) else {
                continue;
            };
            let [x0, y0, x1, y1] = Self::rect_of(index, self.width, self.height);
            for y in y0..y1 {
                let from = (y as usize * self.width as usize + x0 as usize) * N;
                let row = &mut bytes[from..from + (x1 - x0) as usize * N];
                for (x, out) in row.as_chunks_mut::<N>().0.iter_mut().enumerate() {
                    *out = pixel(cell.at(x as u32, y - y0));
                }
            }
        }
        Ok(raster)
    }

    /// The selection with its edge softened as `level` says.
    #[must_use]
    pub fn softened(&self, level: crate::brush::AntiAlias) -> Self {
        let reach = crate::fill::softens(level);
        if reach == 0 {
            return self.clone();
        }
        self.near(reach, |part, [width, height]| {
            crate::fill::antialias(&part, width, height, level)
        })
    }

    /// The selection grown by `by` pixels all round, with round corners
    /// (Expand Selected Area).
    #[must_use]
    pub fn expanded(&self, by: f32) -> Self {
        let Some(bounds) = self.bounds() else {
            return self.clone();
        };
        let rect = around(bounds, by, self.size());
        let edge = crate::effects::Edge::build(
            |x, y| match (u32::try_from(x), u32::try_from(y)) {
                (Ok(x), Ok(y)) => self.at(x, y),
                _ => 0.0,
            },
            rect,
            by.max(0.0),
        );
        self.where_most(rect, |x, y| (edge.at(x, y) * 255.0).round() as u8)
    }

    /// This selection, or `other` in the pixels `rect` where that is more.
    fn where_most(&self, rect: [u32; 4], other: impl Fn(u32, u32) -> u8) -> Self {
        let [x0, y0, x1, y1] = rect;
        let part: Vec<u8> = (y0..y1)
            .flat_map(|y| (x0..x1).map(move |x| (x, y)))
            .map(|(x, y)| other(x, y))
            .collect();
        let mut out = self.clone();
        out.apply(
            &Self::from_part(self.width, self.height, rect, &part),
            Op::Add,
        );
        out
    }

    /// The selection grown by `by` pixels with square corners (Expand
    /// Selected Area with the square expansion type): each pixel takes
    /// the most coverage of the square `by` pixels round it.
    #[must_use]
    pub fn expanded_square(&self, by: f32) -> Self {
        let reach = by.max(0.0).round() as usize;
        let Some(bounds) = self.bounds().filter(|_| reach > 0) else {
            return self.clone();
        };
        let rect = around(bounds, reach as f32, self.size());
        let (width, height) = ((rect[2] - rect[0]) as usize, (rect[3] - rect[1]) as usize);
        let part = self.part(rect.map(i64::from));
        let across = super::widest(&part, height, width, [width, 1], reach);
        let part = super::widest(&across, width, height, [1, width], reach);
        Self::from_part(self.width, self.height, rect, &part)
    }

    /// The selection drawn in by `by` pixels all round (Shrink Selected
    /// Area).
    #[must_use]
    pub fn shrunk(&self, by: f32) -> Self {
        let Some(rect) = self.bounds() else {
            return self.clone();
        };
        // What is not selected grows in, from past the edge too.
        let edge = crate::effects::Edge::build(
            |x, y| match (u32::try_from(x), u32::try_from(y)) {
                (Ok(x), Ok(y)) => f32::from(255 - self.value(x, y)) / 255.0,
                _ => 1.0,
            },
            rect,
            by.max(0.0),
        );
        let mut part = self.part(rect.map(i64::from));
        let pixels = (rect[1]..rect[3]).flat_map(|y| (rect[0]..rect[2]).map(move |x| (x, y)));
        for (value, (x, y)) in part.iter_mut().zip(pixels) {
            let gone = (edge.at(x, y) * 255.0).round() as u8;
            *value = (*value).min(255 - gone);
        }
        Self::from_part(self.width, self.height, rect, &part)
    }

    /// The selection's border softened over `radius` pixels (Blur Border):
    /// three box blurs, as near a gaussian as needs be.
    #[must_use]
    pub fn blurred(&self, radius: f32) -> Self {
        let r = (radius / 1.7).round().max(1.0) as usize;
        let Some(bounds) = self.bounds() else {
            return self.clone();
        };
        let rect = around(bounds, 3.0 * r as f32, self.size());
        let (w, h) = ((rect[2] - rect[0]) as usize, (rect[3] - rect[1]) as usize);
        let part = self.part(rect.map(i64::from));
        let mut values: Vec<f32> = part.iter().map(|value| f32::from(*value)).collect();
        let mut line = Vec::new();
        for _ in 0..3 {
            for (count, stride, step) in [(h, w, 1_usize), (w, 1, w)] {
                let length = if step == 1 { w } else { h };
                for lane in 0..count {
                    let start = lane * stride;
                    line.clear();
                    line.extend((0..length).map(|i| values[start + i * step]));
                    let mut sum: f32 = line.iter().take(r + 1).sum::<f32>() + line[0] * r as f32;
                    for i in 0..length {
                        values[start + i * step] = sum / (2 * r + 1) as f32;
                        let add = line[(i + r + 1).min(length - 1)];
                        let drop = line[i.saturating_sub(r)];
                        sum += add - drop;
                    }
                }
            }
        }
        let part: Vec<u8> = values
            .iter()
            .map(|value| value.round().clamp(0.0, 255.0) as u8)
            .collect();
        Self::from_part(self.width, self.height, rect, &part)
    }

    /// Changes the pixels `[x0, y0, x1, y1]` of the picture one by one:
    /// `change(x, y, value)` gives what each covers from now on.
    fn change(&mut self, [x0, y0, x1, y1]: [u32; 4], change: impl Fn(u32, u32, u8) -> u8) {
        let (x1, y1) = (x1.min(self.width), y1.min(self.height));
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        self.bounds = OnceLock::new();
        let columns = self.columns();
        for row in y0 / SIDE..=(y1 - 1) / SIDE {
            for column in x0 / SIDE..=(x1 - 1) / SIDE {
                let index = row as usize * columns + column as usize;
                let [cx, cy, right, bottom] = Self::rect_of(index, self.width, self.height);
                let inner = [(right - cx) as usize, (bottom - cy) as usize];
                let mut pixels = self.cells[index].pixels(inner);
                for y in y0.max(cy)..y1.min(bottom) {
                    for x in x0.max(cx)..x1.min(right) {
                        let value = &mut pixels[((y - cy) * SIDE + x - cx) as usize];
                        *value = change(x, y, *value);
                    }
                }
                self.cells[index] = Cell::of(&pixels, inner);
            }
        }
    }

    /// Paints a soft-edged disc into the selection, or out of it (the
    /// Selection pen and Erase selection).
    pub fn disc(&mut self, center: [f32; 2], radius: f32, add: bool) {
        self.dab(center, radius, 1.0, 1.0, add);
    }

    /// Paints a dab of the Selection pen into the selection, or out of it
    /// (Erase selection): full in the middle as far out as the share
    /// `hardness` of `radius` says, then falling off softly to the rim,
    /// and at most the share `density` selected (both 0 to 1). A hard dab
    /// at full density is [`Self::disc`].
    pub fn dab(&mut self, center: [f32; 2], radius: f32, hardness: f32, density: f32, add: bool) {
        let hardness = hardness.clamp(0.0, 1.0);
        let density = density.clamp(0.0, 1.0);
        let hard = hardness >= 1.0 && density >= 1.0;
        let reach = radius + 1.0;
        let clamp = |value: f32, top: u32| (value.max(0.0) as u32).min(top);
        let rect = [
            clamp(center[0] - reach, self.width),
            clamp(center[1] - reach, self.height),
            clamp(center[0] + reach + 1.0, self.width),
            clamp(center[1] + reach + 1.0, self.height),
        ];
        let inner = radius * hardness;
        self.change(rect, |x, y, old| {
            let away = (x as f32 + 0.5 - center[0]).hypot(y as f32 + 0.5 - center[1]);
            let edge = (radius - away + 0.5).clamp(0.0, 1.0);
            let cover = if hard {
                (edge * 255.0).round() as u8
            } else {
                let fall = if away <= inner {
                    1.0
                } else {
                    let t = ((away - inner) / (radius - inner).max(0.5)).clamp(0.0, 1.0);
                    1.0 - t * t * (3.0 - 2.0 * t)
                };
                (edge * fall * density * 255.0).round() as u8
            };
            if add {
                old.max(cover)
            } else {
                without(old, cover)
            }
        });
    }

    /// Selects the whole pixels of `tip`, its first column and row at
    /// `at`, or takes them out of the selection.
    pub fn stamp(&mut self, tip: &sue_brush::pixel::PixelMask, at: [i32; 2], add: bool) {
        let end = |from: i32, limit: u32| from.saturating_add(tip.size()).clamp(0, limit as i32);
        let rect = [
            at[0].max(0) as u32,
            at[1].max(0) as u32,
            end(at[0], self.width) as u32,
            end(at[1], self.height) as u32,
        ];
        self.change(rect, |x, y, old| {
            let inside = tip
                .row(y as i32 - at[1])
                .is_some_and(|(from, to)| (from..to).contains(&(x as i32 - at[0])));
            match inside {
                true if add => 255,
                true => 0,
                false => old,
            }
        });
    }

    /// The pixels of `pixels` (RGBA8, `width` by `height`) within
    /// `tolerance` (0 to 1) of `color` (Select Color Gamut).
    #[must_use]
    pub fn of_color(
        pixels: &[u8],
        width: u32,
        height: u32,
        color: [u8; 3],
        tolerance: f32,
    ) -> Self {
        let limit = (tolerance.clamp(0.0, 1.0) * 255.0).round() as i32;
        Self::made(width, height, |rect| {
            Self::cell_by_rows(rect, |y, row| {
                let from = (y as usize * width as usize + rect[0] as usize) * 4;
                let line = pixels.get(from..from + row.len() * 4).unwrap_or_default();
                for (value, pixel) in row.iter_mut().zip(line.as_chunks::<4>().0) {
                    let near =
                        |c: usize| (i32::from(pixel[c]) - i32::from(color[c])).abs() <= limit;
                    if pixel[3] > 0 && (0..3).all(near) {
                        *value = 255;
                    }
                }
            })
        })
    }

    /// Selects everything that was not, and the other way round.
    pub fn invert(&mut self) {
        let mut all = Self::all(self.width, self.height);
        all.apply(self, Op::Subtract);
        *self = all;
    }

    /// Combines another selection of the same picture into this one.
    pub fn apply(&mut self, other: &Self, op: Op) {
        let whole = |old: &Cell, new: &Cell| match (op, old, new) {
            (Op::Replace, ..)
            | (Op::Add, Cell::Even(0), _)
            | (Op::Add, _, Cell::Even(255))
            | (Op::Intersect, Cell::Even(255), _)
            | (Op::Intersect, _, Cell::Even(0)) => Some(new.clone()),
            (Op::Add | Op::Subtract, _, Cell::Even(0))
            | (Op::Add, Cell::Even(255), _)
            | (Op::Intersect, _, Cell::Even(255))
            | (Op::Subtract | Op::Intersect, Cell::Even(0), _) => Some(old.clone()),
            (Op::Subtract, _, Cell::Even(255)) => Some(Cell::Even(0)),
            _ => None,
        };
        self.mix(other, whole, |old, new| match op {
            Op::Replace => new,
            Op::Add => old.max(new),
            Op::Subtract => without(old, new),
            Op::Intersect => old.min(new),
        });
    }

    /// Mixes another selection of the same picture into this one: `whole`
    /// says what becomes of a tile where that is known without looking at
    /// its pixels, `each` what becomes of a pixel.
    fn mix(
        &mut self,
        other: &Self,
        whole: impl Fn(&Cell, &Cell) -> Option<Cell>,
        each: impl Fn(u8, u8) -> u8,
    ) {
        if other.size() != self.size() {
            return;
        }
        self.bounds = OnceLock::new();
        let (width, height) = (self.width, self.height);
        for (index, (cell, new)) in self.cells.iter_mut().zip(&other.cells).enumerate() {
            if let Some(known) = whole(cell, new) {
                *cell = known;
                continue;
            }
            let [x0, y0, x1, y1] = Self::rect_of(index, width, height);
            let inner = [(x1 - x0) as usize, (y1 - y0) as usize];
            let mut pixels = cell.pixels(inner);
            for (value, new) in pixels.iter_mut().zip(new.pixels(inner)) {
                *value = each(*value, new);
            }
            *cell = Cell::of(&pixels, inner);
        }
    }

    /// Combines a ready mask (one byte per pixel) into the selection.
    pub fn apply_mask(&mut self, mask: &[u8], op: Op) {
        if let Some(shape) = Self::from_mask(self.width, self.height, mask) {
            self.apply(&shape, op);
        }
    }

    /// The selection as seen from a layer whose pixels start at `offset`
    /// in the picture: pixel `(x, y)` of the result is picture pixel
    /// `(x + offset.x, y + offset.y)`.
    #[must_use]
    pub fn shifted(&self, offset: [i64; 2]) -> Self {
        self.placed(offset.map(|v| -v), self.size())
    }

    /// The selection laid with its corner at `at` on a picture of `size`:
    /// what a layer that lies there covers of it.
    #[must_use]
    pub fn placed(&self, at: [i64; 2], size: [u32; 2]) -> Self {
        if at == [0, 0] && size == self.size() {
            return self.clone();
        }
        Self::made(size[0], size[1], |rect| {
            let [x0, y0, x1, y1] = rect.map(i64::from);
            let from = [x0 - at[0], y0 - at[1], x1 - at[0], y1 - at[1]];
            if let Some(value) = self.even_over(from) {
                return Cell::Even(value);
            }
            let part = self.part(from);
            let mut rows = part.chunks((x1 - x0) as usize);
            Self::cell_by_rows(rect, |_, row| {
                if let Some(line) = rows.next() {
                    row.copy_from_slice(line);
                }
            })
        })
    }

    /// The selection once what it covers went the way of a piece that lay
    /// in `from` (`[x0, y0, x1, y1]`): where `to` puts it.
    #[must_use]
    pub fn sent(&self, from: [i64; 4], to: &Placement) -> Self {
        let size = [from[2] - from[0], from[3] - from[1]].map(|side| side.max(0) as u32);
        let corner = [from[0], from[1]].map(|v| v as f32);
        match to {
            Placement::Quad(quad) => {
                if let Some([x, y]) = transform::straight_move(quad, size) {
                    let by = [x - from[0], y - from[1]];
                    return self.placed(by, self.size());
                }
                let Some(back) = transform::PieceLookup::new(quad, size) else {
                    return Self::new(self.width, self.height);
                };
                Self::made(self.width, self.height, |rect| {
                    let at = |x: f32, y: f32| {
                        let [x, y] = back.from(x, y)?;
                        Some([x + corner[0], y + corner[1]])
                    };
                    self.even_through(rect, at).unwrap_or_else(|| {
                        Self::cell_by_rows(rect, |y, row| {
                            for (x, value) in (rect[0]..).zip(row) {
                                *value = at(x as f32 + 0.5, y as f32 + 0.5)
                                    .map_or(0, |[x, y]| self.between(x, y));
                            }
                        })
                    })
                })
            }
            Placement::Bend(faces) => Self::made(self.width, self.height, |rect| {
                let size = [rect[2] - rect[0], rect[3] - rect[1]];
                let here = transform::faces_over(faces, rect);
                if here.is_empty() {
                    return Cell::Even(0);
                }
                let mut bent = vec![0_u8; size[0] as usize * size[1] as usize * 4];
                warp::draw_bend_with((&mut bent, size), &here, false, |x, y| {
                    [255, 255, 255, self.between(x + corner[0], y + corner[1])]
                });
                let mut rows = bent.chunks(size[0] as usize * 4);
                Self::cell_by_rows(rect, |_, row| {
                    for (value, [.., alpha]) in row
                        .iter_mut()
                        .zip(rows.next().unwrap_or_default().as_chunks::<4>().0)
                    {
                        *value = *alpha;
                    }
                })
            }),
        }
    }

    /// The tile `rect` of a selection whose pixels lie where `at` says in
    /// this one, when that is all of one coverage. `at` keeps lines
    /// straight, so the tile's corners hold all of it.
    fn even_through(
        &self,
        rect: [u32; 4],
        at: impl Fn(f32, f32) -> Option<[f32; 2]>,
    ) -> Option<Cell> {
        let [x0, y0, x1, y1] = rect.map(|v| v as f32);
        let mut round = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
        for (x, y) in [(x0, y0), (x1, y0), (x0, y1), (x1, y1)] {
            let [x, y] = at(x, y)?;
            round = [
                round[0].min(x),
                round[1].min(y),
                round[2].max(x),
                round[3].max(y),
            ];
        }
        let [x0, y0] = [round[0], round[1]].map(|v| v.floor() as i64 - 1);
        let [x1, y1] = [round[2], round[3]].map(|v| v.ceil() as i64 + 1);
        self.even_over([x0, y0, x1, y1]).map(Cell::Even)
    }

    /// The coverage at `x`, `y` between the pixels round it (centres at
    /// halves).
    fn between(&self, x: f32, y: f32) -> u8 {
        let (x, y) = (x - 0.5, y - 0.5);
        let (left, top) = (x.floor(), y.floor());
        let value = |x: f32, y: f32| {
            if x < 0.0 || y < 0.0 {
                return 0.0;
            }
            f32::from(self.value(x as u32, y as u32))
        };
        let (right, down) = (x - left, y - top);
        let row = |y: f32| value(left, y) * (1.0 - right) + value(left + 1.0, y) * right;
        (row(top) * (1.0 - down) + row(top + 1.0) * down).round() as u8
    }

    /// A rectangle `[x0, y0, x1, y1]` (end exclusive).
    pub fn rect(&mut self, [x0, y0, x1, y1]: [u32; 4], op: Op) {
        let shape = Self::made(self.width, self.height, |cell| {
            let (left, right) = (cell[0].max(x0), cell[2].min(x1));
            if left >= right || cell[1] >= y1 || cell[3] <= y0 {
                return Cell::Even(0);
            }
            if [left, right] == [cell[0], cell[2]] && cell[1] >= y0 && cell[3] <= y1 {
                return Cell::Even(255);
            }
            Self::cell_by_rows(cell, |y, row| {
                if y >= y0 && y < y1 {
                    row[(left - cell[0]) as usize..(right - cell[0]) as usize].fill(255);
                }
            })
        });
        self.apply(&shape, op);
    }

    /// The ellipse inside `[x0, y0, x1, y1]`, with a soft one-pixel rim.
    pub fn ellipse(&mut self, [x0, y0, x1, y1]: [f32; 4], op: Op) {
        let (cx, cy) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
        let (rx, ry) = (((x1 - x0) / 2.0).abs(), ((y1 - y0) / 2.0).abs());
        // Distance past the rim in pixels, roughly, at `(x, y)`.
        let past = |x: f32, y: f32| {
            let (dx, dy) = ((x - cx) / rx, (y - cy) / ry);
            ((dx * dx + dy * dy).sqrt() - 1.0) * rx.min(ry)
        };
        let shape = Self::made(self.width, self.height, |rect| {
            if rx < 0.5 || ry < 0.5 {
                return Cell::Even(0);
            }
            // The first and last pixel centers of the tile. An ellipse has
            // no dents: with all four corners in it the tile is, and it is
            // out of it when its nearest point is.
            let [left, top] = [rect[0], rect[1]].map(|v| v as f32 + 0.5);
            let [right, bottom] = [rect[2], rect[3]].map(|v| v as f32 - 0.5);
            let near = past(cx.clamp(left, right), cy.clamp(top, bottom));
            if near > 0.75 {
                return Cell::Even(0);
            }
            let corners = [(left, top), (right, top), (left, bottom), (right, bottom)];
            if corners.iter().all(|&(x, y)| past(x, y) < -0.75) {
                return Cell::Even(255);
            }
            Self::cell_by_rows(rect, |y, row| {
                for (x, value) in (rect[0]..).zip(row) {
                    let past = past(x as f32 + 0.5, y as f32 + 0.5);
                    *value = ((0.5 - past).clamp(0.0, 1.0) * 255.0).round() as u8;
                }
            })
        });
        self.apply(&shape, op);
    }

    /// The inside of a closed polygon (even-odd rule).
    pub fn polygon(&mut self, points: &[[f32; 2]], op: Op) {
        let spans = self.spans(points);
        let shape = Self::made(self.width, self.height, |rect| {
            let rows = &spans[rect[1] as usize..rect[3] as usize];
            if rows.iter().all(Vec::is_empty) {
                return Cell::Even(0);
            }
            Self::cell_by_rows(rect, |y, row| {
                let spans = &spans[y as usize];
                let first = spans.partition_point(|span| span[1] <= rect[0]);
                for span in &spans[first..] {
                    if span[0] >= rect[2] {
                        break;
                    }
                    let (from, to) = (span[0].max(rect[0]), span[1].min(rect[2]));
                    row[(from - rect[0]) as usize..(to - rect[0]) as usize].fill(255);
                }
            })
        });
        self.apply(&shape, op);
    }

    /// For each row of the picture the columns `[from, to)` inside the
    /// closed polygon `points`, from the left.
    fn spans(&self, points: &[[f32; 2]]) -> Vec<Vec<[u32; 2]>> {
        let mut crossings: Vec<Vec<f32>> = vec![Vec::new(); self.height as usize];
        if points.len() >= 3 {
            for (index, a) in points.iter().enumerate() {
                let b = points[(index + 1) % points.len()];
                let held = |v: f32| v.clamp(0.0, self.height as f32) as usize;
                let (from, to) = (held(a[1].min(b[1]) - 1.0), held(a[1].max(b[1]) + 1.0));
                for (y, row) in (from..to).zip(&mut crossings[from..to]) {
                    let sample = y as f32 + 0.5;
                    if (a[1] <= sample) != (b[1] <= sample) {
                        let t = (sample - a[1]) / (b[1] - a[1]);
                        row.push(a[0] + (b[0] - a[0]) * t);
                    }
                }
            }
        }
        let width = self.width;
        let spans = |mut row: Vec<f32>| {
            row.sort_by(f32::total_cmp);
            let pairs = row.as_chunks::<2>().0.iter();
            pairs
                .map(|pair| {
                    let from = (pair[0] - 0.5).ceil().max(0.0) as u32;
                    let to = ((pair[1] - 0.5).floor() + 1.0).clamp(0.0, width as f32) as u32;
                    [from, to]
                })
                .filter(|[from, to]| from < to)
                .collect()
        };
        crossings.into_iter().map(spans).collect()
    }

    /// The outline between selected and unselected pixels, as segments in
    /// picture pixels (for drawing marching ants): the level ones from the
    /// top, then the upright ones from the left, each as long as it runs.
    #[must_use]
    pub fn edges(&self) -> Vec<[[f32; 2]; 2]> {
        let columns = self.columns();
        let rows = self.height.div_ceil(SIDE) as usize;
        let cell = |column: usize, row: usize| &self.cells[row * columns + column];
        let mut segments = Vec::new();
        let mut level = |line: u32, [from, to]: [u32; 2]| {
            segments.push([[from, line], [to, line]].map(|at| at.map(|v| v as f32)));
        };
        Self::lines(
            [self.height, self.width],
            [rows, columns],
            |line, along, i, j| cell(along, line).at(j, i),
            |line, along| matches!(cell(along, line), Cell::Mixed(_)),
            &mut level,
        );
        let mut upright = |line: u32, [from, to]: [u32; 2]| {
            segments.push([[line, from], [line, to]].map(|at| at.map(|v| v as f32)));
        };
        Self::lines(
            [self.width, self.height],
            [columns, rows],
            |line, along, i, j| cell(line, along).at(i, j),
            |line, along| matches!(cell(line, along), Cell::Mixed(_)),
            &mut upright,
        );
        segments
    }

    /// Runs `found(line, [from, to])` for every stretch where what is
    /// selected changes across the lines between pixels, one way: `size`
    /// is how many lines of pixels there are and how long they are,
    /// `tiles` the same in tiles. `value(line tile, tile along, line in
    /// it, pixel along in it)` gives a pixel, `mixed(line tile, tile
    /// along)` tells whether a tile has more than one value.
    fn lines(
        size: [u32; 2],
        tiles: [usize; 2],
        value: impl Fn(usize, usize, u32, u32) -> u8,
        mixed: impl Fn(usize, usize) -> bool,
        found: &mut impl FnMut(u32, [u32; 2]),
    ) {
        let edged: Vec<Vec<usize>> = (0..tiles[0])
            .map(|line| (0..tiles[1]).filter(|&along| mixed(line, along)).collect())
            .collect();
        let all: Vec<usize> = (0..tiles[1]).collect();
        for line in 0..=size[0] {
            let before = line.checked_sub(1).map(|at| (at / SIDE, at % SIDE));
            let after = (line < size[0]).then_some((line / SIDE, line % SIDE));
            // Within a row of tiles only those with an edge matter.
            let look = match (before, after) {
                (Some((a, _)), Some((b, _))) if a == b => &edged[a as usize],
                _ => &all,
            };
            let mut start: Option<u32> = None;
            let mut mark = |at: u32, edge: bool| match (edge, start) {
                (true, None) => start = Some(at),
                (false, Some(from)) => {
                    found(line, [from, at]);
                    start = None;
                }
                _ => {}
            };
            let mut reached = 0;
            for &along in look {
                let from = along as u32 * SIDE;
                if from != reached {
                    mark(reached, false);
                }
                let inside = |side: Option<(u32, u32)>, at: u32| {
                    side.is_some_and(|(tile, i)| value(tile as usize, along, i, at) >= 128)
                };
                let to = (from + SIDE).min(size[1]);
                let is_mixed = |side: Option<(u32, u32)>| {
                    side.is_some_and(|(tile, _)| mixed(tile as usize, along))
                };
                if is_mixed(before) || is_mixed(after) {
                    for at in from..to {
                        let i = at - from;
                        mark(at, inside(before, i) != inside(after, i));
                    }
                } else {
                    mark(from, inside(before, 0) != inside(after, 0));
                }
                reached = to;
            }
            mark(reached, false);
        }
    }
}

/// The share `cover` of coverage `value`.
fn held(value: u8, cover: u8) -> u8 {
    (f32::from(value) * (f32::from(cover) / 255.0)).round() as u8
}

/// Coverage `old` with `gone` taken out of it.
fn without(old: u8, gone: u8) -> u8 {
    ((u16::from(old) * (255 - u16::from(gone)) + 127) / 255) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runs_cover_what_they_say() {
        let run = |y, x0, x1| Run { y, x0, x1 };
        let (w, h) = (150, 130);
        let runs = [
            run(0, 0, 1),
            run(3, 60, 70),
            run(3, 72, 73),
            run(64, 10, 150),
            run(129, 149, 150),
        ];
        let made = Selection::from_runs(w, h, &runs, |x, _| if x == 65 { 9 } else { 255 });
        for (x, y) in (0..h).flat_map(|y| (0..w).map(move |x| (x, y))) {
            let held = runs.iter().any(|r| r.y == y && (r.x0..r.x1).contains(&x));
            let cover = if !held {
                0
            } else if x == 65 {
                9
            } else {
                255
            };
            assert_eq!(made.value(x, y), cover, "{x} {y}");
        }
        assert_eq!(Selection::from_runs(w, h, &[], |_, _| 1).bounds(), None);
    }

    /// Numbers that jump about, the same ones each time.
    struct Jump(u64);

    impl Jump {
        fn next(&mut self, below: u32) -> u32 {
            self.0 = self
                .0
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1);
            ((self.0 >> 33) as u32) % below
        }
    }

    const SIZE: [u32; 2] = [203, 131];

    /// Three overlapping shapes on a picture that ends within a tile.
    fn mixed(jump: &mut Jump) -> Selection {
        let mut out = Selection::new(SIZE[0], SIZE[1]);
        for op in [Op::Replace, Op::Add, Op::Subtract] {
            let at = |jump: &mut Jump| [jump.next(SIZE[0]) as f32, jump.next(SIZE[1]) as f32];
            match jump.next(3) {
                0 => {
                    let ([x, y], [w, h]) = (at(jump), at(jump));
                    out.rect([x as u32, y as u32, (x + w) as u32, (y + h) as u32], op);
                }
                1 => {
                    let ([x, y], [w, h]) = (at(jump), at(jump));
                    out.ellipse([x - 20.0, y - 20.0, x + w, y + h], op);
                }
                _ => {
                    let points: Vec<[f32; 2]> = (0..7).map(|_| at(jump)).collect();
                    out.polygon(&points, op);
                }
            }
        }
        out
    }

    /// The canonical form holds, so equal selections compare equal.
    fn assert_canonical(selection: &Selection) {
        let again = Selection::from_mask(SIZE[0], SIZE[1], selection.mask()).expect("the size");
        assert!(*selection == again, "a tile is kept in another way");
        assert_eq!(selection.bounds(), again.bounds());
    }

    #[test]
    fn shapes_and_their_mixtures_are_what_every_pixel_says() {
        let mut jump = Jump(7);
        for _ in 0..60 {
            let (a, b) = (mixed(&mut jump), mixed(&mut jump));
            assert_canonical(&a);
            let (ma, mb) = (a.mask(), b.mask());
            for op in Op::ALL {
                let mut both = a.clone();
                both.apply(&b, op);
                let each: Vec<u8> = ma
                    .iter()
                    .zip(&mb)
                    .map(|(&old, &new)| match op {
                        Op::Replace => new,
                        Op::Add => old.max(new),
                        Op::Subtract => without(old, new),
                        Op::Intersect => old.min(new),
                    })
                    .collect();
                assert!(both.mask() == each, "{op:?}");
                assert_canonical(&both);
            }
            let mut turned = a.clone();
            turned.invert();
            assert!(turned.mask().iter().zip(&ma).all(|(&t, &v)| t == 255 - v));
            assert_canonical(&turned);
        }
    }

    #[test]
    fn a_part_and_a_moved_selection_read_past_the_edge_as_nothing() {
        let mut jump = Jump(23);
        for _ in 0..40 {
            let a = mixed(&mut jump);
            let from = [
                i64::from(jump.next(300)) - 90,
                i64::from(jump.next(300)) - 90,
            ];
            let rect = [
                from[0],
                from[1],
                from[0] + i64::from(jump.next(150)),
                from[1] + i64::from(jump.next(150)),
            ];
            let at = |x: i64, y: i64| match (u32::try_from(x), u32::try_from(y)) {
                (Ok(x), Ok(y)) => a.value(x, y),
                _ => 0,
            };
            let each: Vec<u8> = (rect[1]..rect[3])
                .flat_map(|y| (rect[0]..rect[2]).map(move |x| (x, y)))
                .map(|(x, y)| at(x, y))
                .collect();
            assert_eq!(a.part(rect), each);
            if let Some(value) = a.even_over(rect) {
                assert!(each.iter().all(|&v| v == value));
            }
            let moved = a.placed(from, [90, 210]);
            for y in 0..210 {
                for x in 0..90 {
                    let there = at(i64::from(x) - from[0], i64::from(y) - from[1]);
                    assert_eq!(moved.value(x, y), there);
                }
            }
        }
    }

    #[test]
    fn an_outline_is_the_one_found_pixel_by_pixel() {
        let mut jump = Jump(91);
        for _ in 0..40 {
            let a = mixed(&mut jump);
            let (w, h) = (i64::from(SIZE[0]), i64::from(SIZE[1]));
            let inside = |x: i64, y: i64| x >= 0 && y >= 0 && a.value(x as u32, y as u32) >= 128;
            let mut found = Vec::new();
            for y in 0..=h {
                let mut from = None;
                for x in 0..=w {
                    let edge = x < w && inside(x, y - 1) != inside(x, y);
                    if edge && from.is_none() {
                        from = Some(x);
                    } else if !edge && let Some(from) = from.take() {
                        found.push([[from as f32, y as f32], [x as f32, y as f32]]);
                    }
                }
            }
            for x in 0..=w {
                let mut from = None;
                for y in 0..=h {
                    let edge = y < h && inside(x - 1, y) != inside(x, y);
                    if edge && from.is_none() {
                        from = Some(y);
                    } else if !edge && let Some(from) = from.take() {
                        found.push([[x as f32, from as f32], [x as f32, y as f32]]);
                    }
                }
            }
            assert_eq!(a.edges(), found);
        }
    }

    #[test]
    fn a_shape_is_the_one_its_formula_gives() {
        let mut jump = Jump(5);
        let [w, h] = SIZE;
        for _ in 0..60 {
            let mut near = |side: u32| jump.next((side + 60) * 10) as f32 / 10.0 - 30.0;
            let [x0, y0, x1, y1] = [near(w), near(h), near(w), near(h)];
            let mut round = Selection::new(w, h);
            round.ellipse([x0, y0, x1, y1], Op::Replace);
            let (cx, cy) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
            let (rx, ry) = (((x1 - x0) / 2.0).abs(), ((y1 - y0) / 2.0).abs());
            let points: Vec<[f32; 2]> = (0..9).map(|_| [near(w), near(h)]).collect();
            let mut lasso = Selection::new(w, h);
            lasso.polygon(&points, Op::Replace);
            for y in 0..h {
                let middle = y as f32 + 0.5;
                let mut across: Vec<f32> = Vec::new();
                for (index, a) in points.iter().enumerate() {
                    let b = points[(index + 1) % points.len()];
                    if (a[1] <= middle) != (b[1] <= middle) {
                        across.push(a[0] + (b[0] - a[0]) * ((middle - a[1]) / (b[1] - a[1])));
                    }
                }
                across.sort_by(f32::total_cmp);
                for x in 0..w {
                    let at = x as f32 + 0.5;
                    let (dx, dy) = ((at - cx) / rx, (middle - cy) / ry);
                    let past = ((dx * dx + dy * dy).sqrt() - 1.0) * rx.min(ry);
                    let cover = if rx < 0.5 || ry < 0.5 {
                        0.0
                    } else {
                        (0.5 - past).clamp(0.0, 1.0)
                    };
                    assert_eq!(round.value(x, y), (cover * 255.0).round() as u8);
                    let pairs = across.as_chunks::<2>().0;
                    let inside = pairs.iter().any(|[from, to]| *from <= at && at <= *to);
                    assert_eq!(lasso.value(x, y), if inside { 255 } else { 0 }, "{x} {y}");
                }
            }
        }
    }

    /// A selection of a picture of 250 million pixels is a few tiles.
    #[test]
    fn a_huge_picture_costs_only_the_edge() {
        let mut huge = Selection::new(15_095, 16_517);
        huge.ellipse([200.0, 300.0, 14_000.0, 16_000.0], Op::Replace);
        huge.rect([5_000, 5_000, 9_000, 9_000], Op::Subtract);
        huge.invert();
        let kept = huge.cells.iter();
        let kept = kept.filter(|cell| matches!(cell, Cell::Mixed(_))).count();
        assert!(kept < 1_500, "{kept} tiles of 61,164");
        assert_eq!(huge.bounds(), Some([0, 0, 15_095, 16_517]));
        assert_eq!(huge.at(7_000, 7_000), 1.0);
        assert_eq!(huge.at(7_000, 4_000), 0.0);
    }

    /// The selection goes where the pixels under it go.
    #[test]
    fn a_selection_moves_the_way_a_piece_does() {
        const SIZE: [u32; 2] = [700, 520];
        let mut round = Selection::new(SIZE[0], SIZE[1]);
        round.ellipse([90.0, 60.0, 480.0, 400.0], Op::Replace);
        round.rect([300, 200, 420, 380], Op::Subtract);
        let from = round.bounds().unwrap();
        let size = [from[2] - from[0], from[3] - from[1]];
        let [w, h] = size.map(|v| v as f32);
        let white: Vec<u8> = round
            .part(from.map(i64::from))
            .iter()
            .flat_map(|v| [255, 255, 255, *v])
            .collect();
        let faces = warp::lattice_faces(
            [2, 2],
            &[[0.0, 0.0], [w, 0.0], [0.0, h], [w, h]],
            &[[30.0, 20.0], [500.0, 90.0], [80.0, 460.0], [690.0, 500.0]],
        );
        for to in [
            Placement::Quad(transform::rotated([300.0, 250.0], w, h, [1.3, 0.8], 0.4)),
            Placement::Quad([[40.0, 30.0], [600.0, 90.0], [500.0, 500.0], [10.0, 400.0]]),
            Placement::Quad([
                [-60.0, 9.0],
                [w - 60.0, 9.0],
                [w - 60.0, h + 9.0],
                [-60.0, h + 9.0],
            ]),
            Placement::Bend(faces),
        ] {
            let sent = round.sent(from.map(i64::from), &to);
            let mut plain = vec![0_u8; SIZE[0] as usize * SIZE[1] as usize * 4];
            transform::lay(
                &mut plain,
                [0, 0, SIZE[0], SIZE[1]],
                &transform::Source::new(&white, size),
                &to,
                transform::Interpolation::Smooth,
            );
            for (at, (value, pixel)) in sent.mask().iter().zip(plain.as_chunks::<4>().0).enumerate()
            {
                let off = value.abs_diff(pixel[3]);
                assert!(off <= 2, "{to:?} at {at}: {value}, not {}", pixel[3]);
            }
        }
        // All of a huge picture turned stays a few tiles.
        let turned = Selection::all(16_000, 12_000).sent(
            [0, 0, 16_000, 12_000],
            &Placement::Quad(transform::rotated(
                [8_000.0, 6_000.0],
                16_000.0,
                12_000.0,
                [0.5, 0.5],
                0.2,
            )),
        );
        assert!(turned.kept_bytes() < 16 << 20, "{}", turned.kept_bytes());
        assert_eq!((turned.value(8_000, 6_000), turned.value(5, 5)), (255, 0));
    }
}
