//! Tools that go over the lines of an endless canvas: the erasers that take
//! whole lines or what lies between two crossings of them, and Correct
//! Line.
//!
//! Whole lines go as the pen comes over them. For the others, each line
//! under it is looked at closely, and where very many lie on each other
//! that takes more than a frame has. So a frame does as much of it as there
//! is time for, and what the pen went over waits its turn, also once the
//! pen has lifted. It comes out as if all of it had been done at once, and
//! whatever changes the document next finds it done.

use std::cell::Cell as Slot;
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::sync::Arc;
use std::time::Duration;

use egui::{CornerRadius, Painter, Pos2, Rect, Stroke, StrokeKind, Vec2, pos2};
use sue_core::clock::Instant;
use sue_core::{Arena, EntityId, ReversibleTransaction};
use sue_picture::correct::Widen;
use sue_picture::endless::correct::{
    Click, Grip, Hold, Mend, Mending, One, Pinch, Shape, Trace, one, points,
};
use sue_picture::endless::cut::{Cut, Cutting, exchange_in};
use sue_picture::endless::{Cell, Line, World, store};
use sue_wm::{AppletContext, ArenaEdit, Theme};

use super::Plane;
use super::place::{Place, SIZE};
use crate::canvas::marks;
use crate::doc::Edit;
use crate::studio::later::hurried;
use crate::studio::{Gesture, SuePaint};
use crate::tools::{SubTool, Tool};
use crate::vector::Erase;

/// What a frame may take for lines that are looked at, and what it may take
/// when nothing is going on beside it.
const TIME: Duration = Duration::from_millis(3);
const ALONE: Duration = Duration::from_millis(8);

/// How long what comes next waits for the lines to be known at most.
const LONGEST: Duration = Duration::from_secs(5);

thread_local! {
    static TIME_OUT: Slot<Option<Duration>> = const { Slot::new(None) };
}

/// Has this thread's interface look at lines for no longer than `time` in a
/// frame from now on: a rehearsal of a full canvas on an almost empty one.
#[doc(hidden)]
pub fn cut_lines_for(time: Option<Duration>) {
    TIME_OUT.set(time);
}

/// A straight way the tool went, with its radius and a pixel of the screen
/// in units of `cell` there.
#[derive(Debug)]
struct Way {
    cell: Cell,
    from: [f64; 2],
    to: [f64; 2],
    radius: f64,
    pixel: f64,
    /// How many places on it are looked at, and were.
    places: u32,
    done: u32,
    /// What is done there, when it is not what the tool does everywhere.
    mend: Option<Mend>,
}

impl Way {
    fn new(cell: Cell, [from, to]: [[f64; 2]; 2], [radius, pixel]: [f64; 2]) -> Self {
        /// As many at most.
        const MOST: f64 = 200.0;
        let long = (to[0] - from[0]).hypot(to[1] - from[1]);
        Self {
            places: (long / (radius * STEP)).ceil().clamp(1.0, MOST) as u32,
            done: 0,
            cell,
            from,
            to,
            radius,
            pixel,
            mend: None,
        }
    }

    /// One place, where `mend` is done.
    fn once(cell: &Cell, at: [f64; 2], sizes: [f64; 2], mend: Mend) -> Self {
        Self {
            mend: Some(mend),
            ..Self::new(cell.clone(), [at; 2], sizes)
        }
    }

    /// The next place on it.
    fn at(&self) -> [f64; 2] {
        let t = f64::from(self.done + 1) / f64::from(self.places);
        [0, 1].map(|axis| self.from[axis] + (self.to[axis] - self.from[axis]) * t)
    }
}

/// How far the places are apart a tool looks at, in radii.
const STEP: f64 = 0.5;

/// How near to a line a tool that takes hold of one has to be pressed, in
/// pixels of the screen.
const HOLD: f64 = 12.0;

/// What a tool does to the lines it goes over.
#[derive(Debug)]
enum Work {
    /// Takes them away whole.
    Whole,
    /// Takes away what lies between two crossings of them.
    Cut,
    /// Corrects them where it goes.
    Mend(Mend),
    /// Corrects them along all of its way, once it has lifted.
    Trace(Traced),
    /// Pulls the line it took hold of after it.
    Bend(Box<Bend>),
}

/// Where a tool went that corrects lines along its way.
#[derive(Debug)]
struct Traced {
    /// The places in units of the cell, each with the pressure there.
    cell: Cell,
    path: Vec<([f64; 2], f64)>,
    /// Redraws the line along it, not only its width.
    redraw: Option<Redraw>,
}

/// How a line is drawn again.
#[derive(Clone, Copy, Debug)]
struct Redraw {
    /// How many pixels the way is calmed by.
    calm: f64,
    /// It ends where the way does.
    free: bool,
    /// An end that comes to rest on that of another line joins it.
    connect: bool,
}

/// What a tool took hold of.
#[derive(Debug)]
enum Held {
    Line(Pinch),
    Point(Grip),
}

/// What a tool does to what it holds.
#[derive(Clone, Copy, Debug)]
enum Pull {
    /// How far from the place, in pixels, the line follows, how sharply,
    /// which of its ends do not, and whether it has a control point there
    /// then.
    Line {
        range: f64,
        level: u32,
        hold: Hold,
        point: bool,
    },
    /// Moves a control point.
    Move,
    /// Up makes the line wider there, or more opaque, down the opposite.
    Width,
    Opacity,
}

/// A line that is pulled at one place, in units of the cell the tool was
/// pressed in.
#[derive(Debug)]
struct Bend {
    /// It, once it was looked for.
    held: Option<Option<Held>>,
    from: [f64; 2],
    to: [f64; 2],
    /// How far up it is from where it was pressed, in points of the screen.
    up: f32,
    from_up: f32,
    /// Where the line was pulled to last, its ends then that may join
    /// another line, and the cells that were changed for it.
    shown: [f64; 2],
    ends: Vec<[f64; 2]>,
    cells: Vec<EntityId>,
    /// The entities of the cells it was in before.
    homes: HashMap<Cell, EntityId>,
    pixel: f64,
    pull: Pull,
    /// An end that comes to rest on that of another line joins it, once the
    /// tool has lifted.
    connect: bool,
}

/// How far the work is at a place.
#[derive(Debug)]
enum Looking {
    Cutting(Cutting),
    Mending(Mending),
}

/// Lines that were changed again and again, as they were and as they are.
#[derive(Debug, Default)]
struct Swapped {
    was: BTreeMap<i64, (Arc<Cell>, Arc<Line>)>,
    now: BTreeMap<i64, (Cell, Line)>,
    /// The entities of the cells they are in, and all that were changed.
    homes: HashMap<Cell, EntityId>,
    cells: HashSet<EntityId>,
    times: usize,
}

impl Swapped {
    fn took(&mut self, world: &World, layer: EntityId, cut: &Cut, cells: &[EntityId]) {
        for (home, line) in &cut.gone {
            if self.now.remove(&line.order).is_none() {
                self.was
                    .insert(line.order, (Arc::clone(home), Arc::clone(line)));
            }
        }
        let homes = (cut.gone.iter().map(|(home, _)| &**home)).chain(cut.left.iter().map(|l| &l.0));
        for home in homes {
            if let Some(id) = world.entity(layer, home) {
                self.homes.entry(home.clone()).or_insert(id);
            }
        }
        for (home, line) in &cut.left {
            self.now.insert(line.order, (home.clone(), line.clone()));
        }
        self.cells.extend(cells);
        self.times += 1;
    }
}

/// A tool on its way over lines.
#[derive(Debug)]
pub(crate) struct Sweep {
    layer: EntityId,
    /// Where it was last, in units of `cell`, and its radius there.
    cell: Cell,
    last: [f64; 2],
    radius: f64,
    label: String,
    work: Work,
    lifted: bool,
    /// It came over a filled shape, which has no line, and over one drawn
    /// so far out that it cannot be changed from in here.
    filled: bool,
    far: bool,
    /// What it did so far.
    edit: Edit,
    swapped: Swapped,
    /// The lines that are done with for as long as it goes on.
    done: HashSet<One>,
    /// Where it went and nothing is done yet, and how far the work is at
    /// the first place there, with the document it is of.
    ways: VecDeque<Way>,
    at: Option<(u64, Looking)>,
}

impl Sweep {
    /// Puts back what it did.
    pub(in crate::canvas) fn put_back(mut self, arena: &mut Arena) {
        // The lines it took are its own to give back: nothing came
        // between.
        let _ = self.edit.revert(arena);
    }

    /// What `edit` did is part of it.
    fn took(&mut self, edit: Edit) {
        let whole = std::mem::replace(&mut self.edit, Edit::new(String::new()));
        self.edit = whole.then(edit);
    }

    /// Goes on with the work at the next place on `way`; `true` when it is
    /// done there.
    fn look(
        looking: Option<Looking>,
        world: &World,
        (layer, work, done): (EntityId, &Work, &HashSet<One>),
        way: &Way,
        late: &dyn Fn() -> bool,
    ) -> (Looking, bool) {
        let sizes = [way.radius, way.pixel];
        let mend = way.mend.as_ref().or(match work {
            Work::Mend(mend) => Some(mend),
            _ => None,
        });
        let mut looking = looking.unwrap_or_else(|| match mend {
            Some(mend) => Looking::Mending(Mending::new(
                world,
                layer,
                &way.cell,
                way.at(),
                sizes,
                mend,
                done,
            )),
            None => Looking::Cutting(Cutting::new(world, layer, &way.cell, way.at(), sizes)),
        });
        let all = match &mut looking {
            Looking::Cutting(cutting) => cutting.go_on(world, late),
            Looking::Mending(mending) => mending.go_on(world, late),
        };
        (looking, all)
    }

    /// Does what there is to do along the way it went until `late` says so,
    /// some of it at least; `true` when there is nothing left to do.
    fn go_on(&mut self, plane: &mut Plane, arena: &mut Arena, late: &dyn Fn() -> bool) -> bool {
        if !self.bend(plane, arena) {
            return false;
        }
        if self.lifted
            && let Work::Bend(bend) = &mut self.work
            && bend.connect
            && let Some(Some(held)) = &bend.held
        {
            bend.connect = false;
            let only = Some(match held {
                Held::Line(pinch) => pinch.one(),
                Held::Point(grip) => grip.one(),
            });
            self.ways.extend(bend.ends.drain(..).map(|end| {
                let sizes = [HOLD * bend.pixel, bend.pixel];
                Way::once(&self.cell, end, sizes, Mend::Connect { only })
            }));
        }
        while let Some(way) = self.ways.front_mut() {
            let revision = arena.revision();
            let (mut joins, mut joined) = (None, None);
            let known = self.at.take().filter(|(of, _)| *of == revision);
            let edit = {
                let Ok(world) = plane.shared.world.read() else {
                    return false;
                };
                // The lines are not known as they are now: in a while.
                if !world.is_up_to_date(arena) {
                    return false;
                }
                let job = (self.layer, &self.work, &self.done);
                let known = known.map(|(_, looking)| looking);
                let (looking, all) = Self::look(known, &world, job, way, late);
                if !all {
                    self.at = Some((revision, looking));
                    return false;
                }
                let cut = match looking {
                    Looking::Cutting(cutting) => cutting.done(),
                    Looking::Mending(mending) => {
                        let (cut, done) = mending.done();
                        self.done.extend(done);
                        cut
                    }
                };
                self.filled |= cut.filled;
                self.far |= cut.far;
                // A line that was drawn again may join another one.
                if let (Some(Mend::Connect { only: Some(_) }), Some((_, line))) =
                    (&way.mend, cut.left.first())
                {
                    joined = Some(one(line));
                }
                if let Work::Trace(traced) = &self.work
                    && traced.redraw.is_some_and(|redraw| redraw.connect)
                    && matches!(way.mend, Some(Mend::Redraw { .. }))
                    && let (Some((_, line)), Some((end, _))) =
                        (cut.left.first(), traced.path.last())
                {
                    let only = Some(one(line));
                    let sizes = [way.radius, way.pixel];
                    joins = Some(Way::once(&way.cell, *end, sizes, Mend::Connect { only }));
                }
                (!cut.gone.is_empty()).then(|| {
                    let edit = Edit::new(self.label.clone());
                    let (edit, cells) =
                        world.exchange(arena, edit, self.layer, &cut.gone, &cut.left);
                    if matches!(self.work, Work::Mend(_)) {
                        self.swapped.took(&world, self.layer, &cut, &cells);
                    }
                    (edit, cells)
                })
            };
            way.done += 1;
            if way.done == way.places {
                self.ways.pop_front();
            }
            self.ways.extend(joins);
            // Its other end is that of another line now.
            for way in &mut self.ways {
                if let (Some(joined), Some(Mend::Connect { only })) = (joined, &mut way.mend) {
                    *only = Some(joined);
                }
            }
            if let Some((mut edit, cells)) = edit
                && edit.apply(arena).is_ok()
            {
                self.took(edit);
                plane.changed(arena, revision, self.layer, &cells);
            }
            if late() {
                break;
            }
        }
        self.ways.is_empty()
    }

    /// Pulls the line it holds to where the tool is now, if that is its
    /// work; `false` when that has to wait.
    fn bend(&mut self, plane: &mut Plane, arena: &mut Arena) -> bool {
        let Work::Bend(bend) = &mut self.work else {
            return true;
        };
        if bend.shown == bend.to {
            return true;
        }
        let revision = arena.revision();
        let (cut, homes) = {
            let Ok(world) = plane.shared.world.read() else {
                return false;
            };
            if !world.is_up_to_date(arena) {
                return false;
            }
            let mut missed = Cut::default();
            let (cell, from) = (&self.cell, bend.from);
            let sizes = [HOLD * bend.pixel, bend.pixel];
            let held = bend.held.get_or_insert_with(|| match bend.pull {
                Pull::Line { .. } => {
                    Pinch::new(&world, self.layer, cell, from, sizes, &mut missed).map(Held::Line)
                }
                _ => Grip::new(&world, self.layer, cell, from, sizes, &mut missed).map(Held::Point),
            });
            self.filled |= missed.filled;
            self.far |= missed.far;
            bend.shown = bend.to;
            let Some(held) = held else {
                return true;
            };
            let by = [0, 1].map(|axis| bend.to[axis] - bend.from[axis]);
            let times = f64::from(bend.up / 60.0).exp();
            let cut = match (held, bend.pull) {
                (
                    Held::Line(pinch),
                    Pull::Line {
                        range,
                        level,
                        hold,
                        point,
                    },
                ) => {
                    let cut = pinch.pulled(by, range, level, hold, point);
                    bend.ends = pinch.ends(&cut).into_iter().flatten().collect();
                    cut
                }
                (Held::Point(grip), Pull::Width) => grip.shaped(Shape::Width(times)),
                (Held::Point(grip), Pull::Opacity) => grip.shaped(Shape::Opacity(times)),
                (Held::Point(grip), _) => {
                    let cut = grip.shaped(Shape::Move(by));
                    bend.ends = grip.end(&cut).into_iter().collect();
                    cut
                }
                (Held::Line(_), _) => Cut::default(),
            };
            let homes: HashMap<Cell, EntityId> = (cut.gone.iter().map(|(home, _)| &**home))
                .chain(cut.left.iter().map(|(home, _)| home))
                .filter_map(|home| Some((home.clone(), world.entity(self.layer, home)?)))
                .collect();
            if self.edit.is_empty() {
                // While it is pulled it may be in none of them.
                bend.homes.extend(homes.clone());
            }
            (cut, homes)
        };
        // Always from the line as it was: what it was pulled to before is
        // no matter.
        if self.edit.revert(arena).is_err() {
            return true;
        }
        let homes = (homes.into_iter().chain(bend.homes.clone()))
            .filter(|(_, id)| arena.get_by_id(*id).is_ok())
            .collect();
        let edit = Edit::new(self.label.clone());
        let (mut edit, cells) = exchange_in(arena, edit, self.layer, homes, &cut.gone, &cut.left);
        let applied = edit.apply(arena).is_ok();
        self.edit = if applied {
            edit
        } else {
            Edit::new(self.label.clone())
        };
        let mut changed = std::mem::replace(&mut bend.cells, cells);
        changed.extend(&bend.cells);
        plane.changed(arena, revision, self.layer, &changed);
        true
    }

    /// Whether there is something to do before it lifts.
    fn is_waiting(&self) -> bool {
        !self.ways.is_empty() || matches!(&self.work, Work::Bend(bend) if bend.shown != bend.to)
    }

    /// Lines it changed again and again go from what they were to what they
    /// are at once, so that a step back is as quick as a step.
    fn settle(&mut self, plane: &mut Plane, arena: &mut Arena) {
        /// For more lines than that it takes longer than it is worth.
        const MOST: usize = 2000;
        let swapped = std::mem::take(&mut self.swapped);
        if swapped.times < 2 || swapped.was.len() + swapped.now.len() > MOST {
            return;
        }
        let revision = arena.revision();
        if self.edit.revert(arena).is_err() {
            return;
        }
        let homes = (swapped.homes.into_iter())
            .filter(|(_, id)| arena.get_by_id(*id).is_ok())
            .collect();
        let gone: Vec<_> = swapped.was.into_values().collect();
        let lines: Vec<_> = swapped.now.into_values().collect();
        let (mut edit, cells) = exchange_in(
            arena,
            Edit::new(self.label.clone()),
            self.layer,
            homes,
            &gone,
            &lines,
        );
        if edit.apply(arena).is_ok() {
            self.edit = edit;
        } else {
            // As it was before.
            let _ = self.edit.apply(arena);
        }
        let cells: HashSet<EntityId> = swapped.cells.into_iter().chain(cells).collect();
        let cells: Vec<EntityId> = cells.into_iter().collect();
        plane.changed(arena, revision, self.layer, &cells);
    }
}

/// What `sub` does to the lines it goes over, pressed at `pos`, which is
/// `at` of `place`.
fn work_of(sub: &SubTool, place: &Place, pos: Pos2, at: [f64; 2]) -> Work {
    match (sub.tool, sub.mode) {
        (Tool::CorrectLine, 4) => Work::Mend(Mend::Width {
            how: Widen::of(sub.kind),
            by: f64::from(sub.amount),
            whole: sub.whole,
        }),
        (Tool::CorrectLine, 0) if sub.kind == 6 => Work::Mend(Mend::Split),
        (Tool::CorrectLine, 0) if (1..=3).contains(&sub.kind) => {
            Work::Mend(Mend::Point(match sub.kind {
                1 => Click::Add,
                2 => Click::Delete,
                _ => Click::Corner,
            }))
        }
        (Tool::CorrectLine, 0 | 1) => Work::Bend(Box::new(Bend {
            held: None,
            from: at,
            to: at,
            up: 0.0,
            from_up: pos.y,
            shown: at,
            ends: Vec::new(),
            cells: Vec::new(),
            homes: HashMap::new(),
            pixel: 1.0 / f64::from(place.view.zoom),
            pull: match (sub.mode, sub.kind) {
                (1, kind) => Pull::Line {
                    range: f64::from(sub.amount.max(1.0)),
                    level: sub.level,
                    hold: match kind {
                        1 => Hold::Neither,
                        2 => Hold::Far,
                        _ => Hold::Both,
                    },
                    point: sub.add_points,
                },
                (_, 4) => Pull::Width,
                (_, 5) => Pull::Opacity,
                _ => Pull::Move,
            },
            // An end that is moved onto another one always joins it.
            connect: sub.connect || sub.mode == 0,
        })),
        (Tool::CorrectLine, 2) => Work::Mend(Mend::Simplify {
            level: sub.level,
            short: sub.whole,
        }),
        (Tool::CorrectLine, 3) => Work::Mend(Mend::Connect { only: None }),
        (Tool::CorrectLine, mode) => Work::Trace(Traced {
            cell: place.cell.clone(),
            path: Vec::new(),
            redraw: (mode == 5).then(|| Redraw {
                // Both rows calm the hand.
                calm: f64::from(sub.amount.clamp(0.0, 10.0)) + f64::from(sub.stabilization) * 0.1,
                free: sub.kind == 1,
                connect: sub.connect,
            }),
        }),
        _ if Erase::of(sub.kind) == Erase::Whole => Work::Whole,
        _ => Work::Cut,
    }
}

impl SuePaint {
    /// A tool that goes over lines pressed at `pos`.
    pub(in crate::canvas) fn endless_sweep_press(
        &mut self,
        pos: Pos2,
        sub: &SubTool,
        viewport: Rect,
        cx: &mut AppletContext<'_>,
    ) {
        /// A trace is followed as far as that, in pixels of the screen.
        const NEAR: f32 = 8.0;
        let Some(layer) = self.endless_target(cx) else {
            return;
        };
        let Some(place) = self.endless_place() else {
            return;
        };
        let at = place.view.to_picture(viewport, SIZE, pos);
        let at = [at.x, at.y].map(f64::from);
        let work = work_of(sub, &place, pos, at);
        let radius = match work {
            Work::Trace(Traced { redraw: None, .. }) => (sub.tip.size * 0.5).max(NEAR),
            Work::Trace(_) | Work::Mend(Mend::Split | Mend::Point(_)) => HOLD as f32,
            _ => sub.tip.size.max(1.0) * 0.5,
        };
        let label = crate::localize(&sub.name);
        let mut sweep = Sweep {
            layer,
            last: at,
            radius: f64::from(radius) / f64::from(place.view.zoom),
            edit: Edit::new(label.clone()),
            label,
            work,
            lifted: false,
            filled: false,
            far: false,
            swapped: Swapped::default(),
            done: HashSet::new(),
            ways: VecDeque::new(),
            at: None,
            cell: place.cell,
        };
        if matches!(sweep.work, Work::Mend(_)) {
            let sizes = [sweep.radius, 1.0 / f64::from(place.view.zoom)];
            let way = Way::new(sweep.cell.clone(), [at; 2], sizes);
            sweep.ways.push_back(way);
        }
        self.gesture = Some(Gesture::EndlessSweep(Box::new(sweep)));
        self.endless_sweep_drag(pos, viewport, cx);
    }

    /// It went on to `pos`: every line it touched is gone, or what it does
    /// to them is done soon.
    pub(in crate::canvas) fn endless_sweep_drag(
        &mut self,
        pos: Pos2,
        viewport: Rect,
        cx: &mut AppletContext<'_>,
    ) {
        let Some(place) = self.endless_place() else {
            return;
        };
        let pressure = f64::from(self.pressing_now());
        let (Some(Gesture::EndlessSweep(sweep)), Some(plane)) = (
            self.gesture.as_mut(),
            self.docs
                .get_mut(self.active)
                .and_then(|doc| doc.endless.as_mut()),
        ) else {
            return;
        };
        let to = place.view.to_picture(viewport, SIZE, pos);
        let to = [to.x, to.y].map(f64::from);
        match &mut sweep.work {
            Work::Trace(traced) => {
                if let Some(map) = place.cell.map(&traced.cell) {
                    traced.path.push((map.at(to), pressure));
                }
                return;
            }
            Work::Bend(bend) => {
                if let Some(map) = place.cell.map(&sweep.cell) {
                    bend.to = map.at(to);
                    bend.up = bend.from_up - pos.y;
                }
                return;
            }
            // Where it was pressed, and that is all.
            Work::Mend(Mend::Split | Mend::Point(_)) => return,
            Work::Whole | Work::Cut | Work::Mend(_) => {}
        }
        // The view may have gone on to another cell.
        let mut last = sweep.last;
        if let Some(map) = sweep.cell.map(&place.cell) {
            last = map.at(last);
            sweep.radius *= map.scale;
        }
        sweep.cell = place.cell.clone();
        sweep.last = last;
        let sizes = [sweep.radius, 1.0 / f64::from(place.view.zoom)];
        match sweep.work {
            Work::Whole => {}
            Work::Mend(_) => {
                // Places as far apart however often the pen tells where it
                // is: the rest of the way is for the next time.
                let long = (to[0] - last[0]).hypot(to[1] - last[1]);
                let step = sweep.radius * STEP;
                let steps = (long / step * (1.0 + 1e-9)).floor();
                if steps >= 1.0 {
                    let part = steps * step / long;
                    let to = [0, 1].map(|axis| last[axis] + (to[axis] - last[axis]) * part);
                    sweep.last = to;
                    let mut way = Way::new(place.cell, [last, to], sizes);
                    way.places = way.places.min(steps as u32);
                    sweep.ways.push_back(way);
                }
                return;
            }
            _ => {
                sweep.last = to;
                let way = Way::new(place.cell, [last, to], sizes);
                sweep.ways.push_back(way);
                return;
            }
        }
        let hit = plane.touched(
            &cx.world.arena,
            sweep.layer,
            &place.cell,
            [last, to],
            sweep.radius,
        );
        // Not looked at yet: the next step starts from the same place.
        let Some(hit) = hit else {
            return;
        };
        sweep.last = to;
        for (cell, orders) in hit {
            let mut edit = store::remove(
                &cx.world.arena,
                Edit::new(sweep.label.clone()),
                cell,
                &orders,
            );
            let before = cx.world.arena.revision();
            if edit.apply(&mut cx.world.arena).is_err() {
                continue;
            }
            sweep.took(edit);
            plane.changed(&cx.world.arena, before, sweep.layer, &[cell]);
        }
    }

    /// It lifted: what it did is one undo step, as soon as all of it is
    /// done.
    pub(in crate::canvas) fn endless_sweep_release(
        &mut self,
        mut sweep: Sweep,
        cx: &mut AppletContext<'_>,
    ) {
        let pixel = 1.0 / self.doc().map_or(1.0, |doc| f64::from(doc.view.zoom));
        let plane = self.doc_mut().and_then(|doc| doc.endless.as_mut());
        if let Work::Trace(traced) = &sweep.work
            && let [(first, _), ..] = traced.path[..]
        {
            let mend = match traced.redraw {
                Some(Redraw { calm, free, .. }) => Mend::Redraw {
                    path: Arc::new(traced.path.iter().map(|(at, _)| *at).collect()),
                    calm,
                    free,
                },
                None => Mend::Trace(Arc::new(Trace::new(&traced.path, sweep.radius))),
            };
            let way = Way::once(&traced.cell, first, [sweep.radius, pixel], mend);
            sweep.ways.push_back(way);
        }
        sweep.lifted = true;
        match plane.filter(|_| !matches!(sweep.work, Work::Whole)) {
            Some(plane) => plane.sweeping.push_back(sweep),
            None => Self::endless_swept(sweep, cx),
        }
    }

    fn endless_swept(sweep: Sweep, cx: &mut AppletContext<'_>) {
        if !sweep.edit.is_empty() {
            cx.record(ArenaEdit(sweep.edit));
            return;
        }
        match sweep.work {
            Work::Cut if sweep.filled => cx.notify(tr!("endless-erase-filled")),
            Work::Whole | Work::Cut => {}
            _ if sweep.far => cx.notify(tr!("endless-correct-far")),
            _ if sweep.filled => cx.notify(tr!("endless-correct-filled")),
            _ => {}
        }
    }

    /// A frame's share of what there is still to do to lines; `true` when
    /// there is more.
    pub(super) fn endless_sweep_frame(
        &mut self,
        picture: EntityId,
        cx: &mut AppletContext<'_>,
    ) -> bool {
        let Some(plane) = self
            .docs
            .get_mut(self.active)
            .and_then(|doc| doc.endless.as_mut())
        else {
            return false;
        };
        let alone = self.gesture.is_none();
        let held = match &mut self.gesture {
            Some(Gesture::EndlessSweep(sweep)) if sweep.is_waiting() => Some(sweep),
            _ => None,
        };
        if plane.sweeping.is_empty() && held.is_none() {
            return false;
        }
        if !plane.follow(&cx.world.arena, picture) {
            return true;
        }
        let began = Instant::now();
        let time = if alone { ALONE } else { TIME };
        let time = TIME_OUT.get().or_else(|| (!hurried()).then_some(time));
        let late = || time.is_some_and(|time| began.elapsed() >= time);
        // The ones that lifted first.
        while let Some(mut sweep) = plane.sweeping.pop_front() {
            if !sweep.go_on(plane, &mut cx.world.arena, &late) {
                plane.sweeping.push_front(sweep);
                return true;
            }
            sweep.settle(plane, &mut cx.world.arena);
            Self::endless_swept(sweep, cx);
        }
        held.is_some_and(|sweep| !sweep.go_on(plane, &mut cx.world.arena, &late))
    }

    /// Shows the way a tool went that corrects lines once it has lifted.
    pub(super) fn endless_show_trace(&self, painter: &Painter, viewport: Rect, theme: &Theme) {
        let Some(Gesture::EndlessSweep(sweep)) = &self.gesture else {
            return;
        };
        let Work::Trace(Traced { cell, path, .. }) = &sweep.work else {
            return;
        };
        let Some((place, map)) = self.endless_place().and_then(|place| {
            let map = cell.map(&place.cell)?;
            Some((place, map))
        }) else {
            return;
        };
        let points: Vec<Pos2> = (path.iter())
            .map(|(at, _)| map.at(*at).map(|v| v.clamp(-1e7, 1e7) as f32))
            .map(|[x, y]| place.view.to_screen(viewport, SIZE, pos2(x, y)))
            .collect();
        if points.len() > 1 {
            let [trace, _] = marks::trace_tones();
            let stroke = Stroke::new(marks::firm(theme), trace);
            painter.add(egui::Shape::line(points, stroke));
        }
    }

    /// Shows the control points of the lines around the pen.
    pub(super) fn endless_show_points(
        &self,
        arena: &Arena,
        painter: &Painter,
        viewport: Rect,
        theme: &Theme,
    ) {
        /// How near it has to be to a line, in pixels.
        const NEAR: f64 = 32.0;
        let sub = self.toolbox.current();
        if sub.tool != Tool::CorrectLine || sub.mode != 0 {
            return;
        }
        let pos = painter.ctx().input(|input| input.pointer.hover_pos());
        let (Some(pos), Some(place)) = (
            pos.filter(|pos| viewport.contains(*pos)),
            self.endless_place(),
        ) else {
            return;
        };
        let Some((layer, plane)) = self
            .doc()
            .and_then(|doc| Some((doc.layer?, doc.endless.as_ref()?)))
        else {
            return;
        };
        // While the lines are not known there is nothing to show.
        let Ok(world) = plane.shared.world.try_read() else {
            return;
        };
        if !world.is_up_to_date(arena) {
            return;
        }
        let there = |pos: Pos2| {
            let at = place.view.to_picture(viewport, SIZE, pos);
            [f64::from(at.x), f64::from(at.y)]
        };
        let mut seen = [
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        ];
        let corners = [
            viewport.left_top(),
            viewport.right_top(),
            viewport.left_bottom(),
            viewport.right_bottom(),
        ];
        for [x, y] in corners.map(there) {
            seen = [
                seen[0].min(x),
                seen[1].min(y),
                seen[2].max(x),
                seen[3].max(y),
            ];
        }
        let near = NEAR / f64::from(place.view.zoom);
        let [trace, inside] = marks::trace_tones();
        for point in points(&world, layer, &place.cell, there(pos), near, seen) {
            let [x, y] = point.at.map(|v| v as f32);
            let at = place.view.to_screen(viewport, SIZE, pos2(x, y));
            let rect = Rect::from_center_size(at, Vec2::splat(marks::control_point(theme)));
            if point.corner {
                painter.rect_filled(rect, CornerRadius::ZERO, trace);
            } else {
                let stroke = Stroke::new(marks::hair(theme), trace);
                painter.rect_filled(rect, CornerRadius::ZERO, inside);
                painter.rect_stroke(rect, CornerRadius::ZERO, stroke, StrokeKind::Inside);
            }
        }
    }

    /// Whether a tool that lifted is still at work on lines.
    pub(crate) fn is_sweeping(&self) -> bool {
        (self.docs.iter())
            .filter_map(|doc| doc.endless.as_ref())
            .any(|plane| !plane.sweeping.is_empty())
    }

    /// Whatever changes the document next finds done what a tool that
    /// lifted went over.
    pub(crate) fn finish_sweeping(&mut self, cx: &mut AppletContext<'_>) {
        for doc in &mut self.docs {
            let Some(plane) = doc.endless.as_mut() else {
                continue;
            };
            while let Some(mut sweep) = plane.sweeping.pop_front() {
                let began = Instant::now();
                while !sweep.go_on(plane, &mut cx.world.arena, &|| false)
                    && began.elapsed() < LONGEST
                {
                    // A worker lets go of the lines as soon as it can.
                    plane.follow(&cx.world.arena, doc.picture);
                    std::thread::yield_now();
                }
                sweep.settle(plane, &mut cx.world.arena);
                Self::endless_swept(sweep, cx);
            }
        }
    }
}
