//! Pixels on an endless canvas.
//!
//! What is painted on a raster layer is kept in panes. A [`Pane`] holds the
//! pixels of one cell, as many as the cell has units, at the level they
//! were painted at, and there is one only where something was painted. So
//! a layer is a sparse pyramid of tiles: coarse ones where one painted from
//! far out, fine ones where one went in.
//!
//! Finer panes do not simply lie over coarser ones: who zooms out and
//! paints over small things covers them. So each pane has a number, as a
//! line has ([`super::Line::order`]), and a later one lies on top whatever
//! the levels of the two. To paint over, a pane lays its colors; to rub
//! out what lies under it, in finer panes too, it has holes: how much of
//! what is under is taken away first.
//!
//! Nothing gets sharper when it is enlarged. A pane looked at from nearer
//! is read smoothly between its pixels, and over those of the panes beside
//! it, so no edge shows where two meet ([`Near`]). Twenty levels in a tile
//! lies within a part of a pixel so small that it has one color
//! ([`Flat`]). From further out a pane is shown by reduced copies of it,
//! made once.

use std::sync::{Arc, OnceLock};

use sue_core::{ComponentData, ComponentKind, Entity, EntityId, PixelFormat, RasterTile2D, Value};

use super::CELL;
use super::cell::{Cell, Map};
use super::cover::{ROW, SIDE};
use super::paint::{CLEAR, Px};

/// The class of a pane's entity.
pub const CLASS: &str = "sue.paint.pane";

/// The number of a pane (`Int`, on its entity).
pub(super) const ORDER: &str = "pane.order";

/// How many pixels a pane is wide and high: as many as a cell has units.
pub(super) const WIDE: usize = CELL as usize;

/// How many rows its holes take below its pixels, a byte for each pixel.
pub(super) const HOLES: usize = WIDE / 4;

/// Where the holes begin in its bytes.
pub(super) const PAST: usize = WIDE * WIDE * 4;

/// What one pixel does to what is under it: `px * keep + add`, the color
/// with its alpha multiplied in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Stain {
    pub add: Px,
    pub keep: f32,
}

impl Stain {
    pub const NONE: Self = Self {
        add: CLEAR,
        keep: 1.0,
    };

    /// What ink (its opacity beside it) does that covers `share` of a
    /// pixel, or an eraser as strong.
    #[inline]
    pub fn ink(share: f32, ink: Px, erases: bool) -> Self {
        let alpha = share * ink[3];
        let add = match erases {
            true => CLEAR,
            false => [ink[0] * alpha, ink[1] * alpha, ink[2] * alpha, alpha],
        };
        Self {
            add,
            keep: 1.0 - alpha,
        }
    }

    /// Lays it onto `px`.
    #[inline]
    pub fn lay(&self, px: &mut Px) {
        for (px, add) in px.iter_mut().zip(self.add) {
            *px = *px * self.keep + add;
        }
    }

    /// Nothing of what is under it is left.
    pub fn hides(&self) -> bool {
        self.keep <= 1e-4
    }

    /// As much of it as `share` of a pixel has.
    fn shared(self, share: f32) -> Self {
        Self {
            add: self.add.map(|v| v * share),
            keep: 1.0 - (1.0 - self.keep) * share,
        }
    }
}

/// The pixels of one cell.
#[derive(Debug)]
pub(super) struct Pane {
    /// The entity it is kept in.
    pub id: EntityId,
    /// Its cell.
    pub home: Arc<Cell>,
    /// Its place in its layer: a pane or a line of a higher number lies on
    /// top, whatever the levels of the two.
    pub order: i64,
    /// Straight colors, [`WIDE`] rows of them, and below them [`HOLES`]
    /// rows of a byte for each pixel, when it takes anything away.
    pub raster: RasterTile2D,
    /// What is left of it from further out.
    small: OnceLock<Small>,
}

/// A pane at a quarter of its size, an eighth, and so on to one pixel.
#[derive(Debug)]
struct Small {
    add: Vec<Vec<[u16; 4]>>,
    /// What each pixel leaves of what is under it, when that is not told
    /// by its alpha.
    keep: Option<Vec<Vec<u16>>>,
}

/// How many levels further out the first reduced copy is for.
const FIRST: u32 = 2;

/// How many levels further out a pane is one pixel.
const DOT: u32 = WIDE.trailing_zeros();

/// Whether `raster` can be the pixels of a pane.
pub(super) fn fits(raster: &RasterTile2D) -> bool {
    let high = raster.height() as usize;
    raster.format() == PixelFormat::Rgba8
        && raster.width() as usize == WIDE
        && (high == WIDE || high == WIDE + HOLES)
}

/// The pixel `at` of a pane's bytes.
#[inline]
pub(super) fn stain(bytes: &[u8], at: usize) -> Stain {
    const TO: f32 = 1.0 / 255.0;
    let [r, g, b, a] = [0, 1, 2, 3].map(|channel| f32::from(bytes[at * 4 + channel]) * TO);
    let left = (bytes.get(PAST + at)).map_or(1.0, |hole| f32::from(255 - hole) * TO);
    Stain {
        add: [r * a, g * a, b * a, a],
        keep: (1.0 - a) * left,
    }
}

impl Pane {
    pub fn new(id: EntityId, home: Arc<Cell>, order: i64, raster: RasterTile2D) -> Self {
        Self {
            id,
            home,
            order,
            raster,
            small: OnceLock::new(),
        }
    }

    /// The pane `entity` keeps, in the cell `home`.
    pub fn of(entity: &Entity, home: &Arc<Cell>) -> Option<Self> {
        if entity.class() != CLASS {
            return None;
        }
        let order = match entity.property(ORDER) {
            Some(Value::Int(order)) => *order,
            _ => return None,
        };
        let raster = entity
            .component(ComponentKind::RasterTile2D)
            .and_then(ComponentData::as_raster)
            .filter(|raster| fits(raster))?;
        Some(Self::new(
            entity.id(),
            Arc::clone(home),
            order,
            raster.clone(),
        ))
    }

    pub fn bytes(&self) -> &[u8] {
        self.raster.bytes().unwrap_or_default()
    }

    fn has_holes(&self) -> bool {
        self.raster.height() as usize > WIDE
    }

    /// The box around its colors, in units of its cell.
    pub fn rect(&self) -> Option<[f64; 4]> {
        let mut out: Option<[usize; 4]> = None;
        for (y, row) in self
            .bytes()
            .as_chunks::<{ WIDE * 4 }>()
            .0
            .iter()
            .take(WIDE)
            .enumerate()
        {
            if is_empty(row) {
                continue;
            }
            let row = row.as_chunks::<4>().0;
            let Some(first) = row.iter().position(|px| px[3] > 0) else {
                continue;
            };
            let end = row.iter().rposition(|px| px[3] > 0).unwrap_or(first) + 1;
            let [left, top, right, _] = out.unwrap_or([first, y, end, y]);
            out = Some([left.min(first), top, right.max(end), y + 1]);
        }
        out.map(|rect| rect.map(|v| v as f64))
    }

    /// Lays it onto the pixels of a tile that is as far in as it or
    /// further out, where `map` takes its units.
    pub fn lay(&self, map: &Map, pixels: &mut [Px]) {
        let bytes = self.bytes();
        if bytes.len() < PAST {
            return;
        }
        let out = (-map.scale.log2()).round().max(0.0) as u32;
        // With the rim of the tile.
        let [left, top] = map.shift.map(|v| v + 1.0);
        if out > DOT {
            // A part of one pixel.
            let inside = |v: f64| (0.0..SIDE as f64).contains(&v);
            if inside(left) && inside(top) {
                let share = 0.25_f32.powi((out - DOT) as i32);
                let small = self.small.get_or_init(|| Small::of(bytes));
                let at = top as usize * ROW + left as usize;
                (small.at(DOT, 0).shared(share)).lay(&mut pixels[at]);
            }
            return;
        }
        let side = WIDE >> out;
        let [left, top] = [left, top].map(|v| v as i64);
        let span = |from: i64| {
            let first = (-from).max(0) as usize;
            first..((SIDE as i64 - from).clamp(0, side as i64) as usize).max(first)
        };
        let (across, down) = (span(left), span(top));
        if across.is_empty() {
            return;
        }
        let first = (left + across.start as i64) as usize;
        for y in down {
            let row = (top + y as i64) as usize * ROW + first;
            let row = &mut pixels[row..row + across.len()];
            match out {
                0 => {
                    let from = y * WIDE;
                    let here = &bytes[(from + across.start) * 4..(from + across.end) * 4];
                    if !self.has_holes() && is_empty(here) {
                        continue;
                    }
                    for (px, x) in row.iter_mut().zip(across.clone()) {
                        stain(bytes, from + x).lay(px);
                    }
                }
                1 => {
                    for (px, x) in row.iter_mut().zip(across.clone()) {
                        average(bytes, [x * 2, y * 2], 2).lay(px);
                    }
                }
                _ => {
                    let small = self.small.get_or_init(|| Small::of(bytes));
                    for (px, x) in row.iter_mut().zip(across.clone()) {
                        small.at(out, y * side + x).lay(px);
                    }
                }
            }
        }
    }
}

/// Nothing but zeros, told quickly.
pub(super) fn is_empty(bytes: &[u8]) -> bool {
    let (wide, rest) = bytes.as_chunks::<64>();
    wide.iter().all(|part| *part == [0; 64]) && rest.iter().all(|byte| *byte == 0)
}

/// The square of `side` pixels at `[x, y]` as one.
fn average(bytes: &[u8], [x, y]: [usize; 2], side: usize) -> Stain {
    let (mut add, mut keep) = (CLEAR, 0.0);
    for y in y..y + side {
        for x in x..x + side {
            let one = stain(bytes, y * WIDE + x);
            for (add, one) in add.iter_mut().zip(one.add) {
                *add += one;
            }
            keep += one.keep;
        }
    }
    let share = 1.0 / (side * side) as f32;
    Stain {
        add: add.map(|v| v * share),
        keep: keep * share,
    }
}

impl Small {
    fn of(bytes: &[u8]) -> Self {
        let wide = |v: f32| (v.clamp(0.0, 1.0) * 65535.0 + 0.5) as u16;
        let holes = bytes.len() > PAST;
        let (mut add, mut keep) = (Vec::new(), Vec::new());
        let mut side = WIDE >> FIRST;
        let mut here: Vec<Stain> = (0..side * side)
            .map(|at| average(bytes, [at % side * 4, at / side * 4], 4))
            .collect();
        loop {
            add.push(here.iter().map(|one| one.add.map(wide)).collect());
            if holes {
                keep.push(here.iter().map(|one| wide(one.keep)).collect());
            }
            if side == 1 {
                break;
            }
            let half = side / 2;
            here = (0..half * half)
                .map(|at| {
                    let first = at / half * 2 * side + at % half * 2;
                    let four = [first, first + 1, first + side, first + side + 1];
                    let mut out = Stain {
                        add: CLEAR,
                        keep: 0.0,
                    };
                    for one in four.map(|at| here[at]) {
                        for (out, one) in out.add.iter_mut().zip(one.add) {
                            *out += one * 0.25;
                        }
                        out.keep += one.keep * 0.25;
                    }
                    out
                })
                .collect();
            side = half;
        }
        Self {
            add,
            keep: holes.then_some(keep),
        }
    }

    /// The pixel `at` of the copy for `out` levels further out.
    #[inline]
    fn at(&self, out: u32, at: usize) -> Stain {
        const TO: f32 = 1.0 / 65535.0;
        let copy = (out - FIRST) as usize;
        let add = self.add[copy][at].map(|v| f32::from(v) * TO);
        Stain {
            add,
            keep: match &self.keep {
                Some(keep) => f32::from(keep[copy][at]) * TO,
                None => 1.0 - add[3],
            },
        }
    }
}

/// What is beside the cell of a pane that is looked at from nearer.
#[derive(Clone, Debug)]
pub(super) enum Beside {
    /// Nothing was painted there.
    Nothing,
    /// Panes that do not go on where this one ends: it is read as if its
    /// own last pixels did.
    Edge,
    /// The pane it goes on in.
    Pane(Arc<Pane>),
}

/// A pane, and the ones beside it, looked at from nearer than it was
/// painted.
#[derive(Debug)]
pub(super) struct Near {
    /// That of the pane, or of the last one beside it where there is none.
    pub order: i64,
    /// The cells around it, row after row, and itself in the middle.
    pub cells: [Beside; 9],
    /// Takes its units to the tile's.
    pub map: Map,
}

/// The pixels a tile is read from that is nearer than they were painted.
#[derive(Debug)]
pub(super) struct Window {
    /// The first of them, and how many there are across and down.
    first: [i64; 2],
    size: [usize; 2],
    add: Vec<Px>,
    /// What they keep, when their alpha does not tell.
    keep: Option<Vec<f32>>,
    /// They hide all that is under them.
    pub hides: bool,
    /// There is nothing on them.
    pub is_empty: bool,
}

/// The first of the four pixels the place `at` is read from, and how much
/// of each: smooth, and nearly as sharp as the pixels are.
fn between(at: f64) -> (i64, [f32; 4]) {
    let at = at - 0.5;
    let first = at.floor();
    let t = (at - first) as f32;
    let near = |x: f32| ((7.0 * x - 12.0) * x * x + 16.0 / 3.0) / 6.0;
    let far = |x: f32| (((-7.0 / 3.0 * x + 12.0) * x - 20.0) * x + 32.0 / 3.0) / 6.0;
    let u = 1.0 - t;
    (
        first as i64 - 1,
        [far(1.0 + t), near(t), near(u), far(1.0 + u)],
    )
}

/// Which of the three cells of a row or column the pixel `at` is in.
fn part(at: i64) -> usize {
    match at {
        ..0 => 0,
        0..512 => 1,
        _ => 2,
    }
}

impl Near {
    /// The cells around the one `map` takes to a tile that the tile is
    /// read from: first and last of the three across, and down.
    pub fn parts(map: &Map) -> [[usize; 2]; 2] {
        [0, 1].map(|axis| {
            let at = |pixel: usize| between(unit(map, axis, pixel)).0;
            [part(at(0)), part(at(SIDE - 1) + 3)]
        })
    }

    fn has_holes(&self) -> bool {
        (self.cells.iter()).any(|cell| matches!(cell, Beside::Pane(pane) if pane.has_holes()))
    }

    /// The pixel `at`, which may be one of a cell beside it.
    fn read(&self, [x, y]: [i64; 2]) -> Stain {
        let wide = WIDE as i64;
        let from = |pane: &Pane, x: i64, y: i64| {
            let bytes = pane.bytes();
            if bytes.len() < PAST {
                return Stain::NONE;
            }
            stain(bytes, y as usize * WIDE + x as usize)
        };
        match &self.cells[part(y) * 3 + part(x)] {
            Beside::Nothing => Stain::NONE,
            Beside::Pane(pane) => from(pane, x.rem_euclid(wide), y.rem_euclid(wide)),
            Beside::Edge => match &self.cells[4] {
                Beside::Pane(pane) => from(pane, x.clamp(0, wide - 1), y.clamp(0, wide - 1)),
                _ => Stain::NONE,
            },
        }
    }

    /// What it is at `at`, in its units.
    pub fn at(&self, at: [f64; 2]) -> Stain {
        let [(x, across), (y, down)] = at.map(between);
        let mut out = Stain {
            add: CLEAR,
            keep: 0.0,
        };
        for (y, down) in (y..).zip(down) {
            for (x, across) in (x..).zip(across) {
                let one = self.read([x, y]);
                for (out, one) in out.add.iter_mut().zip(one.add) {
                    *out += one * across * down;
                }
                out.keep += one.keep * across * down;
            }
        }
        held(out.add, out.keep)
    }

    /// What a tile is read from.
    pub fn window(&self) -> Window {
        let span = |axis: usize| {
            let at = |pixel: usize| between(unit(&self.map, axis, pixel)).0;
            (at(0), at(SIDE - 1) + 4)
        };
        let [(x0, x1), (y0, y1)] = [0, 1].map(span);
        let size = [(x1 - x0) as usize, (y1 - y0) as usize];
        let mut add = Vec::with_capacity(size[0] * size[1]);
        let mut keep = self.has_holes().then(Vec::new);
        let (mut hides, mut is_empty) = (true, true);
        for y in y0..y1 {
            for x in x0..x1 {
                let one = self.read([x, y]);
                hides &= one.hides();
                is_empty &= one == Stain::NONE;
                add.push(one.add);
                if let Some(keep) = &mut keep {
                    keep.push(one.keep);
                }
            }
        }
        Window {
            first: [x0, y0],
            size,
            add,
            keep,
            hides,
            is_empty,
        }
    }
}

/// Where the middle of `pixel` of a tile is, in the units `map` takes to
/// it.
fn unit(map: &Map, axis: usize, pixel: usize) -> f64 {
    (pixel as f64 - 0.5 - map.shift[axis]) / map.scale
}

/// The values read between pixels, which may be a little past the largest
/// there are, as they can be.
#[inline]
fn held(add: Px, keep: f32) -> Stain {
    let alpha = add[3].clamp(0.0, 1.0);
    let [r, g, b] = [0, 1, 2].map(|channel| add[channel].clamp(0.0, alpha));
    Stain {
        add: [r, g, b, alpha],
        keep: keep.clamp(0.0, 1.0 - alpha),
    }
}

impl Window {
    /// Lays them onto the pixels of the tile `map` takes them to.
    pub fn lay(&self, map: &Map, pixels: &mut [Px]) {
        if self.is_empty {
            return;
        }
        let [wide, high] = self.size;
        let ways = [0, 1].map(|axis| {
            (0..SIDE)
                .map(|pixel| {
                    let (first, parts) = between(unit(map, axis, pixel));
                    ((first - self.first[axis]) as usize, parts)
                })
                .collect::<Vec<_>>()
        });
        // Each row as wide as the tile first, then the rows of the tile.
        let across = |from: usize| ways[0].iter().map(move |(at, parts)| (from + at, parts));
        let mut add = Vec::with_capacity(high * SIDE);
        for row in 0..high {
            add.extend(across(row * wide).map(|(at, parts)| {
                let mut out = CLEAR;
                for (one, part) in self.add[at..at + 4].iter().zip(parts) {
                    for (out, one) in out.iter_mut().zip(one) {
                        *out += one * part;
                    }
                }
                out
            }));
        }
        let keep = self.keep.as_ref().map(|keep| {
            let mut wider = Vec::with_capacity(high * SIDE);
            for row in 0..high {
                wider.extend(across(row * wide).map(|(at, parts)| {
                    let four = keep[at..at + 4].iter().zip(parts);
                    four.map(|(one, part)| one * part).sum::<f32>()
                }));
            }
            wider
        });
        for (row, (first, parts)) in ways[1].iter().enumerate() {
            let rows = [0, 1, 2, 3].map(|by| &add[(first + by) * SIDE..][..SIDE]);
            let out = &mut pixels[row * ROW..][..SIDE];
            for (x, px) in out.iter_mut().enumerate() {
                let mut sum = CLEAR;
                for (row, part) in rows.iter().zip(parts) {
                    for (sum, one) in sum.iter_mut().zip(row[x]) {
                        *sum += one * part;
                    }
                }
                let kept = match &keep {
                    Some(keep) => (0..4)
                        .map(|by| keep[(first + by) * SIDE + x] * parts[by])
                        .sum(),
                    None => 1.0 - sum[3],
                };
                held(sum, kept).lay(px);
            }
        }
    }
}

/// A pane looked at from so near that a tile has one color of it.
#[derive(Clone, Copy, Debug)]
pub(super) struct Flat {
    /// That of the pane.
    pub order: i64,
    /// The level of the pane.
    pub level: i64,
    /// What it does all over the tile.
    pub stain: Stain,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A pane with `px` where `at` says so.
    fn pane(px: impl Fn(usize, usize) -> [u8; 4]) -> Arc<Pane> {
        let bytes = (0..WIDE * WIDE)
            .flat_map(|at| px(at % WIDE, at / WIDE))
            .collect();
        let side = WIDE as u32;
        let raster = RasterTile2D::from_bytes(side, side, PixelFormat::Rgba8, bytes).unwrap();
        let home = Arc::new(Cell::default());
        Arc::new(Pane::new(EntityId::NIL, home, 1, raster))
    }

    fn laid(pane: &Pane, tile: &Cell) -> Vec<Px> {
        let mut pixels = vec![CLEAR; ROW * SIDE];
        pane.lay(&pane.home.map(tile).unwrap(), &mut pixels);
        pixels
    }

    #[test]
    fn what_is_read_between_pixels_adds_up() {
        for at in 0..64 {
            let (_, parts) = between(f64::from(at) / 64.0);
            assert!((parts.iter().sum::<f32>() - 1.0).abs() < 1e-5);
        }
    }

    #[test]
    fn a_pane_from_further_out_keeps_as_much_paint() {
        let pane = pane(|x, y| {
            if (100..300).contains(&x) && (40..90).contains(&y) {
                [200, 100, 50, 128]
            } else {
                [0; 4]
            }
        });
        let all = |pixels: &[Px]| -> f64 { pixels.iter().map(|px| f64::from(px[3])).sum() };
        let whole = all(&laid(&pane, &Cell::default()));
        assert!((whole - 200.0 * 50.0 * 128.0 / 255.0).abs() < 1.0);
        for up in 1..=11 {
            let here = all(&laid(&pane, &Cell::default().above(up))) * 4.0_f64.powi(up as i32);
            assert!((here / whole - 1.0).abs() < 0.01, "{up}: {here} {whole}");
        }
        assert_eq!(pane.rect(), Some([100.0, 40.0, 300.0, 90.0]));
    }

    #[test]
    fn a_pane_from_nearer_is_as_it_is_in_the_middle_of_a_color() {
        let pane = pane(|x, _| {
            if x < 256 {
                [255, 0, 0, 255]
            } else {
                [0, 0, 255, 128]
            }
        });
        for down in [2, 3, 9, 15, 19] {
            // A tile in the left half and one in the right, neither next to
            // where they meet.
            for (x, color) in [(0.1, [1.0, 0.0, 0.0, 1.0]), (0.9, [0.0, 0.0, 0.5, 0.5])] {
                let first = Cell::default().below(down);
                let by = (2.0_f64.powi(down as i32) * x) as i64;
                let tile = first.beside([by, by]);
                let near = Near {
                    order: 1,
                    cells: std::array::from_fn(|at| match at {
                        4 => Beside::Pane(Arc::clone(&pane)),
                        _ => Beside::Edge,
                    }),
                    map: pane.home.map(&tile).unwrap(),
                };
                let mut pixels = vec![CLEAR; ROW * SIDE];
                near.window().lay(&near.map, &mut pixels);
                for at in [0, 250, 513] {
                    for (is, wanted) in pixels[at * ROW + at].iter().zip(color) {
                        assert!((is - wanted).abs() < 0.003, "{down} {x} {at}");
                    }
                }
            }
        }
    }
}
