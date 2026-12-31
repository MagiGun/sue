//! Geometry and transforms. 3D modeling, sculpting, CAD and BIM, vector
//! illustration, 2D rigging, game levels and point clouds all describe
//! shapes as points joined into primitives, with named attributes on each
//! domain (a normal per point, a UV per vertex, a material per face, a
//! layer name for the whole thing). [`Geometry`] stores exactly that, in
//! double precision so CAD stays exact at building scale. [`Transform`]
//! places any entity in 2D or 3D space.

use std::any::Any;
use std::collections::BTreeMap;
use std::ops::Range;
use std::sync::{Arc, OnceLock};

use sue_core::codec::{CodecError, Reader, Writer};
use sue_core::{ComponentType, CoreError, MeshBuffer3D, Shared};

/// What a primitive's vertices mean.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrimKind {
    /// A closed polygon (a face).
    Polygon,
    /// An open polyline.
    Polyline,
    /// A cubic Bezier chain, `3n + 1` vertices, open or closed.
    Bezier {
        /// The end joins the start.
        closed: bool,
    },
}

/// One primitive: a run of vertices.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Prim {
    /// First vertex.
    pub start: u32,
    /// Number of vertices.
    pub count: u32,
    /// What it is.
    pub kind: PrimKind,
}

/// Where an attribute lives.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Domain {
    /// One value per point.
    Point,
    /// One value per vertex (a point's use in a primitive).
    Vertex,
    /// One value per primitive.
    Primitive,
    /// One value for the whole geometry.
    Detail,
}

/// Attribute values, `width` numbers per element.
#[derive(Clone, Debug, PartialEq)]
pub enum AttributeData {
    /// 32-bit floats (normals, UVs, colors, weights).
    Float {
        /// Numbers per element.
        width: u8,
        /// The numbers.
        values: Vec<f32>,
    },
    /// 32-bit integers (ids, material indices, flags).
    Int {
        /// Numbers per element.
        width: u8,
        /// The numbers.
        values: Vec<i32>,
    },
    /// Text (names, layer, part numbers).
    Text(Vec<String>),
}

impl AttributeData {
    /// Number of elements.
    #[must_use]
    pub fn len(&self) -> usize {
        match self {
            Self::Float { width, values } => values.len() / usize::from((*width).max(1)),
            Self::Int { width, values } => values.len() / usize::from((*width).max(1)),
            Self::Text(values) => values.len(),
        }
    }

    /// `true` if there are no elements.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// Points, primitives and attributes. Snapshots and duplicates share
/// point coordinates, connectivity and each attribute independently.
/// Editing positions never copies the connectivity or UV data.
///
/// Many separate open lines (a vector layer) are kept in [`Run`]s of a
/// few dozen lines each, so putting one line in, taking one out or
/// changing one costs what that run holds, however many lines there are,
/// and a snapshot taken for a save shares every run that did not change
/// ([`Self::splice`]). It reads, compares and saves the same either way.
#[derive(Clone, Default)]
pub struct Geometry {
    points: Shared<Vec<[f64; 3]>>,
    topology: Shared<Topology>,
    /// Every attribute, or only those of the whole when it is in runs.
    attributes: BTreeMap<(Domain, String), Shared<AttributeData>>,
    runs: Option<Runs>,
    note: Note,
}

/// These arrays are always written together when adding a primitive.
#[derive(Clone, Debug, Default, PartialEq)]
struct Topology {
    vertices: Vec<u32>,
    prims: Vec<Prim>,
}

impl Topology {
    /// Whether every primitive is an open polyline over points of its
    /// own, all of them in order: separate lines, one after another.
    fn is_lines(&self, points: usize) -> bool {
        let mut at = 0_u32;
        self.vertices.len() == points
            && self.prims.iter().all(|prim| {
                let next = prim.start == at && prim.kind == PrimKind::Polyline;
                at = at.saturating_add(prim.count);
                next
            })
            && at as usize == points
            && self
                .vertices
                .iter()
                .enumerate()
                .all(|(at, vertex)| *vertex as usize == at)
    }
}

/// What someone worked out about a piece of geometry and wants to find
/// again while it stays as it is (where its lines lie, its brushes read).
/// Never saved or compared.
#[derive(Clone, Default)]
struct Note(OnceLock<Arc<dyn Any + Send + Sync>>);

impl Note {
    fn get<T: Any + Send + Sync>(&self, make: impl FnOnce() -> T) -> Arc<T> {
        if let Some(kept) = self.0.get()
            && let Ok(kept) = Arc::clone(kept).downcast::<T>()
        {
            return kept;
        }
        let made = Arc::new(make());
        // Another kind of note may be here already: it stays.
        let _ = self.0.set(Arc::clone(&made) as Arc<dyn Any + Send + Sync>);
        made
    }
}

/// How many lines a run holds at most.
const RUN_LINES: usize = 64;
/// How many points a run holds at most, unless one line alone has more.
const RUN_POINTS: usize = 4096;

/// Some of the lines of a [`Geometry`], in order, with their attributes.
#[derive(Clone)]
pub struct Run {
    geometry: Geometry,
    note: Note,
}

impl Run {
    fn new(geometry: Geometry) -> Arc<Self> {
        Arc::new(Self {
            geometry,
            note: Note::default(),
        })
    }

    /// The lines as geometry of their own, without the attributes of the
    /// whole ([`Domain::Detail`]).
    #[must_use]
    pub fn geometry(&self) -> &Geometry {
        &self.geometry
    }

    /// What [`Self::note`] worked out, if it did.
    #[must_use]
    pub fn noted<T: Any + Send + Sync>(&self) -> Option<Arc<T>> {
        Arc::clone(self.note.0.get()?).downcast().ok()
    }

    /// What `make` works out about this run, worked out once: a run never
    /// changes, an edit puts another in its place.
    pub fn note<T: Any + Send + Sync>(&self, make: impl FnOnce(&Geometry) -> T) -> Arc<T> {
        self.note.get(|| make(&self.geometry))
    }
}

/// The runs of a [`Geometry`] that holds separate lines.
#[derive(Clone)]
struct Runs {
    list: Shared<Vec<Arc<Run>>>,
    points: usize,
    prims: usize,
    /// All of them in one piece, for who reads the whole at once.
    joined: OnceLock<Box<Geometry>>,
}

impl Runs {
    fn new(list: Vec<Arc<Run>>) -> Self {
        Self {
            points: list.iter().map(|run| run.geometry.points.len()).sum(),
            prims: list.iter().map(|run| run.geometry.prims().len()).sum(),
            list: Shared::new(list),
            joined: OnceLock::new(),
        }
    }
}

/// Appends the values of `from` at the elements `range` to `to`, which
/// holds the same type.
fn extend(to: &mut AttributeData, from: &AttributeData, range: &Range<usize>) -> bool {
    match (to, from) {
        (
            AttributeData::Float { width, values },
            AttributeData::Float {
                width: other,
                values: from,
            },
        ) if width == other => {
            let width = usize::from(*width);
            values.extend_from_slice(&from[range.start * width..range.end * width]);
        }
        (
            AttributeData::Int { width, values },
            AttributeData::Int {
                width: other,
                values: from,
            },
        ) if width == other => {
            let width = usize::from(*width);
            values.extend_from_slice(&from[range.start * width..range.end * width]);
        }
        (AttributeData::Text(values), AttributeData::Text(from)) => {
            values.extend_from_slice(&from[range.clone()]);
        }
        _ => return false,
    }
    true
}

/// Lines being put together from parts of others.
#[derive(Default)]
struct Joining {
    points: Vec<[f64; 3]>,
    topology: Topology,
    attributes: Vec<((Domain, String), AttributeData)>,
    started: bool,
}

impl Joining {
    /// Adds the lines `prims` of `from` (flat, separate lines); `false`
    /// when its attributes are not the ones of the lines here already.
    fn add(&mut self, from: &Geometry, prims: Range<usize>) -> bool {
        if prims.is_empty() {
            return true;
        }
        let list = &from.topology.prims[prims.clone()];
        let points =
            list[0].start as usize..list.last().map_or(0, |prim| prim.start + prim.count) as usize;
        if !self.started {
            self.started = true;
            self.attributes = from
                .attributes
                .iter()
                .filter(|((domain, _), _)| *domain != Domain::Detail)
                .map(|(key, data)| {
                    let empty = match &**data {
                        AttributeData::Float { width, .. } => AttributeData::Float {
                            width: *width,
                            values: Vec::new(),
                        },
                        AttributeData::Int { width, .. } => AttributeData::Int {
                            width: *width,
                            values: Vec::new(),
                        },
                        AttributeData::Text(_) => AttributeData::Text(Vec::new()),
                    };
                    (key.clone(), empty)
                })
                .collect();
        }
        let mut kept = self.attributes.iter_mut();
        for (key, data) in &from.attributes {
            let range = match key.0 {
                Domain::Point | Domain::Vertex => &points,
                Domain::Primitive => &prims,
                Domain::Detail => continue,
            };
            let Some((name, to)) = kept.next() else {
                return false;
            };
            if name != key || !extend(to, data, range) {
                return false;
            }
        }
        if kept.next().is_some() {
            return false;
        }
        let shift = self.points.len();
        for prim in list {
            self.topology.prims.push(Prim {
                start: prim.start - points.start as u32 + shift as u32,
                ..*prim
            });
        }
        self.points.extend_from_slice(&from.points[points]);
        self.topology
            .vertices
            .extend(shift as u32..self.points.len() as u32);
        true
    }

    fn finish(self) -> Geometry {
        Geometry {
            points: Shared::new(self.points),
            topology: Shared::new(self.topology),
            attributes: self
                .attributes
                .into_iter()
                .map(|(key, data)| (key, Shared::new(data)))
                .collect(),
            runs: None,
            note: Note::default(),
        }
    }
}

impl std::fmt::Debug for Geometry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let whole = self.whole();
        f.debug_struct("Geometry")
            .field("points", &whole.points)
            .field("topology", &whole.topology)
            .field("attributes", &whole.attributes)
            .finish()
    }
}

impl PartialEq for Geometry {
    fn eq(&self, other: &Self) -> bool {
        // Not kept: a comparison should not leave a copy of a layer.
        let whole = |geometry: &Self| geometry.runs.is_some().then(|| geometry.join());
        let (a, b) = (whole(self), whole(other));
        let (a, b) = (a.as_ref().unwrap_or(self), b.as_ref().unwrap_or(other));
        a.points == b.points && a.topology == b.topology && a.attributes == b.attributes
    }
}

impl Geometry {
    /// Empty geometry.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The runs of lines it is kept in, when it is ([`Self::into_runs`]).
    #[must_use]
    pub fn runs(&self) -> Option<&[Arc<Run>]> {
        self.runs.as_ref().map(|runs| runs.list.as_slice())
    }

    /// The same geometry kept in runs, when it is separate open lines one
    /// after another (at least one) and nothing else.
    #[must_use]
    pub fn into_runs(mut self) -> Self {
        if self.runs.is_some()
            || self.topology.prims.is_empty()
            || !self.topology.is_lines(self.points.len())
        {
            return self;
        }
        let Some(list) = cut(&[(&self, 0..self.topology.prims.len())]) else {
            return self;
        };
        self.runs = Some(Runs::new(list));
        self.points = Shared::default();
        self.topology = Shared::default();
        self.attributes
            .retain(|(domain, _), _| *domain == Domain::Detail);
        self
    }

    /// The run the line `at` is in, and which of its lines it is.
    #[must_use]
    pub fn run_of(&self, at: usize) -> Option<(usize, usize)> {
        let mut before = 0;
        for (index, run) in self.runs()?.iter().enumerate() {
            let next = before + run.geometry.topology.prims.len();
            if at < next {
                return Some((index, at - before));
            }
            before = next;
        }
        None
    }

    /// The lines `prims` as geometry of their own, without the attributes
    /// of the whole; `None` when this is not kept in runs.
    #[must_use]
    pub fn slice(&self, prims: Range<usize>) -> Option<Self> {
        let runs = self.runs()?;
        let mut out = Joining::default();
        let mut before = 0;
        for run in runs {
            let count = run.geometry.topology.prims.len();
            let from = prims.start.clamp(before, before + count) - before;
            let to = prims.end.clamp(before, before + count) - before;
            if from < to && !out.add(&run.geometry, from..to) {
                return None;
            }
            before += count;
            if before >= prims.end {
                break;
            }
        }
        Some(out.finish())
    }

    /// Puts the lines `with` (flat, as [`Self::slice`] and
    /// [`Self::into_runs`] take them) in place of the lines `prims`. Only
    /// the runs that hold those are made again; the attributes of the
    /// whole stay. `false`, and nothing changed, when this is not kept in
    /// runs, `with` is not separate lines with the same attributes, or no
    /// line would be left.
    pub fn splice(&mut self, prims: Range<usize>, with: &Self) -> bool {
        let Some(runs) = &self.runs else {
            return false;
        };
        let joined;
        let with = if with.runs.is_some() {
            joined = with.join();
            &joined
        } else {
            with
        };
        let added = with.topology.prims.len();
        if prims.start > prims.end
            || prims.end > runs.prims
            || runs.prims - prims.len() + added == 0
            || !with.topology.is_lines(with.points.len())
        {
            return false;
        }
        // The runs the lines are in: a line added at the end goes into
        // the last one.
        let (mut first, mut before) = (0, 0);
        let count = |run: &Arc<Run>| run.geometry.topology.prims.len();
        while first + 1 < runs.list.len() && before + count(&runs.list[first]) <= prims.start {
            before += count(&runs.list[first]);
            first += 1;
        }
        let (mut last, mut end) = (first, before + count(&runs.list[first]));
        while end < prims.end {
            last += 1;
            end += count(&runs.list[last]);
        }
        let mut parts: Vec<(&Self, Range<usize>)> = Vec::new();
        let left = prims.start - before;
        let right = count(&runs.list[last]) - (end - prims.end);
        // Little is left of them: the run before takes it in.
        if first > 0
            && left + added + (end - prims.end) + count(&runs.list[first - 1]) <= RUN_LINES / 2
        {
            let run = &runs.list[first - 1];
            parts.push((&run.geometry, 0..count(run)));
        }
        let from = first - parts.len();
        parts.push((&runs.list[first].geometry, 0..left));
        parts.push((with, 0..added));
        parts.push((&runs.list[last].geometry, right..count(&runs.list[last])));
        let Some(made) = cut(&parts) else {
            return false;
        };
        let taken: usize = runs.list[from..=last]
            .iter()
            .map(|run| run.geometry.points.len())
            .sum();
        let put: usize = made.iter().map(|run| run.geometry.points.len()).sum();
        let Some(runs) = &mut self.runs else {
            return false;
        };
        runs.points = runs.points - taken + put;
        runs.prims = runs.prims - prims.len() + added;
        runs.joined = OnceLock::new();
        runs.list.make_mut().splice(from..=last, made);
        true
    }

    /// The same lines with `change` made to each run's geometry (its
    /// attributes; the lines themselves must stay). `false`, and nothing
    /// changed, when this is not kept in runs or a run would no longer be
    /// the lines it was.
    pub fn change_runs(&mut self, mut change: impl FnMut(&mut Self)) -> bool {
        let Some(runs) = &self.runs else {
            return false;
        };
        let mut list = Vec::with_capacity(runs.list.len());
        for run in runs.list.iter() {
            let mut geometry = run.geometry.clone();
            change(&mut geometry);
            if geometry.runs.is_some() || geometry.topology != run.geometry.topology {
                return false;
            }
            list.push(Run::new(geometry));
        }
        self.runs = Some(Runs::new(list));
        true
    }

    /// Takes the attribute `name` off `domain`.
    pub fn remove_attribute(&mut self, domain: Domain, name: &str) -> Option<AttributeData> {
        if domain != Domain::Detail {
            self.flatten();
        }
        self.forget();
        self.attributes
            .remove(&(domain, name.to_owned()))
            .map(Shared::into_inner)
    }

    /// The text `name` of the whole, to add to or cut: copied first only
    /// while a snapshot shares it.
    pub fn detail_text_mut(&mut self, name: &str) -> Option<&mut String> {
        self.forget();
        let data = self
            .attributes
            .get_mut(&(Domain::Detail, name.to_owned()))?;
        if !matches!(&**data, AttributeData::Text(values) if values.len() == 1) {
            return None;
        }
        match data.make_mut() {
            AttributeData::Text(values) => values.first_mut(),
            _ => None,
        }
    }

    /// The names of the attributes of the whole ([`Domain::Detail`]).
    pub fn detail_names(&self) -> impl Iterator<Item = &str> {
        self.attributes
            .keys()
            .filter(|(domain, _)| *domain == Domain::Detail)
            .map(|(_, name)| name.as_str())
    }

    /// Another handle to an attribute of the whole.
    #[must_use]
    pub fn detail(&self, name: &str) -> Option<Shared<AttributeData>> {
        self.attributes
            .get(&(Domain::Detail, name.to_owned()))
            .cloned()
    }

    /// Puts `data`, one element, as the attribute `name` of the whole
    /// (`None` takes it away), answering the one it replaces.
    pub fn swap_detail(
        &mut self,
        name: &str,
        data: Option<Shared<AttributeData>>,
    ) -> Option<Shared<AttributeData>> {
        self.forget();
        let key = (Domain::Detail, name.to_owned());
        match data {
            Some(data) => self.attributes.insert(key, data),
            None => self.attributes.remove(&key),
        }
    }

    /// What `make` works out about the attributes of the whole, worked
    /// out once and carried along until one of them changes.
    pub fn note<T: Any + Send + Sync>(&self, make: impl FnOnce(&Self) -> T) -> Arc<T> {
        self.note.get(|| make(self))
    }

    /// Keeps `note` as what [`Self::note`] finds.
    pub fn set_note<T: Any + Send + Sync>(&mut self, note: Arc<T>) {
        self.note = Note::default();
        let _ = self.note.0.set(note);
    }

    /// Something about the whole changed.
    fn forget(&mut self) {
        self.note = Note::default();
        if let Some(runs) = &mut self.runs {
            runs.joined = OnceLock::new();
        }
    }

    /// Everything in one piece.
    fn join(&self) -> Self {
        let Some(runs) = &self.runs else {
            return self.clone();
        };
        let mut out = Joining::default();
        out.points.reserve(runs.points);
        out.topology.vertices.reserve(runs.points);
        out.topology.prims.reserve(runs.prims);
        for run in runs.list.iter() {
            // Every run has the attributes of the first: it was let in so.
            out.add(&run.geometry, 0..run.geometry.topology.prims.len());
        }
        let mut whole = out.finish();
        whole.attributes.extend(
            self.attributes
                .iter()
                .map(|(key, data)| (key.clone(), data.clone())),
        );
        whole
    }

    /// Everything in one piece, kept for the next one who asks.
    fn whole(&self) -> &Self {
        match &self.runs {
            Some(runs) => runs.joined.get_or_init(|| Box::new(self.join())),
            None => self,
        }
    }

    /// Goes back to one piece, to be changed anywhere.
    fn flatten(&mut self) {
        if let Some(runs) = &mut self.runs {
            let joined = runs.joined.take();
            let whole = joined.map_or_else(|| self.join(), |joined| *joined);
            *self = whole;
        }
    }

    /// Adds a point, returning its index.
    ///
    /// # Panics
    /// Past `u32::MAX` points.
    pub fn add_point(&mut self, position: [f64; 3]) -> u32 {
        self.flatten();
        self.points.make_mut().push(position);
        u32::try_from(self.points.len() - 1).expect("too many points")
    }

    /// Adds a primitive over existing points.
    ///
    /// # Errors
    /// [`CoreError::InvalidBuffer`] for an unknown point, too few vertices
    /// or a Bezier chain without `3n + 1` vertices.
    pub fn add_prim(&mut self, kind: PrimKind, points: &[u32]) -> Result<u32, CoreError> {
        self.flatten();
        if points
            .iter()
            .any(|point| *point as usize >= self.points.len())
        {
            return Err(CoreError::InvalidBuffer("primitive names a missing point"));
        }
        let minimum = match kind {
            PrimKind::Polygon => 3,
            PrimKind::Polyline | PrimKind::Bezier { .. } => 2,
        };
        if points.len() < minimum {
            return Err(CoreError::InvalidBuffer("primitive has too few vertices"));
        }
        if matches!(kind, PrimKind::Bezier { .. }) && !(points.len() - 1).is_multiple_of(3) {
            return Err(CoreError::InvalidBuffer(
                "a Bezier chain needs 3n + 1 vertices",
            ));
        }
        let start = u32::try_from(self.topology.vertices.len())
            .map_err(|_| CoreError::InvalidBuffer("too many vertices"))?;
        let topology = self.topology.make_mut();
        topology.vertices.extend_from_slice(points);
        topology.prims.push(Prim {
            start,
            count: points.len() as u32,
            kind,
        });
        Ok(topology.prims.len() as u32 - 1)
    }

    /// Point positions.
    #[must_use]
    pub fn points(&self) -> &[[f64; 3]] {
        &self.whole().points
    }

    /// Point positions, mutably (the count is fixed).
    pub fn points_mut(&mut self) -> &mut [[f64; 3]] {
        self.flatten();
        self.points.make_mut()
    }

    /// The primitives.
    #[must_use]
    pub fn prims(&self) -> &[Prim] {
        &self.whole().topology.prims
    }

    /// The points of primitive `prim`.
    #[must_use]
    pub fn prim_points(&self, prim: &Prim) -> &[u32] {
        &self.whole().topology.vertices[prim.start as usize..(prim.start + prim.count) as usize]
    }

    /// Number of elements in `domain`.
    #[must_use]
    pub fn count(&self, domain: Domain) -> usize {
        if let Some(runs) = &self.runs {
            return match domain {
                Domain::Point | Domain::Vertex => runs.points,
                Domain::Primitive => runs.prims,
                Domain::Detail => 1,
            };
        }
        match domain {
            Domain::Point => self.points.len(),
            Domain::Vertex => self.topology.vertices.len(),
            Domain::Primitive => self.topology.prims.len(),
            Domain::Detail => 1,
        }
    }

    /// Sets an attribute, returning the previous one.
    ///
    /// # Errors
    /// [`CoreError::InvalidBuffer`] if it does not have one element per
    /// member of `domain`.
    pub fn set_attribute(
        &mut self,
        domain: Domain,
        name: impl Into<String>,
        data: AttributeData,
    ) -> Result<Option<AttributeData>, CoreError> {
        let width_ok = match &data {
            AttributeData::Float { width, values } => {
                *width > 0 && values.len().is_multiple_of(usize::from(*width))
            }
            AttributeData::Int { width, values } => {
                *width > 0 && values.len().is_multiple_of(usize::from(*width))
            }
            AttributeData::Text(_) => true,
        };
        if !width_ok || data.len() != self.count(domain) {
            return Err(CoreError::InvalidBuffer(
                "attribute size does not match its domain",
            ));
        }
        if domain != Domain::Detail {
            self.flatten();
        }
        self.forget();
        Ok(self
            .attributes
            .insert((domain, name.into()), Shared::new(data))
            .map(Shared::into_inner))
    }

    /// The attribute `name` on `domain`.
    #[must_use]
    pub fn attribute(&self, domain: Domain, name: &str) -> Option<&AttributeData> {
        let place = if domain == Domain::Detail {
            self
        } else {
            self.whole()
        };
        place
            .attributes
            .get(&(domain, name.to_owned()))
            .map(|data| &**data)
    }

    /// Every attribute.
    pub fn attributes(&self) -> impl Iterator<Item = (Domain, &str, &AttributeData)> {
        self.whole()
            .attributes
            .iter()
            .map(|((domain, name), data)| (*domain, name.as_str(), &**data))
    }

    /// The axis-aligned bounds, if there are points.
    #[must_use]
    pub fn bounds(&self) -> Option<([f64; 3], [f64; 3])> {
        if let Some(runs) = &self.runs {
            return runs
                .list
                .iter()
                .filter_map(|run| run.geometry.bounds())
                .reduce(|(low, high), (l, h)| {
                    (
                        std::array::from_fn(|axis| low[axis].min(l[axis])),
                        std::array::from_fn(|axis| high[axis].max(h[axis])),
                    )
                });
        }
        let first = *self.points.first()?;
        Some(
            self.points
                .iter()
                .fold((first, first), |(low, high), point| {
                    (
                        [
                            low[0].min(point[0]),
                            low[1].min(point[1]),
                            low[2].min(point[2]),
                        ],
                        [
                            high[0].max(point[0]),
                            high[1].max(point[1]),
                            high[2].max(point[2]),
                        ],
                    )
                }),
        )
    }

    /// Moves every point by `transform`.
    pub fn transform(&mut self, transform: &Transform) {
        for point in self.points_mut() {
            *point = transform.apply(*point);
        }
    }

    /// The polygons as a GPU triangle mesh (fan triangulation, so convex
    /// faces are exact). Polylines and curves are skipped.
    #[must_use]
    pub fn to_mesh(&self) -> MeshBuffer3D {
        let positions = self
            .points()
            .iter()
            .map(|point| point.map(|value| value as f32))
            .collect();
        let mut indices = Vec::new();
        for prim in self
            .prims()
            .iter()
            .filter(|prim| prim.kind == PrimKind::Polygon)
        {
            let points = self.prim_points(prim);
            for pair in points[1..].windows(2) {
                indices.extend([points[0], pair[0], pair[1]]);
            }
        }
        MeshBuffer3D::new(positions, indices).unwrap_or_default()
    }
}

/// The lines of `parts` (flat geometry and which of its lines), one after
/// another, in runs; `None` when they do not all have the same attributes.
fn cut(parts: &[(&Geometry, Range<usize>)]) -> Option<Vec<Arc<Run>>> {
    let mut out = Vec::new();
    let mut run = Joining::default();
    for (geometry, prims) in parts {
        let list = &geometry.topology.prims;
        let mut from = prims.start;
        while from < prims.end {
            // As many lines as still fit.
            let mut to = from;
            let (mut lines, mut points) = (run.topology.prims.len(), run.points.len());
            while to < prims.end {
                let more = list[to].count as usize;
                if lines > 0 && (lines >= RUN_LINES || points + more > RUN_POINTS) {
                    break;
                }
                lines += 1;
                points += more;
                to += 1;
            }
            if !run.add(geometry, from..to) {
                return None;
            }
            if to < prims.end {
                out.push(Run::new(std::mem::take(&mut run).finish()));
            }
            from = to;
        }
    }
    if run.started {
        out.push(Run::new(run.finish()));
    }
    let same = |a: &Arc<Run>, b: &Arc<Run>| {
        a.geometry.attributes.len() == b.geometry.attributes.len()
            && a.geometry
                .attributes
                .iter()
                .zip(&b.geometry.attributes)
                .all(|((a, x), (b, y))| {
                    a == b
                        && match (&**x, &**y) {
                            (
                                AttributeData::Float { width: a, .. },
                                AttributeData::Float { width: b, .. },
                            )
                            | (
                                AttributeData::Int { width: a, .. },
                                AttributeData::Int { width: b, .. },
                            ) => a == b,
                            (AttributeData::Text(_), AttributeData::Text(_)) => true,
                            _ => false,
                        }
                })
    };
    out.windows(2)
        .all(|pair| same(&pair[0], &pair[1]))
        .then_some(out)
}

/// What comes before an attribute's values in the encoding.
fn attribute_head((domain, name): &(Domain, String), data: &AttributeData, out: &mut Writer) {
    out.u8(domain_tag(*domain));
    out.str(name);
    match data {
        AttributeData::Float { width, .. } => {
            out.u8(0);
            out.u8(*width);
        }
        AttributeData::Int { width, .. } => {
            out.u8(1);
            out.u8(*width);
        }
        AttributeData::Text(_) => out.u8(2),
    }
}

/// The values of one attribute, from every piece it is in.
fn encode_values<'a, I: Iterator<Item = &'a AttributeData>>(
    pieces: impl Fn() -> I,
    out: &mut Writer,
) {
    out.len(
        pieces()
            .map(|data| match data {
                AttributeData::Float { values, .. } => values.len(),
                AttributeData::Int { values, .. } => values.len(),
                AttributeData::Text(values) => values.len(),
            })
            .sum(),
    );
    for data in pieces() {
        match data {
            AttributeData::Float { values, .. } => values.iter().for_each(|v| out.f32(*v)),
            AttributeData::Int { values, .. } => values
                .iter()
                .for_each(|value| out.varint_signed(i64::from(*value))),
            AttributeData::Text(values) => values.iter().for_each(|value| out.str(value)),
        }
    }
}

fn domain_tag(domain: Domain) -> u8 {
    match domain {
        Domain::Point => 0,
        Domain::Vertex => 1,
        Domain::Primitive => 2,
        Domain::Detail => 3,
    }
}

impl ComponentType for Geometry {
    const NAME: &'static str = "sue.geometry";
    const VERSION: u32 = 1;

    fn encode(&self, out: &mut Writer) {
        // One after another as if in one piece, whatever the runs.
        let pieces: Vec<&Self> = match &self.runs {
            Some(runs) => runs.list.iter().map(|run| &run.geometry).collect(),
            None => vec![self],
        };
        out.len(pieces.iter().map(|piece| piece.points.len() * 3).sum());
        for piece in &pieces {
            for value in piece.points.as_flattened() {
                out.f64(*value);
            }
        }
        out.len(
            pieces
                .iter()
                .map(|piece| piece.topology.vertices.len())
                .sum(),
        );
        let mut before = 0;
        for piece in &pieces {
            for vertex in &piece.topology.vertices {
                out.u32(vertex + before);
            }
            before += piece.points.len() as u32;
        }
        out.len(pieces.iter().map(|piece| piece.topology.prims.len()).sum());
        let mut before = 0;
        for piece in &pieces {
            for prim in &piece.topology.prims {
                out.u32(prim.start + before);
                out.u32(prim.count);
                out.u8(match prim.kind {
                    PrimKind::Polygon => 0,
                    PrimKind::Polyline => 1,
                    PrimKind::Bezier { closed: false } => 2,
                    PrimKind::Bezier { closed: true } => 3,
                });
            }
            before += piece.topology.vertices.len() as u32;
        }
        let first = self.runs.as_ref().and_then(|_| pieces.first());
        out.len(self.attributes.len() + first.map_or(0, |piece| piece.attributes.len()));
        // Those of the whole come last in the order they are kept in.
        for (key, data) in first.iter().flat_map(|piece| &piece.attributes) {
            attribute_head(key, data, out);
            let all = || {
                pieces
                    .iter()
                    .filter_map(|piece| piece.attributes.get(key).map(|data| &**data))
            };
            encode_values(all, out);
        }
        for (key, data) in &self.attributes {
            attribute_head(key, data, out);
            encode_values(|| std::iter::once(&**data), out);
        }
    }

    fn decode(_version: u32, input: &mut Reader<'_>) -> Result<Self, CodecError> {
        let flat = input.f64s()?;
        if flat.len() % 3 != 0 {
            return Err(input.error("point coordinates are not triples"));
        }
        let points = flat.as_chunks::<3>().0.to_vec();
        drop(flat);
        let count = input.len(4)?;
        let vertices = (0..count)
            .map(|_| input.u32())
            .collect::<Result<Vec<_>, _>>()?;
        if vertices
            .iter()
            .any(|vertex| *vertex as usize >= points.len())
        {
            return Err(input.error("a vertex names a missing point"));
        }
        let mut prims = Vec::new();
        for _ in 0..input.len(9)? {
            let (start, count) = (input.u32()?, input.u32()?);
            let kind = match input.u8()? {
                0 => PrimKind::Polygon,
                1 => PrimKind::Polyline,
                2 => PrimKind::Bezier { closed: false },
                3 => PrimKind::Bezier { closed: true },
                other => return Err(input.error(format!("unknown primitive {other}"))),
            };
            if u64::from(start) + u64::from(count) > vertices.len() as u64 {
                return Err(input.error("a primitive runs past the vertices"));
            }
            prims.push(Prim { start, count, kind });
        }
        let mut geometry = Self {
            points: Shared::new(points),
            topology: Shared::new(Topology { vertices, prims }),
            ..Self::default()
        };
        for _ in 0..input.len(3)? {
            let domain = match input.u8()? {
                0 => Domain::Point,
                1 => Domain::Vertex,
                2 => Domain::Primitive,
                3 => Domain::Detail,
                other => return Err(input.error(format!("unknown domain {other}"))),
            };
            let name = input.str()?;
            let data = match input.u8()? {
                0 => AttributeData::Float {
                    width: input.u8()?,
                    values: input.f32s()?,
                },
                1 => {
                    let width = input.u8()?;
                    let count = input.len(1)?;
                    let values = (0..count)
                        .map(|_| {
                            let value = input.varint_signed()?;
                            i32::try_from(value).map_err(|_| input.error("integer overflows"))
                        })
                        .collect::<Result<_, _>>()?;
                    AttributeData::Int { width, values }
                }
                2 => {
                    let count = input.len(1)?;
                    AttributeData::Text((0..count).map(|_| input.str()).collect::<Result<_, _>>()?)
                }
                other => return Err(input.error(format!("unknown attribute type {other}"))),
            };
            geometry
                .set_attribute(domain, name, data)
                .map_err(|error| input.error(error.to_string()))?;
        }
        Ok(geometry.into_runs())
    }

    fn heap_bytes(&self) -> usize {
        if let Some(runs) = &self.runs {
            return runs
                .list
                .iter()
                .map(|run| ComponentType::heap_bytes(&run.geometry))
                .sum();
        }
        size_of_val(self.points.as_slice())
            + size_of_val(self.topology.vertices.as_slice())
            + size_of_val(self.topology.prims.as_slice())
    }
}

/// Translation, rotation (a unit quaternion `x, y, z, w`) and scale.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transform {
    /// Translation.
    pub translation: [f64; 3],
    /// Rotation as a unit quaternion `[x, y, z, w]`.
    pub rotation: [f64; 4],
    /// Scale per axis.
    pub scale: [f64; 3],
}

impl Default for Transform {
    fn default() -> Self {
        Self::IDENTITY
    }
}

fn quat_mul(a: [f64; 4], b: [f64; 4]) -> [f64; 4] {
    [
        a[3] * b[0] + a[0] * b[3] + a[1] * b[2] - a[2] * b[1],
        a[3] * b[1] - a[0] * b[2] + a[1] * b[3] + a[2] * b[0],
        a[3] * b[2] + a[0] * b[1] - a[1] * b[0] + a[2] * b[3],
        a[3] * b[3] - a[0] * b[0] - a[1] * b[1] - a[2] * b[2],
    ]
}

fn rotate(q: [f64; 4], v: [f64; 3]) -> [f64; 3] {
    let p = quat_mul(
        quat_mul(q, [v[0], v[1], v[2], 0.0]),
        [-q[0], -q[1], -q[2], q[3]],
    );
    [p[0], p[1], p[2]]
}

impl Transform {
    /// No change.
    pub const IDENTITY: Self = Self {
        translation: [0.0; 3],
        rotation: [0.0, 0.0, 0.0, 1.0],
        scale: [1.0; 3],
    };

    /// A move.
    #[must_use]
    pub fn translate(x: f64, y: f64, z: f64) -> Self {
        Self {
            translation: [x, y, z],
            ..Self::IDENTITY
        }
    }

    /// A rotation of `radians` about the unit `axis`.
    #[must_use]
    pub fn rotate(axis: [f64; 3], radians: f64) -> Self {
        let (sin, cos) = (radians / 2.0).sin_cos();
        Self {
            rotation: [axis[0] * sin, axis[1] * sin, axis[2] * sin, cos],
            ..Self::IDENTITY
        }
    }

    /// A 2D placement: position, rotation about Z and uniform scale.
    #[must_use]
    pub fn planar(x: f64, y: f64, radians: f64, scale: f64) -> Self {
        Self {
            translation: [x, y, 0.0],
            scale: [scale, scale, 1.0],
            ..Self::rotate([0.0, 0.0, 1.0], radians)
        }
    }

    /// Maps a point: scale, then rotate, then translate.
    #[must_use]
    pub fn apply(&self, point: [f64; 3]) -> [f64; 3] {
        let scaled = [
            point[0] * self.scale[0],
            point[1] * self.scale[1],
            point[2] * self.scale[2],
        ];
        let rotated = rotate(self.rotation, scaled);
        [
            rotated[0] + self.translation[0],
            rotated[1] + self.translation[1],
            rotated[2] + self.translation[2],
        ]
    }

    /// `self` after `inner` (a child's transform inside its parent's).
    /// Exact for uniform scale; non-uniform parent scale with rotated
    /// children needs the full matrix ([`Self::matrix`]).
    #[must_use]
    pub fn then_inner(&self, inner: &Self) -> Self {
        Self {
            translation: self.apply(inner.translation),
            rotation: quat_mul(self.rotation, inner.rotation),
            scale: [
                self.scale[0] * inner.scale[0],
                self.scale[1] * inner.scale[1],
                self.scale[2] * inner.scale[2],
            ],
        }
    }

    /// The column-major 4x4 matrix (as GPUs and glTF expect).
    #[must_use]
    pub fn matrix(&self) -> [[f64; 4]; 4] {
        let x = rotate(self.rotation, [self.scale[0], 0.0, 0.0]);
        let y = rotate(self.rotation, [0.0, self.scale[1], 0.0]);
        let z = rotate(self.rotation, [0.0, 0.0, self.scale[2]]);
        let t = self.translation;
        [
            [x[0], x[1], x[2], 0.0],
            [y[0], y[1], y[2], 0.0],
            [z[0], z[1], z[2], 0.0],
            [t[0], t[1], t[2], 1.0],
        ]
    }
}

impl ComponentType for Transform {
    const NAME: &'static str = "sue.transform";
    const VERSION: u32 = 1;

    fn encode(&self, out: &mut Writer) {
        self.translation
            .iter()
            .chain(&self.rotation)
            .chain(&self.scale)
            .for_each(|value| out.f64(*value));
    }

    fn decode(_version: u32, input: &mut Reader<'_>) -> Result<Self, CodecError> {
        let mut values = [0.0; 10];
        for value in &mut values {
            *value = input.f64()?;
        }
        Ok(Self {
            translation: [values[0], values[1], values[2]],
            rotation: [values[3], values[4], values[5], values[6]],
            scale: [values[7], values[8], values[9]],
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: [f64; 3], b: [f64; 3]) -> bool {
        a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-9)
    }

    #[test]
    fn snapshots_copy_only_the_buffer_being_changed() {
        let mut original = Geometry::new();
        for i in 0..2048 {
            original.add_point([f64::from(i), 0., 0.]);
        }
        original.add_prim(PrimKind::Polygon, &[0, 1, 2]).unwrap();
        let uv = AttributeData::Float {
            width: 2,
            values: vec![1.; 4096],
        };
        original.set_attribute(Domain::Point, "uv", uv).unwrap();
        let start = sue_core::shared_copies();
        let mut copy = original.clone();
        assert_eq!(start, sue_core::shared_copies());
        assert_eq!(copy.points().as_ptr(), original.points().as_ptr());
        assert_eq!(copy.prims().as_ptr(), original.prims().as_ptr());
        assert!(std::ptr::eq(
            copy.attribute(Domain::Point, "uv").unwrap(),
            original.attribute(Domain::Point, "uv").unwrap()
        ));
        copy.points_mut()[0][0] = 42.;
        copy.transform(&Transform::translate(0., 1., 0.));
        assert_eq!(copy.points()[0], [42., 1., 0.]);
        assert_eq!(original.points()[0], [0.; 3]);
        assert_eq!(sue_core::shared_copies(), start + 1);
        assert!(copy.add_prim(PrimKind::Polygon, &[0, 2048, 2]).is_err());
        assert!(Shared::ptr_eq(&original.topology, &copy.topology));
        copy.add_prim(PrimKind::Polyline, &[1, 2]).unwrap();
        assert_eq!(sue_core::shared_copies(), start + 2);
        assert_eq!((original.prims().len(), copy.prims().len()), (1, 2));
        assert_eq!(original.prim_points(&original.prims()[0]), &[0, 1, 2]);
        let previous = copy
            .set_attribute(
                Domain::Point,
                "uv",
                AttributeData::Float {
                    width: 2,
                    values: vec![0.; 4096],
                },
            )
            .unwrap()
            .unwrap();
        assert_eq!(&previous, original.attribute(Domain::Point, "uv").unwrap());
        assert_ne!(
            copy.attribute(Domain::Point, "uv"),
            original.attribute(Domain::Point, "uv")
        );
        assert_eq!(sue_core::shared_copies(), start + 3);
        let mut appended = original.clone();
        appended.add_point([2., 3., 4.]);
        assert_eq!(
            (original.points().len(), appended.points().len()),
            (2048, 2049)
        );
        assert!(Shared::ptr_eq(&original.topology, &appended.topology));
    }

    #[test]
    fn shared_geometry_keeps_the_version_one_payload_byte_for_byte() {
        // A triangle followed by a single primitive attribute as written
        // before sharing: lengths are varints, coordinates and indices
        // little endian, the attribute value -2 is signed zigzag 3.
        let points = [[0_f64, 0., 0.], [1., 0., -1.], [0., 2., 0.]];
        let mut expected = vec![9];
        for point in points {
            for value in point {
                expected.extend(value.to_le_bytes());
            }
        }
        expected.extend([
            3, 0, 0, 0, 0, 1, 0, 0, 0, 2, 0, 0, 0, 1, 0, 0, 0, 0, 3, 0, 0, 0, 0, 1, 2, 3, b'm',
            b'a', b't', 1, 1, 1, 3,
        ]);
        let mut model = Geometry::new();
        for point in points {
            model.add_point(point);
        }
        model.add_prim(PrimKind::Polygon, &[0, 1, 2]).unwrap();
        model
            .set_attribute(
                Domain::Primitive,
                "mat",
                AttributeData::Int {
                    width: 1,
                    values: vec![-2],
                },
            )
            .unwrap();
        let mut out = Writer::new();
        ComponentType::encode(&model.clone(), &mut out);
        assert_eq!(out.into_bytes(), expected);
        let mut input = Reader::new(&expected);
        let back = Geometry::decode(1, &mut input).unwrap();
        assert_eq!(back, model);
        assert!(input.is_empty());
        assert_eq!(Geometry::VERSION, 1);
    }

    /// `count` lines of `points` points, each value its own.
    fn drawn(from: usize, count: usize, points: usize) -> Geometry {
        let mut out = Geometry::new();
        for line in from..from + count {
            let indices: Vec<u32> = (0..points)
                .map(|at| out.add_point([line as f64, at as f64, 0.0]))
                .collect();
            out.add_prim(PrimKind::Polyline, &indices).unwrap();
        }
        let lines = || from..from + count;
        let pressure = lines()
            .flat_map(|line| (0..points).map(move |at| (line * 100 + at) as f32))
            .collect();
        for (domain, name, data) in [
            (
                Domain::Point,
                "pressure",
                AttributeData::Float {
                    width: 1,
                    values: pressure,
                },
            ),
            (
                Domain::Primitive,
                "flag",
                AttributeData::Int {
                    width: 2,
                    values: lines().flat_map(|l| [l as i32, -(l as i32)]).collect(),
                },
            ),
            (
                Domain::Primitive,
                "tip",
                AttributeData::Text(lines().map(|line| format!("tip {line}")).collect()),
            ),
        ] {
            out.set_attribute(domain, name, data).unwrap();
        }
        out
    }

    fn encoded(geometry: &Geometry) -> Vec<u8> {
        let mut out = Writer::new();
        ComponentType::encode(geometry, &mut out);
        out.into_bytes()
    }

    #[test]
    fn lines_in_runs_read_and_save_the_same_as_in_one_piece() {
        let mut flat = drawn(0, 200, 5);
        flat.set_attribute(
            Domain::Detail,
            "brushes",
            AttributeData::Text(vec!["a brush".into()]),
        )
        .unwrap();
        let runs = flat.clone().into_runs();
        assert!(flat.runs().is_none());
        assert_eq!(runs.runs().unwrap().len(), 4);
        assert_eq!(encoded(&runs), encoded(&flat));
        assert_eq!(runs, flat);
        assert_eq!((runs.points(), runs.prims()), (flat.points(), flat.prims()));
        assert_eq!(runs.bounds(), flat.bounds());
        assert_eq!(
            runs.prim_points(&runs.prims()[70]),
            [350, 351, 352, 353, 354]
        );
        for domain in [
            Domain::Point,
            Domain::Vertex,
            Domain::Primitive,
            Domain::Detail,
        ] {
            assert_eq!(runs.count(domain), flat.count(domain));
        }
        let names = |geometry: &Geometry| {
            geometry
                .attributes()
                .map(|(domain, name, data)| (domain, name.to_owned(), data.clone()))
                .collect::<Vec<_>>()
        };
        assert_eq!(names(&runs), names(&flat));
        // Reading it back gives runs again; writing anywhere works.
        let bytes = encoded(&runs);
        let mut back = Geometry::decode(1, &mut Reader::new(&bytes)).unwrap();
        assert!(back.runs().is_some());
        back.points_mut()[3][0] = 9.0;
        assert!(back.runs().is_none());
        flat.points_mut()[3][0] = 9.0;
        assert_eq!(encoded(&back), encoded(&flat));
        // A face is no line: it stays in one piece.
        let mut face = Geometry::new();
        for at in 0..3 {
            face.add_point([f64::from(at), 0.0, 0.0]);
        }
        face.add_prim(PrimKind::Polygon, &[0, 1, 2]).unwrap();
        assert!(face.into_runs().runs().is_none());
    }

    #[test]
    fn lines_put_in_and_taken_out_leave_what_making_it_anew_would() {
        // Which line of `drawn` stands at each place.
        let mut expected: Vec<usize> = (0..300).collect();
        let mut geometry = drawn(0, 300, 7).into_runs();
        let mut next = 1000;
        let mut roll = 7_u32;
        for step in 0..400 {
            roll = roll.wrapping_mul(1_103_515_245).wrapping_add(12345) & 0x7fff_ffff;
            let at = roll as usize % (expected.len() + 1);
            let out = (roll as usize / 7 % 5).min(expected.len() - at);
            let put = if step % 3 == 0 {
                0
            } else {
                roll as usize / 41 % 4
            };
            if expected.len() - out + put == 0 {
                continue;
            }
            let before = geometry.clone();
            let bytes = encoded(&before);
            let taken = geometry.slice(at..at + out).unwrap();
            let with = drawn(next, put, 7);
            assert!(geometry.splice(at..at + out, &with), "step {step}");
            expected.splice(at..at + out, next..next + put);
            next += put;
            assert_eq!(geometry.count(Domain::Primitive), expected.len());
            assert_eq!(geometry.count(Domain::Point), expected.len() * 7);
            // The other way gives back what was there, byte for byte.
            let mut undone = geometry.clone();
            if before.count(Domain::Primitive) > 0 {
                assert!(undone.splice(at..at + put, &taken));
                assert_eq!(encoded(&undone), bytes);
            }
            assert_eq!(encoded(&before), bytes, "the snapshot stayed");
        }
        let mut anew = Geometry::new().into_runs();
        for (at, line) in expected.iter().enumerate() {
            let one = drawn(*line, 1, 7);
            if at == 0 {
                anew = one.into_runs();
            } else {
                assert!(anew.splice(at..at, &one));
            }
        }
        assert_eq!(encoded(&geometry), encoded(&anew));
        assert!(geometry.runs().unwrap().len() < 40);
    }

    #[test]
    fn a_line_added_while_a_snapshot_lives_copies_one_run() {
        let mut geometry = drawn(0, 1000, 8).into_runs();
        let snapshot = geometry.clone();
        assert!(geometry.splice(1000..1000, &drawn(1000, 1, 8)));
        let (old, new) = (snapshot.runs().unwrap(), geometry.runs().unwrap());
        let shared = old
            .iter()
            .zip(new)
            .filter(|(a, b)| Arc::ptr_eq(a, b))
            .count();
        assert!(shared + 1 >= old.len() && new.len() <= old.len() + 1);
        assert_eq!(geometry.run_of(1000), Some((new.len() - 1, 1000 % 64)));
        // Lines that hold something else are not let in.
        let mut other = drawn(0, 1, 8);
        other.remove_attribute(Domain::Primitive, "tip");
        let bytes = encoded(&geometry);
        assert!(!geometry.splice(5..5, &other));
        assert!(!geometry.splice(0..1001, &Geometry::new()), "never empty");
        assert_eq!(encoded(&geometry), bytes);
    }

    #[test]
    fn notes_stay_with_what_they_were_made_from() {
        let mut geometry = drawn(0, 100, 4).into_runs();
        let made = std::cell::Cell::new(0);
        let note = |run: &Run| {
            *run.note(|geometry| {
                made.set(made.get() + 1);
                geometry.prims().len()
            })
        };
        let all = |geometry: &Geometry| -> usize {
            geometry.runs().unwrap().iter().map(|run| note(run)).sum()
        };
        assert_eq!(
            (all(&geometry), all(&geometry.clone()), made.get()),
            (100, 100, 2)
        );
        assert!(geometry.splice(99..100, &Geometry::new()));
        assert_eq!((all(&geometry), made.get()), (99, 3));
        // One about the whole lasts until the whole changes.
        geometry
            .set_attribute(
                Domain::Detail,
                "brushes",
                AttributeData::Text(vec!["one".into()]),
            )
            .unwrap();
        let length = |geometry: &Geometry| {
            *geometry.note(|whole| {
                let Some(AttributeData::Text(text)) = whole.attribute(Domain::Detail, "brushes")
                else {
                    return 0;
                };
                text[0].len()
            })
        };
        assert_eq!(length(&geometry), 3);
        geometry
            .detail_text_mut("brushes")
            .unwrap()
            .push_str(" two");
        assert_eq!(length(&geometry), 7);
        geometry.set_note(Arc::new(12_usize));
        assert_eq!(length(&geometry.clone()), 12);
    }

    #[test]
    fn geometry_holds_faces_curves_and_attributes() {
        let mut cube_face = Geometry::new();
        let corners = [
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [1.0, 1.0, 0.0],
            [0.0, 1.0, 0.0],
        ];
        let points: Vec<u32> = corners.iter().map(|p| cube_face.add_point(*p)).collect();
        cube_face.add_prim(PrimKind::Polygon, &points).unwrap();
        cube_face
            .add_prim(PrimKind::Polyline, &points[..2])
            .unwrap();
        assert!(cube_face.add_prim(PrimKind::Polygon, &points[..2]).is_err());
        assert!(
            cube_face
                .add_prim(PrimKind::Bezier { closed: false }, &points[..3])
                .is_err()
        );
        cube_face
            .add_prim(PrimKind::Bezier { closed: false }, &points)
            .unwrap();
        cube_face
            .set_attribute(
                Domain::Point,
                "N",
                AttributeData::Float {
                    width: 3,
                    values: [0.0, 0.0, 1.0].repeat(4),
                },
            )
            .unwrap();
        cube_face
            .set_attribute(
                Domain::Primitive,
                "layer",
                AttributeData::Text(vec!["A-WALL".into(); 3]),
            )
            .unwrap();
        cube_face
            .set_attribute(
                Domain::Detail,
                "part",
                AttributeData::Int {
                    width: 1,
                    values: vec![7],
                },
            )
            .unwrap();
        assert!(
            cube_face
                .set_attribute(
                    Domain::Point,
                    "bad",
                    AttributeData::Int {
                        width: 1,
                        values: vec![1]
                    }
                )
                .is_err()
        );
        assert_eq!(cube_face.bounds(), Some(([0.0; 3], [1.0, 1.0, 0.0])));
        let mesh = cube_face.to_mesh();
        assert_eq!(mesh.triangle_count(), 2);

        let mut out = Writer::new();
        ComponentType::encode(&cube_face, &mut out);
        let bytes = out.into_bytes();
        assert_eq!(
            Geometry::decode(1, &mut Reader::new(&bytes)).unwrap(),
            cube_face
        );
    }

    #[test]
    fn transforms_compose() {
        let quarter = Transform::rotate([0.0, 0.0, 1.0], std::f64::consts::FRAC_PI_2);
        assert!(close(quarter.apply([1.0, 0.0, 0.0]), [0.0, 1.0, 0.0]));
        let parent = Transform::translate(10.0, 0.0, 0.0).then_inner(&quarter);
        let child = Transform::translate(1.0, 0.0, 0.0);
        let world = parent.then_inner(&child);
        assert!(close(world.apply([0.0; 3]), [10.0, 1.0, 0.0]));
        assert!(close(
            world.apply([0.0; 3]),
            parent.apply(child.apply([0.0; 3]))
        ));
        let m = Transform::planar(5.0, 2.0, 0.0, 2.0).matrix();
        assert_eq!(m[0][0], 2.0);
        assert_eq!(m[3], [5.0, 2.0, 0.0, 1.0]);
        let mut geometry = Geometry::new();
        geometry.add_point([1.0, 0.0, 0.0]);
        geometry.transform(&quarter);
        assert!(close(geometry.points()[0], [0.0, 1.0, 0.0]));
        let mut out = Writer::new();
        ComponentType::encode(&world, &mut out);
        let bytes = out.into_bytes();
        assert_eq!(
            Transform::decode(1, &mut Reader::new(&bytes)).unwrap(),
            world
        );
    }
}
