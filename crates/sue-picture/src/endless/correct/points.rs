//! Control points: the places where two curves of a line meet, and its
//! ends.

use std::collections::HashSet;
use std::sync::Arc;

use super::bend::{Loose, Open, leads, unit};
use super::{Bit, apart, ends, halved, is_near, joined, line_near, one, smooth};
use crate::endless::cell::Cell;
use crate::endless::cut::{Cut, Place, Sight, fine};
use crate::endless::index::World;
use crate::endless::line::{Knot, Line, Piece};
use crate::endless::pick::Placed;
use crate::endless::store;
use sue_core::EntityId;

/// So much the way turns at a corner, as the sine of half the angle.
const TURN: f64 = 0.06;

/// What a drag of a control point does to it.
#[derive(Clone, Copy, Debug)]
pub enum Shape {
    /// So far, in units of the cell it was taken hold of in.
    Move([f64; 2]),
    /// So many times as wide, and as opaque.
    Width(f64),
    Opacity(f64),
}

/// What a click on a control point, or beside one, does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Click {
    /// There is one more, the line goes as it went.
    Add,
    /// It goes, and the line goes past it.
    Delete,
    /// It becomes a corner, or smooth when it was one.
    Corner,
}

/// A control point that is held.
#[derive(Debug)]
pub struct Grip {
    parts: Vec<Placed>,
    cell: Cell,
    pixel: f64,
    place: Place,
}

/// A control point as it shows, in units of the cell it is looked at from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    pub at: [f64; 2],
    pub corner: bool,
}

fn count(parts: &[Placed], part: usize) -> f64 {
    (parts[part].1.knots.len() / 2) as f64
}

/// The control point before `place`, or after it. Where two parts meet
/// there is one.
fn beside(parts: &[Placed], place: Place, ahead: bool) -> Option<Place> {
    let Place { part, along } = place;
    if ahead {
        if along < count(parts, part) {
            return Some(Place {
                part,
                along: along + 1.0,
            });
        }
        (part + 1 < parts.len()).then_some(Place {
            part: part + 1,
            along: 1.0,
        })
    } else {
        if along > 0.0 {
            return Some(Place {
                part,
                along: along - 1.0,
            });
        }
        let part = part.checked_sub(1)?;
        Some(Place {
            part,
            along: count(parts, part) - 1.0,
        })
    }
}

/// The curve between `place` and the control point beside it, in units of
/// the cell of its part, which that is, and where it is there.
fn curve(parts: &[Placed], place: Place, ahead: bool) -> Option<(usize, usize, Piece)> {
    let to = beside(parts, place, ahead)?;
    let at = if ahead {
        to.along as usize - 1
    } else {
        to.along as usize
    };
    let knots = &parts[to.part].1.knots;
    let piece = [0, 1, 2].map(|knot| knots[at * 2 + knot]);
    Some((to.part, at, piece))
}

/// The ways the line comes to `place` and goes on from it.
fn ways(parts: &[Placed], place: Place) -> [Option<[f64; 2]>; 2] {
    [
        curve(parts, place, false).and_then(|(_, _, piece)| leads(&piece, true)),
        curve(parts, place, true).and_then(|(_, _, piece)| leads(&piece, false)),
    ]
}

fn is_corner(parts: &[Placed], place: Place) -> bool {
    match ways(parts, place) {
        [Some(a), Some(b)] => apart(a, b) > TURN * 2.0,
        _ => false,
    }
}

/// The control points of the lines of `layer` that come within `within`
/// units of `at` of `cell`, those in `seen` of them (a box in the same
/// units).
#[must_use]
pub fn points(
    world: &World,
    layer: EntityId,
    cell: &Cell,
    at: [f64; 2],
    within: f64,
    seen: [f64; 4],
) -> Vec<Point> {
    /// Of as many lines, the ones on top, and as many of them, at most.
    const LINES: usize = 16;
    const LOOKS: usize = 400;
    const MOST: usize = 4000;
    let tip = Knot::new(at, within);
    let mut out = Vec::new();
    let mut known = HashSet::new();
    for (home, line) in world
        .near_tip(layer, cell, &[tip; 2])
        .iter()
        .rev()
        .take(LOOKS)
    {
        let Some(map) = cell.map(home) else {
            continue;
        };
        if line.kind.is_filled() || known.contains(&one(line)) || !is_near(line, &tip.mapped(&map))
        {
            continue;
        }
        known.insert(one(line));
        let parts = world.whole(layer, home, line);
        for (part, (home, line)) in parts.iter().enumerate() {
            let Some(map) = home.map(cell) else {
                continue;
            };
            for (knot, place) in line.knots.iter().step_by(2).enumerate() {
                let at = map.at(place.at);
                let here =
                    at[0] >= seen[0] && at[1] >= seen[1] && at[0] <= seen[2] && at[1] <= seen[3];
                // The next part begins where this one ends.
                if !here || part > 0 && knot == 0 {
                    continue;
                }
                let place = Place {
                    part,
                    along: knot as f64,
                };
                out.push(Point {
                    at,
                    corner: is_corner(&parts, place),
                });
            }
        }
        if known.len() >= LINES || out.len() >= MOST {
            break;
        }
    }
    out
}

impl Grip {
    /// Takes hold of the control point nearest to `at` of `cell`, if there
    /// is one within `within` units, of which a pixel of the screen has
    /// `pixel`. Otherwise `cut` is told what else is there.
    pub fn new(
        world: &World,
        layer: EntityId,
        cell: &Cell,
        at: [f64; 2],
        [within, pixel]: [f64; 2],
        cut: &mut Cut,
    ) -> Option<Self> {
        let tip = Knot::new(at, within);
        let mut best: Option<(f64, Placed, usize)> = None;
        let (mut filled, mut far) = (false, false);
        for (home, line) in world.near_tip(layer, cell, &[tip; 2]) {
            let (Some(map), Some(back)) = (home.map(cell), cell.map(&home)) else {
                continue;
            };
            if line.kind.is_filled() {
                filled |= is_near(&line, &tip.mapped(&back));
                continue;
            }
            let nearest = (line.knots.iter().step_by(2).enumerate())
                .map(|(knot, place)| (apart(map.at(place.at), at), knot))
                .min_by(|a, b| a.0.total_cmp(&b.0));
            let Some((away, knot)) = nearest.filter(|(away, _)| *away <= within) else {
                continue;
            };
            if pixel * back.scale < 1.0 / super::DEEPEST {
                far = true;
                continue;
            }
            if best.as_ref().is_none_or(|(least, ..)| away <= *least) {
                best = Some((away, (home, line), knot));
            }
        }
        let Some((_, (home, line), knot)) = best else {
            cut.filled |= filled;
            cut.far |= far;
            return None;
        };
        let parts = world.whole(layer, &home, &line);
        let part = (parts.iter()).position(|(_, other)| other.order == line.order)?;
        Some(Self {
            parts,
            cell: cell.clone(),
            pixel,
            place: Place {
                part,
                along: knot as f64,
            },
        })
    }

    fn sight(&self) -> Sight<'_> {
        Sight {
            cell: &self.cell,
            pixel: self.pixel,
        }
    }

    /// The line it is of, which no other one is.
    #[must_use]
    pub fn one(&self) -> super::One {
        one(&self.parts[0].1)
    }

    /// Where it is at the line's start or its end, where that is once `cut`
    /// is done.
    #[must_use]
    pub fn end(&self, cut: &Cut) -> Option<[f64; 2]> {
        let first = self.place.part == 0 && self.place.along == 0.0;
        let last = beside(&self.parts, self.place, true).is_none();
        if !first && !last {
            return None;
        }
        let [a, b] = ends(&self.parts, &self.cell, cut)?;
        Some(if first { a } else { b })
    }

    /// The line once `shape` was done to it. A point that moves takes the
    /// line along up to the next one on either side that is some way off,
    /// or a corner; all past those stays.
    #[must_use]
    pub fn shaped(&self, shape: Shape) -> Cut {
        match shape {
            Shape::Move(by) => self.moved(by),
            Shape::Width(times) => self.changed(&|knot, share| {
                // A line nobody can see nobody can find again.
                let wide = knot.radius * (1.0 + (times - 1.0) * share);
                knot.radius = wide.max(knot.radius.min(1e-3));
            }),
            Shape::Opacity(times) => self.changed(&|knot, share| {
                // A line that nobody sees can be made to show again.
                let strength = f64::from(knot.strength) * (1.0 + (times - 1.0) * share);
                knot.strength = strength.clamp(0.02, 1.0) as f32;
            }),
        }
    }

    fn moved(&self, by: [f64; 2]) -> Cut {
        let Some(open) = Open::new(&self.parts, self.sight()) else {
            return Cut::default();
        };
        let at = open.arc_of(self.place);
        // So far off in pixels, or a second pull would be a spike: a bend
        // has points close to each other.
        const OFF: f64 = 24.0;
        const LOOKS: usize = 64;
        let to = [false, true].map(|ahead| {
            let mut place = self.place;
            let mut arc = at;
            for _ in 0..LOOKS {
                let Some(next) = beside(&self.parts, place, ahead) else {
                    break;
                };
                (place, arc) = (next, open.arc_of(next));
                if (arc - at).abs() >= OFF || is_corner(&self.parts, place) {
                    break;
                }
            }
            arc
        });
        let weight = |arc: f64| {
            let side = if arc < at { at - to[0] } else { to[1] - at };
            if side > 0.0 {
                smooth(1.0 - (arc - at).abs() / side)
            } else {
                1.0
            }
        };
        let long = by[0].hypot(by[1]) / self.pixel;
        let side = [at - to[0], to[1] - at];
        let least = side
            .into_iter()
            .filter(|v| *v > 0.0)
            .fold(f64::INFINITY, f64::min);
        let step = (1.0 + 4.0 * long / least.clamp(1.0, 1e6)).recip().max(0.05);
        let near = |_: &Piece, arcs: [f64; 2]| arcs[1] > to[0] + 1e-9 && arcs[0] < to[1] - 1e-9;
        let new = open.bent(step, Some(at), &near, &mut |spots: &mut [Loose]| {
            for spot in spots {
                let weight = weight(spot.arc);
                spot.go(by, weight);
            }
            long > 0.0
        });
        open.swapped(new)
    }

    /// Has `change` do something to the knot of every part there, and half
    /// of it to those right beside it.
    fn changed(&self, change: &dyn Fn(&mut Knot, f64)) -> Cut {
        let mut cut = Cut::default();
        let Place { part, along } = self.place;
        let mut there = vec![(part, along as usize * 2)];
        if along == 0.0 && part > 0 {
            there.push((part - 1, self.parts[part - 1].1.knots.len() - 1));
        }
        if along == count(&self.parts, part) && part + 1 < self.parts.len() {
            there.push((part + 1, 0));
        }
        for (part, at) in there {
            let (home, line) = &self.parts[part];
            let mut knots = line.knots.clone();
            for (knot, share) in [
                (at.checked_sub(1), 0.5),
                (Some(at), 1.0),
                (Some(at + 1), 0.5),
            ] {
                if let Some(knot) = knot.and_then(|knot| knots.get_mut(knot)) {
                    change(knot, share);
                    *knot = fine(*knot);
                }
            }
            let new = with(line, knots);
            if new.is_whole() && new != **line {
                cut.gone.push(self.parts[part].clone());
                cut.left.push(store::settled(home, new));
            }
        }
        cut
    }

    /// The line after a click on the point; nothing when that cannot be.
    pub(super) fn clicked(&self, click: Click) -> Cut {
        let before = curve(&self.parts, self.place, false);
        let after = curve(&self.parts, self.place, true);
        let (Some((a, from, first)), Some((b, to, second))) = (before, after) else {
            // An end: the line is shorter by one curve.
            return match (click, before.or(after)) {
                (Click::Delete, Some((part, at, _))) => self.shorter(part, at),
                _ => Cut::default(),
            };
        };
        // Where two parts meet, which are as large as they were drawn,
        // there has to be a point.
        if a != b {
            return Cut::default();
        }
        let line = &self.parts[a].1;
        let ends = [leads(&first, false), leads(&second, true)];
        let (Some(start), Some(end)) = (ends[0], ends[1]) else {
            return Cut::default();
        };
        // What comes before the point, and after it.
        let [mut bits, more] = match click {
            Click::Add => return Cut::default(),
            Click::Delete => {
                let (a, b) = (first[0], second[2]);
                let piece = meeting(a, b, [start, end]).unwrap_or_else(|| {
                    // The ways do not meet: between them.
                    let long = apart(a.at, b.at) * 0.5;
                    let at = [0, 1].map(|axis| {
                        let (from, to) = (a.at[axis] + start[axis] * long, b.at[axis]);
                        (from + to - end[axis] * long) * 0.5
                    });
                    [
                        a,
                        Knot {
                            at,
                            ..a.mix(&b, 0.5)
                        },
                        b,
                    ]
                });
                [vec![piece], Vec::new()]
            }
            Click::Corner if is_corner(&self.parts, self.place) => {
                let (Some(one), Some(two)) = (
                    unit(first[0].at, first[2].at),
                    unit(second[0].at, second[2].at),
                ) else {
                    return Cut::default();
                };
                let way = [one[0] + two[0], one[1] + two[1]];
                let long = way[0].hypot(way[1]);
                let way = if long > 1e-6 {
                    way.map(|v| v / long)
                } else {
                    // Back where it came from: across.
                    [-one[1], one[0]]
                };
                let curves = |a: Knot, b: Knot, ways| {
                    meeting(a, b, ways).map_or_else(|| bow(a, b, ways), |piece| vec![piece])
                };
                [
                    curves(first[0], first[2], [start, way]),
                    curves(second[0], second[2], [way, end]),
                ]
            }
            Click::Corner => {
                // Soon straight to the point, and away from it.
                const SOON: f64 = 0.2;
                let bent = |from: &Knot, way: [f64; 2], to: &Knot, by: f64| {
                    let long = apart(from.at, to.at) * by;
                    Knot {
                        at: [0, 1].map(|axis| from.at[axis] + way[axis] * long),
                        ..from.mix(to, 0.5)
                    }
                };
                let one = bent(&first[0], start, &first[2], SOON);
                let two = bent(&second[2], end, &second[0], -SOON);
                [
                    vec![[first[0], one, first[2]]],
                    vec![[second[0], two, second[2]]],
                ]
            }
        };
        let half = bits.len();
        bits.extend(more);
        let brushed = line.brushed.as_deref();
        let pen = |at: usize| {
            brushed
                .map(|brushed| brushed.pens.at(at))
                .unwrap_or_default()
        };
        let mut all: Vec<Bit> = (line.pieces().enumerate())
            .map(|(at, piece)| (piece, [pen(at), pen(at + 1)]))
            .collect();
        let pens = [pen(from), pen(from + 1), pen(to + 1)];
        // The pen did what it did, evenly along the new curves.
        let new: Vec<Bit> = (bits.iter().enumerate())
            .map(|(at, piece)| {
                let pen = |at: usize| {
                    if click == Click::Delete {
                        pens[0].mix(&pens[2], at as f32)
                    } else if at <= half {
                        pens[0].mix(&pens[1], at as f32 / half as f32)
                    } else {
                        let more = (bits.len() - half) as f32;
                        pens[1].mix(&pens[2], (at - half) as f32 / more)
                    }
                };
                (*piece, [pen(at), pen(at + 1)])
            })
            .collect();
        all.splice(from..=to, new);
        let new = joined(line, &all);
        let mut cut = Cut::default();
        if new.is_whole() {
            cut.gone.push(self.parts[a].clone());
            cut.left.push(store::settled(&self.parts[a].0, new));
        }
        cut
    }

    /// Without the curve `at` of a part, which is the first or the last of
    /// the line.
    fn shorter(&self, part: usize, at: usize) -> Cut {
        let mut cut = Cut::default();
        let (home, line) = &self.parts[part];
        let count = line.knots.len() / 2;
        if count < 2 {
            return cut;
        }
        let (from, to) = if at == 0 { (1, count) } else { (0, count - 1) };
        if let Some(new) = crate::endless::cut::stretch(line, from as f64, to as f64) {
            cut.gone.push(self.parts[part].clone());
            cut.left.push(store::settled(home, new));
        }
        cut
    }
}

/// `line` with other knots in the same places along it.
fn with(line: &Line, knots: Vec<Knot>) -> Line {
    let brushed = line.brushed.as_ref().map(|brushed| {
        let pens: Vec<_> = (0..=knots.len() / 2)
            .map(|at| brushed.pens.at(at))
            .collect();
        Arc::new(brushed.along(&knots, &pens))
    });
    Line {
        knots,
        brushed,
        ..line.clone()
    }
}

/// Two curves from `a` to `b` that begin and end along `ways`.
fn bow(a: Knot, b: Knot, ways: [[f64; 2]; 2]) -> Vec<Piece> {
    let long = apart(a.at, b.at) * 0.25;
    let on = |knot: &Knot, way: [f64; 2], by: f64, t: f64| {
        let like = a.mix(&b, t);
        Knot {
            at: [0, 1].map(|axis| knot.at[axis] + way[axis] * by),
            ..like
        }
    };
    let first = on(&a, ways[0], long, 0.25);
    let second = on(&b, ways[1], -long, 0.75);
    let middle = first.mix(&second, 0.5);
    vec![[a, first, middle], [middle, second, b]]
}

/// The one curve from `a` to `b` that begins and ends along `ways`, if
/// those meet between them.
fn meeting(a: Knot, b: Knot, [u, v]: [[f64; 2]; 2]) -> Option<Piece> {
    let chord = [b.at[0] - a.at[0], b.at[1] - a.at[1]];
    let turn = u[0] * v[1] - u[1] * v[0];
    let most = chord[0].hypot(chord[1]) * 1.5;
    let s = (chord[0] * v[1] - chord[1] * v[0]) / turn;
    let t = (chord[0] * u[1] - chord[1] * u[0]) / turn;
    (turn.abs() > 1e-3 && s > 0.0 && t < 0.0 && s < most && -t < most).then(|| {
        let middle = Knot {
            at: [0, 1].map(|axis| a.at[axis] + u[axis] * s),
            ..a.mix(&b, 0.5)
        };
        [a, middle, b]
    })
}

/// [`Click::Add`]: a control point where the line nearest to `at` is, if it
/// is within `within` units.
pub(super) fn added(
    world: &World,
    layer: EntityId,
    sight: Sight<'_>,
    at: [f64; 2],
    within: f64,
) -> Cut {
    let mut cut = Cut::default();
    let Some((parts, place)) = line_near(world, layer, sight, at, within, &mut cut) else {
        return cut;
    };
    let (home, line) = &parts[place.part];
    let on = (place.along.floor() as usize).min(line.knots.len() / 2 - 1);
    let t = place.along - on as f64;
    if !(1e-3..=1.0 - 1e-3).contains(&t) {
        return cut;
    }
    let brushed = line.brushed.as_deref();
    let pen = |at: usize| {
        brushed
            .map(|brushed| brushed.pens.at(at))
            .unwrap_or_default()
    };
    let mut all: Vec<Bit> = (line.pieces().enumerate())
        .map(|(at, piece)| (piece, [pen(at), pen(at + 1)]))
        .collect();
    let new = parted(&all[on], t);
    all.splice(on..=on, new);
    cut.gone.push(parts[place.part].clone());
    cut.left.push(store::settled(home, joined(line, &all)));
    cut
}

/// The two parts of a curve, up to `t` of it and from there on.
fn parted(bit: &Bit, t: f64) -> [Bit; 2] {
    if (t - 0.5).abs() < 1e-12 {
        return halved(bit);
    }
    let (piece, [from, to]) = bit;
    let [p, q, r] = piece;
    let (a, b) = (p.mix(q, t), q.mix(r, t));
    let on = a.mix(&b, t);
    let pen = from.mix(to, t as f32);
    [([*p, a, on], [*from, pen]), ([on, b, *r], [pen, *to])]
}
