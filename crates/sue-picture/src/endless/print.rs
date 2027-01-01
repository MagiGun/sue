//! What a brush lays on the tiles of an endless canvas.
//!
//! A [`Print`] is that of one line on one tile: how strong it is in each
//! pixel, and in which color where the brush has several. The brush
//! engine makes it from the line at the size it is seen at. Prints are
//! kept for a while, so a tile that has one more line on it, or one less,
//! only needs the prints of the others put on each other again.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use sue_brush::buffer::TileSet;
use sue_brush::paint::finish::Field;
use sue_brush::raster::PixelRect;
use sue_brush::replay::track::Track;
use sue_model::brush::ContentHash;

use super::brush::{Brushed, Pen, painted};
use super::cell::{Cell, Map};
use super::cover::{Cover, ROW, RUN, SIDE};
use super::line::{Knot, Line};

/// The most a line is painted larger than it was drawn. Nearer by, what
/// was painted so is shown larger: a picture and a paper have no more to
/// them.
const MOST: f64 = 64.0;

/// The memory prints may take that are kept in case they are needed
/// again.
const MEMORY: usize = 160 << 20;

/// A line narrower than this many pixels shows nothing of its brush but
/// how much it lays.
const FAINT: f64 = 3.0;

/// A line seen at less than that much of its size is painted larger than
/// that and made smaller.
const LESS: f64 = 0.75;

/// The size a line is painted at to be shown `by` times as large as it was
/// drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Size {
    /// How many painted pixels there are to one of its brush.
    pub by: f64,
    /// How many of them each way are one pixel of a tile.
    pub fine: i32,
    /// How many pixels of a tile are as wide as one of them.
    pub larger: f64,
}

impl Size {
    /// That of a line `wide` pixels of its brush across.
    pub fn at(by: f64, wide: f64) -> Self {
        /// A brush so wide is painted well enough.
        const ENOUGH: f64 = 12.0;
        let (mut fine, mut larger) = (1, 1.0);
        if by > MOST {
            larger = (by / MOST).log2().ceil().exp2();
        } else if by < LESS {
            // A paper and the edges of pictures are finer than a pixel,
            // and a thin line is no more than that.
            fine = 2;
            let painted = |fine: i32| by * f64::from(fine);
            while fine < 8 && painted(fine) < 0.75 && painted(fine) * wide < ENOUGH {
                fine *= 2;
            }
        }
        Self {
            by: by * f64::from(fine) / larger,
            fine,
            larger,
        }
    }
}

/// What a brush laid in some pixels, row by row.
#[derive(Clone, Debug)]
pub(super) struct Grid {
    pub rect: PixelRect,
    pub share: Vec<f32>,
    /// The color of each, when it is not the same everywhere.
    pub color: Option<Vec<[f32; 3]>>,
}

fn sides(rect: &PixelRect) -> [usize; 2] {
    [rect.x1 - rect.x0, rect.y1 - rect.y0].map(|v| v.max(0) as usize)
}

impl Grid {
    /// What `track` lays in `rect`, in the color `ink` but where the brush
    /// has others.
    pub fn of(track: &Track, rect: PixelRect, ink: [f32; 3], live: bool) -> Self {
        let [wide, high] = sides(&rect);
        let mut out = Self {
            rect,
            share: vec![0.0; wide * high],
            color: None,
        };
        if wide > 0 && high > 0 {
            track.fields(rect, live, |field| out.take(field, ink));
        }
        out
    }

    fn take(&mut self, field: &Field, ink: [f32; 3]) {
        let [wide, _] = sides(&self.rect);
        let [across, _] = sides(&field.rect);
        if across == 0 {
            return;
        }
        let tinted = field.is_tinted();
        if tinted && self.color.is_none() {
            self.color = Some(vec![ink; self.share.len()]);
        }
        let left = (field.rect.x0 - self.rect.x0) as usize;
        for (row, share) in field.alpha.chunks_exact(across).enumerate() {
            let top = (field.rect.y0 - self.rect.y0) as usize + row;
            let at = top * wide + left;
            self.share[at..at + across].copy_from_slice(share);
            if let Some(color) = self.color.as_mut().filter(|_| tinted) {
                for (x, color) in color[at..at + across].iter_mut().enumerate() {
                    *color = field.ink_at(row * across + x, ink);
                }
            }
        }
    }

    /// It with `fine` pixels each way made one. Its sides are as many
    /// times that.
    pub fn reduced(self, fine: i32) -> Self {
        if fine <= 1 {
            return self;
        }
        let rect = PixelRect {
            x0: self.rect.x0.div_euclid(fine),
            y0: self.rect.y0.div_euclid(fine),
            x1: self.rect.x1.div_euclid(fine),
            y1: self.rect.y1.div_euclid(fine),
        };
        let ([from, _], [wide, high]) = (sides(&self.rect), sides(&rect));
        let fine = fine as usize;
        let part = 1.0 / (fine * fine) as f32;
        let mut share = vec![0.0; wide * high];
        let mut color = self.color.as_ref().map(|_| vec![[0.0_f32; 3]; wide * high]);
        for (row, line) in self.share.chunks_exact(from.max(1)).enumerate() {
            for (x, v) in line.iter().enumerate().filter(|(_, v)| **v > 0.0) {
                let at = row / fine * wide + x / fine;
                share[at] += v * part;
                if let (Some(out), Some(color)) = (&mut color, &self.color) {
                    for (out, c) in out[at].iter_mut().zip(color[row * from + x]) {
                        *out += c * v * part;
                    }
                }
            }
        }
        for (color, share) in color.iter_mut().flatten().zip(&share) {
            *color = color.map(|c| c / share.max(1e-9));
        }
        Self { rect, share, color }
    }

    /// How strong it is at the place `at`, smooth between its pixels, and
    /// in which color.
    fn between(&self, at: [f64; 2], ink: [f32; 3]) -> (f32, [f32; 3]) {
        let [wide, high] = sides(&self.rect);
        let (x, across) = spline(at[0] - f64::from(self.rect.x0));
        let (y, down) = spline(at[1] - f64::from(self.rect.y0));
        let (mut share, mut color) = (0.0, [0.0; 3]);
        for (row, v) in (y..).zip(down) {
            for (column, u) in (x..).zip(across) {
                let inside = |at: i64, side: usize| (0..side as i64).contains(&at);
                if !inside(column, wide) || !inside(row, high) {
                    continue;
                }
                let at = row as usize * wide + column as usize;
                let part = self.share[at] * u * v;
                share += part;
                let here = self.color.as_ref().map_or(ink, |color| color[at]);
                for (color, here) in color.iter_mut().zip(here) {
                    *color += here * part;
                }
            }
        }
        if share <= 0.0 {
            return (0.0, ink);
        }
        (share, color.map(|c| c / share))
    }

    /// All of it together: how much there is, and its color.
    fn sum(&self, ink: [f32; 3]) -> (f64, [f32; 3]) {
        let mut sum = 0.0;
        let mut all = [0.0; 3];
        for (at, share) in self.share.iter().enumerate().filter(|(_, v)| **v > 0.0) {
            let color = self.color.as_ref().map_or(ink, |color| color[at]);
            sum += f64::from(*share);
            for (all, c) in all.iter_mut().zip(color) {
                *all += f64::from(c * share);
            }
        }
        if sum <= 0.0 {
            return (0.0, ink);
        }
        (sum, all.map(|c| (c / sum) as f32))
    }
}

/// The first of the four pixels the place `at` is between, and how much
/// of each there is in it. What is shown larger so has no corners.
fn spline(at: f64) -> (i64, [f32; 4]) {
    let at = at - 0.5;
    let first = at.floor();
    let t = (at - first) as f32;
    let u = 1.0 - t;
    let (t2, u2) = (t * t, u * u);
    let parts = [
        u2 * u / 6.0,
        2.0 / 3.0 - t2 * (1.0 - t * 0.5),
        2.0 / 3.0 - u2 * (1.0 - u * 0.5),
        t2 * t / 6.0,
    ];
    (first as i64 - 1, parts)
}

pub(super) fn bytes(color: [f32; 3]) -> [u8; 3] {
    color.map(|v| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8)
}

/// What one line lays on one tile.
#[derive(Debug, Default)]
pub(super) struct Print {
    /// The runs of each row that have anything, a bit each; no rows when
    /// there is nothing.
    runs: Vec<u64>,
    /// How strong it is in the pixels of those, 65535 the most.
    share: Vec<u16>,
    /// Their colors, when it has more than one.
    tint: Vec<[u8; 3]>,
}

impl Print {
    /// That of `grid`, in pixels of the tile.
    pub(super) fn of(grid: &Grid) -> Self {
        let mut out = Self {
            runs: vec![0; SIDE],
            ..Self::default()
        };
        let [wide, high] = sides(&grid.rect);
        let [left, top] = [grid.rect.x0, grid.rect.y0].map(|v| v.max(0) as usize);
        let end = (left + wide).min(SIDE);
        for row in 0..high.min(SIDE.saturating_sub(top)) {
            let line = &grid.share[row * wide..][..end.saturating_sub(left)];
            for run in left / RUN..end.div_ceil(RUN) {
                let from = (run * RUN).max(left);
                let to = (run * RUN + RUN).min(end);
                let here = &line[from - left..to - left];
                // Less than that is nothing in the colors of a layer.
                if here.iter().all(|v| *v < 1.0 / 4096.0) {
                    continue;
                }
                out.runs[top + row] |= 1 << run;
                let (first, past) = (from - run * RUN, to - run * RUN);
                let at = out.share.len();
                out.share.resize(at + RUN, 0);
                for (out, v) in out.share[at + first..at + past].iter_mut().zip(here) {
                    *out = (v.clamp(0.0, 1.0) * 65535.0 + 0.5) as u16;
                }
                if let Some(color) = &grid.color {
                    out.tint.resize(at + RUN, [0; 3]);
                    let here = &color[row * wide + from - left..][..past - first];
                    for (out, c) in out.tint[at + first..at + past].iter_mut().zip(here) {
                        *out = bytes(*c);
                    }
                }
            }
        }
        if out.share.is_empty() {
            return Self::default();
        }
        out.share.shrink_to_fit();
        out.tint.shrink_to_fit();
        out
    }

    fn bytes(&self) -> usize {
        self.runs.len() * 8 + self.share.len() * 2 + self.tint.len() * 3 + 96
    }
}

/// How much two parts of a line cover together where they cover `a` and
/// `b`.
#[inline]
pub(super) fn joined(a: f32, b: f32, adds: bool) -> f32 {
    if adds { a + b - a * b } else { a.max(b) }
}

impl Cover {
    /// Puts `print` on it, the stronger of the two in each pixel or, when
    /// it `adds` up, both; `ink` is the color of the line. `true` when
    /// there is any of it.
    pub(super) fn print(&mut self, print: &Print, ink: [f32; 3], adds: bool) -> bool {
        if !print.tint.is_empty() {
            self.tinted(ink);
        }
        let mut at = 0;
        for (row, runs) in print.runs.iter().enumerate() {
            self.runs[row] |= runs;
            let mut left = *runs;
            while left != 0 {
                let to = row * ROW + left.trailing_zeros() as usize * RUN;
                left &= left - 1;
                let share = &print.share[at..at + RUN];
                let here = &mut self.px[to..to + RUN];
                if let (Some(tint), false) = (&mut self.tint, print.tint.is_empty()) {
                    let tint = &mut tint[to..to + RUN];
                    for (x, color) in print.tint[at..at + RUN].iter().enumerate() {
                        if f32::from(share[x]) * (1.0 / 65535.0) > here[x] {
                            tint[x] = *color;
                        }
                    }
                }
                for (px, share) in here.iter_mut().zip(share) {
                    *px = joined(*px, f32::from(*share) * (1.0 / 65535.0), adds);
                }
                at += RUN;
            }
        }
        at > 0
    }

    /// It has a color in each pixel from now on, `ink` where it had none.
    pub(super) fn tinted(&mut self, ink: [f32; 3]) -> &mut Vec<[u8; 3]> {
        let ink = bytes(ink);
        self.tint.get_or_insert_with(|| vec![ink; ROW * SIDE])
    }
}

/// Which line a print is of, and where its tile is.
type Key = (u64, [u64; 3]);

/// The prints that were needed last.
#[derive(Default)]
struct Kept {
    prints: HashMap<Key, (Arc<Print>, u64)>,
    bytes: usize,
    clock: u64,
}

impl Kept {
    fn get(&mut self, key: &Key) -> Option<Arc<Print>> {
        self.clock += 1;
        let (print, used) = self.prints.get_mut(key)?;
        *used = self.clock;
        Some(Arc::clone(print))
    }

    fn put(&mut self, key: Key, print: &Arc<Print>) {
        self.clock += 1;
        self.bytes += print.bytes();
        if let Some((was, _)) = self.prints.insert(key, (Arc::clone(print), self.clock)) {
            self.bytes -= was.bytes();
        }
        if self.bytes <= MEMORY {
            return;
        }
        // Down to three quarters, the ones not needed for longest first.
        let mut all: Vec<(u64, Key)> = self
            .prints
            .iter()
            .map(|(key, (_, used))| (*used, *key))
            .collect();
        all.sort_unstable_by_key(|(used, _)| *used);
        for (_, key) in all {
            if self.bytes <= MEMORY / 4 * 3 {
                break;
            }
            if let Some((print, _)) = self.prints.remove(&key) {
                self.bytes -= print.bytes();
            }
        }
    }
}

fn kept() -> std::sync::MutexGuard<'static, Kept> {
    static KEPT: OnceLock<Mutex<Kept>> = OnceLock::new();
    KEPT.get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
}

/// What was worked out about one line. A line that is another one, if
/// only by its color, has one of its own.
#[derive(Debug)]
pub struct Own {
    number: u64,
    even: OnceLock<Even>,
}

impl Default for Own {
    fn default() -> Self {
        static LAST: AtomicU64 = AtomicU64::new(0);
        Self {
            number: LAST.fetch_add(1, Ordering::Relaxed),
            even: OnceLock::new(),
        }
    }
}

impl Clone for Own {
    fn clone(&self) -> Self {
        Self::default()
    }
}

impl PartialEq for Own {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

/// How an even round line looks as a brush does from far off.
#[derive(Clone, Copy, Debug)]
pub(super) struct Even {
    /// How much it lays, held against a round one as wide and as strong.
    share: f64,
    color: [f32; 3],
}

#[cfg(test)]
impl Even {
    pub const fn share(&self) -> f64 {
        self.share
    }

    pub const fn color(&self) -> [f32; 3] {
        self.color
    }
}

/// Whether `line` is so far off that nothing of its brush shows but how
/// much it lays.
pub(super) fn is_faint(line: &Line, map: &Map) -> bool {
    (line.brushed.as_ref()).is_some_and(|brushed| brushed.reach * 2.0 * map.scale < FAINT)
}

/// How wide `line` is where it is widest.
fn wide(line: &Line) -> f64 {
    let radii = line.knots.iter().map(|knot| knot.radius);
    radii.fold(0.0, f64::max) * 2.0
}

/// The line of a round tip that lays as much as `line` does, and its
/// color: as good from far off.
pub(super) fn even(line: &Line) -> (Line, [f32; 3]) {
    let even = (line.brushed.as_ref())
        .and_then(|brushed| {
            let own = &brushed.own.even;
            own.get().copied().or_else(|| {
                let even = usual(line)?;
                Some(*own.get_or_init(|| even))
            })
        })
        .unwrap_or(Even {
            share: 1.0,
            color: line.color,
        });
    let mut out = round(line);
    for knot in &mut out.knots {
        *knot = Knot {
            // More than all of its way is a wider way.
            radius: knot.radius * even.share.max(1.0),
            strength: knot.strength * even.share.min(1.0) as f32,
            ..*knot
        };
    }
    (out, even.color)
}

/// `line` with an even round tip.
fn round(line: &Line) -> Line {
    Line {
        brushed: None,
        hardness: 1.0,
        knots: line.knots.clone(),
        ..*line
    }
}

/// A number in steps, so that what is nearly the same is found again: the
/// step it is at and what it is there.
#[derive(Clone, Copy, Debug)]
pub(super) enum Step {
    /// So many to one.
    Even(f32),
    /// So many until it is twice as much.
    Twice(f32),
}

impl Step {
    fn of(self, v: f32) -> (i32, f32) {
        /// As good as nothing.
        const LEAST: f32 = 1e-3;
        match self {
            Self::Even(steps) => {
                let at = (v * steps).round();
                (at as i32, at / steps)
            }
            Self::Twice(_) if v.abs() < LEAST => (i32::MAX, 0.0),
            Self::Twice(steps) => {
                let at = (v.abs().log2() * steps).round();
                let sign = if v < 0.0 { -1.0 } else { 1.0 };
                // No number of steps is as large as that.
                let far = if v < 0.0 { 1 << 20 } else { 0 };
                (at as i32 + far, (at / steps).exp2() * sign)
            }
        }
    }
}

/// How many numbers say how a brush was held all along a line.
const HELD: usize = 15;

/// A brush and how it was held, in steps, and its colors when they matter.
type Way = (ContentHash, [i32; HELD], Option<[i32; 6]>);

/// What lines of a brush lay that was held in some way.
#[derive(Clone, Copy, Debug)]
enum Lays {
    /// So much, in the color of the line.
    Plain(f64),
    /// It depends on the colors.
    Tinted,
    In(Even),
}

/// In how many ways a tip may be turned against the way of its line, half
/// a turn being none.
const TURNS: usize = 4;

/// How the brush of `line` lays paint where it is held as it mostly was
/// along that, turned each way as much of it as it was. It is found out
/// once for each way to hold it: the thousands of lines of a picture are
/// painted with a few brushes.
fn usual(line: &Line) -> Option<Even> {
    /// Less of a line than that turned some way does not count.
    const LITTLE: f64 = 0.05;
    let brushed = line.brushed.as_deref()?;
    let size = brushed.brush.size().filter(|size| *size > 0.0)?;
    let count = line.knots.len().div_ceil(2);
    let (mut pen, mut radius, mut strength) = ([0.0_f32; 12], 0.0, 0.0);
    let mut turned = [0.0_f64; TURNS];
    for at in 0..count {
        let knot = &line.knots[at * 2];
        let here = brushed.pens.at(at);
        let [a, b] = [at.saturating_sub(1), (at + 1).min(count - 1)].map(|at| &line.knots[at * 2]);
        let way = [0, 1].map(|axis| b.at[axis] - a.at[axis]);
        let turn = (f64::from(here.angle) - way[1].atan2(way[0]).to_degrees()) / 180.0;
        let turn = turn.rem_euclid(1.0) * TURNS as f64;
        let (first, rest) = (turn.floor(), turn.fract());
        let much = way[0].hypot(way[1]) * knot.radius * f64::from(knot.strength);
        turned[first as usize % TURNS] += much * (1.0 - rest);
        turned[(first as usize + 1) % TURNS] += much * rest;
        for (sum, v) in pen.iter_mut().zip(here.held()) {
            *sum += v;
        }
        radius += knot.radius;
        strength += knot.strength;
    }
    let part = 1.0 / count.max(1) as f32;
    let larger = (radius * f64::from(part) * 2.0 / brushed.unit / size) as f32;

    let mut steps = [0; HELD];
    let mut step = |at: usize, step: Step, v: f32| {
        let (found, v) = step.of(v);
        steps[at] = found;
        v
    };
    let pen = Pen::held_so(std::array::from_fn(|at| {
        step(at, Pen::STEPS[at], pen[at] * part)
    }));
    let strength = step(HELD - 3, Step::Even(8.0), strength * part).max(1.0 / 16.0);
    let larger = f64::from(step(HELD - 2, Step::Twice(3.0), larger)).max(1e-3);
    let held = Held {
        steps,
        pen,
        strength,
        radius: size * larger * 0.5,
    };

    let all: f64 = turned.iter().sum();
    if all <= 0.0 {
        return held.lays(line, 0);
    }
    let (mut share, mut color, mut whole) = (0.0, [0.0; 3], 0.0);
    for (turn, much) in turned.iter().enumerate() {
        if *much < all * LITTLE {
            continue;
        }
        let even = held.lays(line, turn)?;
        share += even.share * much;
        for (sum, c) in color.iter_mut().zip(even.color) {
            *sum += f64::from(c) * even.share * much;
        }
        whole += much;
    }
    Some(Even {
        color: if share > 0.0 {
            color.map(|c| (c / share) as f32)
        } else {
            line.color
        },
        share: share / whole,
    })
}

/// How a brush was held all along a line.
struct Held {
    steps: [i32; HELD],
    pen: Pen,
    strength: f32,
    /// In pixels of the brush.
    radius: f64,
}

impl Held {
    /// How the brush of `line` lays paint held so, its tip turned by
    /// `turn` of [`TURNS`] against the way: what it does straight on.
    fn lays(&self, line: &Line, turn: usize) -> Option<Even> {
        static ALL: OnceLock<Mutex<HashMap<Way, Lays>>> = OnceLock::new();
        /// So many ways are all that are kept.
        const MOST: usize = 1 << 14;
        /// How many shades of each color.
        const SHADES: Step = Step::Even(15.0);
        let all = || {
            ALL.get_or_init(Mutex::default)
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
        };
        let keep = |way: Way, lays: Lays| {
            let mut all = all();
            if all.len() >= MOST {
                all.clear();
            }
            all.insert(way, lays);
        };
        let brushed = line.brushed.as_deref()?;
        let mut steps = self.steps;
        steps[HELD - 1] = turn as i32;
        let way = (*brushed.brush.hash(), steps, None);
        let known = all().get(&way).copied();
        if let Some(Lays::Plain(share)) = known {
            return Some(Even {
                share,
                color: line.color,
            });
        }
        // A color is a little off where its shade is.
        let shade = |color: [f32; 3]| color.map(|v| SHADES.of(v));
        let (main, sub) = (shade(line.color), shade(brushed.sub));
        let in_color = |even: Even| Even {
            color: std::array::from_fn(|at| {
                (even.color[at] + line.color[at] - main[at].1).clamp(0.0, 1.0)
            }),
            ..even
        };
        let shades = std::array::from_fn(|at| [main, sub].as_flattened()[at].0);
        let colored = (way.0, way.1, Some(shades));
        if matches!(known, Some(Lays::Tinted))
            && let Some(Lays::In(even)) = all().get(&colored).copied()
        {
            return Some(in_color(even));
        }

        // As long as some of its pictures take.
        let knots: Vec<Knot> = [0.0, 16.0, 32.0]
            .map(|at| Knot {
                strength: self.strength,
                ..Knot::new([at * self.radius, 0.0], self.radius)
            })
            .into();
        let pen = Pen {
            angle: turn as f32 * (180.0 / TURNS as f32),
            ..self.pen
        };
        let [main, sub] = [main, sub].map(|color| color.map(|(_, v)| v));
        let on = Brushed::new(Arc::clone(&brushed.brush), 7, sub, &Cell::new(0, 0, 0), 1.0);
        let straight = Line {
            color: main,
            opacity: 1.0,
            brushed: Some(Arc::new(on.along(&knots, &[pen, pen]))),
            knots,
            ..*line
        };
        let (even, tinted) = measured(&straight)?;
        if !tinted {
            keep(way, Lays::Plain(even.share));
            return Some(Even {
                share: even.share,
                color: line.color,
            });
        }
        keep(way, Lays::Tinted);
        keep(colored, Lays::In(even));
        Some(in_color(even))
    }
}

/// How much `line` lays, held against an even round one, and whether it
/// has colors of its own.
pub(super) fn measured(line: &Line) -> Option<(Even, bool)> {
    let widest = wide(line) * 0.5;
    if widest <= 0.0 {
        return None;
    }
    // Small, but large enough to have its pictures in it, around the
    // middle of it.
    let scale = 5.0 / widest;
    let middle = line.knots[line.knots.len() / 4 * 2].at;
    let map = Map {
        scale,
        shift: middle.map(|v| super::CELL * 0.5 - v * scale),
    };
    let grid = on_tile(line, &map)?;
    let (sum, color) = grid.sum(line.color);
    let mut cover = Cover::default();
    cover.path(&round(line), &map);
    let plain: f64 = cover.px.iter().map(|v| f64::from(*v)).sum();
    let share = if plain > 0.0 { sum / plain } else { 1.0 };
    Some((Even { share, color }, grid.color.is_some()))
}

/// What `line` lays on the tile `map` takes it to, in the tile's pixels.
pub(super) fn on_tile(line: &Line, map: &Map) -> Option<Grid> {
    let brushed = line.brushed.as_deref()?;
    let size = Size::at(map.scale * brushed.unit, wide(line) / brushed.unit);
    if size.larger > 1.0 {
        return larger(line, map, size);
    }
    // Where it is at all, in pixels of the tile.
    let reach = line.bounds();
    let shift = map.shift.map(f64::round);
    let span = |axis: usize| {
        let at = |v: f64| v * map.scale + shift[axis] + 1.0;
        let first = at(reach[axis]).floor().clamp(0.0, SIDE as f64);
        let last = at(reach[axis + 2]).ceil().clamp(0.0, SIDE as f64);
        [first, last].map(|v| ((v - 1.0 - shift[axis]) as i32) * size.fine)
    };
    let ([x0, x1], [y0, y1]) = (span(0), span(1));
    let area = PixelRect { x0, y0, x1, y1 };
    if area.is_empty() {
        return None;
    }
    let track = painted(line, size.by, &TileSet::of_rect(area))?;
    let mut grid = Grid::of(&track, area, line.color, false).reduced(size.fine);
    let by = shift.map(|v| v as i32 + 1);
    grid.rect = PixelRect {
        x0: grid.rect.x0 + by[0],
        y0: grid.rect.y0 + by[1],
        x1: grid.rect.x1 + by[0],
        y1: grid.rect.y1 + by[1],
    };
    Some(grid)
}

/// [`on_tile`] for a line looked at from so near that what was painted is
/// shown larger.
fn larger(line: &Line, map: &Map, size: Size) -> Option<Grid> {
    // Where the middle of a pixel of the tile is, in painted ones.
    let at = |pixel: usize, axis: usize| (pixel as f64 - 0.5 - map.shift[axis]) / size.larger;
    let span = |axis: usize| {
        let first = (at(0, axis) - 0.5).floor() - 1.0;
        let last = (at(SIDE - 1, axis) - 0.5).floor() + 3.0;
        [first as i32, last as i32]
    };
    let ([x0, x1], [y0, y1]) = (span(0), span(1));
    let area = PixelRect { x0, y0, x1, y1 };
    let track = painted(line, size.by, &TileSet::of_rect(area))?;
    let from = Grid::of(&track, area, line.color, false);
    if from.share.iter().all(|v| *v <= 0.0) {
        return None;
    }
    let [wide, high] = sides(&area);
    let across: Vec<(usize, [f32; 4])> = (0..SIDE)
        .map(|x| {
            let (first, parts) = spline(at(x, 0) - f64::from(x0));
            (first.clamp(0, wide as i64 - 4) as usize, parts)
        })
        .collect();
    let mut out = Grid {
        rect: PixelRect {
            x0: 0,
            y0: 0,
            x1: SIDE as i32,
            y1: SIDE as i32,
        },
        share: vec![0.0; SIDE * SIDE],
        color: from.color.as_ref().map(|_| vec![line.color; SIDE * SIDE]),
    };
    // Share and color of the four rows a row of the tile is between, as
    // one: first down, then across.
    let mut row = vec![[0.0_f32; 4]; wide];
    for y in 0..SIDE {
        let (first, parts) = spline(at(y, 1) - f64::from(y0));
        let first = first.clamp(0, high as i64 - 4) as usize;
        row.fill([0.0; 4]);
        for (down, part) in parts.iter().enumerate() {
            let line_at = (first + down) * wide;
            for (x, out) in row.iter_mut().enumerate() {
                let share = from.share[line_at + x] * part;
                out[3] += share;
                if let Some(color) = &from.color {
                    for (out, c) in out.iter_mut().zip(color[line_at + x]) {
                        *out += c * share;
                    }
                }
            }
        }
        for (x, (first, parts)) in across.iter().enumerate() {
            let mut sum = [0.0_f32; 4];
            for (px, part) in row[*first..*first + 4].iter().zip(parts) {
                for (sum, v) in sum.iter_mut().zip(px) {
                    *sum += v * part;
                }
            }
            let [r, g, b, share] = sum;
            out.share[y * SIDE + x] = share;
            if let Some(color) = &mut out.color
                && share > 0.0
            {
                color[y * SIDE + x] = [r, g, b].map(|c| c / share);
            }
        }
    }
    Some(out)
}

/// What `line` lays on the tile `map` takes it to, if that is there
/// already or is quickly made of what is there.
pub(super) fn ready(line: &Line, map: &Map) -> Option<Arc<Print>> {
    let brushed = line.brushed.as_deref()?;
    let key = key(brushed, map);
    let known = kept().get(&key);
    known.or_else(|| {
        let print = Arc::new(Print::of(&nearer(line, map)?));
        kept().put(key, &print);
        Some(print)
    })
}

/// [`ready`], or made now. It is made once as long as it is needed.
pub(super) fn print(line: &Line, map: &Map) -> Arc<Print> {
    let Some(brushed) = line.brushed.as_deref() else {
        return Arc::default();
    };
    ready(line, map).unwrap_or_else(|| {
        let grid = on_tile(line, map);
        let print = Arc::new(grid.map_or_else(Print::default, |grid| Print::of(&grid)));
        kept().put(key(brushed, map), &print);
        print
    })
}

fn key(brushed: &Brushed, map: &Map) -> Key {
    let [x, y] = map.shift;
    (brushed.own.number, [map.scale, x, y].map(f64::to_bits))
}

/// What `line` lays on the tile `map` takes it to, from what it lays on
/// the four tiles one level further in: when it is small that is what it
/// would be made of anyway. `None` when those are not all there.
pub(super) fn nearer(line: &Line, map: &Map) -> Option<Grid> {
    /// The pixels of a tile without its rim.
    const INNER: i32 = SIDE as i32 - 2;
    let brushed = line.brushed.as_deref()?;
    if map.scale * brushed.unit >= LESS {
        return None;
    }
    let reach = line.bounds();
    let mut parts = Vec::with_capacity(4);
    for at in [[0, 0], [1, 0], [0, 1], [1, 1]] {
        let map = Map {
            scale: map.scale * 2.0,
            shift: [0, 1].map(|axis| map.shift[axis] * 2.0 - f64::from(at[axis] * INNER)),
        };
        let is_there = (0..2).all(|axis| {
            let [first, last] =
                [reach[axis], reach[axis + 2]].map(|v| v * map.scale + map.shift[axis]);
            first < f64::from(INNER) + 1.0 && last > -1.0
        });
        if is_there {
            parts.push((at, key(brushed, &map)));
        }
    }
    let parts: Vec<([i32; 2], Arc<Print>)> = {
        let mut kept = kept();
        let found = (parts.into_iter()).map(|(at, key)| Some((at, kept.get(&key)?)));
        found.collect::<Option<_>>()?
    };
    let tinted = parts.iter().any(|(_, print)| !print.tint.is_empty());
    let mut out = Grid {
        rect: PixelRect {
            x0: 0,
            y0: 0,
            x1: SIDE as i32,
            y1: SIDE as i32,
        },
        share: vec![0.0; SIDE * SIDE],
        color: tinted.then(|| vec![[0.0; 3]; SIDE * SIDE]),
    };
    // Which pixel one of the four goes to, and how much of that it is. Of
    // the two that go to the rim only one is there.
    let goes = |at: usize, side: i32| {
        let inside = at as i32 - 1;
        // The other one of the two tiles that meet has it.
        if inside == (if side == 0 { INNER } else { -1 }) {
            return None;
        }
        let whole = inside + side * INNER;
        let part = if (0..INNER * 2).contains(&whole) {
            0.5
        } else {
            1.0
        };
        Some(((whole.div_euclid(2) + 1) as usize, part))
    };
    for (side, print) in &parts {
        let across: Vec<Option<(usize, f32)>> = (0..SIDE).map(|x| goes(x, side[0])).collect();
        let mut at = 0;
        for (row, runs) in print.runs.iter().enumerate() {
            let down = goes(row, side[1]);
            let mut left = *runs;
            while left != 0 {
                let first = left.trailing_zeros() as usize * RUN;
                left &= left - 1;
                let here = at..at + RUN;
                at += RUN;
                let Some((y, high)) = down else { continue };
                for (x, from) in here.enumerate() {
                    let Some(&Some((x, wide))) = across.get(first + x) else {
                        continue;
                    };
                    let share = f32::from(print.share[from]) * (1.0 / 65535.0) * high * wide;
                    let to = y * SIDE + x;
                    out.share[to] += share;
                    if let Some(color) = &mut out.color {
                        let tint = print.tint.get(from).map_or(line.color, |tint| {
                            tint.map(|v| f32::from(v) * (1.0 / 255.0))
                        });
                        for (sum, c) in color[to].iter_mut().zip(tint) {
                            *sum += c * share;
                        }
                    }
                }
            }
        }
    }
    for (color, share) in out.color.iter_mut().flatten().zip(&out.share) {
        *color = color.map(|c| c / share.max(1e-9));
    }
    Some(out)
}

/// How strong `line` is at the place its cell's `at` is, and its color
/// there, looked at from as near as can be.
pub(super) fn closely(line: &Line, at: [f64; 2]) -> Option<(f32, [f32; 3])> {
    let brushed = line.brushed.as_deref()?;
    let at = at.map(|v| v / brushed.unit * MOST);
    let [x0, y0] = at.map(|v| (v - 0.5).floor() as i32 - 1);
    let area = PixelRect {
        x0,
        y0,
        x1: x0 + 4,
        y1: y0 + 4,
    };
    let track = painted(line, MOST, &TileSet::of_rect(area))?;
    Some(Grid::of(&track, area, line.color, false).between(at, line.color))
}
