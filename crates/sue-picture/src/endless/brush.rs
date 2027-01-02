//! Lines drawn with a whole brush: a tip picture, a paper, a spray, an
//! edge, whatever a brush can have.
//!
//! Such a line is kept like any other, as its way, its width and its
//! strength, and beside that as the brush and what the pen did along it
//! ([`Brushed`]). The brush engine paints it again from those wherever it
//! is looked at, as large as it is there, so nothing of it is a picture
//! that wears out: near by it shows more of its grain, far off less.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock, PoisonError, Weak};

use sue_brush::buffer::{TILE, TileSet};
use sue_brush::input::StrokePoint;
use sue_brush::paint::lay::Lay;
use sue_brush::paint::{Behaviours, Colors, Resources, key};
use sue_brush::pixel::PixelTip;
use sue_brush::raster::PixelRect;
use sue_brush::replay::track::{EXTRA, Making, Track, calm};
use sue_model::brush::{ContentHash, param};
use sue_model::{BlendMode, BrushPreset};

use super::CELL;
use super::cell::Cell;
use super::line::{Knot, Line, Piece, bend, halves};
use super::pace;
use super::print::{Grid, Own, Size, Step};
use crate::vector::LineBrush;
use crate::vector::store::{Known, hex, unhex};

/// How far the straight pieces a line is painted along may be from it, in
/// units: as far whatever the zoom, so its dabs are the same ones at each.
const NEAR: f64 = 0.01;

/// A brush that lines are drawn with. All of them share one.
pub struct Brush {
    hash: ContentHash,
    /// The brush itself, once it was read.
    known: OnceLock<Arc<Known>>,
    /// How its paint meets what is under it, if not as any ink does.
    lay: OnceLock<Option<Lay>>,
    adds_up: OnceLock<bool>,
    sharp: OnceLock<bool>,
}

impl std::fmt::Debug for Brush {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let name = self.known.get().map(|known| &known.brush.preset.name);
        f.debug_tuple("Brush").field(&name).finish()
    }
}

impl PartialEq for Brush {
    fn eq(&self, other: &Self) -> bool {
        self.hash == other.hash
    }
}

impl Brush {
    /// The brush with the hash `hash`. It may have to be read yet.
    pub(super) fn named(hash: ContentHash) -> Arc<Self> {
        static ALL: OnceLock<Mutex<HashMap<ContentHash, Weak<Brush>>>> = OnceLock::new();
        let all = ALL.get_or_init(Mutex::default);
        let mut all = all.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(brush) = all.get(&hash).and_then(Weak::upgrade) {
            return brush;
        }
        all.retain(|_, brush| brush.strong_count() > 0);
        let brush = Arc::new(Self {
            hash,
            known: OnceLock::new(),
            lay: OnceLock::new(),
            adds_up: OnceLock::new(),
            sharp: OnceLock::new(),
        });
        all.insert(hash, Arc::downgrade(&brush));
        brush
    }

    /// The brush `brush` for lines to be drawn with.
    #[must_use]
    pub fn of(brush: LineBrush) -> Arc<Self> {
        let hash = brush.hash();
        let named = Self::named(hash);
        named
            .known
            .get_or_init(|| Arc::new(Known::new(hash, Arc::new(brush))));
        named
    }

    pub(super) fn hash(&self) -> &ContentHash {
        &self.hash
    }

    /// What it is, if it was read and nothing of it is missing.
    pub(super) fn known(&self) -> Option<&Arc<Known>> {
        self.known.get().filter(|known| known.whole)
    }

    /// The brush itself, if it was read.
    #[must_use]
    pub fn brush(&self) -> Option<&Arc<LineBrush>> {
        self.known.get().map(|known| &known.brush)
    }

    /// What the pen is to make its points with. Every dab rolls what is
    /// left to chance, so the points say nothing of that.
    #[must_use]
    pub fn for_pen(&self) -> Option<BrushPreset> {
        Some(calm(&self.brush()?.preset).into_owned())
    }

    /// How its paint meets what is under it, if not as any ink does: one
    /// with a blend mode of its own, or that goes behind.
    pub(super) fn lay(&self) -> Option<Lay> {
        let known = self.known()?;
        *self.lay.get_or_init(|| {
            let making = Making {
                preset: &known.brush.preset,
                resources: &Resources::default(),
                colors: Colors {
                    main: [0.0; 3],
                    sub: [0.0; 3],
                },
                seed: 0,
                start: (0, 0.0),
                joined: [false; 2],
                by: 1.0,
                paper: [0.0; 2],
                turned: [[1.0, 0.0], [0.0, 1.0]],
            };
            let lay = Track::new(&making, None).lay();
            let usual = matches!(
                lay,
                Lay::Erase { .. }
                    | Lay::Paint {
                        mode: BlendMode::Normal,
                        ..
                    }
            );
            (!usual).then_some(lay)
        })
    }

    /// How wide it is as it was set, in its pixels.
    pub(super) fn size(&self) -> Option<f64> {
        self.brush()?.preset.value(param::SIZE).map(f64::from)
    }

    /// How far from the middle of a line it lays anything, in its pixels,
    /// where it is as large as it says.
    fn reach(&self) -> f64 {
        self.known
            .get()
            .map_or(0.0, |known| f64::from(known.reach(1.0)))
    }

    /// Whether two parts of a line add up where they meet, as its dabs do,
    /// or the strongest of them shows. Those of one with an edge are whole
    /// there as they are.
    pub(super) fn adds_up(&self) -> bool {
        let Some(known) = self.known.get() else {
            return false;
        };
        *self.adds_up.get_or_init(|| {
            let preset = &known.brush.preset;
            preset.build_up && Behaviours::from_preset(preset).watercolor.is_none()
        })
    }

    /// Whether it lays whole pixels or the dots of a tone: shapes with a
    /// hard rim, however near one looks.
    pub(super) fn is_sharp(&self) -> bool {
        self.known.get().is_some_and(|known| {
            let preset = &known.brush.preset;
            *self.sharp.get_or_init(|| {
                PixelTip::of(preset).is_some() || Behaviours::from_preset(preset).tone.is_some()
            })
        })
    }

    /// Whether its dabs are so close to each other that they run into one.
    pub(super) fn is_close(&self) -> bool {
        let spacing = |known: &Arc<Known>| known.brush.preset.value(param::SPACING);
        (self.known.get().and_then(spacing)).is_some_and(|spacing| spacing < 0.25)
    }

    /// Whether it lays paint on and on while the pen holds still.
    #[must_use]
    pub fn sprays_on(&self) -> bool {
        self.known.get().is_some_and(|known| {
            Behaviours::from_preset(&known.brush.preset)
                .continuous
                .is_some()
        })
    }
}

/// How many numbers a [`Pen`] has.
const NUMBERS: usize = 16;

/// What the pen did at one place of a line, as far as its brush minds:
/// what it made of the brush there.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pen {
    /// How hard it was pressed.
    pub pressure: f32,
    /// How it leaned.
    pub tilt: [f32; 2],
    /// The tip's turn, in degrees.
    pub angle: f32,
    /// The tip's height over its width.
    pub aspect: f32,
    /// The tip's hardness.
    pub hardness: f32,
    /// The distance between dabs.
    pub spacing: f32,
    /// How far dabs fall from the line, in sizes.
    pub scatter: f32,
    /// How strongly the paper breaks it up.
    pub texture: f32,
    /// The turn of the hue, in degrees, and the changes of the saturation
    /// and the luminosity.
    pub color: [f32; 3],
    /// What a spray does ([`EXTRA`]).
    pub spray: [f32; 3],
    /// When it was there, in seconds.
    pub time: f32,
}

impl Pen {
    fn numbers(&self) -> [f32; NUMBERS] {
        let ([a, b], [h, s, l], [x, y, z]) = (self.tilt, self.color, self.spray);
        [
            self.pressure,
            a,
            b,
            self.angle,
            self.aspect,
            self.hardness,
            self.spacing,
            self.scatter,
            self.texture,
            h,
            s,
            l,
            x,
            y,
            z,
            self.time,
        ]
    }

    const fn of(numbers: [f32; NUMBERS]) -> Self {
        let [
            pressure,
            a,
            b,
            angle,
            aspect,
            hardness,
            spacing,
            scatter,
            texture,
            h,
            s,
            l,
            x,
            y,
            z,
            time,
        ] = numbers;
        Self {
            pressure,
            tilt: [a, b],
            angle,
            aspect,
            hardness,
            spacing,
            scatter,
            texture,
            color: [h, s, l],
            spray: [x, y, z],
            time,
        }
    }

    /// The numbers that say how a brush lays its paint, but for the turn
    /// of its tip, and in which steps they make a difference.
    pub(super) const fn held(&self) -> [f32; 12] {
        let ([h, s, l], [x, y, z]) = (self.color, self.spray);
        [
            self.pressure,
            self.aspect,
            self.hardness,
            self.spacing,
            self.scatter,
            self.texture,
            h,
            s,
            l,
            x,
            y,
            z,
        ]
    }

    pub(super) const STEPS: [Step; 12] = [
        Step::Even(4.0),
        Step::Even(8.0),
        Step::Even(4.0),
        Step::Twice(4.0),
        Step::Twice(3.0),
        Step::Even(8.0),
        Step::Even(1.0 / 15.0),
        Step::Even(10.0),
        Step::Even(10.0),
        Step::Twice(3.0),
        Step::Twice(4.0),
        Step::Twice(3.0),
    ];

    /// The pen that has those numbers.
    pub(super) const fn held_so(numbers: [f32; 12]) -> Self {
        let [
            pressure,
            aspect,
            hardness,
            spacing,
            scatter,
            texture,
            h,
            s,
            l,
            x,
            y,
            z,
        ] = numbers;
        Self {
            pressure,
            tilt: [0.0; 2],
            angle: 0.0,
            aspect,
            hardness,
            spacing,
            scatter,
            texture,
            color: [h, s, l],
            spray: [x, y, z],
            time: 0.0,
        }
    }

    /// The pen `t` of the way to `other`. Angles were led on past a whole
    /// turn when it was made ([`Pens::of`]).
    pub(super) fn mix(&self, other: &Self, t: f32) -> Self {
        let (a, b) = (self.numbers(), other.numbers());
        Self::of(std::array::from_fn(|at| a[at] + (b[at] - a[at]) * t))
    }

    /// Whether the two are as good as the same to a brush.
    pub(super) fn is_near(&self, other: &Self) -> bool {
        /// How far each may be off.
        const FINE: [f32; NUMBERS] = [
            0.03, 0.03, 0.03, 4.0, 0.03, 0.03, 0.03, 0.04, 0.03, 2.0, 0.02, 0.02, 0.03, 0.5, 0.05,
            0.03,
        ];
        let (a, b) = (self.numbers(), other.numbers());
        (a.iter().zip(&b).zip(&FINE)).all(|((a, b), fine)| {
            // Sizes in pixels may be large ones.
            (a - b).abs() <= fine.max(a.abs() * 0.02)
        })
    }

    /// Its angles led on from `last`, the short way round.
    pub(super) fn led_on(mut self, last: &Self) -> Self {
        let on = |from: f32, to: f32| from + (to - from + 540.0).rem_euclid(360.0) - 180.0;
        self.angle = on(last.angle, self.angle);
        self.color[0] = on(last.color[0], self.color[0]);
        self
    }

    /// It, where the line was turned.
    fn turned(mut self, turn: &Turned) -> Self {
        let [a, b] = self.tilt;
        let [[xx, xy], [yx, yy]] = turn.by;
        self.tilt = [xx * a + xy * b, yx * a + yy * b];
        self.angle = turn.angle(self.angle);
        self
    }
}

/// How a line is turned and mirrored from one place to another.
#[derive(Clone, Copy, Debug)]
pub struct Turned {
    by: [[f32; 2]; 2],
    degrees: f32,
    mirrored: bool,
}

impl Turned {
    /// The turn in `by`, whose columns are where a step to the right and
    /// one down go.
    #[must_use]
    pub fn of(by: [[f64; 2]; 2]) -> Self {
        let [[xx, xy], [yx, yy]] = by;
        let even = xx * yy - xy * yx;
        let long = even.abs().sqrt().max(f64::MIN_POSITIVE);
        Self {
            by: by.map(|row| row.map(|v| (v / long) as f32)),
            degrees: yx.atan2(xx).to_degrees() as f32,
            mirrored: even < 0.0,
        }
    }

    /// The two one after the other, `first` before this one.
    fn after(&self, first: [[f32; 2]; 2]) -> [[f32; 2]; 2] {
        self.by.map(|[right, down]| {
            [0, 1].map(|column| right * first[0][column] + down * first[1][column])
        })
    }

    fn angle(&self, angle: f32) -> f32 {
        if self.mirrored {
            self.degrees - angle
        } else {
            self.degrees + angle
        }
    }
}

/// What the pen did at each knot of a line that lies on its way, the ones
/// between are only what it bends towards. What stays the same all along,
/// as most does, is kept once.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pens {
    first: Pen,
    /// Which of its numbers change: a bit each.
    changes: u32,
    /// Those of each knot, one knot after the other.
    rest: Vec<f32>,
}

impl Pens {
    /// Those of `pens`, one for each knot on the way.
    #[must_use]
    pub fn of(pens: &[Pen]) -> Self {
        let Some(first) = pens.first() else {
            return Self::default();
        };
        let mut last = *first;
        let numbers: Vec<[f32; NUMBERS]> = pens
            .iter()
            .map(|pen| {
                last = pen.led_on(&last);
                last.numbers()
            })
            .collect();
        let same = first.numbers();
        let mut changes = 0;
        for pen in &numbers {
            for (at, (a, b)) in pen.iter().zip(&same).enumerate() {
                changes |= u32::from(a != b) << at;
            }
        }
        let rest = (numbers.iter())
            .flat_map(|pen| changing(changes).map(|at| pen[at]))
            .collect();
        Self {
            first: *first,
            changes,
            rest,
        }
    }

    /// The pen at the knot `at` of the way.
    #[must_use]
    pub fn at(&self, at: usize) -> Pen {
        let count = self.changes.count_ones() as usize;
        let mut numbers = self.first.numbers();
        let here = self.rest.get(at * count..).unwrap_or_default();
        for (to, v) in changing(self.changes).zip(here) {
            numbers[to] = *v;
        }
        Pen::of(numbers)
    }

    /// As many of them as `count`, each through `change`.
    fn changed(&self, count: usize, change: impl Fn(Pen) -> Pen) -> Self {
        let pens: Vec<Pen> = (0..count).map(|at| change(self.at(at))).collect();
        Self::of(&pens)
    }

    /// Whether there is one for each of `count` knots.
    fn is_whole(&self, count: usize) -> bool {
        self.rest.len() == self.changes.count_ones() as usize * count
            && self
                .rest
                .iter()
                .chain(&self.first.numbers())
                .all(|v| v.is_finite())
    }
}

/// The places of the bits of `changes`.
fn changing(changes: u32) -> impl Iterator<Item = usize> {
    (0..NUMBERS).filter(move |at| changes >> at & 1 == 1)
}

/// How far a line had come where another part of it begins.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Before {
    /// How many dabs there were.
    pub dabs: u64,
    /// How long its way was, in pixels of the brush.
    pub arc: f32,
    /// How far it was to the next dab.
    pub left: f32,
}

/// What a line is painted with that is more than an even round tip.
#[derive(Clone, Debug, PartialEq)]
pub struct Brushed {
    /// The brush.
    pub brush: Arc<Brush>,
    /// What the pen did along it.
    pub pens: Pens,
    /// Where its chance comes from.
    pub seed: u64,
    /// The sub color it was drawn with.
    pub sub: [f32; 3],
    /// How many units one pixel of the brush is: one of the screen where
    /// it was drawn.
    pub unit: f64,
    /// How far from its way it lays anything, in units.
    pub reach: f64,
    /// Where on its sheet of paper the place `[0, 0]` of its cell is, in
    /// pixels of the brush. The sheet goes where the line goes.
    pub paper: [f32; 2],
    /// How it was turned since it was drawn: where a step to the right and
    /// one down go, in columns.
    pub turned: [[f32; 2]; 2],
    /// What came before it, where it goes on from another part of a line.
    pub before: Before,
    /// Another part of the line goes on from it.
    pub goes_on: bool,
    /// What was worked out about it.
    pub(super) own: Own,
}

impl Brushed {
    /// A line of `brush` along no way yet, drawn in `home` where one pixel
    /// of the screen is `unit` units.
    #[must_use]
    pub fn new(brush: Arc<Brush>, seed: u64, sub: [f32; 3], home: &Cell, unit: f64) -> Self {
        /// Papers begin anew after so many cells, as a bit count.
        const CELLS: u32 = 6;
        // One sheet lies under all that is drawn at one zoom.
        let paper = [&home.x, &home.y].map(|at| {
            let low = at.less(&at.halved(CELLS).doubled(CELLS)).unwrap_or(0);
            (low as f64 * CELL / unit) as f32
        });
        Self {
            brush,
            pens: Pens::default(),
            seed,
            sub,
            unit,
            reach: 0.0,
            paper,
            turned: [[1.0, 0.0], [0.0, 1.0]],
            before: Before::default(),
            goes_on: false,
            own: Own::default(),
        }
    }

    /// The same along `knots` with `pens`, one for each that lies on the
    /// way.
    #[must_use]
    pub fn along(&self, knots: &[Knot], pens: &[Pen]) -> Self {
        Self {
            pens: Pens::of(pens),
            reach: self.reach_along(knots),
            ..self.clone()
        }
    }

    /// How far from `knots` it lays anything along them.
    pub(super) fn reach_along(&self, knots: &[Knot]) -> f64 {
        let widest = knots.iter().map(|knot| knot.radius).fold(0.0, f64::max) * 2.0;
        let usual = self.brush.size().filter(|size| *size > 0.0);
        // It is larger than it says where the view was zoomed.
        let larger = usual.map_or(1.0, |usual| (widest / self.unit / usual).max(1.0));
        self.brush.reach() * larger * self.unit
    }

    /// Whether it can be painted along `knots`.
    pub(super) fn is_whole(&self, knots: &[Knot]) -> bool {
        self.pens.is_whole(on_way(knots))
            && self.unit.is_finite()
            && self.unit > 1e-9
            && self.reach.is_finite()
            && (self
                .paper
                .iter()
                .chain(self.turned.as_flattened())
                .chain([&self.before.arc, &self.before.left]))
            .all(|v| v.is_finite())
    }

    /// The same where the line `knots` went to `gone`, `larger` times as
    /// large, turned by `turn`.
    pub(super) fn moved(&self, knots: &[Knot], gone: &[Knot], larger: f64, turn: &Turned) -> Self {
        let unit = self.unit * larger;
        let paper = match (knots.first(), gone.first()) {
            (Some(was), Some(is)) => std::array::from_fn(|axis| {
                let by = was.at[axis] / self.unit - is.at[axis] / unit;
                (f64::from(self.paper[axis]) + by) as f32
            }),
            _ => self.paper,
        };
        let pens = (self.pens).changed(on_way(knots), |pen| pen.turned(turn));
        Self {
            pens,
            unit,
            reach: self.reach * larger,
            paper,
            turned: turn.after(self.turned),
            ..self.clone()
        }
    }

    /// What the line goes on with from `at`, where the numbers of its cell
    /// are others: `to` there, with `unit` units to a pixel of the brush.
    /// Its paper goes on too.
    #[must_use]
    pub fn on_from(&self, at: [f64; 2], to: [f64; 2], unit: f64, before: Before) -> Self {
        Self {
            pens: Pens::default(),
            unit,
            reach: 0.0,
            paper: std::array::from_fn(|axis| {
                let by = at[axis] / self.unit - to[axis] / unit;
                (f64::from(self.paper[axis]) + by) as f32
            }),
            before,
            ..self.clone()
        }
    }

    /// The same with the numbers of the line `by` units less.
    pub(super) fn beside(&self, by: [f64; 2]) -> Self {
        Self {
            paper: std::array::from_fn(|axis| {
                (f64::from(self.paper[axis]) + by[axis] / self.unit) as f32
            }),
            ..self.clone()
        }
    }
}

/// Bytes that are read one number after the other.
struct Bytes<'a>(&'a [u8]);

impl Bytes<'_> {
    fn take<const N: usize>(&mut self) -> Option<[u8; N]> {
        let (here, rest) = self.0.split_first_chunk::<N>()?;
        self.0 = rest;
        Some(*here)
    }

    fn floats<const N: usize>(&mut self) -> Option<[f32; N]> {
        let mut out = [0.0; N];
        for v in &mut out {
            *v = f32::from_le_bytes(self.take()?);
        }
        Some(out)
    }
}

impl Brushed {
    /// It as the document keeps it, in one word.
    pub(super) fn to_text(&self) -> String {
        let mut out = self.brush.hash().to_vec();
        let mut floats = |values: &[f32]| {
            out.extend(values.iter().flat_map(|v| v.to_le_bytes()));
        };
        floats(&self.sub);
        floats(&self.paper);
        floats(self.turned.as_flattened());
        floats(&[self.before.arc, self.before.left]);
        floats(&self.pens.first.numbers());
        out.extend(self.before.dabs.to_le_bytes());
        out.extend(u32::from(self.goes_on).to_le_bytes());
        out.extend(self.seed.to_le_bytes());
        out.extend(self.unit.to_le_bytes());
        out.extend(self.reach.to_le_bytes());
        out.extend(self.pens.changes.to_le_bytes());
        out.extend(self.pens.rest.iter().flat_map(|v| v.to_le_bytes()));
        hex(&out)
    }

    /// What [`Self::to_text`] wrote.
    pub(super) fn from_text(text: &str) -> Option<Self> {
        let bytes = unhex(text)?;
        let mut from = Bytes(&bytes);
        let brush = Brush::named(from.take()?);
        let sub = from.floats()?;
        let paper = from.floats()?;
        let [xx, xy, yx, yy] = from.floats()?;
        let [arc, left] = from.floats()?;
        let first = Pen::of(from.floats()?);
        let dabs = u64::from_le_bytes(from.take()?);
        let goes_on = u32::from_le_bytes(from.take()?) != 0;
        let seed = u64::from_le_bytes(from.take()?);
        let unit = f64::from_le_bytes(from.take()?);
        let reach = f64::from_le_bytes(from.take()?);
        let changes = u32::from_le_bytes(from.take()?);
        let (rest, []) = from.0.as_chunks::<4>() else {
            return None;
        };
        (changes >> NUMBERS == 0).then(|| Self {
            brush,
            pens: Pens {
                first,
                changes,
                rest: rest.iter().map(|v| f32::from_le_bytes(*v)).collect(),
            },
            seed,
            sub,
            unit,
            reach,
            paper,
            turned: [[xx, xy], [yx, yy]],
            before: Before { dabs, arc, left },
            goes_on,
            own: Own::default(),
        })
    }
}

/// How many of `knots` lie on the way.
fn on_way(knots: &[Knot]) -> usize {
    knots.len().div_ceil(2)
}

/// What a brush makes of the points its pen gave.
#[derive(Clone, Debug)]
pub struct Reading {
    /// Where a point has each of [`EXTRA`], and what it is where it has
    /// not.
    extra: [(Option<usize>, f32); 3],
    /// It minds how the pen was held.
    held: bool,
    /// The opacity its points say theirs by.
    opacity: f32,
    /// It minds the time, which counts from then on.
    time: Option<f64>,
    spray: bool,
}

impl Reading {
    /// How `brush` reads points that have `keys` beside the usual numbers,
    /// of a line that began when it was `start`.
    #[must_use]
    pub fn new(brush: &Brush, keys: &[String], start: f64) -> Option<Self> {
        let preset = &brush.brush()?.preset;
        let behaviours = Behaviours::from_preset(preset);
        let usual = behaviours.spray.unwrap_or_default();
        let usual = [usual.size, usual.density, usual.deviation];
        Some(Self {
            extra: std::array::from_fn(|at| {
                (keys.iter().position(|key| key == EXTRA[at]), usual[at])
            }),
            held: preset.value(key::BRISTLES).is_some_and(|v| v > 0.0),
            opacity: preset.value(param::OPACITY).unwrap_or(1.0).clamp(0.0, 1.0),
            time: behaviours.continuous.map(|_| start),
            spray: behaviours.spray.is_some(),
        })
    }

    /// How strong the ink is at `point`.
    #[must_use]
    pub fn strength(&self, point: &StrokePoint) -> f32 {
        let share = point.opacity / self.opacity.max(1e-6);
        (share * point.density * point.flow).clamp(0.0, 1.0)
    }

    /// The opacity all of a line is laid with.
    #[must_use]
    pub fn opacity(&self) -> f32 {
        self.opacity
    }

    /// The pen at `point`, where the screen is turned by `turn` on the
    /// canvas.
    #[must_use]
    pub fn pen(&self, point: &StrokePoint, turn: &Turned) -> Pen {
        let pen = Pen {
            pressure: if self.held { point.pressure } else { 0.0 },
            tilt: if self.held { point.tilt } else { [0.0; 2] },
            angle: point.angle,
            aspect: point.aspect,
            hardness: point.hardness,
            spacing: point.spacing,
            scatter: point.scatter,
            texture: point.texture_strength,
            color: [point.hue, point.saturation, point.luminosity],
            spray: if self.spray {
                self.extra
                    .map(|(at, usual)| at.and_then(|at| point.extra.get(at)).map_or(usual, |v| *v))
            } else {
                [0.0; 3]
            },
            time: (self.time).map_or(0.0, |start| (point.time - start) as f32),
        };
        pen.turned(turn)
    }
}

/// Goes along a line and says what the brush engine is to do there.
#[derive(Clone, Debug)]
struct Walk {
    unit: f64,
    /// What a point that is as strong as can be says its opacity is.
    opacity: f32,
    arc: f32,
    last: Option<[f64; 2]>,
}

impl Walk {
    fn point(&mut self, knot: &Knot, way: [f64; 2], pen: &Pen) -> StrokePoint {
        let [x, y] = knot.at;
        if let Some(last) = self.last {
            self.arc += ((x - last[0]).hypot(y - last[1]) / self.unit) as f32;
        }
        self.last = Some(knot.at);
        let direction = if way == [0.0; 2] {
            0.0
        } else {
            (way[1].atan2(way[0]).to_degrees() as f32).rem_euclid(360.0)
        };
        StrokePoint {
            pos: [x, y].map(|v| (v / self.unit) as f32),
            arc: self.arc,
            time: f64::from(pen.time),
            pressure: pen.pressure,
            speed: 0.0,
            tilt: pen.tilt,
            twist: 0.0,
            direction,
            taper: 1.0,
            wide: 1.0,
            size: (knot.radius * 2.0 / self.unit) as f32,
            opacity: self.opacity,
            flow: 1.0,
            density: knot.strength,
            hardness: pen.hardness,
            aspect: pen.aspect,
            angle: pen.angle,
            spacing: pen.spacing,
            scatter: pen.scatter,
            texture_strength: pen.texture,
            hue: pen.color[0],
            saturation: pen.color[1],
            luminosity: pen.color[2],
            extra: pen.spray.to_vec(),
        }
    }

    /// The points along the line, as close as it bends.
    fn along(&mut self, knots: &[Knot], pens: &Pens) -> Vec<StrokePoint> {
        fn go(piece: &Piece, [from, to]: [f64; 2], more: u32, out: &mut impl FnMut(&Piece, f64)) {
            if more == 0 || bend(piece) < NEAR {
                out(piece, to);
                return;
            }
            let middle = (from + to) * 0.5;
            let [first, second] = halves(piece);
            go(&first, [from, middle], more - 1, out);
            go(&second, [middle, to], more - 1, out);
        }
        let way = |a: &Knot, b: &Knot| [b.at[0] - a.at[0], b.at[1] - a.at[1]];
        let mut out = Vec::new();
        for (at, piece) in knots.windows(3).step_by(2).enumerate() {
            let piece: Piece = [piece[0], piece[1], piece[2]];
            let (from, to) = (pens.at(at), pens.at(at + 1));
            if at == 0 {
                out.push(self.point(&piece[0], way(&piece[0], &piece[2]), &from));
            }
            go(&piece, [0.0, 1.0], 12, &mut |piece, t| {
                let pen = from.mix(&to, t as f32);
                out.push(self.point(&piece[2], way(&piece[0], &piece[2]), &pen));
            });
        }
        out
    }
}

/// Starts to paint `line` in pixels of which there are `by` to one of its
/// brush, in the tiles `only` alone if some are given.
fn started(line: &Line, by: f64, only: Option<&TileSet>) -> Option<(Track, Walk)> {
    let brushed = line.brushed.as_deref()?;
    let known = brushed.brush.known()?;
    let making = Making {
        preset: &known.brush.preset,
        resources: known.resources(),
        colors: Colors {
            main: line.color,
            sub: brushed.sub,
        },
        seed: brushed.seed,
        start: (brushed.before.dabs, brushed.before.left),
        joined: [brushed.before != Before::default(), brushed.goes_on],
        by: by as f32,
        paper: brushed.paper,
        turned: brushed.turned,
    };
    let track = Track::new(&making, only);
    let walk = Walk {
        unit: brushed.unit,
        opacity: track.opacity(),
        arc: brushed.before.arc,
        last: None,
    };
    Some((track, walk))
}

/// `line` painted with `by` pixels to one of its brush, in the tiles
/// `only`.
pub(super) async fn painted(line: &Line, by: f64, only: &TileSet) -> Option<Track> {
    let brushed = line.brushed.as_deref()?;
    let (mut track, mut walk) = started(line, by, Some(only))?;
    for point in walk.along(&line.knots, &brushed.pens) {
        track.go_on(&[point]);
        pace::rest().await;
    }
    track.finish();
    pace::rest().await;
    Some(track)
}

/// One point of a line on its way.
pub type Spot = (Knot, Pen);

/// How far the line `paint` has come over `spots`. Nothing is painted for
/// that.
#[must_use]
pub fn come(paint: &Line, spots: &[Spot]) -> Option<Before> {
    let nowhere = TileSet::new(Vec::new());
    let (track, walk) = started(paint, 1.0, Some(&nowhere))?;
    let mut running = Running {
        track,
        walk,
        color: paint.color,
        fine: 1,
        done: false,
    };
    running.go_on(spots, &[]);
    let (dabs, left) = running.track.so_far();
    Some(Before {
        dabs,
        arc: running.walk.arc,
        left,
    })
}

/// How far `line` has come where it ends. Nothing is painted for that.
pub(super) fn ended(line: &Line) -> Option<Before> {
    let brushed = line.brushed.as_deref()?;
    let nowhere = TileSet::new(Vec::new());
    let (mut track, mut walk) = started(line, 1.0, Some(&nowhere))?;
    track.go_on(&walk.along(&line.knots, &brushed.pens));
    let (dabs, left) = track.so_far();
    Some(Before {
        dabs,
        arc: walk.arc,
        left,
    })
}

/// Some pixels of a line on its way, a square of them.
#[derive(Clone, Debug)]
pub struct Patch(pub(super) Grid);

/// A line of a brush on its way: painted as it is drawn, in the pixels of
/// one level. It is no small matter for some brushes, so it can be taken
/// to another thread and back.
#[derive(Debug)]
pub struct Running {
    track: Track,
    walk: Walk,
    color: [f32; 3],
    fine: i32,
    done: bool,
}

impl Running {
    /// The line `paint` with its points in `home`, in pixels of `level`.
    /// `None` when it is not one of a brush that is there.
    #[must_use]
    pub fn new(paint: &Line, home: &Cell, level: i64) -> Option<Self> {
        let brushed = paint.brushed.as_deref()?;
        let map = home.map(&home.at_level(level))?;
        let size = Size::at(
            map.scale * brushed.unit,
            brushed.brush.size()?,
            &brushed.brush,
        );
        // It is not drawn so near that it would have to be shown larger.
        let (track, walk) = started(paint, size.by * size.larger, None)?;
        Some(Self {
            track,
            walk,
            color: paint.color,
            fine: size.fine,
            done: false,
        })
    }

    /// Goes on over `more`, which stays, to `tail`, which may still change.
    pub fn go_on(&mut self, more: &[Spot], tail: &[Spot]) {
        let points = |walk: &mut Walk, way: &[Spot]| -> Vec<StrokePoint> {
            way.iter()
                .map(|(knot, pen)| {
                    let last = walk.last.unwrap_or(knot.at);
                    walk.point(knot, [knot.at[0] - last[0], knot.at[1] - last[1]], pen)
                })
                .collect()
        };
        let stays = points(&mut self.walk, more);
        self.track.go_on(&stays);
        let mut walk = self.walk.clone();
        let changes = points(&mut walk, tail);
        self.track.tail(&changes);
    }

    /// There is no more of it.
    pub fn finish(&mut self) {
        self.track.finish();
        self.done = true;
    }

    /// The pixels that look different since the last call.
    pub fn changed(&mut self) -> Vec<Patch> {
        let dirty = self.track.take_dirty();
        (dirty.into_iter())
            .map(|key| {
                let [x0, y0] = key.origin();
                let rect = PixelRect {
                    x0,
                    y0,
                    x1: x0 + TILE,
                    y1: y0 + TILE,
                };
                let grid = Grid::of(&self.track, rect, self.color, !self.done);
                Patch(grid.reduced(self.fine))
            })
            .collect()
    }
}

#[cfg(test)]
mod tests;
