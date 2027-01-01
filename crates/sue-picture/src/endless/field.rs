//! A line looked at from so near that what is left of it in a cell is a
//! rim as good as straight, or nothing but ink.
//!
//! [`DEEP`] levels in, a line is a million times as large as it was
//! drawn. From there on it is no longer looked at itself: how far its rim
//! is from each corner of a cell ([`Field`]) is all there is to know, and
//! what lies between is read off in between. The field of a cell one
//! level further in is a quarter of it, twice as large.
//!
//! Each corner's value is worked out from the corner alone, and the ones
//! in between are sums of the same two numbers whichever cell they are
//! worked out for. So two cells that share a corner have the very same
//! bits there, however deep they are and wherever they came from: a rim
//! never shows a step between two cells, and it never moves.

use std::sync::Arc;

use super::CELL;
use super::cell::{Cell, Map};
use super::cover::{ACROSS, Cover, ROW, SIDE, faded};
use super::line::{Knot, Line, Piece, along, around, bend, halves};
use super::print;

/// How many levels in a line is no longer looked at itself.
pub const DEEP: i64 = 20;

/// What a line, or a part of it, is across one cell.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Field {
    /// All of the cell is ink, this strong.
    Full(f32),
    /// Sharp: how far within the rim each corner is (left top, right top,
    /// left bottom, right bottom), negative outside.
    Rim([f64; 4], f32),
    /// Soft: how strong the ink is at each corner.
    Fade([f64; 4]),
}

/// The field of one line in one cell: the parts of the line, the
/// strongest of which counts.
#[derive(Clone, Debug)]
pub(super) struct Deep {
    pub line: Arc<Line>,
    pub parts: Vec<Field>,
    /// Its color here, when it is not that of the line.
    pub tint: Option<[f32; 3]>,
}

impl Field {
    /// What is left of it in the quarter `[right, down]` of the cell.
    fn quarter(&self, [right, down]: [usize; 2]) -> Option<Self> {
        let pick = |v: &[f64; 4]| {
            // The corners of the four quarters, all twice as large.
            let [a, b, c, d] = *v;
            let top = a + b;
            let bottom = c + d;
            let grid = [
                [a + a, top, b + b],
                [a + c, (top + bottom) * 0.5, b + d],
                [c + c, bottom, d + d],
            ];
            [
                grid[down][right],
                grid[down][right + 1],
                grid[down + 1][right],
                grid[down + 1][right + 1],
            ]
        };
        match self {
            Self::Full(strength) => Some(Self::Full(*strength)),
            Self::Rim(v, strength) => Self::rim(pick(v), *strength),
            Self::Fade(v) => Self::fade(pick(v).map(|v| v * 0.5)),
        }
    }

    fn rim(v: [f64; 4], strength: f32) -> Option<Self> {
        // The tile has a rim of a pixel around the cell, and half of one
        // is what a rim is averaged over.
        if v.iter().all(|v| *v <= -4.0) {
            None
        } else if v.iter().all(|v| *v >= 4.0) {
            Some(Self::Full(strength))
        } else {
            Some(Self::Rim(v, strength))
        }
    }

    fn fade(v: [f64; 4]) -> Option<Self> {
        if v.iter().all(|v| *v <= 1e-4) {
            None
        } else if v.iter().all(|w| (w - v[0]).abs() < 1e-5) {
            Some(Self::Full(v[0] as f32))
        } else {
            Some(Self::Fade(v))
        }
    }

    /// Whether this one is at least as strong as `other` all over.
    fn covers(&self, other: &Self) -> bool {
        let all = |a: &[f64; 4], b: &[f64; 4]| a.iter().zip(b).all(|(a, b)| a >= b);
        match (self, other) {
            (Self::Full(a), Self::Full(b) | Self::Rim(_, b)) => a >= b,
            (Self::Full(a), Self::Fade(b)) => b.iter().all(|b| f64::from(*a) >= *b),
            (Self::Rim(a, s), Self::Rim(b, t)) => s >= t && all(a, b),
            (Self::Fade(a), Self::Fade(b)) => all(a, b),
            _ => false,
        }
    }
}

/// Leaves out the parts another part covers all over.
fn needed(parts: Vec<Field>) -> Vec<Field> {
    let mut kept: Vec<Field> = Vec::with_capacity(parts.len());
    for part in parts {
        if kept.iter().any(|other| other.covers(&part)) {
            continue;
        }
        kept.retain(|other| !part.covers(other));
        kept.push(part);
    }
    kept
}

impl Deep {
    /// What is left of it in a quarter of the cell.
    pub fn quarter(&self, quarter: [usize; 2]) -> Option<Self> {
        let parts: Vec<Field> = self
            .parts
            .iter()
            .filter_map(|part| part.quarter(quarter))
            .collect();
        (!parts.is_empty()).then(|| Self {
            line: Arc::clone(&self.line),
            parts: needed(parts),
            tint: self.tint,
        })
    }

    /// The field of `line`, kept in the cell `home`, in `cell`, which is
    /// [`DEEP`] levels further in.
    pub fn of(line: &Arc<Line>, home: &Cell, cell: &Cell) -> Option<Self> {
        let map = home.map(cell)?;
        if line.brushed.is_some()
            && let Some(deep) = Self::of_brush(line, &map)
        {
            return deep.parts.first().is_some().then_some(deep);
        }
        // Every corner on its own, from where it is the middle of all.
        let corners = [[0, 0], [1, 0], [0, 1], [1, 1]].map(|[x, y]| Map {
            scale: map.scale,
            shift: [
                map.shift[0] - f64::from(x) * CELL,
                map.shift[1] - f64::from(y) * CELL,
            ],
        });
        let parts: Vec<Field> = if line.kind.is_filled() {
            let v = corners.map(|map| {
                let far = nearest(line, &map);
                if inside(line, |knot| knot.mapped(&map)) {
                    far
                } else {
                    -far
                }
            });
            Field::rim(v, 1.0).into_iter().collect()
        } else {
            line.pieces()
                .filter(|piece| {
                    let [left, top, right, bottom] = around(&piece.map(|knot| knot.mapped(&map)));
                    left < CELL + 8.0 && top < CELL + 8.0 && right > -8.0 && bottom > -8.0
                })
                .filter_map(|piece| {
                    if line.is_hard() {
                        let v = corners.map(|map| {
                            let (t, piece) = closest(&piece, &map, 1.0);
                            let knot = along(&piece, t);
                            knot.radius - knot.at[0].hypot(knot.at[1])
                        });
                        let middle = Map {
                            shift: map.shift.map(|v| v - CELL * 0.5),
                            ..map
                        };
                        let (t, piece) = closest(&piece, &middle, 1.0);
                        Field::rim(v, along(&piece, t).strength)
                    } else {
                        let hardness = f64::from(line.hardness);
                        Field::fade(corners.map(|map| {
                            // The disc that has the corner deepest in.
                            let (t, piece) = closest(&piece, &map, 0.5 + 0.5 * hardness);
                            let knot = along(&piece, t);
                            let far = knot.at[0].hypot(knot.at[1]);
                            faded(far, knot.radius, hardness) * f64::from(knot.strength)
                        }))
                    }
                })
                .collect()
        };
        (!parts.is_empty()).then(|| Self {
            line: Arc::clone(line),
            parts: needed(parts),
            tint: None,
        })
    }

    /// The field of `line` if its brush can be painted with: what it lays
    /// at each corner, and in which color about.
    fn of_brush(line: &Arc<Line>, map: &Map) -> Option<Self> {
        let mut v = [0.0; 4];
        let mut tint = [0.0; 3];
        for (v, corner) in v.iter_mut().zip([[0, 0], [1, 0], [0, 1], [1, 1]]) {
            let at =
                [0, 1].map(|axis| (f64::from(corner[axis]) * CELL - map.shift[axis]) / map.scale);
            let (share, color) = print::closely(line, at)?;
            *v = f64::from(share);
            for (tint, c) in tint.iter_mut().zip(color) {
                *tint += c * share;
            }
        }
        let sum = v.iter().sum::<f64>() as f32;
        let tint = tint.map(|c| c / sum.max(1e-9));
        let same = tint
            .iter()
            .zip(&line.color)
            .all(|(a, b)| (a - b).abs() < 2e-3);
        Some(Self {
            line: Arc::clone(line),
            parts: Field::fade(v).into_iter().collect(),
            tint: (!same).then_some(tint),
        })
    }

    /// Whether nothing that was there before it shows any more.
    pub fn hides(&self) -> bool {
        self.full()
            .is_some_and(|share| share * self.line.opacity >= 1.0)
            && super::paint::blend(&self.line).is_none()
    }

    /// How strong the ink is if it is as strong all over the cell.
    pub fn full(&self) -> Option<f32> {
        match self.parts[..] {
            [Field::Full(strength)] => Some(strength),
            _ => None,
        }
    }

    /// Draws it.
    pub fn draw(&self, cover: &mut Cover) {
        for row in 0..SIDE {
            let down = (row as f64 - 0.5) / CELL;
            let line = &mut cover.px[row * ROW..row * ROW + SIDE];
            for part in &self.parts {
                let ends = |v: &[f64; 4]| {
                    let from = v[0] + (v[2] - v[0]) * down;
                    let to = v[1] + (v[3] - v[1]) * down;
                    let step = (to - from) / CELL;
                    (from - step * 0.5, step)
                };
                match part {
                    Field::Full(strength) => {
                        line.iter_mut().for_each(|px| *px = px.max(*strength));
                    }
                    Field::Rim(v, strength) => {
                        let (from, step) = ends(v);
                        for (x, px) in line.iter_mut().enumerate() {
                            let within = (from + step * x as f64 + 0.5).clamp(0.0, 1.0);
                            *px = px.max(within as f32 * strength);
                        }
                    }
                    Field::Fade(v) => {
                        let (from, step) = ends(v);
                        for (x, px) in line.iter_mut().enumerate() {
                            *px = px.max((from + step * x as f64).clamp(0.0, 1.0) as f32);
                        }
                    }
                }
            }
            cover.mark_row(row);
        }
    }
}

/// Where on `piece` the disc is that has the middle of `map` deepest
/// inside, its half widths counted `share` strong, and the piece there.
fn closest(piece: &Piece, map: &Map, share: f64) -> (f64, Piece) {
    let piece = piece.map(|knot| knot.mapped(map));
    let out = |t: f64| {
        let knot = along(&piece, t);
        knot.at[0].hypot(knot.at[1]) - knot.radius * share
    };
    const STEPS: u32 = 16;
    let mut best = (out(0.0), 0);
    for step in 1..=STEPS {
        let far = out(f64::from(step) / f64::from(STEPS));
        if far < best.0 {
            best = (far, step);
        }
    }
    let at = |step: u32| f64::from(step) / f64::from(STEPS);
    let (mut from, mut to) = (at(best.1.saturating_sub(1)), at((best.1 + 1).min(STEPS)));
    // The smallest lies between: narrow it down from both sides.
    for _ in 0..48 {
        let third = (to - from) / 3.0;
        if out(from + third) <= out(to - third) {
            to -= third;
        } else {
            from += third;
        }
    }
    let t = (from + to) * 0.5;
    let t = [0.0, t, 1.0]
        .into_iter()
        .min_by(|a, b| out(*a).total_cmp(&out(*b)))
        .unwrap_or(t);
    (t, piece)
}

/// How far the outline `line` is from the middle of `map`.
fn nearest(line: &Line, map: &Map) -> f64 {
    let mut best = f64::INFINITY;
    for piece in line.pieces() {
        // No nearer than the box around it.
        let [left, top, right, bottom] = around(&piece.map(|knot| knot.mapped(map)));
        let beside = left.max(-right).max(0.0).hypot(top.max(-bottom).max(0.0));
        if beside >= best {
            continue;
        }
        let (t, piece) = closest(&piece, map, 0.0);
        let knot = along(&piece, t);
        best = best.min(knot.at[0].hypot(knot.at[1]));
    }
    best
}

/// Whether the place 0, 0 is inside the outline `line`, its knots placed
/// by `place`.
pub(super) fn inside(line: &Line, place: impl Fn(&Knot) -> Knot) -> bool {
    /// How often the way to the right crosses `piece`, down less up.
    fn crossed(piece: &Piece, depth: u32) -> i32 {
        let bare = piece.map(|knot| Knot {
            radius: 0.0,
            ..knot
        });
        let [_, top, right, bottom] = around(&bare);
        if top > 0.0 || bottom <= 0.0 || right < 0.0 {
            return 0;
        }
        if depth < 32 && bend(&bare) > 0.01 && around(&bare)[0] <= 0.0 {
            return halves(&bare)
                .iter()
                .map(|half| crossed(half, depth + 1))
                .sum();
        }
        let (p, q) = (piece[0].at, piece[2].at);
        if (p[1] <= 0.0) == (q[1] <= 0.0) {
            return 0;
        }
        let x = p[0] - p[1] * (q[0] - p[0]) / (q[1] - p[1]);
        if x <= 0.0 {
            0
        } else if p[1] <= 0.0 {
            1
        } else {
            -1
        }
    }
    line.pieces()
        .map(|piece| crossed(&piece.map(|knot| place(&knot)), 0))
        .sum::<i32>()
        != 0
}

/// How strong the ink of `line` is all over the cell `map` leads to, if
/// it covers all of it evenly and is looked at itself.
pub(super) fn covers(line: &Line, map: &Map) -> Option<f32> {
    if line.brushed.is_some() {
        return None;
    }
    let bounds = line.bounds();
    let wide = (bounds[2] - bounds[0]).min(bounds[3] - bounds[1]) * map.scale;
    if wide < CELL {
        return None;
    }
    let middle = Map {
        shift: map.shift.map(|v| v - CELL * 0.5),
        ..*map
    };
    if line.kind.is_filled() {
        return (nearest(line, &middle) >= ACROSS && inside(line, |knot| knot.mapped(&middle)))
            .then_some(1.0);
    }
    let first = line.knots[0].strength;
    if line.knots.iter().any(|knot| knot.strength != first) {
        return None;
    }
    let share = if line.is_hard() {
        1.0
    } else {
        f64::from(line.hardness.min(0.98))
    };
    line.pieces()
        .any(|piece| {
            let wide = piece
                .iter()
                .fold(0.0, |wide: f64, knot| wide.max(knot.radius));
            wide * map.scale * share >= ACROSS && {
                let (t, piece) = closest(&piece, &middle, share);
                let knot = along(&piece, t);
                knot.radius * share - knot.at[0].hypot(knot.at[1]) >= ACROSS
            }
        })
        .then_some(first)
}
