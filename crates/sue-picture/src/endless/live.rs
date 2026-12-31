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
use super::paint::{self, CLEAR, Paint, Px, Wet, byte, straight};
use super::tile::{self, SIDE, Tile};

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
    last: Option<Knot>,
}

/// One tile of it.
#[derive(Default)]
struct Part {
    done: Cover,
    tail: Cover,
    /// Where the tail is.
    tail_at: Option<Rect>,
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
            last: None,
        }
    }

    /// Goes on over `more`, which stays, to `tail`, which may still
    /// change, on the tiles `on`.
    pub fn lay(&mut self, more: &[Knot], tail: &[Knot], on: &HashSet<Cell>) {
        for part in self.parts.values_mut() {
            if let Some(at) = part.tail_at.take() {
                part.tail.clear_rect(at);
                part.mark(at);
            }
        }
        let from = self.last;
        self.way(from.iter().chain(more), on, false);
        self.last = more.last().copied().or(from);
        let from = self.last;
        self.way(from.iter().chain(tail), on, true);
    }

    fn way<'a>(&mut self, way: impl Iterator<Item = &'a Knot>, on: &HashSet<Cell>, tail: bool) {
        let mut last: Option<Knot> = None;
        for knot in way {
            let from = last.replace(*knot).unwrap_or(*knot);
            let hardness = (!self.paint.is_hard()).then_some(f64::from(self.paint.hardness));
            self.each(
                [from, from.mix(knot, 0.5), *knot],
                on,
                |cover, map| {
                    let discs = [from, *knot].map(|knot| Disc::of(&knot.mapped(map)));
                    cover.stretch(discs[0], discs[1], hardness)
                },
                tail,
            );
        }
    }

    /// Draws what is within `around` on each of the tiles it reaches.
    fn each(
        &mut self,
        around: Piece,
        on: &HashSet<Cell>,
        draw: impl Fn(&mut Cover, &Map) -> Rect,
        tail: bool,
    ) {
        let first = self.home.at_level(self.level);
        let Some(map) = self.home.map(&first) else {
            return;
        };
        let [left, top, right, bottom] = super::line::around(&around.map(|knot| knot.mapped(&map)));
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
                let part = self.parts.entry(cell).or_default();
                let cover = if tail { &mut part.tail } else { &mut part.done };
                let at = draw(cover, &map);
                if at.is_empty() {
                    continue;
                }
                part.mark(at);
                if tail {
                    part.tail_at = Some(part.tail_at.map_or(at, |was| was.with(at)));
                }
            }
        }
    }

    /// Draws all of `line` at once, instead of what was there: a shape
    /// that is done as soon as it is there.
    pub fn whole(&mut self, line: &Line, on: &HashSet<Cell>) {
        let [left, top, right, bottom] = line.bounds();
        let ends = [
            Knot::new([left, top], 0.0),
            Knot::new([left, top], 0.0),
            Knot::new([right, bottom], 0.0),
        ];
        self.each(ends, on, |cover, map| tile::draw(line, map, cover), false);
    }

    /// The tiles that have to be shown again and where, once.
    pub fn changed(&mut self) -> Vec<(Cell, Rect)> {
        self.parts
            .iter_mut()
            .filter_map(|(cell, part)| Some((cell.clone(), part.dirty.take()?)))
            .collect()
    }

    /// The tiles it is on.
    pub fn cells(&self) -> impl Iterator<Item = &Cell> {
        self.parts.keys()
    }

    /// The pixels (straight RGBA) of `cell` in `rect`: `tile` with the
    /// line on its layer, or the line alone when there is no tile yet.
    #[must_use]
    pub fn pixels(&self, cell: &Cell, tile: Option<&Tile>, rect: Rect) -> Vec<u8> {
        let wet = self.parts.get(cell).map(|part| Wet {
            layer: self.layer,
            line: &self.paint,
            covers: [&part.done, &part.tail],
        });
        if let Some(tile) = tile {
            return tile.with(wet, rect);
        }
        let mut out = Vec::new();
        let mut row_of = vec![CLEAR; rect.x1.saturating_sub(rect.x0)];
        for row in rect.y0..rect.y1 {
            row_of.fill(CLEAR);
            if let Some(wet) = &wet {
                wet.stain(row, rect.x0, &mut row_of);
            }
            out.extend(row_of.iter().flat_map(|px| straight(*px).map(byte)));
        }
        out
    }

    /// `tile` with the line in it for good, as it will be painted from
    /// the document.
    #[must_use]
    pub fn dried(&self, cell: &Cell, tile: &Tile) -> Tile {
        let mut out = tile.clone();
        let Some(part) = self.parts.get(cell) else {
            return out;
        };
        let wet = Wet {
            layer: self.layer,
            line: &self.paint,
            covers: [&part.done, &part.tail],
        };
        for sheet in out.sheets.iter_mut().filter(|sheet| sheet.id == self.layer) {
            // The layer alone: over nothing, as it is.
            let mut plain = sheet.clone();
            plain.style = sue_model::picture::LayerStyle::default();
            let mut pixels: Vec<Px> = Vec::with_capacity(super::cover::ROW * SIDE);
            paint::stack(&Paint::NONE, &[plain], Some(wet), tile::WHOLE, |_, row| {
                pixels.extend(row);
                pixels.resize(pixels.len() + super::cover::ROW - SIDE, CLEAR);
            });
            sheet.paint = paint::kept(&pixels);
        }
        out
    }
}

impl Part {
    fn mark(&mut self, at: Rect) {
        self.dirty = Some(self.dirty.map_or(at, |was| was.with(at)));
    }
}
