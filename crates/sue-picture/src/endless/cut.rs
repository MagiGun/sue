//! Cutting lines: what is left of one when the eraser takes away what lies
//! between two crossings of it.
//!
//! A line is cut exactly where it is crossed and the rest of it stays as it
//! was, curve by curve. What a brush did along the piece that goes is
//! counted, so its dabs and its grain stay in their places on the piece
//! after it.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use sue_core::{Arena, EntityId};

use super::brush::{Brushed, Pen, Pens, ended};
use super::cell::Cell;
use super::index::World;
use super::line::{Knot, Line, Piece, along, halves};
use super::pick::{Placed, replace_in};
use super::reach::Extent;
use super::store;
use crate::doc::Edit;

/// How many times a curve is halved at most: from as large as they come
/// down to a pixel far further in.
const HALVES: u32 = 18;

/// A place on a stroke: on which of its parts, and how many curves from
/// that one's start.
#[derive(Clone, Copy, Debug)]
struct Place {
    part: usize,
    along: f64,
}

/// What the eraser does to some lines.
#[derive(Debug, Default)]
pub struct Cut {
    /// The ones that do not stay as they are.
    pub gone: Vec<Placed>,
    /// What is left of them.
    pub left: Vec<(Cell, Line)>,
    /// It touched a filled shape, which has no line to cut.
    pub filled: bool,
}

/// How things are looked at: in units of `cell`, of which a pixel of the
/// screen has `pixel`.
#[derive(Clone, Copy)]
struct Sight<'a> {
    cell: &'a Cell,
    pixel: f64,
}

impl World {
    /// What a round eraser of `radius` at `at` does to the lines of
    /// `layer` it touches: of each, what lies between the crossings with
    /// other lines on either side goes. All in units of `cell`, of which a
    /// pixel of the screen has `pixel`; what is smaller than one is not
    /// seen and crosses nothing. Filled shapes stay.
    #[must_use]
    pub fn cut_at(
        &self,
        layer: EntityId,
        cell: &Cell,
        at: [f64; 2],
        radius: f64,
        pixel: f64,
    ) -> Cut {
        let sight = Sight { cell, pixel };
        let mut cut = Cut::default();
        let mut done = HashSet::new();
        for (home, line) in self.touched(layer, cell, [at, at], radius) {
            if line.kind.is_filled() {
                cut.filled = true;
                continue;
            }
            let parts = match line.stroke() {
                Some(stroke) if !done.insert(stroke) => continue,
                Some(stroke) => self.parts(layer, stroke),
                None => vec![(home, line)],
            };
            let Some(hit) = nearest(&parts, sight, at) else {
                continue;
            };
            let crossed = |part: usize| self.crossings(layer, &parts, part, sight);
            let here = crossed(hit.part);
            let on = |part: usize| move |along: f64| Place { part, along };
            // The last crossing before it and the first one after it, on
            // another part of the stroke if need be.
            let before = last(here.iter().copied().filter(|v| *v < hit.along))
                .map(on(hit.part))
                .or_else(|| {
                    let mut before = (0..hit.part).rev();
                    before.find_map(|part| last(crossed(part).into_iter()).map(on(part)))
                });
            let after = first(here.iter().copied().filter(|v| *v > hit.along))
                .map(on(hit.part))
                .or_else(|| {
                    let mut after = hit.part + 1..parts.len();
                    after.find_map(|part| first(crossed(part).into_iter()).map(on(part)))
                });
            self.take_between(layer, &parts, [before, after], sight, &mut cut);
        }
        cut
    }

    /// The parts of `stroke`, in their order.
    fn parts(&self, layer: EntityId, stroke: i64) -> Vec<Placed> {
        let mut parts = self
            .layer(layer)
            .and_then(|layer| layer.strokes.get(&stroke))
            .cloned()
            .unwrap_or_default();
        parts.sort_by_key(|(_, line)| line.order);
        parts
    }

    /// Where other lines of `layer` cross the part `part` of the stroke
    /// `parts`, in curves from its start.
    fn crossings(
        &self,
        layer: EntityId,
        parts: &[Placed],
        part: usize,
        sight: Sight<'_>,
    ) -> Vec<f64> {
        let mut out = Vec::new();
        let (home, line) = &parts[part];
        let (Some(layer), Some(seen)) = (self.layer(layer), sight.cell.map(home)) else {
            return out;
        };
        // A pixel of the screen in units of this part.
        let pixel = sight.pixel * seen.scale;
        let pieces: Vec<(Piece, [f64; 4])> =
            line.pieces().map(|piece| (piece, room(&piece))).collect();
        let whole = room(&line.knots);
        for held in layer.cells.values() {
            let Some(rect) = held.rect else {
                continue;
            };
            let around = Extent {
                cell: (*held.home).clone(),
                rect,
            }
            .within(home);
            if !meet(&whole, &around) {
                continue;
            }
            let Some(map) = held.home.map(home) else {
                continue;
            };
            for other in &held.lines {
                if other.kind.erases() || parts.iter().any(|(_, part)| Arc::ptr_eq(part, other)) {
                    continue;
                }
                let knots: Vec<Knot> = other.knots.iter().map(|knot| knot.mapped(&map)).collect();
                let around = room(&knots);
                if (around[2] - around[0]).max(around[3] - around[1]) < pixel {
                    continue;
                }
                let ways = (knots.windows(3).step_by(2))
                    .map(|knots| [knots[0], knots[1], knots[2]])
                    .chain(ends(&knots, pixel * 0.5));
                for way in ways {
                    let around = room(&way);
                    if !meet(&whole, &around) {
                        continue;
                    }
                    for (at, (piece, room)) in pieces.iter().enumerate() {
                        if meet(room, &around) {
                            let on = [at as f64, at as f64 + 1.0];
                            cross(piece, on, &way, pixel * 0.05, HALVES * 2, &mut out);
                        }
                    }
                }
            }
        }
        out
    }

    /// Takes what lies between `before` and `after` out of the stroke
    /// `parts`; where there is none, up to its end.
    fn take_between(
        &self,
        layer: EntityId,
        parts: &[Placed],
        [before, after]: [Option<Place>; 2],
        sight: Sight<'_>,
        cut: &mut Cut,
    ) {
        // Less than half a pixel is not worth a line.
        let long = |home: &Cell, line: &Line| {
            let pixel = sight.cell.map(home).map_or(0.0, |map| map.scale) * sight.pixel;
            length(line) > pixel * 0.5
        };
        let mut left: Vec<(usize, Line)> = Vec::new();
        if let Some(place) = before {
            let (home, line) = &parts[place.part];
            left.extend((0..place.part).map(|at| (at, (*parts[at].1).clone())));
            left.extend(
                stretch(line, 0.0, place.along)
                    .filter(|line| long(home, line))
                    .map(|line| (place.part, line)),
            );
            if let Some((_, line)) = left.last_mut()
                && let Some(brushed) = &mut line.brushed
                && brushed.goes_on
            {
                *brushed = Arc::new(Brushed {
                    goes_on: false,
                    ..(**brushed).clone()
                });
            }
        }
        let mut right: Vec<(usize, Line)> = Vec::new();
        if let Some(place) = after {
            let (home, line) = &parts[place.part];
            let end = (line.knots.len() / 2) as f64;
            right.extend(
                stretch(line, place.along, end)
                    .filter(|line| long(home, line))
                    .map(|line| (place.part, line)),
            );
            right.extend((place.part + 1..parts.len()).map(|at| (at, (*parts[at].1).clone())));
        }
        if !left.is_empty() && !right.is_empty() {
            // What was one line is two now. The second one lies where the
            // first does, between the same lines.
            let mut order = self.last_beside(layer, parts[0].1.order, &cut.left);
            let count = right.len();
            for (at, (_, line)) in right.iter_mut().enumerate() {
                order += 1;
                line.order = order;
                line.part = if count > 1 { at as u32 + 1 } else { 0 };
            }
        }
        let mut stays = HashSet::new();
        for (part, line) in left.into_iter().chain(right) {
            let (home, was) = &parts[part];
            if line == **was {
                stays.insert(part);
            } else {
                cut.left.push(store::settled(home, line));
            }
        }
        let gone = (0..parts.len()).filter(|part| !stays.contains(part));
        cut.gone.extend(gone.map(|part| parts[part].clone()));
    }

    /// The highest number that what was cut from the line numbered `order`
    /// has, in `layer` or in `more`.
    fn last_beside(&self, layer: EntityId, order: i64, more: &[(Cell, Line)]) -> i64 {
        let end = Line::after(order);
        self.layer(layer)
            .into_iter()
            .flat_map(|layer| layer.cells.values())
            .flat_map(|held| held.lines.iter().map(|line| line.order))
            .chain(more.iter().map(|(_, line)| line.order))
            .filter(|other| (order..end).contains(other))
            .fold(order, i64::max)
    }

    /// Takes the lines `gone` out of `layer` and lays `lines` down in it,
    /// with a look at nothing but the cells they are in. Hands back the
    /// entities that are different after it.
    #[must_use]
    pub fn exchange(
        &self,
        arena: &Arena,
        edit: Edit,
        layer: EntityId,
        gone: &[Placed],
        lines: &[(Cell, Line)],
    ) -> (Edit, Vec<EntityId>) {
        let homes: HashMap<Cell, Vec<EntityId>> = gone
            .iter()
            .map(|(home, _)| &**home)
            .chain(lines.iter().map(|(home, _)| home))
            .filter_map(|home| Some((home.clone(), vec![self.entity(layer, home)?])))
            .collect();
        let numbers = gone.iter().map(|(_, line)| line.order).collect();
        replace_in(arena, edit, layer, homes, &numbers, lines)
    }
}

fn first(places: impl Iterator<Item = f64>) -> Option<f64> {
    places.reduce(f64::min)
}

fn last(places: impl Iterator<Item = f64>) -> Option<f64> {
    places.reduce(f64::max)
}

/// The box around the way through `knots`, whatever its width.
fn room(knots: &[Knot]) -> [f64; 4] {
    let mut out = [
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    ];
    for knot in knots {
        for axis in 0..2 {
            out[axis] = out[axis].min(knot.at[axis]);
            out[axis + 2] = out[axis + 2].max(knot.at[axis]);
        }
    }
    out
}

fn meet(a: &[f64; 4], b: &[f64; 4]) -> bool {
    a[0] <= b[2] && a[2] >= b[0] && a[1] <= b[3] && a[3] >= b[1]
}

/// How far a curve is from the straight way between its ends.
fn sag([p, q, r]: &Piece) -> f64 {
    let part = |axis: usize| p.at[axis] - 2.0 * q.at[axis] + r.at[axis];
    part(0).hypot(part(1)) * 0.25
}

fn apart(a: [f64; 2], b: [f64; 2]) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

/// How long a line is, near enough.
fn length(line: &Line) -> f64 {
    line.pieces()
        .map(|[p, q, r]| {
            let around = apart(p.at, q.at) + apart(q.at, r.at);
            (2.0 * apart(p.at, r.at) + around) / 3.0
        })
        .sum()
}

/// The ends of a line led on a little, as far as the ink there reaches: a
/// line that ends on another one crosses it.
fn ends(knots: &[Knot], least: f64) -> impl Iterator<Item = Piece> {
    let on = |end: &Knot, back: &[Knot]| {
        let from = back.iter().find(|knot| knot.at != end.at)?;
        let long = apart(from.at, end.at);
        let by = end.radius.max(least) / long;
        let to = Knot {
            at: [0, 1].map(|axis| end.at[axis] + (end.at[axis] - from.at[axis]) * by),
            ..*end
        };
        Some([*end, end.mix(&to, 0.5), to])
    };
    let count = knots.len();
    let back: Vec<Knot> = knots.iter().rev().take(3).copied().collect();
    [
        on(&knots[0], &knots[1..3.min(count)]),
        on(&knots[count - 1], &back[1..]),
    ]
    .into_iter()
    .flatten()
}

/// The place of the stroke `parts` nearest to `at`.
fn nearest(parts: &[Placed], sight: Sight<'_>, at: [f64; 2]) -> Option<Place> {
    /// `best` is how far it is and where.
    fn near(
        piece: &Piece,
        [from, to]: [f64; 2],
        at: [f64; 2],
        fine: f64,
        more: u32,
        best: &mut (f64, f64),
    ) {
        let [left, top, right, bottom] = room(piece);
        let off = [
            (left - at[0]).max(at[0] - right).max(0.0),
            (top - at[1]).max(at[1] - bottom).max(0.0),
        ];
        if off[0].hypot(off[1]) >= best.0 {
            return;
        }
        if more > 0 && sag(piece) > fine {
            let middle = (from + to) * 0.5;
            let [a, b] = halves(piece);
            near(&a, [from, middle], at, fine, more - 1, best);
            near(&b, [middle, to], at, fine, more - 1, best);
            return;
        }
        let (a, b) = (piece[0].at, piece[2].at);
        let way = [b[0] - a[0], b[1] - a[1]];
        let long = way[0] * way[0] + way[1] * way[1];
        let t = if long > 0.0 {
            (((at[0] - a[0]) * way[0] + (at[1] - a[1]) * way[1]) / long).clamp(0.0, 1.0)
        } else {
            0.5
        };
        let away = apart([a[0] + way[0] * t, a[1] + way[1] * t], at);
        if away < best.0 {
            *best = (away, from + (to - from) * t);
        }
    }
    let mut out: Option<(f64, Place)> = None;
    for (part, (home, line)) in parts.iter().enumerate() {
        let Some(map) = sight.cell.map(home) else {
            continue;
        };
        let at = map.at(at);
        // How far away the best one is, in units of this part.
        let known = out.map_or(f64::INFINITY, |(away, _)| away * map.scale);
        let mut best = (known, f64::NAN);
        for (on, piece) in line.pieces().enumerate() {
            let on = [on as f64, on as f64 + 1.0];
            near(
                &piece,
                on,
                at,
                sight.pixel * map.scale * 0.05,
                HALVES,
                &mut best,
            );
        }
        if best.1.is_finite() {
            let place = Place {
                part,
                along: best.1,
            };
            out = Some((best.0 / map.scale, place));
        }
    }
    out.map(|(_, place)| place)
}

/// Adds the places between `from` and `to` of `a` where `b` crosses it.
fn cross(a: &Piece, [from, to]: [f64; 2], b: &Piece, fine: f64, more: u32, out: &mut Vec<f64>) {
    if !meet(&room(a), &room(b)) {
        return;
    }
    let bent = [sag(a), sag(b)];
    if more > 0 && bent[0].max(bent[1]) > fine {
        if bent[0] >= bent[1] {
            let middle = (from + to) * 0.5;
            let [first, second] = halves(a);
            cross(&first, [from, middle], b, fine, more - 1, out);
            cross(&second, [middle, to], b, fine, more - 1, out);
        } else {
            for half in halves(b) {
                cross(a, [from, to], &half, fine, more - 1, out);
            }
        }
        return;
    }
    let way = |piece: &Piece| [0, 1].map(|axis| piece[2].at[axis] - piece[0].at[axis]);
    let (r, s) = (way(a), way(b));
    let across = r[0] * s[1] - r[1] * s[0];
    // Side by side: they do not cross.
    if across.abs() <= 1e-9 * r[0].hypot(r[1]) * s[0].hypot(s[1]) {
        return;
    }
    let off = [0, 1].map(|axis| b[0].at[axis] - a[0].at[axis]);
    let t = (off[0] * s[1] - off[1] * s[0]) / across;
    let u = (off[0] * r[1] - off[1] * r[0]) / across;
    if (0.0..=1.0).contains(&t) && (0.0..=1.0).contains(&u) {
        // One line laid on another meets it at every place they share, and
        // does not cross it.
        let meets = |v: f64| !(1e-6..=1.0 - 1e-6).contains(&v);
        let slant = across.abs() / (r[0].hypot(r[1]) * s[0].hypot(s[1]));
        if slant > 0.2 || !meets(t) || !meets(u) {
            out.push(from + (to - from) * met(a, b, [t, u]));
        }
    }
}

/// Where on `a` it meets `b` to the last bit, from nearly there: `on` how
/// far along each.
fn met(a: &Piece, b: &Piece, on: [f64; 2]) -> f64 {
    let speed = |[p, q, r]: &Piece, t: f64| {
        [0, 1].map(|axis| {
            let (first, last) = (q.at[axis] - p.at[axis], r.at[axis] - q.at[axis]);
            2.0 * (first + (last - first) * t)
        })
    };
    let [mut t, mut u] = on;
    for _ in 0..4 {
        let (p, q) = (along(a, t).at, along(b, u).at);
        let (r, s) = (speed(a, t), speed(b, u));
        let across = r[0] * s[1] - r[1] * s[0];
        if across == 0.0 {
            return on[0];
        }
        let off = [q[0] - p[0], q[1] - p[1]];
        t += (off[0] * s[1] - off[1] * s[0]) / across;
        u += (off[0] * r[1] - off[1] * r[0]) / across;
    }
    // It was there already, but for the bend of a flat piece.
    if (t - on[0]).abs() < 0.2 {
        t.clamp(0.0, 1.0)
    } else {
        on[0]
    }
}

/// The stretch of a curve from `from` to `to`, each 0 to 1.
fn between(piece: &Piece, [from, to]: [f64; 2]) -> Piece {
    if from <= 0.0 && to >= 1.0 {
        return *piece;
    }
    /// Finer than the grid a line is drawn on: what is left of it is not
    /// to go elsewhere for someone who looks far further in, and it still
    /// reads exactly there.
    const GRID: f64 = (1 << 24) as f64;
    let [p, q, r] = piece;
    let control = p.mix(q, from).mix(&q.mix(r, from), to);
    let snap = |v: f64| (v * GRID).round() / GRID;
    [along(piece, from), control, along(piece, to)].map(|knot| Knot {
        at: knot.at.map(snap),
        radius: snap(knot.radius.max(0.0)),
        ..knot
    })
}

/// The stretch of `line` between two places on it, in curves from its
/// start, as it looks there; `None` when that is nothing.
pub(super) fn stretch(line: &Line, from: f64, to: f64) -> Option<Line> {
    let count = line.knots.len() / 2;
    let (from, to) = (from.max(0.0), to.min(count as f64));
    if from >= to {
        return None;
    }
    let mut knots: Vec<Knot> = Vec::new();
    let mut pens: Vec<Pen> = Vec::new();
    for (at, piece) in line.pieces().enumerate() {
        let on = [from, to].map(|place| (place - at as f64).clamp(0.0, 1.0));
        if on[0] >= on[1] {
            continue;
        }
        let pen = |t: f64| {
            let pens = &line.brushed.as_ref()?.pens;
            Some(pens.at(at).mix(&pens.at(at + 1), t as f32))
        };
        let [first, control, last] = between(&piece, on);
        if knots.is_empty() {
            knots.push(first);
            pens.extend(pen(on[0]));
        }
        knots.extend([control, last]);
        pens.extend(pen(on[1]));
    }
    let brushed = line.brushed.as_ref().map(|brushed| {
        let before = if from > 0.0 {
            stretch(line, 0.0, from).and_then(|gone| ended(&gone))
        } else {
            None
        };
        Arc::new(Brushed {
            pens: Pens::of(&pens),
            before: before.unwrap_or(brushed.before),
            goes_on: brushed.goes_on && to >= count as f64,
            ..(**brushed).clone()
        })
    });
    Some(Line {
        knots,
        brushed,
        ..line.clone()
    })
}

#[cfg(test)]
mod tests;
