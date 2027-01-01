//! The straight stretches a line is drawn in.
//!
//! The discs of a wide line lie far over each other, so drawing each
//! stretch with both its round ends would paint most pixels many times. A
//! wide stretch is drawn only where it is the nearest one: between its
//! two ends, straight across. What is left open at a bend is drawn there,
//! and the round ends at the ends of the line.

use super::cover::{Cover, ROW, SIDE};
use super::line::Knot;

/// Lines with a half width up to this many pixels are drawn a whole
/// stretch at a time: there is nothing to save.
const THIN: f64 = 12.0;

/// A fade over this many pixels is so gradual that it is worked out only
/// every [`APART`] pixels, and read off in between.
const WIDE: f64 = 1024.0;
const APART: usize = 8;

/// How many such places there are across a tile.
const PLACES: usize = (SIDE - 1).div_ceil(APART) + 1;

/// How far from the first pixel of a tile numbers may be for the quick
/// way of working them out.
const EXACT: f64 = 4096.0;

/// A disc of a line, in pixels: the center of the first pixel is 0, 0.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Disc {
    pub x: f64,
    pub y: f64,
    pub r: f64,
    pub s: f64,
}

impl Disc {
    /// `knot` (in the units of the tile's cell) in pixels.
    pub fn of(knot: &Knot) -> Self {
        // One pixel of rim, and half of one to the first center.
        Self {
            x: knot.at[0] + 0.5,
            y: knot.at[1] + 0.5,
            r: knot.radius,
            s: f64::from(knot.strength),
        }
    }

    fn moved(self, by: [f64; 2]) -> Self {
        Self {
            x: self.x + by[0],
            y: self.y + by[1],
            ..self
        }
    }
}

/// Half of the plane: what is at least so far along a direction.
#[derive(Clone, Copy, Debug)]
struct Half {
    dir: [f64; 2],
    least: f64,
}

impl Half {
    fn far(&self, x: f64, y: f64) -> f64 {
        self.dir[0] * x + self.dir[1] * y - self.least
    }
}

/// Over how many pixels a soft line fades where its half width is `r`.
pub(super) fn fade(r: f64, hardness: f64) -> f64 {
    r * (1.0 - hardness.min(0.98))
}

/// Two discs and all between them, or the part of that in one or two
/// halves of the plane.
#[derive(Clone, Copy, Debug)]
pub(super) struct Stamp {
    a: Disc,
    b: Disc,
    halves: [Option<Half>; 2],
}

impl Stamp {
    /// The same seen from a tile that begins at `-by`.
    pub fn moved(&self, by: [f64; 2]) -> Self {
        Self {
            a: self.a.moved(by),
            b: self.b.moved(by),
            halves: self.halves.map(|half| {
                half.map(|half| Half {
                    least: half.least + half.dir[0] * by[0] + half.dir[1] * by[1],
                    ..half
                })
            }),
        }
    }

    /// The rows of a tile it may be in, first and last.
    pub fn rows(&self) -> Option<[usize; 2]> {
        let far = SIDE as f64;
        let Self { a, b, .. } = self;
        if (a.x + a.r).max(b.x + b.r) < -1.0 || (a.x - a.r).min(b.x - b.r) > far {
            return None;
        }
        let mut top = ((a.y - a.r).min(b.y - b.r) - 0.5).max(0.0);
        let mut bottom = ((a.y + a.r).max(b.y + b.r) + 0.5).min(far - 1.0);
        for half in self.halves.iter().flatten() {
            // Where the edge of the half crosses the sides of the tile.
            let across = [0.0, far - 1.0].map(|x| half.far(x, 0.0));
            let most = across[0].max(across[1]);
            // Rows with `most + dir * y >= 0`.
            let dir = half.dir[1];
            if dir > 1e-9 {
                top = top.max(-most / dir);
            } else if dir < -1e-9 {
                bottom = bottom.min(-most / dir);
            } else if most < 0.0 {
                return None;
            }
        }
        let (top, bottom) = (top.ceil(), bottom.floor());
        // Also when a number is none.
        (top <= bottom).then_some([top as usize, bottom as usize])
    }
}

/// Which way a stretch goes.
#[derive(Clone, Copy, Debug)]
struct Way {
    dir: [f64; 2],
    /// How much further than straight across a pixel may look for the
    /// nearest point of a stretch that gets wider or thinner.
    lean: f64,
}

impl Way {
    /// `None` when one disc holds the other, or almost.
    fn of(a: &Disc, b: &Disc) -> Option<Self> {
        let (dx, dy) = (b.x - a.x, b.y - a.y);
        let length = dx.hypot(dy);
        let grow = (b.r - a.r) / length;
        (length > 1e-9 && grow.abs() < 0.9).then(|| Self {
            dir: [dx / length, dy / length],
            lean: grow.abs() / (1.0 - grow * grow).sqrt(),
        })
    }

    /// All from `disc` on.
    fn after(&self, disc: &Disc) -> Half {
        Half {
            dir: self.dir,
            least: self.dir[0] * disc.x + self.dir[1] * disc.y - 1.0 - self.lean * disc.r,
        }
    }

    /// All up to `disc`.
    fn before(&self, disc: &Disc) -> Half {
        let dir = self.dir.map(|v| -v);
        Half {
            dir,
            least: dir[0] * disc.x + dir[1] * disc.y - 1.0 - self.lean * disc.r,
        }
    }

    /// Whether going on `next` way leaves a gap a pixel wide at the rim
    /// of a disc of half width `r`.
    fn turns(&self, next: &Self, r: f64) -> bool {
        let cross = self.dir[0] * next.dir[1] - self.dir[1] * next.dir[0];
        let along = self.dir[0] * next.dir[0] + self.dir[1] * next.dir[1];
        along <= 0.0 || cross.abs() * r > 1.5
    }
}

/// A line as it goes on, stretch by stretch.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Chain {
    last: Option<Disc>,
    /// Something of it is drawn.
    begun: bool,
    /// The last stretch ends straight across, and this is its way.
    cut: Option<Way>,
}

impl Chain {
    /// Goes on to `next`; `draw` gets what has to be drawn for it.
    pub fn to(&mut self, next: Disc, draw: &mut impl FnMut(Stamp)) {
        let Some(last) = self.last else {
            self.last = Some(next);
            return;
        };
        if last == next {
            return;
        }
        let way = Way::of(&last, &next);
        if let (Some(cut), Some(way)) = (&self.cut, &way)
            && cut.turns(way, last.r)
        {
            draw(Stamp {
                a: last,
                b: last,
                halves: [Some(cut.after(&last)), Some(way.before(&last))],
            });
        }
        // All of the last disc behind its middle is drawn already.
        let after = way.filter(|_| self.begun && last.r > THIN);
        let cut = way.filter(|_| next.r > THIN);
        draw(Stamp {
            a: last,
            b: next,
            halves: [
                after.map(|way| way.after(&last)),
                cut.map(|way| way.before(&next)),
            ],
        });
        *self = Self {
            last: Some(next),
            begun: true,
            cut,
        };
    }

    /// Goes on at `next` without a mark: nothing up to there shows.
    pub fn jump(&mut self, next: Disc) {
        *self = Self {
            last: Some(next),
            begun: true,
            cut: None,
        };
    }

    /// The line ends where it is: its round end, or all of a dot.
    pub fn end(&self, draw: &mut impl FnMut(Stamp)) {
        let Some(last) = self.last else {
            return;
        };
        if self.begun && self.cut.is_none() {
            return;
        }
        draw(Stamp {
            a: last,
            b: last,
            halves: [self.cut.map(|way| way.after(&last)), None],
        });
    }
}

/// Two discs and all between them, looked at row by row.
struct Hull {
    discs: [Disc; 2],
    /// The straight sides, each from the first disc's rim to the
    /// second's; none when one disc holds the other.
    sides: Option<[[[f64; 2]; 2]; 2]>,
}

impl Hull {
    fn new(discs: [Disc; 2]) -> Self {
        let [a, b] = discs;
        let (dx, dy) = (b.x - a.x, b.y - a.y);
        let far = dx.hypot(dy);
        let sides = (far > (a.r - b.r).abs() && far > 1e-9).then(|| {
            let (ux, uy) = (dx / far, dy / far);
            let cos = (a.r - b.r) / far;
            let sin = (1.0 - cos * cos).max(0.0).sqrt();
            [1.0, -1.0].map(|side| {
                let (nx, ny) = (ux * cos - uy * sin * side, uy * cos + ux * sin * side);
                discs.map(|disc| [disc.x + nx * disc.r, disc.y + ny * disc.r])
            })
        });
        Self { discs, sides }
    }

    /// From where to where the row `y` is inside.
    fn row(&self, y: f64) -> Option<(f64, f64)> {
        let (mut from, mut to) = (f64::INFINITY, f64::NEG_INFINITY);
        let mut see = |x: f64| {
            from = from.min(x);
            to = to.max(x);
        };
        for disc in &self.discs {
            let square = disc.r * disc.r - (y - disc.y) * (y - disc.y);
            if disc.r > 0.0 && square >= 0.0 {
                let half = square.sqrt();
                see(disc.x - half);
                see(disc.x + half);
            }
        }
        for [p, q] in self.sides.iter().flatten() {
            let (low, high) = if p[1] <= q[1] { (p, q) } else { (q, p) };
            if y >= low[1] && y <= high[1] && high[1] > low[1] {
                see(low[0] + (y - low[1]) * (high[0] - low[0]) / (high[1] - low[1]));
            }
        }
        (from <= to).then_some((from, to))
    }
}

/// How the coverage goes along a stretch.
#[derive(Clone, Copy)]
struct Slope {
    a: Disc,
    dir: [f64; 2],
    length: f64,
    /// How much wider it gets with each pixel.
    grow: f64,
    lean: f64,
    /// Where its largest disc is, when that is all of it.
    single: Option<f64>,
    /// How much stronger it gets with each pixel.
    gain: f64,
    hardness: Option<f64>,
}

impl Slope {
    fn new(a: Disc, b: Disc, hardness: Option<f64>) -> Self {
        let (dx, dy) = (b.x - a.x, b.y - a.y);
        let length = dx.hypot(dy);
        let some = length > 1e-9;
        let dir = if some {
            [dx / length, dy / length]
        } else {
            [1.0, 0.0]
        };
        let per = |v: f64| if some { v / length } else { 0.0 };
        let grow = per(b.r - a.r);
        // One disc holds the other: the larger one is the whole shape.
        let single = (!some || grow.abs() >= 1.0).then_some(if b.r > a.r { length } else { 0.0 });
        let lean = match single {
            Some(_) => 0.0,
            None => grow / (1.0 - grow * grow).sqrt(),
        };
        Self {
            a,
            dir,
            length,
            grow,
            lean,
            single,
            gain: per(b.s - a.s),
            hardness,
        }
    }

    /// Whether single precision is enough for it.
    fn is_near(&self) -> bool {
        let Disc { x, y, r, .. } = self.a;
        let far = x.abs().max(y.abs()) + self.length;
        far < EXACT && r + (self.grow * self.length).abs() < EXACT
    }

    /// The pixels `px` of the row `y`, the first one at `x`.
    fn exact(&self, x: usize, y: f64, px: &mut [f32]) {
        for (step, px) in px.iter_mut().enumerate() {
            *px = px.max(self.at((x + step) as f64, y));
        }
    }

    /// The pixel at `x`, `y`.
    #[inline]
    fn at(&self, x: f64, y: f64) -> f32 {
        let [ux, uy] = self.dir;
        let (qx, qy) = (x - self.a.x, y - self.a.y);
        let on = qx * ux + qy * uy;
        let off = (qy * ux - qx * uy).abs();
        let u = self
            .single
            .unwrap_or_else(|| (on + self.lean * off).clamp(0.0, self.length));
        let r = self.a.r + self.grow * u;
        let far = ((on - u) * (on - u) + off * off).sqrt();
        let covered = match self.hardness {
            None => (ramp(far - r) - ramp(far + r)).max(0.0),
            Some(hardness) => soft(far, r, hardness),
        };
        (covered * (self.a.s + self.gain * u)) as f32
    }

    /// The same, several at a time in single precision.
    fn quick(&self, x: usize, y: f64, px: &mut [f32]) {
        const AT_ONCE: usize = 8;
        let first = (x as f64 - self.a.x) as f32;
        let (whole, rest) = px.as_chunks_mut::<AT_ONCE>();
        let row = (y - self.a.y) as f32;
        let mut at = first;
        for px in whole {
            let covered = self.covered(at, row);
            for (px, covered) in px.iter_mut().zip(covered) {
                *px = most(*px, covered);
            }
            at += AT_ONCE as f32;
        }
        if !rest.is_empty() {
            let covered = self.covered(at, row);
            for (px, covered) in rest.iter_mut().zip(covered) {
                *px = most(*px, covered);
            }
        }
    }

    #[inline(always)]
    fn covered(&self, at: f32, qy: f32) -> [f32; 8] {
        let [ux, uy] = self.dir.map(|v| v as f32);
        let (lean, length) = (self.lean as f32, self.length as f32);
        let (low, high) = match self.single {
            Some(u) => (u as f32, u as f32),
            None => (0.0, length),
        };
        let (r0, grow) = (self.a.r as f32, self.grow as f32);
        let (s0, gain) = (self.a.s as f32, self.gain as f32);
        let steps = [0.0_f32, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0];
        let place = |step: f32| {
            let qx = at + step;
            let on = qx * ux + qy * uy;
            let off = (qy * ux - qx * uy).abs();
            let u = most(low, least(on + lean * off, high));
            let far = ((on - u) * (on - u) + off * off).sqrt();
            (far, r0 + grow * u, s0 + gain * u)
        };
        match self.hardness {
            None => steps.map(|step| {
                let (far, r, s) = place(step);
                let ramp = |far: f32| most(0.0, least(0.5 - far, 1.0));
                most(ramp(far - r) - ramp(far + r), 0.0) * s
            }),
            Some(hardness) => {
                let share = hardness.min(0.98) as f32;
                steps.map(|step| {
                    let (far, r, s) = place(step);
                    let r = most(r, 1e-3);
                    let inner = share * r;
                    let fade = r - inner;
                    let sum = |s: f32| {
                        let u = s.abs();
                        let v = most(0.0, least((u - inner) / fade, 1.0));
                        let faded = fade * (v - v * v * v + 0.5 * v * v * v * v);
                        (least(u, inner) + faded).copysign(s)
                    };
                    most(0.0, least(sum(far + 0.5) - sum(far - 0.5), 1.0)) * s
                })
            }
        }
    }
}

/// The smaller one, in one step of the processor.
#[inline(always)]
fn least(a: f32, b: f32) -> f32 {
    if a < b { a } else { b }
}

#[inline(always)]
fn most(a: f32, b: f32) -> f32 {
    if a > b { a } else { b }
}

/// How much of the pixel is within the rim `far` pixels away.
#[inline]
fn ramp(far: f64) -> f64 {
    (0.5 - far).clamp(0.0, 1.0)
}

/// The fade of a soft line `far` from its middle where its half width is
/// `r`, over one pixel.
fn soft(far: f64, r: f64, hardness: f64) -> f64 {
    let r = r.max(1e-3);
    let inner = hardness.min(0.98) * r;
    let fade = r - inner;
    let sum = |s: f64| {
        let u = s.abs();
        let v = ((u - inner) / fade).clamp(0.0, 1.0);
        let faded = fade * (v - v * v * v + 0.5 * v * v * v * v);
        u.min(inner).copysign(s) + faded.copysign(s)
    };
    (sum(far + 0.5) - sum(far - 0.5)).clamp(0.0, 1.0)
}

/// Where all of a stretch is full ink: only one of an even strength has
/// that.
fn full(a: Disc, b: Disc, hardness: Option<f64>) -> Option<Hull> {
    if (a.s - b.s).abs() >= 1e-6 {
        return None;
    }
    let share = hardness.map_or(1.0, |h| h.min(0.98));
    let shrunk = |disc: Disc| Disc {
        r: disc.r * share - 0.5,
        ..disc
    };
    let (sa, sb) = (shrunk(a), shrunk(b));
    // A line that thins out is full up to where it is as thin as the rim.
    let cut = |from: Disc, to: Disc| {
        let t = from.r / (from.r - to.r);
        Disc {
            x: from.x + (to.x - from.x) * t,
            y: from.y + (to.y - from.y) * t,
            r: 0.0,
            s: from.s,
        }
    };
    let discs = match (sa.r > 0.0, sb.r > 0.0) {
        (true, true) => [sa, sb],
        (true, false) => [sa, cut(sa, sb)],
        (false, true) => [cut(sb, sa), sb],
        (false, false) => return None,
    };
    Some(Hull::new(discs))
}

impl Cover {
    /// Draws all of `stamps`, those of a soft line; `true` when there is
    /// anything of them. Where the line is far larger than a tile this
    /// takes no longer than where it is not.
    pub(super) fn stamps(&mut self, stamps: &[Stamp], hardness: f64) -> bool {
        let wide = |stamp: &Stamp| fade(stamp.a.r.min(stamp.b.r), hardness) >= WIDE;
        if !stamps.iter().all(wide) {
            let mut any = false;
            for stamp in stamps {
                any |= self.stamp(stamp, Some(hardness));
            }
            return any;
        }
        let mut places = [[0.0_f32; PLACES]; PLACES];
        for stamp in stamps {
            let slope = Slope::new(stamp.a, stamp.b, Some(hardness));
            for (row, places) in places.iter_mut().enumerate() {
                let y = (row * APART) as f64;
                for (column, place) in places.iter_mut().enumerate() {
                    let x = (column * APART) as f64;
                    if (stamp.halves.iter().flatten()).all(|half| half.far(x, y) >= 0.0) {
                        *place = most(*place, slope.at(x, y));
                    }
                }
            }
        }
        if places.iter().flatten().all(|place| *place <= 0.0) {
            return false;
        }
        for row in 0..SIDE {
            let (at, down) = (row / APART, (row % APART) as f32 / APART as f32);
            let (above, below) = (&places[at], &places[at + 1]);
            let line = &mut self.px[row * ROW..row * ROW + SIDE];
            for (column, px) in line.chunks_mut(APART).enumerate() {
                let side = |at: usize| above[at] + (below[at] - above[at]) * down;
                let (from, to) = (side(column), side(column + 1));
                for (step, px) in px.iter_mut().enumerate() {
                    *px = most(*px, from + (to - from) * (step as f32 / APART as f32));
                }
            }
            self.mark_row(row);
        }
        true
    }

    /// Draws `stamp`; `true` when there is anything of it.
    pub(super) fn stamp(&mut self, stamp: &Stamp, hardness: Option<f64>) -> bool {
        let Some([top, bottom]) = stamp.rows() else {
            return false;
        };
        let Stamp { a, b, halves } = *stamp;
        let grown = |disc: Disc| Disc {
            r: disc.r + 0.5,
            ..disc
        };
        let outer = Hull::new([grown(a), grown(b)]);
        let inner = full(a, b, hardness);
        let slope = Slope::new(a, b, hardness);
        let near = slope.is_near();
        let strength = a.s as f32;
        let mut any = false;
        for row in top..=bottom {
            let y = row as f64;
            let Some((mut from, mut to)) = outer.row(y) else {
                continue;
            };
            for half in halves.iter().flatten() {
                let [dx, dy] = half.dir;
                let left = half.least - dy * y;
                if dx > 1e-9 {
                    from = from.max(left / dx);
                } else if dx < -1e-9 {
                    to = to.min(left / dx);
                } else if left > 0.0 {
                    to = f64::NEG_INFINITY;
                }
            }
            let from = from.ceil().max(0.0);
            let to = to.floor().min(SIDE as f64 - 1.0);
            if from > to || from.is_nan() || to.is_nan() {
                continue;
            }
            let (from, to) = (from as usize, to as usize + 1);
            self.mark(row, from, to);
            any = true;
            // The part of the row inside, first and last.
            let (fill_from, fill_to) = inner
                .as_ref()
                .and_then(|hull| hull.row(y))
                .map(|(from_in, to_in)| {
                    let from_in = from_in.ceil().clamp(from as f64, to as f64) as usize;
                    let to_in = (to_in.floor() + 1.0).clamp(from as f64, to as f64) as usize;
                    (from_in, to_in)
                })
                .filter(|(from_in, to_in)| from_in < to_in)
                .unwrap_or((to, to));
            let line = &mut self.px[row * ROW..row * ROW + SIDE];
            for px in &mut line[fill_from..fill_to] {
                *px = most(*px, strength);
            }
            for (from, to) in [(from, fill_from), (fill_to, to)] {
                if from >= to {
                    continue;
                }
                let px = &mut line[from..to];
                if near {
                    slope.quick(from, y, px);
                } else {
                    slope.exact(from, y, px);
                }
            }
        }
        any
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What the discs `way` cover, each stretch cut to where it counts, or
    /// all of each.
    fn drawn(way: &[Disc], hardness: Option<f64>, whole: bool) -> Cover {
        let mut cover = Cover::default();
        let mut chain = Chain::default();
        let mut draw = |stamp: Stamp| {
            cover.stamp(
                &Stamp {
                    halves: if whole { [None; 2] } else { stamp.halves },
                    ..stamp
                },
                hardness,
            );
        };
        for disc in way {
            chain.to(*disc, &mut draw);
        }
        chain.end(&mut draw);
        cover
    }

    #[test]
    fn a_wide_fade_is_as_smooth_as_if_each_pixel_was_looked_at() {
        let disc = |x: f64, y: f64, r: f64, s: f64| Disc { x, y, r, s };
        for (name, far) in [("near", 0.0), ("beside", 1500.0), ("at the rim", 2600.0)] {
            let way: Vec<Disc> = (0..40)
                .map(|at| {
                    let t = f64::from(at) * 0.1;
                    let (x, y) = (far + 900.0 * t.cos(), 250.0 + 700.0 * t.sin());
                    disc(x, y, 2600.0 + 90.0 * t, 1.0 - 0.05 * t)
                })
                .collect();
            for hardness in [0.0, 0.5] {
                let one_by_one = drawn(&way, Some(hardness), false);
                let mut stamps = Vec::new();
                let mut chain = Chain::default();
                for disc in &way {
                    chain.to(*disc, &mut |stamp| stamps.push(stamp));
                }
                chain.end(&mut |stamp| stamps.push(stamp));
                let mut cover = Cover::default();
                assert!(cover.stamps(&stamps, hardness));
                let worst = (cover.px.iter().zip(&one_by_one.px))
                    .map(|(a, b)| (a - b).abs())
                    .fold(0.0, f32::max);
                assert!(worst < 0.005, "{name} {hardness}: {worst}");
            }
        }
    }

    #[test]
    fn a_wide_line_cut_into_slabs_covers_what_all_its_discs_do() {
        let disc = |x: f64, y: f64, r: f64, s: f64| Disc { x, y, r, s };
        // A slow turn, a sharp one back, wider and thinner, and one that
        // gets stronger on its way.
        let turn: Vec<Disc> = (0..60)
            .map(|at| {
                let t = f64::from(at) * 0.05;
                disc(250.0 + 150.0 * t.cos(), 250.0 + 120.0 * t.sin(), 70.0, 1.0)
            })
            .collect();
        let sharp = vec![
            disc(60.0, 60.0, 40.0, 1.0),
            disc(300.0, 80.0, 40.0, 1.0),
            disc(120.0, 90.0, 40.0, 1.0),
            disc(130.0, 330.0, 40.0, 1.0),
            disc(130.0, 260.0, 40.0, 1.0),
        ];
        let swell: Vec<Disc> = (0..50)
            .map(|at| {
                let t = f64::from(at);
                disc(-40.0 + t * 12.0, 200.0 + t * 2.0, 4.0 + t * 1.6, 1.0)
            })
            .collect();
        let strong: Vec<Disc> = (0..40)
            .map(|at| {
                let t = f64::from(at);
                disc(20.0 + t * 11.0, 400.0 - t * 7.0, 60.0, 0.2 + t * 0.02)
            })
            .collect();
        // A pixel is as strong as the line is at its nearest point, not at
        // the strongest one within reach: that is up to a tenth here.
        for (name, way, most) in [
            ("turn", turn, 0.012),
            ("sharp", sharp, 0.012),
            ("swell", swell, 0.012),
            ("strong", strong, 0.1),
            ("dot", vec![disc(200.0, 200.0, 90.0, 0.7)], 0.0),
        ] {
            for hardness in [None, Some(0.0), Some(0.6)] {
                let cut = drawn(&way, hardness, false);
                let whole = drawn(&way, hardness, true);
                let worst = cut
                    .px
                    .iter()
                    .zip(&whole.px)
                    .map(|(a, b)| (a - b).abs())
                    .fold(0.0, f32::max);
                assert!(worst <= most, "{name} {hardness:?}: {worst}");
            }
        }
    }

    #[test]
    fn the_quick_way_is_as_good_as_the_exact_one() {
        for hardness in [None, Some(0.0), Some(0.9)] {
            let a = Disc {
                x: 30.3,
                y: -900.7,
                r: 1100.0,
                s: 0.4,
            };
            let b = Disc {
                x: 80.1,
                y: -880.2,
                r: 1090.0,
                s: 0.9,
            };
            let slope = Slope::new(a, b, hardness);
            assert!(slope.is_near());
            for row in [0.0, 100.0, 200.0, 220.0] {
                let mut quick = [0.0; SIDE];
                let mut exact = [0.0; SIDE];
                slope.quick(0, row, &mut quick);
                slope.exact(0, row, &mut exact);
                for (quick, exact) in quick.iter().zip(&exact) {
                    assert!((quick - exact).abs() < 0.002, "{quick} {exact}");
                }
            }
        }
    }
}
