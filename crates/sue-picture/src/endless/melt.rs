//! Turning lines into pixels.
//!
//! What is drawn on a raster layer goes into the document as a line, as it
//! does on any layer, so it shows at once. Then it melts: the line goes,
//! and the pixels of the cells it was on have it ([`super::pane`]). All
//! the lines of a layer melt the same way when it is rasterized.
//!
//! [`World::melt`] says what there is to do, a [`Job`] for each cell, and
//! needs the world only for that. The jobs are done on any thread, and
//! [`put`] puts what they made into the document.
//!
//! A line goes into the pixels its cell has, unless something of another
//! level was painted there after them: then it has to lie over that, and
//! the cell gets a second pane. So a stroke costs the cells it is on and
//! nothing else, however much finer detail lies under it.

use std::cell::Cell as Slot;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use sue_core::txn::{
    DespawnEntity, RasterEdit, RasterPatch, ReplaceComponent, SetProperty, SpawnEntity,
};
use sue_core::{
    Arena, Entity, EntityId, PixelFormat, RasterTile2D, Relation, ReversibleTransaction, TxnError,
    Value,
};

use super::cell::{Cell, Map};
use super::cover::{Cover, ROW, RUN, SIDE};
use super::index::{Item, Layer, World, reached, reaches};
use super::line::Line;
use super::pace;
use super::paint::{self, CLEAR, Laid, Px, byte};
use super::pane::{self, HOLES, PAST, Pane, WIDE, is_empty, stain};
use super::store::{CELLS, PLACE, RASTER};
use super::tile::{self, Ground, Hurry, Shown};
use crate::doc::Edit;

/// Pixels along the side of a block: what of a pane is looked at, and kept
/// for undo, at once.
const BLOCK: usize = 64;

/// How many blocks a pane is wide and high.
const BLOCKS: usize = WIDE / BLOCK;

/// How many levels further in than a line its pixels may be at most.
const FINEST: u32 = 3;

/// A line that melts, as it reads in the cell it melts into.
#[derive(Debug)]
struct Lay {
    line: Arc<Line>,
    map: Map,
    /// The parts of the same stroke that came before it.
    before: Vec<(Arc<Line>, Map)>,
}

/// What lines do to the pixels of one cell.
#[derive(Debug)]
pub struct Job {
    cell: Cell,
    /// The number of its pane.
    order: i64,
    /// The pane they go into, when there is one.
    into: Option<Arc<Pane>>,
    lines: Vec<Lay>,
    /// What is on the layer in the cell, when a brush has to know.
    ground: Vec<Item>,
    /// Something is under the pane that an eraser takes away too.
    holes: bool,
}

/// What became of the pixels of one cell.
#[derive(Debug)]
pub struct Made {
    cell: Cell,
    order: i64,
    /// The entity they were in, and what they were.
    into: Option<(EntityId, RasterTile2D)>,
    what: What,
}

#[derive(Debug)]
enum What {
    /// They are as they were.
    Same,
    /// There are none any more.
    Gone,
    /// These, where there were none or where most are different.
    All(RasterTile2D),
    /// These, different where the patches are.
    Some(RasterTile2D, Vec<RasterPatch>),
}

/// Finds out which lines go where.
struct Plan<'a> {
    layer: Option<&'a Layer>,
    /// The levels lines go to.
    levels: BTreeSet<i64>,
    /// The last job for each cell.
    tops: HashMap<Cell, usize>,
    /// The highest number of a new pane under each cell.
    under: HashMap<Cell, i64>,
    jobs: Vec<Job>,
}

impl Plan<'_> {
    /// Whether something of another level that is over or under `cell`
    /// came after `order`.
    fn is_covered(&self, cell: &Cell, order: i64) -> bool {
        let above = |level: &i64| {
            let up = u32::try_from(cell.level - level).unwrap_or(u32::MAX);
            (self.tops.get(&cell.above(up))).is_some_and(|at| self.jobs[*at].order > order)
        };
        self.levels.range(..cell.level).any(above)
            || self.under.get(cell).is_some_and(|last| *last > order)
            || (self.layer).is_some_and(|layer| layer.is_covered(cell, order))
    }

    /// The job for a line numbered `order` in `cell`; `None` when it
    /// `erases` and nothing is there.
    fn job(&mut self, cell: &Cell, order: i64, erases: bool) -> Option<&mut Job> {
        let begun = self.tops.get(cell).copied();
        let pane = match begun {
            Some(_) => None,
            None => (self.layer).and_then(|layer| layer.panes(cell).last()),
        };
        let last = begun
            .map(|at| self.jobs[at].order)
            .or(pane.map(|pane| pane.order));
        let goes_on = last.is_some_and(|last| !self.is_covered(cell, last));
        if goes_on && let Some(at) = begun {
            return self.jobs.get_mut(at);
        }
        let pane = pane.filter(|_| goes_on).cloned();
        if pane.is_none() {
            if erases && last.is_none() && !self.is_covered(cell, i64::MIN) {
                return None;
            }
            for level in self.levels.range(..cell.level) {
                let up = u32::try_from(cell.level - level).unwrap_or(u32::MAX);
                let last = self.under.entry(cell.above(up)).or_insert(order);
                *last = order.max(*last);
            }
        }
        let at = self.jobs.len();
        self.tops.insert(cell.clone(), at);
        self.jobs.push(Job {
            cell: cell.clone(),
            order: pane.as_ref().map_or(order, |pane| pane.order),
            into: pane,
            lines: Vec::new(),
            ground: Vec::new(),
            holes: false,
        });
        self.jobs.last_mut()
    }
}

/// The cells `finer` levels further in than `home` that `line` is on.
fn cells(line: &Line, home: &Cell, finer: u32) -> Vec<Cell> {
    let all = reached(line).into_iter().map(|by| home.beside(by));
    if finer == 0 {
        return all.collect();
    }
    let side = 1_i64 << finer;
    all.flat_map(|cell| {
        let first = cell.below(finer);
        (0..side * side).map(move |at| first.beside([at % side, at / side]))
    })
    .filter(|cell| reaches(line, home, cell))
    .collect()
}

/// Whether `line` covers all it is on but for its softened rim. The parts
/// of such a stroke lie over each other as any two lines do. Were a part
/// only laid where those before it are not, the rims of the two would leave
/// a gap, since their pixels are not of one size.
fn is_solid(line: &Line) -> bool {
    line.brushed.is_none()
        && line.is_hard()
        && line.opacity >= 1.0
        && line.knots.iter().all(|knot| knot.strength >= 1.0)
}

impl World {
    /// What there is to do so that lines of `layer` become pixels: those
    /// numbered `which`, or all. Their pixels are as large as a unit of
    /// their cell, or `finer` levels smaller.
    #[must_use]
    pub fn melt(&self, layer: EntityId, which: Option<&HashSet<i64>>, finer: u32) -> Vec<Job> {
        let Some(known) = self.layer(layer) else {
            return Vec::new();
        };
        let mut lines: Vec<(&Arc<Cell>, &Arc<Line>)> = (known.cells.values())
            .flat_map(|held| held.lines.iter().map(|line| (&held.home, line)))
            .filter(|(_, line)| which.is_none_or(|which| which.contains(&line.order)))
            .collect();
        lines.sort_by_key(|(_, line)| line.order);
        // The parts of a stroke were drawn at any zoom, not at that of
        // now.
        let finer = |line: &Line| finer.max(u32::from(line.part > 0)).min(FINEST);
        let mut plan = Plan {
            layer: Some(known),
            levels: (lines.iter())
                .map(|(home, line)| home.level + i64::from(finer(line)))
                .collect(),
            tops: HashMap::new(),
            under: HashMap::new(),
            jobs: Vec::new(),
        };
        let mut stroke: Vec<(&Arc<Cell>, &Arc<Line>)> = Vec::new();
        for (home, line) in lines {
            if !(stroke.last()).is_some_and(|(_, last)| line.goes_on(last)) {
                stroke.clear();
            }
            for cell in cells(line, home, finer(line)) {
                let Some(map) = home.map(&cell) else {
                    continue;
                };
                let Some(job) = plan.job(&cell, line.order, line.kind.erases()) else {
                    continue;
                };
                let before: &[_] = if is_solid(line) { &[] } else { &stroke };
                job.lines.push(Lay {
                    line: Arc::clone(line),
                    map,
                    before: (before.iter())
                        .filter(|(home, part)| reaches(part, home, &cell))
                        .filter_map(|(home, part)| Some((Arc::clone(part), home.map(&cell)?)))
                        .collect(),
                });
            }
            stroke.push((home, line));
        }
        let holes: Vec<bool> = (plan.jobs.iter())
            .map(|job| plan.is_covered(&job.cell, i64::MIN))
            .collect();
        let mut jobs = plan.jobs;
        for (job, holes) in jobs.iter_mut().zip(holes) {
            job.holes = holes;
            if (job.lines.iter()).any(|lay| paint::blend(&lay.line).is_some()) {
                job.ground = Shown::of_layer(self, &job.cell, layer).items_of(layer);
            }
        }
        jobs
    }
}

/// The buffers a job is done in, kept for the next one.
struct Room {
    cover: Cover,
    /// What the parts of the stroke before cover.
    before: Cover,
    /// The pixels of the pane, where they were needed.
    add: Vec<Px>,
    keep: Vec<f32>,
    /// What the layer shows under the line, with the rim of a tile.
    ground: Vec<Px>,
}

thread_local! {
    static ROOM: Slot<Option<Box<Room>>> = const { Slot::new(None) };
}

impl Room {
    fn new() -> Box<Self> {
        Box::new(Self {
            cover: Cover::default(),
            before: Cover::default(),
            add: vec![CLEAR; WIDE * WIDE],
            keep: vec![1.0; WIDE * WIDE],
            ground: Vec::new(),
        })
    }
}

impl Job {
    /// Does it. `None` when `stop` says that nobody waits for it any more.
    #[must_use]
    pub fn run(&self, stop: &(dyn Fn() -> bool + Sync)) -> Option<Made> {
        pace::at_once(self.in_bits(stop))
    }

    /// [`Self::run`] as work that can be done in [`pace::Bits`].
    pub async fn in_bits(&self, stop: &(dyn Fn() -> bool + Sync)) -> Option<Made> {
        let mut room = ROOM.take().unwrap_or_else(Room::new);
        let what = self.run_in(&mut room, stop).await;
        ROOM.set(Some(room));
        Some(Made {
            cell: self.cell.clone(),
            order: self.order,
            into: (self.into.as_ref()).map(|pane| (pane.id, pane.raster.clone())),
            what: what?,
        })
    }

    async fn run_in(&self, room: &mut Room, stop: &(dyn Fn() -> bool + Sync)) -> Option<What> {
        let was = self.into.as_ref().map(|pane| pane.bytes());
        // The blocks that were needed.
        let mut blocks = 0_u64;
        let blends = !self.ground.is_empty();
        let mut below = 0;
        if blends {
            room.ground.clear();
            room.ground.resize(ROW * SIDE, CLEAR);
        }
        for lay in &self.lines {
            if stop() {
                return None;
            }
            room.cover.clear();
            tile::prepared(&lay.line, &lay.map, &Hurry::default()).await;
            if !tile::draw(&lay.line, &lay.map, &mut room.cover, &mut Hurry::default()) {
                continue;
            }
            room.before.clear();
            let mut parts = false;
            for (line, map) in &lay.before {
                tile::prepared(line, map, &Hurry::default()).await;
                parts |= tile::draw(line, map, &mut room.before, &mut Hurry::default());
            }
            let before = parts.then_some(&room.before);
            if blends {
                // What is under it by now, painted on from where the last
                // one needed it.
                let end = (self.ground).partition_point(|item| item.key().0 < lay.line.order);
                let mut ground = Ground {
                    pixels: &mut room.ground,
                    flat: CLEAR,
                    painted: true,
                };
                let mut cover = Cover::default();
                let hurry = &mut Hurry::default();
                let items = &self.ground[below.min(end)..end];
                let told = &mut None;
                let laid = tile::lay(items, &mut cover, &mut ground, told, hurry, stop);
                laid.await?;
                below = end;
            }
            let laid = Laid::of(&lay.line, &room.cover, before);
            let pixels = (&mut room.add[..], &mut room.keep[..]);
            lay_on(&laid, was, &mut blocks, pixels, &room.ground);
            pace::rest().await;
        }
        Some(self.kept(room, was, blocks))
    }

    /// What is different after the pixels of `blocks` were painted on.
    fn kept(&self, room: &Room, was: Option<&[u8]>, blocks: u64) -> What {
        if blocks == 0 {
            return What::Same;
        }
        let mut bytes = was.map_or_else(|| vec![0; PAST], <[u8]>::to_vec);
        let share = |at: usize| {
            let left = 1.0 - room.add[at][3];
            // Where it is opaque nothing under it shows anyway.
            if left < 1.0 / 510.0 {
                1.0
            } else {
                (room.keep[at] / left).clamp(0.0, 1.0)
            }
        };
        if self.holes
            && bytes.len() == PAST
            && pixels_of(blocks).any(|at| share(at) < 1.0 - 1.0 / 510.0)
        {
            bytes.resize(PAST + WIDE * WIDE, 0);
        }
        let holes = bytes.len() > PAST;
        for at in pixels_of(blocks) {
            let [r, g, b, a] = room.add[at];
            let px = match byte(a) {
                0 => [0; 4],
                alpha => {
                    let [r, g, b] = [r, g, b].map(|v| byte((v / a).clamp(0.0, 1.0)));
                    [r, g, b, alpha]
                }
            };
            bytes[at * 4..at * 4 + 4].copy_from_slice(&px);
            if holes {
                bytes[PAST + at] = byte(1.0 - share(at));
            }
        }
        if was.is_some_and(|was| was == bytes) {
            return What::Same;
        }
        if self.lines.iter().any(|lay| lay.line.kind.erases()) && is_empty(&bytes) {
            return match was {
                Some(_) => What::Gone,
                None => What::Same,
            };
        }
        let side = WIDE as u32;
        let high = if holes { WIDE + HOLES } else { WIDE } as u32;
        let rects = rects(blocks, holes);
        let area: u32 = rects.iter().map(|[_, _, wide, high]| wide * high).sum();
        match &self.into {
            Some(pane) if pane.raster.height() == high && area * 2 < side * high => {
                let mut raster = pane.raster.clone();
                if let Some(out) = raster.bytes_mut_over(rects.iter().copied()) {
                    for [x, y, wide, high] in &rects {
                        for row in *y..y + high {
                            let from = (row * side + x) as usize * 4;
                            let all = from..from + *wide as usize * 4;
                            out[all.clone()].copy_from_slice(&bytes[all]);
                        }
                    }
                }
                let patches = (rects.into_iter())
                    .filter_map(|rect| RasterPatch::between(&pane.raster, &raster, rect))
                    .filter(|patch| !patch.is_same())
                    .collect();
                What::Some(raster, patches)
            }
            _ => match RasterTile2D::from_bytes(side, high, PixelFormat::Rgba8, bytes) {
                Ok(raster) => What::All(raster),
                // It has as many bytes as it takes.
                Err(_) => What::Same,
            },
        }
    }
}

/// The pixels of `blocks`.
fn pixels_of(blocks: u64) -> impl Iterator<Item = usize> {
    (0..64)
        .filter(move |block| blocks >> block & 1 == 1)
        .flat_map(|block| {
            let first = (block / BLOCKS * WIDE + block % BLOCKS) * BLOCK;
            (0..BLOCK).flat_map(move |row| (first + row * WIDE)..(first + row * WIDE + BLOCK))
        })
}

/// The boxes around `blocks` that lie beside each other, and what of the
/// rows below the pixels belongs to them, when there are `holes`.
fn rects(blocks: u64, holes: bool) -> Vec<[u32; 4]> {
    let mut out = Vec::new();
    for row in 0..BLOCKS {
        let mut left = (blocks >> (row * BLOCKS)) as u8;
        if left != 0 && holes {
            // A row there has those of four rows of pixels.
            out.push([
                0,
                (WIDE + row * BLOCK / 4) as u32,
                WIDE as u32,
                BLOCK as u32 / 4,
            ]);
        }
        while left != 0 {
            let first = left.trailing_zeros();
            let count = (left >> first).trailing_ones();
            left &= !(((1_u16 << count) - 1) << first) as u8;
            let [x, wide] = [first, count].map(|v| v * BLOCK as u32);
            out.push([x, (row * BLOCK) as u32, wide, BLOCK as u32]);
        }
    }
    out
}

/// Lays a line onto the pixels of a pane. The blocks it is the first to
/// need are read from what `was`.
fn lay_on(
    laid: &Laid<'_>,
    was: Option<&[u8]>,
    blocks: &mut u64,
    (add, keep): (&mut [Px], &mut [f32]),
    ground: &[Px],
) {
    for (row, runs) in laid.runs().iter().enumerate().take(WIDE + 1).skip(1) {
        let y = row - 1;
        let mut left = *runs;
        while left != 0 {
            let run = left.trailing_zeros() as usize;
            left &= left - 1;
            // A tile has a rim of a pixel, a pane has none.
            let first = (run * RUN).max(1);
            let end = (run * RUN + RUN).min(WIDE + 1);
            for x in (first..end).map(|column| column - 1) {
                let from = row * ROW + x + 1;
                let Some((share, ink)) = laid.at(from) else {
                    continue;
                };
                let block = y / BLOCK * BLOCKS + x / BLOCK;
                if *blocks >> block & 1 == 0 {
                    *blocks |= 1 << block;
                    for at in pixels_of(1 << block) {
                        let one = was.map_or(pane::Stain::NONE, |was| stain(was, at));
                        (add[at], keep[at]) = (one.add, one.keep);
                    }
                }
                let at = y * WIDE + x;
                let left = 1.0 - share * ink[3];
                let now = match laid.blended(ground.get(from).copied(), from, share) {
                    // What it became there, without what shows through of
                    // what is under it.
                    Some((under, now)) => {
                        let now: Px =
                            std::array::from_fn(|v| now[v] - (under[v] - add[at][v]) * left);
                        let alpha = now[3].clamp(0.0, 1.0);
                        let [r, g, b] = [now[0], now[1], now[2]].map(|v| v.clamp(0.0, alpha));
                        [r, g, b, alpha]
                    }
                    None => {
                        let mut px = add[at];
                        pane::Stain::ink(share, ink, laid.erases()).lay(&mut px);
                        px
                    }
                };
                add[at] = now;
                keep[at] *= left;
            }
        }
    }
}

impl Made {
    /// Nothing is different.
    #[must_use]
    pub fn is_same(&self) -> bool {
        matches!(self.what, What::Same)
    }

    /// The entity that puts the pixels onto `layer`.
    fn spawn(&self, layer: EntityId, raster: RasterTile2D) -> SpawnEntity {
        let entity = Entity::new(String::new(), raster)
            .with_class(pane::CLASS)
            .with_property(PLACE, Value::Bytes(self.cell.to_bytes()))
            .with_property(pane::ORDER, Value::Int(self.order));
        let id = entity.id();
        SpawnEntity::new(entity).with_relation(Relation::new(layer, CELLS, id))
    }
}

/// Puts `made` into the document, as what is on `layer` now. Hands back
/// what undoes it, called `label`, and the entities that are different.
///
/// # Errors
/// When the pixels are no longer those they were made from. Then nothing
/// is different.
pub fn put(
    arena: &mut Arena,
    layer: EntityId,
    label: &str,
    made: Vec<Made>,
) -> Result<(Edit, Vec<EntityId>), TxnError> {
    for (id, was) in made.iter().filter_map(|made| made.into.as_ref()) {
        let now = pixels(arena.get_by_id(*id)?);
        if !now.is_some_and(|now| now.shares_pixels_with(was)) {
            return Err(TxnError::new("the pixels were changed meanwhile"));
        }
    }
    let mut edit = Edit::new(label);
    let mut cells = Vec::new();
    for mut made in made {
        let what = std::mem::replace(&mut made.what, What::Same);
        let known = made.into.as_ref().map(|(id, _)| *id);
        let mut step: Box<dyn ReversibleTransaction<Arena>> = match (what, known) {
            (What::Same, _) | (What::Gone, None) => continue,
            (What::Gone, Some(id)) => Box::new(DespawnEntity::new(id)),
            (What::All(raster), Some(id)) => Box::new(ReplaceComponent::new(id, raster, label)),
            (What::All(raster) | What::Some(raster, _), None) => {
                let spawn = made.spawn(layer, raster);
                cells.push(spawn.id());
                Box::new(spawn)
            }
            (What::Some(raster, patches), Some(id)) => {
                // They are put there whole; what undoes it is small.
                let mut swap = ReplaceComponent::new(id, raster, label);
                if let Err(error) = swap.apply(arena) {
                    let _ = edit.revert(arena);
                    return Err(error);
                }
                cells.push(id);
                edit.push(Box::new(RasterEdit::new(id, label, patches)));
                continue;
            }
        };
        if let Err(error) = step.apply(arena) {
            let _ = edit.revert(arena);
            return Err(error);
        }
        cells.extend(known);
        edit.push(step);
    }
    Ok((edit, cells))
}

fn pixels(entity: &Entity) -> Option<&RasterTile2D> {
    entity
        .component(sue_core::ComponentKind::RasterTile2D)
        .and_then(sue_core::ComponentData::as_raster)
}

/// There would be more pixels than there is room for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TooLarge {
    /// How many bytes they would take.
    pub bytes: u64,
}

/// Adds to `edit` that all lines of `layer` in `picture` become pixels, as
/// fine as any of them was drawn, and that it keeps pixels from then on.
/// Where those would take more than `room` bytes they are twice as large.
/// `None` when `stop` says that nobody waits for it any more.
///
/// # Errors
/// When there is no room for those either.
pub fn rasterize(
    arena: &Arena,
    picture: EntityId,
    layer: EntityId,
    edit: Edit,
    room: u64,
    stop: &(dyn Fn() -> bool + Sync),
) -> Result<Option<Edit>, TooLarge> {
    let mut world = World::default();
    world.follow_until(arena, picture, &|| stop());
    // A line is drawn with the view up to one level further in than its
    // cell.
    let mut finer = 1;
    let jobs = loop {
        if stop() {
            return Ok(None);
        }
        let jobs = world.melt(layer, None, finer);
        let bytes = jobs.len() as u64 * PAST as u64;
        if bytes <= room {
            break jobs;
        }
        if finer == 0 {
            return Err(TooLarge { bytes });
        }
        finer -= 1;
    };
    let made = crate::composite::each_index(jobs.len(), |at| jobs[at].run(stop));
    let made: Option<Vec<Made>> = made.into_iter().collect();
    Ok(made.map(|made| rasterized(arena, edit, layer, made)))
}

/// Adds to `edit` that `layer` keeps the pixels `made` in the place of all
/// its lines.
fn rasterized(arena: &Arena, mut edit: Edit, layer: EntityId, made: Vec<Made>) -> Edit {
    for cell in super::store::cells(arena, layer) {
        edit = edit.then(DespawnEntity::new(cell));
    }
    for mut made in made {
        if let What::All(raster) = std::mem::replace(&mut made.what, What::Same) {
            edit = edit.then(made.spawn(layer, raster));
        }
    }
    edit.then(SetProperty::new(layer, RASTER, true))
}

#[cfg(test)]
mod tests;
