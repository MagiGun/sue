//! A part of an endless canvas as one picture: what the screen shows, as
//! large as is asked for, or all of a drawing for a card.

use std::collections::HashMap;

use sue_core::{Arena, EntityId, PixelFormat, RasterTile2D};

use super::tile::{Shown, WHOLE};
use super::{CELL, Cell, Extent, Map, World};
use crate::composite::{preview, split};

/// How many pixels of a tile there are at least for one of the picture,
/// along each side, so that rims stay smooth when it is made smaller.
const FINER: f64 = 1.5;

/// The room around all of a drawing, of the shorter side of its picture.
const ROOM: f64 = 0.06;

/// How many pixels of a tile are left and above of its cell.
const RIM: f64 = super::tile::RIM;

/// What is seen, and how large.
#[derive(Clone, Debug, PartialEq)]
pub struct Frame {
    pub size: [u32; 2],
    /// The cell whose units the places are in.
    pub cell: Cell,
    /// Where the upper left corner of the picture is.
    pub corner: [f64; 2],
    /// How far it is to the next pixel to the right, and to the next one
    /// below.
    pub right: [f64; 2],
    pub down: [f64; 2],
}

/// A tile as it is read.
enum Pixels {
    /// One color all over (premultiplied, 0 to 255).
    Flat([f32; 4]),
    /// Straight RGBA, [`super::tile::SIDE`] a side.
    Some(Vec<u8>),
}

/// How the pixels of the picture lie on the tiles of one level.
struct Sight {
    first: Cell,
    /// The place of a pixel's corner, in pixels of the tiles from the
    /// corner of `first`.
    corner: [f64; 2],
    right: [f64; 2],
    down: [f64; 2],
    /// The pixels of the tiles are those of the picture.
    exact: bool,
}

impl Pixels {
    /// What `shown` looks like, or `None` when `stop` says that nobody
    /// waits for it any more.
    fn of(shown: Shown, stop: &(dyn Fn() -> bool + Sync)) -> Option<Self> {
        let tile = shown.paint(None, None, stop)?;
        Some(match tile.flat() {
            Some([r, g, b, a]) => {
                let share = f32::from(a) / 255.0;
                let [r, g, b] = [r, g, b].map(|v| f32::from(v) * share);
                Self::Flat([r, g, b, f32::from(a)])
            }
            None => Self::Some(tile.pixels(WHOLE)),
        })
    }
}

/// Paints pictures that follow each other, each a little further on: what
/// one has of the tiles of the one before is not painted again.
#[derive(Default)]
pub struct Reel {
    tiles: HashMap<Cell, Pixels>,
}

impl Reel {
    /// The next picture, with the paper. `None` when `stop` says that
    /// nobody waits for it any more, or it cannot be that large.
    #[must_use]
    pub fn paint(
        &mut self,
        frame: &Frame,
        world: &World,
        stop: &(dyn Fn() -> bool + Sync),
    ) -> Option<RasterTile2D> {
        let [width, height] = frame.size.map(|v| v as usize);
        // Not moved to whole pixels, which would tremble.
        let sight = frame.sight(false)?;
        let mut out = RasterTile2D::new(frame.size[0], frame.size[1], PixelFormat::Rgba8).ok()?;
        let mut tiles = HashMap::new();
        let mut new = Vec::new();
        for at in sight.tiles(width, [0, height]) {
            match self.tiles.remove(&sight.first.beside(at)) {
                Some(pixels) => {
                    tiles.insert(at, pixels);
                }
                None => new.push(at),
            }
        }
        let made = split(&new, |at| {
            Pixels::of(Shown::of(world, &sight.first.beside(*at)), stop)
        });
        for (at, pixels) in new.into_iter().zip(made) {
            tiles.insert(at, pixels?);
        }
        sight.rows(&tiles, 0, width, out.bytes_mut()?);
        self.tiles = tiles
            .into_iter()
            .map(|(at, pixels)| (sight.first.beside(at), pixels))
            .collect();
        Some(out)
    }
}

impl Frame {
    /// All of `extent` in a picture of `size`, some room around it.
    #[must_use]
    pub fn around(extent: &Extent, size: [u32; 2]) -> Option<Self> {
        let extent = extent.settled(CELL)?;
        let [left, top, right, bottom] = extent.rect;
        let [width, height] = size.map(f64::from);
        let room = width.min(height) * (1.0 - 2.0 * ROOM);
        let more = width.min(height) - room;
        let unit = ((right - left) / (width - more).max(1.0))
            .max((bottom - top) / (height - more).max(1.0))
            .max(1e-3);
        Some(Self {
            size,
            cell: extent.cell,
            corner: [
                (left + right - width * unit) * 0.5,
                (top + bottom - height * unit) * 0.5,
            ],
            right: [unit, 0.0],
            down: [0.0, unit],
        })
    }

    /// Paints it, with the paper or without. `None` when `stop` says that
    /// nobody waits for it any more, or it cannot be that large.
    #[must_use]
    pub fn paint(
        &self,
        world: &World,
        paper: bool,
        stop: &(dyn Fn(f32) -> bool + Sync),
    ) -> Option<RasterTile2D> {
        self.paint_tiles(stop, |cell| {
            let shown = Shown::of(world, cell);
            if paper { shown } else { shown.without_paper() }
        })
    }

    /// Paints it from what `shown` says the cells show.
    fn paint_tiles(
        &self,
        stop: &(dyn Fn(f32) -> bool + Sync),
        shown: impl Fn(&Cell) -> Shown + Sync,
    ) -> Option<RasterTile2D> {
        let [width, height] = self.size.map(|v| v as usize);
        let sight = self.sight(true)?;
        let mut out = RasterTile2D::new(self.size[0], self.size[1], PixelFormat::Rgba8).ok()?;
        let bytes = out.bytes_mut()?;
        // As many rows at a time as a tile is high, so that few tiles are
        // in memory at once.
        let finer = sight.down[0].hypot(sight.down[1]).max(1e-6);
        let rows = ((CELL / finer) as usize).clamp(16, 1024);
        let mut tiles: HashMap<[i64; 2], Pixels> = HashMap::new();
        for (band, part) in bytes.chunks_mut(rows * width * 4).enumerate() {
            let top = band * rows;
            if stop(top as f32 / height as f32) {
                return None;
            }
            let count = part.len() / (width * 4);
            let wanted = sight.tiles(width, [top, top + count]);
            tiles.retain(|at, _| wanted.contains(at));
            let new: Vec<[i64; 2]> = wanted
                .into_iter()
                .filter(|at| !tiles.contains_key(at))
                .collect();
            let halt = || stop(top as f32 / height as f32);
            let made = split(&new, |at| {
                Pixels::of(shown(&sight.first.beside(*at)), &halt)
            });
            for (at, pixels) in new.into_iter().zip(made) {
                tiles.insert(at, pixels?);
            }
            sight.rows(&tiles, top, width, part);
        }
        Some(out)
    }

    /// Which level is painted for it, and where it lies there: with
    /// `still`, on the pixels of the tiles themselves where it can.
    fn sight(&self, still: bool) -> Option<Sight> {
        let unit = self.right[0].hypot(self.right[1]);
        if !unit.is_finite() || unit <= 0.0 || self.size.contains(&0) {
            return None;
        }
        let whole = (-unit.log2()).round();
        let exact = still
            && (-unit.log2() - whole).abs() < 1e-4
            && self.right[0] > 0.0
            && self.right[1].abs() < unit * 1e-6
            && self.down[0].abs() < unit * 1e-6
            && self.down[1] > 0.0;
        let by = if exact {
            whole
        } else {
            (FINER / unit).log2().ceil()
        };
        let first = self.cell.at_level(self.cell.level + by as i64);
        let map: Map = self.cell.map(&first)?;
        let scale = |way: [f64; 2]| way.map(|v| v * map.scale);
        let corner = map.at(self.corner);
        Some(Sight {
            first,
            corner: if exact {
                corner.map(f64::round)
            } else {
                corner
            },
            right: scale(self.right),
            down: scale(self.down),
            exact,
        })
    }
}

impl Sight {
    fn at(&self, x: f64, y: f64) -> [f64; 2] {
        [0, 1].map(|axis| self.corner[axis] + self.right[axis] * x + self.down[axis] * y)
    }

    /// The tiles under the rows `rows` of a picture `width` pixels wide.
    fn tiles(&self, width: usize, rows: [usize; 2]) -> Vec<[i64; 2]> {
        let (width, [top, bottom]) = (width as f64, rows.map(|v| v as f64));
        let corners = [[0.0, top], [width, top], [width, bottom], [0.0, bottom]]
            .map(|[x, y]| self.at(x, y).map(|v| v / CELL));
        let span = |axis: usize| {
            let least = corners.iter().map(|at| at[axis]).fold(f64::MAX, f64::min);
            let most = corners.iter().map(|at| at[axis]).fold(f64::MIN, f64::max);
            // A hair more, for pixels that are read between two.
            ((least - 1e-3).floor() as i64)..((most + 1e-3).ceil() as i64)
        };
        // Where a tile's middle lies in the picture, to leave out those of
        // a turned picture that only its box touches.
        let turned = self.right[0] * self.down[1] - self.right[1] * self.down[0];
        let far = CELL * std::f64::consts::FRAC_1_SQRT_2 / self.right[0].hypot(self.right[1]) + 2.0;
        let near = |[x, y]: [i64; 2]| {
            let [x, y] = [
                (x as f64 + 0.5) * CELL - self.corner[0],
                (y as f64 + 0.5) * CELL - self.corner[1],
            ];
            let across = (x * self.down[1] - y * self.down[0]) / turned;
            let along = (y * self.right[0] - x * self.right[1]) / turned;
            (-far..width + far).contains(&across) && (top - far..bottom + far).contains(&along)
        };
        span(1)
            .flat_map(|y| span(0).map(move |x| [x, y]))
            .filter(|at| near(*at))
            .collect()
    }

    /// The rows from `top` on that `out` has room for.
    fn rows(&self, tiles: &HashMap<[i64; 2], Pixels>, top: usize, width: usize, out: &mut [u8]) {
        let lines: Vec<usize> = (0..out.len() / (width * 4)).collect();
        let painted = split(&lines, |line| self.row(tiles, top + line, width));
        for (row, painted) in out.chunks_mut(width * 4).zip(painted) {
            row.copy_from_slice(&painted);
        }
    }

    /// One row of the picture.
    fn row(&self, tiles: &HashMap<[i64; 2], Pixels>, row: usize, width: usize) -> Vec<u8> {
        let mut out = Vec::with_capacity(width * 4);
        let mut last: Option<([i64; 2], &Pixels)> = None;
        let mut read = |at: [f64; 2], sum: &mut [f32; 4], share: f32| {
            let tile = at.map(|v| (v / CELL).floor() as i64);
            let pixels = match last {
                Some((there, pixels)) if there == tile => pixels,
                _ => {
                    let Some(pixels) = tiles.get(&tile) else {
                        return;
                    };
                    last = Some((tile, pixels));
                    pixels
                }
            };
            match pixels {
                Pixels::Flat(color) => {
                    for (sum, value) in sum.iter_mut().zip(color) {
                        *sum += value * share;
                    }
                }
                Pixels::Some(pixels) => {
                    let within = [0, 1].map(|axis| at[axis] - tile[axis] as f64 * CELL + RIM - 0.5);
                    between(pixels, within, sum, share);
                }
            }
        };
        for x in 0..width {
            let mut sum = [0.0_f32; 4];
            let (x, y) = (x as f64, row as f64);
            if self.exact {
                read(self.at(x + 0.5, y + 0.5), &mut sum, 1.0);
            } else {
                for (dx, dy) in [(0.25, 0.25), (0.75, 0.25), (0.25, 0.75), (0.75, 0.75)] {
                    read(self.at(x + dx, y + dy), &mut sum, 0.25);
                }
            }
            let alpha = sum[3];
            let color = |value: f32| match alpha {
                a if a >= 255.0 => (value + 0.5) as u8,
                a if a <= 0.0 => 0,
                a => (value * 255.0 / a + 0.5) as u8,
            };
            let [r, g, b, a] = sum;
            out.extend([color(r), color(g), color(b), (a + 0.5) as u8]);
        }
        out
    }
}

/// Adds `share` of what is at `at`, between four pixels of a tile.
fn between(pixels: &[u8], at: [f64; 2], sum: &mut [f32; 4], share: f32) {
    const SIDE: usize = super::tile::SIDE;
    let [x, y] = at.map(|v| v.clamp(0.0, (SIDE - 1) as f64));
    let (left, top) = (x as usize, y as usize);
    let (dx, dy) = ((x - left as f64) as f32, (y - top as f64) as f32);
    for (x, y, part) in [
        (left, top, (1.0 - dx) * (1.0 - dy)),
        (left + 1, top, dx * (1.0 - dy)),
        (left, top + 1, (1.0 - dx) * dy),
        (left + 1, top + 1, dx * dy),
    ] {
        if part <= 0.0 {
            continue;
        }
        let from = (y.min(SIDE - 1) * SIDE + x.min(SIDE - 1)) * 4;
        let [r, g, b, a] = [0, 1, 2, 3].map(|channel| f32::from(pixels[from + channel]));
        let part = part * share;
        let over = part * a / 255.0;
        sum[0] += r * over;
        sum[1] += g * over;
        sum[2] += b * over;
        sum[3] += a * part;
    }
}

/// All of the drawing of `picture` in a picture of `size`, as the cards of
/// files and materials show it. Its paper alone when there is nothing.
#[must_use]
pub fn whole(
    arena: &Arena,
    picture: EntityId,
    size: [u32; 2],
    paper: bool,
    stop: &(dyn Fn(f32) -> bool + Sync),
) -> Option<RasterTile2D> {
    let mut world = World::default();
    world.follow(arena, picture);
    let all = world.extent();
    let frame = all.and_then(|extent| Frame::around(&extent, size));
    let frame = frame.unwrap_or(Frame {
        size,
        cell: Cell::default(),
        corner: [0.0; 2],
        right: [1.0, 0.0],
        down: [0.0, 1.0],
    });
    frame.paint(&world, paper, stop)
}

/// All of the lines of `layer` in a picture `side` pixels a side, over the
/// checkerboard, as the Layer palette shows it: as large as they fit in,
/// however far in they were drawn. `None` when there are none, or `stop`
/// says nobody waits for it any more.
#[must_use]
pub fn thumbnail(
    world: &World,
    layer: EntityId,
    side: u32,
    stop: &(dyn Fn(f32) -> bool + Sync),
) -> Option<Vec<u8>> {
    let frame = Frame::around(&world.extent_of(layer)?, [side; 2])?;
    let tile = frame.paint_tiles(stop, |cell| Shown::of_layer(world, cell, layer))?;
    let mut out = Vec::with_capacity(tile.bytes()?.len());
    for (index, px) in tile.bytes()?.as_chunks::<4>().0.iter().enumerate() {
        let (x, y) = (index as u32 % side, index as u32 / side);
        let color = px.map(|v| f32::from(v) / 255.0);
        out.extend(preview::over_checks(x, y, color));
    }
    Some(out)
}
