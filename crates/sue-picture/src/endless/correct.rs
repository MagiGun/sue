//! Correct Line: lines that are made wider, narrower, smoother or bent
//! after they were drawn.
//!
//! A line stays the same curves wherever it was not touched. Where its
//! width changes it goes on along exactly the way it went, and is only cut
//! into as many curves as its new width needs.

use std::collections::HashSet;
use std::sync::Arc;

mod bend;
mod points;
mod redraw;

pub use points::{Click, Grip, Point, Shape, points};

use sue_core::EntityId;

use super::brush::Pen;
use super::cell::Cell;
use super::cut::{Cut, Place, Sight, fine, nearest, room, stretched, take_between};
use super::index::World;
use super::line::{Knot, Line, Piece, along, halves, wider};
use super::pick::Placed;
use super::restyle::widest;
use crate::correct::Widen;

use bend::{Loose, Open, connected, end_of, smoothed};
use redraw::redrawn;

/// How many times a curve is halved at most.
const HALVES: u32 = 14;

/// So many levels farther out than it is looked at a line can still be
/// changed: nearer by, its numbers are too coarse for it.
const DEEPEST: f64 = 4096.0;

/// What is done to lines.
#[derive(Clone, Debug)]
pub enum Mend {
    /// Adjust line width, `by` pixels of the screen. With `whole` all of a
    /// line that is touched, once.
    Width { how: Widen, by: f64, whole: bool },
    /// Redraw vector line width: as wide as the pen was pressed there.
    Trace(Arc<Trace>),
    /// Simplify vector line: smoother, and more so the higher `level`, 1
    /// to 5. With `short`, lines shorter than the tip is wide go.
    Simplify { level: u32, short: bool },
    /// Connect vector lines: the two ends under the tip that are nearest
    /// to each other are joined, or one of `only` and another.
    Connect { only: Option<One> },
    /// Split line: the line nearest to the middle of the tip becomes two
    /// there, each as it was.
    Split,
    /// Control point: what a click does to the one nearest to the middle
    /// of the tip, or to the line there.
    Point(Click),
    /// Redraw vector line: along `path`, in units of the cell, calmed by
    /// `calm` pixels. With `free` the line ends where that does.
    Redraw {
        path: Arc<Vec<[f64; 2]>>,
        calm: f64,
        free: bool,
    },
}

/// Where the pen went over lines and how hard it was pressed.
#[derive(Debug, Default)]
pub struct Trace {
    /// The places, and the pressure as the radius, in units of a cell.
    path: Vec<Knot>,
    /// The boxes around every [`RUN`] steps of it.
    boxes: Vec<[f64; 4]>,
    /// How far from it lines follow.
    reach: f64,
}

/// So many steps of a trace are in one box.
const RUN: usize = 16;

impl Trace {
    /// The way through `path` (places in units of a cell, each with the
    /// pressure there), which lines follow that are within `reach`.
    #[must_use]
    pub fn new(path: &[([f64; 2], f64)], reach: f64) -> Self {
        let mut knots: Vec<Knot> = Vec::with_capacity(path.len().max(2));
        for (at, pressure) in path {
            let knot = Knot::new(*at, pressure.clamp(0.0, 1.0));
            match knots.last_mut() {
                // The hand rests: it is pressed harder and harder.
                Some(last) if apart(last.at, knot.at) < reach * 1e-3 => {
                    last.radius = last.radius.max(knot.radius);
                }
                _ => knots.push(knot),
            }
        }
        if let [only] = knots[..] {
            knots.push(only);
        }
        let boxes = (0..knots.len().saturating_sub(1))
            .step_by(RUN)
            .map(|from| room(&knots[from..=(from + RUN).min(knots.len() - 1)]))
            .collect();
        Self {
            path: knots,
            boxes,
            reach,
        }
    }

    /// How far `at` is from it, and how hard the pen was pressed there.
    fn near(&self, at: [f64; 2]) -> Option<(f64, f64)> {
        let mut best = (self.reach, None);
        for (run, around) in self.boxes.iter().enumerate() {
            if off(around, at) >= best.0 {
                continue;
            }
            let last = self.path.len() - 1;
            for step in run * RUN..((run + 1) * RUN).min(last) {
                let [a, b] = [&self.path[step], &self.path[step + 1]];
                let t = nearest_on(a.at, b.at, at);
                let here = a.mix(b, t);
                let away = apart(here.at, at);
                if away < best.0 {
                    best = (away, Some(here.radius));
                }
            }
        }
        best.1.map(|pressure| (best.0, pressure))
    }

    /// Whether some of `piece`, in units of its cell, may follow it.
    fn is_near(&self, piece: &Piece) -> bool {
        let [left, top, right, bottom] = wider(room(piece), self.reach);
        (self.boxes.iter())
            .any(|[l, t, r, b]| left <= *r && right >= *l && top <= *b && bottom >= *t)
    }
}

/// Lines under a round tip, or under a trace, on their way to what they
/// are to be. Each is looked at as all were when it came there: nothing may
/// change before the work is done.
#[derive(Debug)]
pub struct Mending {
    layer: EntityId,
    cell: Cell,
    /// The tip, in units of the cell, of which a pixel of the screen has
    /// `pixel`.
    tip: Knot,
    pixel: f64,
    mend: Mend,
    /// The lines still to be looked at, the first of them last.
    left: Vec<Placed>,
    /// The lines and strokes that are done with, and the ones done with at
    /// this place.
    done: HashSet<One>,
    here: HashSet<One>,
    /// The ends of lines under the tip.
    ends: Vec<End>,
    cut: Cut,
}

/// What all parts of a line have in common and no other line has.
pub type One = (bool, i64);

/// See [`One`].
#[must_use]
pub fn one(line: &Line) -> One {
    let stroke = line.stroke();
    (stroke.is_some(), stroke.unwrap_or(line.order))
}

/// An end of a stroke, its start or the other one, in units of the cell it
/// is looked at from.
#[derive(Debug)]
struct End {
    stroke: Arc<Vec<Placed>>,
    start: bool,
    at: [f64; 2],
}

impl Mending {
    /// A round tip of `radius` at `at` of `cell`, of whose units a pixel
    /// of the screen has `pixel`, over the lines of `layer` but for those
    /// of `done`. A trace comes over all it was near.
    #[must_use]
    pub fn new(
        world: &World,
        layer: EntityId,
        cell: &Cell,
        at: [f64; 2],
        [radius, pixel]: [f64; 2],
        mend: &Mend,
        done: &HashSet<One>,
    ) -> Self {
        let mut left = match mend {
            Mend::Split | Mend::Point(_) | Mend::Redraw { .. } => Vec::new(),
            Mend::Width { .. } | Mend::Simplify { .. } | Mend::Connect { .. } => {
                world.near_tip(layer, cell, &[Knot::new(at, radius); 2])
            }
            Mend::Trace(trace) => {
                let mut known = HashSet::new();
                (trace.boxes.iter())
                    .flat_map(|[left, top, right, bottom]| {
                        // A tip as large as the box.
                        let at = [(left + right) * 0.5, (top + bottom) * 0.5];
                        let half = (right - left).max(bottom - top) * 0.5;
                        let tip = [Knot::new(at, half + trace.reach); 2];
                        world.near_tip(layer, cell, &tip)
                    })
                    .filter(|(_, line)| known.insert(Arc::as_ptr(line)))
                    .collect()
            }
        };
        left.retain(|(_, line)| !done.contains(&one(line)));
        left.sort_by_key(|(_, line)| std::cmp::Reverse(line.order));
        Self {
            layer,
            cell: cell.clone(),
            tip: Knot::new(at, radius),
            pixel,
            mend: mend.clone(),
            left,
            done: HashSet::new(),
            here: HashSet::new(),
            ends: Vec::new(),
            cut: match mend {
                Mend::Split => split(world, layer, Sight { cell, pixel }, at, radius),
                Mend::Point(Click::Add) => {
                    points::added(world, layer, Sight { cell, pixel }, at, radius)
                }
                Mend::Point(click) => {
                    let mut missed = Cut::default();
                    Grip::new(world, layer, cell, at, [radius, pixel], &mut missed)
                        .map_or(missed, |grip| grip.clicked(*click))
                }
                Mend::Redraw { path, calm, free } => {
                    let sight = Sight { cell, pixel };
                    redrawn(world, layer, sight, path, radius, (*free, *calm))
                }
                _ => Cut::default(),
            },
        }
    }

    /// Looks at the next lines, one at least, until `late` says so; `true`
    /// when there is none left. `world` has to be as it was before.
    pub fn go_on(&mut self, world: &World, late: &dyn Fn() -> bool) -> bool {
        while let Some((home, line)) = self.left.pop() {
            self.look(world, &home, &line);
            if late() {
                break;
            }
        }
        if self.left.is_empty() && !self.ends.is_empty() {
            self.connect(world);
        }
        self.left.is_empty()
    }

    /// What is to be done once there is no line left to look at, and the
    /// lines that are not to be touched again.
    #[must_use]
    pub fn done(self) -> (Cut, HashSet<One>) {
        (self.cut, self.done)
    }

    fn look(&mut self, world: &World, home: &Arc<Cell>, line: &Arc<Line>) {
        if self.done.contains(&one(line)) {
            return;
        }
        let Some(map) = self.cell.map(home) else {
            return;
        };
        let tip = self.tip.mapped(&map);
        let mend = self.mend.clone();
        if !matches!(mend, Mend::Trace(_)) && !is_near(line, &tip) {
            return;
        }
        if line.kind.is_filled() {
            self.cut.filled = true;
            return;
        }
        // A pixel of the screen where the line is.
        let pixel = self.pixel * map.scale;
        if pixel < 1.0 / DEEPEST {
            self.cut.far = true;
            return;
        }
        match mend {
            Mend::Width { how, by, whole } if whole => {
                self.done.insert(one(line));
                for (home, line) in world.whole(self.layer, home, line) {
                    let Some(map) = self.cell.map(&home) else {
                        continue;
                    };
                    let pixel = self.pixel * map.scale;
                    let wide = |knot: &Knot| widened(knot, how, by * pixel, [1.0, 1.0], pixel);
                    let long = f64::INFINITY;
                    let new = reshaped(&line, [long, pixel], &|_| true, &wide);
                    self.became(&home, &line, new);
                }
            }
            Mend::Width { how, by, .. } => {
                let step = if how == Widen::Fix { 1.0 } else { 0.25 };
                let wide = |knot: &Knot| {
                    let away = apart(knot.at, tip.at);
                    let weight = smooth(1.0 - away / reach(knot.radius, &tip));
                    widened(knot, how, by * pixel, [weight, step], pixel)
                };
                let near = |piece: &Piece| comes_near(piece, &tip);
                let new = reshaped(line, [tip.radius, pixel], &near, &wide);
                self.became(home, line, new);
            }
            Mend::Trace(trace) => {
                let Some(back) = home.map(&self.cell) else {
                    return;
                };
                // All of a stroke is as wide as it is at its widest where
                // the pen was pressed as hard as it can be.
                let widest = (world.whole(self.layer, home, line).iter())
                    .filter_map(|(at, line)| Some(widest(line) * at.map(home)?.scale))
                    .fold(0.0, f64::max);
                let wide = |knot: &Knot| {
                    let now = knot.radius * 2.0;
                    let Some((away, pressure)) = trace.near(back.at(knot.at)) else {
                        return now;
                    };
                    // At the edge of it, it goes over into the rest.
                    let weight = smooth((1.0 - away / trace.reach) * 3.0);
                    now + (widest * pressure - now) * weight
                };
                let near = |piece: &Piece| trace.is_near(&piece.map(|knot| knot.mapped(&back)));
                let long = trace.reach * map.scale;
                let new = reshaped(line, [long, pixel], &near, &wide);
                self.became(home, line, new);
            }
            Mend::Simplify { level, short } => {
                if self.here.insert(one(line)) {
                    let parts = world.whole(self.layer, home, line);
                    self.smooth(parts, level, short);
                }
            }
            Mend::Split | Mend::Point(_) | Mend::Redraw { .. } => {}
            Mend::Connect { .. } => {
                if !self.here.insert(one(line)) {
                    return;
                }
                let stroke = Arc::new(world.whole(self.layer, home, line));
                for start in [true, false] {
                    let Some(knot) = end_of(&stroke, start, &self.cell) else {
                        continue;
                    };
                    if apart(knot.at, self.tip.at) <= reach(knot.radius, &self.tip) {
                        self.ends.push(End {
                            stroke: Arc::clone(&stroke),
                            start,
                            at: knot.at,
                        });
                    }
                }
            }
        }
    }

    /// Smooths the stroke `parts` under the tip.
    fn smooth(&mut self, parts: Vec<Placed>, level: u32, short: bool) {
        /// How far along a line each place of it is mixed with the others,
        /// for each level, as a share of the radius.
        const WIDE: f64 = 0.06;
        let sight = Sight {
            cell: &self.cell,
            pixel: self.pixel,
        };
        let radius = self.tip.radius / self.pixel;
        let Some(open) = Open::new(&parts, sight) else {
            return;
        };
        if short && open.length() < radius * 2.0 {
            self.cut.gone.extend(parts.iter().cloned());
            return;
        }
        let wide = WIDE * radius * f64::from(level.clamp(1, 5));
        let (tip, room_for) = (self.tip, wide * 3.0 * self.pixel);
        let near = |piece: &Piece, _: [f64; 2]| {
            let half = piece.iter().map(|knot| knot.radius).fold(0.0, f64::max);
            off(&room(piece), tip.at) < reach(half, &tip) + room_for
        };
        let weight = |knot: &Knot| smooth(1.0 - apart(knot.at, tip.at) / reach(knot.radius, &tip));
        let mut change = |spots: &mut [Loose]| smoothed(spots, wide, &weight) > self.pixel * 0.02;
        let new = open.bent((radius / 25.0).clamp(1.0, 6.0), None, &near, &mut change);
        let cut = open.swapped(new);
        self.cut.gone.extend(cut.gone);
        self.cut.left.extend(cut.left);
    }

    /// Joins the two ends of different lines that are nearest to each
    /// other.
    fn connect(&mut self, world: &World) {
        let mut ends = std::mem::take(&mut self.ends);
        ends.sort_by(|a, b| a.at[0].total_cmp(&b.at[0]));
        let mut best: Option<(f64, usize, usize)> = None;
        let only = match self.mend {
            Mend::Connect { only } => only,
            _ => None,
        };
        let asked = |end: &End| only.is_none_or(|only| one(&end.stroke[0].1) == only);
        for (at, end) in ends.iter().enumerate() {
            for (on, other) in ends.iter().enumerate().skip(at + 1) {
                let least = best.map_or(f64::INFINITY, |(away, ..)| away);
                if other.at[0] - end.at[0] >= least {
                    break;
                }
                let away = apart(end.at, other.at);
                if (asked(end) || asked(other))
                    && away < least
                    && !Arc::ptr_eq(&end.stroke, &other.stroke)
                {
                    best = Some((away, at, on));
                }
            }
        }
        let (Some((_, at, on)), Some(layer)) = (best, world.layer(self.layer)) else {
            return;
        };
        // The one drawn first says what the other becomes.
        let (mut a, mut b) = (&ends[at], &ends[on]);
        if b.stroke[0].1.order < a.stroke[0].1.order {
            (a, b) = (b, a);
        }
        let last = layer.last_beside(a.stroke[0].1.order);
        let (one, two) = (self.thickened(a), self.thickened(b));
        let whole = connected((&one, a.start), (&two, b.start), last);
        if let Some(whole) = whole.filter(|whole| whole.iter().all(|(_, line)| line.is_whole())) {
            self.cut
                .gone
                .extend(a.stroke.iter().chain(&*b.stroke).cloned());
            self.cut.left.extend(whole);
        }
    }

    /// The stroke of `end` as thick there as it is under the tip: a pen's
    /// line comes to a point, and nobody would see that it goes on.
    fn thickened(&self, end: &End) -> Vec<Placed> {
        let mut parts = (*end.stroke).clone();
        let on = if end.start { 0 } else { parts.len() - 1 };
        let (home, line) = &parts[on];
        let Some(map) = self.cell.map(home) else {
            return parts;
        };
        let (at, reach) = (map.at(end.at), self.tip.radius * map.scale);
        let near = |piece: &Piece| off(&room(piece), at) < reach;
        let wide = (line.pieces().filter(near))
            .flat_map(|piece| (0..=8).map(move |t| along(&piece, f64::from(t) / 8.0)))
            .filter(|knot| apart(knot.at, at) < reach)
            .map(|knot| knot.radius * 2.0)
            .fold(0.0, f64::max);
        let fill = |knot: &Knot| {
            let now = knot.radius * 2.0;
            // All of it near the end, and less where it is that thick.
            let weight = smooth((1.0 - apart(knot.at, at) / reach) * 2.0);
            now + (wide - now).max(0.0) * weight
        };
        let pixel = self.pixel * map.scale;
        if let Some(new) = reshaped(line, [reach, pixel], &near, &fill) {
            parts[on] = (Arc::clone(home), Arc::new(new));
        }
        parts
    }

    /// `line` is `new` from now on, if that is something.
    fn became(&mut self, home: &Arc<Cell>, line: &Arc<Line>, new: Option<Line>) {
        if let Some(new) = new.filter(Line::is_whole) {
            self.cut.gone.push((Arc::clone(home), Arc::clone(line)));
            self.cut.left.push(((**home).clone(), new));
        }
    }
}

/// How far from the middle of `tip` a line follows it where half its width
/// is `radius`.
fn reach(radius: f64, tip: &Knot) -> f64 {
    tip.radius + radius * 0.5
}

/// Whether some of `piece` may be within reach of `tip`.
fn comes_near(piece: &Piece, tip: &Knot) -> bool {
    let wide = piece.iter().map(|knot| knot.radius).fold(0.0, f64::max);
    off(&room(piece), tip.at) < reach(wide, tip)
}

/// Whether some of `line` is within reach of `tip`.
fn is_near(line: &Line, tip: &Knot) -> bool {
    fn near(piece: &Piece, tip: &Knot, more: u32) -> bool {
        if !comes_near(piece, tip) {
            return false;
        }
        if more == 0 || stretched(piece) < tip.radius * 0.1 {
            return true;
        }
        halves(piece).iter().any(|half| near(half, tip, more - 1))
    }
    line.pieces().any(|piece| near(&piece, tip, HALVES * 2))
}

/// How wide a line is to be at `knot`: `by` units more or less or exactly,
/// as much of it as `weight` says, in so many steps as `step` is of one.
fn widened(knot: &Knot, how: Widen, by: f64, [weight, step]: [f64; 2], pixel: f64) -> f64 {
    /// A line nobody can see nobody can find again.
    const LEAST: f64 = 0.1;
    let now = knot.radius * 2.0;
    let part = weight * step;
    let wide = match how {
        Widen::Thicken => now + by * part,
        Widen::Narrow => now - by * part,
        Widen::ScaleUp => now * (1.0 + 0.2 * part),
        Widen::ScaleDown => now * (1.0 - 0.2 * part),
        Widen::Fix => now + (by - now) * weight,
    };
    wide.max(now.min(LEAST * pixel))
}

/// `line` as wide as `wide` says at each place of it, along the way it
/// goes; `None` when that is how it is. Only curves that `near` says may be
/// different are looked at, closely enough not to miss what is `long` units
/// long, where a pixel of the screen is `pixel`.
fn reshaped(
    line: &Line,
    [long, pixel]: [f64; 2],
    near: &dyn Fn(&Piece) -> bool,
    wide: &dyn Fn(&Knot) -> f64,
) -> Option<Line> {
    let job = Reshape {
        near,
        wide,
        long,
        pixel,
    };
    let brushed = line.brushed.as_deref();
    let mut out: Vec<Bit> = Vec::with_capacity(line.knots.len() / 2 + 8);
    let mut new = false;
    for (at, piece) in line.pieces().enumerate() {
        let pens = brushed.map(|brushed| [at, at + 1].map(|at| brushed.pens.at(at)));
        new |= job.piece((piece, pens.unwrap_or_default()), HALVES, &mut out);
    }
    new.then(|| joined(line, &out))
}

/// A curve of a line, and what the pen did at its ends.
type Bit = (Piece, [Pen; 2]);

/// `line` along the curves of `bits`, each of which begins where the one
/// before it ends.
fn joined(line: &Line, bits: &[Bit]) -> Line {
    let mut knots: Vec<Knot> = Vec::with_capacity(bits.len() * 2 + 1);
    let mut pens: Vec<Pen> = Vec::with_capacity(bits.len() + 1);
    for (piece, ends) in bits {
        if knots.is_empty() {
            knots.push(fine(piece[0]));
            pens.push(ends[0]);
        }
        knots.extend([fine(piece[1]), fine(piece[2])]);
        pens.push(ends[1]);
    }
    let brushed = (line.brushed.as_ref()).map(|brushed| Arc::new(brushed.along(&knots, &pens)));
    Line {
        knots,
        brushed,
        ..line.clone()
    }
}

/// The two halves of a curve with what the pen did at their ends.
fn halved((piece, [from, to]): &Bit) -> [Bit; 2] {
    let [first, second] = halves(piece);
    let middle = from.mix(to, 0.5);
    [(first, [*from, middle]), (second, [middle, *to])]
}

/// See [`reshaped`].
struct Reshape<'a> {
    near: &'a dyn Fn(&Piece) -> bool,
    wide: &'a dyn Fn(&Knot) -> f64,
    long: f64,
    pixel: f64,
}

impl Reshape<'_> {
    /// Puts `bit` onto `out` as wide as it is to be, in as many curves as
    /// that takes; `false` when it stays as it is.
    fn piece(&self, bit: Bit, more: u32, out: &mut Vec<Bit>) -> bool {
        /// A curve is looked at in so many places at most.
        const MOST: f64 = 64.0;
        let (piece, pens) = bit;
        if !(self.near)(&piece) {
            out.push(bit);
            return false;
        }
        let from = out.len();
        let split = |out: &mut Vec<Bit>| {
            let mut new = false;
            for half in halved(&bit) {
                new |= self.piece(half, more - 1, out);
            }
            if !new {
                out.truncate(from);
                out.push(bit);
            }
            new
        };
        let places = (stretched(&piece) / self.long * 6.0).ceil().max(4.0);
        if places > MOST && more > 0 {
            return split(out);
        }
        let half = |t: f64| {
            let knot = along(&piece, t);
            ((self.wide)(&knot) * 0.5, knot.radius)
        };
        let count = places.min(MOST) as u32;
        let all: Vec<(f64, (f64, f64))> = (0..=count)
            .map(|at| f64::from(at) / f64::from(count))
            .map(|t| (t, half(t)))
            .collect();
        // Nobody sees less.
        let least = self.pixel * 1e-3;
        if all.iter().all(|(_, (is, was))| (is - was).abs() <= least) {
            out.push(bit);
            return false;
        }
        let (first, middle, last) = (half(0.0).0, half(0.5).0, half(1.0).0);
        let control = 2.0 * middle - 0.5 * (first + last);
        let follows = control >= 0.0
            && all.iter().all(|(t, (is, _))| {
                let u = 1.0 - t;
                let here = u * u * first + 2.0 * u * t * control + t * t * last;
                (here - is).abs() <= self.pixel * 0.03 + is * 0.002
            });
        if !follows && more > 0 {
            return split(out);
        }
        let radius = [first, control.max(0.0), last];
        let piece = [0, 1, 2].map(|at| Knot {
            radius: radius[at],
            ..piece[at]
        });
        out.push((piece, pens));
        true
    }
}

fn apart(a: [f64; 2], b: [f64; 2]) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

fn smooth(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// How far `at` is from a box.
fn off([left, top, right, bottom]: &[f64; 4], at: [f64; 2]) -> f64 {
    let x = (left - at[0]).max(at[0] - right).max(0.0);
    let y = (top - at[1]).max(at[1] - bottom).max(0.0);
    x.hypot(y)
}

/// How far along the straight way from `a` to `b` the place nearest to
/// `at` is, 0 to 1.
fn nearest_on(a: [f64; 2], b: [f64; 2], at: [f64; 2]) -> f64 {
    let way = [b[0] - a[0], b[1] - a[1]];
    let long = way[0] * way[0] + way[1] * way[1];
    if long > 0.0 {
        (((at[0] - a[0]) * way[0] + (at[1] - a[1]) * way[1]) / long).clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// The line of `layer` nearest to `at` of the cell it is looked at from, no
/// farther from it than `within` units, all its parts, and where on it that
/// is. When there is none, `cut` is told what else is there.
fn line_near(
    world: &World,
    layer: EntityId,
    sight: Sight<'_>,
    at: [f64; 2],
    within: f64,
    cut: &mut Cut,
) -> Option<(Vec<Placed>, Place)> {
    let tip = Knot::new(at, within);
    let mut best: Option<(f64, Vec<Placed>, Place)> = None;
    let mut known = HashSet::new();
    let (mut filled, mut far) = (false, false);
    for (home, line) in world.near_tip(layer, sight.cell, &[tip; 2]) {
        let Some(map) = sight.cell.map(&home) else {
            continue;
        };
        if line.kind.is_filled() {
            filled |= is_near(&line, &tip.mapped(&map));
            continue;
        }
        if !is_near(&line, &tip.mapped(&map)) || !known.insert(one(&line)) {
            continue;
        }
        if sight.pixel * map.scale < 1.0 / DEEPEST {
            far = true;
            continue;
        }
        let parts = world.whole(layer, &home, &line);
        let Some(place) = nearest(&parts, sight, at) else {
            continue;
        };
        let Some(knot) = knot_at(&parts, place, sight.cell) else {
            continue;
        };
        let away = apart(knot.at, at);
        // Of two in one place, the one on top.
        if away <= within && best.as_ref().is_none_or(|(least, ..)| away <= *least) {
            best = Some((away, parts, place));
        }
    }
    if best.is_none() {
        cut.filled |= filled;
        cut.far |= far;
    }
    best.map(|(_, parts, place)| (parts, place))
}

/// What a stroke is like at `place`, in units of `cell`.
fn knot_at(parts: &[Placed], place: Place, cell: &Cell) -> Option<Knot> {
    let (home, line) = parts.get(place.part)?;
    let count = line.knots.len() / 2;
    let on = (place.along.floor().max(0.0) as usize).min(count - 1);
    let piece = [0, 1, 2].map(|knot| line.knots[on * 2 + knot]);
    Some(along(&piece, place.along - on as f64).mapped(&home.map(cell)?))
}

/// See [`Mend::Split`]. Nothing where there is no line within `within`
/// units, or where one of the two would be nothing.
fn split(world: &World, layer: EntityId, sight: Sight<'_>, at: [f64; 2], within: f64) -> Cut {
    let mut cut = Cut::default();
    let near = line_near(world, layer, sight, at, within, &mut cut);
    let (Some((parts, place)), Some(all)) = (near, world.layer(layer)) else {
        return cut;
    };
    let last = all.last_beside(parts[0].1.order);
    match take_between(&parts, [Some(place); 2], sight, last, &mut cut) {
        Some(_) => cut,
        None => Cut::default(),
    }
}

/// Where the stroke `parts` begins and ends once `cut` is done to it, in
/// units of `cell`.
fn ends(parts: &[Placed], cell: &Cell, cut: &Cut) -> Option<[[f64; 2]; 2]> {
    let end = |part: usize, first: bool| {
        let (home, line) = &parts[part];
        let (home, line) = (cut.left.iter())
            .find(|(_, new)| new.order == line.order)
            .map_or((&**home, &**line), |(home, new)| (home, new));
        let knot = line
            .knots
            .get(if first { 0 } else { line.knots.len() - 1 })?;
        Some(home.map(cell)?.at(knot.at))
    };
    Some([end(0, true)?, end(parts.len() - 1, false)?])
}

/// Pinch vector line: a line held at one place of it.
#[derive(Debug)]
pub struct Pinch {
    parts: Vec<Placed>,
    cell: Cell,
    pixel: f64,
    /// How far along it that is and how long it is, in pixels.
    along: f64,
    whole: f64,
}

/// Which ends of a line stay where they are while it is pinched.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hold {
    Both,
    Neither,
    /// The one farther away.
    Far,
}

impl Pinch {
    /// Takes hold of the line nearest to `at` of `cell`, if there is one
    /// within `within` units, of which a pixel of the screen has `pixel`.
    /// Otherwise `cut` is told what else is there.
    pub fn new(
        world: &World,
        layer: EntityId,
        cell: &Cell,
        at: [f64; 2],
        [within, pixel]: [f64; 2],
        cut: &mut Cut,
    ) -> Option<Self> {
        let sight = Sight { cell, pixel };
        let (parts, place) = line_near(world, layer, sight, at, within, cut)?;
        let open = Open::new(&parts, sight)?;
        let (along, whole) = (open.arc_of(place), open.length());
        drop(open);
        Some(Self {
            parts,
            cell: cell.clone(),
            pixel,
            along,
            whole,
        })
    }

    /// What no other line has.
    #[must_use]
    pub fn one(&self) -> One {
        one(&self.parts[0].1)
    }

    /// Where the line begins and ends once `cut`, which [`Self::pulled`]
    /// told, is done, in units of the cell it is held in.
    #[must_use]
    pub fn ends(&self, cut: &Cut) -> Option<[[f64; 2]; 2]> {
        ends(&self.parts, &self.cell, cut)
    }

    /// The line with the place that is held `by` units elsewhere, and what
    /// lies within `range` pixels of it after it, in a sharper bend the
    /// higher `level`, 1 to 5. With `point` it has a control point there.
    #[must_use]
    pub fn pulled(&self, by: [f64; 2], range: f64, level: u32, hold: Hold, point: bool) -> Cut {
        let sight = Sight {
            cell: &self.cell,
            pixel: self.pixel,
        };
        let Some(open) = Open::new(&self.parts, sight) else {
            return Cut::default();
        };
        let (at, whole) = (self.along, self.whole);
        let far = |arc: f64| if at < whole * 0.5 { whole - arc } else { arc };
        let weight = |arc: f64| {
            let bend = smooth(1.0 - (arc - at).abs() / range.max(1e-3));
            let held = match hold {
                Hold::Both => arc.min(whole - arc) / at.min(whole - at).max(1.0),
                Hold::Far => far(arc) / far(at).max(1.0),
                Hold::Neither => 1.0,
            };
            bend.powi(level.clamp(1, 5) as i32) * held.clamp(0.0, 1.0)
        };
        // Where it is drawn out there are more places.
        let long = by[0].hypot(by[1]) / self.pixel;
        let step = (1.0 + 2.0 * f64::from(level.clamp(1, 5)) * long / range.max(1.0)).recip();
        let near = |_: &Piece, arcs: [f64; 2]| arcs[1] > at - range && arcs[0] < at + range;
        let new = open.bent(step.max(0.05), point.then_some(at), &near, &mut |spots| {
            for spot in spots {
                let weight = weight(spot.arc);
                spot.go(by, weight);
            }
            long > 0.0
        });
        open.swapped(new)
    }
}

#[cfg(test)]
mod tests;
