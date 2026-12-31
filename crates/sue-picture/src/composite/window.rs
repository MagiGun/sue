//! The screen image of a large picture: only what is on screen, at the
//! screen's own detail.
//!
//! A canvas of 15,000 by 16,500 pixels is a gigabyte as one image. Kept
//! whole, every frame of a stroke worked on that gigabyte, and a graphics
//! card that takes textures of 16,384 pixels a side got all of it again
//! each time. A [`Wide`] keeps no such image. It holds a [`Window`]: a
//! buffer about the size of the screen whose samples cover `step` by
//! `step` picture pixels, the step chosen so that a sample is never larger
//! than a screen pixel. What a frame costs follows the screen, whatever
//! the picture's size.
//!
//! - The buffer wraps round. Picture tile `(tx, ty)` always goes to the
//!   same place in it, `(tx mod width, ty mod height)`, so panning makes
//!   only the tiles that come into view. The texture wraps the same way.
//! - Every tile knows how good it is ([`State`]). A changed tile shows at
//!   once from as many points as the frame has time for, on a slow
//!   computer fewer, and comes to full detail when the pen rests: the mean
//!   of all its pixels, as the smaller levels of a texture hold it.
//! - A tile new to the window shows from the last window (the other zoom)
//!   or from the overview until it is made, so zooming and panning never
//!   wait either.
//! - The overview is one more window, of the whole picture, small: what
//!   the Navigator shows.

use std::collections::VecDeque;
use std::sync::OnceLock;
use std::time::Duration;

use sue_core::Arena;
use sue_core::clock::Instant;
use sue_model::picture;

use super::gather::{Layer, prepare};
use super::rows::{flat, fold_picked, picks, shown};
use super::tiles::{TILE, compose, each_index_on, tile_hashes, tile_rects};
use super::{Compositor, checker, next_version, workers, workers_beside_brush, workers_now};

#[cfg(test)]
pub(super) mod tests;

/// The most picture pixels a side one sample covers: a tile is one sample
/// then.
const MAX_STEP: u32 = TILE;

/// The longest side of a window in samples, which every graphics card
/// takes as a texture.
const MAX_SIDE: u32 = 8192;

/// The overview's longest side in samples, at most.
const OVERVIEW: u32 = 640;

/// How many points a side of a tile the overview's first glance looks at.
const GLANCE: u32 = 4;

/// What a changed tile may take of a frame, however little time the frame
/// was given: without it nothing would show at all.
const LEAST: Duration = Duration::from_millis(3);

/// What the very first look at a picture may take, before anything of it
/// shows.
const FIRST: Duration = Duration::from_millis(120);

/// How many times its time a look may take. How fast tiles are made is
/// known from the ones before, which may have been far cheaper: a layer
/// without the mask it has now.
const OVER: f64 = 2.0;

/// How a canvas looks at a large picture in one frame (see
/// [`Compositor::look`]).
#[derive(Clone, Copy, Debug)]
pub struct Look {
    /// The rectangle of the picture on screen, `[x0, y0, x1, y1]`.
    pub visible: [u32; 4],
    /// Screen pixels to a picture pixel.
    pub scale: f32,
    /// How long making tiles may take.
    pub budget: Duration,
    /// Nothing is being drawn or dragged: tiles come to full detail.
    pub still: bool,
}

/// How good what a tile of a window shows is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum State {
    /// Another tile's pixels, or none.
    Empty,
    /// This tile, as it was before, or blurred from another zoom.
    Stale,
    /// As it is now, from a few points of each sample's pixels.
    Coarse,
    /// As it is now, every pixel counted.
    Exact,
}

/// A place in a window.
#[derive(Clone, Copy, Debug)]
struct Slot {
    /// The tile it shows, by its place in the grid (see [`Grid`]).
    tile: u32,
    /// The number of what it shows (see `tiles::tile_hashes`), 0 when it
    /// was painted over since.
    hash: u64,
    state: State,
}

const NO_TILE: u32 = u32::MAX;

/// The picture's 64 pixel tiles with one more all round: the ring repeats
/// the picture's edge pixels, so the edge blends with itself, not with
/// what lies on the other side of the buffer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Grid {
    size: [u32; 2],
    columns: u32,
    rows: u32,
}

impl Grid {
    fn new(size: [u32; 2]) -> Self {
        Self {
            size,
            columns: size[0].div_ceil(TILE) + 2,
            rows: size[1].div_ceil(TILE) + 2,
        }
    }

    /// The tiles `rect` of the picture touches, with the ring where it
    /// reaches the edge: `[x0, y0, x1, y1]`.
    fn tiles(&self, [x0, y0, x1, y1]: [u32; 4]) -> [u32; 4] {
        let along = |from: u32, to: u32, size: u32, count: u32| {
            let (from, to) = (from.min(size), to.min(size));
            if from >= to {
                return (0, 0);
            }
            let first = if from == 0 { 0 } else { from / TILE + 1 };
            let last = if to == size {
                count
            } else {
                (to - 1) / TILE + 2
            };
            (first, last)
        };
        let (ax, bx) = along(x0, x1, self.size[0], self.columns);
        let (ay, by) = along(y0, y1, self.size[1], self.rows);
        [ax, ay, bx, by]
    }

    /// The picture's own tile that `tile` shows (its neighbor's for the
    /// ring), by its place in `tile_hashes`.
    fn own(&self, tile: u32) -> usize {
        let own = |at: u32, count: u32| at.clamp(1, count - 2) - 1;
        let x = own(tile % self.columns, self.columns);
        let y = own(tile / self.columns, self.rows);
        (y * (self.columns - 2) + x) as usize
    }

    /// Along one side: where tile `at` starts in the picture (before the
    /// first pixel for the ring), and the pixels of the picture it shows.
    fn span(at: u32, size: u32) -> (i64, [u32; 2]) {
        let start = (i64::from(at) - 1) * i64::from(TILE);
        let last = i64::from(size) - 1;
        let low = start.clamp(0, last);
        let high = (start + i64::from(TILE)).clamp(low + 1, last + 1);
        (start, [low as u32, high as u32])
    }

    /// Tile `tile`'s pixels of the picture.
    fn rect(&self, tile: u32) -> [u32; 4] {
        let [x0, x1] = Self::span(tile % self.columns, self.size[0]).1;
        let [y0, y1] = Self::span(tile / self.columns, self.size[1]).1;
        [x0, y0, x1, y1]
    }
}

/// A part of the picture in samples of `step` by `step` pixels, in a
/// buffer that wraps round.
#[derive(Debug)]
pub(super) struct Window {
    id: u64,
    grid: Grid,
    step: u32,
    /// Samples a side of a tile.
    side: u32,
    /// Tiles across and down the buffer.
    tiles: [u32; 2],
    pixels: Vec<u8>,
    slots: Vec<Slot>,
    version: u64,
    changes: VecDeque<(u64, Vec<[u32; 4]>)>,
    forgotten: u64,
}

impl Window {
    /// A window of `step` with room for `tiles` tiles.
    fn new(grid: Grid, step: u32, tiles: [u32; 2]) -> Self {
        let side = TILE / step;
        let tiles = [
            tiles[0].clamp(1, grid.columns),
            tiles[1].clamp(1, grid.rows),
        ];
        let count = (tiles[0] * tiles[1]) as usize;
        let version = next_version();
        Self {
            id: version,
            grid,
            step,
            side,
            tiles,
            pixels: vec![0; count * (side * side) as usize * 4],
            slots: vec![
                Slot {
                    tile: NO_TILE,
                    hash: 0,
                    state: State::Empty,
                };
                count
            ],
            version,
            changes: VecDeque::new(),
            forgotten: version,
        }
    }

    /// The place tile `tile` goes to.
    fn place(&self, tile: u32) -> usize {
        let (x, y) = (tile % self.grid.columns, tile / self.grid.columns);
        ((y % self.tiles[1]) * self.tiles[0] + x % self.tiles[0]) as usize
    }

    /// The slot that shows `tile`, if one does.
    fn slot(&mut self, tile: u32) -> Option<&mut Slot> {
        let place = self.place(tile);
        self.slots.get_mut(place).filter(|slot| slot.tile == tile)
    }

    /// Every tile in `range` in tiles, by its place in the grid.
    fn each(&self, [x0, y0, x1, y1]: [u32; 4]) -> impl Iterator<Item = u32> + use<> {
        let columns = self.grid.columns;
        (y0..y1).flat_map(move |y| (x0..x1).map(move |x| y * columns + x))
    }

    /// Gives every tile of `range` its place, taking the places of tiles
    /// far off.
    fn cover(&mut self, range: [u32; 4]) {
        for tile in self.each(range) {
            let place = self.place(tile);
            let slot = &mut self.slots[place];
            if slot.tile != tile {
                *slot = Slot {
                    tile,
                    hash: 0,
                    state: State::Empty,
                };
            }
        }
    }

    /// The tiles `rect` of the picture touches were painted over: what
    /// they show is at best `state` now.
    fn touch(&mut self, rect: [u32; 4], state: State) {
        for tile in self.each(self.grid.tiles(rect)) {
            if let Some(slot) = self.slot(tile) {
                slot.hash = 0;
                slot.state = slot.state.min(state);
            }
        }
    }

    /// Takes the numbers of what every tile of the picture shows now: the
    /// slots that show something else are at best `state`.
    fn compare(&mut self, hashes: &[u64], state: State) {
        let grid = self.grid;
        for slot in &mut self.slots {
            if slot.tile == NO_TILE {
                continue;
            }
            // 0 there is a tile nothing shows in, which is known as well.
            let hash = hashes
                .get(grid.own(slot.tile))
                .map_or(0, |hash| (*hash).max(1));
            if slot.hash != hash || hash == 0 {
                slot.hash = hash;
                slot.state = slot.state.min(state);
            }
        }
    }

    /// Writes `samples` (a tile's, row by row) as `tile`.
    fn put(&mut self, tile: u32, samples: &[u8]) {
        let place = self.place(tile) as u32;
        let side = self.side as usize * 4;
        let stride = self.tiles[0] as usize * side;
        let left = (place % self.tiles[0]) as usize * side;
        let top = (place / self.tiles[0]) as usize * self.side as usize;
        for (row, line) in samples.chunks_exact(side).enumerate() {
            let at = (top + row) * stride + left;
            self.pixels[at..at + side].copy_from_slice(line);
        }
    }

    /// The samples of `tile`, row by row.
    fn take(&self, tile: u32) -> Vec<u8> {
        let place = self.place(tile) as u32;
        let side = self.side as usize * 4;
        let stride = self.tiles[0] as usize * side;
        let left = (place % self.tiles[0]) as usize * side;
        let top = (place / self.tiles[0]) as usize * self.side as usize;
        (0..self.side as usize)
            .flat_map(|row| {
                let at = (top + row) * stride + left;
                &self.pixels[at..at + side]
            })
            .copied()
            .collect()
    }

    /// Shows `tile` from `other`, a window of any step, if it holds it;
    /// from one of the same step it is as good as there.
    fn borrow(&mut self, tile: u32, other: &Self) -> bool {
        let Some(slot) = other.slots.get(other.place(tile)).copied() else {
            return false;
        };
        if slot.tile != tile || slot.state == State::Empty {
            return false;
        }
        let from = other.take(tile);
        if other.step == self.step {
            self.put(tile, &from);
            let place = self.place(tile);
            self.slots[place] = slot;
            return true;
        }
        let mut samples = Vec::with_capacity((self.side * self.side) as usize * 4);
        let at = |index: u32| ((2 * index + 1) * self.step / 2 / other.step).min(other.side - 1);
        for y in 0..self.side {
            for x in 0..self.side {
                let from_at = ((at(y) * other.side + at(x)) * 4) as usize;
                samples.extend_from_slice(&from[from_at..from_at + 4]);
            }
        }
        self.put(tile, &samples);
        if let Some(slot) = self.slot(tile) {
            slot.state = State::Stale;
        }
        true
    }

    /// Takes the places of `tiles` as written: what a texture sends again.
    fn record(&mut self, tiles: &[u32]) {
        if tiles.is_empty() {
            return;
        }
        let places: Vec<u32> = tiles.iter().map(|tile| self.place(*tile) as u32).collect();
        let size = self.tiles.map(|count| count * TILE);
        let rects = tile_rects(&places, self.tiles[0], size)
            .into_iter()
            .map(|rect| rect.map(|value| value / TILE * self.side))
            .collect();
        self.version = next_version();
        self.changes.push_back((self.version, rects));
        if self.changes.len() > 64
            && let Some((version, _)) = self.changes.pop_front()
        {
            self.forgotten = version;
        }
    }

    /// The tiles of `range` in one of `states`.
    fn in_state(&self, range: [u32; 4], states: &[State]) -> Vec<u32> {
        self.each(range)
            .filter(|tile| {
                let slot = self.slots[self.place(*tile)];
                slot.tile == *tile && states.contains(&slot.state)
            })
            .collect()
    }
}

/// A window as a texture shows it (see [`Compositor::window`]).
#[derive(Clone, Copy, Debug)]
pub struct WindowImage<'a> {
    window: &'a Window,
}

impl WindowImage<'_> {
    /// Opaque RGBA8 samples, row by row.
    #[must_use]
    pub fn pixels(&self) -> &[u8] {
        &self.window.pixels
    }

    /// Samples across and down. The image wraps round at its edges.
    #[must_use]
    pub fn size(&self) -> [u32; 2] {
        self.window.tiles.map(|count| count * self.window.side)
    }

    /// Names this window among all there ever were. Two windows' versions
    /// are of different images.
    #[must_use]
    pub fn id(&self) -> u64 {
        self.window.id
    }

    /// Changes with the samples, and never passes for another image's.
    #[must_use]
    pub fn version(&self) -> u64 {
        self.window.version
    }

    /// Picture pixels a side of a sample.
    #[must_use]
    pub fn step(&self) -> u32 {
        self.window.step
    }

    /// Where in the image picture point `at` is, 1 being its whole width:
    /// outside 0 to 1 the image goes on from its other side.
    #[must_use]
    pub fn uv(&self, at: [f32; 2]) -> [f32; 2] {
        let size = self.size();
        [0, 1].map(|axis| {
            (at[axis] / self.window.step as f32 + self.window.side as f32) / size[axis] as f32
        })
    }

    /// The rectangles of samples `[x0, y0, x1, y1]` that changed since
    /// `version`, or `None` when that is too long ago to know.
    #[must_use]
    pub fn changed_since(&self, version: u64) -> Option<Vec<[u32; 4]>> {
        let window = self.window;
        super::changed_since(&window.changes, window.forgotten, window.version, version)
    }
}

/// What a [`Compositor`] keeps of a large picture instead of its whole
/// screen image.
#[derive(Debug)]
pub(super) struct Wide {
    grid: Grid,
    /// The window the canvas shows, then the one of the zoom before.
    views: Vec<Window>,
    overview: Window,
    /// What the computer makes a second, as measured: with all its
    /// threads, and with those a stroke leaves free.
    rates: [Rate; 2],
    /// Something of the picture was shown already.
    begun: bool,
}

/// How much of a picture is made in a second.
#[derive(Clone, Copy, Debug)]
struct Rate {
    /// Tiles of full detail.
    tiles: f64,
    /// Single points.
    points: f64,
}

impl Rate {
    /// A guess for `threads` threads, before anything was measured.
    fn guess(threads: usize) -> Self {
        Self {
            tiles: 3000.0 * threads as f64,
            points: 5e6 * threads as f64,
        }
    }
}

impl Wide {
    fn new(size: [u32; 2]) -> Self {
        let grid = Grid::new(size);
        let mut step = 1;
        while step < MAX_STEP && size[0].max(size[1]) / step > OVERVIEW {
            step *= 2;
        }
        Self {
            grid,
            views: Vec::new(),
            overview: Window::new(grid, step, [grid.columns, grid.rows]),
            rates: [workers(), workers_beside_brush()].map(Rate::guess),
            begun: false,
        }
    }

    fn all(&mut self) -> impl Iterator<Item = &mut Window> {
        self.views.iter_mut().chain([&mut self.overview])
    }

    /// Brings the window for `look` to the front, with room for `range`.
    fn show(&mut self, look: &Look, range: [u32; 4]) {
        let mut step = step_for(look.scale);
        let need = [range[2] - range[0], range[3] - range[1]];
        while step < MAX_STEP && need[0].max(need[1]) * (TILE / step) > MAX_SIDE {
            step *= 2;
        }
        if self.views.first().is_none_or(|view| view.step != step) {
            if self.views.get(1).is_some_and(|view| view.step == step) {
                self.views.swap(0, 1);
            } else {
                self.views.truncate(1);
                self.views.insert(0, Window::new(self.grid, step, need));
            }
        }
        let view = &self.views[0];
        if view.tiles[0] < need[0].min(self.grid.columns)
            || view.tiles[1] < need[1].min(self.grid.rows)
        {
            // A little more than asked for, so a slow zoom out does not
            // make a new one every frame.
            let most = MAX_SIDE * step / TILE;
            let room = [0, 1].map(|axis| {
                let room = (need[axis] + need[axis] / 4).max(view.tiles[axis]);
                room.min(most).max(need[axis])
            });
            let old = std::mem::replace(&mut self.views[0], Window::new(self.grid, step, room));
            self.views[0].cover(range);
            for tile in self.views[0].each(range) {
                self.views[0].borrow(tile, &old);
            }
            let tiles: Vec<u32> = self.views[0].each(range).collect();
            self.views[0].record(&tiles);
        }
        self.views[0].cover(range);
    }
}

/// How many picture pixels a side one sample covers at `scale` screen
/// pixels to a picture pixel: the largest power of two the screen cannot
/// tell apart.
fn step_for(scale: f32) -> u32 {
    let mut step = 1;
    while step < MAX_STEP && (step * 2) as f32 * scale <= 1.0 {
        step *= 2;
    }
    step
}

/// The light of each byte, 0 to 65,535, and the byte of each light by its
/// upper 12 bits: means are taken of light, as a texture's smaller levels
/// take them.
struct Light {
    of: [u16; 256],
    byte: Vec<u8>,
}

fn light() -> &'static Light {
    static LIGHT: OnceLock<Light> = OnceLock::new();
    LIGHT.get_or_init(|| {
        let linear = |v: f64| {
            if v <= 0.040_45 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        let stored = |v: f64| {
            if v <= 0.003_130_8 {
                v * 12.92
            } else {
                1.055 * v.powf(1.0 / 2.4) - 0.055
            }
        };
        Light {
            of: std::array::from_fn(|byte| (linear(byte as f64 / 255.0) * 65_535.0).round() as u16),
            byte: (0..4096)
                .map(|at| {
                    let v = (f64::from(at) * 16.0 + 8.0) / 65_535.0;
                    (stored(v).clamp(0.0, 1.0) * 255.0).round() as u8
                })
                .collect(),
        }
    })
}

/// `pixels` (`from` by `from` opaque RGBA8) as `side` by `side`: each the
/// mean of its block, or a pixel repeated where there are fewer.
fn resize(pixels: &[u8], from: u32, side: u32) -> Vec<u8> {
    let (from, side) = (from as usize, side as usize);
    if from == side {
        return pixels.to_vec();
    }
    let mut out = Vec::with_capacity(side * side * 4);
    if from < side {
        let times = side / from;
        for y in 0..side {
            for x in 0..side {
                let at = (y / times * from + x / times) * 4;
                out.extend_from_slice(&pixels[at..at + 4]);
            }
        }
        return out;
    }
    let block = from / side;
    let count = (block * block) as u32;
    let light = light();
    for by in 0..side {
        for bx in 0..side {
            let mut sum = [0_u32; 3];
            for y in by * block..(by + 1) * block {
                let at = (y * from + bx * block) * 4;
                for pixel in pixels[at..at + block * 4].as_chunks::<4>().0 {
                    for (sum, byte) in sum.iter_mut().zip(pixel) {
                        *sum += u32::from(light.of[usize::from(*byte)]);
                    }
                }
            }
            out.extend(sum.map(|sum| light.byte[(sum / count) as usize >> 4]));
            out.push(255);
        }
    }
    out
}

/// A tile of only paper and fills in `side` by `side` samples of `step`
/// pixels, from its two colors on the checkerboard's light and dark.
fn plain_tile([light_on, dark_on]: [[u8; 4]; 2], start: [u32; 2], side: u32, step: u32) -> Vec<u8> {
    let count = (side * side) as usize;
    if light_on == dark_on {
        return light_on.repeat(count);
    }
    // A sample as large as the checkerboard's squares or larger covers as
    // much of the light as of the dark.
    if step >= 16 {
        let light = light();
        let mean = [0, 1, 2].map(|c| {
            let sum = [light_on[c], dark_on[c]].map(|byte| u32::from(light.of[usize::from(byte)]));
            light.byte[(sum[0] + sum[1]) as usize >> 5]
        });
        return [mean[0], mean[1], mean[2], 255].repeat(count);
    }
    let mut out = Vec::with_capacity(count * 4);
    for y in 0..side {
        for x in 0..side {
            let at = checker(start[0] + x * step, start[1] + y * step);
            let on = if at > 0.9 { light_on } else { dark_on };
            out.extend_from_slice(&on);
        }
    }
    out
}

/// What one tile came out as.
struct Made {
    samples: Vec<u8>,
    /// The overview's samples of it, when every pixel was looked at.
    small: Option<Vec<u8>>,
    exact: bool,
}

/// Tile `tile` from `layers`, looked at in `points` by `points` places
/// ([`TILE`]: every pixel), as `side` by `side` samples, and `small` by
/// `small` for the overview.
fn make(layers: &[Layer<'_>], grid: Grid, tile: u32, points: u32, side: u32, small: u32) -> Made {
    let [x0, y0, x1, y1] = grid.rect(tile);
    let (sx, _) = Grid::span(tile % grid.columns, grid.size[0]);
    let (sy, _) = Grid::span(tile / grid.columns, grid.size[1]);
    let kept = picks(layers, x0, y0);
    // One past the picture's edge repeats the edge, which the squares of
    // the checkerboard do not.
    let whole = [x1 - x0, y1 - y0] == [TILE, TILE];
    if whole && let Some(colors) = flat(layers, &kept) {
        let plain = |side: u32| plain_tile(colors, [x0, y0], side, TILE / side);
        return Made {
            samples: plain(side),
            small: Some(plain(small)),
            exact: true,
        };
    }
    // A place in the tile as the picture has it: past its edge the edge.
    let clamp = |start: i64, at: u32, low: u32, high: u32| {
        (start + i64::from(at)).clamp(i64::from(low), i64::from(high) - 1) as u32
    };
    if points < TILE {
        let gap = TILE / points;
        let mut out = Vec::with_capacity((points * points) as usize * 4);
        for y in 0..points {
            let y = clamp(sy, y * gap + gap / 2, y0, y1);
            for x in 0..points {
                let x = clamp(sx, x * gap + gap / 2, x0, x1);
                out.extend_from_slice(&shown(fold_picked(layers, &kept, x, y), x, y));
            }
        }
        return Made {
            samples: resize(&out, points, side),
            small: None,
            exact: false,
        };
    }
    let mut pixels = compose(layers, [x0, y0, x1, y1]);
    if !whole {
        let width = (x1 - x0) as usize;
        let mut out = Vec::with_capacity((TILE * TILE) as usize * 4);
        for y in 0..TILE {
            let row = (clamp(sy, y, y0, y1) - y0) as usize * width;
            for x in 0..TILE {
                let at = (row + (clamp(sx, x, x0, x1) - x0) as usize) * 4;
                out.extend_from_slice(&pixels[at..at + 4]);
            }
        }
        pixels = out;
    }
    Made {
        samples: resize(&pixels, TILE, side),
        small: Some(resize(&pixels, TILE, small)),
        exact: true,
    }
}

/// `tiles` in groups whose pixels lie close together: what looks at
/// neighbors (a border, a watercolor edge) is worked out for a group at a
/// time, never for the whole canvas.
fn nearby(grid: Grid, tiles: &[u32]) -> Vec<Vec<u32>> {
    let mut groups: std::collections::BTreeMap<(u32, u32), Vec<u32>> =
        std::collections::BTreeMap::new();
    for tile in tiles {
        let at = (tile / grid.columns / 8, tile % grid.columns / 8);
        groups.entry(at).or_default().push(*tile);
    }
    groups.into_values().collect()
}

impl Compositor {
    /// Keeps only what is on screen of the picture from now on (`true`),
    /// or its whole screen image as ever. For a large picture: see
    /// [`Self::look`], which then does all the compositing. The refreshes,
    /// [`Self::sync`] and the like only take note of what changed.
    pub fn keep_window(&mut self, on: bool) {
        if on == self.window.is_some() && !(on && self.parked) {
            return;
        }
        self.parked = false;
        self.parked_changes.clear();
        self.window = on.then(|| Box::new(Wide::new(self.size.map(|side| side.max(1)))));
        self.display = Vec::new();
        self.proxy = None;
        self.seen.clear();
        self.looks = None;
        self.focus = None;
        self.pending.clear();
        self.waiting.clear();
        self.rough.clear();
        self.tiles.clear();
    }

    /// Whether only what is on screen is kept (see [`Self::keep_window`]).
    #[must_use]
    pub fn keeps_window(&self) -> bool {
        self.window.is_some()
    }

    /// What is on screen, once [`Self::look`] was asked; `None` while the
    /// whole screen image is kept.
    #[must_use]
    pub fn window(&self) -> Option<WindowImage<'_>> {
        let window = self.window.as_ref()?.views.first()?;
        Some(WindowImage { window })
    }

    /// The whole picture, small, while only a window of it is kept.
    #[must_use]
    pub fn overview(&self) -> Option<WindowImage<'_>> {
        let wide = self.window.as_ref()?;
        wide.begun.then_some(WindowImage {
            window: &wide.overview,
        })
    }

    /// The overview's own pixels without what lies round the picture, and
    /// their size; `None` while some of it is out of date.
    #[must_use]
    pub fn overview_pixels(&self) -> Option<(Vec<u8>, [u32; 2])> {
        let wide = self.window.as_ref()?;
        let view = &wide.overview;
        if view
            .slots
            .iter()
            .any(|slot| matches!(slot.state, State::Empty | State::Stale))
        {
            return None;
        }
        let size = self.size.map(|side| side.div_ceil(view.step));
        let stride = (view.tiles[0] * view.side) as usize * 4;
        let mut out = Vec::with_capacity((size[0] * size[1]) as usize * 4);
        for y in 0..size[1] {
            let at = (y + view.side) as usize * stride + view.side as usize * 4;
            out.extend_from_slice(&view.pixels[at..at + size[0] as usize * 4]);
        }
        Some((out, size))
    }

    /// The memory the window and the overview take, for the Information
    /// palette.
    #[must_use]
    pub fn window_memory(&self) -> Option<usize> {
        let wide = self.window.as_ref()?;
        let views = wide.views.iter().chain([&wide.overview]);
        Some(views.map(|view| view.pixels.len()).sum())
    }

    /// `rects` of the picture were painted over: shown again on the next
    /// look. `true` when a window is kept.
    pub(super) fn window_touched(&mut self, arena: &Arena, rects: &[[u32; 4]]) -> bool {
        self.window_noted(arena, rects, State::Stale)
    }

    fn window_noted(&mut self, arena: &Arena, rects: &[[u32; 4]], state: State) -> bool {
        let Some(mut wide) = self.window.take() else {
            return false;
        };
        for window in wide.all() {
            for rect in rects {
                window.touch(*rect, state);
            }
        }
        self.window = Some(wide);
        self.seen = self.signature(arena);
        self.version = next_version();
        self.content = self.version;
        true
    }

    /// The stroke shown over `painted` is in the layer now, or given up:
    /// `rects` of the picture hold what it laid, `tail` what it showed
    /// last and may have taken back. The same as taking the stroke away
    /// ([`Self::set_live`]) and [`Self::refresh_view`] of `rects`, but a
    /// window goes on showing the stroke as it was seen, so letting go of
    /// a stroke across the whole canvas makes nothing again at once.
    pub fn land(
        &mut self,
        arena: &Arena,
        painted: sue_core::EntityId,
        rects: &[[u32; 4]],
        tail: &[[u32; 4]],
        (visible, step): ([u32; 4], u32),
    ) {
        let projected = self
            .live
            .as_ref()
            .is_some_and(|live| live.projected_revision().is_some());
        if self.window.is_none() || projected {
            self.set_live(arena, None);
            self.refresh_view(arena, rects, Some(painted), visible, step);
            return;
        }
        let rects = self.shown_rects(arena, rects, Some(painted));
        let tail = self.shown_rects(arena, tail, Some(painted));
        self.live = None;
        self.window_noted(arena, &rects, State::Coarse);
        self.window_noted(arena, &tail, State::Stale);
        self.window_known(arena, State::Coarse);
    }

    /// Finds what every tile of the picture shows now (see
    /// `tiles::tile_hashes`); the tiles of the window that showed
    /// something else are at best `state`.
    fn window_known(&mut self, arena: &Arena, state: State) {
        let mut layers = self.screen_layers(arena);
        self.attach(arena, &mut layers, true);
        let hashes = tile_hashes(arena, &layers, self.size);
        if let Some(wide) = &mut self.window {
            for window in wide.all() {
                window.compare(&hashes, state);
            }
        }
        self.looks = Some(super::Looks {
            signature: self.seen.clone(),
            hashes,
        });
    }

    /// [`Self::sync`] while a window is kept: finds the tiles that show
    /// something else than they did, and composites nothing. `true` if
    /// any may.
    pub(super) fn follow_window(&mut self, arena: &Arena) -> bool {
        let Some(size) = arena.get_by_id(self.picture).ok().and_then(picture::size) else {
            return false;
        };
        let seen = self.signature(arena);
        let same = size == self.size && seen == self.seen && !self.view_changed;
        if same {
            let known = self.looks.as_ref().is_some_and(|l| l.signature == seen);
            if known || self.live.is_some() {
                return false;
            }
            // A stroke is over: what each tile shows is found again once
            // the frame after it was drawn, for the next change to know.
            self.calm = self.calm.saturating_add(1);
            if self.calm < 2 {
                return false;
            }
        }
        self.calm = 0;
        if size != self.size {
            self.occupancy.clear();
            self.size = size;
            self.window = Some(Box::new(Wide::new(size)));
        }
        self.seen = seen;
        // After a stroke the tiles show what they should already.
        self.window_known(arena, if same { State::Coarse } else { State::Stale });
        self.view_changed = false;
        if same {
            return false;
        }
        self.version = next_version();
        self.content = self.version;
        true
    }

    /// Brings the window (see [`Self::keep_window`]) to what `look` sees,
    /// as far as its time allows: what changed or came into view first,
    /// from fewer points the slower the computer; then, while nothing is
    /// being drawn, everything in full detail, and the overview. `true`
    /// while there is more to do on the next frame.
    pub fn look(&mut self, arena: &Arena, look: &Look) -> bool {
        let Some(mut wide) = self.window.take() else {
            return false;
        };
        let more = self.size != [0, 0] && self.look_at(arena, &mut wide, look);
        self.window = Some(wide);
        more
    }

    fn look_at(&mut self, arena: &Arena, wide: &mut Wide, look: &Look) -> bool {
        let started = Instant::now();
        let grid = wide.grid;
        let seen = grid.tiles(look.visible);
        // Some more all round, made while nothing else is to do: 64 screen
        // pixels for a pan to go into.
        let more = (1.0 / look.scale.max(0.001)).ceil() as u32;
        let near = [
            seen[0].saturating_sub(more),
            seen[1].saturating_sub(more),
            (seen[2] + more).min(grid.columns),
            (seen[3] + more).min(grid.rows),
        ];
        let whole = [0, 0, grid.columns, grid.rows];
        wide.show(look, near);
        wide.overview.cover(whole);
        let missing = wide.views[0].in_state(seen, &[State::Empty]);
        let stale = wide.views[0].in_state(seen, &[State::Empty, State::Stale]);
        // Full detail waits until what each tile shows is known, or it
        // would be made twice.
        let known = self
            .looks
            .as_ref()
            .is_some_and(|looks| looks.signature == self.seen);
        let still = look.still && self.live.is_none();
        let rough = still
            && (!wide.views[0]
                .in_state(near, &[State::Empty, State::Stale, State::Coarse])
                .is_empty()
                || !wide
                    .overview
                    .in_state(whole, &[State::Empty, State::Stale, State::Coarse])
                    .is_empty());
        if stale.is_empty() && !rough {
            return false;
        }
        // What is new to the window shows from what is there already.
        for tile in &missing {
            let (views, overview) = (&mut wide.views, &wide.overview);
            let (view, before) = views.split_at_mut(1);
            let _ = before.first().is_some_and(|old| view[0].borrow(*tile, old))
                || view[0].borrow(*tile, overview);
        }
        wide.views[0].record(&missing);

        let mut layers = self.screen_layers(arena);
        self.attach(arena, &mut layers, true);
        // The numbers of what the tiles show, for the ones made now.
        let looks = self.looks.take();
        let beside = usize::from(self.live.is_some());
        let threads = [workers_now(), workers_beside_brush()][beside];
        let mut maker = Maker {
            threads,
            beside,
            area: needs_area(&layers),
            layers,
            grid,
            hashes: looks
                .as_ref()
                .filter(|_| known && self.live.is_none())
                .map(|looks| looks.hashes.as_slice()),
        };
        if !stale.is_empty() {
            maker.hold_live(&stale);
        }
        let first = !std::mem::replace(&mut wide.begun, true);
        let budget = if first {
            look.budget.max(FIRST)
        } else {
            look.budget.max(LEAST)
        };
        let left = || budget.saturating_sub(started.elapsed()).as_secs_f64();
        let mut done = 0;
        if !stale.is_empty() {
            let time = left().max(LEAST.as_secs_f64());
            let count = stale.len() as f64;
            let side = wide.views[0].side;
            let mut points = TILE;
            let rate = wide.rates[beside];
            if count / rate.tiles > time {
                let least = (side / 4).max(1);
                points = (side * 4).min(TILE / 2);
                while points > least && count * f64::from(points * points) / rate.points > time {
                    points /= 2;
                }
            }
            // However few points, no more tiles than there is time for.
            let fits = rate.points * time / f64::from(points * points);
            done = if points == TILE {
                stale.len()
            } else {
                stale.len().min((fits as usize).max(threads * 16))
            };
            done = maker.run(wide, true, &stale[..done], points, time);
        }
        if !still {
            // The Navigator follows a stroke at a glance.
            if done == stale.len() {
                let behind = wide.overview.in_state(whole, &[State::Empty, State::Stale]);
                let fits = (wide.rates[beside].points * left() * 0.5) as usize
                    / (GLANCE * GLANCE) as usize;
                let count = behind.len().min(fits);
                maker.run(wide, false, &behind[..count], GLANCE, left());
            }
            self.looks = looks;
            return done < stale.len();
        }
        // Full detail: on screen, then the overview at a glance, then
        // round the screen, then the overview.
        let mut waits = done < stale.len();
        if known && !waits {
            let lists = |wide: &Wide, turn: usize| match turn {
                0 => wide.views[0].in_state(seen, &[State::Coarse]),
                1 => wide.overview.in_state(whole, &[State::Empty, State::Stale]),
                2 => wide.views[0].in_state(near, &[State::Empty, State::Stale, State::Coarse]),
                _ => wide.overview.in_state(whole, &[State::Coarse]),
            };
            for turn in 0..4 {
                let list = lists(wide, turn);
                let mut at = 0;
                while at < list.len() {
                    let points = if turn == 1 { GLANCE } else { TILE };
                    let rate = if turn == 1 {
                        wide.rates[beside].points / f64::from(points * points)
                    } else {
                        wide.rates[beside].tiles
                    };
                    let count = (rate * left() * 0.8) as usize;
                    if count < threads && at + done > 0 {
                        break;
                    }
                    let count = count.clamp(threads, 2048).min(list.len() - at);
                    let some = &list[at..at + count];
                    let count = maker.run(wide, turn == 0 || turn == 2, some, points, left());
                    at += count;
                    done += count;
                    if count < some.len() {
                        break;
                    }
                }
                if at < list.len() {
                    waits = true;
                    break;
                }
            }
        } else {
            waits = true;
        }
        self.looks = looks;
        waits
    }
}

/// The layers as they are for one look, and what makes tiles of them.
struct Maker<'a> {
    layers: Vec<Layer<'a>>,
    grid: Grid,
    /// How many threads it takes, and which of the rates is theirs.
    threads: usize,
    beside: usize,
    /// Some layer's effect looks at neighbors.
    area: bool,
    /// What each tile of the picture shows (see `tiles::tile_hashes`),
    /// while known.
    hashes: Option<&'a [u64]>,
}

/// Whether any of `layers` has an effect that looks at neighbors.
fn needs_area(layers: &[Layer<'_>]) -> bool {
    layers.iter().any(|layer| {
        layer.effects.needs_area()
            || matches!(&layer.source, super::gather::Source::Group(members)
                if needs_area(members))
    })
}

impl Maker<'_> {
    /// Reads the stroke being painted once for all of `tiles`.
    fn hold_live(&mut self, tiles: &[u32]) {
        let rect = tiles
            .iter()
            .map(|tile| self.grid.rect(*tile))
            .reduce(|[a, b, c, d], [x0, y0, x1, y1]| [a.min(x0), b.min(y0), c.max(x1), d.max(y1)]);
        if let Some(rect) = rect {
            super::gather::hold_live(&mut self.layers, rect);
        }
    }

    /// Makes `tiles` of the canvas's window (or the overview) from
    /// `points` by `points` places each, on every core, for `time`
    /// seconds, or [`OVER`] times that. How many it came to: the others
    /// stay as they are.
    fn run(&mut self, wide: &mut Wide, view: bool, tiles: &[u32], points: u32, time: f64) -> usize {
        if tiles.is_empty() {
            return 0;
        }
        let started = Instant::now();
        let late = LEAST.max(Duration::from_secs_f64(time * OVER));
        let threads = self.threads;
        // Some at any rate, or it would never be done.
        let in_time = |index: usize| index < threads || started.elapsed() < late;
        let small = wide.overview.side;
        let side = if view { wide.views[0].side } else { small };
        let grid = self.grid;
        let mut made: Vec<(u32, Made)> = Vec::with_capacity(tiles.len());
        if self.area && points == TILE {
            for group in nearby(grid, tiles) {
                let before = made.len();
                if !in_time(before) {
                    break;
                }
                let bounds = group.iter().map(|tile| grid.rect(*tile)).reduce(
                    |[a, b, c, d], [x0, y0, x1, y1]| [a.min(x0), b.min(y0), c.max(x1), d.max(y1)],
                );
                if let Some(bounds) = bounds {
                    prepare(&mut self.layers, bounds);
                }
                let layers = &self.layers;
                let some = each_index_on(threads, group.len(), |index| {
                    let make = || make(layers, grid, group[index], points, side, small);
                    in_time(before + index).then(|| (group[index], make()))
                });
                made.extend(some.into_iter().flatten());
            }
        } else {
            let layers = &self.layers;
            let some = each_index_on(threads, tiles.len(), |index| {
                let make = || make(layers, grid, tiles[index], points, side, small);
                in_time(index).then(|| (tiles[index], make()))
            });
            made.extend(some.into_iter().flatten());
        }
        let took = started.elapsed().as_secs_f64().max(1e-6);
        // Tiles of only paper cost nothing and say nothing of the rate.
        let costly = made
            .iter()
            .filter(|(_, made)| made.exact == (points == TILE))
            .count() as f64;
        // What came too late is known to be slow at once, and from few.
        let cut = made.len() < tiles.len();
        let enough = |many: f64| costly >= if cut { 1.0 } else { many };
        let learned = |rate: f64, now: f64| {
            if cut {
                now.min(rate)
            } else {
                (rate + now) / 2.0
            }
        };
        if points == TILE && enough(8.0) {
            let rate = &mut wide.rates[self.beside].tiles;
            *rate = learned(*rate, costly / took);
        } else if points < TILE && enough(32.0) {
            let now = costly * f64::from(points * points) / took;
            let rate = &mut wide.rates[self.beside].points;
            *rate = learned(*rate, now);
        }
        let hash = |tile: u32| {
            self.hashes
                .and_then(|hashes| hashes.get(grid.own(tile)))
                .map_or(0, |hash| (*hash).max(1))
        };
        let mut both = Vec::new();
        for (tile, made) in &made {
            let state = if made.exact {
                State::Exact
            } else {
                State::Coarse
            };
            let window = if view {
                &mut wide.views[0]
            } else {
                &mut wide.overview
            };
            window.put(*tile, &made.samples);
            if let Some(slot) = window.slot(*tile) {
                slot.state = state;
                slot.hash = hash(*tile);
            }
            if view && let Some(small) = &made.small {
                wide.overview.put(*tile, small);
                if let Some(slot) = wide.overview.slot(*tile) {
                    slot.state = State::Exact;
                    slot.hash = hash(*tile);
                }
                both.push(*tile);
            }
        }
        let order: Vec<u32> = made.iter().map(|(tile, _)| *tile).collect();
        if view {
            wide.views[0].record(&order);
            wide.overview.record(&both);
        } else {
            wide.overview.record(&order);
        }
        order.len()
    }
}
