//! Strokes whose way changes: pulled, smoothed, drawn anew or joined to
//! each other.
//!
//! A stroke is laid open as many places close to each other where it may
//! go another way, whichever of its parts they are on, and the curves
//! through them are found as for a stroke that was just drawn. Everywhere
//! else it keeps its curves.

use std::sync::Arc;

use super::{Bit, halved, joined};
use crate::endless::brush::{Brush, Brushed, Pen, Spot, ended};
use crate::endless::cell::{Cell, Map};
use crate::endless::cut::{Cut, Place, Sight, fine, stretched};
use crate::endless::fit::fitted_between;
use crate::endless::line::{Knot, Line, Piece, along};
use crate::endless::pick::Placed;
use crate::endless::restyle::Restyle;
use crate::endless::store;

/// A curve that is longer than that on the screen is halved before it is
/// laid open, so that only what is near is.
const LONG: f64 = 256.0;

/// A place of a stroke that is laid open.
#[derive(Clone, Copy, Debug)]
pub(super) struct Loose {
    /// In units of the cell it is looked at from.
    pub knot: Knot,
    /// How far along the stroke, in pixels of the screen.
    pub arc: f64,
    /// Which part it is on, what the pen did there, and what it did where
    /// another part begins in the same place.
    part: usize,
    pen: Pen,
    next: Option<Pen>,
}

impl Loose {
    /// A place `arc` pixels along a way that is no stroke yet.
    pub fn new(at: [f64; 2], arc: f64) -> Self {
        Self {
            knot: Knot::new(at, 0.0),
            arc,
            part: 0,
            pen: Pen::default(),
            next: None,
        }
    }

    /// Goes `share` of `by` units on.
    pub fn go(&mut self, by: [f64; 2], share: f64) {
        let [x, y] = self.knot.at;
        self.knot.at = [x + by[0] * share, y + by[1] * share];
    }
}

/// A curve of a stroke on its way to other ones.
struct Laid {
    bit: Bit,
    /// Where it begins and ends along the stroke, in pixels.
    arcs: [f64; 2],
    loose: bool,
}

/// A stroke and how it is looked at.
pub(super) struct Open<'a> {
    parts: &'a [Placed],
    sight: Sight<'a>,
    /// From each of its parts to the cell it is looked at from and back.
    maps: Vec<[Map; 2]>,
}

impl<'a> Open<'a> {
    /// `None` when some of it is too far away to be looked at together.
    pub fn new(parts: &'a [Placed], sight: Sight<'a>) -> Option<Self> {
        let maps = (parts.iter())
            .map(|(home, _)| Some([home.map(sight.cell)?, sight.cell.map(home)?]))
            .collect::<Option<_>>()?;
        Some(Self { parts, sight, maps })
    }

    fn long(&self, part: usize, piece: &Piece) -> f64 {
        stretched(piece) * self.maps[part][0].scale / self.sight.pixel
    }

    /// How long it is, in pixels of the screen.
    pub fn length(&self) -> f64 {
        (self.parts.iter().enumerate())
            .flat_map(|(part, (_, line))| line.pieces().map(move |piece| (part, piece)))
            .map(|(part, piece)| self.long(part, &piece))
            .sum()
    }

    /// How far along it `place` is, in pixels of the screen.
    pub fn arc_of(&self, place: Place) -> f64 {
        let mut out = 0.0;
        for (part, (_, line)) in self.parts.iter().enumerate().take(place.part + 1) {
            for (at, piece) in line.pieces().enumerate() {
                let on = if part < place.part {
                    1.0
                } else {
                    (place.along - at as f64).clamp(0.0, 1.0)
                };
                out += self.long(part, &piece) * on;
            }
        }
        out
    }

    /// What it is like at each of `arcs`, pixels along it: how wide and
    /// strong, in units of the cell it is looked at from, and what the pen
    /// did there.
    pub fn values(&self, arcs: impl Iterator<Item = f64>) -> Vec<(Knot, Pen)> {
        let mut all: Vec<(f64, usize, usize, Piece)> = Vec::new();
        let mut arc = 0.0;
        for (part, (_, line)) in self.parts.iter().enumerate() {
            for (at, piece) in line.pieces().enumerate() {
                all.push((arc, part, at, piece));
                arc += self.long(part, &piece);
            }
        }
        arcs.map(|place| {
            let on = all.partition_point(|(from, ..)| *from <= place).max(1) - 1;
            let (from, part, at, piece) = &all[on];
            let long = self.long(*part, piece).max(1e-12);
            let t = ((place - from) / long).clamp(0.0, 1.0);
            let pen = self.parts[*part].1.brushed.as_ref().map(|brushed| {
                let [a, b] = [*at, *at + 1].map(|at| brushed.pens.at(at));
                a.mix(&b, t as f32)
            });
            (
                along(piece, t).mapped(&self.maps[*part][0]),
                pen.unwrap_or_default(),
            )
        })
        .collect()
    }

    /// Lays it open wherever `near` says so (of a curve, in units of the
    /// cell it is looked at from, and where that begins and ends along the
    /// stroke), at places `step` pixels apart, has `change` move them, and
    /// hands back the parts that are different. `change` says whether it
    /// moved any. Where it is `keep` pixels along there is a control point
    /// then.
    pub fn bent(
        &self,
        step: f64,
        keep: Option<f64>,
        near: &dyn Fn(&Piece, [f64; 2]) -> bool,
        change: &mut dyn FnMut(&mut [Loose]) -> bool,
    ) -> Vec<(usize, Line)> {
        let mut laid: Vec<Vec<Laid>> = Vec::with_capacity(self.parts.len());
        let mut arc = 0.0;
        for (part, (_, line)) in self.parts.iter().enumerate() {
            let mut out = Vec::with_capacity(line.knots.len() / 2 + 8);
            let brushed = line.brushed.as_deref();
            for (at, piece) in line.pieces().enumerate() {
                let pens = brushed.map(|brushed| [at, at + 1].map(|at| brushed.pens.at(at)));
                let to = arc + self.long(part, &piece);
                let bit = (piece, pens.unwrap_or_default());
                self.lay(part, bit, [arc, to], near, 24, &mut out);
                arc = to;
            }
            laid.push(out);
        }
        let order: Vec<(usize, usize)> = (laid.iter().enumerate())
            .flat_map(|(part, laid)| (0..laid.len()).map(move |at| (part, at)))
            .collect();
        // What comes in the place of the curves from one to another of a
        // part.
        let mut new: Vec<Vec<(usize, usize, Vec<Bit>)>> =
            self.parts.iter().map(|_| Vec::new()).collect();
        let mut from = 0;
        while from < order.len() {
            let loose = |at: &(usize, usize)| laid[at.0][at.1].loose;
            if !loose(&order[from]) {
                from += 1;
                continue;
            }
            let count = order[from..].iter().take_while(|at| loose(at)).count();
            let run = &order[from..from + count];
            let way = |(part, at): (usize, usize), end: bool| leads(&laid[part][at].bit.0, end);
            // Whether the stroke goes on past either end of them.
            let more = [from > 0, from + count < order.len()];
            from += count;
            let (mut spots, starts) = self.spots(&laid, run, step);
            let before: Vec<[f64; 2]> = spots.iter().map(|spot| spot.knot.at).collect();
            if !change(&mut spots) {
                continue;
            }
            // Only the curves with places that moved are others.
            let moved = |at: &usize| {
                let (was, is) = (before[*at], spots[*at].knot.at);
                (was[0] - is[0]).hypot(was[1] - is[1]) > self.sight.pixel * 1e-3
            };
            let Some(first) = (0..spots.len()).find(moved) else {
                continue;
            };
            let last = (0..spots.len()).rev().find(moved).unwrap_or(first);
            let first = starts
                .partition_point(|start| *start < first)
                .saturating_sub(1);
            let last = (starts.partition_point(|start| *start <= last)).min(count) - 1;
            // Where they go over into the rest they lead the way they did.
            let outer = [
                (more[0] || first > 0).then(|| way(run[first], false)),
                (more[1] || last + 1 < count).then(|| way(run[last], true)),
            ]
            .map(Option::flatten);
            let to = starts.get(last + 1).copied().unwrap_or(spots.len() - 1);
            self.close(
                &run[first..=last],
                &spots[starts[first]..=to],
                (outer, keep),
                &mut new,
            );
        }
        (new.into_iter().enumerate())
            .filter(|(_, new)| !new.is_empty())
            .map(|(part, new)| {
                let mut bits: Vec<Bit> = Vec::with_capacity(laid[part].len());
                let mut from = 0;
                for (first, last, curves) in new {
                    bits.extend(laid[part][from..first].iter().map(|laid| laid.bit));
                    bits.extend(curves);
                    from = last + 1;
                }
                bits.extend(laid[part][from..].iter().map(|laid| laid.bit));
                (part, joined(&self.parts[part].1, &bits))
            })
            .collect()
    }

    fn lay(
        &self,
        part: usize,
        bit: Bit,
        arcs: [f64; 2],
        near: &dyn Fn(&Piece, [f64; 2]) -> bool,
        more: u32,
        out: &mut Vec<Laid>,
    ) {
        let map = &self.maps[part][0];
        let loose = near(&bit.0.map(|knot| knot.mapped(map)), arcs);
        if loose && more > 0 && arcs[1] - arcs[0] > LONG {
            let from = out.len();
            let middle = (arcs[0] + arcs[1]) * 0.5;
            let [first, second] = halved(&bit);
            self.lay(part, first, [arcs[0], middle], near, more - 1, out);
            self.lay(part, second, [middle, arcs[1]], near, more - 1, out);
            if out[from..].iter().any(|laid| laid.loose) {
                return;
            }
            out.truncate(from);
            out.push(Laid {
                bit,
                arcs,
                loose: false,
            });
            return;
        }
        out.push(Laid { bit, arcs, loose });
    }

    /// The places along the curves of `run`, `step` pixels apart, and the
    /// one each of those begins at.
    fn spots(
        &self,
        laid: &[Vec<Laid>],
        run: &[(usize, usize)],
        step: f64,
    ) -> (Vec<Loose>, Vec<usize>) {
        let mut out: Vec<Loose> = Vec::new();
        let mut starts = Vec::with_capacity(run.len());
        for (part, at) in run {
            starts.push(out.len().saturating_sub(1));
            let Laid {
                bit: (piece, [from, to]),
                arcs,
                ..
            } = &laid[*part][*at];
            let map = &self.maps[*part][0];
            let spot = |t: f64| Loose {
                knot: along(piece, t).mapped(map),
                arc: arcs[0] + (arcs[1] - arcs[0]) * t,
                part: *part,
                pen: from.mix(to, t as f32),
                next: None,
            };
            match out.last_mut() {
                None => out.push(spot(0.0)),
                // Another part begins where this one ended.
                Some(last) if last.part != *part => last.next = Some(*from),
                Some(_) => {}
            }
            let count = ((arcs[1] - arcs[0]) / step).ceil().clamp(1.0, 8192.0) as u32;
            out.extend((1..=count).map(|at| spot(f64::from(at) / f64::from(count))));
        }
        (out, starts)
    }

    /// Finds the curves through `spots`, which are those of `run`, for each
    /// part they are on. `outer` are the ways the stroke comes from and
    /// goes on.
    fn close(
        &self,
        run: &[(usize, usize)],
        spots: &[Loose],
        (outer, keep): ([Option<[f64; 2]>; 2], Option<f64>),
        new: &mut [Vec<(usize, usize, Vec<Bit>)>],
    ) {
        let mut from = 0;
        for part in run.chunk_by(|a, b| a.0 == b.0) {
            let (on, first, last) = (part[0].0, part[0].1, part[part.len() - 1].1);
            let to = (spots.iter().rposition(|spot| spot.part == on)).unwrap_or(spots.len() - 1);
            // Across a place where two parts or curves meet, unless there
            // is a corner.
            let inner = |at: usize| {
                let [a, b, c] = [at.checked_sub(1)?, at, at + 1].map(|at| spots.get(at));
                let [a, b, c] = [a?, b?, c?].map(|spot| spot.knot.at);
                let (u, v) = (unit(a, b)?, unit(b, c)?);
                let smooth = (u[0] - v[0]).hypot(u[1] - v[1]) < 0.3;
                smooth.then(|| unit(a, c)).flatten()
            };
            let ways = [
                if from == 0 { outer[0] } else { inner(from) },
                if to + 1 == spots.len() {
                    outer[1]
                } else {
                    inner(to)
                },
            ];
            let back = &self.maps[on][1];
            // A pixel, or a unit where that is less.
            let size = (self.sight.pixel * back.scale).min(1.0);
            let place = |spot: &Loose, pen: Pen| -> Spot {
                let knot = spot.knot.mapped(back);
                let knot = Knot {
                    at: knot.at.map(|v| v / size),
                    radius: knot.radius / size,
                    ..knot
                };
                (knot, pen)
            };
            let mut way: Vec<Spot> = Vec::with_capacity(to - from + 1);
            for (at, spot) in spots[from..=to].iter().enumerate() {
                let pen = match spot.next {
                    Some(next) if at == 0 && spot.part != on => next,
                    _ => spot.pen,
                };
                way.push(place(spot, pen));
            }
            // The place that is to be a control point.
            let kept = keep.and_then(|keep| {
                let off = |at: &usize| (spots[*at].arc - keep).abs();
                let nearest = (from + 1..to).min_by(|a, b| off(a).total_cmp(&off(b)))?;
                let here = spots[from].arc < keep && keep < spots[to].arc;
                here.then_some(nearest)
            });
            let (knots, pens) = if let Some(at) = kept {
                let middle = inner(at);
                let (mut knots, mut pens) = fitted_between(&way[..=at - from], [ways[0], middle]);
                let (more, next) = fitted_between(&way[at - from..], [middle, ways[1]]);
                knots.extend(&more[1..]);
                pens.extend(&next[1..]);
                (knots, pens)
            } else {
                fitted_between(&way, ways)
            };
            let knots: Vec<Knot> = (knots.into_iter())
                .map(|knot| Knot {
                    at: knot.at.map(|v| v * size),
                    radius: knot.radius * size,
                    ..knot
                })
                .map(fine)
                .collect();
            let bits = (knots.windows(3).step_by(2).enumerate())
                .map(|(at, knots)| {
                    let pen = |at: usize| pens.get(at).copied().unwrap_or_default();
                    ([knots[0], knots[1], knots[2]], [pen(at), pen(at + 1)])
                })
                .collect();
            new[on].push((first, last, bits));
            from = to;
        }
    }

    /// What is different with `new` in place of its parts; nothing when
    /// that is no line to keep.
    pub fn swapped(&self, new: Vec<(usize, Line)>) -> Cut {
        let mut cut = Cut::default();
        if !new.iter().all(|(_, line)| line.is_whole()) {
            return cut;
        }
        for (part, line) in new {
            cut.left.push(store::settled(&self.parts[part].0, line));
            cut.gone.push(self.parts[part].clone());
        }
        cut
    }
}

pub(super) fn unit(a: [f64; 2], b: [f64; 2]) -> Option<[f64; 2]> {
    let way = [b[0] - a[0], b[1] - a[1]];
    let long = way[0].hypot(way[1]);
    (long > 0.0).then(|| way.map(|v| v / long))
}

/// The way a curve goes at its end, or at its start.
pub(super) fn leads(piece: &Piece, end: bool) -> Option<[f64; 2]> {
    let [p, q, r] = piece.map(|knot| knot.at);
    if end {
        unit(q, r).or_else(|| unit(p, r))
    } else {
        unit(p, q).or_else(|| unit(p, r))
    }
}

/// Smooths the places of `spots` by what lies within `wide` pixels of each
/// on both sides, as much as `weight` says. Nothing goes across an end of
/// them.
pub(super) fn smoothed(spots: &mut [Loose], wide: f64, weight: &dyn Fn(&Knot) -> f64) -> f64 {
    let before: Vec<([f64; 2], f64)> = spots.iter().map(|spot| (spot.knot.at, spot.arc)).collect();
    let (first, last) = (before[0].1, before[before.len() - 1].1);
    let mut most: f64 = 0.0;
    for (at, spot) in spots.iter_mut().enumerate() {
        let weight = weight(&spot.knot);
        if weight <= 0.0 {
            continue;
        }
        let arc = spot.arc;
        // As far to both sides, so that what is straight stays so.
        let reach = (wide * 3.0).min(arc - first).min(last - arc);
        if reach <= 0.0 {
            continue;
        }
        let (mut sum, mut whole) = ([0.0; 2], 0.0);
        let mut add = |from: usize, to: usize| {
            // Each stands for the way up to those beside it.
            let (a, b) = (before[from], before[to]);
            let long = b.1 - a.1;
            if long <= 0.0 {
                return;
            }
            let bell = |arc: f64| {
                let t = (arc - spot.arc) / wide;
                if (arc - spot.arc).abs() <= reach + 1e-9 {
                    (-0.5 * t * t).exp()
                } else {
                    0.0
                }
            };
            for (place, arc) in [a, b] {
                let share = bell(arc) * long * 0.5;
                whole += share;
                for axis in 0..2 {
                    sum[axis] += place[axis] * share;
                }
            }
        };
        let mut on = at;
        while on > 0 && before[on].1 > arc - reach {
            add(on - 1, on);
            on -= 1;
        }
        let mut on = at;
        while on + 1 < before.len() && before[on].1 < arc + reach {
            add(on, on + 1);
            on += 1;
        }
        if whole <= 0.0 {
            continue;
        }
        let was = spot.knot.at;
        let to = [0, 1].map(|axis| was[axis] + (sum[axis] / whole - was[axis]) * weight);
        most = most.max((to[0] - was[0]).hypot(to[1] - was[1]));
        spot.knot.at = to;
    }
    most
}

/// How a stroke begins or ends, in units of the cell it is looked at from.
pub(super) fn end_of(parts: &[Placed], start: bool, cell: &Cell) -> Option<Knot> {
    let (home, line) = if start { parts.first() } else { parts.last() }?;
    let knot = if start {
        line.knots.first()
    } else {
        line.knots.last()
    }?;
    Some(knot.mapped(&home.map(cell)?))
}

type Parts = Vec<(Cell, Line)>;

fn owned(parts: &[Placed]) -> Parts {
    (parts.iter())
        .map(|(home, line)| ((**home).clone(), (**line).clone()))
        .collect()
}

/// A stroke drawn the other way round. Its dabs are laid from there.
fn flipped(mut parts: Parts) -> Parts {
    parts.reverse();
    for (_, line) in &mut parts {
        line.knots.reverse();
        let count = line.knots.len() / 2 + 1;
        if let Some(brushed) = &mut line.brushed {
            let pens: Vec<Pen> = (0..count).map(|at| brushed.pens.at(at)).collect();
            let whole = pens[0].time + pens[count - 1].time;
            let pens: Vec<Pen> = (pens.iter().rev())
                .map(|pen| Pen {
                    time: whole - pen.time,
                    ..*pen
                })
                .collect();
            *brushed = Arc::new(Brushed {
                before: Default::default(),
                goes_on: false,
                ..brushed.along(&line.knots, &pens)
            });
        }
    }
    parts
}

/// `parts` with the brush, the color and the opacity of `model`.
fn dressed(parts: &[Placed], model: &Line) -> Parts {
    let mut out = match &model.brushed {
        None => owned(parts),
        Some(brushed) => {
            let same = |line: &Line| {
                (line.brushed.as_ref()).is_some_and(|other| other.brush == brushed.brush)
            };
            if parts.iter().all(|(_, line)| same(line)) {
                owned(parts)
            } else {
                Restyle {
                    brush: brush_of(&brushed.brush),
                    ..Restyle::default()
                }
                .of(parts)
            }
        }
    };
    for (_, line) in &mut out {
        line.color = model.color;
        line.opacity = model.opacity;
        line.hardness = model.hardness;
        match (&model.brushed, &mut line.brushed) {
            (None, brushed) => *brushed = None,
            (Some(model), Some(brushed)) if brushed.sub != model.sub => {
                *brushed = Arc::new(Brushed {
                    sub: model.sub,
                    ..(**brushed).clone()
                });
            }
            _ => {}
        }
    }
    out
}

fn brush_of(brush: &Brush) -> Option<Arc<crate::vector::LineBrush>> {
    brush.brush().cloned()
}

/// One stroke from the end of `a` (or from its start) to that of `b`, with
/// the brush of `a` and a straight way between the two. Its parts have the
/// numbers after `last`, or it has that of `a` when it is all in one.
/// `None` when they are too far from each other for that.
pub(super) fn connected(
    (a, a_start): (&[Placed], bool),
    (b, b_start): (&[Placed], bool),
    last: i64,
) -> Option<Parts> {
    /// So many levels from each other, two parts can be one line.
    const NEAR: i64 = 6;
    /// Numbers larger than that do not belong into a cell.
    const FAR: f64 = 1e5;
    let model = &a.first()?.1;
    let brushed = |parts: &[Placed]| parts.iter().any(|(_, line)| line.brushed.is_some());
    let (first, second) = (owned(a), dressed(b, model));
    // From the end of one to the start of the other; the one that is
    // turned round is laid anew, so rather one without a brush.
    let (mut head, mut tail) = match (a_start, b_start) {
        (false, true) => (first, second),
        (true, false) => (second, first),
        (false, false) if brushed(a) || !brushed(b) => (first, flipped(second)),
        (false, false) => (second, flipped(first)),
        (true, true) => (flipped(second), first),
    };
    let (home, line) = head.last_mut()?;
    let (next, to) = tail.first()?;
    let map = next.map(home)?;
    let (end, start) = (*line.knots.last()?, to.knots.first()?.mapped(&map));
    let far = |knot: &Knot| knot.at.iter().any(|v| v.abs() > FAR);
    if far(&start) {
        return None;
    }
    let gap = (start.at[0] - end.at[0]).hypot(start.at[1] - end.at[1]);
    if gap > 1e-3 {
        line.knots.extend([fine(end.mix(&start, 0.5)), fine(start)]);
        if let Some(brushed) = &mut line.brushed {
            let count = line.knots.len() / 2;
            let mut pens: Vec<Pen> = (0..count).map(|at| brushed.pens.at(at)).collect();
            let last = pens[count - 1];
            let next = to.brushed.as_ref().map_or(last, |to| to.pens.at(0));
            pens.push(Pen {
                // As fast as a hand that takes its time.
                time: last.time + (gap / brushed.unit / 600.0) as f32,
                ..next
            });
            *brushed = Arc::new(brushed.along(&line.knots, &pens));
        }
    }
    let plain = head
        .iter()
        .chain(&tail)
        .all(|(_, line)| line.brushed.is_none());
    if let ([(home, line)], [(next, other)]) = (&head[..], &tail[..])
        && plain
        && (home.level - next.level).abs() <= NEAR
        && !other.knots.iter().any(|knot| far(&knot.mapped(&map)))
    {
        let mut knots = line.knots.clone();
        knots.extend(other.knots[1..].iter().map(|knot| fine(knot.mapped(&map))));
        let whole = Line {
            knots,
            order: a[0].1.order,
            part: 0,
            ..line.clone()
        };
        return Some(vec![store::settled(home, whole)]);
    }
    let turn = head.len();
    head.append(&mut tail);
    let count = head.len();
    for at in 0..count {
        // Where a part begins depends on how far the one before it came.
        let before = (at >= turn).then(|| ended(&head[at - 1].1)).flatten();
        let line = &mut head[at].1;
        line.order = last + 1 + at as i64;
        line.part = at as u32 + 1;
        if let Some(brushed) = &mut line.brushed {
            *brushed = Arc::new(Brushed {
                before: before.unwrap_or(brushed.before),
                goes_on: at + 1 < count,
                ..(**brushed).clone()
            });
        }
    }
    Some(
        head.into_iter()
            .map(|(home, line)| store::settled(&home, line))
            .collect(),
    )
}
