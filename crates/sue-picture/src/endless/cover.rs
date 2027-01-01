//! How much of each pixel of a tile one line covers.
//!
//! The coverage follows the distance to the line's rim, as
//! [`sue_brush::raster::RoundTip`] has it: averaged over one pixel across
//! the line, so a line of any width, thinner than a pixel too, is even
//! along its way. Where a line crosses itself the stronger coverage
//! counts, so it never darkens there.

use super::CELL;
use super::cell::Map;
use super::line::{Knot, Line, Piece, around, bend, halves};
use super::stamp::{Chain, Disc, Stamp, fade};

/// How many pixels a tile is wide and high: a cell and a rim of one pixel
/// around it, so a tile drawn a little smaller or larger than it is meets
/// the next one without a seam.
pub const SIDE: usize = 514;

/// Pixels in a row of the buffers: [`SIDE`] up to whole runs.
pub(super) const ROW: usize = 528;

/// Pixels in a run: what is looked at and painted at once.
pub(super) const RUN: usize = 16;

/// How far a straight piece may be from the curve it stands for, in
/// pixels, and how far as a part of what a soft line fades over there.
const FLAT: f64 = 0.05;
const SOFT: f64 = 1.0 / 1024.0;

/// How far the farthest pixel of a tile is from its middle, and a rim.
pub(super) const ACROSS: f64 = 365.0;

/// The coverage of one line over a tile.
pub struct Cover {
    pub(super) px: Vec<f32>,
    /// The runs of each row that have anything, a bit each.
    pub(super) runs: Vec<u64>,
    /// The color of each pixel, when it is not that of the line.
    pub(super) tint: Option<Vec<[u8; 3]>>,
}

impl Default for Cover {
    fn default() -> Self {
        Self {
            px: vec![0.0; ROW * SIDE],
            runs: vec![0; SIDE],
            tint: None,
        }
    }
}

/// A part of a tile's pixels: rows and columns, the last ones left out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    /// First column.
    pub x0: usize,
    /// First row.
    pub y0: usize,
    /// The column after the last.
    pub x1: usize,
    /// The row after the last.
    pub y1: usize,
}

/// The places on a tile where something is different: a bit for each run
/// of pixels in each row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Marks(pub(super) Vec<u64>);

impl Marks {
    /// Nowhere.
    #[must_use]
    pub fn none() -> Self {
        Self(vec![0; SIDE])
    }

    /// The run `run` of `row` alone.
    #[must_use]
    pub fn one(row: usize, run: usize) -> Self {
        let mut one = Self::none();
        one.0[row] = 1 << run;
        one
    }

    /// These and `other`.
    pub fn add(&mut self, other: &Self) {
        for (runs, more) in self.0.iter_mut().zip(&other.0) {
            *runs |= more;
        }
    }

    /// The box around them, `None` when there is nothing.
    #[must_use]
    pub fn around(&self) -> Option<Rect> {
        let first = self.0.iter().position(|runs| *runs != 0)?;
        let last = self.0.iter().rposition(|runs| *runs != 0)?;
        let all = self.0.iter().fold(0, |all, runs| all | runs);
        let end = 64 - all.leading_zeros() as usize;
        Some(Rect {
            x0: all.trailing_zeros() as usize * RUN,
            y0: first,
            x1: (end * RUN).min(SIDE),
            y1: last + 1,
        })
    }

    /// Each row's stretches of pixels: row, first, and the one after the
    /// last.
    pub(super) fn spans(&self) -> impl Iterator<Item = (usize, usize, usize)> {
        self.0.iter().enumerate().flat_map(|(row, runs)| {
            let mut left = *runs;
            std::iter::from_fn(move || {
                if left == 0 {
                    return None;
                }
                let from = left.trailing_zeros() as usize;
                let count = (left >> from).trailing_ones() as usize;
                left &= !((u64::MAX >> (64 - count)) << from);
                Some((row, from * RUN, ((from + count) * RUN).min(SIDE)))
            })
        })
    }
}

/// How much ink a soft line has left `far` from its middle, without the
/// average over a pixel (for a line so large that a pixel is nothing).
pub(super) fn faded(far: f64, r: f64, hardness: f64) -> f64 {
    let inner = hardness.min(0.98) * r;
    let v = ((far - inner) / (r - inner).max(1e-9)).clamp(0.0, 1.0);
    1.0 - v * v * (3.0 - 2.0 * v)
}

impl std::fmt::Debug for Cover {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Cover").finish_non_exhaustive()
    }
}

impl Cover {
    /// Empties it where anything is.
    pub fn clear(&mut self) {
        for (row, runs) in self.runs.iter_mut().enumerate() {
            let mut left = std::mem::take(runs);
            while left != 0 {
                let run = left.trailing_zeros() as usize;
                left &= left - 1;
                let at = row * ROW + run * RUN;
                self.px[at..at + RUN].fill(0.0);
            }
        }
        self.tint = None;
    }

    /// Covers all of it by `share` at least.
    pub fn at_least(&mut self, share: f32) {
        if share <= 0.0 {
            return;
        }
        for row in 0..SIDE {
            for px in &mut self.px[row * ROW..row * ROW + SIDE] {
                *px = px.max(share);
            }
            self.mark_row(row);
        }
    }

    /// Marks all of `row`.
    pub fn mark_row(&mut self, row: usize) {
        self.mark(row, 0, SIDE);
    }

    #[inline]
    pub(super) fn mark(&mut self, row: usize, from: usize, to: usize) {
        let (first, last) = (from / RUN, (to - 1) / RUN);
        self.runs[row] |= (u64::MAX >> (63 - (last - first))) << first;
    }

    /// Draws a line's path, `map` taking it to the tile's cell; `true`
    /// when there is anything of it.
    pub fn path(&mut self, line: &Line, map: &Map) -> bool {
        if line.is_hard() {
            let mut any = false;
            walk(line, map, None, &mut |stamp| {
                any |= self.stamp(&stamp, None);
            });
            any
        } else {
            let hardness = f64::from(line.hardness);
            self.stamps(&soft(line, map, hardness), hardness)
        }
    }

    /// A line under a pixel wide and high: a dot as strong as the line is
    /// large, shared out over the pixels it lies between.
    pub fn dot(&mut self, at: [f64; 2], area: f64) -> bool {
        let (x, y) = (at[0] + 0.5, at[1] + 0.5);
        let (left, top) = (x.floor(), y.floor());
        let (fx, fy) = (x - left, y - top);
        let mut any = false;
        for (dy, wy) in [(0.0, 1.0 - fy), (1.0, fy)] {
            for (dx, wx) in [(0.0, 1.0 - fx), (1.0, fx)] {
                let (x, y) = (left + dx, top + dy);
                let inside = |v: f64| v >= 0.0 && v < SIDE as f64;
                if inside(x) && inside(y) {
                    let (x, y) = (x as usize, y as usize);
                    let px = &mut self.px[y * ROW + x];
                    *px = px.max((area * wx * wy).min(1.0) as f32);
                    self.mark(y, x, x + 1);
                    any = true;
                }
            }
        }
        any
    }

    /// Fills the outline `line`, by the area of each pixel inside it.
    pub fn fill(&mut self, line: &Line, map: &Map) -> bool {
        let mut rows = (SIDE, 0);
        for piece in line.pieces() {
            // Pixels from their corners here, with the tile's rim.
            let piece = piece.map(|knot| {
                let mut knot = knot.mapped(map);
                knot.at = knot.at.map(|v| v + 1.0);
                knot.radius = 0.0;
                knot
            });
            self.side(&piece, 0, &mut rows);
        }
        let mut any = false;
        for row in rows.0..rows.1 {
            let line = &mut self.px[row * ROW..row * ROW + SIDE];
            let mut sum = 0.0_f32;
            let (mut from, mut to) = (SIDE, 0);
            for (x, px) in line.iter_mut().enumerate() {
                sum += *px;
                let inside = sum.abs().min(1.0);
                *px = if inside < 1e-4 { 0.0 } else { inside };
                if *px > 0.0 {
                    from = from.min(x);
                    to = x + 1;
                }
            }
            // What the last column threw past the edge.
            self.px[row * ROW + SIDE..(row + 1) * ROW].fill(0.0);
            if from < to {
                self.mark(row, from, to);
                any = true;
            }
        }
        any
    }

    /// One curve of an outline: what its straight pieces cut off of the
    /// pixels to their right.
    fn side(&mut self, piece: &Piece, depth: u32, rows: &mut (usize, usize)) {
        let [left, top, right, bottom] = around(piece);
        let side = SIDE as f64;
        if bottom <= 0.0 || top >= side || left >= side {
            return;
        }
        // One all to the left only says that what is right of it is
        // inside, whichever way it goes there.
        if right > 0.0 && depth < 24 && bend(piece) > FLAT {
            for half in halves(piece) {
                self.side(&half, depth + 1, rows);
            }
            return;
        }
        let (mut p, mut q) = (piece[0].at, piece[2].at);
        if p[1] == q[1] {
            return;
        }
        let way = if p[1] < q[1] {
            1.0
        } else {
            std::mem::swap(&mut p, &mut q);
            -1.0
        };
        let slope = (q[0] - p[0]) / (q[1] - p[1]);
        let (from, to) = (p[1].max(0.0), q[1].min(side));
        if from >= to {
            return;
        }
        // Where it comes in at the sides of the tile, so that each part is
        // either all in it or all out.
        let mut cuts = [from, to, to, to];
        if slope != 0.0 {
            for (cut, x) in cuts[1..3].iter_mut().zip([0.0, side]) {
                *cut = (p[1] + (x - p[0]) / slope).clamp(from, to);
            }
            if cuts[1] > cuts[2] {
                cuts.swap(1, 2);
            }
        }
        for ends in cuts.windows(2) {
            if ends[0] < ends[1] {
                self.cut(p, slope, way, [ends[0], ends[1]], rows);
            }
        }
    }

    /// What a straight side through `p` cuts off of the pixels to its
    /// right, from one height to another. `slope` is how far right it
    /// goes for one down, `way` is -1 for one that goes up.
    fn cut(
        &mut self,
        p: [f64; 2],
        slope: f64,
        way: f64,
        [from, to]: [f64; 2],
        rows: &mut (usize, usize),
    ) {
        let side = SIDE as f64;
        let last = (to.ceil() as usize).min(SIDE);
        *rows = (rows.0.min(from as usize), rows.1.max(last));
        for row in from as usize..last {
            let y0 = from.max(row as f64);
            let y1 = to.min(row as f64 + 1.0);
            if y1 <= y0 {
                continue;
            }
            let x = |y: f64| (p[0] + (y - p[1]) * slope).clamp(0.0, side);
            let (xa, xb) = (x(y0), x(y1));
            let (x0, x1) = if xa < xb { (xa, xb) } else { (xb, xa) };
            let high = (y1 - y0) * way;
            let line = &mut self.px[row * ROW..(row + 1) * ROW];
            let first = x0 as usize;
            if x1 <= first as f64 + 1.0 {
                // Within one pixel: what is right of the middle of it.
                let part = first as f64 + 1.0 - (x0 + x1) * 0.5;
                line[first] += (high * part) as f32;
                line[first + 1] += (high * (1.0 - part)) as f32;
                continue;
            }
            // Across several: the area grows as the piece crosses.
            let per = high / (x1 - x0);
            let area = |x: f64| {
                // The area left of `x` cut off so far.
                let part = (x - x0).max(0.0);
                if x >= x1 {
                    high * (x - (x0 + x1) * 0.5)
                } else {
                    0.5 * per * part * part
                }
            };
            let end = (x1.ceil() as usize).min(SIDE + 1);
            let (mut before, mut under) = (0.0, 0.0);
            for (column, px) in line.iter_mut().enumerate().take(end + 1).skip(first) {
                let sum = area(column as f64 + 1.0);
                // The coverage of this pixel, and how much more it is
                // than the last one's.
                let covered = sum - before;
                *px += (covered - under) as f32;
                (before, under) = (sum, covered);
            }
        }
    }
}

/// What is to be drawn of a soft line on a tile.
fn soft(line: &Line, map: &Map, hardness: f64) -> Vec<Stamp> {
    let mut kept = Vec::new();
    walk(line, map, Some(hardness), &mut |stamp| {
        if stamp.rows().is_some() {
            kept.push(stamp);
        }
    });
    kept
}

/// Goes along `line`, which `map` takes to the tile's cell, and hands out
/// what is to be drawn.
fn walk(line: &Line, map: &Map, hardness: Option<f64>, draw: &mut impl FnMut(Stamp)) {
    let mut chain = Chain::default();
    if map.scale < 0.5 {
        // A thin line is drawn half a pixel longer at both ends than it
        // is, which shows on a short one: it is as much fainter.
        let share = {
            let ends = line.knots.iter().step_by(2);
            let long: f64 = ends
                .clone()
                .zip(ends.clone().skip(1))
                .map(|(a, b)| (b.at[0] - a.at[0]).hypot(b.at[1] - a.at[1]))
                .sum();
            let wide = ends.map(|knot| knot.radius).fold(0.0, f64::max) * map.scale * 2.0;
            1.0 - (1.0 - wide).max(0.0) / (long * map.scale + 1.0)
        };
        let small = |knot: Knot| {
            let mut knot = knot.mapped(map);
            knot.strength *= share as f32;
            knot
        };
        // Of what is straight at this size a stretch a pixel long is as
        // near as one can look.
        let mut last = Disc::of(&small(line.knots[0]));
        chain.to(last, draw);
        let end = line.knots.len() / 2;
        for (at, piece) in line.pieces().enumerate() {
            let piece = piece.map(small);
            let next = Disc::of(&piece[2]);
            if bend(&piece) > FLAT {
                along(&piece, hardness, 0, &mut chain, draw);
                last = next;
                continue;
            }
            let far = (next.x - last.x).hypot(next.y - last.y);
            if at + 1 == end || far >= 0.75 {
                if near(&[last, next]) {
                    chain.to(next, draw);
                } else {
                    chain.jump(next);
                }
                last = next;
            }
        }
    } else {
        chain.to(Disc::of(&line.knots[0].mapped(map)), draw);
        for piece in line.pieces() {
            let piece = piece.map(|knot| knot.mapped(map));
            along(&piece, hardness, 0, &mut chain, draw);
        }
    }
    chain.end(draw);
}

/// Goes along `piece` (in the units of the tile's cell) in stretches as
/// straight as they look.
fn along(
    piece: &Piece,
    hardness: Option<f64>,
    depth: u32,
    chain: &mut Chain,
    draw: &mut impl FnMut(Stamp),
) {
    let flat = || {
        let thin = (piece.iter()).fold(f64::INFINITY, |thin: f64, knot| thin.min(knot.radius));
        hardness.map_or(FLAT, |hardness| (fade(thin, hardness) * SOFT).max(FLAT))
    };
    if !touches(piece) || !reaches(piece) {
        chain.jump(Disc::of(&piece[2]));
    } else if depth < 24 && bend(piece) > flat() {
        for half in halves(piece) {
            along(&half, hardness, depth + 1, chain, draw);
        }
    } else {
        chain.to(Disc::of(&piece[2]), draw);
    }
}

/// Whether any of `piece` (in the units of the tile's cell) can reach a
/// tile's pixels.
pub(super) fn touches(piece: &Piece) -> bool {
    let [left, top, right, bottom] = around(piece);
    let far = SIDE as f64;
    right > -2.0 && bottom > -2.0 && left < far && top < far
}

/// Whether any disc of `piece` can reach a tile, as the discs are round:
/// of a line much larger than a tile most only do with their corners.
fn reaches(piece: &Piece) -> bool {
    let wide = piece
        .iter()
        .fold(0.0, |wide: f64, knot| wide.max(knot.radius));
    if wide < CELL {
        return true;
    }
    let apart = |a: [f64; 2], b: [f64; 2]| (a[0] - b[0]).hypot(a[1] - b[1]);
    let [p, q, r] = piece.map(|knot| knot.at);
    let middle = [CELL * 0.5; 2];
    apart(q, middle) - apart(p, q).max(apart(q, r)) - wide < ACROSS
}

/// Whether the stretch between two discs can reach a tile's pixels.
fn near(discs: &[Disc; 2]) -> bool {
    let [a, b] = discs;
    let far = SIDE as f64 + 1.0;
    (a.x + a.r).max(b.x + b.r) > -1.0
        && (a.y + a.r).max(b.y + b.r) > -1.0
        && (a.x - a.r).min(b.x - b.r) < far
        && (a.y - a.r).min(b.y - b.r) < far
}

#[cfg(test)]
mod tests {
    use super::super::tests::soft_line;
    use super::super::{Cell, fitted};
    use super::*;

    /// A line that was drawn far out is no more work than it was there,
    /// however far one went into it since.
    #[test]
    fn a_soft_line_takes_no_longer_however_near_it_is() {
        let way: Vec<Knot> = (0..=60)
            .map(|at| {
                let turn = f64::from(at) * 0.1;
                let (x, y) = (250.0 + 90.0 * turn.cos(), 250.0 + 70.0 * turn.sin());
                Knot::new([x, y], 60.0 + turn)
            })
            .collect();
        let line = Line {
            knots: fitted(&way),
            ..soft_line()
        };
        let home = Cell::new(0, 0, 0);
        let many = |level: u32| {
            let inner = home.below(level).beside([(1 << level) / 2; 2]);
            soft(&line, &home.map(&inner).unwrap(), 0.2).len()
        };
        let first = many(0);
        for level in 1..19 {
            assert!(many(level) <= first * 3, "{level}: {} {first}", many(level));
        }
    }
}
