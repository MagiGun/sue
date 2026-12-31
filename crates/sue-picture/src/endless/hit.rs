//! Which lines a tip passes over.

use std::sync::Arc;

use sue_core::EntityId;

use super::CELL;
use super::cell::Cell;
use super::index::World;
use super::line::{Knot, Line, Piece, around, bend, halves};

/// How many times a curve is halved to look at it closely: from as large
/// as they come down to a pixel.
const HALVES: u32 = 24;

impl World {
    /// The lines of `layer` that show and that a round tip of `radius`
    /// touches on its way from `from` to `to`, all in units of `cell`.
    /// Lines that erase cannot be touched.
    #[must_use]
    pub fn touched(
        &self,
        layer: EntityId,
        cell: &Cell,
        [from, to]: [[f64; 2]; 2],
        radius: f64,
    ) -> Vec<(Arc<Cell>, Arc<Line>)> {
        let span = |axis: usize| {
            let least = from[axis].min(to[axis]) - radius;
            let most = from[axis].max(to[axis]) + radius;
            (least / CELL).floor() as i64..=(most / CELL).floor() as i64
        };
        let mut out: Vec<(Arc<Cell>, Arc<Line>)> = Vec::new();
        for y in span(1) {
            for x in span(0) {
                let tile = cell.beside([x, y]);
                let [from, to] =
                    [from, to].map(|at| [at[0] - x as f64 * CELL, at[1] - y as f64 * CELL]);
                let tip = [from, to].map(|at| Knot::new(at, radius));
                for (home, line) in self.lines_in(layer, &tile) {
                    if line.kind.erases() || out.iter().any(|(_, known)| Arc::ptr_eq(known, &line))
                    {
                        continue;
                    }
                    let Some(map) = home.map(&tile) else {
                        continue;
                    };
                    let hit = line
                        .pieces()
                        .map(|piece| piece.map(|knot| knot.mapped(&map)))
                        .any(|piece| meets(&piece, &tip, HALVES));
                    if hit
                        || line.kind.is_filled() && holds(&line, |knot| knot.mapped(&map).at, from)
                    {
                        out.push((home, line));
                    }
                }
            }
        }
        out
    }
}

/// Whether the way of `eraser` (its numbers in `home`) comes over some of
/// `line` (its numbers in `at`).
pub(super) fn crosses(eraser: &Line, home: &Cell, line: &Line, at: &Cell) -> bool {
    let Some(map) = at.map(home) else {
        return false;
    };
    let place = |knot: &Knot| knot.mapped(&map).at;
    let path = eraser.flattened();
    if line.kind.is_filled() && path.first().is_some_and(|knot| holds(line, place, knot.at))
        || eraser.kind.is_filled()
            && line
                .knots
                .first()
                .is_some_and(|knot| holds(eraser, |knot| knot.at, place(knot)))
    {
        return true;
    }
    path.windows(2).any(|pair| {
        let wide = pair[0].radius.max(pair[1].radius);
        let tip = [pair[0].at, pair[1].at].map(|at| Knot::new(at, wide));
        line.pieces()
            .map(|piece| piece.map(|knot| knot.mapped(&map)))
            .any(|piece| meets(&piece, &tip, HALVES))
    })
}

/// Whether the tip going between the ends of `tip` touches `piece`.
fn meets(piece: &Piece, tip: &[Knot; 2], more: u32) -> bool {
    let [left, top, right, bottom] = around(piece);
    let [l, t, r, b] = around(tip);
    if left > r || right < l || top > b || bottom < t {
        return false;
    }
    if more == 0 || bend(piece) < 0.5 {
        let wide = piece.iter().map(|knot| knot.radius).fold(0.0, f64::max);
        return apart([piece[0].at, piece[2].at], [tip[0].at, tip[1].at]) <= wide + tip[0].radius;
    }
    halves(piece).iter().any(|half| meets(half, tip, more - 1))
}

/// How far two straight ways are from each other.
fn apart(a: [[f64; 2]; 2], b: [[f64; 2]; 2]) -> f64 {
    let side = |[p, q]: [[f64; 2]; 2], at: [f64; 2]| {
        (q[0] - p[0]) * (at[1] - p[1]) - (q[1] - p[1]) * (at[0] - p[0])
    };
    if side(a, b[0]) * side(a, b[1]) < 0.0 && side(b, a[0]) * side(b, a[1]) < 0.0 {
        return 0.0;
    }
    let near = |[p, q]: [[f64; 2]; 2], at: [f64; 2]| {
        let way = [q[0] - p[0], q[1] - p[1]];
        let off = [at[0] - p[0], at[1] - p[1]];
        let long = way[0] * way[0] + way[1] * way[1];
        let t = if long > 0.0 {
            ((off[0] * way[0] + off[1] * way[1]) / long).clamp(0.0, 1.0)
        } else {
            0.0
        };
        (off[0] - way[0] * t).hypot(off[1] - way[1] * t)
    };
    near(a, b[0])
        .min(near(a, b[1]))
        .min(near(b, a[0]))
        .min(near(b, a[1]))
}

/// Whether `at` is inside the outline of `line`, its knots placed by
/// `place`.
fn holds(line: &Line, place: impl Fn(&Knot) -> [f64; 2], at: [f64; 2]) -> bool {
    const STEPS: usize = 8;
    let mut turns = 0;
    for piece in line.pieces() {
        let way: Vec<[f64; 2]> = (0..=STEPS)
            .map(|step| super::line::along(&piece, step as f64 / STEPS as f64))
            .map(|knot| place(&knot))
            .collect();
        for pair in way.windows(2) {
            let ([x0, y0], [x1, y1]) = (pair[0], pair[1]);
            if (y0 <= at[1]) == (y1 <= at[1]) {
                continue;
            }
            let x = x0 + (at[1] - y0) / (y1 - y0) * (x1 - x0);
            if x > at[0] {
                turns += if y1 > y0 { 1 } else { -1 };
            }
        }
    }
    turns != 0
}
