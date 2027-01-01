//! The line being drawn, over the tiles that are there.
//!
//! Each part of it is drawn once: what can still change (the end near
//! the pen) is drawn anew on its own, and only the pixels that look
//! different since the last look are worked out again, so a brush as wide
//! as the screen costs little more than the edge it moves by.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use sue_core::EntityId;

use super::brush::Patch;
use super::cell::{Cell, Map};
use super::cover::{Cover, Marks, ROW, RUN, SIDE};
use super::line::{Knot, Line};
use super::paint::{CLEAR, Wet, shown};
use super::stamp::{Chain, Disc, Stamp};
use super::tile::Tile;
use super::under::Under;

/// How much more or less of a pixel has to be covered to be shown.
const LEAST: f32 = 1.0 / 1024.0;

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
    /// What the parts of the same line before this one cover.
    before: Under,
    /// Buffers for what may still change, for the next tile it comes to.
    spare: Vec<Cover>,
    chain: Chain,
    /// All that a brush painted of it, by where it begins, in pixels of
    /// the level from where its cell does.
    patches: HashMap<[i32; 2], Patch>,
    /// Which of those came the last.
    recent: Vec<[i32; 2]>,
}

/// One tile of it.
#[derive(Debug, Default)]
struct Part {
    /// How it looks, and everything it was ever on.
    shown: Cover,
    /// What of that is new.
    dirty: Option<Marks>,
    /// What the parts before it cover here.
    under: Option<Arc<Cover>>,
    /// Where it is drawn, while it is.
    work: Option<Work>,
}

#[derive(Debug, Default)]
struct Work {
    /// What stays; its marks are those since the last look.
    done: Cover,
    /// What may still change.
    tail: Option<Cover>,
}

/// The tiles a line is shown on: where each of them begins.
type On = Vec<(Cell, [f64; 2])>;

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
            before: Under::default(),
            spare: Vec::new(),
            chain: Chain::default(),
            patches: HashMap::new(),
            recent: Vec::new(),
        }
    }

    /// The same line as one that goes on from parts of it that are on the
    /// canvas already and cover `before`: where it is over them it lays
    /// only what all of it would lay more.
    #[must_use]
    pub fn after(self, before: Under) -> Self {
        Self { before, ..self }
    }

    /// `cover` is all that the parts before it cover on the tile `cell`.
    pub fn set_under(&mut self, cell: &Cell, cover: Option<Arc<Cover>>) {
        if let Some(part) = self.parts.get_mut(cell) {
            part.under.clone_from(&cover);
        }
        self.before.set(cell, cover);
    }

    /// What it and the parts before it cover on the tile `cell`, as it
    /// was at the last look; `None` when it is not on it.
    #[must_use]
    pub fn so_far(&self, cell: &Cell) -> Option<Arc<Cover>> {
        let part = self.parts.get(cell)?;
        let mut cover = Cover::default();
        cover.with(&part.shown, false);
        if let Some(under) = &part.under {
            let brushed = self.paint.brushed.as_ref();
            cover.with(under, brushed.is_some_and(|of| of.brush.adds_up()));
        }
        Some(Arc::new(cover))
    }

    /// The same line on tiles of `level`, with nothing of it laid yet.
    #[must_use]
    pub fn on_level(&self, level: i64) -> Self {
        let (paint, home) = (self.paint.clone(), self.home.clone());
        Self::new(self.layer, paint, home, level).after(self.before.clone())
    }

    /// Whether a brush paints it, which hands over what it painted
    /// ([`Self::paste`]), and nothing is laid here.
    #[must_use]
    pub fn is_brushed(&self) -> bool {
        self.paint.brushed.is_some()
    }

    /// How it is painted; it has no knots.
    #[must_use]
    pub fn paint(&self) -> &Line {
        &self.paint
    }

    /// The cell its points are in.
    #[must_use]
    pub fn home(&self) -> &Cell {
        &self.home
    }

    /// The level of the tiles it shows on.
    #[must_use]
    pub fn level(&self) -> i64 {
        self.level
    }

    /// Goes on over `more`, which stays, to `tail`, which may still
    /// change, on the tiles `on`.
    pub fn lay(&mut self, more: &[Knot], tail: &[Knot], on: &HashSet<Cell>) {
        for work in self.parts.values_mut().filter_map(|p| p.work.as_mut()) {
            if let Some(mut cover) = work.tail.take() {
                for (runs, more) in work.done.runs.iter_mut().zip(&cover.runs) {
                    *runs |= more;
                }
                cover.clear();
                self.spare.push(cover);
            }
        }
        let Some((map, on)) = self.on_tiles(on) else {
            return;
        };
        let mut chain = self.chain;
        for knot in more {
            let next = Disc::of(&knot.mapped(&map));
            chain.to(next, &mut |stamp| self.stamp(&stamp, &on, false));
        }
        self.chain = chain;
        for knot in tail {
            let next = Disc::of(&knot.mapped(&map));
            chain.to(next, &mut |stamp| self.stamp(&stamp, &on, true));
        }
        chain.end(&mut |stamp| self.stamp(&stamp, &on, true));
    }

    /// How its points read on the first tile of the level, and where the
    /// tiles `on` are from there.
    fn on_tiles(&self, on: &HashSet<Cell>) -> Option<(Map, On)> {
        let first = self.home.at_level(self.level);
        let map = self.home.map(&first)?;
        let on = on
            .iter()
            .filter_map(|cell| Some((cell.clone(), first.map(cell)?.shift)))
            .collect();
        Some((map, on))
    }

    /// Takes in what a brush painted of it, and shows that on the tiles
    /// `on`.
    pub fn paste(&mut self, patches: Vec<Patch>, on: &HashSet<Cell>) {
        let Some((map, on)) = self.on_tiles(on) else {
            return;
        };
        if !patches.is_empty() {
            self.recent.clear();
        }
        for patch in patches {
            self.put(&patch, &map, &on);
            let at = [patch.0.rect.x0, patch.0.rect.y0];
            self.recent.push(at);
            self.patches.insert(at, patch);
        }
    }

    /// Takes in `patches` as all there is of it: what else a brush painted
    /// of it goes.
    pub fn paste_all(&mut self, mut patches: Vec<Patch>, on: &HashSet<Cell>) {
        let corner = |patch: &Patch| [patch.0.rect.x0, patch.0.rect.y0];
        let known: HashSet<[i32; 2]> = patches.iter().map(corner).collect();
        for (at, mut gone) in self.patches.drain() {
            if !known.contains(&at) {
                gone.0.share.fill(0.0);
                patches.push(gone);
            }
        }
        self.paste(patches, on);
    }

    /// Shows all that a brush painted of it on the tiles `on` too.
    pub fn paste_again(&mut self, on: &HashSet<Cell>) {
        let Some((map, on)) = self.on_tiles(on) else {
            return;
        };
        let patches = std::mem::take(&mut self.patches);
        for patch in patches.values() {
            self.put(patch, &map, &on);
        }
        self.patches = patches;
    }

    /// All that a brush painted of it, as a line of its own; `None` when
    /// that is nothing. Of one that is not done yet only what it painted
    /// the `last`.
    #[must_use]
    pub fn painted(&self, last: bool) -> Option<Self> {
        let mut out = self.on_level(self.level);
        out.patches.clone_from(&self.patches);
        if last {
            out.patches.retain(|at, _| self.recent.contains(at));
        }
        (!out.patches.is_empty()).then_some(out)
    }

    /// What a brush painted of it that goes again with `patches`, as a
    /// line of its own: laid over it, all looks as it does now.
    #[must_use]
    pub fn going(&self, patches: &[Patch]) -> Option<Self> {
        let mut out = self.on_level(self.level);
        for Patch(next) in patches {
            let at = [next.rect.x0, next.rect.y0];
            let Some(Patch(now)) = self.patches.get(&at) else {
                continue;
            };
            let mut gone = now.clone();
            let mut some = false;
            for (share, next) in gone.share.iter_mut().zip(&next.share) {
                *share = ((*share - next) / (1.0 - next).max(LEAST)).clamp(0.0, 1.0);
                some |= *share > LEAST;
            }
            if some {
                out.patches.insert(at, Patch(gone));
            }
        }
        (!out.patches.is_empty()).then_some(out)
    }

    /// Shows `patch` as it is now on those of the tiles `on` it is on.
    fn put(&mut self, patch: &Patch, map: &Map, on: &On) {
        let grid = &patch.0;
        for (cell, by) in on {
            let [x, y] = [0, 1].map(|axis| (map.shift[axis] + by[axis]).round() + 1.0);
            let span = |from: i32, to: i32, by: f64| {
                let [from, to] = [from, to].map(|v| (f64::from(v) + by).clamp(0.0, SIDE as f64));
                from as usize..to as usize
            };
            let (columns, rows) = (
                span(grid.rect.x0, grid.rect.x1, x),
                span(grid.rect.y0, grid.rect.y1, y),
            );
            if columns.is_empty() || rows.is_empty() {
                continue;
            }
            let part = match self.parts.entry(cell.clone()) {
                std::collections::hash_map::Entry::Occupied(known) => known.into_mut(),
                std::collections::hash_map::Entry::Vacant(new) => {
                    if grid.share.iter().all(|share| *share <= 0.0) {
                        continue;
                    }
                    new.insert(Part {
                        under: self.before.on(cell),
                        ..Part::default()
                    })
                }
            };
            // The first of its pixels that is on the tile.
            let left = (columns.start as f64 - x) as i32 - grid.rect.x0;
            let top = (rows.start as f64 - y) as i32 - grid.rect.y0;
            let wide = (grid.rect.x1 - grid.rect.x0) as usize;
            for row in rows.clone() {
                let from = (top as usize + row - rows.start) * wide + left as usize;
                let share = &grid.share[from..from + columns.len()];
                let color = (grid.color.as_ref()).map(|color| &color[from..from + columns.len()]);
                part.replace(row, columns.start, share, color, self.paint.color);
            }
        }
    }

    /// Lays `way`, all that stays of it so far, on the tiles `on` too,
    /// which it was not on. What may still change is to be laid again.
    pub fn catch_up(&mut self, way: &[Knot], on: &HashSet<Cell>) {
        let chain = std::mem::take(&mut self.chain);
        self.lay(way, &[], on);
        self.chain = chain;
    }

    /// Shows on none of the tiles but those `keep` says.
    pub fn leave(&mut self, keep: impl Fn(&Cell) -> bool) {
        self.parts.retain(|cell, _| keep(cell));
    }

    /// Draws `stamp` on each of the tiles it reaches.
    fn stamp(&mut self, stamp: &Stamp, on: &On, tail: bool) {
        let hardness = (!self.paint.is_hard()).then_some(f64::from(self.paint.hardness));
        for (cell, by) in on {
            let stamp = stamp.moved(*by);
            if stamp.rows().is_none() {
                continue;
            }
            let part = self.parts.entry(cell.clone()).or_insert_with(|| Part {
                under: self.before.on(cell),
                ..Part::default()
            });
            let work = part.work.get_or_insert_default();
            let cover = if tail {
                work.tail
                    .get_or_insert_with(|| self.spare.pop().unwrap_or_default())
            } else {
                &mut work.done
            };
            cover.stamp(&stamp, hardness);
        }
    }

    /// Nothing about it changes any more: lets go of what that took.
    pub fn settle(&mut self) {
        self.spare = Vec::new();
        for part in self.parts.values_mut() {
            part.look();
            part.work = None;
        }
    }

    /// The tiles that have to be shown again and where, once.
    pub fn changed(&mut self) -> Vec<(Cell, Marks)> {
        self.parts
            .iter_mut()
            .filter_map(|(cell, part)| {
                part.look();
                Some((cell.clone(), part.dirty.take()?))
            })
            .collect()
    }

    /// Where it shows on the tile `cell`, if it does at all.
    #[must_use]
    pub fn on(&self, cell: &Cell) -> Option<Marks> {
        let runs = &self.parts.get(cell)?.shown.runs;
        runs.iter()
            .any(|runs| *runs != 0)
            .then(|| Marks(runs.clone()))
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
            cover: &part.shown,
            under: part.under.as_deref(),
        })
    }
}

/// Puts what `cell` looks like at `marks` into `pixels` (straight RGBA,
/// all of the tile): `tile` with the lines `lives` on their layers, or
/// the lines alone when there is no tile yet.
pub fn show(tile: Option<&Tile>, lives: &[&Live], cell: &Cell, marks: &Marks, pixels: &mut [u8]) {
    let wet: Vec<Wet<'_>> = lives.iter().filter_map(|live| live.wet(cell)).collect();
    if let Some(tile) = tile {
        tile.show(&wet, marks, pixels);
        return;
    }
    let mut line = Vec::new();
    for (row, from, to) in marks.spans() {
        line.clear();
        line.resize(to - from, CLEAR);
        for wet in &wet {
            wet.stain(row, from, &mut line);
        }
        let at = (row * SIDE + from) * 4;
        let out = &mut pixels[at..at + line.len() * 4];
        for (out, px) in out.as_chunks_mut::<4>().0.iter_mut().zip(&line) {
            *out = shown(*px);
        }
    }
}

impl Part {
    /// Its pixels of `row` from `from` on are `share` strong now and of
    /// the colors `color`, or the color `ink`.
    fn replace(
        &mut self,
        row: usize,
        from: usize,
        share: &[f32],
        color: Option<&[[f32; 3]]>,
        ink: [f32; 3],
    ) {
        let at = row * ROW + from;
        let here = &mut self.shown.px[at..at + share.len()];
        let mut new = 0;
        for (x, (was, now)) in here.iter_mut().zip(share).enumerate() {
            if (*was - now).abs() > LEAST || (*was > 0.0) != (*now > 0.0) {
                *was = *now;
                new |= 1_u64 << ((from + x) / RUN);
            }
        }
        if let Some(color) = color {
            let tint = self.shown.tinted(ink);
            let tint = tint[at..at + share.len()].iter_mut().zip(color);
            for (x, (was, now)) in tint.enumerate() {
                let now = super::print::bytes(*now);
                if *was != now {
                    *was = now;
                    new |= u64::from(share[x] > 0.0) << ((from + x) / RUN);
                }
            }
        }
        if new == 0 {
            return;
        }
        self.shown.runs[row] |= new;
        self.dirty.get_or_insert_with(|| Marks(vec![0; SIDE])).0[row] |= new;
    }

    /// Takes in what was drawn since the last look.
    fn look(&mut self) {
        let Some(Work { done, tail }) = &mut self.work else {
            return;
        };
        for row in 0..SIDE {
            let more = tail.as_ref().map_or(0, |tail| tail.runs[row]);
            let mut left = std::mem::take(&mut done.runs[row]) | more;
            let mut new = 0;
            while left != 0 {
                let run = left.trailing_zeros() as usize;
                left &= left - 1;
                let at = row * ROW + run * RUN;
                let done = run_at(&done.px, at);
                let now = match tail {
                    Some(tail) => {
                        let tail = run_at(&tail.px, at);
                        std::array::from_fn(|at| most(done[at], tail[at]))
                    }
                    None => *done,
                };
                let was = run_at(&self.shown.px, at);
                let mut far = 0.0;
                for (now, was) in now.iter().zip(was) {
                    far = most(far, (now - was).abs());
                }
                if far > LEAST {
                    self.shown.px[at..at + RUN].copy_from_slice(&now);
                    new |= 1 << run;
                }
            }
            if new != 0 {
                self.shown.runs[row] |= new;
                self.dirty.get_or_insert_with(|| Marks(vec![0; SIDE])).0[row] |= new;
            }
        }
    }
}

fn run_at(px: &[f32], at: usize) -> &[f32; RUN] {
    px[at..].first_chunk().unwrap_or(&[0.0; RUN])
}

fn most(a: f32, b: f32) -> f32 {
    if a > b { a } else { b }
}
