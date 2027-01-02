//! What is painted of an endless canvas, and how it gets on the screen.
//!
//! Tiles are painted on worker threads, the ones in sight first and from
//! the middle out. Until one is there, what is there of the levels around
//! it shows in its place. Nothing here waits: what does not fit in a
//! frame comes with the next one.
//!
//! A line goes over the tiles that are there while it is drawn. When the
//! view comes to another level with some of it not in the tiles yet, the
//! ones of the level before go on showing it, and only what is new of it
//! is drawn, until those of the new level are painted with all of it. So
//! a zoom costs the same however much of a line there is by then.
//!
//! In the browser there are no workers. There the tiles are painted right
//! here, for a few milliseconds of each frame, and go on in the next one
//! where they stopped ([`Bits`]).

use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock, RwLock};
use std::time::Duration;

use egui::epaint::Vertex;
use egui::{Color32, Mesh, Pos2, Rect, Shape, Vec2, pos2};
use sue_core::clock::Instant;
use sue_core::{EntityId, JobHandle, JobPool};
use sue_picture::endless::brush::Spot;
use sue_picture::endless::live::{self, Live};
use sue_picture::endless::pace::{self, Bits};
use sue_picture::endless::tile::{self, Hurry, Marks, RIM, SIDE, Shown, Tile};
use sue_picture::endless::under::Under;
use sue_picture::endless::{CELL, Cell, Change, Knot, World};
use sue_platform::TextureUpload;

use super::brushing::Brushing;
use super::image::{Image, Slots};
use super::place::{Place, SIZE};

/// What a frame may take to send new tiles to the graphics card.
const SENDING: Duration = Duration::from_millis(2);

/// What a frame may take to work out how the lines being drawn look.
const WETTING: Duration = Duration::from_millis(3);

/// How long a tile may take to paint where nothing else would show until
/// then.
const QUICK: Duration = Duration::from_millis(30);

/// How soon to look for finished tiles while some are being painted.
const LOOK_AGAIN: Duration = Duration::from_millis(8);

/// How long a frame paints on tiles where there are no threads to do it:
/// while one moves over the canvas, and when one looks at it.
const MOVING: Duration = Duration::from_millis(6);
const STILL: Duration = Duration::from_millis(16);

/// How many frames after one moved one still does.
const MOVED: u64 = 12;

/// How many tiles are painted beside each other there. What is there of
/// one is not lost when another one goes first.
const BITS: usize = 6;

/// How long the tiles of a level one came to wait for each other, so that
/// all of them show at once.
const TOGETHER: Duration = Duration::from_millis(3000);

/// How many levels further out looks well enough in the place of what is
/// not painted yet. When there is nothing of them, one so far out is
/// painted first: that takes a few tiles.
const NEAR: i64 = 2;

/// How many levels further out a tile may be to show rather than one whose
/// lines are there without their brushes.
const BRUSHLESS: i64 = 5;

/// How long what gets sharper takes to.
const SHARPENS: Duration = Duration::from_millis(150);

/// The memory the tiles of one canvas may take that are not in sight.
const MEMORY: usize = 192 << 20;

/// With more lines than this new at once every tile counts as old.
const MANY: usize = 256;

/// How many levels further out are looked for something to show in the
/// place of a tile that is not there yet.
const OUT: u32 = 12;

/// How many tiles with lines on their own are held of levels one came by.
const PAST: usize = 48;

/// How many frames the tiles of a level go on showing after it while a
/// line is being painted on them.
const STAYS: u32 = 12;

/// On how many tiles out of sight the line being drawn goes on.
const BESIDE: usize = 64;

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

/// A tile that was painted.
#[derive(Debug)]
struct Made {
    /// The state of the lines it shows ([`World::stamp`]).
    seen: u64,
    /// Something about it is different by now.
    stale: bool,
    /// Some of its lines show without their brush for now.
    rough: bool,
    /// Its layers, while they are kept apart.
    tile: Option<Tile>,
    /// The one color it is, or its pixels.
    flat: Option<[u8; 4]>,
    image: Option<Image>,
    /// When it was last in sight.
    used: u64,
    /// When it last showed all there was in sight.
    whole: u64,
    /// The graphics card does not have its pixels yet: what showed until
    /// it was painted goes on doing so.
    waits: bool,
    /// It shows since then, over what did before: what it was itself, or
    /// else what was in its place.
    came: Option<Instant>,
    was: Option<Image>,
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
    rough: bool,
    /// The line [`Tile::stroke`] is about.
    stroke: Option<i64>,
}

/// How a tile is asked for.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Ask {
    /// As soon as can be, if some of it is rough.
    Quick,
    /// As it is to look.
    Now,
    /// When there is nothing else to do.
    Finer,
}

/// A tile being painted.
#[derive(Debug)]
struct Making {
    cell: Cell,
    layer: Option<EntityId>,
    /// The state of the lines it has to show at least.
    least: u64,
    /// There is a tile already: it is made finer.
    finer: bool,
    work: Work,
}

/// Who paints a tile.
#[derive(Debug)]
enum Work {
    /// One of the workers.
    Job(JobHandle<Painted>),
    /// The thread of the interface, a little each frame.
    Bits(Bits<Option<Painted>>),
}

/// How a tile is painted.
struct Order {
    shared: Arc<Shared>,
    cell: Cell,
    layer: Option<EntityId>,
    stroke: Option<i64>,
    until: Option<Instant>,
}

impl Order {
    /// Paints it, unless `stop` says that nobody waits for it.
    async fn paint(self, stop: &(dyn Fn() -> bool + Sync)) -> Option<Painted> {
        let (shown, seen) =
            (self.shared).look(|world| (Shown::of(world, &self.cell), world.stamp()));
        let mut hurry = Hurry {
            until: self.until,
            ..Hurry::default()
        };
        let tile = shown.in_bits(&mut hurry, self.layer, self.stroke, stop);
        let tile = tile.await?;
        let flat = tile.flat();
        let pixels = match flat {
            Some(_) => Vec::new(),
            None => tile.pixels(tile::WHOLE),
        };
        Some(Painted {
            seen,
            tile,
            flat,
            pixels,
            rough: hurry.rough,
            stroke: self.stroke,
        })
    }
}

/// A line that is being drawn, or was and is not in every tile yet.
#[derive(Debug)]
struct Wet {
    live: Live,
    state: State,
    /// Its place in the document has gone to pixels that look the same.
    melted: bool,
    /// What of it stays, as it was laid: for the tiles that come in sight.
    laid: Vec<Knot>,
    /// The tiles all of that is laid on, as far as it is on them.
    on: HashSet<Cell>,
    /// Who paints it when it is one of a whole brush. That is not done for
    /// the tiles of another level than it was drawn on.
    brushing: Option<Brushing>,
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

    /// Whether it is one of the parts of the line `stroke`.
    fn is_of(&self, stroke: i64) -> bool {
        match self.state {
            State::Drawn => true,
            State::Kept(_, order) | State::Known(_, order, _) => order > stroke,
        }
    }

    fn is_drawn(&self) -> bool {
        matches!(self.state, State::Drawn)
    }

    /// It is not known what it looks like on the tiles there are: only
    /// those that were painted with it have it.
    fn is_unknown(&self) -> bool {
        self.live.is_brushed() && self.brushing.is_none()
    }

    fn is_busy(&self) -> bool {
        self.brushing.as_ref().is_some_and(Brushing::is_busy)
    }

    /// Lays all there is of it on the tiles `new` too.
    fn catch_up(&mut self, new: &HashSet<Cell>) {
        if self.live.is_brushed() {
            self.live.paste_again(new);
        } else if !self.laid.is_empty() {
            self.live.catch_up(&self.laid, new);
        }
    }
}

/// Lines on a tile that was not painted, of a level one came by.
#[derive(Debug)]
struct Past {
    cell: Cell,
    image: Image,
    /// When it was last in sight.
    until: u64,
}

/// Something that shows in the place of a tile.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Stand {
    /// The tile of a cell.
    Tile,
    /// One of [`Tiles::past`].
    Past(usize),
    /// What is in [`Tiles::over`] for a cell.
    Over,
}

/// The tiles of one open endless canvas.
#[derive(Debug, Default)]
pub(super) struct Tiles {
    made: HashMap<Cell, Made>,
    making: Vec<Making>,
    /// What was painted since the last frame, and the state it was to show
    /// at least.
    done: Vec<(Cell, u64, Painted)>,
    /// The last frame in which one moved over the canvas, and where the
    /// tile in the middle was on the screen then.
    moved: u64,
    middle: Option<(Cell, [Pos2; 4])>,
    /// Lines over what is not painted yet, on their own.
    over: HashMap<Cell, Image>,
    /// The textures nothing has at the moment.
    slots: Slots,
    wet: Vec<Wet>,
    /// What went over tiles that were not painted, before the view came to
    /// another level.
    past: Vec<Past>,
    /// What was last seen of the end of a part that is done, over the
    /// tiles it was on, until the next part is painted that far.
    end: Vec<(Cell, Image)>,
    /// How long this frame waited for brushes.
    waited: Duration,
    /// The tiles that came in sight older than what is on the canvas:
    /// others show more until they are painted again.
    behind: HashSet<Cell>,
    /// There is a line that no tile was told of yet, so also one that is
    /// not old may lack it.
    untold: bool,
    /// The line that is kept in parts while it is drawn
    /// ([`Line::stroke`]), and what those cover.
    stroke: Option<i64>,
    under: Under,
    /// Where they changed and there was no time yet to show it.
    left: HashMap<Cell, Marks>,
    /// Counts the frames drawn.
    frame: u64,
    /// The level of the tiles in sight, and for how many frames that is
    /// not the one to look at any more.
    level: i64,
    stays: u32,
    /// The level the tiles are on the screen of, each as soon as it is
    /// there, and since when another one is to come after it.
    settled: Option<i64>,
    coming: Option<(i64, Instant)>,
    /// Which level showed in its place in the last frame, and since when
    /// it goes over into the one that came.
    shows: Option<i64>,
    /// The level that showed before, and since when `shows` goes over it.
    showed: Option<(i64, Instant)>,
    sharpens: Option<Instant>,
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
        self.done.clear();
        for making in self.making.drain(..) {
            let Work::Job(job) = making.work else {
                continue;
            };
            job.cancel();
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
        let making = (self.making.iter_mut()).map(|making| (&making.cell, &mut making.least));
        // Those that are done and not taken yet were painted before it too.
        let done = (self.done.iter_mut()).map(|(cell, least, _)| (&*cell, least));
        for (cell, least) in making.chain(done) {
            if all || change.shows_in(cell) {
                *least = stamp;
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
                State::Known(cell, order, _) if !wet.melted && is(cell, *order) => {
                    let gone = self.wet.remove(at);
                    self.without(&gone.live);
                    self.let_past_go();
                    // What showed it the last is not what to look at.
                    for made in self.made.values_mut().filter(|made| made.stale) {
                        made.whole = 0;
                    }
                    continue;
                }
                _ => {}
            }
            at += 1;
        }
    }

    /// The lines numbered `orders` of `layer` make way for pixels that look
    /// the same: what shows one goes on doing so.
    pub fn melted(&mut self, layer: EntityId, orders: &[i64]) {
        for wet in self.wet.iter_mut().filter(|wet| wet.live.layer == layer) {
            let (State::Kept(_, order) | State::Known(_, order, _)) = &wet.state else {
                continue;
            };
            wet.melted |= orders.contains(order);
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

    /// Whether tiles are being painted, or a line that was drawn is.
    pub fn is_busy(&self) -> bool {
        !self.making.is_empty() || !self.done.is_empty() || self.is_brushing()
    }

    /// Whether a line that was drawn is being painted.
    fn is_brushing(&self) -> bool {
        self.wet.iter().any(Wet::is_busy)
    }

    /// Whether every tile in sight showed the lines as they are in the
    /// last frame.
    pub fn is_fresh(&self) -> bool {
        let shows = |made: &Made| {
            !made.stale && !made.rough && !made.image.as_ref().is_some_and(Image::is_old)
        };
        !self.sight.is_empty()
            && (self.sight.iter()).all(|cell| self.made.get(cell).is_some_and(shows))
    }

    /// The level of the tiles in sight.
    pub fn level(&self) -> i64 {
        self.level
    }

    /// The line that is being drawn, as it shows.
    pub fn drawing(&self) -> Option<&Live> {
        let drawn = self.wet.iter().find(|wet| wet.is_drawn());
        drawn.map(|wet| &wet.live)
    }

    /// Whether the line being drawn shows on tiles of another level than
    /// the ones in sight by now.
    pub fn is_left_behind(&self) -> bool {
        (self.drawing()).is_some_and(|live| live.level() != self.level)
    }

    /// Begins to show the line `live`, nothing of which is laid yet, in
    /// place of the one being drawn. `goes_on` when it is another part of
    /// the line whose parts so far are in the document, the line they say
    /// they are of ([`Line::stroke`]).
    pub fn begin(&mut self, live: Live, goes_on: Option<i64>) {
        if goes_on.is_none() && live.is_brushed() && self.anew(&live) {
            return;
        }
        self.give_up();
        if self.stroke != goes_on || goes_on.is_none() {
            self.under = Under::default();
        }
        self.stroke = goes_on;
        if let Some(stroke) = goes_on {
            // Its end was only what may change, and is no part of it.
            self.brush(true);
            let last = self.wet.last().filter(|last| last.is_of(stroke));
            if let Some(last) = last.filter(|last| !last.is_busy()) {
                self.under.add(&last.live);
            }
        }
        self.resight();
        let live = live.on_level(self.level).after(self.under.clone());
        self.wet.push(Wet {
            brushing: Brushing::new(&live),
            live,
            state: State::Drawn,
            melted: false,
            laid: Vec::new(),
            on: self.sight.iter().cloned().collect(),
        });
    }

    /// Goes on showing the line being drawn until it is painted as `live`
    /// says it is now; `false` when that is another one.
    fn anew(&mut self, live: &Live) -> bool {
        let Some(wet) = self.wet.iter_mut().find(|wet| wet.is_drawn()) else {
            return false;
        };
        let same = wet.live.home() == live.home() && wet.live.layer == live.layer;
        let Some(brushing) = wet.brushing.as_mut().filter(|_| same) else {
            return false;
        };
        brushing.anew(live.paint());
        true
    }

    /// The part being drawn came to nothing. What was seen of it goes on
    /// showing until the next one is painted.
    pub fn leave_out(&mut self) {
        let drawn = self.wet.iter().find(|wet| wet.is_drawn());
        if let Some(end) = drawn.and_then(|wet| Some((wet.live.painted(false)?, wet.on.clone()))) {
            self.show_end(end);
        }
        self.give_up();
    }

    /// [`Self::go_on`] for a line of a whole brush; there is no more of it
    /// when it is `whole`.
    pub fn brush_on(&mut self, more: &[Spot], tail: &[Spot], whole: bool) {
        if !self.is_left_behind() {
            self.resight();
        }
        let drawn = self.wet.iter_mut().find(|wet| wet.is_drawn());
        if let Some(brushing) = drawn.and_then(|wet| wet.brushing.as_mut()) {
            brushing.go_on(more, tail, whole);
        }
    }

    /// The line being drawn goes on over `more`, which stays, to `tail`,
    /// which may still change.
    pub fn go_on(&mut self, more: &[Knot], tail: &[Knot]) {
        if !self.is_left_behind() {
            self.resight();
        }
        if let Some(wet) = self.wet.iter_mut().find(|wet| wet.is_drawn()) {
            wet.live.lay(more, tail, &wet.on);
            wet.laid.extend_from_slice(more);
        }
    }

    /// Brings the line being drawn onto the tiles that came in sight, and
    /// the lines that are not in every tile yet to the level of those.
    fn resight(&mut self) {
        let level = self.level;
        if self.wet.iter().any(|wet| wet.live.level() != level) {
            // What is there of the level before stays as it is from now
            // on: all that is on it has to show.
            self.brush(true);
            self.show_changed(Duration::MAX);
            while let Some(at) = self.wet.iter().position(|wet| wet.live.level() != level) {
                let mut wet = self.wet.remove(at);
                let next = wet.live.on_level(level);
                let live = std::mem::replace(&mut wet.live, next);
                let on = std::mem::take(&mut wet.on);
                if wet.is_drawn() {
                    if let Some(end) = live.painted(false) {
                        self.show_end((end, on));
                    }
                    // It is laid anew, so it may not show there too.
                    self.without(&live);
                    wet.on.extend(self.sight.iter().cloned());
                    match &mut wet.brushing {
                        Some(brushing) => brushing.again(&wet.live),
                        None => wet.live.lay(&wet.laid, &[], &wet.on),
                    }
                } else {
                    wet.brushing = None;
                }
                self.wet.insert(at, wet);
            }
            let sight: HashSet<&Cell> = self.sight.iter().collect();
            for (cell, image) in self.over.extract_if(|cell, _| !sight.contains(cell)) {
                let until = self.frame;
                self.past.push(Past { cell, image, until });
            }
            self.behind.retain(|cell| sight.contains(cell));
            while self.past.len() > PAST {
                self.past.remove(0).image.leave(&mut self.slots);
            }
        }
        let Some(wet) = self.wet.iter_mut().find(|wet| wet.is_drawn()) else {
            return;
        };
        let new: HashSet<Cell> = (self.sight.iter())
            .filter(|cell| !wet.on.contains(*cell))
            .cloned()
            .collect();
        if new.is_empty() {
            return;
        }
        wet.catch_up(&new);
        wet.on.extend(new);
        if wet.on.len() > self.sight.len() + BESIDE {
            // It is not told any more what else comes onto those far off.
            let sight: HashSet<&Cell> = self.sight.iter().collect();
            wet.on.retain(|cell| sight.contains(cell));
            for cell in wet.live.cells().filter(|cell| !sight.contains(cell)) {
                if let Some(made) = self.made.get_mut(cell) {
                    made.stale = true;
                }
            }
            wet.live.leave(|cell| sight.contains(cell));
        }
    }

    /// Shows nothing more of the line being drawn, if one is.
    pub fn give_up(&mut self) {
        while let Some(at) = self.wet.iter().position(Wet::is_drawn) {
            let gone = self.wet.remove(at);
            self.without(&gone.live);
        }
    }

    /// The line being drawn is in the document now, in `cell` with the
    /// number `order`.
    pub fn keep(&mut self, cell: &Cell, order: i64) {
        for wet in &mut self.wet {
            if wet.is_drawn() {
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

    /// Nothing shows any more of what went over the tiles of other levels.
    fn let_past_go(&mut self) {
        for mut past in self.past.drain(..) {
            past.image.leave(&mut self.slots);
        }
    }

    /// Takes the tiles that are done; `true` when there were any.
    fn take(&mut self) -> bool {
        let mut done = Vec::new();
        self.making.retain_mut(|making| {
            let Work::Job(job) = &mut making.work else {
                return true;
            };
            let Some(result) = job.try_take() else {
                return true;
            };
            if let Ok(painted) = result {
                done.push((making.cell.clone(), making.least, painted));
            }
            false
        });
        done.append(&mut self.done);
        let any = !done.is_empty();
        for (cell, least, painted) in done {
            self.put(cell, least, painted);
        }
        any
    }

    fn put(&mut self, cell: Cell, least: u64, painted: Painted) {
        let lacks = |wet: &Wet| wet.is_unknown() && !wet.is_drawn() && wet.missing(painted.seen);
        if self.wet.iter().any(lacks) {
            // What shows there goes on doing so until it is painted with
            // that line.
            return;
        }
        // One that stood back was never seen: this one comes instead of
        // what showed in its place.
        let unseen = self.stands_back(&cell);
        let last = self.made.remove(&cell);
        let whole = (last.as_ref().filter(|_| !unseen)).map_or(0, |made| made.whole);
        let finer = !unseen && last.as_ref().is_some_and(|made| made.rough && !made.stale);
        let calm = self.is_calm();
        let (mut image, mut was) = (None, None);
        if let Some(last) = last {
            image = last.image;
            if let Some(mut gone) = last.was {
                gone.leave(&mut self.slots);
            }
        }
        if finer && calm {
            was = image.take();
        }
        if painted.flat.is_some() {
            if let Some(image) = &mut image {
                image.leave(&mut self.slots);
            }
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
            rough: painted.rough,
            tile: Some(painted.tile),
            flat: painted.flat,
            waits: true,
            came: None,
            was,
            image,
            used: self.frame,
            whole,
        };
        let stroke = made.tile.as_ref().and_then(|tile| tile.stroke.clone());
        self.made.insert(cell.clone(), made);
        self.behind.remove(&cell);
        // What came after it was asked for has to be on it, and to know
        // what is there already.
        let mut under = (self.stroke.is_some() && self.stroke == painted.stroke)
            .then_some(self.stroke)
            .flatten()
            .map(|of| (of, stroke));
        for wet in &mut self.wet {
            if !wet.missing(painted.seen) {
                continue;
            }
            let ours = under.as_mut().filter(|(of, _)| wet.is_of(*of));
            if let Some((_, under)) = &ours {
                wet.live.set_under(&cell, under.clone());
            }
            if !wet.is_drawn() && wet.on.insert(cell.clone()) {
                wet.catch_up(&HashSet::from([cell.clone()]));
                wet.live.settle();
            }
            // Of a part that is still being painted nobody knows yet: its
            // end may be one that goes again.
            if let Some((_, under)) = ours
                && !wet.is_drawn()
                && !wet.is_busy()
                && let Some(more) = wet.live.so_far(&cell)
            {
                *under = Some(more);
            }
        }
        if let Some((_, under)) = under {
            self.under.set(&cell, under);
        }
        if let Some(marks) = self.lacking(&cell) {
            self.wet_tile(&cell, &marks);
        }
        if self
            .made
            .get(&cell)
            .is_some_and(|made| made.image.is_none())
        {
            self.has_come(&cell);
        }
    }

    /// Where the tile of `cell` lacks something of the lines on it.
    fn lacking(&self, cell: &Cell) -> Option<Marks> {
        let seen = self.made.get(cell)?.seen;
        self.wet
            .iter()
            .filter(|wet| wet.missing(seen))
            .filter_map(|wet| wet.live.on(cell))
            .reduce(|mut a, b| {
                a.add(&b);
                a
            })
    }

    /// The tile of `cell` shows from now on, so the lines it has need not
    /// show on their own any more.
    fn has_come(&mut self, cell: &Cell) {
        let calm = self.is_calm();
        if let Some(made) = self.made.get_mut(cell) {
            made.came = (calm && (made.was.is_some() || made.whole == 0)).then(Instant::now);
            made.waits = false;
            made.whole = self.frame;
        }
        if let Some(mut over) = self.over.remove(cell) {
            over.leave(&mut self.slots);
        }
        if let Some(marks) = self.lacking(cell) {
            // On a tile that takes them they are there by now.
            if !self.wet_tile(cell, &Marks::none()) {
                self.wet_over(cell, &marks);
            }
        }
    }

    /// Shows the lines being drawn on `cell` at `marks`.
    fn wet_over(&mut self, cell: &Cell, marks: &Marks) {
        if !self.wet_tile(cell, marks) {
            self.wet_alone(cell, marks, false);
        } else if self.made.get(cell).is_some_and(|made| made.waits) {
            // What shows in its place has to have them too.
            self.wet_alone(cell, marks, true);
        }
    }

    /// Puts the lines being drawn on the tile of `cell` at `marks`;
    /// `false` when it does not take them.
    fn wet_tile(&mut self, cell: &Cell, marks: &Marks) -> bool {
        if let Some(made) = self.made.get_mut(cell)
            && !self.behind.contains(cell)
        {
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
                return true;
            }
        }
        false
    }

    /// Shows the lines being drawn on their own over `cell` at `marks`:
    /// those its tile lacks, or `all` that are on it.
    fn wet_alone(&mut self, cell: &Cell, marks: &Marks, all: bool) {
        let seen = self.made.get(cell).map_or(0, |made| made.seen);
        let lives: Vec<&Live> = self
            .wet
            .iter()
            .filter(|wet| all || wet.missing(seen))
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
        if !self.wet.is_empty() {
            self.resight();
        }
        self.brush(false);
        self.waited = Duration::ZERO;
        if !self.is_brushing() {
            self.end_goes();
        }
        self.show_changed(WETTING);
        !self.left.is_empty() || self.is_brushing()
    }

    /// Paints what is new of the lines of whole brushes, for the last
    /// time on this level when they are `leaving` it.
    fn brush(&mut self, leaving: bool) {
        let mut end = None;
        let mut came = false;
        let mut finished = Vec::new();
        for (at, wet) in self.wet.iter_mut().enumerate() {
            let Some(brushing) = wet.brushing.as_mut().filter(|brushing| brushing.is_busy()) else {
                continue;
            };
            let last = leaving || self.stays > 0;
            let (patches, all) = brushing.step(last, &mut self.waited);
            let done = !brushing.is_busy();
            came |= wet.is_drawn() && !patches.is_empty();
            if done && !wet.is_drawn() {
                finished.push(at);
            }
            if leaving && !wet.is_drawn() {
                let going = if done {
                    wet.live.going(&patches)
                } else {
                    wet.live.painted(true)
                };
                end = going.map(|end| (end, wet.on.clone()));
            }
            if all {
                wet.live.paste_all(patches, &wet.on);
            } else {
                wet.live.paste(patches, &wet.on);
            }
        }
        for at in finished {
            self.is_under(at);
        }
        // A part that is done before any of it was seen has no end to show:
        // that of the one before it goes on doing so.
        if came {
            self.end_goes();
        }
        if let Some(end) = end {
            self.show_end(end);
        }
    }

    /// The part of the line being drawn that is the one at `at` is painted
    /// to its end: those after it lay only what it does not cover.
    fn is_under(&mut self, at: usize) {
        let Some(stroke) = self.stroke else {
            return;
        };
        let (until, after) = self.wet.split_at_mut(at + 1);
        let Some(part) = until.last().filter(|part| part.is_of(stroke)) else {
            return;
        };
        for cell in part.live.cells() {
            let mut cover = part.live.so_far(cell);
            for next in after.iter_mut() {
                next.live.set_under(cell, cover.clone());
                if !next.is_drawn()
                    && !next.is_busy()
                    && let Some(more) = next.live.so_far(cell)
                {
                    cover = Some(more);
                }
            }
            self.under.set(cell, cover);
            // What is there of those is laid again where it goes over this.
            if !after.is_empty()
                && let Some(marks) = part.live.on(cell)
            {
                match self.left.entry(cell.clone()) {
                    Entry::Occupied(mut was) => was.get_mut().add(&marks),
                    Entry::Vacant(new) => {
                        new.insert(marks);
                    }
                }
            }
        }
    }

    /// Shows what is there of a line on its own over the tiles it was on,
    /// until what comes next is painted.
    fn show_end(&mut self, (mut line, on): (Live, HashSet<Cell>)) {
        self.end_goes();
        line.paste_again(&on);
        for (cell, marks) in line.changed() {
            let mut pixels = vec![0; SIDE * SIDE * 4];
            live::show(None, &[&line], &cell, &marks, &mut pixels);
            self.end.push((cell, Image::new(pixels)));
        }
    }

    /// The end of the last part shows on the next one.
    fn end_goes(&mut self) {
        for (_, mut image) in self.end.drain(..) {
            image.leave(&mut self.slots);
        }
    }

    /// Shows what was drawn since the last time, for as `long` as that may
    /// take.
    fn show_changed(&mut self, long: Duration) {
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
        changed.sort_by_key(|(cell, _)| {
            let place = self.sight.iter().position(|at| at == cell);
            place.unwrap_or(usize::MAX)
        });
        for (cell, marks) in changed {
            if started.elapsed() < long {
                self.wet_over(&cell, &marks);
            } else {
                self.left.insert(cell, marks);
            }
        }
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
            // Where it is not laid nobody knows whether it would show, but
            // a tile that is not old has it if it does.
            let old = |cell: &Cell| (made.get(cell)).is_none_or(|made| made.stale || made.waits);
            sight.iter().any(|cell| match wet.live.on(cell) {
                Some(_) => old(cell) || made.get(*cell).is_none_or(|made| made.seen < since),
                None => !wet.on.contains(*cell) && old(cell),
            })
        });
        if self.wet.is_empty() {
            for (_, mut over) in self.over.drain() {
                over.leave(&mut self.slots);
            }
            self.behind.retain(|cell| sight.contains(cell));
            self.let_past_go();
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
        // What is not painted yet of a line has to come on the tiles it
        // was drawn on first.
        let stays = level.abs_diff(self.level) == 1 && self.stays < STAYS && self.is_brushing();
        self.stays = if stays { self.stays + 1 } else { 0 };
        let level = if stays { self.level } else { level };
        self.level = level;
        let last = std::mem::replace(&mut self.sight, look.cells(level, 0));
        let came = self.take();
        // Some of what is kept is told of a moment later.
        let kept = (self.wet.iter()).any(|wet| matches!(wet.state, State::Kept(..)));
        let drawn = self.wet.iter().find(|wet| wet.is_drawn());
        let untold = kept || drawn.is_some();
        self.untold = untold;
        for cell in &self.sight {
            let Some(made) = self.made.get_mut(cell) else {
                continue;
            };
            made.used = self.frame;
            let on = drawn.is_some_and(|wet| wet.on.contains(cell));
            if (made.stale || untold) && !on && !last.contains(cell) {
                self.behind.insert(cell.clone());
            }
            if !self.behind.contains(cell) && !made.waits {
                made.whole = self.frame;
            }
        }
        let fine: Vec<Cell> = (self.sight.iter())
            .filter(|cell| !kept && self.behind.contains(*cell))
            .filter(|cell| drawn.is_none_or(|wet| wet.on.contains(*cell)))
            .filter(|cell| self.made.get(*cell).is_some_and(|made| !made.stale))
            .cloned()
            .collect();
        // The line goes on on these, in sight or not.
        for cell in drawn.iter().flat_map(|wet| &wet.on) {
            if let Some(made) = self.made.get_mut(cell) {
                made.used = self.frame;
            }
        }
        for cell in fine {
            // What was told of does not show there.
            self.behind.remove(&cell);
            if let Some(marks) = self.lacking(&cell) {
                self.wet_tile(&cell, &marks);
            }
            if self.made.get(&cell).is_some_and(|made| !made.waits) {
                self.has_come(&cell);
            }
        }
        self.dry();
        // First what is not there, then what is old, then what cannot be
        // drawn on yet, then what is not as fine as it could be; and last
        // a level further out all around, which is what shows first when
        // one moves on.
        let around = look.cells(level - 1, 1);
        // What is there of the levels further out is what shows meanwhile.
        let calm = self.is_calm();
        let there_is = |out: i64| match out {
            0 => self.all_there(&self.sight, false),
            _ => self.all_there(&look.cells(level - out, 0), false),
        };
        let near = !calm || (0..=NEAR).any(|out| there_is(out) == Some(false));
        let first = match near {
            true => Vec::new(),
            false => look.cells(level - NEAR, 0),
        };
        let bare = !near && (0..=i64::from(OUT)).all(|out| there_is(out).is_none());
        let drawing = self.drawing().is_some();
        let there = |cell: &Cell| self.made.get(cell);
        let sight = |is: &dyn Fn(&Made) -> bool, ask: Ask| -> Vec<(Cell, Ask)> {
            let those = self.sight.iter().filter(|cell| there(cell).is_some_and(is));
            those.map(|cell| (cell.clone(), ask)).collect()
        };
        let apart = |made: &Made| {
            !made.stale
                && layer
                    .is_some_and(|layer| !made.tile.as_ref().is_some_and(|tile| tile.has(layer)))
        };
        let lacking = |cell: &&Cell| there(cell).is_none_or(|made| made.stale || made.rough);
        let mut wanted: Vec<(Cell, Ask)> = (first.iter().filter(lacking))
            .map(|cell| (cell.clone(), if bare { Ask::Quick } else { Ask::Now }))
            .collect();
        let missing = self.sight.iter().filter(|cell| there(cell).is_none());
        wanted.extend(missing.map(|cell| {
            let quick = !calm && !self.has_near(cell);
            (cell.clone(), if quick { Ask::Quick } else { Ask::Now })
        }));
        wanted.extend(sight(&|made| made.stale && made.rough, Ask::Quick));
        wanted.extend(sight(&|made| made.stale && !made.rough, Ask::Now));
        wanted.extend(sight(&|made| apart(made) && made.rough, Ask::Quick));
        wanted.extend(sight(&|made| apart(made) && !made.rough, Ask::Now));
        // Nobody waits for those: they let all others go first.
        let waits = wanted
            .iter()
            .any(|(cell, _)| !self.making.iter().any(|making| making.cell == *cell));
        wanted.extend(sight(
            &|made| made.rough && !made.stale && !apart(made),
            Ask::Finer,
        ));
        let further = look.cells(level - 1 - NEAR, 0);
        let later = (around.iter().chain(&further))
            .filter(|cell| !drawing && there(cell).is_none_or(|made| made.stale));
        let ask = if calm { Ask::Now } else { Ask::Quick };
        wanted.extend(later.map(|cell| (cell.clone(), ask)));
        self.making.retain(|making| {
            let keep = making.layer == layer
                && !(waits && making.finer)
                && wanted.iter().any(|(cell, _)| *cell == making.cell);
            if !keep && let Work::Job(job) = &making.work {
                job.cancel();
            }
            keep
        });
        let most = match pool().threads() {
            0 => BITS,
            threads => threads * 2,
        };
        for (cell, ask) in &wanted {
            if self.making.len() >= most || (waits && *ask == Ask::Finer) {
                break;
            }
            if self.making.iter().any(|making| making.cell == *cell) {
                continue;
            }
            let mut order = Order {
                shared: Arc::clone(shared),
                cell: cell.clone(),
                layer,
                stroke: self.stroke,
                until: None,
            };
            let quick = *ask == Ask::Quick;
            let work = if pool().threads() == 0 {
                order.until = quick.then(|| Instant::now() + QUICK * 4);
                Work::Bits(Bits::new(async { order.paint(&|| false).await }))
            } else {
                let slow = crate::studio::later::tiles_take();
                Work::Job(pool().spawn("Endless canvas", move |job| {
                    let stop = || job.is_cancelled();
                    if let Some(slow) = slow {
                        std::thread::sleep(slow);
                    }
                    if stop() {
                        return Err(String::new());
                    }
                    order.until = quick.then(|| Instant::now() + QUICK);
                    pace::at_once(order.paint(&stop)).ok_or_else(String::new)
                }))
            };
            self.making.push(Making {
                cell: cell.clone(),
                layer,
                least: stamp,
                finer: *ask == Ask::Finer,
                work,
            });
        }
        self.paint_here(look, &wanted);
        if came {
            self.trim(&around);
        }
        if came {
            Some(Duration::ZERO)
        } else {
            match self.done.is_empty() && pool().threads() > 0 {
                _ if self.making.is_empty() && self.done.is_empty() => None,
                true => Some(LOOK_AGAIN),
                // It goes on in the very next frame.
                false => Some(Duration::ZERO),
            }
        }
    }

    /// Paints on what is `wanted` for as long as a frame has time for it,
    /// where nobody else does.
    fn paint_here(&mut self, look: &Look<'_>, wanted: &[(Cell, Ask)]) {
        if pool().threads() > 0 {
            return;
        }
        let middle = (self.sight.first()).map(|cell| (cell.clone(), look.corners(cell)));
        if middle != self.middle {
            self.middle = middle;
            self.moved = self.frame;
        }
        let still = self.frame - self.moved > MOVED && self.wet.is_empty();
        let until = Instant::now() + if still { STILL } else { MOVING };
        for (cell, _) in wanted {
            let Some(at) = self.making.iter().position(|making| making.cell == *cell) else {
                continue;
            };
            let Work::Bits(bits) = &mut self.making[at].work else {
                continue;
            };
            let Some(painted) = bits.go_on(until) else {
                break;
            };
            let making = self.making.swap_remove(at);
            if let Some(painted) = painted {
                self.done.push((making.cell, making.least, painted));
            }
            if Instant::now() >= until {
                break;
            }
        }
    }

    /// Whether there is something that shows well in the place of `cell`
    /// until that is painted.
    fn has_near(&self, cell: &Cell) -> bool {
        /// How much further out a tile may be that does.
        const FAR: u32 = 3;
        let fine = |cell: &Cell| self.made.get(cell).is_some_and(|made| !made.rough);
        let inner = cell.below(1);
        (1..=FAR).any(|up| fine(&cell.above(up)))
            || [[0, 0], [1, 0], [0, 1], [1, 1]]
                .iter()
                .all(|at| fine(&inner.beside(*at)))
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
        // Those further out show as soon as one goes back there.
        let out = (self.sight.iter()).flat_map(|cell| (1..=OUT).map(|up| cell.above(up)));
        let out: HashSet<Cell> = out.collect();
        let keep: HashSet<&Cell> = (self.sight.iter()).chain(around).chain(&out).collect();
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

    /// Draws one level all over while the tiles of the one to look at are
    /// not all there: the nearest one further out that is, and over it
    /// what showed until now. `None` when they are, or when there is none
    /// or no more time for that.
    fn together(
        &mut self,
        look: &Look<'_>,
        tint: Color32,
        (shapes, plain): (&mut Vec<Shape>, &mut Mesh),
        started: Instant,
        textures: &mut dyn TextureUpload,
    ) -> Option<bool> {
        let level = self.level;
        if self.settled == Some(level) {
            return None;
        }
        let since = match self.coming {
            Some((coming, since)) if coming == level => since,
            _ => self.coming.insert((level, started)).1,
        };
        // A line that is being drawn goes on the tiles as they come.
        if !self.is_calm() || since.elapsed() > TOGETHER {
            self.settle(false);
            return None;
        }
        // They go to the graphics card until then.
        let mut more = false;
        let mut all = !self.sight.is_empty();
        for cell in &self.sight {
            let Some(made) = self.made.get_mut(cell) else {
                all = false;
                continue;
            };
            all &= !made.stale && !made.rough && !self.behind.contains(cell);
            let Some(image) = made.image.as_mut().filter(|_| made.waits) else {
                continue;
            };
            if started.elapsed() > SENDING {
                (all, more) = (false, true);
            } else if image
                .texture(true, self.frame, &mut self.slots, textures)
                .is_some()
            {
                made.waits = false;
                made.whole = self.frame;
                made.came = made.was.is_some().then_some(started);
            }
        }
        // It goes over from another one into it, but it is not seen to get
        // sharper twice.
        let goes = |since: Instant| since.elapsed().as_secs_f32() / SHARPENS.as_secs_f32();
        self.showed = self.showed.filter(|(_, since)| goes(*since) < 1.0);
        all &= self.showed.is_none();
        let mut part = 0.0;
        if all {
            let sharpens = *self.sharpens.get_or_insert(started);
            part = goes(sharpens);
            if part >= 1.0 || self.shows.is_none_or(|shows| shows == level) {
                self.settle(part >= 1.0);
                return None;
            }
        } else {
            self.sharpens = None;
        }
        // One that is not as fine as it could be is like one further out.
        let under = (i64::from(all)..=i64::from(OUT))
            .filter_map(|out| {
                let cells = match out {
                    0 => self.sight.clone(),
                    _ => look.cells(level - out, 0),
                };
                let rough = self.all_there(&cells, out == 0)?;
                let far = out + if rough { BRUSHLESS } else { 0 };
                Some((far, level - out, cells))
            })
            .min_by_key(|(far, ..)| *far);
        let Some((_, under, mut cells)) = under else {
            (self.shows, self.showed) = (None, None);
            return None;
        };
        // A nearer one than what showed until now goes over that as well.
        if let Some(shows) = self.shows.filter(|shows| *shows < under) {
            self.showed = Some((shows, started));
        }
        self.shows = Some(under);
        let mut over = tint;
        if let Some((showed, since)) = self.showed.filter(|(showed, _)| *showed < under) {
            over = tint.gamma_multiply(goes(since).min(1.0));
            for cell in look.cells(showed, 0) {
                let corners = look.corners(&cell);
                let into = (&mut *shapes, &mut *plain);
                let whole = [0.0, 0.0, CELL, CELL];
                self.show(&cell, corners, whole, tint, &mut false, into, textures);
            }
        }
        if let Some(last) = self
            .settled
            .filter(|last| (1..=2).contains(&(last - level)))
        {
            cells.extend((look.cells(last, 0).into_iter()).filter(|cell| {
                (self.made.get(cell)).is_some_and(|made| !made.stale && !made.waits)
            }));
        }
        for cell in cells {
            let corners = look.corners(&cell);
            let behind = self.behind.contains(&cell);
            if let Some(made) = self.made.get_mut(&cell) {
                made.used = self.frame;
                // It shows from now on, later on in the place of others too.
                if made.waits && !behind {
                    (made.waits, made.whole) = (false, self.frame);
                }
            }
            let into = (&mut *shapes, &mut *plain);
            more |= self.goes_over(&cell, corners, over, started, into, textures);
        }
        for cell in self.sight.clone().iter().filter(|_| all) {
            let corners = look.corners(cell);
            let into = (&mut *shapes, &mut *plain);
            let whole = [0.0, 0.0, CELL, CELL];
            let tint = tint.gamma_multiply(part);
            self.show(cell, corners, whole, tint, &mut false, into, textures);
        }
        Some(more || all || self.showed.is_some())
    }

    /// Whether all of `cells` can be shown, when they are to be on the
    /// graphics `card` by now too: `Some` with whether some of their lines
    /// are without their brushes.
    fn all_there(&self, cells: &[Cell], card: bool) -> Option<bool> {
        let mut rough = false;
        let there = !cells.is_empty()
            && cells.iter().all(|cell| {
                self.made.get(cell).is_some_and(|made| {
                    rough |= made.rough;
                    !made.stale && !(card && made.waits)
                })
            });
        there.then_some(rough)
    }

    /// From now on the tiles of the level one looks at show as they come.
    /// Those that are there show already when that is `seen`.
    fn settle(&mut self, seen: bool) {
        let calm = self.is_calm();
        let here = self.shows == Some(self.level);
        self.settled = Some(self.level);
        (self.shows, self.showed, self.sharpens) = (None, None, None);
        for cell in &self.sight {
            let Some(made) = self.made.get_mut(cell).filter(|made| !made.waits) else {
                continue;
            };
            if seen || !calm {
                made.came = None;
            } else if !here && made.was.is_none() {
                made.came = Some(Instant::now());
            }
        }
    }

    /// Draws the tile of `cell`, over what it was itself as long as it
    /// goes over from that; `true` when it does.
    fn goes_over(
        &mut self,
        cell: &Cell,
        corners: [Pos2; 4],
        tint: Color32,
        started: Instant,
        (shapes, plain): (&mut Vec<Shape>, &mut Mesh),
        textures: &mut dyn TextureUpload,
    ) -> bool {
        let part = self.sharpening(cell, started);
        let was = self.made.get_mut(cell).and_then(|made| made.was.as_mut());
        let under = was.filter(|_| part.is_some()).and_then(|was| {
            let texture = was.texture(true, self.frame, &mut self.slots, textures)?;
            Some(quad(texture, corners, [0.0, 0.0, CELL, CELL], tint))
        });
        let tint = match (&under, part) {
            (Some(_), Some(part)) => tint.gamma_multiply(part),
            _ => tint,
        };
        let goes_over = under.is_some();
        shapes.extend(under);
        let whole = [0.0, 0.0, CELL, CELL];
        let into = (shapes, plain);
        self.show(cell, corners, whole, tint, &mut false, into, textures);
        goes_over
    }

    /// Whether no line is being drawn that is not in the tiles yet.
    fn is_calm(&self) -> bool {
        self.wet.is_empty()
            && !self.untold
            && self.end.is_empty()
            && self.over.is_empty()
            && self.past.is_empty()
    }

    /// Whether `cell` is there without its brushes only, and something
    /// that has them shows better in its place.
    fn stands_back(&self, cell: &Cell) -> bool {
        self.is_calm()
            && self.made.get(cell).is_some_and(|made| made.rough)
            && (1..BRUSHLESS as u32).any(|out| {
                let out = self.made.get(&cell.above(out));
                out.is_some_and(|made| !made.rough && !made.stale && !made.waits)
            })
    }

    /// How much of `cell` shows over what did before, when that is not all
    /// of it yet.
    fn sharpening(&mut self, cell: &Cell, started: Instant) -> Option<f32> {
        let calm = self.is_calm();
        let made = self.made.get_mut(cell)?;
        let part = started.saturating_duration_since(made.came?);
        let part = part.as_secs_f32() / SHARPENS.as_secs_f32();
        if calm && part < 1.0 && made.flat.is_none() {
            return Some(part);
        }
        made.came = None;
        if let Some(mut was) = made.was.take() {
            was.leave(&mut self.slots);
        }
        None
    }

    /// The tiles further in than the ones in `sight`, by those.
    fn further_in(&self, sight: &[Cell]) -> HashMap<Cell, Vec<Cell>> {
        let sight: HashSet<&Cell> = sight.iter().collect();
        let mut out: HashMap<Cell, Vec<Cell>> = HashMap::new();
        for at in self.made.keys() {
            let up = u32::try_from(at.level - self.level).unwrap_or(0);
            if !(1..=OUT).contains(&up) {
                continue;
            }
            let over = at.above(up);
            if sight.contains(&over) {
                out.entry(over).or_default().push(at.clone());
            }
        }
        out
    }

    /// What `look` shows, drawn; `true` when some of it is still to be
    /// sent to the graphics card.
    pub fn draw_tiles(
        &mut self,
        look: &Look<'_>,
        cover: f32,
        textures: &mut dyn TextureUpload,
    ) -> (Vec<Shape>, bool) {
        let mut shapes = Vec::new();
        let mut plain = Mesh::default();
        let started = Instant::now();
        let mut more = false;
        let tint = Color32::WHITE.gamma_multiply(cover);
        let into = (&mut shapes, &mut plain);
        let together = self.together(look, tint, into, started, textures);
        more |= together.unwrap_or(false);
        let sight = std::mem::take(&mut self.sight);
        let mut inner = None;
        for cell in sight.iter().filter(|_| together.is_none()) {
            let corners = look.corners(cell);
            let mut late = started.elapsed() > SENDING;
            let mut waits = self.made.get(cell).is_some_and(|made| made.waits);
            if waits && !late && self.is_calm() && !self.behind.contains(cell) {
                if let Some(image) = self.made.get_mut(cell).and_then(|made| made.image.as_mut()) {
                    image.texture(true, self.frame, &mut self.slots, textures);
                }
                self.has_come(cell);
                waits = false;
            }
            if let Some(part) = self.sharpening(cell, started) {
                more = true;
                let into = (&mut shapes, &mut plain);
                if self.made.get(cell).is_some_and(|made| made.was.is_some()) {
                    self.goes_over(cell, corners, tint, started, into, textures);
                    continue;
                }
                let inner = inner.get_or_insert_with(|| self.further_in(&sight));
                let inner = inner.get(cell).map_or(&[][..], Vec::as_slice);
                let at = (cell, corners, inner);
                self.instead(look, at, true, tint, into, started, textures);
                let into = (&mut shapes, &mut plain);
                let whole = [0.0, 0.0, CELL, CELL];
                let tint = tint.gamma_multiply(part);
                self.show(cell, corners, whole, tint, &mut false, into, textures);
                continue;
            }
            if self.behind.contains(cell) || waits && late || self.stands_back(cell) {
                more |= waits;
                let into = (&mut shapes, &mut plain);
                let inner = inner.get_or_insert_with(|| self.further_in(&sight));
                let inner = inner.get(cell).map_or(&[][..], Vec::as_slice);
                let at = (cell, corners, inner);
                more |= self.instead(look, at, false, tint, into, started, textures);
            } else if !self.show(
                cell,
                corners,
                [0.0, 0.0, CELL, CELL],
                tint,
                &mut late,
                (&mut shapes, &mut plain),
                textures,
            ) {
                more |= late;
                let into = (&mut shapes, &mut plain);
                let inner = inner.get_or_insert_with(|| self.further_in(&sight));
                let inner = inner.get(cell).map_or(&[][..], Vec::as_slice);
                let at = (cell, corners, inner);
                more |= self.instead(look, at, false, tint, into, started, textures);
            } else {
                more |= late;
                if waits {
                    self.has_come(cell);
                }
            }
            if let Some(over) = self.over.get_mut(cell)
                && let Some(texture) = over.texture(true, self.frame, &mut self.slots, textures)
            {
                shapes.push(quad(texture, corners, [0.0, 0.0, CELL, CELL], tint));
            }
        }
        self.sight = sight;
        for (cell, image) in &mut self.end {
            if let Some(texture) = image.texture(true, self.frame, &mut self.slots, textures) {
                let corners = look.corners(cell);
                shapes.push(quad(texture, corners, [0.0, 0.0, CELL, CELL], tint));
            }
        }
        let images = self.made.values_mut();
        let images = images.filter_map(|made| made.image.as_mut());
        self.slots.gather(images, self.frame);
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
        let now = !image.is_old() || image.is_small() || !*late;
        *late = !now;
        let texture = image.texture(now, self.frame, &mut self.slots, textures);
        // What it was goes on showing until there is time.
        let was = made.was.as_mut().filter(|_| texture.is_none());
        let was = was.and_then(|was| was.texture(true, self.frame, &mut self.slots, textures));
        let Some(texture) = texture.or(was) else {
            return false;
        };
        shapes.push(quad(texture, corners, part, tint));
        true
    }

    /// Draws what is there of other levels in the place of `cell`: what
    /// showed all there was the last, and over it what is sharper or came
    /// later, of the tiles further `inner`; what it is itself only when it
    /// is not `bare`. The frame began to send tiles when it `started`; `true` when
    /// there was no time for some.
    #[allow(clippy::too_many_arguments, reason = "a tile and where it goes")]
    fn instead(
        &mut self,
        look: &Look<'_>,
        (cell, corners, inner): (&Cell, [Pos2; 4], &[Cell]),
        bare: bool,
        tint: Color32,
        (shapes, plain): (&mut Vec<Shape>, &mut Mesh),
        started: Instant,
        textures: &mut dyn TextureUpload,
    ) -> bool {
        let mut more = false;
        let now = self.frame;
        let untold = self.untold;
        let whole = |made: &Made| {
            if made.stale || made.waits || untold {
                made.whole
            } else {
                now
            }
        };
        // It and the ones further out, the part of them it covers.
        let mut above = vec![(cell.clone(), [0.0, 0.0, CELL, CELL])];
        for at in 0..OUT as usize {
            let (inner, part) = &above[at];
            let quarter = inner.quarter().map(|v| v as f64 * CELL);
            let part = [0, 1, 2, 3].map(|side| (part[side] + quarter[side % 2]) * 0.5);
            above.push((inner.above(1), part));
        }
        let mut first: Vec<(u64, usize)> = (above.iter().enumerate())
            .skip(usize::from(bare))
            .filter_map(|(at, (cell, _))| Some((whole(self.made.get(cell)?), at)))
            .collect();
        // One without its brushes is like one further out.
        let far = |at: usize| {
            let rough = self.made.get(&above[at].0).is_some_and(|made| made.rough);
            at + if rough { BRUSHLESS as usize } else { 0 }
        };
        first.sort_by_key(|(since, at)| (std::cmp::Reverse(*since), far(*at)));
        let mut since = 0;
        for (when, at) in first {
            let (cell, part) = &above[at];
            let into = (&mut *shapes, &mut *plain);
            let mut late = started.elapsed() > SENDING;
            let shown = self.show(cell, corners, *part, tint, &mut late, into, textures);
            more |= late;
            if shown {
                since = when;
                break;
            }
        }
        // What is there further in, and lines that went over tiles which
        // were not painted.
        let mut over: Vec<(u64, Stand, Cell, [f64; 4])> = Vec::new();
        let all = [0.0, 0.0, CELL, CELL];
        for at in inner {
            let Some(made) = self.made.get(at) else {
                continue;
            };
            let when = whole(made);
            let up = u32::try_from(at.level - cell.level).unwrap_or(0);
            // One that has no more than what is under it is only sharper.
            let near = if when > since { OUT } else { 2 };
            if when < since || !(1..=near).contains(&up) {
                continue;
            }
            let half = (up == 2).then(|| self.made.get(&at.above(1))).flatten();
            if half.is_none_or(|half| whole(half) < when) {
                over.push((when, Stand::Tile, at.clone(), all));
            }
        }
        let past = (self.past.iter().enumerate())
            .map(|(at, past)| (past.until, Stand::Past(at), &past.cell));
        // Those of the level before are only told apart with what comes
        // next of the line.
        let before = (self.over.keys())
            .filter(|at| at.level != cell.level)
            .map(|cell| (now, Stand::Over, cell));
        for (when, stand, at) in past.chain(before).filter(|(when, ..)| *when > since) {
            let part = if at.level <= cell.level {
                above
                    .iter()
                    .find(|(cell, _)| cell == at)
                    .map(|(_, part)| *part)
            } else {
                let up = u32::try_from(at.level - cell.level).unwrap_or(u32::MAX);
                (up <= OUT && at.above(up) == *cell).then_some(all)
            };
            over.extend(part.map(|part| (when, stand, at.clone(), part)));
        }
        over.sort_by_key(|(when, stand, at, _)| (*when, *stand != Stand::Tile, at.level));
        for (_, stand, at, part) in over {
            let place = if at.level > cell.level {
                look.corners(&at)
            } else {
                corners
            };
            let into = (&mut *shapes, &mut *plain);
            let image = match stand {
                Stand::Tile => {
                    let mut late = started.elapsed() > SENDING;
                    self.show(&at, place, part, tint, &mut late, into, textures);
                    more |= late;
                    continue;
                }
                Stand::Past(at) => self.past.get_mut(at).map(|past| &mut past.image),
                Stand::Over => self.over.get_mut(&at),
            };
            if let Some(image) = image
                && let Some(texture) = image.texture(true, now, &mut self.slots, textures)
            {
                shapes.push(quad(texture, place, part, tint));
            }
        }
        more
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
    color.gamma_multiply_u8(tint.a())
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
