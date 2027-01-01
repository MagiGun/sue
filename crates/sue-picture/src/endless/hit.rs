//! Which lines a tip passes over.

use std::sync::Arc;

use sue_core::EntityId;

use super::CELL;
use super::cell::Cell;
use super::field::inside;
use super::index::{Near, UNDER, World, in_order};
use super::line::{Knot, Line, Piece, around, bend, halves};
use super::pick::Placed;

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
        let tip = [from, to].map(|at| Knot::new(at, radius));
        let mut near = self.near_tip(layer, cell, &tip);
        near.retain(|(home, line)| is_touched(home, line, cell, &tip));
        near
    }

    /// The lines of `layer` it may touch on its way between the ends of
    /// `tip`, by the boxes around them, in the order they were drawn.
    pub(super) fn near_tip(&self, layer: EntityId, cell: &Cell, tip: &[Knot; 2]) -> Vec<Placed> {
        /// Further in than that, a whole cell is less than what shows.
        const LEAST: f64 = CELL / (1 << UNDER) as f64;
        let Some(layer) = self.layer(layer) else {
            return Vec::new();
        };
        let mut out: Vec<Placed> = Vec::new();
        let area = around(tip);
        let see = |near: Near<'_>| {
            let [left, top, right, bottom] = near.room;
            let there = left <= area[2] && right >= area[0] && top <= area[3] && bottom >= area[1];
            if there && !near.line.kind.erases() {
                out.push((Arc::clone(near.home), Arc::clone(near.line)));
            }
        };
        layer.reaching(cell, area, LEAST, |_| true, see);
        out.sort_by_key(|(_, line)| in_order(line));
        out.dedup_by(|a, b| Arc::ptr_eq(&a.1, &b.1));
        out
    }
}

/// Whether the tip going between the ends of `tip`, in units of `cell`,
/// touches `line`, whose numbers are in `home`.
pub(super) fn is_touched(home: &Cell, line: &Line, cell: &Cell, tip: &[Knot; 2]) -> bool {
    let Some(map) = home.map(cell) else {
        return false;
    };
    line.pieces()
        .map(|piece| piece.map(|knot| knot.mapped(&map)))
        .any(|piece| meets(&piece, tip, HALVES))
        || line.kind.is_filled() && holds(line, |knot| knot.mapped(&map).at, tip[0].at)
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
    inside(line, |knot| {
        let [x, y] = place(knot);
        Knot::new([x - at[0], y - at[1]], 0.0)
    })
}
