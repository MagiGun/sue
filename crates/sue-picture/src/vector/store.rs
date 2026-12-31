//! How a vector layer keeps its lines: a [`Geometry`] of one open
//! polyline a line, what the pen said at each point and what the line
//! paints with as attributes, and the brushes of the lines of the brush
//! engine once each for the whole layer (`docs/stored-stroke-format.md`).
//!
//! The lines are kept in runs ([`sue_model::Run`]), so [`changed`] puts
//! lines in, takes them out or replaces them for what those lines hold,
//! however many the layer has, and gives the same bytes as writing all
//! of the lines anew ([`to_geometry`]).

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::{Arc, Mutex, OnceLock};

use sue_brush::input::Device;
use sue_brush::paint::Resources;
use sue_brush::replay;
use sue_core::Shared;
use sue_model::brush::{ContentHash, PictureRef, TipSource};
use sue_model::{AttributeData, BrushPreset, Domain, Geometry, PrimKind, Response};

use super::index::{Index, indexes};
use super::{BrushPicture, EngineLine, Line, LineBrush, PenPart, named_hashes};
use crate::brush::{Copy2D, Finish, SAME, Sample, Tip};

/// The attributes every line has: where, what, and how many numbers a
/// value takes (0 for text), whole numbers negative.
const OWN: [(Domain, &str, i8); 15] = [
    (Domain::Point, "alpha", 1),
    (Domain::Point, "lean", 2),
    (Domain::Point, "mark", -1),
    (Domain::Point, "pressure", 1),
    (Domain::Point, "speed", 1),
    (Domain::Point, "tilt", 1),
    (Domain::Point, "width", 1),
    (Domain::Primitive, "color", 3),
    (Domain::Primitive, "copies", 0),
    (Domain::Primitive, "correction", -1),
    (Domain::Primitive, "flick", 2),
    (Domain::Primitive, "flicked", -1),
    (Domain::Primitive, "single", -1),
    (Domain::Primitive, "sub", 3),
    (Domain::Primitive, "tip", 0),
];

/// The attributes lines of the brush engine add: written only when one
/// of them is there, so a layer of legacy lines keeps only the
/// attributes of the legacy engine.
const ENGINE: [(Domain, &str, i8); 8] = [
    (Domain::Point, "time", 1),
    (Domain::Point, "twist", 1),
    (Domain::Primitive, "brush", 0),
    (Domain::Primitive, "curve", 0),
    (Domain::Primitive, "device", 1),
    (Domain::Primitive, "engine", -1),
    (Domain::Primitive, "scale", 1),
    (Domain::Primitive, "seed", 0),
];

pub(super) fn floats<'a>(
    geometry: &'a Geometry,
    domain: Domain,
    name: &str,
    width: u8,
) -> Option<&'a [f32]> {
    match geometry.attribute(domain, name)? {
        AttributeData::Float { width: w, values } if *w == width => Some(values.as_slice()),
        _ => None,
    }
    .filter(|v| v.len() == geometry.count(domain) * usize::from(width))
}

pub(super) fn ints<'a>(geometry: &'a Geometry, domain: Domain, name: &str) -> Option<&'a [i32]> {
    match geometry.attribute(domain, name)? {
        AttributeData::Int { width: 1, values } => Some(values.as_slice()),
        _ => None,
    }
    .filter(|v| v.len() == geometry.count(domain))
}

pub(super) fn texts<'a>(
    geometry: &'a Geometry,
    domain: Domain,
    name: &str,
) -> Option<&'a [String]> {
    match geometry.attribute(domain, name)? {
        AttributeData::Text(values) => Some(values.as_slice()),
        _ => None,
    }
    .filter(|v| v.len() == geometry.count(domain))
}

/// The copies `text` spells.
pub(super) fn copies_of(text: &str) -> Vec<Copy2D> {
    text.split(';')
        .filter_map(|copy| {
            let numbers: Vec<f32> = copy
                .split(',')
                .filter_map(|value| value.parse().ok())
                .collect();
            <[f32; 6]>::try_from(numbers.as_slice()).ok()
        })
        .collect()
}

/// The bytes in hexadecimal digits.
pub(super) fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    bytes
        .iter()
        .flat_map(|byte| [byte >> 4, byte & 15])
        .map(|digit| char::from(DIGITS[usize::from(digit)]))
        .collect()
}

/// The bytes `text` spells in hexadecimal digits.
pub(super) fn unhex(text: &str) -> Option<Vec<u8>> {
    let digit = |byte: u8| char::from(byte).to_digit(16).map(|digit| digit as u8);
    let (pairs, rest) = text.trim().as_bytes().as_chunks::<2>();
    if !rest.is_empty() {
        return None;
    }
    pairs
        .iter()
        .map(|[high, low]| Some(digit(*high)? << 4 | digit(*low)?))
        .collect()
}

pub(super) fn hash_of(text: &str) -> Option<ContentHash> {
    unhex(text)?.try_into().ok()
}

/// A pressure curve as text: its points, `x,y x,y ...`.
fn curve_text(curve: &Response) -> String {
    curve
        .points()
        .iter()
        .map(|[x, y]| format!("{x},{y}"))
        .collect::<Vec<_>>()
        .join(" ")
}

fn curve_of(text: &str) -> Response {
    let points: Vec<[f32; 2]> = text
        .split_whitespace()
        .filter_map(|pair| {
            let (x, y) = pair.split_once(',')?;
            Some([x.parse().ok()?, y.parse().ok()?])
        })
        .collect();
    if points.len() < 2 {
        Response::LINEAR
    } else {
        Response::new(&points)
    }
}

// ----- The brushes of a layer ----------------------------------------------------

/// A brush the layer keeps, and what was worked out about it.
#[derive(Debug)]
pub(super) struct Known {
    pub hash: ContentHash,
    pub brush: Arc<LineBrush>,
    /// Every picture it names is with it: Sue can paint with it.
    pub whole: bool,
    /// It reads the picture it is painted on.
    pub mixes: bool,
    texels: u32,
    resources: OnceLock<Resources>,
    /// How far its paint lands, by the scale it was drawn at.
    reach: Mutex<Vec<(u32, f32)>>,
}

impl Known {
    pub fn new(hash: ContentHash, brush: Arc<LineBrush>) -> Self {
        let preset = &brush.preset;
        let named = matches!(&preset.tip, TipSource::Images { pictures, .. }
            if pictures.is_empty() || pictures.iter().any(|p| matches!(p, PictureRef::Named(_))));
        let whole = !named
            && named_hashes(preset)
                .iter()
                .all(|hash| brush.picture(hash).is_some());
        let texels = match &preset.tip {
            TipSource::Images { .. } => brush
                .pictures
                .iter()
                .map(|(_, picture)| picture.width.max(picture.height))
                .min()
                .unwrap_or(1),
            TipSource::Round => 0,
        };
        Self {
            hash,
            whole,
            mixes: replay::mixes(preset),
            texels,
            brush,
            resources: OnceLock::new(),
            reach: Mutex::default(),
        }
    }

    /// Its pictures and paper as the engine takes them, decoded once.
    pub fn resources(&self) -> &Resources {
        self.resources.get_or_init(|| self.brush.resources())
    }

    /// How far from the box around a line's points its paint can land,
    /// but for what the curve swings out between them.
    pub fn reach(&self, scale: f32) -> f32 {
        let mut kept = self
            .reach
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let key = scale.to_bits();
        if let Some((_, reach)) = kept.iter().find(|(known, _)| *known == key) {
            return *reach;
        }
        let reach = replay::reach(&self.brush.preset, self.texels, scale, 0.0);
        if kept.len() >= 64 {
            kept.clear();
        }
        kept.push((key, reach));
        reach
    }
}

/// The brushes the lines of a layer paint with, in the order the layer
/// keeps them.
#[derive(Debug, Default)]
pub(super) struct Library {
    known: Vec<Arc<Known>>,
    places: HashMap<ContentHash, usize>,
}

impl Library {
    fn new(known: Vec<Arc<Known>>) -> Self {
        let mut out = Self::default();
        for brush in known {
            if let std::collections::hash_map::Entry::Vacant(place) = out.places.entry(brush.hash) {
                place.insert(out.known.len());
                out.known.push(brush);
            }
        }
        out
    }

    /// The brush `hash` names.
    pub fn get(&self, hash: &ContentHash) -> Option<&Arc<Known>> {
        self.places.get(hash).map(|at| &self.known[*at])
    }

    /// The brushes `geometry` keeps.
    fn read(geometry: &Geometry) -> Self {
        let detail = |name: &str| {
            texts(geometry, Domain::Detail, name)
                .and_then(|v| v.first().map(String::as_str))
                .unwrap_or_default()
        };
        let pictures: Vec<(ContentHash, BrushPicture)> = detail("pictures")
            .lines()
            .filter_map(|line| {
                let mut words = line.split_whitespace();
                let hash = hash_of(words.next()?)?;
                let width: u32 = words.next()?.parse().ok()?;
                let height: u32 = words.next()?.parse().ok()?;
                let count = (width as usize).checked_mul(height as usize)?;
                let coverage = words.next()?;
                if count == 0 || coverage.len() != count.checked_mul(2)? {
                    return None;
                }
                let rgb = match words.next().and_then(|word| word.strip_prefix("rgb8=")) {
                    Some(bytes) if bytes.len() == count.checked_mul(6)? => {
                        Some(unhex(bytes)?.into())
                    }
                    Some(_) => return None,
                    None => None,
                };
                Some((
                    hash,
                    BrushPicture {
                        width,
                        height,
                        coverage: unhex(coverage)?.into(),
                        rgb,
                    },
                ))
            })
            .collect();
        let mut out = Vec::new();
        for line in detail("brushes").lines() {
            let Some(preset) = unhex(line).and_then(|b| BrushPreset::from_bytes(&b).ok()) else {
                continue;
            };
            let named = named_hashes(&preset);
            let brush = LineBrush {
                pictures: pictures
                    .iter()
                    .filter(|(hash, _)| named.contains(hash))
                    .cloned()
                    .collect(),
                preset,
            };
            out.push(Arc::new(Known::new(brush.hash(), Arc::new(brush))));
        }
        Self::new(out)
    }

    /// The hashes of the pictures its brushes name, each once.
    fn pictures(&self) -> HashSet<ContentHash> {
        self.known
            .iter()
            .flat_map(|known| known.brush.pictures.iter().map(|(hash, _)| *hash))
            .collect()
    }
}

/// The brushes `geometry` keeps, read once.
pub(super) fn library(geometry: &Geometry) -> Arc<Library> {
    geometry.note(Library::read)
}

/// The rows `brushes` and `pictures` add to the layer's texts for
/// `known`, `pictures` leaving out those of `had`.
fn rows(known: &[Arc<Known>], had: &mut HashSet<ContentHash>) -> [Vec<String>; 2] {
    let mut out = [Vec::new(), Vec::new()];
    for known in known {
        out[0].push(hex(&known.brush.preset.to_bytes()));
        for (hash, p) in &known.brush.pictures {
            if !had.insert(*hash) {
                continue;
            }
            let mut row = format!(
                "{} {} {} {}",
                hex(hash),
                p.width,
                p.height,
                hex(&p.coverage)
            );
            // Older readers stop after the mask. Preserve the first
            // four fields byte-for-byte and append the optional RGB.
            if let Some(rgb) = &p.rgb {
                row.push_str(" rgb8=");
                row.push_str(&hex(rgb));
            }
            out[1].push(row);
        }
    }
    out
}

/// Keeps the brushes `wanted` in `geometry`, which has those of `had`:
/// new ones after them are added to its texts, anything else writes the
/// texts anew.
fn put_library(geometry: &mut Geometry, had: &Library, wanted: Vec<Arc<Known>>) {
    let same = |a: &[Arc<Known>], b: &[Arc<Known>]| {
        a.len() == b.len() && a.iter().zip(b).all(|(a, b)| a.hash == b.hash)
    };
    if same(&had.known, &wanted) && geometry.detail("brushes").is_some() {
        return;
    }
    let grown = !had.known.is_empty()
        && wanted.len() > had.known.len()
        && same(&had.known, &wanted[..had.known.len()]);
    let mut pictures = HashSet::new();
    let mut added = false;
    if grown {
        pictures = had.pictures();
        let rows = rows(&wanted[had.known.len()..], &mut pictures);
        added = ["brushes", "pictures"]
            .iter()
            .zip(rows)
            .all(|(name, rows)| {
                let Some(text) = geometry.detail_text_mut(name) else {
                    return false;
                };
                for row in rows {
                    if !text.is_empty() {
                        text.push('\n');
                    }
                    text.push_str(&row);
                }
                true
            });
        pictures.clear();
    }
    if !added {
        for (name, rows) in ["brushes", "pictures"]
            .iter()
            .zip(rows(&wanted, &mut pictures))
        {
            geometry.swap_detail(
                name,
                Some(Shared::new(AttributeData::Text(vec![rows.join("\n")]))),
            );
        }
    }
    geometry.set_note(Arc::new(Library::new(wanted)));
}

// ----- Reading -----------------------------------------------------------------------

/// What reads the lines of a flat geometry one by one.
struct Reader<'a> {
    geometry: &'a Geometry,
    library: &'a Library,
    pressure: Option<&'a [f32]>,
    speed: Option<&'a [f32]>,
    tilt: Option<&'a [f32]>,
    lean: Option<&'a [f32]>,
    width: Option<&'a [f32]>,
    alpha: Option<&'a [f32]>,
    marks: Option<&'a [i32]>,
    time: Option<&'a [f32]>,
    twist: Option<&'a [f32]>,
    colors: Option<&'a [f32]>,
    subs: Option<&'a [f32]>,
    flicks: Option<&'a [f32]>,
    corrections: Option<&'a [i32]>,
    flicked: Option<&'a [i32]>,
    single: Option<&'a [i32]>,
    tips: Option<&'a [String]>,
    copies: Option<&'a [String]>,
    engine: Option<&'a [i32]>,
    seed: Option<&'a [String]>,
    brush: Option<&'a [String]>,
    curve: Option<&'a [String]>,
    device: Option<&'a [f32]>,
    scale: Option<&'a [f32]>,
    /// The last tip read: lines drawn with one brush spell it the same.
    tip: Option<(&'a str, Tip)>,
}

impl<'a> Reader<'a> {
    fn new(geometry: &'a Geometry, library: &'a Library) -> Self {
        use Domain::{Point, Primitive};
        Self {
            geometry,
            library,
            pressure: floats(geometry, Point, "pressure", 1),
            speed: floats(geometry, Point, "speed", 1),
            // Lines kept before tilt have none: upright.
            tilt: floats(geometry, Point, "tilt", 1),
            // And before Turn with pen tilt, no direction: dabs keep
            // their turn.
            lean: floats(geometry, Point, "lean", 2),
            width: floats(geometry, Point, "width", 1),
            alpha: floats(geometry, Point, "alpha", 1),
            marks: ints(geometry, Point, "mark"),
            time: floats(geometry, Point, "time", 1),
            twist: floats(geometry, Point, "twist", 1),
            colors: floats(geometry, Primitive, "color", 3),
            subs: floats(geometry, Primitive, "sub", 3),
            flicks: floats(geometry, Primitive, "flick", 2),
            corrections: ints(geometry, Primitive, "correction"),
            flicked: ints(geometry, Primitive, "flicked"),
            single: ints(geometry, Primitive, "single"),
            tips: texts(geometry, Primitive, "tip"),
            copies: texts(geometry, Primitive, "copies"),
            engine: ints(geometry, Primitive, "engine"),
            seed: texts(geometry, Primitive, "seed"),
            brush: texts(geometry, Primitive, "brush"),
            curve: texts(geometry, Primitive, "curve"),
            device: floats(geometry, Primitive, "device", 1),
            scale: floats(geometry, Primitive, "scale", 1),
            tip: None,
        }
    }

    /// Line `at`.
    fn line(&mut self, at: usize) -> Line {
        let prim = &self.geometry.prims()[at];
        let vertices = self.geometry.prim_points(prim);
        let points = self.geometry.points();
        let one = |values: Option<&[f32]>, index: usize, or: f32| {
            values.map_or(or, |values| values[index])
        };
        let mut samples: Vec<Sample> = vertices
            .iter()
            .map(|&point| {
                let index = point as usize;
                let [x, y, _] = points[index];
                Sample {
                    at: [x as f32, y as f32],
                    pressure: one(self.pressure, index, 1.0),
                    speed: one(self.speed, index, 0.0),
                    tilt: one(self.tilt, index, 0.0),
                    lean: self.lean.map_or([0.0; 2], |pairs| {
                        std::array::from_fn(|axis| pairs[2 * index + axis])
                    }),
                    width: one(self.width, index, 1.0),
                    alpha: one(self.alpha, index, 1.0),
                }
            })
            .collect();
        let mut flags: Vec<u8> = self
            .marks
            .map(|values| {
                vertices
                    .iter()
                    .map(|&point| values[point as usize].clamp(0, 255) as u8)
                    .collect()
            })
            .unwrap_or_default();
        if self.single.is_some_and(|values| values[at] == 1) {
            samples.truncate(1);
            flags.truncate(1);
        }
        let engine = self.engine_line(at, vertices, samples.len());
        if let Some(engine) = &engine {
            engine.show(&mut samples);
        }
        if flags.iter().all(|flag| *flag == 0) {
            flags.clear();
        }
        let copies = self
            .copies
            .map(|values| copies_of(&values[at]))
            .filter(|copies| !copies.is_empty())
            .unwrap_or_else(|| vec![SAME]);
        let three = |values: Option<&[f32]>, or: [f32; 3]| {
            values.map_or(or, |v| [v[at * 3], v[at * 3 + 1], v[at * 3 + 2]])
        };
        let tip = self.tips.map_or_else(Tip::default, |values| {
            let text = values[at].as_str();
            match self.tip {
                Some((known, tip)) if known == text => tip,
                _ => {
                    let tip = Tip::from_text(text);
                    self.tip = Some((text, tip));
                    tip
                }
            }
        });
        Line {
            samples,
            tip,
            colors: [three(self.colors, [0.0; 3]), three(self.subs, [1.0; 3])],
            finish: Finish {
                correction: self
                    .corrections
                    .map_or(0, |values| values[at].max(0) as u32),
                flick: self
                    .flicked
                    .zip(self.flicks)
                    .filter(|(on, _)| on[at] == 1)
                    .map(|(_, values)| [values[at * 2], values[at * 2 + 1]]),
            },
            copies,
            marks: flags,
            engine,
        }
    }

    /// What line `at`, over `points`, cut to its first `len` samples,
    /// keeps of the brush engine, when it is a line of it.
    fn engine_line(&self, at: usize, points: &[u32], len: usize) -> Option<EngineLine> {
        let engine = u32::try_from(self.engine?[at]).ok().filter(|e| *e > 0)?;
        let text = |values: Option<&'a [String]>| values.map_or("", |v| v[at].as_str());
        let brush_hash = hash_of(text(self.brush)).unwrap_or([0; 32]);
        let one = |values: Option<&[f32]>, index: usize| {
            values.map(|v| v[index]).filter(|v| v.is_finite())
        };
        let pen = points
            .iter()
            .take(len)
            .map(|&point| {
                let i = point as usize;
                PenPart {
                    time: self.time.map_or(0.0, |v| v[i]),
                    pressure: one(self.pressure, i),
                    tilt: one(self.lean, i * 2)
                        .zip(one(self.lean, i * 2 + 1))
                        .map(|(x, y)| [x, y]),
                    twist: one(self.twist, i),
                }
            })
            .collect();
        Some(EngineLine {
            engine,
            seed: text(self.seed).parse().unwrap_or(0),
            brush: self
                .library
                .get(&brush_hash)
                .map(|known| Arc::clone(&known.brush)),
            brush_hash,
            device: match self.device.map_or(-1.0, |v| v[at]) {
                pressure if pressure >= 0.0 => Device::Constant(pressure),
                _ => Device::Pen,
            },
            scale: self.scale.map_or(1.0, |v| v[at]),
            curve: curve_of(text(self.curve)),
            pen,
        })
    }
}

/// The lines kept in `geometry`.
#[must_use]
pub fn lines(geometry: &Geometry) -> Vec<Line> {
    let library = library(geometry);
    match geometry.runs() {
        Some(runs) => runs
            .iter()
            .flat_map(|run| flat_lines(run.geometry(), &library))
            .collect(),
        None => flat_lines(geometry, &library),
    }
}

/// The lines of flat geometry, their brushes in `library`.
pub(super) fn flat_lines(geometry: &Geometry, library: &Library) -> Vec<Line> {
    let mut reader = Reader::new(geometry, library);
    (0..geometry.prims().len())
        .map(|at| reader.line(at))
        .collect()
}

/// How many lines `geometry` holds.
#[must_use]
pub fn count(geometry: &Geometry) -> usize {
    geometry.count(Domain::Primitive)
}

/// The lines at `picked` (places in [`lines`]) of `geometry`, read alone,
/// in the order asked for; a place past the last is left out.
#[must_use]
pub fn some(geometry: &Geometry, picked: &[usize]) -> Vec<(usize, Line)> {
    let library = library(geometry);
    let Some(runs) = geometry.runs() else {
        let mut reader = Reader::new(geometry, &library);
        let count = count(geometry);
        return picked
            .iter()
            .filter(|at| **at < count)
            .map(|at| (*at, reader.line(*at)))
            .collect();
    };
    // Where each run begins, to find a line's without a walk over all.
    let mut begins = Vec::with_capacity(runs.len());
    let mut before = 0;
    for run in runs {
        begins.push(before);
        before += count(run.geometry());
    }
    let mut out = Vec::with_capacity(picked.len());
    let mut last: Option<(usize, Reader<'_>)> = None;
    for &at in picked.iter().filter(|at| **at < before) {
        let run = begins.partition_point(|begin| *begin <= at) - 1;
        if last.as_ref().is_none_or(|(known, _)| *known != run) {
            last = Some((run, Reader::new(runs[run].geometry(), &library)));
        }
        if let Some((_, reader)) = &mut last {
            out.push((at, reader.line(at - begins[run])));
        }
    }
    out
}

/// Line `at` of `geometry`, read alone.
#[must_use]
pub fn line(geometry: &Geometry, at: usize) -> Option<Line> {
    some(geometry, &[at]).pop().map(|(_, line)| line)
}

// ----- Writing -----------------------------------------------------------------------

/// The values of the attributes of lines, one after another.
#[derive(Default)]
struct Columns {
    floats: HashMap<&'static str, Vec<f32>>,
    ints: HashMap<&'static str, Vec<i32>>,
    texts: HashMap<&'static str, Vec<String>>,
}

impl Columns {
    fn floats(&mut self, name: &'static str) -> &mut Vec<f32> {
        self.floats.entry(name).or_default()
    }

    fn ints(&mut self, name: &'static str) -> &mut Vec<i32> {
        self.ints.entry(name).or_default()
    }

    fn texts(&mut self, name: &'static str) -> &mut Vec<String> {
        self.texts.entry(name).or_default()
    }

    /// Moves the values of `(domain, name, width)` into `geometry`.
    fn put(&mut self, geometry: &mut Geometry, (domain, name, width): (Domain, &'static str, i8)) {
        let data = match width {
            0 => AttributeData::Text(self.texts.remove(name).unwrap_or_default()),
            1.. => AttributeData::Float {
                width: width.unsigned_abs(),
                values: self.floats.remove(name).unwrap_or_default(),
            },
            _ => AttributeData::Int {
                width: width.unsigned_abs(),
                values: self.ints.remove(name).unwrap_or_default(),
            },
        };
        // Each holds one value an element, so this always fits.
        let _ = geometry.set_attribute(domain, name, data);
    }
}

/// What one point of a line keeps.
#[derive(Clone, Copy)]
struct Row {
    sample: Sample,
    mark: u8,
    pressure: f32,
    tilt: f32,
    lean: [f32; 2],
    time: f32,
    twist: f32,
}

/// `lines` as flat geometry without the brushes, with the attributes of
/// the brush engine when `engines`.
fn flat(lines: &[Line], engines: bool) -> Geometry {
    let mut geometry = Geometry::new();
    let mut to = Columns::default();
    let mut rows: Vec<Row> = Vec::new();
    for line in lines.iter().filter(|line| !line.samples.is_empty()) {
        let raw = line
            .engine
            .as_ref()
            .map(|engine| engine.pen_view(&line.samples));
        rows.clear();
        rows.extend(line.samples.iter().enumerate().map(|(at, sample)| {
            let part = raw.as_ref().map(|raw| &raw[at]);
            // A line of the brush engine keeps what the pen said.
            let (pressure, tilt, lean) = match part {
                Some(part) => {
                    let [x, y] = part.tilt.unwrap_or([f32::NAN; 2]);
                    let pressure = part.pressure.unwrap_or(f32::NAN);
                    (pressure, (x * x + y * y).sqrt(), [x, y])
                }
                None => (sample.pressure, sample.tilt, sample.lean),
            };
            Row {
                sample: *sample,
                mark: line.marks.get(at).copied().unwrap_or(0),
                pressure,
                tilt,
                lean,
                time: part.map_or(0.0, |p| p.time),
                twist: part.and_then(|p| p.twist).unwrap_or(f32::NAN),
            }
        }));
        // A dot is one sample: a polyline needs two points, so it doubles.
        let dot = rows.len() == 1;
        if dot {
            let sample = line.samples[0];
            rows.push(Row {
                mark: 0,
                pressure: sample.pressure,
                tilt: sample.tilt,
                lean: sample.lean,
                ..rows[0]
            });
        }
        let indices: Vec<u32> = rows
            .iter()
            .map(|row| {
                let [x, y] = row.sample.at;
                geometry.add_point([f64::from(x), f64::from(y), 0.0])
            })
            .collect();
        to.floats("pressure")
            .extend(rows.iter().map(|r| r.pressure));
        to.floats("tilt").extend(rows.iter().map(|r| r.tilt));
        to.floats("lean").extend(rows.iter().flat_map(|r| r.lean));
        to.floats("speed")
            .extend(rows.iter().map(|r| r.sample.speed));
        to.floats("width")
            .extend(rows.iter().map(|r| r.sample.width));
        to.floats("alpha")
            .extend(rows.iter().map(|r| r.sample.alpha));
        to.ints("mark")
            .extend(rows.iter().map(|r| i32::from(r.mark)));
        if engines {
            to.floats("time").extend(rows.iter().map(|r| r.time));
            to.floats("twist").extend(rows.iter().map(|r| r.twist));
        }
        if geometry.add_prim(PrimKind::Polyline, &indices).is_err() {
            continue;
        }
        to.floats("color").extend(line.colors[0]);
        to.floats("sub").extend(line.colors[1]);
        let flick = line.finish.flick;
        to.floats("flick").extend(flick.unwrap_or([0.0; 2]));
        to.ints("flicked").push(i32::from(flick.is_some()));
        to.ints("correction").push(line.finish.correction as i32);
        to.ints("single").push(i32::from(dot));
        to.texts("tip").push(line.tip.to_text());
        to.texts("copies").push(
            line.copies
                .iter()
                .map(|copy| {
                    copy.iter()
                        .map(ToString::to_string)
                        .collect::<Vec<_>>()
                        .join(",")
                })
                .collect::<Vec<_>>()
                .join(";"),
        );
        if !engines {
            continue;
        }
        let e = line.engine.as_ref();
        to.ints("engine")
            .push(e.map_or(0, |e| i32::try_from(e.engine).unwrap_or(i32::MAX)));
        let mut text = |name, value: Option<String>| to.texts(name).push(value.unwrap_or_default());
        text("seed", e.map(|e| e.seed.to_string()));
        text("brush", e.map(|e| hex(&e.brush_hash)));
        text("curve", e.map(|e| curve_text(&e.curve)));
        to.floats("device").push(match e.map(|e| e.device) {
            Some(Device::Constant(pressure)) => pressure,
            Some(Device::Pen) | None => -1.0,
        });
        to.floats("scale").push(e.map_or(1.0, |e| e.scale));
    }
    for column in OWN {
        to.put(&mut geometry, column);
    }
    if engines {
        for column in ENGINE {
            to.put(&mut geometry, column);
        }
    }
    geometry
}

/// The brushes `lines` paint with, each once, in the order they come.
fn brushes<'a>(lines: impl IntoIterator<Item = &'a Line>) -> Vec<(ContentHash, Arc<LineBrush>)> {
    let mut seen = HashSet::new();
    lines
        .into_iter()
        .filter(|line| !line.samples.is_empty())
        .filter_map(|line| {
            let engine = line.engine.as_ref()?;
            let brush = engine.brush.as_ref()?;
            seen.insert(engine.brush_hash)
                .then(|| (engine.brush_hash, Arc::clone(brush)))
        })
        .collect()
}

/// Whether a line of the brush engine is among `lines`.
fn engine_among<'a>(lines: impl IntoIterator<Item = &'a Line>) -> bool {
    lines
        .into_iter()
        .any(|line| line.engine.is_some() && !line.samples.is_empty())
}

/// `lines` as geometry, to keep on a vector layer.
#[must_use]
pub fn to_geometry(lines: &[Line]) -> Geometry {
    let engines = engine_among(lines);
    let mut geometry = flat(lines, engines).into_runs();
    if engines {
        let wanted = brushes(lines)
            .into_iter()
            .map(|(hash, brush)| Arc::new(Known::new(hash, brush)))
            .collect();
        put_library(&mut geometry, &Library::default(), wanted);
    }
    geometry
}

/// Whether `geometry` is kept in runs with just the attributes this
/// build writes, and which: `Some(true)` with those of the brush engine.
fn plain(geometry: &Geometry) -> Option<bool> {
    let run = geometry.runs()?.first()?.geometry();
    let kind = |data: &AttributeData| match data {
        AttributeData::Float { width, .. } => i8::try_from(*width).unwrap_or(i8::MAX),
        AttributeData::Int { width, .. } => i8::try_from(*width).map_or(i8::MIN, |width| -width),
        AttributeData::Text(_) => 0,
    };
    let is = |(domain, name, width): &(Domain, &str, i8)| {
        run.attribute(*domain, name)
            .is_some_and(|data| kind(data) == *width)
    };
    if !OWN.iter().all(is) {
        return None;
    }
    let engines = ENGINE.iter().all(is);
    let own = run.attributes().count() == OWN.len() + if engines { ENGINE.len() } else { 0 };
    // Of the whole, the brushes and their pictures or nothing.
    let texts = ["brushes", "pictures"]
        .iter()
        .filter(|name| texts(geometry, Domain::Detail, name).is_some())
        .count();
    let all = geometry.detail_names().count();
    (own && all == texts && texts == if engines { 2 } else { 0 }).then_some(engines)
}

/// `geometry` with the lines of each range replaced by others: the
/// ranges are places in `geometry`, in order, none over another. It is
/// what [`to_geometry`] makes of all the lines, made by touching only
/// the runs those lines are in; what an edit made of an older file's
/// attributes it does not write is made anew.
#[must_use]
pub fn changed(geometry: &Geometry, changes: &[(Range<usize>, Vec<Line>)]) -> Geometry {
    spliced(geometry, changes).unwrap_or_else(|| {
        let mut all = lines(geometry);
        for (range, with) in changes.iter().rev() {
            let to = range.end.min(all.len());
            all.splice(range.start.min(to)..to, with.iter().cloned());
        }
        to_geometry(&all)
    })
}

/// `geometry` with the lines at the places given, which differ only in
/// how their recorded input is read (brush and pressure curve). Every
/// other attribute stays, also one unknown to Sue.
#[must_use]
pub(super) fn reread(geometry: &Geometry, lines: &[(usize, Line)]) -> Geometry {
    let changes: Vec<_> = lines
        .iter()
        .map(|(at, line)| (*at..*at + 1, vec![line.clone()]))
        .collect();
    if let Some(out) = spliced(geometry, &changes) {
        return out;
    }
    let mut out = geometry.clone();
    let mut all = self::lines(geometry);
    for (at, line) in lines {
        if let Some(old) = all.get_mut(*at) {
            old.clone_from(line);
        }
    }
    let of = |text: &dyn Fn(&EngineLine) -> String| {
        all.iter()
            .map(|line| line.engine.as_ref().map(text).unwrap_or_default())
            .collect()
    };
    let known = brushes(&all)
        .iter()
        .map(|(_, brush)| hex(&brush.preset.to_bytes()))
        .collect::<Vec<_>>()
        .join("\n");
    for (domain, name, values) in [
        (Domain::Primitive, "brush", of(&|e| hex(&e.brush_hash))),
        (Domain::Primitive, "curve", of(&|e| curve_text(&e.curve))),
        (Domain::Detail, "brushes", vec![known]),
    ] {
        let _ = out.set_attribute(domain, name, AttributeData::Text(values));
    }
    out
}

/// [`changed`] when the geometry can be mended.
fn spliced(geometry: &Geometry, changes: &[(Range<usize>, Vec<Line>)]) -> Option<Geometry> {
    let had_engines = plain(geometry)?;
    let had = library(geometry);
    let mut out = geometry.clone();
    let added = || changes.iter().flat_map(|(_, lines)| lines);
    let engines = had_engines || engine_among(added());
    if engines
        && !had_engines
        && !out.change_runs(|run| {
            // What a legacy line holds where one of the engine is.
            let (points, prims) = (run.count(Domain::Point), run.count(Domain::Primitive));
            let mut to = Columns::default();
            to.floats("time").resize(points, 0.0);
            to.floats("twist").resize(points, f32::NAN);
            to.floats("device").resize(prims, -1.0);
            to.floats("scale").resize(prims, 1.0);
            to.ints("engine").resize(prims, 0);
            for name in ["seed", "brush", "curve"] {
                to.texts(name).resize(prims, String::new());
            }
            for column in ENGINE {
                to.put(run, column);
            }
        })
    {
        return None;
    }
    for (range, lines) in changes.iter().rev() {
        if !out.splice(range.clone(), &flat(lines, engines)) {
            return None;
        }
    }
    if !engines {
        return Some(out);
    }
    // The brushes its lines paint with now, in the order they come.
    let indexes: Vec<Arc<Index>> = indexes(out.runs()?);
    if indexes.iter().all(|index| !index.engine) {
        if !out.change_runs(|run| {
            for (domain, name, _) in ENGINE {
                run.remove_attribute(domain, name);
            }
        }) {
            return None;
        }
        for name in ["brushes", "pictures"] {
            out.swap_detail(name, None);
        }
        return Some(out);
    }
    let new: HashMap<ContentHash, Arc<LineBrush>> = brushes(added()).into_iter().collect();
    let mut seen = HashSet::new();
    let mut wanted = Vec::new();
    for kind in indexes.iter().flat_map(|index| &index.kinds) {
        if !seen.insert(kind.brush) {
            continue;
        }
        if let Some(known) = had.get(&kind.brush) {
            wanted.push(Arc::clone(known));
        } else if let Some(brush) = new.get(&kind.brush) {
            wanted.push(Arc::new(Known::new(kind.brush, Arc::clone(brush))));
        }
    }
    put_library(&mut out, &had, wanted);
    Some(out)
}
