//! One line of an endless canvas and the pieces it is made of.

use std::sync::Arc;

use super::brush::Brushed;
use super::cell::Map;

/// One knot of a line, in units of the cell it is kept in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Knot {
    /// Where.
    pub at: [f64; 2],
    /// Half the width here.
    pub radius: f64,
    /// How strong the ink is here, 0 to 1.
    pub strength: f32,
}

impl Knot {
    /// A knot at `at` of `radius`, at full strength.
    #[must_use]
    pub const fn new(at: [f64; 2], radius: f64) -> Self {
        Self {
            at,
            radius,
            strength: 1.0,
        }
    }

    /// The knot on the fine grid every line is kept on. On it a place
    /// reads exactly in every cell for more levels than a line is looked
    /// at directly ([`super::field::DEEP`]).
    #[must_use]
    pub fn kept(self) -> Self {
        const GRID: f64 = 4096.0;
        let snap = |v: f64| (v * GRID).round() / GRID;
        Self {
            at: self.at.map(snap),
            radius: snap(self.radius.max(0.0)),
            strength: self.strength.clamp(0.0, 1.0),
        }
    }

    pub(super) fn mix(&self, other: &Self, t: f64) -> Self {
        let mix = |a: f64, b: f64| a + (b - a) * t;
        Self {
            at: [mix(self.at[0], other.at[0]), mix(self.at[1], other.at[1])],
            radius: mix(self.radius, other.radius),
            strength: self.strength + (other.strength - self.strength) * t as f32,
        }
    }

    /// The knot as it reads in another cell.
    #[must_use]
    pub fn mapped(&self, map: &Map) -> Self {
        Self {
            at: map.at(self.at),
            radius: self.radius * map.scale,
            strength: self.strength,
        }
    }
}

/// What a line does to its layer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Lays its color along its path.
    Ink,
    /// Takes away along its path what was drawn before it.
    Erase,
    /// Its path is an outline and the inside is laid in its color.
    Shape,
    /// Its path is an outline and what was drawn before is taken away
    /// inside it.
    Hole,
}

impl Kind {
    /// Its path is the outline of a filled shape.
    #[must_use]
    pub const fn is_filled(self) -> bool {
        matches!(self, Self::Shape | Self::Hole)
    }

    /// It takes away instead of laying ink.
    #[must_use]
    pub const fn erases(self) -> bool {
        matches!(self, Self::Erase | Self::Hole)
    }
}

/// A line, or the outline of a filled shape.
///
/// Its path is a chain of curves: the even knots lie on it and each odd
/// one is what the curve between its neighbors bends towards (a quadratic
/// Bezier piece), so it stays a curve however near one looks. There is at
/// least one curve.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    /// Its place in its layer: a line of a higher number lies on top,
    /// whatever the levels of the two.
    pub order: i64,
    /// Which part of a stroke it is, from 1, when that is kept as several
    /// lines, numbered one after the other: one drawn while the view was
    /// zoomed. They are one line to whoever looks: it lays no more where
    /// they meet and is taken up, moved and taken away as one. 0 is all of
    /// a stroke.
    pub part: u32,
    /// What it does.
    pub kind: Kind,
    /// Its color (sRGB, 0 to 1).
    pub color: [f32; 3],
    /// How much of the color it lays at most, 0 to 1. It never lays more
    /// where it crosses itself.
    pub opacity: f32,
    /// The share of its width that is full ink; the rest fades to the
    /// rim. 1 is a sharp rim.
    pub hardness: f32,
    /// An odd number of knots, at least three.
    pub knots: Vec<Knot>,
    /// The brush it was drawn with and what the pen did, when that is more
    /// than an even round tip.
    pub brushed: Option<Arc<Brushed>>,
}

/// One curve of a line.
pub(super) type Piece = [Knot; 3];

impl Line {
    /// How many numbers there are between a line and the one drawn after
    /// it: room for what either of them is cut into, which goes on lying
    /// between the same lines.
    pub const ROOM: i64 = 1 << 36;

    /// The number of a line drawn after the one numbered `last`.
    #[must_use]
    pub const fn after(last: i64) -> i64 {
        (last.div_euclid(Self::ROOM) + 1) * Self::ROOM
    }

    /// Its curves.
    pub(super) fn pieces(&self) -> impl Iterator<Item = Piece> + '_ {
        self.knots
            .windows(3)
            .step_by(2)
            .map(|knots| [knots[0], knots[1], knots[2]])
    }

    /// What the parts of one stroke have in common; `None` when it is all
    /// of one.
    pub(super) fn stroke(&self) -> Option<i64> {
        (self.part > 0).then(|| self.order - i64::from(self.part))
    }

    /// Whether it goes on where `last`, the line under it, ended.
    pub(super) fn goes_on(&self, last: &Self) -> bool {
        self.part > 0 && self.stroke() == last.stroke()
    }

    /// Leads the outline of a shape back to where it began, if it ends
    /// elsewhere: an open one has no inside.
    pub(super) fn close(&mut self) {
        if let [first, .., last] = self.knots[..]
            && self.kind.is_filled()
            && first.at != last.at
        {
            self.knots.extend([last.mix(&first, 0.5), first]);
        }
    }

    /// Whether there is anything a canvas can keep in it.
    #[must_use]
    pub fn is_whole(&self) -> bool {
        self.knots.len() >= 3
            && self.knots.len() % 2 == 1
            && self.knots.iter().all(|knot| {
                knot.at.iter().chain([&knot.radius]).all(|v| {
                    // Beyond this a place no longer reads exactly deep in.
                    v.is_finite() && v.abs() < 1e6
                })
            })
            && (self.brushed.as_ref()).is_none_or(|brushed| brushed.is_whole(&self.knots))
    }

    /// How far past its own width it may lay something, in units.
    pub(super) fn reach(&self) -> f64 {
        self.brushed.as_ref().map_or(0.0, |brushed| brushed.reach)
    }

    /// The box around all it may lay, `[left, top, right, bottom]`.
    #[must_use]
    pub fn bounds(&self) -> [f64; 4] {
        wider(self.body(), self.reach())
    }

    /// The box around its way, as wide as it is, whatever its brush
    /// scatters past it.
    #[must_use]
    pub fn body(&self) -> [f64; 4] {
        around(&self.knots)
    }

    /// Knots with straight ways between them that nobody can tell from
    /// its curves at the level it is kept at.
    #[must_use]
    pub fn flattened(&self) -> Vec<Knot> {
        fn go(piece: &Piece, more: u32, out: &mut Vec<Knot>) {
            if more == 0 || bend(piece) < 0.05 {
                out.push(piece[2]);
                return;
            }
            for half in halves(piece) {
                go(&half, more - 1, out);
            }
        }
        let mut out: Vec<Knot> = self.knots.first().copied().into_iter().collect();
        for piece in self.pieces() {
            go(&piece, 12, &mut out);
        }
        out
    }

    /// Whether its rim is sharp.
    #[must_use]
    pub fn is_hard(&self) -> bool {
        self.kind.is_filled() || self.hardness >= 0.99
    }
}

/// The box around the discs of `knots`.
pub(super) fn around(knots: &[Knot]) -> [f64; 4] {
    let mut out = [
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    ];
    for knot in knots {
        for axis in 0..2 {
            out[axis] = out[axis].min(knot.at[axis] - knot.radius);
            out[axis + 2] = out[axis + 2].max(knot.at[axis] + knot.radius);
        }
    }
    out
}

/// A box `by` wider on each side.
pub(super) fn wider([left, top, right, bottom]: [f64; 4], by: f64) -> [f64; 4] {
    [left - by, top - by, right + by, bottom + by]
}

/// Where a curve is at `t`, 0 to 1.
pub(super) fn along(piece: &Piece, t: f64) -> Knot {
    let u = 1.0 - t;
    let (a, b, c) = (u * u, 2.0 * u * t, t * t);
    let mix = |x: f64, y: f64, z: f64| a * x + b * y + c * z;
    let [p, q, r] = piece;
    Knot {
        at: [
            mix(p.at[0], q.at[0], r.at[0]),
            mix(p.at[1], q.at[1], r.at[1]),
        ],
        radius: mix(p.radius, q.radius, r.radius),
        strength: mix(
            f64::from(p.strength),
            f64::from(q.strength),
            f64::from(r.strength),
        ) as f32,
    }
}

/// The two halves of a curve.
pub(super) fn halves(piece: &Piece) -> [Piece; 2] {
    let left = piece[0].mix(&piece[1], 0.5);
    let right = piece[1].mix(&piece[2], 0.5);
    let middle = left.mix(&right, 0.5);
    [[piece[0], left, middle], [middle, right, piece[2]]]
}

/// How far a curve is from the straight way between its ends at most, its
/// width counted in.
pub(super) fn bend(piece: &Piece) -> f64 {
    let [p, q, r] = piece;
    let part = |a: f64, b: f64, c: f64| a - 2.0 * b + c;
    let x = part(p.at[0], q.at[0], r.at[0]);
    let y = part(p.at[1], q.at[1], r.at[1]);
    let w = part(p.radius, q.radius, r.radius);
    (x.hypot(y) + w.abs()) * 0.25
}
