//! How an endless canvas is kept in the document.
//!
//! The picture carries [`ENDLESS`]. A layer's lines are in one entity for
//! each cell that has any (class [`CLASS`]), which the layer points to
//! with a [`CELLS`] relation: its place is the property [`PLACE`], its
//! lines are a [`Geometry`] kept in runs, one open polyline a line over
//! its knots with the half width as the third coordinate. Putting a line
//! in or taking one out costs what a run holds, however many there are.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;

use sue_core::txn::{DespawnEntity, SpawnEntity};
use sue_core::{Arena, Entity, EntityId, Relation, ReversibleTransaction, TxnError, Value};
use sue_model::brush::ContentHash;
use sue_model::{AttributeData, BrushPreset, Domain, Geometry, PrimKind, Run, picture};

use super::brush::{Brush, Brushed};
use super::cell::Cell;
use super::line::{Kind, Knot, Line};
use crate::doc::{self, Edit, NewPicture};
use crate::vector::{BrushPicture, LineBrush};

/// `true` on a picture that is an endless canvas (`Bool`).
pub const ENDLESS: &str = "sue.paint.endless";

/// `true` on a layer of an endless canvas that keeps pixels, not lines
/// (`Bool`, see [`super::melt`]).
pub const RASTER: &str = "sue.paint.endless.raster";

/// The relation from a layer to the cells that hold its lines, or its
/// pixels.
pub const CELLS: &str = "sue.paint.cell";

/// The class of a cell's entity.
pub const CLASS: &str = "sue.paint.cell";

/// Where a cell is ([`Cell::to_bytes`], on the entity of its lines and on
/// that of its pixels).
pub const PLACE: &str = "cell.place";

/// The relation from a picture to the brushes its lines are drawn with,
/// and the class of their entities.
pub const BRUSHES: &str = "sue.paint.line_brush";

/// The relation from a picture to the tip pictures and papers of those,
/// and the class of their entities.
pub const TIPS: &str = "sue.paint.line_tip";

/// What a brush or one of its pictures is named by (`Bytes`).
const HASH: &str = "brush.hash";

/// A brush ([`BrushPreset::to_bytes`]).
const PRESET: &str = "brush.preset";

/// A picture: its width and height, its coverage and its colors.
const SIZE: &str = "tip.size";
const COVERAGE: &str = "tip.coverage";
const RGB: &str = "tip.rgb";

/// `true` if `picture` is an endless canvas.
#[must_use]
pub fn is_endless(arena: &Arena, picture: EntityId) -> bool {
    is_marked(arena, picture, ENDLESS)
}

/// `true` if `layer` keeps pixels on its endless canvas.
#[must_use]
pub fn is_raster(arena: &Arena, layer: EntityId) -> bool {
    is_marked(arena, layer, RASTER)
}

fn is_marked(arena: &Arena, id: EntityId, mark: &str) -> bool {
    arena
        .get_by_id(id)
        .ok()
        .and_then(|entity| entity.property(mark))
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

/// The edit that makes an endless canvas named `name` with `paper` and
/// one empty layer, and its id. As a picture it is one cell large, which
/// is where a new canvas starts.
///
/// # Errors
/// If the picture cannot be made.
pub fn create(name: &str, paper: sue_core::Color) -> Result<(Edit, EntityId), String> {
    let side = super::CELL as u32;
    let (edit, id) = doc::create(&NewPicture {
        name: name.to_owned(),
        width: side,
        height: side,
        paper: Some(paper),
        ..NewPicture::default()
    })?;
    Ok((
        edit.then(sue_core::txn::SetProperty::new(id, ENDLESS, true)),
        id,
    ))
}

/// The cells that hold what is on `layer`.
#[must_use]
pub fn cells(arena: &Arena, layer: EntityId) -> Vec<EntityId> {
    arena.relations().targets(layer, CELLS)
}

/// The cell an entity stands for.
pub(super) fn home(entity: &Entity) -> Option<Cell> {
    match entity.property(PLACE) {
        Some(Value::Bytes(bytes)) => Cell::from_bytes(bytes),
        _ => None,
    }
}

/// The lines a cell's entity holds.
pub(super) fn lines(entity: &Entity) -> Vec<Arc<Line>> {
    let Some(geometry) = entity.ext::<Geometry>() else {
        return Vec::new();
    };
    match geometry.runs() {
        // Read once for as long as the run stays as it is.
        Some(runs) => runs
            .iter()
            .flat_map(|run| read_run(run).iter().cloned().collect::<Vec<_>>())
            .collect(),
        None => read(geometry),
    }
}

fn read_run(run: &Run) -> Arc<Vec<Arc<Line>>> {
    run.note(read)
}

fn floats<'a>(geometry: &'a Geometry, domain: Domain, name: &str, width: usize) -> &'a [f32] {
    match geometry.attribute(domain, name) {
        Some(AttributeData::Float { width: w, values })
            if usize::from(*w) == width && values.len() == geometry.count(domain) * width =>
        {
            values
        }
        _ => &[],
    }
}

fn ints<'a>(geometry: &'a Geometry, name: &str, width: usize) -> &'a [i32] {
    match geometry.attribute(Domain::Primitive, name) {
        Some(AttributeData::Int { width: w, values })
            if usize::from(*w) == width
                && values.len() == geometry.count(Domain::Primitive) * width =>
        {
            values
        }
        _ => &[],
    }
}

/// The lines of `geometry`; one that cannot be drawn is left out.
fn read(geometry: &Geometry) -> Vec<Arc<Line>> {
    let points = geometry.points();
    let strength = floats(geometry, Domain::Point, "strength", 1);
    let color = floats(geometry, Domain::Primitive, "color", 3);
    let opacity = floats(geometry, Domain::Primitive, "opacity", 1);
    let hardness = floats(geometry, Domain::Primitive, "hardness", 1);
    let kind = ints(geometry, "kind", 1);
    let order = ints(geometry, "order", 2);
    let part = ints(geometry, "part", 1);
    let brushed = match geometry.attribute(Domain::Primitive, "brush") {
        Some(AttributeData::Text(words)) => words.as_slice(),
        _ => &[],
    };
    geometry
        .prims()
        .iter()
        .enumerate()
        .filter_map(|(at, prim)| {
            let mut line = Line {
                order: match order.get(at * 2..at * 2 + 2) {
                    Some([low, high]) => i64::from(*low as u32) | i64::from(*high) << 32,
                    _ => 0,
                },
                part: part.get(at).map_or(0, |part| *part as u32),
                kind: match kind.get(at) {
                    Some(1) => Kind::Erase,
                    Some(2) => Kind::Shape,
                    Some(3) => Kind::Hole,
                    _ => Kind::Ink,
                },
                color: match color.get(at * 3..at * 3 + 3) {
                    Some([r, g, b]) => [*r, *g, *b],
                    _ => [0.0; 3],
                },
                opacity: opacity.get(at).copied().unwrap_or(1.0).clamp(0.0, 1.0),
                hardness: hardness.get(at).copied().unwrap_or(1.0).clamp(0.0, 1.0),
                knots: geometry
                    .prim_points(prim)
                    .iter()
                    .filter_map(|point| {
                        let [x, y, radius] = *points.get(*point as usize)?;
                        let strength = strength.get(*point as usize).copied().unwrap_or(1.0);
                        Some(Knot {
                            at: [x, y],
                            radius,
                            strength,
                        })
                    })
                    .collect(),
                brushed: (brushed.get(at))
                    .filter(|word| !word.is_empty())
                    .and_then(|word| Brushed::from_text(word))
                    .map(Arc::new),
            };
            line.close();
            line.is_whole().then(|| Arc::new(line))
        })
        .collect()
}

/// `lines` as geometry in one piece.
fn flat(lines: &[Line]) -> Geometry {
    let mut out = Geometry::new();
    let (mut strength, mut color, mut opacity) = (Vec::new(), Vec::new(), Vec::new());
    let (mut hardness, mut kind) = (Vec::new(), Vec::new());
    let (mut order, mut part, mut brush) = (Vec::new(), Vec::new(), Vec::new());
    for line in lines {
        let points: Vec<u32> = line
            .knots
            .iter()
            .map(|knot| {
                strength.push(knot.strength);
                out.add_point([knot.at[0], knot.at[1], knot.radius])
            })
            .collect();
        if out.add_prim(PrimKind::Polyline, &points).is_err() {
            continue;
        }
        color.extend(line.color);
        opacity.push(line.opacity);
        hardness.push(line.hardness);
        kind.push(match line.kind {
            Kind::Ink => 0,
            Kind::Erase => 1,
            Kind::Shape => 2,
            Kind::Hole => 3,
        });
        order.extend([line.order as i32, (line.order >> 32) as i32]);
        part.push(line.part as i32);
        let word = line.brushed.as_ref().map(|brushed| brushed.to_text());
        brush.push(word.unwrap_or_default());
    }
    let float = |width, values| AttributeData::Float { width, values };
    let int = |width, values| AttributeData::Int { width, values };
    for (domain, name, data) in [
        (Domain::Point, "strength", float(1, strength)),
        (Domain::Primitive, "color", float(3, color)),
        (Domain::Primitive, "opacity", float(1, opacity)),
        (Domain::Primitive, "hardness", float(1, hardness)),
        (Domain::Primitive, "kind", int(1, kind)),
        (Domain::Primitive, "order", int(2, order)),
        (Domain::Primitive, "part", int(1, part)),
        (Domain::Primitive, "brush", AttributeData::Text(brush)),
    ] {
        // One value a member each, as made above.
        let _ = out.set_attribute(domain, name, data);
    }
    out
}

fn bytes<'a>(entity: &'a Entity, name: &str) -> Option<&'a [u8]> {
    match entity.property(name) {
        Some(Value::Bytes(bytes)) => Some(bytes),
        _ => None,
    }
}

fn hash(entity: &Entity) -> Option<ContentHash> {
    bytes(entity, HASH)?.try_into().ok()
}

/// What the entities are named by that `picture` points to with `kind`
/// relations.
fn hashes(arena: &Arena, picture: EntityId, kind: &str) -> HashSet<ContentHash> {
    let all = arena.relations().targets(picture, kind);
    all.into_iter()
        .filter_map(|id| hash(arena.get_by_id(id).ok()?))
        .collect()
}

/// Puts the brushes of `lines` that `picture` does not have yet into it,
/// so that the lines can be painted again wherever the file is opened.
#[must_use]
pub fn with_brushes<'a>(
    arena: &Arena,
    mut edit: Edit,
    picture: EntityId,
    lines: impl IntoIterator<Item = &'a Line>,
) -> Edit {
    let mut new: HashMap<ContentHash, Arc<Brush>> = HashMap::new();
    for brushed in lines.into_iter().filter_map(|line| line.brushed.as_ref()) {
        let brush = &brushed.brush;
        new.entry(*brush.hash())
            .or_insert_with(|| Arc::clone(brush));
    }
    if new.is_empty() {
        return edit;
    }
    let known = hashes(arena, picture, BRUSHES);
    new.retain(|hash, _| !known.contains(hash));
    if new.is_empty() {
        return edit;
    }
    let mut tips = hashes(arena, picture, TIPS);
    let mut put = |kind: &'static str, entity: Entity| {
        let id = entity.id();
        let spawn = SpawnEntity::new(entity).with_relation(Relation::new(picture, kind, id));
        edit = std::mem::replace(&mut edit, Edit::new("")).then(spawn);
    };
    let mut new: Vec<(ContentHash, Arc<Brush>)> = new.into_iter().collect();
    new.sort_by_key(|(hash, _)| *hash);
    for (hash, brush) in new {
        let Some(brush) = brush.brush() else {
            continue;
        };
        for (hash, tip) in &brush.pictures {
            if !tips.insert(*hash) {
                continue;
            }
            let size = [tip.width, tip.height].map(u32::to_le_bytes).concat();
            let mut entity = Entity::empty(String::new(), TIPS)
                .with_property(HASH, Value::Bytes(hash.to_vec()))
                .with_property(SIZE, Value::Bytes(size))
                .with_property(COVERAGE, Value::Bytes(tip.coverage.to_vec()));
            if let Some(rgb) = &tip.rgb {
                entity = entity.with_property(RGB, Value::Bytes(rgb.to_vec()));
            }
            put(TIPS, entity);
        }
        put(
            BRUSHES,
            Entity::empty(String::new(), BRUSHES)
                .with_property(HASH, Value::Bytes(hash.to_vec()))
                .with_property(PRESET, Value::Bytes(brush.preset.to_bytes())),
        );
    }
    edit
}

/// The brushes of a picture's lines, each read once.
#[derive(Debug, Default)]
pub(super) struct Brushes(HashMap<EntityId, Arc<Brush>>);

impl Brushes {
    /// Reads those of `picture` that are new.
    pub fn follow(&mut self, arena: &Arena, picture: EntityId) {
        let all = arena.relations().targets(picture, BRUSHES);
        if all.len() < self.0.len() {
            self.0.retain(|id, _| all.contains(id));
        }
        let new: Vec<EntityId> = (all.into_iter())
            .filter(|id| !self.0.contains_key(id))
            .collect();
        if new.is_empty() {
            return;
        }
        let tips: HashMap<ContentHash, EntityId> = arena
            .relations()
            .targets(picture, TIPS)
            .into_iter()
            .filter_map(|id| Some((hash(arena.get_by_id(id).ok()?)?, id)))
            .collect();
        for id in new {
            let brush = (arena.get_by_id(id).ok()).and_then(|entity| {
                let preset = BrushPreset::from_bytes(bytes(entity, PRESET)?).ok()?;
                let named = crate::vector::named_hashes(&preset);
                let pictures = (named.into_iter())
                    .filter_map(|hash| {
                        let entity = arena.get_by_id(*tips.get(&hash)?).ok()?;
                        Some((hash, tip(entity)?))
                    })
                    .collect();
                Some(Brush::of(LineBrush { preset, pictures }))
            });
            if let Some(brush) = brush {
                self.0.insert(id, brush);
            }
        }
    }
}

/// The picture an entity of [`TIPS`] keeps.
fn tip(entity: &Entity) -> Option<BrushPicture> {
    let (size, []) = bytes(entity, SIZE)?.as_chunks::<4>() else {
        return None;
    };
    let [width, height] = [*size.first()?, *size.get(1)?].map(u32::from_le_bytes);
    let count = (width as usize).checked_mul(height as usize)?;
    let coverage = bytes(entity, COVERAGE).filter(|bytes| count > 0 && bytes.len() == count)?;
    let rgb = bytes(entity, RGB).filter(|bytes| Some(bytes.len()) == count.checked_mul(3));
    Some(BrushPicture {
        width,
        height,
        coverage: coverage.into(),
        rgb: rgb.map(Into::into),
    })
}

/// The entity for the lines `lines` of `layer` in `cell`.
fn spawn(layer: EntityId, cell: &Cell, lines: &[Line]) -> (SpawnEntity, EntityId) {
    let entity = Entity::empty(String::new(), CLASS)
        .with_property(PLACE, Value::Bytes(cell.to_bytes()))
        .with_ext(flat(lines).into_runs());
    let id = entity.id();
    let spawn = SpawnEntity::new(entity).with_relation(Relation::new(layer, CELLS, id));
    (spawn, id)
}

/// Puts `lines` (whole ones, see [`Line::is_whole`]) into `cell` of
/// `layer`; `known` is the entity that holds the cell's lines, if there
/// is one ([`super::World::entity`]). Hands back the entity they are in.
#[must_use]
pub fn add(
    edit: Edit,
    layer: EntityId,
    known: Option<EntityId>,
    cell: &Cell,
    lines: &[Line],
) -> (Edit, EntityId) {
    match known {
        Some(id) => {
            let put = Swap {
                cell: id,
                at: At::End,
                out: 0,
                put: Some(flat(lines)),
            };
            (edit.then(put), id)
        }
        None => {
            let (spawn, id) = spawn(layer, cell, lines);
            (edit.then(spawn), id)
        }
    }
}

/// Takes the lines numbered `orders` out of the cell kept in `cell`, and
/// the cell too when none are left.
#[must_use]
pub fn remove(arena: &Arena, edit: Edit, cell: EntityId, orders: &HashSet<i64>) -> Edit {
    take(arena, edit, cell, orders).0
}

/// [`remove`], and whether the cell is still there after it.
pub(super) fn take(
    arena: &Arena,
    edit: Edit,
    cell: EntityId,
    orders: &HashSet<i64>,
) -> (Edit, bool) {
    let Ok(entity) = arena.get_by_id(cell) else {
        return (edit, false);
    };
    let all = lines(entity);
    let gone: Vec<usize> = all
        .iter()
        .enumerate()
        .filter(|(_, line)| orders.contains(&line.order))
        .map(|(at, _)| at)
        .collect();
    let count = entity
        .ext::<Geometry>()
        .map_or(0, |geometry| geometry.count(Domain::Primitive));
    if gone.len() == count {
        return (edit.then(DespawnEntity::new(cell)), false);
    }
    let mut edit = edit;
    // From the last on, so the places of the ones before stay.
    let mut to = gone.len();
    while to > 0 {
        let mut from = to - 1;
        while from > 0 && gone[from - 1] + 1 == gone[from] {
            from -= 1;
        }
        edit = edit.then(Swap {
            cell,
            at: At::Line(gone[from]),
            out: to - from,
            put: None,
        });
        to = from;
    }
    (edit, true)
}

/// Where lines go.
#[derive(Clone, Copy, Debug)]
enum At {
    Line(usize),
    End,
}

/// Puts lines in the place of others, and back. It holds only the lines
/// that are not in the document.
#[derive(Debug)]
struct Swap {
    cell: EntityId,
    at: At,
    /// How many to take out.
    out: usize,
    /// The ones to put there.
    put: Option<Geometry>,
}

impl Swap {
    fn swap(&mut self, arena: &mut Arena) -> Result<(), TxnError> {
        let entity = arena.get_by_id_mut(self.cell)?;
        let geometry = entity
            .ext_mut::<Geometry>()
            .ok_or_else(|| TxnError::new("the cell keeps no lines"))?;
        if geometry.runs().is_none() {
            // As a file has them.
            *geometry = std::mem::take(geometry).into_runs();
        }
        let refused = || TxnError::new("the lines are not the ones that were edited");
        let count = geometry.count(Domain::Primitive);
        let at = match self.at {
            At::Line(at) => at,
            At::End => count,
        };
        let range: Range<usize> = at..at + self.out;
        if range.end > count {
            return Err(refused());
        }
        let taken = if range.is_empty() {
            None
        } else {
            Some(geometry.slice(range.clone()).ok_or_else(refused)?)
        };
        let empty = Geometry::new();
        let put = self.put.as_ref().unwrap_or(&empty);
        if !geometry.splice(range, put) {
            return Err(refused());
        }
        self.at = At::Line(at);
        self.out = put.count(Domain::Primitive);
        self.put = taken;
        Ok(())
    }
}

impl ReversibleTransaction<Arena> for Swap {
    fn label(&self) -> String {
        "Edit lines".to_owned()
    }

    fn apply(&mut self, arena: &mut Arena) -> Result<(), TxnError> {
        self.swap(arena)
    }

    fn revert(&mut self, arena: &mut Arena) -> Result<(), TxnError> {
        self.swap(arena)
    }
}

/// `line` with its numbers in the cell its middle is in, and that cell.
/// A line is kept near where it is, so its numbers stay small and a cell
/// holds what is around it.
#[must_use]
pub fn settled(cell: &Cell, mut line: Line) -> (Cell, Line) {
    let [left, top, right, bottom] = line.bounds();
    let by = [(left + right) * 0.5, (top + bottom) * 0.5].map(|v| (v / super::CELL).floor());
    if by == [0.0; 2] || !by.iter().all(|v| v.is_finite() && v.abs() < 1e9) {
        return (cell.clone(), line);
    }
    for knot in &mut line.knots {
        knot.at = [0, 1].map(|axis| knot.at[axis] - by[axis] * super::CELL);
    }
    if let Some(brushed) = &mut line.brushed {
        *brushed = Arc::new(brushed.beside(by.map(|v| v * super::CELL)));
    }
    (cell.beside(by.map(|v| v as i64)), line)
}

/// Whether lines can go onto `layer` as it is: no paper, shown and not
/// locked.
#[must_use]
pub fn takes_lines(arena: &Arena, layer: EntityId) -> bool {
    arena.get_by_id(layer).is_ok_and(|entity| {
        picture::LayerKind::of(entity) == picture::LayerKind::Raster
            && !picture::is_locked(entity)
            && picture::LayerStyle::of(entity).visible
    })
}
