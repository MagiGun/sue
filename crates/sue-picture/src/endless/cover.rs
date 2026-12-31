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

/// How many pixels a tile is wide and high: a cell and a rim of one pixel
/// around it, so a tile drawn a little smaller or larger than it is meets
/// the next one without a seam.
pub const SIDE: usize = 514;

/// Pixels in a row of the buffers: [`SIDE`] up to whole runs.
pub(super) const ROW: usize = 528;

/// Pixels in a run: what is looked at and painted at once.
pub(super) const RUN: usize = 16;

/// How far a straight piece may be from the curve it stands for, in
/// pixels.
const FLAT: f64 = 0.05;

/// How far the farthest pixel of a tile is from its middle, and a rim.
pub(super) const ACROSS: f64 = 365.0;

/// The coverage of one line over a tile.
pub(super) struct Cover {
    pub(super) px: Vec<f32>,
    /// The runs of each row that have anything, a bit each.
    pub(super) runs: Vec<u64>,
}

impl Default for Cover {
    fn default() -> Self {
        Self {
            px: vec![0.0; ROW * SIDE],
            runs: vec![0; SIDE],
        }
    }
}

/// A disc of a line, in pixels: the center of the first pixel is 0, 0.
#[derive(Clone, Copy, Debug)]
pub(super) struct Disc {
    pub x: f64,
    pub y: f64,
    pub r: f64,
    pub s: f64,
}

impl Disc {
    /// `knot` (in the units of the tile's cell) in pixels.
    pub fn of(knot: &Knot) -> Self {
        // One pixel of rim, and half of one to the first center.
        Self {
            x: knot.at[0] + 0.5,
            y: knot.at[1] + 0.5,
            r: knot.radius,
            s: f64::from(knot.strength),
        }
    }
}

/// The places where one tile's line has marked something: rows and
/// columns, the last ones left out.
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

impl Rect {
    /// Nothing.
    pub const NONE: Self = Self {
        x0: usize::MAX,
        y0: usize::MAX,
        x1: 0,
        y1: 0,
    };

    /// Whether there is nothing in it.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.x0 >= self.x1 || self.y0 >= self.y1
    }

    /// The box around both.
    #[must_use]
    pub fn with(self, other: Self) -> Self {
        if self.is_empty() {
            return other;
        }
        if other.is_empty() {
            return self;
        }
        Self {
            x0: self.x0.min(other.x0),
            y0: self.y0.min(other.y0),
            x1: self.x1.max(other.x1),
            y1: self.y1.max(other.y1),
        }
    }
}

/// Two discs and all between them, looked at row by row.
struct Hull {
    discs: [Disc; 2],
    /// The straight sides, each from the first disc's rim to the
    /// second's; none when one disc holds the other.
    sides: Option<[[[f64; 2]; 2]; 2]>,
}

impl Hull {
    fn new(discs: [Disc; 2]) -> Self {
        let [a, b] = discs;
        let (dx, dy) = (b.x - a.x, b.y - a.y);
        let far = dx.hypot(dy);
        let sides = (far > (a.r - b.r).abs() && far > 1e-9).then(|| {
            let (ux, uy) = (dx / far, dy / far);
            let cos = (a.r - b.r) / far;
            let sin = (1.0 - cos * cos).max(0.0).sqrt();
            [1.0, -1.0].map(|side| {
                let (nx, ny) = (ux * cos - uy * sin * side, uy * cos + ux * sin * side);
                discs.map(|disc| [disc.x + nx * disc.r, disc.y + ny * disc.r])
            })
        });
        Self { discs, sides }
    }

    /// From where to where the row `y` is inside.
    fn row(&self, y: f64) -> Option<(f64, f64)> {
        let (mut from, mut to) = (f64::INFINITY, f64::NEG_INFINITY);
        let mut see = |x: f64| {
            from = from.min(x);
            to = to.max(x);
        };
        for disc in &self.discs {
            let square = disc.r * disc.r - (y - disc.y) * (y - disc.y);
            if disc.r > 0.0 && square >= 0.0 {
                let half = square.sqrt();
                see(disc.x - half);
                see(disc.x + half);
            }
        }
        for [p, q] in self.sides.iter().flatten() {
            let (low, high) = if p[1] <= q[1] { (p, q) } else { (q, p) };
            if y >= low[1] && y <= high[1] && high[1] > low[1] {
                see(low[0] + (y - low[1]) * (high[0] - low[0]) / (high[1] - low[1]));
            }
        }
        (from <= to).then_some((from, to))
    }
}

/// How much of the pixel is within the rim `far` pixels away.
#[inline]
fn ramp(far: f64) -> f64 {
    (0.5 - far).clamp(0.0, 1.0)
}

/// The fade of a soft line `far` from its middle where its half width is
/// `r`, over one pixel.
fn soft(far: f64, r: f64, hardness: f64) -> f64 {
    let r = r.max(1e-3);
    let inner = hardness.min(0.98) * r;
    let fade = r - inner;
    let sum = |s: f64| {
        let u = s.abs();
        let v = ((u - inner) / fade).clamp(0.0, 1.0);
        let faded = fade * (v - v * v * v + 0.5 * v * v * v * v);
        u.min(inner).copysign(s) + faded.copysign(s)
    };
    (sum(far + 0.5) - sum(far - 0.5)).clamp(0.0, 1.0)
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
    }

    /// Empties `rect`.
    pub fn clear_rect(&mut self, rect: Rect) {
        if rect.is_empty() {
            return;
        }
        for row in rect.y0..rect.y1 {
            self.px[row * ROW + rect.x0..row * ROW + rect.x1].fill(0.0);
        }
    }

    /// Marks all of `row`.
    pub fn mark_row(&mut self, row: usize) {
        self.mark(row, 0, SIDE);
    }

    #[inline]
    fn mark(&mut self, row: usize, from: usize, to: usize) {
        let (first, last) = (from / RUN, (to - 1) / RUN);
        self.runs[row] |= (u64::MAX >> (63 - (last - first))) << first;
    }

    /// Draws the straight stretch from `a` to `b`.
    pub fn stretch(&mut self, a: Disc, b: Disc, hardness: Option<f64>) -> Rect {
        let grown = |disc: Disc| Disc {
            r: disc.r + 0.5,
            ..disc
        };
        let (ga, gb) = (grown(a), grown(b));
        let top = (ga.y - ga.r).min(gb.y - gb.r).ceil().max(0.0);
        let bottom = (ga.y + ga.r)
            .max(gb.y + gb.r)
            .floor()
            .min(SIDE as f64 - 1.0);
        if top > bottom || top.is_nan() || bottom.is_nan() {
            return Rect::NONE;
        }
        let outer = Hull::new([ga, gb]);
        // Where all is full ink: only for an even strength.
        let even = (a.s - b.s).abs() < 1e-6;
        let share = hardness.map_or(1.0, |h| h.min(0.98));
        let inner = even
            .then(|| {
                let shrunk = |disc: Disc| Disc {
                    r: disc.r * share - 0.5,
                    ..disc
                };
                let (sa, sb) = (shrunk(a), shrunk(b));
                // A line that thins out is full up to where it is as thin
                // as the rim.
                let cut = |from: Disc, to: Disc| {
                    let t = from.r / (from.r - to.r);
                    Disc {
                        x: from.x + (to.x - from.x) * t,
                        y: from.y + (to.y - from.y) * t,
                        r: 0.0,
                        s: from.s,
                    }
                };
                match (sa.r > 0.0, sb.r > 0.0) {
                    (true, true) => Some([sa, sb]),
                    (true, false) => Some([sa, cut(sa, sb)]),
                    (false, true) => Some([cut(sb, sa), sb]),
                    (false, false) => None,
                }
            })
            .flatten()
            .map(Hull::new);
        let (dx, dy) = (b.x - a.x, b.y - a.y);
        let length = dx.hypot(dy);
        let (ux, uy) = if length > 1e-9 {
            (dx / length, dy / length)
        } else {
            (1.0, 0.0)
        };
        let grow = if length > 1e-9 {
            (b.r - a.r) / length
        } else {
            0.0
        };
        // One disc holds the other: the larger one is the whole shape.
        let single =
            (length <= 1e-9 || grow.abs() >= 1.0).then_some(if b.r > a.r { length } else { 0.0 });
        let lean = if single.is_none() {
            grow / (1.0 - grow * grow).sqrt()
        } else {
            0.0
        };
        let full = a.s as f32;
        let mut seen = Rect::NONE;
        for row in top as usize..=bottom as usize {
            let y = row as f64;
            let Some((from, to)) = outer.row(y) else {
                continue;
            };
            let from = from.ceil().max(0.0);
            let to = to.floor().min(SIDE as f64 - 1.0);
            if from > to || from.is_nan() || to.is_nan() {
                continue;
            }
            let (from, to) = (from as usize, to as usize + 1);
            self.mark(row, from, to);
            seen = seen.with(Rect {
                x0: from,
                y0: row,
                x1: to,
                y1: row + 1,
            });
            // The part of the row inside, first and last.
            let (fill_from, fill_to) = inner
                .as_ref()
                .and_then(|hull| hull.row(y))
                .map(|(from_in, to_in)| {
                    let from_in = from_in.ceil().clamp(from as f64, to as f64) as usize;
                    let to_in = (to_in.floor() + 1.0).clamp(from as f64, to as f64) as usize;
                    (from_in, to_in)
                })
                .filter(|(from_in, to_in)| from_in < to_in)
                .unwrap_or((to, to));
            let base = row * ROW;
            for px in &mut self.px[base + fill_from..base + fill_to] {
                *px = px.max(full);
            }
            let qy = y - a.y;
            let mut rim = |from: usize, to: usize| {
                for (step, px) in self.px[base + from..base + to].iter_mut().enumerate() {
                    let qx = (from + step) as f64 - a.x;
                    let on = qx * ux + qy * uy;
                    let off = (qy * ux - qx * uy).abs();
                    let u = single.unwrap_or_else(|| (on + lean * off).clamp(0.0, length));
                    let r = a.r + grow * u;
                    let far = ((on - u) * (on - u) + off * off).sqrt();
                    let share = if length > 1e-9 { u / length } else { 0.0 };
                    let strength = a.s + (b.s - a.s) * share;
                    let covered = match hardness {
                        None => (ramp(far - r) - ramp(far + r)).max(0.0),
                        Some(hardness) => soft(far, r, hardness),
                    };
                    *px = px.max((covered * strength) as f32);
                }
            };
            rim(from, fill_from);
            rim(fill_to, to);
        }
        seen
    }

    /// Draws a line's path, `map` taking it to the tile's cell.
    pub fn path(&mut self, line: &Line, map: &Map) -> Rect {
        let hardness = (!line.is_hard()).then_some(f64::from(line.hardness));
        let mut seen = Rect::NONE;
        if map.scale < 0.5 {
            // A thin line is drawn half a pixel longer at both ends than
            // it is, which shows on a short one: it is as much fainter.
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
            let disc = |knot: &Knot| {
                let disc = Disc::of(&knot.mapped(map));
                Disc {
                    s: disc.s * share,
                    ..disc
                }
            };
            // Small: a stretch a pixel long is as near as one can look.
            let mut last = disc(&line.knots[0]);
            let end = line.knots.len() - 1;
            for (at, knot) in line.knots.iter().enumerate().skip(2).step_by(2) {
                let next = disc(knot);
                let far = (next.x - last.x).hypot(next.y - last.y);
                if at == end || far >= 0.75 {
                    if near(&[last, next]) {
                        seen = seen.with(self.stretch(last, next, hardness));
                    }
                    last = next;
                }
            }
            return seen;
        }
        for piece in line.pieces() {
            let piece = piece.map(|knot| knot.mapped(map));
            seen = seen.with(self.piece(&piece, hardness, 0));
        }
        seen
    }

    fn piece(&mut self, piece: &Piece, hardness: Option<f64>, depth: u32) -> Rect {
        if !touches(piece) || !reaches(piece) {
            return Rect::NONE;
        }
        if depth < 24 && bend(piece) > FLAT {
            let [left, right] = halves(piece);
            let left = self.piece(&left, hardness, depth + 1);
            return left.with(self.piece(&right, hardness, depth + 1));
        }
        self.stretch(Disc::of(&piece[0]), Disc::of(&piece[2]), hardness)
    }

    /// A line under a pixel wide and high: a dot as strong as the line is
    /// large, shared out over the pixels it lies between.
    pub fn dot(&mut self, at: [f64; 2], area: f64) -> Rect {
        let (x, y) = (at[0] + 0.5, at[1] + 0.5);
        let (left, top) = (x.floor(), y.floor());
        let (fx, fy) = (x - left, y - top);
        let mut seen = Rect::NONE;
        for (dy, wy) in [(0.0, 1.0 - fy), (1.0, fy)] {
            for (dx, wx) in [(0.0, 1.0 - fx), (1.0, fx)] {
                let (x, y) = (left + dx, top + dy);
                let inside = |v: f64| v >= 0.0 && v < SIDE as f64;
                if inside(x) && inside(y) {
                    let (x, y) = (x as usize, y as usize);
                    let px = &mut self.px[y * ROW + x];
                    *px = px.max((area * wx * wy).min(1.0) as f32);
                    self.mark(y, x, x + 1);
                    seen = seen.with(Rect {
                        x0: x,
                        y0: y,
                        x1: x + 1,
                        y1: y + 1,
                    });
                }
            }
        }
        seen
    }

    /// Fills the outline `line`, by the area of each pixel inside it.
    pub fn fill(&mut self, line: &Line, map: &Map) -> Rect {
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
        let mut seen = Rect::NONE;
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
                seen = seen.with(Rect {
                    x0: from,
                    y0: row,
                    x1: to,
                    y1: row + 1,
                });
            }
        }
        seen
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
