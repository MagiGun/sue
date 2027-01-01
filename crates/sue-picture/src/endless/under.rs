//! What the parts of a line cover that are done, while the next one is
//! drawn over them.
//!
//! A line that goes on through a zoom is kept in parts, and where they lie
//! over each other they lay no more than all of it would. So the part being
//! drawn has to know what is under it. A tile that was painted with the
//! line on it says so ([`super::tile::Tile::stroke`]). Until there is one,
//! what was known on the tiles of the level before stands in for it,
//! brought to the size they have now: a little soft, and gone again as
//! soon as the tile is there.

use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

use super::CELL;
use super::cell::{Cell, Map};
use super::cover::{Cover, Marks, ROW, RUN, SIDE};
use super::live::Live;
use super::print::joined;

/// How many levels back it is known.
const KEPT: usize = 4;

/// What the parts of a line that are done cover, on tiles of the last few
/// levels it was drawn on, the newest last.
#[derive(Clone, Debug, Default)]
pub struct Under(VecDeque<Seen>);

/// All there was of it on the tiles of one level by the time it left them;
/// `None` for nothing.
#[derive(Clone, Debug)]
struct Seen {
    level: i64,
    on: HashMap<Cell, Option<Arc<Cover>>>,
}

impl Under {
    /// The part `live` is done.
    pub fn add(&mut self, live: &Live) {
        for cell in live.cells() {
            self.set(cell, live.so_far(cell));
        }
    }

    /// `cover` is all there is of it on `cell`.
    pub fn set(&mut self, cell: &Cell, cover: Option<Arc<Cover>>) {
        if self.0.back().is_none_or(|last| last.level != cell.level) {
            if self.0.len() == KEPT {
                self.0.pop_front();
            }
            self.0.push_back(Seen {
                level: cell.level,
                on: HashMap::new(),
            });
        }
        if let Some(last) = self.0.back_mut() {
            last.on.insert(cell.clone(), cover);
        }
    }

    /// What there is of it on `cell`, as well as that is known.
    #[must_use]
    pub fn on(&self, cell: &Cell) -> Option<Arc<Cover>> {
        if let Some(last) = self.0.back()
            && last.level == cell.level
            && let Some(known) = last.on.get(cell)
        {
            return known.clone();
        }
        let mut out = None;
        // What a tile says takes in what was known there before it, so the
        // newest come first and older ones inside of them say no more.
        let mut asked: Vec<&Cell> = Vec::new();
        for seen in self.0.iter().rev() {
            let newer = asked.len();
            for (at, cover) in &seen.on {
                let Some(map) = at.map(cell) else {
                    continue;
                };
                if asked[..newer].iter().any(|newer| newer.holds(at)) {
                    continue;
                }
                if let Some(cover) = cover {
                    sampled(cover, &map, &mut out);
                }
                asked.push(at);
            }
            if asked[newer..].iter().any(|at| at.holds(cell)) {
                break;
            }
        }
        out.map(Arc::new)
    }
}

/// Puts `from`, moved by `map` from its cell to that of `out`, into `out`
/// where it covers more.
fn sampled(from: &Cover, map: &Map, out: &mut Option<Cover>) {
    let Some(area) = Marks(from.runs.clone()).around() else {
        return;
    };
    // The first pixel's middle is half a pixel outside of the cell.
    let there = |pixel: f64, axis: usize| (pixel - 0.5 - map.shift[axis]) / map.scale + 0.5;
    let here = |pixel: f64, axis: usize| (pixel - 0.5) * map.scale + map.shift[axis] + 0.5;
    // Which pixels it is on: those of its cell alone, the rim is that of
    // the next one.
    let span = |from: usize, to: usize, axis: usize| {
        let cell = [0.5, CELL + 0.5].map(|edge| here(edge, axis));
        let first = here(from as f64 - 1.0, axis).max(cell[0]).max(0.0).ceil();
        let last = here(to as f64, axis).min(cell[1]).min(SIDE as f64 - 1.0);
        (first <= last).then_some(first as usize..last as usize + 1)
    };
    let (Some(columns), Some(rows)) = (span(area.x0, area.x1, 0), span(area.y0, area.y1, 1)) else {
        return;
    };
    let near = |at: f64| {
        let at = at.clamp(0.0, SIDE as f64 - 1.001);
        (at as usize, at.fract() as f32)
    };
    let across: Vec<(usize, f32)> = columns.clone().map(|x| near(there(x as f64, 0))).collect();
    let out = out.get_or_insert_default();
    // The two rows of `from` the last one is between, as wide as `out`'s.
    let mut kept = [
        (usize::MAX, vec![0.0; across.len()]),
        (usize::MAX, vec![0.0; across.len()]),
    ];
    for row in rows {
        let (y, down) = near(there(row as f64, 1));
        if kept[1].0 == y {
            kept.swap(0, 1);
        }
        for (kept, y) in kept.iter_mut().zip([y, y + 1]) {
            if kept.0 != y {
                let row = &from.px[y * ROW..(y + 1) * ROW];
                for (px, &(x, right)) in kept.1.iter_mut().zip(&across) {
                    *px = row[x] + (row[x + 1] - row[x]) * right;
                }
                kept.0 = y;
            }
        }
        let line = &mut out.px[row * ROW..][columns.clone()];
        let [(_, above), (_, below)] = &kept;
        for ((px, a), b) in line.iter_mut().zip(above).zip(below) {
            let more = a + (b - a) * down;
            *px = if more > *px { more } else { *px };
        }
        out.mark(row, columns.start, columns.end);
    }
}

impl Cover {
    /// Covers what `other` does too: at least as much, or on top of what it
    /// does itself when the two `add` up.
    pub(super) fn with(&mut self, other: &Self, add: bool) {
        for (row, runs) in other.runs.iter().enumerate() {
            let mut left = *runs;
            self.runs[row] |= runs;
            while left != 0 {
                let at = row * ROW + left.trailing_zeros() as usize * RUN;
                left &= left - 1;
                let more = &other.px[at..at + RUN];
                for (px, more) in self.px[at..at + RUN].iter_mut().zip(more) {
                    *px = joined(*px, *more, add);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::line::Knot;
    use super::super::tests::soft_line;
    use super::*;
    use std::collections::HashSet;

    /// Laid on the tiles of one level, a line is known on those of the
    /// levels around about as it would be laid there.
    #[test]
    fn what_a_line_covers_is_known_on_other_levels() {
        let cell = Cell::new(3, 5, -2);
        let way: Vec<Knot> = (0..=40)
            .map(|at| {
                let t = f64::from(at) / 40.0;
                Knot::new([60.0 + 700.0 * t, 120.0 + 300.0 * t * t], 30.0 + 30.0 * t)
            })
            .collect();
        let laid = |level: i64, on: &HashSet<Cell>| {
            let mut live = Live::new(sue_core::EntityId::new(), soft_line(), cell.clone(), level);
            live.lay(&way, &[], on);
            live.settle();
            live
        };
        let here: HashSet<Cell> = (0..2)
            .flat_map(|x| (0..2).map(move |y| [x, y]))
            .map(|by| cell.beside(by))
            .collect();
        let mut under = Under::default();
        under.add(&laid(cell.level, &here));
        for at in [
            cell.clone(),
            cell.below(1).beside([1, 1]),
            cell.below(2).beside([4, 1]),
            cell.above(1),
        ] {
            let exact = laid(at.level, &HashSet::from([at.clone()]));
            let exact = exact.so_far(&at).expect("it is there");
            let known = under.on(&at).expect("something of it");
            // Further out the tile holds cells it was not laid on.
            let whole = at.level >= cell.level;
            let mut worst = 0.0_f32;
            for row in 1..SIDE - 1 {
                for x in 1..SIDE - 1 {
                    let [a, b] = [&exact, &known].map(|cover| cover.px[row * ROW + x]);
                    if whole || b > 0.0 {
                        worst = worst.max((a - b).abs());
                    }
                }
            }
            assert!(worst < 0.06, "{at:?}: {worst}");
        }
        // What is known there since counts, not what was before it.
        let mut later = under.clone();
        later.set(&cell.above(1), None);
        assert!(later.on(&cell.below(2)).is_none());
        assert!(later.on(&cell.above(1).beside([1, 0])).is_some());
        // What a tile says itself counts, and more on top of that.
        let far = cell.below(1).beside([1, 1]);
        under.set(&far, None);
        assert!(under.on(&far).is_none());
        under.add(&laid(far.level, &HashSet::from([far.clone()])));
        assert!(under.on(&far).is_some());
        // Only so many levels are held.
        for level in 0..20 {
            under.set(&Cell::new(level, 0, 0), None);
        }
        assert_eq!(under.0.len(), KEPT);
    }
}
