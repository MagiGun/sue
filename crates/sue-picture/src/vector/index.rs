//! Where the lines of a vector layer lie, worked out once for every run
//! of them and kept with it, so a pointer finds the lines near it, and
//! an edit the lines it has to paint again, without reading them all.

use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

use sue_brush::buffer::{TILE, TileKey, TileSet};
use sue_brush::raster::PixelRect;
use sue_brush::replay;
use sue_model::brush::ContentHash;
use sue_model::{AttributeData, Domain, Geometry, Run};

use super::store::{Library, copies_of, floats, hash_of, ints, library, texts};
use super::{Line, arcs, touch};
use crate::brush::{Copy2D, SAME, Tip};
use crate::composite::split;

/// `[left, top, right, bottom]`.
pub(super) type Box4 = [f32; 4];

/// A box around nothing: joining another gives that one.
pub(super) const NOTHING: Box4 = [
    f32::INFINITY,
    f32::INFINITY,
    f32::NEG_INFINITY,
    f32::NEG_INFINITY,
];

pub(super) fn join(a: Box4, b: Box4) -> Box4 {
    [
        a[0].min(b[0]),
        a[1].min(b[1]),
        a[2].max(b[2]),
        a[3].max(b[3]),
    ]
}

pub(super) fn grown(a: Box4, by: f32) -> Box4 {
    [a[0] - by, a[1] - by, a[2] + by, a[3] + by]
}

/// Whether two boxes share a point.
pub(super) fn meet(a: Box4, b: Box4) -> bool {
    a[0] <= b[2] && b[0] <= a[2] && a[1] <= b[3] && b[1] <= a[3]
}

/// The box around `points`.
pub(super) fn around(points: impl IntoIterator<Item = [f32; 2]>) -> Box4 {
    points
        .into_iter()
        .fold(NOTHING, |all, [x, y]| join(all, [x, y, x, y]))
}

fn through(copy: &Copy2D, [x, y]: [f32; 2]) -> [f32; 2] {
    let [a, b, c, d, e, f] = *copy;
    [a * x + b * y + e, c * x + d * y + f]
}

/// The pixels a box reaches into.
fn pixels(rect: Box4) -> PixelRect {
    PixelRect::around([rect[0], rect[1]], [rect[2], rect[3]])
}

/// Lines of one run that paint with the same brush at the same scale.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Kind {
    pub brush: ContentHash,
    pub engine: i32,
    pub scale: f32,
}

/// Where one line lies.
#[derive(Clone, Debug)]
pub(super) struct Place {
    /// The box around its samples.
    pub path: Box4,
    /// The longest way from one sample to the next.
    apart: f32,
    /// Its brush size, as the tools reckon with it.
    pub size: f32,
    /// Which of the run's kinds it is, for a line of the brush engine.
    kind: Option<usize>,
    /// How far a legacy line's paint lands from its samples.
    reach: f32,
    /// A legacy line that picks up the color under it.
    mixes: bool,
    /// The ways a symmetry ruler drew it again; none for once.
    copies: Vec<Copy2D>,
}

impl Place {
    /// The boxes its paint lies in, `reach` from its samples: one a copy.
    fn boxes(&self, reach: f32) -> impl Iterator<Item = Box4> + '_ {
        let [x0, y0, x1, y1] = self.path;
        let once = self.copies.is_empty().then_some(self.path);
        let copies = self.copies.iter().map(move |copy| {
            around([[x0, y0], [x1, y0], [x1, y1], [x0, y1]].map(|at| through(copy, at)))
        });
        once.into_iter()
            .chain(copies)
            .map(move |rect| grown(rect, reach))
    }
}

/// The control points of a line, each with whether it is a corner.
type Controls = Vec<([f32; 2], bool)>;

/// What is known of the lines of one run.
#[derive(Clone, Debug)]
pub(super) struct Index {
    /// A number for all a line holds, to find the same one again.
    prints: OnceLock<Vec<u64>>,
    /// The control points of each line, and which are corners.
    controls: OnceLock<Vec<Controls>>,
    pub places: Vec<Place>,
    /// The brushes of its lines of the brush engine, in the order they
    /// come.
    pub kinds: Vec<Kind>,
    /// It holds a line of the brush engine.
    pub engine: bool,
    /// The box around the samples of all its lines.
    pub path: Box4,
    /// The largest brush size.
    pub size: f32,
}

impl Index {
    /// Works it out for the flat geometry of a run.
    fn of(run: &Geometry) -> Self {
        let points = run.points();
        let prims = run.prims();
        let widths = floats(run, Domain::Point, "width", 1);
        let tips = texts(run, Domain::Primitive, "tip");
        let copies = texts(run, Domain::Primitive, "copies");
        let single = ints(run, Domain::Primitive, "single");
        let flicked = ints(run, Domain::Primitive, "flicked");
        let engines = ints(run, Domain::Primitive, "engine");
        let brushes = texts(run, Domain::Primitive, "brush");
        let scales = floats(run, Domain::Primitive, "scale", 1);
        let mut kinds: Vec<Kind> = Vec::new();
        let mut last: Option<(&str, Tip)> = None;
        let places: Vec<Place> = prims
            .iter()
            .enumerate()
            .map(|(at, prim)| {
                let mut path = NOTHING;
                let mut apart = 0.0_f32;
                let mut before: Option<[f32; 2]> = None;
                let vertices = run.prim_points(prim);
                let count = if single.is_some_and(|v| v[at] == 1) {
                    1
                } else {
                    vertices.len()
                };
                let mut width = 0.0_f32;
                for &vertex in &vertices[..count.min(vertices.len())] {
                    let index = vertex as usize;
                    let [x, y] = [points[index][0] as f32, points[index][1] as f32];
                    path = join(path, [x, y, x, y]);
                    if let Some([px, py]) = before {
                        apart = apart.max((x - px).hypot(y - py));
                    }
                    before = Some([x, y]);
                    width = width.max(widths.map_or(1.0, |v| v[index]));
                }
                let tip = tips.map_or_else(Tip::default, |values| {
                    let text = values[at].as_str();
                    match last {
                        Some((known, tip)) if known == text => tip,
                        _ => {
                            let tip = Tip::from_text(text);
                            last = Some((text, tip));
                            tip
                        }
                    }
                });
                let engine = engines.map_or(0, |v| v[at]);
                let kind = (engine > 0).then(|| {
                    let kind = Kind {
                        brush: brushes.and_then(|v| hash_of(&v[at])).unwrap_or([0; 32]),
                        engine,
                        scale: scales.map_or(1.0, |v| v[at]),
                    };
                    kinds
                        .iter()
                        .position(|known| *known == kind)
                        .unwrap_or_else(|| {
                            kinds.push(kind);
                            kinds.len() - 1
                        })
                });
                Place {
                    path,
                    apart,
                    size: tip.size,
                    kind,
                    reach: legacy_reach(&tip, width, flicked.is_some_and(|v| v[at] == 1)),
                    mixes: kind.is_none() && tip.mix > 0.0 && !tip.eraser,
                    copies: copies
                        .map(|v| copies_of(&v[at]))
                        .filter(|all| all.iter().any(|copy| *copy != SAME))
                        .unwrap_or_default(),
                }
            })
            .collect();
        Self {
            prints: OnceLock::new(),
            controls: OnceLock::new(),
            path: places.iter().fold(NOTHING, |all, p| join(all, p.path)),
            size: places.iter().fold(0.0, |all, p| p.size.max(all)),
            engine: !kinds.is_empty(),
            kinds,
            places,
        }
    }

    /// A number for all that each line of `run`, its own, holds: the same
    /// for the same line, and all but never for another.
    pub fn prints(&self, run: &Geometry) -> &[u64] {
        self.prints.get_or_init(|| {
            let add = |print: &mut u64, word: u64| {
                *print = (*print ^ word)
                    .wrapping_mul(0x9E37_79B9_7F4A_7C15)
                    .rotate_left(29);
            };
            let mut out: Vec<u64> = vec![1; run.prims().len()];
            for (print, prim) in out.iter_mut().zip(run.prims()) {
                add(print, u64::from(prim.count));
                for &point in run.prim_points(prim) {
                    for value in run.points()[point as usize] {
                        add(print, value.to_bits());
                    }
                }
            }
            for (domain, _, data) in run.attributes() {
                for (at, (print, prim)) in out.iter_mut().zip(run.prims()).enumerate() {
                    let range = match domain {
                        // A run's vertices are its points in order.
                        Domain::Point | Domain::Vertex => {
                            prim.start as usize..(prim.start + prim.count) as usize
                        }
                        Domain::Primitive => at..at + 1,
                        Domain::Detail => continue,
                    };
                    match data {
                        AttributeData::Float { width, values } => {
                            let width = usize::from(*width);
                            for value in &values[range.start * width..range.end * width] {
                                add(print, u64::from(value.to_bits()));
                            }
                        }
                        AttributeData::Int { width, values } => {
                            let width = usize::from(*width);
                            for value in &values[range.start * width..range.end * width] {
                                add(print, u64::from(value.cast_unsigned()));
                            }
                        }
                        AttributeData::Text(values) => {
                            for text in &values[range] {
                                add(print, text.len() as u64);
                                for word in text.as_bytes().chunks(8) {
                                    let mut bytes = [0; 8];
                                    bytes[..word.len()].copy_from_slice(word);
                                    add(print, u64::from_le_bytes(bytes));
                                }
                            }
                        }
                    }
                }
            }
            out
        })
    }

    /// How far the paint of each kind lands from the samples; `None` for
    /// one whose brush the layer lacks or whose engine this build does
    /// not know: its lines paint nothing.
    fn reaches(&self, library: &Library) -> Vec<Option<f32>> {
        self.kinds
            .iter()
            .map(|kind| {
                (kind.engine == replay::ENGINE as i32)
                    .then(|| library.get(&kind.brush))?
                    .map(|known| known.reach(kind.scale))
            })
            .collect()
    }

    /// How far line `place`'s paint lands, when it paints.
    fn reach(place: &Place, reaches: &[Option<f32>]) -> Option<f32> {
        match place.kind {
            Some(kind) => reaches[kind].map(|reach| reach + place.apart * 0.25),
            None => Some(place.reach),
        }
    }
}

/// How far a legacy line's paint lands from its samples, whose widest
/// share of the brush is `width`.
fn legacy_reach(tip: &Tip, width: f32, flicked: bool) -> f32 {
    let radius = (tip.size * 0.5 * width.max(0.0)).max(1.0);
    let scatter = tip.scatter.max(0.0) * radius * 2.0;
    let flick = if flicked {
        (tip.size * 4.0 + 16.0).min(120.0)
    } else {
        0.0
    };
    radius * std::f32::consts::SQRT_2 + tip.aa.edge() + scatter + flick + 3.0
}

/// What is known of every run of `runs`, the ones not yet looked at
/// worked out now, side by side when they are many.
pub(super) fn indexes(runs: &[Arc<Run>]) -> Vec<Arc<Index>> {
    let missing: Vec<&Arc<Run>> = runs
        .iter()
        .filter(|run| run.noted::<Index>().is_none())
        .collect();
    if missing.len() > 8 {
        split(&missing, |run| drop(run.note(Index::of)));
    }
    runs.iter().map(|run| run.note(Index::of)).collect()
}

/// Lines the same everywhere: a run with where its first line stands.
fn walk(geometry: &Geometry) -> Vec<(usize, Arc<Index>)> {
    let mut before = 0;
    indexes(geometry.runs().unwrap_or_default())
        .into_iter()
        .map(|index| {
            let first = before;
            before += index.places.len();
            (first, index)
        })
        .collect()
}

/// `geometry`, or the same lines in runs when it is not kept in them.
pub(super) fn in_runs(geometry: &Geometry) -> std::borrow::Cow<'_, Geometry> {
    if geometry.runs().is_some() || geometry.count(Domain::Primitive) == 0 {
        return std::borrow::Cow::Borrowed(geometry);
    }
    // Older points in another order: written anew they are in runs.
    let runs = geometry.clone().into_runs();
    std::borrow::Cow::Owned(if runs.runs().is_some() {
        runs
    } else {
        super::to_geometry(&super::lines(geometry))
    })
}

/// The lines (their places in [`super::lines`]) whose path comes within
/// `reach` pixels of the box `rect`, and `extra` times their brush size
/// more: a few that do not, none that do left out.
#[must_use]
pub fn near(geometry: &Geometry, rect: Box4, reach: f32, extra: f32) -> Vec<usize> {
    let mut out = Vec::new();
    for (first, index) in walk(geometry) {
        if !meet(grown(index.path, reach + index.size * extra), rect) {
            continue;
        }
        out.extend(
            index
                .places
                .iter()
                .enumerate()
                .filter(|(_, place)| meet(grown(place.path, reach + place.size * extra), rect))
                .map(|(at, _)| first + at),
        );
    }
    out
}

/// Shows `see` the place and the points (x, y and a zero) of each line
/// whose path comes into the box `rect`.
pub fn paths(geometry: &Geometry, rect: [f32; 4], mut see: impl FnMut(usize, &[[f64; 3]])) {
    let geometry = in_runs(geometry);
    let runs = geometry.runs().unwrap_or_default();
    for ((first, index), run) in walk(&geometry).iter().zip(runs) {
        if !meet(index.path, rect) {
            continue;
        }
        let run = run.geometry();
        for (at, (place, prim)) in index.places.iter().zip(run.prims()).enumerate() {
            if meet(place.path, rect) {
                let from = prim.start as usize;
                see(first + at, &run.points()[from..from + prim.count as usize]);
            }
        }
    }
}

/// Shows `see` each control point, and whether it is a corner, of the
/// lines whose path comes into the box `rect`.
pub fn controls(geometry: &Geometry, rect: [f32; 4], mut see: impl FnMut([f32; 2], bool)) {
    let geometry = in_runs(geometry);
    let library = library(&geometry);
    let runs = geometry.runs().unwrap_or_default();
    for ((_, index), run) in walk(&geometry).iter().zip(runs) {
        if !meet(index.path, rect) {
            continue;
        }
        let controls = index.controls.get_or_init(|| {
            super::store::flat_lines(run.geometry(), &library)
                .iter()
                .map(|line| {
                    line.controls()
                        .into_iter()
                        .map(|at| (line.samples[at].at, line.is_corner(at)))
                        .collect()
                })
                .collect()
        });
        for (controls, place) in controls.iter().zip(&index.places) {
            if meet(place.path, rect) {
                for (at, corner) in controls {
                    see(*at, *corner);
                }
            }
        }
    }
}

/// The line of `geometry` nearest `at`, within `reach`, and how far
/// along it: what [`crate::correct::line_at`] finds among all of them,
/// reading only the ones near.
#[must_use]
pub fn line_near(geometry: &Geometry, at: [f32; 2], reach: f32) -> Option<(usize, f32)> {
    let geometry = in_runs(geometry);
    let candidates = near(&geometry, [at[0], at[1], at[0], at[1]], reach, 0.0);
    super::some(&geometry, &candidates)
        .iter()
        .filter_map(|(index, line)| {
            let arcs = arcs(&line.samples);
            let along = touch(&line.samples, &arcs, at, reach)?;
            let away = super::distance(super::at_arc(&line.samples, &arcs, along).at, at);
            Some(((*index, along), away))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(hit, _)| hit)
}

/// The box around the paths of the lines at `picked`
/// ([`super::bounds`]), from what is known of them.
#[must_use]
pub fn bounds_of(geometry: &Geometry, picked: &[usize]) -> Option<[f32; 4]> {
    let geometry = in_runs(geometry);
    let walked = walk(&geometry);
    let rect = picked
        .iter()
        .filter_map(|at| {
            let run = walked
                .partition_point(|(first, _)| first <= at)
                .checked_sub(1)?;
            let (first, index) = &walked[run];
            Some(index.places.get(at - first)?.path)
        })
        .fold(NOTHING, join);
    (rect[0] <= rect[2]).then_some(rect)
}

/// Whether Sue can paint every line of `geometry` again
/// ([`super::can_replay`]).
#[must_use]
pub fn replayable(geometry: &Geometry) -> bool {
    let geometry = in_runs(geometry);
    let library = library(&geometry);
    let mut checked: HashMap<ContentHash, bool> = HashMap::new();
    walk(&geometry).iter().all(|(_, index)| {
        index.kinds.iter().all(|kind| {
            kind.engine == replay::ENGINE as i32
                && *checked
                    .entry(kind.brush)
                    .or_insert_with(|| library.get(&kind.brush).is_some_and(|known| known.whole))
        })
    })
}

/// How a line is painted, for the order it can be in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Way {
    /// By the brush engine, on its own.
    Dry,
    /// By the brush engine, reading the picture under it.
    Wet,
    /// By the legacy engine, tile by tile.
    Legacy,
    /// By the legacy engine, reading the picture under it.
    LegacyWet,
}

impl Way {
    /// It reads what is under it, so all of its way has to be painted.
    pub const fn reads(self) -> bool {
        matches!(self, Self::Wet | Self::LegacyWet)
    }
}

/// The lines of a layer that may paint in some of its tiles.
pub(super) struct Near {
    walked: Vec<(usize, Arc<Index>)>,
    library: Arc<Library>,
}

/// A line that may paint in the tiles asked about.
#[derive(Clone, Copy, Debug)]
pub(super) struct Found {
    /// Its place in the layer.
    pub at: usize,
    pub way: Way,
    /// How far its paint lands from its samples.
    pub reach: f32,
}

impl Near {
    pub fn new(geometry: &Geometry) -> Self {
        Self {
            walked: walk(geometry),
            library: library(geometry),
        }
    }

    fn way(&self, index: &Index, place: &Place) -> Way {
        match place.kind {
            Some(kind) => {
                let mixes = self
                    .library
                    .get(&index.kinds[kind].brush)
                    .is_some_and(|known| known.mixes);
                if mixes { Way::Wet } else { Way::Dry }
            }
            None if place.mixes => Way::LegacyWet,
            None => Way::Legacy,
        }
    }

    /// The brush of the line at `at`, when it is one of the brush engine.
    pub fn brush(&self, at: usize) -> Option<&super::store::Known> {
        let run = self
            .walked
            .partition_point(|(first, _)| *first <= at)
            .checked_sub(1)?;
        let (first, index) = &self.walked[run];
        let kind = index.places.get(at - first)?.kind?;
        self.library
            .get(&index.kinds[kind].brush)
            .map(|known| &**known)
    }

    /// The lines whose paint may lie in `tiles`, in order.
    pub fn touching(&self, tiles: &TileSet) -> Vec<Found> {
        let mut out = Vec::new();
        if tiles.is_empty() {
            return out;
        }
        let all = tiles.rect();
        let all = [all.x0, all.y0, all.x1, all.y1].map(|v| v as f32);
        for (first, index) in &self.walked {
            let reaches = index.reaches(&self.library);
            let most = index
                .places
                .iter()
                .filter_map(|place| Index::reach(place, &reaches))
                .fold(0.0, f32::max);
            // A symmetry ruler's copies lie anywhere.
            let copied = index.places.iter().any(|place| !place.copies.is_empty());
            if !copied && !meet(grown(index.path, most), all) {
                continue;
            }
            for (at, place) in index.places.iter().enumerate() {
                let Some(reach) = Index::reach(place, &reaches) else {
                    continue;
                };
                if place.path[0] <= place.path[2]
                    && place.boxes(reach).any(|rect| tiles.meets(pixels(rect)))
                {
                    out.push(Found {
                        at: first + at,
                        way: self.way(index, place),
                        reach,
                    });
                }
            }
        }
        out
    }

    /// How line `at` is painted, when it paints anything.
    pub fn found(&self, at: usize) -> Option<Found> {
        let run = self
            .walked
            .partition_point(|(first, _)| *first <= at)
            .checked_sub(1)?;
        let (first, index) = &self.walked[run];
        let place = index.places.get(at - first)?;
        let reach = Index::reach(place, &index.reaches(&self.library))?;
        Some(Found {
            at,
            way: self.way(index, place),
            reach,
        })
    }
}

/// The boxes all paint of `line` lies in, `reach` from its samples: one
/// for each copy.
pub(super) fn line_boxes(line: &Line, reach: f32) -> Vec<PixelRect> {
    let once = [SAME];
    let copies: &[Copy2D] = if line.copies.is_empty() {
        &once
    } else {
        &line.copies
    };
    copies
        .iter()
        .map(|copy| {
            let path = around(line.samples.iter().map(|sample| through(copy, sample.at)));
            pixels(grown(path, reach))
        })
        .collect()
}

/// The tiles of `within` within `reach` of the way `line` runs, each
/// copy of it: all its paint there lies in them.
pub(super) fn corridor(line: &Line, reach: f32, within: PixelRect, out: &mut Vec<TileKey>) {
    let once = [SAME];
    let copies: &[Copy2D] = if line.copies.is_empty() {
        &once
    } else {
        &line.copies
    };
    for copy in copies {
        let mut last: Option<[f32; 2]> = None;
        for sample in &line.samples {
            let at = through(copy, sample.at);
            let from = last.unwrap_or(at);
            last = Some(at);
            // A long way at a slant is taken in steps, or its box would
            // be most of the layer.
            let far = (at[0] - from[0]).hypot(at[1] - from[1]);
            if !far.is_finite() {
                continue;
            }
            let steps = (far / (TILE as f32 * 2.0)).ceil().clamp(1.0, 4096.0) as usize;
            for step in 0..steps {
                let part = |t: usize| {
                    let t = t as f32 / steps as f32;
                    [
                        from[0] + (at[0] - from[0]) * t,
                        from[1] + (at[1] - from[1]) * t,
                    ]
                };
                let rect = pixels(grown(around([part(step), part(step + 1)]), reach));
                let rect = PixelRect {
                    x0: rect.x0.max(within.x0),
                    y0: rect.y0.max(within.y0),
                    x1: rect.x1.min(within.x1),
                    y1: rect.y1.min(within.y1),
                };
                out.extend(TileSet::of_rect(rect).keys());
            }
        }
        if out.len() > 1 << 16 {
            out.sort_unstable();
            out.dedup();
        }
    }
    out.sort_unstable();
    out.dedup();
}
