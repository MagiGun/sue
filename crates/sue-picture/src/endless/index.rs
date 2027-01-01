//! What finds the lines of a place again.
//!
//! A [`World`] is read from the document and kept in step with it. It
//! knows for every level which cells a line reaches, and for every cell
//! whether there is anything further in below it, so what a tile shows is
//! found without looking at the rest of the drawing.

use std::collections::hash_map::Entry;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, Mutex};

use sue_core::{Arena, Color, EntityId};
use sue_model::picture::{self, LayerKind, LayerStyle};

use super::CELL;
use super::cell::{Cell, Map, Whole};
use super::field::{DEEP, Deep};
use super::line::{Line, Piece, around, halves, wider};
use super::pick::{Numbers, Placed};
use super::store;

/// How many levels further in lines are looked for: ten levels in, a
/// whole cell is under a pixel.
pub(super) const UNDER: u32 = 11;

/// How many cells' far lines are remembered at most.
const FIELDS: usize = 4096;

type Place = (Whole, Whole);

/// A line where it reaches: itself and the cell its numbers are in.
#[derive(Clone, Debug)]
pub(super) struct Touch {
    pub line: Arc<Line>,
    pub home: Arc<Cell>,
    /// The box around it, in units of its home.
    bounds: [f32; 4],
}

/// A line that may reach a place, as it reads there.
pub(super) struct Near<'a> {
    pub line: &'a Arc<Line>,
    pub home: &'a Arc<Cell>,
    pub map: Map,
    /// The box around it.
    pub room: [f64; 4],
}

impl Touch {
    /// How it reads in `tile`, if it may show there.
    fn shown(&self, tile: &Cell) -> Option<Map> {
        let map = self.home.map(tile)?;
        let [left, top, right, bottom] = self.bounds.map(f64::from);
        let [left, top] = map.at([left, top]);
        let [right, bottom] = map.at([right, bottom]);
        (right > -2.0 && bottom > -2.0 && left < CELL + 2.0 && top < CELL + 2.0).then_some(map)
    }
}

/// One level of a layer.
#[derive(Debug, Default)]
struct Level {
    /// The lines that reach each cell.
    touch: HashMap<Place, Vec<Touch>>,
    /// How many cells up to [`UNDER`] levels further in below each cell a
    /// line reaches.
    under: HashMap<Place, u32>,
}

/// What a cell shows of lines a million times as large and larger.
type Far = Arc<Vec<Deep>>;

/// One layer of an endless canvas.
#[derive(Debug)]
pub(super) struct Layer {
    pub id: EntityId,
    pub style: LayerStyle,
    levels: BTreeMap<i64, Level>,
    /// The cells that hold lines: the entity, its revision and its lines
    /// in order.
    pub cells: HashMap<EntityId, Held>,
    places: HashMap<Cell, EntityId>,
    /// The number of the last line.
    last: i64,
    /// Goes up when its lines are not as they were.
    stamp: u64,
    lines: usize,
    /// Those of them that are parts of a stroke, by what the parts of one
    /// have in common ([`Line::stroke`]).
    pub strokes: HashMap<i64, Vec<Placed>>,
    /// The highest number lines ever had in each room between two lines
    /// ([`Line::ROOM`]) that what was cut from one went to.
    between: HashMap<i64, i64>,
    far: Mutex<HashMap<Cell, Far>>,
    /// The cells still to be read, the last one first, when there was no
    /// time for all of them, and the state of the document they are of.
    left: Option<(u64, Vec<EntityId>)>,
    /// The lines that are held in the hand and do not show.
    pub up: Option<Numbers>,
}

#[derive(Debug)]
pub(super) struct Held {
    pub home: Arc<Cell>,
    revision: u64,
    pub lines: Vec<Arc<Line>>,
    /// The box around what its lines draw.
    pub rect: Option<[f64; 4]>,
}

/// What is different since the last look.
#[derive(Clone, Debug, Default)]
pub struct Change {
    /// Layers, their looks or the paper: all of what shows.
    pub all: bool,
    /// Lines that came or went, with the cell their numbers are in.
    pub lines: Vec<(Arc<Cell>, Arc<Line>)>,
    /// There was no time to look at all of it; the next look goes on.
    pub more: bool,
}

impl Change {
    /// Whether nothing is different.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        !self.all && self.lines.is_empty()
    }

    /// Whether `tile` may look different after it.
    #[must_use]
    pub fn shows_in(&self, tile: &Cell) -> bool {
        self.all
            || self
                .lines
                .iter()
                .any(|(home, line)| reaches(line, home, tile))
    }
}

/// What lines are sorted by: their number, and a line found twice next to
/// itself.
pub(super) fn in_order(line: &Arc<Line>) -> (i64, usize) {
    (line.order, Arc::as_ptr(line) as usize)
}

/// Whether `line`, with its numbers in `home`, may show in `tile`.
pub(super) fn reaches(line: &Line, home: &Cell, tile: &Cell) -> bool {
    if tile.level - home.level >= DEEP {
        // So near, the cell above tells it.
        let up = u32::try_from(tile.level - home.level - DEEP + 1).unwrap_or(u32::MAX);
        return reaches(line, home, &tile.above(up));
    }
    if home.level - tile.level > i64::from(UNDER) {
        return false;
    }
    home.map(tile).is_some_and(|map| {
        let [left, top, right, bottom] = line.bounds();
        let [left, top] = map.at([left, top]);
        let [right, bottom] = map.at([right, bottom]);
        right > -2.0 && bottom > -2.0 && left < CELL + 2.0 && top < CELL + 2.0
    })
}

/// The box around two.
fn both(a: [f64; 4], b: [f64; 4]) -> [f64; 4] {
    [
        a[0].min(b[0]),
        a[1].min(b[1]),
        a[2].max(b[2]),
        a[3].max(b[3]),
    ]
}

/// The cells of its own level that `line` reaches, as steps from its own.
pub(super) fn reached(line: &Line) -> HashSet<[i64; 2]> {
    /// What is farther than so many cells from a place of a line does not
    /// show it, however wide it says it is.
    const MOST: i64 = 512;
    let mut out = HashSet::new();
    let mut last = [0, 0, -1, -1];
    let mut add = |[left, top, right, bottom]: [f64; 4]| {
        // A tile has a rim of a pixel, and a rim is averaged over one.
        let cells = |from: f64, to: f64| {
            let middle = ((from + to) * 0.5 / CELL).floor() as i64;
            let [from, to] = [from - 2.0, to + 2.0].map(|v| (v / CELL).floor() as i64);
            [
                from.max(middle.saturating_sub(MOST)),
                to.min(middle.saturating_add(MOST)),
            ]
        };
        let ([x0, x1], [y0, y1]) = (cells(left, right), cells(top, bottom));
        // The pieces of a wide line mostly reach the same ones.
        if [x0, y0, x1, y1] == last {
            return;
        }
        last = [x0, y0, x1, y1];
        for y in y0..=y1 {
            for x in x0..=x1 {
                out.insert([x, y]);
            }
        }
    };
    if line.kind.is_filled() {
        add(line.bounds());
    } else {
        let reach = line.reach();
        for piece in line.pieces() {
            along(&piece, reach, 12, &mut add);
        }
    }
    out
}

/// Tells `add` the boxes `piece` of a line is in, which reaches `reach`
/// farther than it is wide: small ones along a long one, which would have
/// most cells of its own box for nothing.
fn along(piece: &Piece, reach: f64, more: u32, add: &mut impl FnMut([f64; 4])) {
    /// A box that many units across is small.
    const SMALL: f64 = CELL * 4.0;
    let area = wider(around(piece), reach);
    let [wide, high] = [0, 1].map(|axis| area[axis + 2] - area[axis]);
    let widest = piece.iter().map(|knot| knot.radius).fold(0.0, f64::max);
    let small = SMALL + (widest + reach) * 4.0;
    if more == 0 || wide.max(high) <= small {
        add(area);
        return;
    }
    for half in halves(piece) {
        along(&half, reach, more - 1, add);
    }
}

impl Layer {
    pub fn new(id: EntityId, style: LayerStyle) -> Self {
        Self {
            id,
            style,
            levels: BTreeMap::new(),
            cells: HashMap::new(),
            places: HashMap::new(),
            last: 0,
            stamp: 0,
            lines: 0,
            strokes: HashMap::new(),
            between: HashMap::new(),
            far: Mutex::default(),
            left: None,
            up: None,
        }
    }

    /// Counts as different, though its lines are the same.
    pub fn stir(&mut self) {
        self.stamp += 1;
    }

    /// Whether the line `order` is held in the hand.
    fn is_up(&self, order: i64) -> bool {
        self.up.as_ref().is_some_and(|up| up.contains(&order))
    }

    /// Takes in a line that no document holds.
    pub fn hold(&mut self, home: &Arc<Cell>, line: &Arc<Line>) {
        self.put(home, line);
        let rect = (!line.kind.erases()).then(|| line.bounds());
        // An id of its own for each cell, which the default one is not.
        let id = match self.places.entry((**home).clone()) {
            Entry::Occupied(known) => *known.get(),
            Entry::Vacant(new) => *new.insert(EntityId::new()),
        };
        let held = self.cells.entry(id).or_insert_with(|| Held {
            home: Arc::clone(home),
            revision: 0,
            lines: Vec::new(),
            rect: None,
        });
        held.lines.push(Arc::clone(line));
        held.rect = held.rect.into_iter().chain(rect).reduce(both);
    }

    fn put(&mut self, home: &Arc<Cell>, line: &Arc<Line>) {
        self.last = self.last.max(line.order);
        self.lines += 1;
        if line.order.rem_euclid(Line::ROOM) != 0 {
            let room = line.order.div_euclid(Line::ROOM);
            let last = self.between.entry(room).or_insert(line.order);
            *last = line.order.max(*last);
        }
        if let Some(stroke) = line.stroke() {
            let parts = self.strokes.entry(stroke).or_default();
            parts.push((Arc::clone(home), Arc::clone(line)));
        }
        self.forget(home.level);
        let [left, top, right, bottom] = line.bounds();
        // Rounded, but never inwards.
        let bounds = [
            left as f32 - 0.1,
            top as f32 - 0.1,
            right as f32 + 0.1,
            bottom as f32 + 0.1,
        ];
        for by in reached(line) {
            let cell = home.beside(by);
            let level = self.levels.entry(cell.level).or_default();
            let touches = level
                .touch
                .entry((cell.x.clone(), cell.y.clone()))
                .or_default();
            touches.push(Touch {
                line: Arc::clone(line),
                home: Arc::clone(home),
                bounds,
            });
            if touches.len() == 1 {
                self.count_under(&cell, true);
            }
        }
    }

    fn take(&mut self, home: &Cell, line: &Arc<Line>) {
        self.lines -= 1;
        if let Some(stroke) = line.stroke()
            && let Some(parts) = self.strokes.get_mut(&stroke)
        {
            parts.retain(|(_, part)| !Arc::ptr_eq(part, line));
            if parts.is_empty() {
                self.strokes.remove(&stroke);
            }
        }
        self.forget(home.level);
        for by in reached(line) {
            let cell = home.beside(by);
            let place = (cell.x.clone(), cell.y.clone());
            let Some(level) = self.levels.get_mut(&cell.level) else {
                continue;
            };
            let Some(touches) = level.touch.get_mut(&place) else {
                continue;
            };
            touches.retain(|touch| !Arc::ptr_eq(&touch.line, line));
            if touches.is_empty() {
                level.touch.remove(&place);
                self.count_under(&cell, false);
            }
        }
    }

    /// Tells the cells above `cell` that a line reaches it, or none does
    /// any more.
    fn count_under(&mut self, cell: &Cell, there: bool) {
        for up in 1..=UNDER {
            let above = cell.above(up);
            let level = self.levels.entry(above.level).or_default();
            let place = (above.x, above.y);
            if there {
                *level.under.entry(place).or_default() += 1;
            } else if let Some(count) = level.under.get_mut(&place) {
                *count -= 1;
                if *count == 0 {
                    level.under.remove(&place);
                }
            }
        }
        if !there {
            self.levels
                .retain(|_, level| !level.touch.is_empty() || !level.under.is_empty());
        }
    }

    /// Forgets what cells far enough in below `level` showed.
    pub fn forget(&mut self, level: i64) {
        let far = self.far.get_mut().unwrap_or_else(|held| held.into_inner());
        far.retain(|cell, _| cell.level < level.saturating_add(DEEP));
    }

    fn touching(&self, cell: &Cell) -> &[Touch] {
        self.levels
            .get(&cell.level)
            .and_then(|level| level.touch.get(&(cell.x.clone(), cell.y.clone())))
            .map_or(&[], Vec::as_slice)
    }

    /// The level furthest out that has a line.
    fn first(&self) -> Option<i64> {
        self.levels
            .iter()
            .find(|(_, level)| !level.touch.is_empty())
            .map(|(level, _)| *level)
    }

    /// What `cell` shows of the lines [`DEEP`] levels further out and
    /// more.
    fn far(&self, cell: &Cell) -> Far {
        let Some(first) = self.first() else {
            return Far::default();
        };
        let known = |cell: &Cell| {
            let far = self.far.lock().unwrap_or_else(|held| held.into_inner());
            far.get(cell).cloned()
        };
        // Up to one that is known, or where there are none yet.
        let mut way = Vec::new();
        let mut at = cell.clone();
        let mut fields = loop {
            if at.level - DEEP < first {
                break Far::default();
            }
            if let Some(known) = known(&at) {
                break known;
            }
            let above = at.above(1);
            way.push(at);
            at = above;
        };
        while let Some(cell) = way.pop() {
            let mut here: Vec<Deep> = fields
                .iter()
                .filter_map(|deep| deep.quarter(cell.quarter()))
                .collect();
            for touch in self.touching(&cell.above(DEEP as u32)) {
                if self.is_up(touch.line.order) {
                    continue;
                }
                here.extend(Deep::of(&touch.line, &touch.home, &cell));
            }
            here.sort_by_key(|deep| deep.line.order);
            // Nothing under full, opaque ink shows ever again.
            if let Some(last) = here.iter().rposition(Deep::hides) {
                here.drain(..last);
            }
            fields = Arc::new(here);
            let mut far = self.far.lock().unwrap_or_else(|held| held.into_inner());
            if far.len() >= FIELDS {
                far.clear();
            }
            far.insert(cell, Arc::clone(&fields));
        }
        fields
    }
}

/// What a tile has to paint of a layer, in the order it was drawn.
#[derive(Debug)]
pub(super) enum Item {
    /// A line looked at itself.
    Line(Arc<Line>, Map),
    /// One so large only a field is left of it.
    Deep(Deep),
}

impl Item {
    pub fn line(&self) -> &Arc<Line> {
        match self {
            Self::Line(line, _) => line,
            Self::Deep(deep) => &deep.line,
        }
    }
}

/// A layer as one tile needs it.
#[derive(Debug)]
pub(super) struct Sheet {
    pub id: EntityId,
    pub style: LayerStyle,
    pub items: Vec<Item>,
}

/// An endless canvas as it can be looked at: its layers and lines, found
/// by place.
#[derive(Debug, Default)]
pub struct World {
    pub(super) layers: Vec<Layer>,
    pub(super) paper: Option<Color>,
    revision: Option<u64>,
    stamp: u64,
    /// Layers that are gone. Letting go of many lines takes a while.
    gone: Vec<Layer>,
    /// The brushes lines are drawn with.
    brushes: store::Brushes,
}

/// Layers a [`World`] has done with.
#[derive(Debug)]
pub struct Gone(#[allow(dead_code, reason = "held to be let go of elsewhere")] Vec<Layer>);

impl World {
    /// Looks at `picture` again and says what is different. Cells nobody
    /// touched are only looked at from outside.
    pub fn follow(&mut self, arena: &Arena, picture: EntityId) -> Change {
        self.follow_until(arena, picture, &|| false)
    }

    /// Like [`Self::follow`], but stops when `late` says so; the next
    /// call goes on where it was ([`Change::more`]).
    pub fn follow_until(
        &mut self,
        arena: &Arena,
        picture: EntityId,
        late: &dyn Fn() -> bool,
    ) -> Change {
        let mut change = Change::default();
        if self.revision == Some(arena.revision()) {
            return change;
        }
        self.revision = Some(arena.revision());
        let mut paper = None;
        self.brushes.follow(arena, picture);
        let mut before = std::mem::take(&mut self.layers);
        let order: Vec<EntityId> = before.iter().map(|layer| layer.id).collect();
        for id in picture::layers(arena, picture) {
            let Ok(entity) = arena.get_by_id(id) else {
                continue;
            };
            let style = LayerStyle::of(entity);
            match LayerKind::of(entity) {
                LayerKind::Paper if style.visible => paper = Some(picture::paper_color(entity)),
                LayerKind::Raster => {
                    let mut layer = match before.iter().position(|layer| layer.id == id) {
                        Some(at) => before.swap_remove(at),
                        None => Layer::new(id, style),
                    };
                    change.all |= layer.style != style;
                    layer.style = style;
                    let before = change.lines.len();
                    layer.follow(arena, late, &mut change);
                    layer.stamp += u64::from(change.lines.len() > before);
                    self.layers.push(layer);
                }
                _ => {}
            }
        }
        change.all |= order != self.layers.iter().map(|layer| layer.id).collect::<Vec<_>>();
        change.all |= paper != self.paper;
        self.paper = paper;
        self.gone.append(&mut before);
        if change.more {
            self.revision = None;
        }
        self.stamp += u64::from(!change.is_empty());
        change
    }

    /// The world of one layer.
    pub(super) fn of_layer(layer: Layer) -> Self {
        Self {
            layers: vec![layer],
            stamp: 1,
            ..Self::default()
        }
    }

    /// `other` comes in the place of this one, which is handed back to be
    /// let go of. It counts on from it, so what was painted of this one is
    /// known to be old.
    pub fn replaced(&mut self, other: Self) -> Self {
        let stamp = self.stamp + 1;
        std::mem::replace(self, Self { stamp, ..other })
    }

    /// The cells `cells` of `layer` are the only things that are different
    /// since the arena was at `before`; some may be gone. That is learnt
    /// without a look at anything else. `None` when it was not up to date
    /// then.
    pub fn follow_some(
        &mut self,
        arena: &Arena,
        before: u64,
        layer: EntityId,
        cells: &[EntityId],
    ) -> Option<Change> {
        if self.revision != Some(before) {
            return None;
        }
        let layer = self.layers.iter_mut().find(|known| known.id == layer)?;
        let mut change = Change::default();
        for cell in cells {
            if arena.get_by_id(*cell).is_ok() {
                layer.read(arena, *cell, &mut change);
            } else {
                layer.lose(*cell, &mut change);
            }
        }
        layer.stamp += u64::from(!change.is_empty());
        self.revision = Some(arena.revision());
        self.stamp += u64::from(!change.is_empty());
        Some(change)
    }

    /// What shows is different without the document being so.
    pub(super) fn stirred(&mut self) {
        self.stamp += 1;
    }

    /// What is left of layers that are gone, to be let go of where it
    /// holds nobody up.
    pub fn take_gone(&mut self) -> Option<Gone> {
        (!self.gone.is_empty()).then(|| Gone(std::mem::take(&mut self.gone)))
    }

    /// Counts the times [`Self::follow`] found something different.
    #[must_use]
    pub fn stamp(&self) -> u64 {
        self.stamp
    }

    /// Whether [`Self::follow`] has looked at `arena` as it is now.
    #[must_use]
    pub fn is_up_to_date(&self, arena: &Arena) -> bool {
        self.revision == Some(arena.revision())
    }

    /// The color of the paper; `None` when it is hidden.
    #[must_use]
    pub fn paper(&self) -> Option<Color> {
        self.paper
    }

    /// How many lines there are.
    #[must_use]
    pub fn lines(&self) -> usize {
        self.layers.iter().map(|layer| layer.lines).sum()
    }

    /// The number the next line of `layer` gets ([`Line::after`]).
    #[must_use]
    pub fn next(&self, layer: EntityId) -> i64 {
        self.layer(layer)
            .map_or(Line::ROOM, |layer| Line::after(layer.last))
    }

    /// Goes up when the lines of `layer` are not as they were; `None`
    /// when it is not one of the layers.
    #[must_use]
    pub fn layer_stamp(&self, layer: EntityId) -> Option<u64> {
        self.layer(layer).map(|layer| layer.stamp)
    }

    /// How `layer` is laid over the ones below it.
    #[must_use]
    pub fn layer_style(&self, layer: EntityId) -> Option<LayerStyle> {
        self.layer(layer).map(|layer| layer.style)
    }

    /// The entity that holds the lines of `layer` in `cell`.
    #[must_use]
    pub fn entity(&self, layer: EntityId, cell: &Cell) -> Option<EntityId> {
        self.layer(layer)?.places.get(cell).copied()
    }

    pub(super) fn layer(&self, id: EntityId) -> Option<&Layer> {
        self.layers.iter().find(|layer| layer.id == id)
    }

    /// Every line of the layers that show, with the cell its numbers are
    /// in.
    pub fn shown(&self) -> impl Iterator<Item = (&Arc<Cell>, &Arc<Line>)> {
        self.layers
            .iter()
            .filter(|layer| layer.style.visible)
            .flat_map(|layer| layer.cells.values())
            .flat_map(|held| held.lines.iter().map(|line| (&held.home, line)))
    }

    /// The cells of one layer, or of all that show.
    pub(super) fn held(&self, one: Option<EntityId>) -> impl Iterator<Item = &Held> {
        self.layers
            .iter()
            .filter(move |layer| one.map_or(layer.style.visible, |id| layer.id == id))
            .flat_map(|layer| layer.cells.values())
    }

    /// The lines of `layer` that may show in `tile`, with the cell each
    /// is kept in, in the order they were drawn.
    #[must_use]
    pub fn lines_in(&self, layer: EntityId, tile: &Cell) -> Vec<(Arc<Cell>, Arc<Line>)> {
        let Some(layer) = self.layer(layer) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        layer.near(tile, |touch, _| {
            out.push((Arc::clone(&touch.home), Arc::clone(&touch.line)));
        });
        out.sort_by_key(|(_, line)| in_order(line));
        out.dedup_by(|a, b| Arc::ptr_eq(&a.1, &b.1));
        out
    }

    /// What `tile` shows, layer by layer from the bottom: of all that
    /// show or of one alone.
    pub(super) fn sheets(&self, tile: &Cell, one: Option<EntityId>) -> Vec<Sheet> {
        self.layers
            .iter()
            .filter(|layer| one.map_or(layer.style.visible, |id| layer.id == id))
            .map(|layer| {
                let mut items: Vec<Item> =
                    layer.far(tile).iter().cloned().map(Item::Deep).collect();
                layer.near(tile, |touch, map| {
                    if layer.is_up(touch.line.order) {
                        return;
                    }
                    items.push(Item::Line(Arc::clone(&touch.line), map));
                });
                items.sort_by_key(|item| in_order(item.line()));
                items.dedup_by(|a, b| Arc::ptr_eq(a.line(), b.line()));
                Sheet {
                    id: layer.id,
                    style: layer.style,
                    items,
                }
            })
            .collect()
    }
}

impl Layer {
    /// Reads the cells that are not as they were.
    fn follow(&mut self, arena: &Arena, late: &dyn Fn() -> bool, change: &mut Change) {
        let mut left = match self.left.take() {
            Some((revision, left)) if revision == arena.revision() => left,
            _ => {
                if !self.let_go(arena, late, change) {
                    return;
                }
                let mut left = arena.relations().targets(self.id, store::CELLS);
                left.reverse();
                left
            }
        };
        while let Some(id) = left.pop() {
            if self.read(arena, id, change) && late() {
                change.more = true;
                break;
            }
        }
        self.left = Some((arena.revision(), left));
    }

    /// Lets go of the cells that are gone; `false` when there was no time
    /// for all of them.
    fn let_go(&mut self, arena: &Arena, late: &dyn Fn() -> bool, change: &mut Change) -> bool {
        let now = arena.relations().targets(self.id, store::CELLS);
        let there: HashSet<EntityId> = now.iter().copied().collect();
        let gone: Vec<EntityId> = self
            .cells
            .keys()
            .filter(|id| !there.contains(id))
            .copied()
            .collect();
        for id in gone {
            if self.lose(id, change) && late() {
                change.more = true;
                return false;
            }
        }
        true
    }

    /// Lets go of the cell `id`; `false` when it was not known.
    fn lose(&mut self, id: EntityId, change: &mut Change) -> bool {
        let Some(held) = self.cells.remove(&id) else {
            return false;
        };
        if self.places.get(&*held.home) == Some(&id) {
            self.places.remove(&*held.home);
        }
        for line in &held.lines {
            self.take(&held.home, line);
            change
                .lines
                .push((Arc::clone(&held.home), Arc::clone(line)));
        }
        true
    }

    /// Reads the cell `id` if it is not as it was; `true` when it did.
    fn read(&mut self, arena: &Arena, id: EntityId, change: &mut Change) -> bool {
        let Ok(entity) = arena.get_by_id(id) else {
            return false;
        };
        let revision = entity.revision();
        if self
            .cells
            .get(&id)
            .is_some_and(|held| held.revision == revision)
        {
            return false;
        }
        let Some(home) = store::home(entity) else {
            return false;
        };
        let old = self.cells.remove(&id);
        let home = match &old {
            Some(held) if *held.home == home => Arc::clone(&held.home),
            _ => Arc::new(home),
        };
        let (old, was) = old.map_or_else(Default::default, |held| (held.lines, held.rect));
        let mut lines = store::lines(entity);
        // The same line read again stays the one that is known.
        let known: HashMap<i64, &Arc<Line>> = old.iter().map(|line| (line.order, line)).collect();
        let mut same = HashSet::new();
        let mut added = Vec::new();
        for line in &mut lines {
            match known.get(&line.order) {
                Some(was) if Arc::ptr_eq(was, line) || ***was == **line => {
                    *line = Arc::clone(was);
                    same.insert(line.order);
                }
                _ => {
                    self.put(&home, line);
                    added.push(Arc::clone(line));
                    change.lines.push((Arc::clone(&home), Arc::clone(line)));
                }
            }
        }
        for line in old.iter().filter(|line| !same.contains(&line.order)) {
            self.take(&home, line);
            change.lines.push((Arc::clone(&home), Arc::clone(line)));
        }
        self.places.insert((*home).clone(), id);
        // Only a cell that lost a line may take less room than before.
        let (was, new) = if same.len() == old.len() {
            (was, &added)
        } else {
            (None, &lines)
        };
        let rect = new
            .iter()
            .filter(|line| !line.kind.erases())
            .map(|line| line.bounds())
            .chain(was)
            .reduce(both);
        self.cells.insert(
            id,
            Held {
                home,
                revision,
                lines,
                rect,
            },
        );
        true
    }

    /// The highest number from `order` on that is taken before the one of
    /// the next line.
    pub fn last_beside(&self, order: i64) -> i64 {
        let room = order.div_euclid(Line::ROOM);
        self.between
            .get(&room)
            .map_or(order, |last| order.max(*last))
    }

    /// Goes through the cells whose lines may reach into `area` of `tile`
    /// and tells `see` of each line in those that are `fresh`, some of
    /// them more than once. Only the cells there are looked into, and none
    /// so far in that it is under `least` units wide.
    pub fn reaching<'a>(
        &'a self,
        tile: &Cell,
        area: [f64; 4],
        least: f64,
        mut fresh: impl FnMut(&Cell) -> bool,
        mut see: impl FnMut(Near<'a>),
    ) {
        // Cells as large as it: it meets four of them at most.
        let wide = (area[2] - area[0]).max(area[3] - area[1]);
        let up = (wide / CELL).log2().ceil();
        let base = tile.at_level(tile.level - up.clamp(-50.0, 40.0) as i64);
        let Some(map) = tile.map(&base) else {
            return;
        };
        let [[left, top], [right, bottom]] =
            [[area[0], area[1]], [area[2], area[3]]].map(|at| map.at(at));
        let span = |from: f64, to: f64| {
            let from = (from / CELL).floor() as i64;
            from..=((to / CELL).floor() as i64).min(from.saturating_add(2))
        };
        let cells: Vec<(Cell, [f64; 2])> = span(top, bottom)
            .flat_map(|y| span(left, right).map(move |x| [x, y]))
            .map(|by| (base.beside(by), by.map(|v| v as f64 * CELL)))
            .collect();
        let mut look = |cell: &Cell, touches: &'a [Touch]| {
            if touches.is_empty() || !fresh(cell) {
                return;
            }
            // Most of them have their numbers in the same few cells.
            let mut known: Option<(&Arc<Cell>, Option<Map>)> = None;
            for touch in touches {
                let map = match known {
                    Some((home, map)) if Arc::ptr_eq(home, &touch.home) => map,
                    _ => {
                        let map = touch.home.map(tile);
                        known = Some((&touch.home, map));
                        map
                    }
                };
                let Some(map) = map else {
                    continue;
                };
                let [left, top, right, bottom] = touch.bounds.map(f64::from);
                let ([left, top], [right, bottom]) = (map.at([left, top]), map.at([right, bottom]));
                see(Near {
                    line: &touch.line,
                    home: &touch.home,
                    map,
                    room: [left, top, right, bottom],
                });
            }
        };
        // The cells above them and themselves.
        let first = (tile.level - DEEP + 1).min(base.level);
        for (level, held) in self.levels.range(first..=base.level) {
            let mut known: Vec<Cell> = Vec::new();
            for (cell, _) in &cells {
                let above = cell.above((base.level - level) as u32);
                if known.contains(&above) {
                    continue;
                }
                let place = (above.x.clone(), above.y.clone());
                look(&above, held.touch.get(&place).map_or(&[], Vec::as_slice));
                known.push(above);
            }
        }
        // And what is below, as long as there is anything.
        let least = least * map.scale;
        let mut left_to: Vec<(Cell, [f64; 2], f64)> = (cells.into_iter())
            .map(|(cell, at)| (cell, at, CELL))
            .collect();
        while let Some((cell, at, wide)) = left_to.pop() {
            let wide = wide * 0.5;
            let place = (cell.x.clone(), cell.y.clone());
            let under = self
                .levels
                .get(&cell.level)
                .is_some_and(|level| level.under.contains_key(&place));
            if !under || wide < least {
                continue;
            }
            let inner = cell.below(1);
            for by in [[0, 0], [1, 0], [0, 1], [1, 1]] {
                let at = [0, 1].map(|axis| at[axis] + by[axis] as f64 * wide);
                if at[0] > right || at[0] + wide < left || at[1] > bottom || at[1] + wide < top {
                    continue;
                }
                let cell = inner.beside(by);
                look(&cell, self.touching(&cell));
                left_to.push((cell, at, wide));
            }
        }
    }

    /// Every line looked at itself that may show in `tile`, some more
    /// than once.
    fn near(&self, tile: &Cell, mut see: impl FnMut(&Touch, Map)) {
        let mut look = |touches: &[Touch]| {
            for touch in touches {
                if let Some(map) = touch.shown(tile) {
                    see(touch, map);
                }
            }
        };
        // The cells above it and itself.
        for (level, _) in self.levels.range(tile.level - DEEP + 1..=tile.level) {
            look(self.touching(&tile.above((tile.level - level) as u32)));
        }
        // And what is below, as long as there is anything: also what is
        // below the cells beside it as far as the tile's rim goes.
        let mut left: Vec<(Cell, [f64; 2], f64)> = Vec::new();
        for y in -1..=1 {
            for x in -1..=1 {
                left.push((tile.beside([x, y]), [x, y].map(|v| v as f64 * CELL), CELL));
            }
        }
        while let Some((cell, at, wide)) = left.pop() {
            let place = (cell.x.clone(), cell.y.clone());
            let under = self
                .levels
                .get(&cell.level)
                .is_some_and(|level| level.under.contains_key(&place));
            if !under || cell.level - tile.level >= i64::from(UNDER) {
                continue;
            }
            let first = cell.below(1);
            let wide = wide * 0.5;
            for by in [[0, 0], [1, 0], [0, 1], [1, 1]] {
                let at = [0, 1].map(|axis| at[axis] + by[axis] as f64 * wide);
                if at.iter().any(|v| v + wide < -1.0 || *v > CELL + 1.0) {
                    continue;
                }
                let cell = first.beside(by);
                look(self.touching(&cell));
                left.push((cell, at, wide));
            }
        }
    }
}
