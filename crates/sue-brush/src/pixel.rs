//! # Pixel tips
//!
//! The tips of pixel art: a square or a round one, whole pixels wide,
//! that only ever covers whole pixels. Every dab of a stroke is the same
//! shape wherever the pen is between two pixels, and a line steps from
//! pixel to pixel as evenly as it can.
//!
//! The pen's path crosses the lines through the middles of the pixel
//! columns and rows; at each crossing the nearest pixel is taken. Where
//! the path runs more across than down the columns count, else the rows;
//! a crossing of the other kind counts only where the line would have a
//! hole without it. That is the line Bresenham's rule draws wherever the
//! path is straight, two pixels in a row are always neighbors, and it
//! depends only on where the path goes, not on how fast the pen was or
//! how many samples it sent along it.
//!
//! "Pixel-perfect" leaves out the corner of every L: a pixel that has the
//! one before it beside it and the one after it above or below it, or the
//! other way round. The newest pixel is held back until the one after it
//! is known, so what is laid down for good never has a corner.

pub mod dither;
pub mod shades;

use std::sync::Arc;

use sue_model::BrushPreset;
use sue_model::brush::{BrushRegistry, param};

use crate::input::StrokePoint;
use crate::pixel::dither::DitherMix;
use crate::raster::{PixelRect, Shape};

/// The preset field that holds the tip's shape: `square` or `round`.
const TIP: &str = "pixel.tip";
/// The preset field that is there when the corners are left out.
const PERFECT: &str = "pixel.perfect";
/// The preset field of its dithering: the mix, and where in the pattern
/// the layer's first pixel lies.
const DITHER: &str = "pixel.dither";

/// Within this of the edge between two pixels a place counts as on it,
/// and it belongs to the right or the lower one: a line that runs exactly
/// between two pixels takes the same one of them all the way, whatever
/// the last bits of its numbers say.
const EDGE: f64 = 1.0 / 1024.0;

/// The widest a pixel tip gets.
const WIDEST: f32 = 4096.0;

/// The shape of a pixel tip.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum PixelShape {
    /// A square.
    #[default]
    Square,
    /// The circle pixel artists draw at that size.
    Round,
}

impl PixelShape {
    /// Its name in a preset.
    const fn id(self) -> &'static str {
        match self {
            Self::Square => "square",
            Self::Round => "round",
        }
    }
}

/// A tip that covers whole pixels only.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct PixelTip {
    /// Its shape.
    pub shape: PixelShape,
    /// Lines 1 pixel wide leave out the corner of every L.
    pub perfect: bool,
    /// It lays a pattern fixed to the picture's pixels.
    pub dither: Option<DitherMix>,
    /// It takes the colors under it one step on through the open color
    /// set ([`shades`]) and lays none of its own.
    pub shade: bool,
    /// Where in that pattern the layer's first pixel lies
    /// ([`Self::place`]).
    pub origin: [u8; 2],
}

impl PixelTip {
    /// The pixel tip of `preset`, when it has one.
    #[must_use]
    pub fn of(preset: &BrushPreset) -> Option<Self> {
        let shape = match preset.extra(TIP)? {
            b"round" => PixelShape::Round,
            _ => PixelShape::Square,
        };
        let text = preset.extra(DITHER).map(String::from_utf8_lossy);
        let (dither, origin) = text.as_deref().and_then(dither_of).unzip();
        Some(Self {
            shape,
            perfect: preset.extra(PERFECT).is_some(),
            dither,
            origin: origin.unwrap_or_default(),
            shade: preset.extra(SHADE).is_some(),
        })
    }

    /// Gives `preset` the pixel tip `tip`, or takes it away.
    pub fn write_to(tip: Option<Self>, preset: &mut BrushPreset) {
        preset.extra.retain(|(key, _)| !Self::keeps(key));
        let Some(tip) = tip else {
            return;
        };
        preset
            .extra
            .push((TIP.to_owned(), tip.shape.id().as_bytes().to_vec()));
        if tip.perfect {
            preset.extra.push((PERFECT.to_owned(), vec![1]));
        }
        if tip.shade {
            preset.extra.push((SHADE.to_owned(), vec![1]));
        }
        if let Some(mix) = tip.dither {
            let text = format!("{} {} {}", mix.to_text(), tip.origin[0], tip.origin[1]);
            preset.extra.push((DITHER.to_owned(), text.into_bytes()));
        }
    }

    /// Lays the pattern of `preset`'s pixel tip, when it has one, where
    /// the picture has it, for a layer whose first pixel is pixel `at` of
    /// the picture. Without `both` the pixels between stay as they are: a
    /// mask has no second color.
    pub fn place(preset: &mut BrushPreset, at: [i64; 2], both: bool) {
        let Some(mut tip) = Self::of(preset) else {
            return;
        };
        let Some(mix) = &mut tip.dither else {
            return;
        };
        mix.both &= both;
        tip.origin = at.map(|v| v.rem_euclid(dither::WIDE) as u8);
        Self::write_to(Some(tip), preset);
    }

    /// `true` for a preset that lays one color, as every other brush.
    pub(crate) fn lays_ink(preset: &BrushPreset) -> bool {
        !Self::lays_both(preset) && !Self::of(preset).is_some_and(|tip| tip.shade)
    }

    /// `true` when it lays two colors.
    pub(crate) fn lays_both(preset: &BrushPreset) -> bool {
        !preset.erase && Self::of(preset).is_some_and(|tip| tip.dither.is_some_and(|mix| mix.both))
    }

    /// `true` for the preset fields a pixel tip is kept in.
    #[must_use]
    pub fn keeps(key: &str) -> bool {
        matches!(key, TIP | PERFECT | DITHER | SHADE)
    }

    /// Its pixels at `size`, row by row.
    #[must_use]
    pub fn pixels(self, size: f32) -> PixelMask {
        PixelMask::new(self.shape, whole(size))
    }

    /// The place nearest to `at` where a tip of `size` sits right on its
    /// pixels: a straight line between two such places steps evenly.
    #[must_use]
    pub fn middle(size: f32, at: [f32; 2]) -> [f32; 2] {
        let even = whole(size) % 2 == 0;
        cell(at.map(f64::from), even).map(|c| c as f32 + if even { 1.0 } else { 0.5 })
    }

    /// The first column and row of every dab that a stroke of `size`
    /// through `points` lays, in order.
    #[must_use]
    pub fn trace(self, size: f32, points: &[[f32; 2]]) -> Vec<[i32; 2]> {
        let mut line = PixelLine::with(self, whole(size));
        let mut dabs = Vec::new();
        for point in points {
            line.go_to(point.map(f64::from), &mut dabs);
        }
        line.close(&mut dabs);
        let mut out: Vec<[i32; 2]> = dabs.iter().map(|dab| dab.at).collect();
        out.dedup();
        out
    }

    /// The first column and row of the dab that `size` lays with the pen
    /// at `at`: the whole pixels nearest to a tip centered there.
    #[must_use]
    pub fn corner(size: f32, at: [f32; 2]) -> [i32; 2] {
        let n = whole(size);
        cell(at.map(f64::from), n % 2 == 0).map(|c| c - (n - 1) / 2)
    }
}

/// The preset field that is there when it shades.
const SHADE: &str = "pixel.shade";

/// Reads the field [`DITHER`].
fn dither_of(text: &str) -> Option<(DitherMix, [u8; 2])> {
    let (rest, y) = text.rsplit_once(' ')?;
    let (mix, x) = rest.rsplit_once(' ')?;
    Some((
        DitherMix::from_text(mix)?,
        [x.parse().ok()?, y.parse().ok()?],
    ))
}

/// How many pixels wide a tip of `size` is.
fn whole(size: f32) -> i32 {
    if size.is_finite() {
        size.round().clamp(1.0, WIDEST) as i32
    } else {
        1
    }
}

/// The pixel a tip centered at `at` is counted from: the one under the
/// pen for a tip of an odd size, the one up and left of the nearest
/// corner for an even one.
fn cell(at: [f64; 2], even: bool) -> [i32; 2] {
    let back = if even { 0.5 } else { 0.0 };
    at.map(|v| pixel(v - back))
}

/// The pixel place `v` of a path is in.
fn pixel(v: f64) -> i32 {
    (v + EDGE).floor().clamp(-1.0e9, 1.0e9) as i32
}

/// `true` when two pixels touch, at a side or a corner, or are the same.
fn touch(a: [i32; 2], b: [i32; 2]) -> bool {
    a[0].abs_diff(b[0]) <= 1 && a[1].abs_diff(b[1]) <= 1
}

/// The ellipse that fills `size` pixels, as pixel artists draw it: for
/// each row how many pixels it leaves free on either side.
///
/// It is made of the pixels whose middles lie in the ellipse, with the
/// corners taken off its edge that a line through its outermost pixels
/// would double. It is the same mirrored and turned on its side.
#[must_use]
pub fn ellipse_rows(size: [i32; 2]) -> Vec<i32> {
    let [w, h] = size.map(|v| v.max(1));
    let count = ((h + 1) / 2) as usize;
    let even = h % 2 == 0;
    // Down to its middle.
    let mut rows = if w.min(h) <= 2 {
        vec![0; count]
    } else if [w, h] == [3, 3] {
        // Three across, the circle is a plus.
        vec![1, 0]
    } else {
        let (a, b) = (i128::from(w), i128::from(h));
        // In half pixels from its center.
        let within = |x: i32, y: usize| {
            let (dx, dy) = (2 * i128::from(x) + 1 - a, 2 * y as i128 + 1 - b);
            dx * dx * b * b + dy * dy * a * a <= a * a * b * b
        };
        // Each row starts at most where the one above it does.
        let mut left = (w - 1) / 2;
        let mut rows: Vec<i32> = (0..count)
            .map(|y| {
                while left > 0 && within(left - 1, y) {
                    left -= 1;
                }
                left
            })
            .collect();
        rows[count - 1] = 0;
        // A tip two pixels wide and more than one long has no corner to
        // spare: what follows it goes out instead. Likewise at the sides.
        let top = rows[0];
        if w - 2 * top == 2 {
            for left in rows[1..].iter_mut().take_while(|left| **left == top) {
                *left -= 1;
            }
        }
        if even {
            rows[count - 2] = rows[count - 2].min(1);
        }
        rows
    };
    if w.min(h) > 2 {
        for y in 0..count - 1 {
            let corner = rows[y + 1] == rows[y] && w - 2 * rows[y] > 2;
            if corner && (y == 0 || rows[y - 1] > rows[y] + 1) {
                rows[y] += 1;
            }
        }
    }
    rows.extend_from_within(..count - usize::from(!even));
    rows[count..].reverse();
    rows
}

/// The pixels of a tip: for each row the columns `from..to` it covers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PixelMask {
    rows: Vec<(i32, i32)>,
}

impl PixelMask {
    fn new(shape: PixelShape, n: i32) -> Self {
        let rows = match shape {
            PixelShape::Square => vec![(0, n); n as usize],
            PixelShape::Round => ellipse_rows([n, n])
                .into_iter()
                .map(|left| (left, n - left))
                .collect(),
        };
        Self { rows }
    }

    /// How many pixels wide and high it is.
    #[must_use]
    pub fn size(&self) -> i32 {
        self.rows.len() as i32
    }

    /// The columns `from..to` of row `y`, when it has that row.
    #[must_use]
    pub fn row(&self, y: i32) -> Option<(i32, i32)> {
        usize::try_from(y)
            .ok()
            .and_then(|y| self.rows.get(y))
            .copied()
    }

    /// Every pixel as `by` by `by` of them.
    fn larger(&self, by: i32) -> Self {
        Self {
            rows: self
                .rows
                .iter()
                .flat_map(|&(from, to)| {
                    std::iter::repeat_n((from * by, to * by), by.max(1) as usize)
                })
                .collect(),
        }
    }
}

/// Which pixels of a dab are laid.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    /// All of them.
    Whole,
    /// The ones left of the dab before it, which lies `.0` from it, and
    /// the rows that dab does not reach.
    Left([i32; 2]),
    /// The ones right of it.
    Right([i32; 2]),
}

/// One dab of a pixel tip, or the part of it that the dab before it left
/// open: a big tip that moves by a pixel lays a pixel's worth.
#[derive(Clone, Debug, PartialEq)]
pub struct PixelDab {
    at: [i32; 2],
    mask: Arc<PixelMask>,
    strength: f32,
    part: Part,
    dots: Option<Dots>,
}

/// Which pixels of a dithered dab are laid.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Dots {
    mix: DitherMix,
    origin: [u8; 2],
    /// How many times as large it is painted.
    by: i32,
    /// Those between instead.
    between: bool,
}

impl Dots {
    fn has(&self, [x, y]: [f32; 2]) -> bool {
        let at = [(x, self.origin[0]), (y, self.origin[1])].map(|(v, origin)| {
            (v.floor() as i64).div_euclid(i64::from(self.by)) + i64::from(origin)
        });
        self.mix.takes(at) != self.between
    }
}

impl PixelDab {
    /// The pixels that a dithered dab leaves open.
    #[must_use]
    pub(crate) fn between(&self) -> Self {
        let mut dab = self.clone();
        if let Some(dots) = &mut dab.dots {
            dots.between = !dots.between;
        }
        dab
    }

    /// About how many pixels laying it takes.
    #[must_use]
    pub fn cost(&self) -> u64 {
        let n = self.mask.size().unsigned_abs();
        match self.part {
            Part::Whole => u64::from(n) * u64::from(n),
            Part::Left(_) | Part::Right(_) => u64::from(n),
        }
    }
}

impl Shape for PixelDab {
    fn bounds(&self) -> PixelRect {
        let n = self.mask.size();
        PixelRect {
            x0: self.at[0],
            y0: self.at[1],
            x1: self.at[0].saturating_add(n),
            y1: self.at[1].saturating_add(n),
        }
    }

    fn span(&self, y: f32) -> Option<(f32, f32)> {
        let row = y.floor() as i32 - self.at[1];
        let (mut from, mut to) = self.mask.row(row)?;
        // The dab before, in this one's columns.
        let laid = |before: [i32; 2]| {
            self.mask
                .row(row - before[1])
                .map(|(l, r)| (l + before[0], r + before[0]))
        };
        match self.part {
            Part::Whole => {}
            Part::Left(before) => {
                if let Some((left, _)) = laid(before) {
                    to = to.min(left);
                }
            }
            Part::Right(before) => from = from.max(laid(before)?.1),
        }
        (from < to).then(|| {
            (
                (self.at[0] + from) as f32 + 0.5,
                (self.at[0] + to) as f32 - 0.5,
            )
        })
    }

    fn coverage(&self, [x, y]: [f32; 2]) -> f32 {
        match self.span(y) {
            Some((from, to))
                if from <= x && x <= to && self.dots.is_none_or(|dots| dots.has([x, y])) =>
            {
                self.strength
            }
            _ => 0.0,
        }
    }

    fn even(&self, _: f32, _: f32, _: f32) -> Option<f32> {
        // The span holds just the pixels it lays.
        self.dots.is_none().then_some(self.strength)
    }
}

/// A copy of a stroke that keeps pixels on pixels: mirrored, turned by
/// quarters and moved (a symmetry ruler's).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Turned {
    /// `x' = m[0] x + m[1] y + m[4]`, `y' = m[2] x + m[3] y + m[5]`.
    m: [f64; 6],
}

impl Turned {
    /// The copy `m` makes, when it is one of those and not the stroke
    /// itself.
    fn of(m: [f32; 6]) -> Option<Self> {
        let unit = |v: f32| (v - v.round()).abs() < 1.0e-4 && v.abs() < 1.5;
        if !m[..4].iter().all(|&v| unit(v)) || !m[4..].iter().all(|v| v.is_finite()) {
            return None;
        }
        let [a, b, c, d] = [m[0], m[1], m[2], m[3]].map(|v| f64::from(v.round()));
        let straight = b == 0.0 && c == 0.0 && a != 0.0 && d != 0.0;
        let quarter = a == 0.0 && d == 0.0 && b != 0.0 && c != 0.0;
        let same = straight && a > 0.0 && d > 0.0;
        ((straight || quarter) && !same).then(|| Self {
            m: [a, b, c, d, f64::from(m[4]), f64::from(m[5])],
        })
    }

    /// Where a point of the copy is in the stroke it is a copy of.
    fn back(&self, [x, y]: [f64; 2]) -> [f64; 2] {
        let [a, b, c, d, e, f] = self.m;
        let (x, y) = (x - e, y - f);
        [a * x + c * y, b * x + d * y]
    }

    /// Where the dab `n` pixels wide at `at` lies in the copy.
    fn dab(&self, at: [i32; 2], n: i32) -> [i32; 2] {
        let [a, b, c, d, e, f] = self.m;
        let side = |x: f64, y: f64, by: f64| {
            let by = by.round() as i32;
            let (way, from) = if x == 0.0 { (y, at[1]) } else { (x, at[0]) };
            if way > 0.0 { from + by } else { by - from - n }
        };
        [side(a, b, e), side(c, d, f)]
    }
}

/// One pixel of the line: what the dab there is like.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Spot {
    cell: [i32; 2],
    size: i32,
    strength: f32,
}

/// `true` when `b` is the corner of an L from `a` to `c`.
fn corner(a: [i32; 2], b: [i32; 2], c: [i32; 2]) -> bool {
    let beside = |p: [i32; 2], q: [i32; 2]| (p[0] - q[0]).abs() + (p[1] - q[1]).abs() == 1;
    beside(a, b) && beside(b, c) && a[0] != c[0] && a[1] != c[1]
}

/// A stroke of a pixel tip: stroke points in, dabs out.
#[derive(Clone, Debug)]
pub struct PixelLine {
    tip: PixelTip,
    /// The stroke's opacity, laid once at the merge; a point carries its
    /// own as a share of it.
    opacity: f32,
    /// Counted for a tip of an even size.
    even: bool,
    turned: Option<Turned>,
    /// How many times as large it is painted.
    by: i32,
    /// The path's last point, and whether it came there more down (or
    /// up) than across.
    at: Option<[f64; 2]>,
    down: bool,
    /// The tip there.
    now: (i32, f32),
    /// The pixel laid last, and the newest one, held back until the one
    /// after it is known.
    before: Option<Spot>,
    held: Option<Spot>,
    /// A crossing that counts only if the next pixel leaves a hole.
    between: Option<Spot>,
    /// The dab laid last: its first pixel and what it was like.
    laid: Option<([i32; 2], Spot)>,
    mask: Arc<PixelMask>,
}

impl PixelLine {
    /// A stroke of `preset`, when it has a pixel tip. `copy` is where a
    /// symmetry ruler puts it.
    #[must_use]
    pub fn new(
        preset: &BrushPreset,
        registry: &BrushRegistry,
        copy: Option<[f32; 6]>,
    ) -> Option<Self> {
        let tip = PixelTip::of(preset)?;
        let value = |key: &str, or: f32| {
            registry
                .value(preset, key)
                .filter(|value| value.is_finite())
                .unwrap_or(or)
        };
        let size = whole(value(param::SIZE, 1.0));
        Some(Self {
            opacity: value(param::OPACITY, 1.0).clamp(0.0, 1.0),
            turned: copy.and_then(Turned::of),
            ..Self::with(tip, size)
        })
    }

    /// An opaque stroke of `tip`, `size` pixels wide.
    fn with(tip: PixelTip, size: i32) -> Self {
        Self {
            tip,
            opacity: 1.0,
            even: size % 2 == 0,
            turned: None,
            by: 1,
            at: None,
            down: false,
            now: (size, 1.0),
            before: None,
            held: None,
            between: None,
            laid: None,
            mask: Arc::new(PixelMask::new(tip.shape, size)),
        }
    }

    /// Paints every pixel as `by` by `by` of them (a whole number), before
    /// its first point.
    pub(crate) fn enlarge(&mut self, by: f32) {
        self.by = by.clamp(1.0, 256.0) as i32;
    }

    /// Puts the line where a symmetry ruler's copy of it lies, before its
    /// first point.
    pub(crate) fn turn(&mut self, copy: &[f32; 6]) {
        self.turned = Turned::of(*copy);
    }

    /// Takes the points that are final; the dabs they lay for good go to
    /// `out`.
    pub fn fresh(&mut self, points: &[StrokePoint], out: &mut Vec<PixelDab>) {
        for point in points {
            self.follow(point, out);
        }
    }

    /// The dabs of what is held back and of `tail`, which goes on from
    /// the final points and may still change.
    #[must_use]
    pub fn tail(&self, tail: &[StrokePoint]) -> Vec<PixelDab> {
        let mut line = self.clone();
        let mut out = Vec::new();
        line.fresh(tail, &mut out);
        line.close(&mut out);
        out
    }

    /// The stroke ends where it is: its last dabs.
    pub fn close(&mut self, out: &mut Vec<PixelDab>) {
        if let Some(at) = self.at {
            let end = at.map(pixel);
            let i = usize::from(self.down);
            if let (Some(before), Some(held)) = (self.before, self.held)
                && held.cell[i] == end[i]
                && touch(before.cell, end)
            {
                // The end stands for its column (or row), which would
                // have two pixels else.
                self.held = Some(Spot { cell: end, ..held });
                self.between = None;
            } else {
                self.reach(end, out);
            }
        }
        if let Some(last) = self.held.take() {
            self.lay(last, out);
            self.before = Some(last);
        }
    }

    /// The line goes on to `point`.
    fn follow(&mut self, point: &StrokePoint, out: &mut Vec<PixelDab>) {
        if !point.pos.iter().all(|v| v.is_finite()) {
            return;
        }
        let unit = |v: f32| {
            if v.is_finite() {
                v.clamp(0.0, 1.0)
            } else {
                0.0
            }
        };
        let share = if self.opacity > 0.0 {
            unit(point.opacity / self.opacity)
        } else {
            0.0
        };
        self.now = (
            whole(point.size),
            share * unit(point.flow) * unit(point.density),
        );
        self.go_to(point.pos.map(f64::from), out);
    }

    /// The path goes straight on to `pos`, the tip as it is now.
    fn go_to(&mut self, pos: [f64; 2], out: &mut Vec<PixelDab>) {
        let pos = self.turned.map_or(pos, |turned| turned.back(pos));
        // In the pixels dabs are counted from.
        let back = if self.even { 0.5 } else { 0.0 };
        let to = pos.map(|v| (v - back).clamp(-1.0e8, 1.0e8));
        let Some(from) = self.at.replace(to) else {
            self.reach(to.map(pixel), out);
            return;
        };
        let way = [to[0] - from[0], to[1] - from[1]];
        if way != [0.0; 2] {
            self.down = way[1].abs() > way[0].abs();
        }
        // The middles of the columns and rows it crosses, in order.
        let mut next = [0, 1].map(|i| Crossings::new(from[i], to[i]));
        loop {
            let at = [0, 1].map(|i| next[i].at(from[i], way[i]));
            let i = match at {
                [None, None] => break,
                [Some(_), None] => 0,
                [None, Some(_)] => 1,
                [Some(a), Some(b)] => usize::from(b < a),
            };
            let (Some(t), line) = (at[i], next[i].line) else {
                break;
            };
            next[i].go_on();
            let other = pixel(from[1 - i] + way[1 - i] * t);
            let cell = if i == 0 { [line, other] } else { [other, line] };
            if usize::from(self.down) == i {
                // The pixel the pen landed on stands for its column (or
                // row), as the one it lifts from does.
                let landed = self
                    .held
                    .is_some_and(|held| self.before.is_none() && held.cell[i] == line);
                if !landed {
                    self.reach(cell, out);
                }
            } else {
                self.pass(cell, out);
            }
        }
    }

    /// What the tip lays at `cell` now.
    const fn spot(&self, cell: [i32; 2]) -> Spot {
        Spot {
            cell,
            size: self.now.0,
            strength: self.now.1,
        }
    }

    /// The line passes pixel `cell`, which it needs only to stay in one
    /// piece.
    fn pass(&mut self, cell: [i32; 2], out: &mut Vec<PixelDab>) {
        if self.held.is_some_and(|held| !touch(held.cell, cell))
            && let Some(between) = self.between.take()
        {
            self.step(between, out);
        }
        self.between = Some(self.spot(cell));
    }

    /// The line comes to pixel `cell`.
    fn reach(&mut self, cell: [i32; 2], out: &mut Vec<PixelDab>) {
        if let Some(between) = self.between.take()
            && self.held.is_some_and(|held| !touch(held.cell, cell))
        {
            self.step(between, out);
        }
        self.step(self.spot(cell), out);
    }

    /// The line's next pixel.
    fn step(&mut self, spot: Spot, out: &mut Vec<PixelDab>) {
        let cell = spot.cell;
        let Some(held) = self.held else {
            // The first pixel, or one more on the last of a closed line.
            if self.before.is_none_or(|before| before.cell != cell) {
                self.held = Some(spot);
            }
            return;
        };
        if held.cell == cell {
            // It rests there: the most it was.
            self.held = Some(Spot {
                size: held.size.max(spot.size),
                strength: held.strength.max(spot.strength),
                ..held
            });
            return;
        }
        let left_out = self.tip.perfect
            && held.size == 1
            && self
                .before
                .is_some_and(|before| corner(before.cell, held.cell, cell));
        if !left_out {
            self.lay(held, out);
            self.before = Some(held);
        }
        self.held = Some(spot);
    }

    /// Lays the dab of `spot`, only where the one before it did not.
    fn lay(&mut self, spot: Spot, out: &mut Vec<PixelDab>) {
        if self.mask.size() != spot.size * self.by {
            let mask = PixelMask::new(self.tip.shape, spot.size);
            self.mask = Arc::new(if self.by > 1 {
                mask.larger(self.by)
            } else {
                mask
            });
        }
        let at = spot.cell.map(|c| c - (spot.size - 1) / 2);
        let at = self.turned.map_or(at, |turned| turned.dab(at, spot.size));
        let at = at.map(|v| v.saturating_mul(self.by));
        let dab = |part| PixelDab {
            at,
            mask: Arc::clone(&self.mask),
            strength: spot.strength,
            part,
            dots: self.tip.dither.map(|mix| Dots {
                mix,
                origin: self.tip.origin,
                by: self.by,
                between: false,
            }),
        };
        match self.laid {
            Some((before, last))
                if spot.size > 1 && last.size == spot.size && last.strength == spot.strength =>
            {
                let before = [before[0] - at[0], before[1] - at[1]];
                out.push(dab(Part::Left(before)));
                out.push(dab(Part::Right(before)));
            }
            _ => out.push(dab(Part::Whole)),
        }
        self.laid = Some((at, spot));
    }
}

/// The middles of columns (or rows) between two places of a path, in the
/// order it crosses them.
#[derive(Clone, Copy, Debug)]
struct Crossings {
    /// The column whose middle is next, and the one after the last.
    line: i32,
    end: i32,
}

impl Crossings {
    /// A middle right at `to` counts, one right at `from` does not: the
    /// path came there before, or landed on it.
    fn new(from: f64, to: f64) -> Self {
        let [first, last] = if to >= from {
            // After the last column whose middle lies at or before it.
            [from, to].map(|v| (v - 0.5).floor() + 1.0)
        } else {
            [from, to].map(|v| (v - 0.5).ceil() - 1.0)
        };
        Self {
            line: first as i32,
            end: last as i32,
        }
    }

    /// How far along the way from `from` by `way` the next one is, 0 to 1.
    fn at(&self, from: f64, way: f64) -> Option<f64> {
        (self.line != self.end).then(|| ((f64::from(self.line) + 0.5 - from) / way).clamp(0.0, 1.0))
    }

    fn go_on(&mut self) {
        self.line += (self.end - self.line).signum();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::buffer::{TILE, TileKey, TileSet};
    use crate::input::{Device, Kind, Sample, Settings};
    use crate::paint::{Colors, Resources};
    use crate::replay::{ENGINE, Recorder, larger};
    use sue_core::{PixelFormat, RasterTile2D};

    #[test]
    fn a_line_painted_larger_is_the_same_pixels_as_blocks() {
        let mut preset = crate::presets::find("sue.pen.pixel").unwrap();
        preset.set(param::SIZE, 3.0);
        PixelTip::write_to(
            Some(PixelTip {
                shape: PixelShape::Round,
                ..PixelTip::default()
            }),
            &mut preset,
        );
        let settings = Settings::new(Device::Constant(1.0));
        let colors = Colors {
            main: [0.0; 3],
            sub: [0.0; 3],
        };
        let mut recorder = Recorder::new(ENGINE, [0; 32], &settings, colors, Vec::new());
        for (i, at) in [[10.0, 12.0], [22.3, 17.1], [30.0, 40.0]]
            .iter()
            .enumerate()
        {
            let kind = if i == 0 { Kind::Down } else { Kind::Move };
            recorder.take(Sample::new(kind, *at, i as f64 * 0.01));
        }
        recorder.take(Sample::new(Kind::Up, [30.0, 40.0], 0.03));
        let line = recorder.finish();
        // The tile at the picture's corner, and the sixteen it is at 4x.
        let side = TILE as u32;
        let lay = |by: u16, key: TileKey| -> Vec<u8> {
            let only = TileSet::new([key]);
            let dry = larger(&line, &preset, &Resources::default(), &only, by).unwrap();
            let bytes = vec![0; (side * side * 4) as usize];
            let mut tile = RasterTile2D::from_bytes(side, side, PixelFormat::Rgba8, bytes).unwrap();
            dry.lay(key, &mut tile).unwrap();
            let bytes = tile.bytes().unwrap();
            bytes
                .as_chunks::<4>()
                .0
                .iter()
                .map(|pixel| pixel[3])
                .collect()
        };
        let one = lay(1, TileKey { x: 0, y: 0 });
        assert!(one.contains(&255));
        for (tx, ty) in (0..4).flat_map(|y| (0..4).map(move |x| (x, y))) {
            let four = lay(4, TileKey { x: tx, y: ty });
            for (k, alpha) in four.iter().enumerate() {
                let x = (tx * TILE) as usize + k % side as usize;
                let y = (ty * TILE) as usize + k / side as usize;
                assert_eq!(*alpha, one[y / 4 * side as usize + x / 4], "{x}, {y}");
            }
        }
    }
}
