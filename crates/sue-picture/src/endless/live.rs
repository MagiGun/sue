//! The line being drawn, over the tiles that are there.
//!
//! Each part of it is drawn once: what can still change (the end near
//! the pen) is drawn anew on its own, and only the pixels either touched
//! since the last look are worked out again.

use std::collections::{HashMap, HashSet};

use sue_core::EntityId;

use super::CELL;
use super::cell::{Cell, Map};
use super::cover::{Cover, Disc, Rect};
use super::line::{Knot, Line, Piece};
use super::paint::{CLEAR, Wet, byte, straight};
use super::tile::Tile;

/// A line on its way.
#[derive(Debug)]
pub struct Live {
    /// The layer it goes to.
    pub layer: EntityId,
    /// How it is painted; its knots are not looked at.
    paint: Line,
    /// The cell its points are in.
    home: Cell,
    /// The level of the tiles it shows on.
    level: i64,
    parts: HashMap<Cell, Part>,
    /// Buffers for what may still change, for the next tile it comes to.
    spare: Vec<Cover>,
    last: Option<Knot>,
}

/// One tile of it.
#[derive(Default)]
struct Part {
    done: Cover,
    /// What may still change, and where that is.
    tail: Option<(Cover, Rect)>,
    /// Where it has been.
    seen: Option<Rect>,
    /// What has to be shown again.
    dirty: Option<Rect>,
}

impl std::fmt::Debug for Part {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Part").field("dirty", &self.dirty).finish()
    }
}

impl Live {
    /// A line for `layer` that looks like `paint`, with its points in
    /// `home`, shown on tiles of `level`.
    #[must_use]
    pub fn new(layer: EntityId, paint: Line, home: Cell, level: i64) -> Self {
        Self {
            layer,
            paint,
            home,
            level,
            parts: HashMap::new(),
            spare: Vec::new(),
            last: None,
        }
    }

    /// The level of the tiles it shows on.
    #[must_use]
    pub fn level(&self) -> i64 {
        self.level
    }

    /// Goes on over `more`, which stays, to `tail`, which may still
    /// change, on the tiles `on`.
    pub fn lay(&mut self, more: &[Knot], tail: &[Knot], on: &HashSet<Cell>) {
        for part in self.parts.values_mut() {
            if let Some((mut cover, at)) = part.tail.take() {
                cover.clear_rect(at);
                part.mark(at);
                self.spare.push(cover);
            }
        }
        let from = self.last;
        self.way(from.iter().chain(more), on, false);
        self.last = more.last().copied().or(from);
        let from = self.last;
        self.way(from.iter().chain(tail), on, true);
    }

    /// Takes back all of it, to be laid another way.
    pub fn clear(&mut self) {
        self.lay(&[], &[], &HashSet::new());
        self.last = None;
        for part in self.parts.values_mut() {
            if let Some(seen) = part.seen.take() {
                part.done.clear_rect(seen);
                part.mark(seen);
            }
        }
    }

    /// Nothing about it changes any more: lets go of what that took.
    pub fn settle(&mut self) {
        self.spare = Vec::new();
    }

    fn way<'a>(&mut self, way: impl Iterator<Item = &'a Knot>, on: &HashSet<Cell>, tail: bool) {
        let mut last: Option<Knot> = None;
        for knot in way {
            let from = last.replace(*knot);
            // A line that goes on begins where it was; one that begins is
            // a dot.
            let from = match from {
                Some(from) if from == *knot => continue,
                Some(from) => from,
                None if self.last.is_some() => continue,
                None => *knot,
            };
            self.stretch(&from, knot, on, tail);
        }
    }

    /// Draws one stretch on each of the tiles it reaches.
    fn stretch(&mut self, from: &Knot, to: &Knot, on: &HashSet<Cell>, tail: bool) {
        let hardness = (!self.paint.is_hard()).then_some(f64::from(self.paint.hardness));
        let first = self.home.at_level(self.level);
        let Some(map) = self.home.map(&first) else {
            return;
        };
        let around: Piece = [*from, from.mix(to, 0.5), *to].map(|knot| knot.mapped(&map));
        let [left, top, right, bottom] = super::line::around(&around);
        let cell = |v: f64| (v / CELL).floor() as i64;
        for y in cell(top - 2.0)..=cell(bottom + 2.0) {
            for x in cell(left - 2.0)..=cell(right + 2.0) {
                let cell = first.beside([x, y]);
                if !on.contains(&cell) {
                    continue;
                }
                let map = Map {
                    scale: map.scale,
                    shift: [
                        map.shift[0] - x as f64 * CELL,
                        map.shift[1] - y as f64 * CELL,
                    ],
                };
                let [a, b] = [from, to].map(|knot| Disc::of(&knot.mapped(&map)));
                let part = self.parts.entry(cell).or_default();
                let at = if tail {
                    let (cover, seen) = part
                        .tail
                        .get_or_insert_with(|| (self.spare.pop().unwrap_or_default(), Rect::NONE));
                    let at = cover.stretch(a, b, hardness);
                    *seen = seen.with(at);
                    at
                } else {
                    let at = part.done.stretch(a, b, hardness);
                    part.seen = Some(part.seen.map_or(at, |seen| seen.with(at)));
                    at
                };
                part.mark(at);
            }
        }
    }

    /// The tiles that have to be shown again and where, once.
    pub fn changed(&mut self) -> Vec<(Cell, Rect)> {
        self.parts
            .iter_mut()
            .filter_map(|(cell, part)| Some((cell.clone(), part.dirty.take()?)))
            .collect()
    }

    /// Where it is on the tile `cell`, if it is there at all.
    #[must_use]
    pub fn on(&self, cell: &Cell) -> Option<Rect> {
        let part = self.parts.get(cell)?;
        let seen = part.seen.unwrap_or(Rect::NONE);
        let all = part.tail.as_ref().map_or(seen, |(_, at)| seen.with(*at));
        (!all.is_empty()).then_some(all)
    }

    /// The tiles it is on.
    pub fn cells(&self) -> impl Iterator<Item = &Cell> {
        self.parts.keys()
    }

    fn wet(&self, cell: &Cell) -> Option<Wet<'_>> {
        let part = self.parts.get(cell)?;
        Some(Wet {
            layer: self.layer,
            line: &self.paint,
            done: &part.done,
            tail: part.tail.as_ref().map(|(cover, _)| cover),
        })
    }
}

/// The pixels (straight RGBA) of `cell` in `rect`: `tile` with the lines
/// `lives` on their layers, or the lines alone when there is no tile yet.
#[must_use]
pub fn pixels(tile: Option<&Tile>, lives: &[&Live], cell: &Cell, rect: Rect) -> Vec<u8> {
    let wet: Vec<Wet<'_>> = lives.iter().filter_map(|live| live.wet(cell)).collect();
    if let Some(tile) = tile {
        return tile.with(&wet, rect);
    }
    let mut out = Vec::new();
    let mut row_of = vec![CLEAR; rect.x1.saturating_sub(rect.x0)];
    for row in rect.y0..rect.y1 {
        row_of.fill(CLEAR);
        for wet in &wet {
            wet.stain(row, rect.x0, &mut row_of);
        }
        out.extend(row_of.iter().flat_map(|px| straight(*px).map(byte)));
    }
    out
}

impl Part {
    fn mark(&mut self, at: Rect) {
        // A tile it only passes by has nothing to show again.
        if at.is_empty() {
            return;
        }
        self.dirty = Some(self.dirty.map_or(at, |was| was.with(at)));
    }
}
