//! What is painted of an endless canvas, and how it gets on the screen.
//!
//! Tiles are painted on worker threads, the ones in sight first and from
//! the middle out. Until one is there, what is there of the levels around
//! it shows in its place. Nothing here waits: what does not fit in a
//! frame comes with the next one.

use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock, RwLock};
use std::time::Duration;

use egui::epaint::Vertex;
use egui::{Color32, Mesh, Pos2, Rect, Shape, Vec2, pos2};
use sue_core::clock::Instant;
use sue_core::{EntityId, JobHandle, JobPool};
use sue_picture::endless::live::{self, Live};
use sue_picture::endless::tile::{self, Marks, RIM, SIDE, Shown, Tile};
use sue_picture::endless::{CELL, Cell, Change, World};
use sue_platform::TextureUpload;

use super::place::{Place, SIZE};

/// What a frame may take to send new tiles to the graphics card.
const SENDING: Duration = Duration::from_millis(2);

/// What a frame may take to work out how the lines being drawn look.
const WETTING: Duration = Duration::from_millis(3);

/// How soon to look for finished tiles while some are being painted.
const LOOK_AGAIN: Duration = Duration::from_millis(8);

/// The memory the tiles of one canvas may take that are not in sight.
const MEMORY: usize = 192 << 20;

/// With more lines than this new at once every tile counts as old.
const MANY: usize = 256;

/// How many levels further out are looked for something to show in the
/// place of a tile that is not there yet.
const OUT: u32 = 12;

/// The threads tiles are painted on: all cores but the one the interface
/// has. None in the browser.
pub(super) fn pool() -> &'static JobPool {
    static POOL: OnceLock<JobPool> = OnceLock::new();
    POOL.get_or_init(|| JobPool::new(sue_core::cores().saturating_sub(1).clamp(1, 6)))
}

/// Lets go of what takes long to let go of, elsewhere.
pub(super) fn let_go(gone: impl Send + 'static) {
    if pool().threads() > 0 {
        // Nobody asks how it went.
        let _ = pool().spawn("Endless canvas", move |_| {
            drop(gone);
            Ok(())
        });
    }
}

/// Counts tiles, to name each on the graphics card.
fn next() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// What names image `id` among all textures.
fn key(id: u64) -> u64 {
    id.wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ 0x656e_646c_6573_7321
}

/// The lines of a canvas, shared with the threads that paint them.
#[derive(Debug, Default)]
pub(super) struct Shared {
    pub world: RwLock<World>,
    /// The interface has something to change in it: nobody else goes in.
    pub wanted: AtomicBool,
}

impl Shared {
    /// Looks at the world for a moment, letting the interface go first.
    pub fn look<T>(&self, look: impl FnOnce(&World) -> T) -> T {
        // Not for long: the canvas may have gone out of sight meanwhile.
        for _ in 0..100 {
            if !self.wanted.load(Ordering::Relaxed) {
                break;
            }
            std::thread::sleep(Duration::from_micros(200));
        }
        look(&self.world.read().unwrap_or_else(|held| held.into_inner()))
    }
}

/// Pixels as they are on the screen, and what changed about them.
#[derive(Debug)]
struct Image {
    /// Its name on the graphics card.
    id: u64,
    /// Straight RGBA, [`SIDE`] by [`SIDE`].
    pixels: Vec<u8>,
    version: u64,
    /// The version the graphics card has, 0 for none.
    sent: u64,
    /// What changed with each version since `whole`.
    changed: Vec<(u64, [u32; 4])>,
    whole: u64,
}

impl Image {
    fn new(pixels: Vec<u8>) -> Self {
        Self {
            id: next(),
            pixels,
            version: 1,
            sent: 0,
            changed: Vec::new(),
            whole: 1,
        }
    }

    /// Other pixels altogether.
    fn replace(&mut self, pixels: Vec<u8>) {
        self.pixels = pixels;
        self.version += 1;
        self.whole = self.version;
        self.changed.clear();
    }

    /// The pixels at `marks` were just put in.
    fn patched(&mut self, marks: &Marks) {
        let Some(rect) = marks.around() else {
            return;
        };
        self.version += 1;
        let rect = [rect.x0, rect.y0, rect.x1, rect.y1].map(|v| v as u32);
        self.changed.push((self.version, rect));
        if self.changed.len() > 64 {
            // What was sent needs no more telling.
            let sent = self.sent;
            self.changed.retain(|(version, _)| *version > sent);
            self.whole = self.whole.max(sent);
            if self.changed.len() > 64 {
                self.changed.clear();
                self.whole = self.version;
            }
        }
    }

    /// Its texture as it is now, or with `now` off, as it was sent last.
    fn texture(&mut self, now: bool, textures: &mut dyn TextureUpload) -> Option<egui::TextureId> {
        if !now && self.sent == 0 {
            return None;
        }
        if now {
            self.sent = self.version;
        }
        let (whole, changed) = (self.whole, &self.changed);
        textures.texture_wrapped(
            key(self.id),
            self.sent,
            [SIDE as u32; 2],
            &self.pixels,
            false,
            &|since| {
                (since >= whole).then(|| {
                    changed
                        .iter()
                        .filter(|(version, _)| *version > since)
                        .map(|(_, rect)| *rect)
                        .collect()
                })
            },
        )
    }

    /// Whether sending it now is only a small matter.
    fn small(&self) -> bool {
        self.sent >= self.whole && self.sent > 0
    }
}

/// A tile that was painted.
#[derive(Debug)]
struct Made {
    /// The state of the lines it shows ([`World::stamp`]).
    seen: u64,
    /// Something about it is different by now.
    stale: bool,
    /// Its layers, while they are kept apart.
    tile: Option<Tile>,
    /// The one color it is, or its pixels.
    flat: Option<[u8; 4]>,
    image: Option<Image>,
    /// When it was last in sight.
    used: u64,
}

impl Made {
    fn bytes(&self) -> usize {
        let image = self.image.as_ref().map_or(0, |image| image.pixels.len());
        image + self.tile.as_ref().map_or(0, Tile::bytes)
    }
}

/// What a worker hands back.
#[derive(Debug)]
struct Painted {
    seen: u64,
    tile: Tile,
    flat: Option<[u8; 4]>,
    pixels: Vec<u8>,
}

/// A tile being painted.
#[derive(Debug)]
struct Making {
    cell: Cell,
    layer: Option<EntityId>,
    /// The state of the lines it has to show at least.
    least: u64,
    job: JobHandle<Painted>,
}

/// A line that is being drawn, or was and is not in every tile yet.
#[derive(Debug)]
struct Wet {
    live: Live,
    state: State,
}

/// How far a line has come.
#[derive(Debug)]
enum State {
    /// The pen is down.
    Drawn,
    /// It is in the document: its cell and its number there.
    Kept(Cell, i64),
    /// And among the lines the tiles are painted from, since that state
    /// of theirs.
    Known(Cell, i64, u64),
}

impl Wet {
    /// Whether a tile that shows the state `seen` lacks it.
    fn missing(&self, seen: u64) -> bool {
        match self.state {
            State::Known(_, _, since) => since > seen,
            _ => true,
        }
    }
}

/// The tiles of one open endless canvas.
#[derive(Debug, Default)]
pub(super) struct Tiles {
    made: HashMap<Cell, Made>,
    making: Vec<Making>,
    /// Lines over what is not painted yet, on their own.
    over: HashMap<Cell, Image>,
    wet: Vec<Wet>,
    /// Where they changed and there was no time yet to show it.
    left: HashMap<Cell, Marks>,
    /// Counts the frames drawn.
    frame: u64,
    /// The level of the tiles in sight.
    level: i64,
    /// The tiles in sight in the last frame.
    pub sight: Vec<Cell>,
}

impl Drop for Tiles {
    fn drop(&mut self) {
        self.stop();
    }
}

/// How a place is looked at.
#[derive(Clone, Copy, Debug)]
pub(super) struct Look<'a> {
    place: &'a Place,
    viewport: Rect,
    pixels_per_point: f32,
    /// By how much of a pixel all is moved, so that the pixels of a tile
    /// seen at its own size are the pixels of the screen.
    nudge: Vec2,
}

impl<'a> Look<'a> {
    pub fn new(place: &'a Place, viewport: Rect, pixels_per_point: f32) -> Self {
        let view = &place.view;
        let scale = f64::from(view.zoom * pixels_per_point);
        let whole = (scale.log2() - scale.log2().round()).abs() < 1e-4;
        let nudge = if whole && view.rotation == 0.0 {
            let at = view.to_screen(viewport, SIZE, Pos2::ZERO).to_vec2() * pixels_per_point;
            (at.round() - at) / pixels_per_point
        } else {
            Vec2::ZERO
        };
        Self {
            place,
            viewport,
            pixels_per_point,
            nudge,
        }
    }

    /// The level whose tiles have at least a pixel for each one of the
    /// screen.
    pub fn level(&self) -> i64 {
        let closer = f64::from(self.place.view.zoom * self.pixels_per_point).log2();
        // A hair more than a whole level is that level.
        self.place.cell.level + (closer - 1e-3).ceil() as i64
    }

    /// The tiles of `level` that are in sight, `more` tiles around them
    /// too, the ones nearest the middle first.
    fn cells(&self, level: i64, more: i64) -> Vec<Cell> {
        let first = self.place.cell.at_level(level);
        let Some(map) = self.place.cell.map(&first) else {
            return Vec::new();
        };
        let view = &self.place.view;
        let corners = [
            self.viewport.left_top(),
            self.viewport.right_top(),
            self.viewport.right_bottom(),
            self.viewport.left_bottom(),
        ]
        .map(|corner| {
            let at = view.to_picture(self.viewport, SIZE, corner);
            map.at([at.x, at.y].map(f64::from)).map(|v| v / CELL)
        });
        let span = |axis: usize| {
            let least = corners.iter().map(|at| at[axis]).fold(f64::MAX, f64::min);
            let most = corners.iter().map(|at| at[axis]).fold(f64::MIN, f64::max);
            (least.floor() as i64 - more, most.ceil() as i64 + more)
        };
        let (left, right) = span(0);
        let (top, bottom) = span(1);
        if (right - left).saturating_mul(bottom - top) > 4096 {
            return Vec::new();
        }
        let mut out = Vec::new();
        for y in top..bottom {
            for x in left..right {
                let cell = first.beside([x, y]);
                let around = Rect::from_points(&self.corners(&cell));
                // A turned view shows less than the box around it.
                if more > 0 || around.intersects(self.viewport) {
                    let far = around.center().distance_sq(self.viewport.center());
                    out.push((far, cell));
                }
            }
        }
        out.sort_by(|a, b| a.0.total_cmp(&b.0));
        out.into_iter().map(|(_, cell)| cell).collect()
    }

    /// Where the corners of `cell` are on the screen. Tiles that meet get
    /// the same numbers, so no line shows between them.
    fn corners(&self, cell: &Cell) -> [Pos2; 4] {
        let Some(map) = cell.map(&self.place.cell) else {
            return [self.viewport.min; 4];
        };
        [[0.0, 0.0], [CELL, 0.0], [CELL, CELL], [0.0, CELL]].map(|at| {
            let [x, y] = map.at(at);
            self.place
                .view
                .to_screen(self.viewport, SIZE, pos2(x as f32, y as f32))
                + self.nudge
        })
    }
}

impl Tiles {
    /// Gives up what is being painted.
    pub fn stop(&mut self) {
        for making in self.making.drain(..) {
            making.job.cancel();
        }
    }

    /// Takes in what is different about the lines, `stamp` being their
    /// state now.
    pub fn follow(&mut self, change: &Change, stamp: u64) {
        // So many of them are not worth a look at each.
        let all = change.lines.len() > MANY;
        for (cell, made) in &mut self.made {
            made.stale = made.stale || all || change.shows_in(cell);
        }
        for making in &mut self.making {
            if all || change.shows_in(&making.cell) {
                making.least = stamp;
            }
        }
        let mut at = 0;
        while at < self.wet.len() {
            let wet = &mut self.wet[at];
            let is = |cell: &Cell, order: i64| {
                change
                    .lines
                    .iter()
                    .any(|(home, line)| line.order == order && **home == *cell)
            };
            match &wet.state {
                State::Kept(cell, order) if is(cell, *order) => {
                    wet.state = State::Known(cell.clone(), *order, stamp);
                }
                // Told of again, it was taken back.
                State::Known(cell, order, _) if is(cell, *order) => {
                    let gone = self.wet.remove(at);
                    self.without(&gone.live);
                    continue;
                }
                _ => {}
            }
            at += 1;
        }
    }

    /// All there is in the document is known now. A line that went there
    /// and was never told of is gone again: it was undone in between.
    pub fn forget(&mut self) {
        while let Some(at) = self
            .wet
            .iter()
            .position(|wet| matches!(wet.state, State::Kept(..)))
        {
            let gone = self.wet.remove(at);
            self.without(&gone.live);
        }
    }

    /// Whether tiles are being painted.
    pub fn is_busy(&self) -> bool {
        !self.making.is_empty()
    }

    /// The level of the tiles in sight.
    pub fn level(&self) -> i64 {
        self.level
    }

    /// The line that is being drawn, as it shows.
    pub fn drawing(&mut self) -> Option<&mut Live> {
        self.wet
            .iter_mut()
            .find(|wet| matches!(wet.state, State::Drawn))
            .map(|wet| &mut wet.live)
    }

    /// Begins to show a line.
    pub fn begin(&mut self, live: Live) {
        self.wet.push(Wet {
            live,
            state: State::Drawn,
        });
    }

    /// Shows nothing more of the line being drawn, if one is.
    pub fn give_up(&mut self) {
        while let Some(at) = self
            .wet
            .iter()
            .position(|wet| matches!(wet.state, State::Drawn))
        {
            let gone = self.wet.remove(at);
            self.without(&gone.live);
        }
    }

    /// The line being drawn is in the document now, in `cell` with the
    /// number `order`.
    pub fn keep(&mut self, cell: &Cell, order: i64) {
        for wet in &mut self.wet {
            if matches!(wet.state, State::Drawn) {
                wet.state = State::Kept(cell.clone(), order);
                wet.live.settle();
            }
        }
    }

    /// Shows the tiles `live` was on without it.
    fn without(&mut self, live: &Live) {
        let cells: Vec<(Cell, Marks)> = live
            .cells()
            .filter_map(|cell| Some((cell.clone(), live.on(cell)?)))
            .collect();
        for (cell, marks) in cells {
            self.wet_over(&cell, &marks);
        }
    }

    /// Takes the tiles that are done; `true` when there were any.
    fn take(&mut self) -> bool {
        let mut done = Vec::new();
        self.making.retain_mut(|making| {
            let Some(result) = making.job.try_take() else {
                return true;
            };
            if let Ok(painted) = result {
                done.push((making.cell.clone(), making.least, painted));
            }
            false
        });
        let any = !done.is_empty();
        for (cell, least, painted) in done {
            self.put(cell, least, painted);
        }
        any
    }

    fn put(&mut self, cell: Cell, least: u64, painted: Painted) {
        let mut image = self.made.remove(&cell).and_then(|made| made.image);
        if painted.flat.is_some() {
            image = None;
        } else {
            match &mut image {
                Some(image) => image.replace(painted.pixels),
                None => image = Some(Image::new(painted.pixels)),
            }
        }
        let made = Made {
            seen: painted.seen,
            stale: painted.seen < least,
            tile: Some(painted.tile),
            flat: painted.flat,
            image,
            used: self.frame,
        };
        self.made.insert(cell.clone(), made);
        // What was drawn since then goes over it.
        let there = self
            .wet
            .iter()
            .filter(|wet| wet.missing(painted.seen))
            .filter_map(|wet| wet.live.on(&cell))
            .reduce(|mut a, b| {
                a.add(&b);
                a
            });
        self.over.remove(&cell);
        if let Some(marks) = there {
            self.wet_over(&cell, &marks);
        }
    }

    /// Shows the lines being drawn on `cell` at `marks`.
    fn wet_over(&mut self, cell: &Cell, marks: &Marks) {
        if let Some(made) = self.made.get_mut(cell) {
            let lives: Vec<&Live> = self
                .wet
                .iter()
                .filter(|wet| wet.missing(made.seen))
                .map(|wet| &wet.live)
                .collect();
            if let Some(tile) = &made.tile
                && lives.iter().all(|live| tile.has(live.layer))
            {
                let flat = made.flat.take();
                let image = made.image.get_or_insert_with(|| {
                    let color = flat.unwrap_or_default();
                    Image::new(color.repeat(SIDE * SIDE))
                });
                live::show(Some(tile), &lives, cell, marks, &mut image.pixels);
                image.patched(marks);
                return;
            }
        }
        let seen = self.made.get(cell).map_or(0, |made| made.seen);
        let lives: Vec<&Live> = self
            .wet
            .iter()
            .filter(|wet| wet.missing(seen))
            .map(|wet| &wet.live)
            .collect();
        let image = self
            .over
            .entry(cell.clone())
            .or_insert_with(|| Image::new(vec![0; SIDE * SIDE * 4]));
        live::show(None, &lives, cell, marks, &mut image.pixels);
        image.patched(marks);
    }

    /// Brings what was drawn since the last frame onto the tiles; `true`
    /// when there was no time for all of it.
    pub fn wet(&mut self) -> bool {
        let mut changed = std::mem::take(&mut self.left);
        for wet in &mut self.wet {
            for (cell, marks) in wet.live.changed() {
                match changed.entry(cell) {
                    Entry::Occupied(mut was) => was.get_mut().add(&marks),
                    Entry::Vacant(new) => {
                        new.insert(marks);
                    }
                }
            }
        }
        // The first touch of a brush as large as the screen is on all of
        // the tiles at once.
        let started = Instant::now();
        let mut changed: Vec<(Cell, Marks)> = changed.into_iter().collect();
        changed.sort_by_key(|(cell, _)| self.sight.iter().position(|at| at == cell));
        for (cell, marks) in changed {
            if started.elapsed() < WETTING {
                self.wet_over(&cell, &marks);
            } else {
                self.left.insert(cell, marks);
            }
        }
        !self.left.is_empty()
    }

    /// Lets the lines go that are in every tile in sight by now.
    fn dry(&mut self) {
        let sight: HashSet<&Cell> = self.sight.iter().collect();
        let made = &self.made;
        if !self.left.is_empty() {
            return;
        }
        self.wet.retain(|wet| {
            let State::Known(_, _, since) = wet.state else {
                return true;
            };
            wet.live.cells().any(|cell| {
                sight.contains(cell)
                    && made
                        .get(cell)
                        .is_none_or(|made| made.stale || made.seen < since)
            })
        });
        if self.wet.is_empty() {
            self.over.clear();
        }
    }

    /// Works on what `look` shows with `layer` being drawn on: takes what
    /// is painted and asks for what is missing. `Some` with how soon to
    /// come back when there is more to do.
    pub fn work(
        &mut self,
        look: &Look<'_>,
        level: i64,
        layer: Option<EntityId>,
        shared: &Arc<Shared>,
        stamp: u64,
    ) -> Option<Duration> {
        self.frame += 1;
        self.level = level;
        self.sight = look.cells(level, 0);
        let came = self.take();
        for cell in &self.sight {
            if let Some(made) = self.made.get_mut(cell) {
                made.used = self.frame;
            }
        }
        self.dry();
        // First what is not there, then what is old, then what cannot be
        // drawn on yet; and last a level further out all around, which is
        // what shows first when one moves on.
        let around = look.cells(level - 1, 1);
        let drawing = self.drawing().is_some();
        let there = |cell: &Cell| self.made.get(cell);
        let first = self.sight.iter().filter(|cell| there(cell).is_none());
        let old = self
            .sight
            .iter()
            .filter(|cell| there(cell).is_some_and(|made| made.stale));
        let apart = self.sight.iter().filter(|cell| {
            there(cell).is_some_and(|made| {
                !made.stale
                    && layer.is_some_and(|layer| {
                        !made.tile.as_ref().is_some_and(|tile| tile.has(layer))
                    })
            })
        });
        let later = around
            .iter()
            .filter(|cell| !drawing && there(cell).is_none_or(|made| made.stale));
        let wanted: Vec<(Cell, bool)> = first
            .chain(old)
            .chain(apart)
            .map(|cell| (cell.clone(), true))
            .chain(later.map(|cell| (cell.clone(), false)))
            .collect();
        self.making.retain(|making| {
            let keep = making.layer == layer && wanted.iter().any(|(cell, _)| *cell == making.cell);
            if !keep {
                making.job.cancel();
            }
            keep
        });
        // In the browser a tile is painted right here: one a frame.
        let most = match pool().threads() {
            0 => 1,
            threads => threads * 2,
        };
        for (cell, _) in &wanted {
            if self.making.len() >= most {
                break;
            }
            if self.making.iter().any(|making| making.cell == *cell) {
                continue;
            }
            let shared = Arc::clone(shared);
            let at = cell.clone();
            self.making.push(Making {
                cell: cell.clone(),
                layer,
                least: stamp,
                job: pool().spawn("Endless canvas", move |job| {
                    let stop = || job.is_cancelled();
                    if stop() {
                        return Err(String::new());
                    }
                    let (shown, seen) = shared.look(|world| (Shown::of(world, &at), world.stamp()));
                    let tile = shown.paint(layer, &stop).ok_or_else(String::new)?;
                    let flat = tile.flat();
                    let pixels = match flat {
                        Some(_) => Vec::new(),
                        None => tile.pixels(tile::WHOLE),
                    };
                    Ok(Painted {
                        seen,
                        tile,
                        flat,
                        pixels,
                    })
                }),
            });
        }
        if came {
            self.trim(&around);
        }
        if came {
            Some(Duration::ZERO)
        } else {
            (!self.making.is_empty()).then_some(LOOK_AGAIN)
        }
    }

    /// Lets the tiles go that were in sight the longest ago when there
    /// are too many, and takes the layers of those out of sight together.
    fn trim(&mut self, around: &[Cell]) {
        let old = |made: &&mut Made| made.used + 120 < self.frame;
        let apart: Vec<Tile> = self
            .made
            .values_mut()
            .filter(old)
            .filter_map(|made| made.tile.take())
            .collect();
        if !apart.is_empty() {
            let_go(apart);
        }
        let keep: HashSet<&Cell> = self.sight.iter().chain(around).collect();
        let mut rest: Vec<(u64, usize, Cell)> = self
            .made
            .iter()
            .filter(|(cell, _)| !keep.contains(cell))
            .map(|(cell, made)| (made.used, made.bytes(), cell.clone()))
            .collect();
        let mut bytes: usize = rest.iter().map(|(_, bytes, _)| bytes).sum();
        if bytes <= MEMORY && rest.len() < 4096 {
            return;
        }
        rest.sort_by_key(|(used, ..)| *used);
        let mut gone = Vec::new();
        for (_, size, cell) in rest {
            if bytes <= MEMORY / 2 {
                break;
            }
            gone.extend(self.made.remove(&cell));
            bytes = bytes.saturating_sub(size.max(1));
        }
        let_go(gone);
    }

    /// What `look` shows, drawn; `true` when some of it is still to be
    /// sent to the graphics card.
    pub fn draw_tiles(
        &mut self,
        look: &Look<'_>,
        level: i64,
        cover: f32,
        textures: &mut dyn TextureUpload,
    ) -> (Vec<Shape>, bool) {
        let mut shapes = Vec::new();
        let mut plain = Mesh::default();
        let started = Instant::now();
        let mut more = false;
        let tint = Color32::WHITE.gamma_multiply(cover);
        let sight = std::mem::take(&mut self.sight);
        for cell in &sight {
            let corners = look.corners(cell);
            let mut late = started.elapsed() > SENDING;
            if !self.show(
                cell,
                corners,
                [0.0, 0.0, CELL, CELL],
                tint,
                &mut late,
                (&mut shapes, &mut plain),
                textures,
            ) {
                more |= late;
                self.instead(
                    look,
                    cell,
                    corners,
                    level,
                    tint,
                    (&mut shapes, &mut plain),
                    textures,
                );
            } else {
                more |= late;
            }
            if let Some(over) = self.over.get_mut(cell)
                && let Some(texture) = over.texture(true, textures)
            {
                shapes.push(quad(texture, corners, [0.0, 0.0, CELL, CELL], tint));
            }
        }
        self.sight = sight;
        if !plain.is_empty() {
            shapes.insert(0, Shape::mesh(plain));
        }
        (shapes, more)
    }

    /// Draws the part `part` of tile `cell` at `corners`. `late` says
    /// whether the frame has no time to send a whole tile, and hears
    /// whether that was wanted. `false` when there is nothing to draw.
    #[allow(clippy::too_many_arguments, reason = "a tile and where it goes")]
    fn show(
        &mut self,
        cell: &Cell,
        corners: [Pos2; 4],
        part: [f64; 4],
        tint: Color32,
        late: &mut bool,
        (shapes, plain): (&mut Vec<Shape>, &mut Mesh),
        textures: &mut dyn TextureUpload,
    ) -> bool {
        let Some(made) = self.made.get_mut(cell) else {
            *late = false;
            return false;
        };
        if let Some([r, g, b, a]) = made.flat {
            *late = false;
            if a > 0 {
                let color = Color32::from_rgba_unmultiplied(r, g, b, a);
                fill(plain, corners, mix(color, tint));
            }
            return true;
        }
        let Some(image) = made.image.as_mut() else {
            *late = false;
            return false;
        };
        let old = image.sent != image.version;
        let now = !old || image.small() || !*late;
        *late = !now;
        let Some(texture) = image.texture(now, textures) else {
            return false;
        };
        shapes.push(quad(texture, corners, part, tint));
        true
    }

    /// Draws what is there of other levels in the place of `cell`.
    #[allow(clippy::too_many_arguments, reason = "a tile and where it goes")]
    fn instead(
        &mut self,
        look: &Look<'_>,
        cell: &Cell,
        corners: [Pos2; 4],
        level: i64,
        tint: Color32,
        (shapes, plain): (&mut Vec<Shape>, &mut Mesh),
        textures: &mut dyn TextureUpload,
    ) {
        // The nearest one further out, the part of it this one covers.
        let mut above = cell.clone();
        let mut part = [0.0, 0.0, CELL, CELL];
        for _ in 0..OUT {
            let quarter = above.quarter().map(|v| v as f64 * CELL);
            part = [
                (part[0] + quarter[0]) * 0.5,
                (part[1] + quarter[1]) * 0.5,
                (part[2] + quarter[0]) * 0.5,
                (part[3] + quarter[1]) * 0.5,
            ];
            above = above.above(1);
            if self.show(
                &above,
                corners,
                part,
                tint,
                &mut true,
                (shapes, plain),
                textures,
            ) {
                break;
            }
        }
        // And what is there further in, over it.
        let mut left = vec![(cell.clone(), level)];
        while let Some((cell, at)) = left.pop() {
            for by in [[0, 0], [1, 0], [0, 1], [1, 1]] {
                let inner = cell.below(1).beside(by);
                let corners = look.corners(&inner);
                let shown = self.show(
                    &inner,
                    corners,
                    [0.0, 0.0, CELL, CELL],
                    tint,
                    &mut true,
                    (shapes, plain),
                    textures,
                );
                if !shown && at < level + 1 {
                    left.push((inner, at + 1));
                }
            }
        }
    }

    /// The color (straight RGBA) at `at` of `cell`, as it shows.
    pub fn color(&self, cell: &Cell, at: [f64; 2]) -> Option<[u8; 4]> {
        let made = self.made.get(cell)?;
        if let Some(flat) = made.flat {
            return Some(flat);
        }
        let [x, y] = at.map(|v| (v.clamp(0.0, CELL - 1e-6) + RIM) as usize);
        let at = (y * SIDE + x) * 4;
        made.image.as_ref()?.pixels.get(at..at + 4)?.try_into().ok()
    }
}

/// `color` as `tint` lets it show.
fn mix(color: Color32, tint: Color32) -> Color32 {
    color.gamma_multiply(f32::from(tint.a()) / 255.0)
}

fn fill(mesh: &mut Mesh, corners: [Pos2; 4], color: Color32) {
    let first = mesh.vertices.len() as u32;
    for corner in corners {
        mesh.colored_vertex(corner, color);
    }
    mesh.add_triangle(first, first + 1, first + 2);
    mesh.add_triangle(first, first + 2, first + 3);
}

/// The part `[left, top, right, bottom]` (in units of the cell) of the
/// tile in `texture`, at `corners`.
fn quad(texture: egui::TextureId, corners: [Pos2; 4], part: [f64; 4], tint: Color32) -> Shape {
    let [left, top, right, bottom] = part.map(|v| ((v + RIM) / SIDE as f64) as f32);
    let mut mesh = Mesh::with_texture(texture);
    let uv = [[left, top], [right, top], [right, bottom], [left, bottom]];
    for (pos, [u, v]) in corners.into_iter().zip(uv) {
        mesh.vertices.push(Vertex {
            pos,
            uv: pos2(u, v),
            color: tint,
        });
    }
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    Shape::mesh(mesh)
}
