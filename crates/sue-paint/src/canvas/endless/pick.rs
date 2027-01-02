//! Lines of an endless canvas in the hand: picked with the Object tool,
//! moved, made larger or smaller, turned, deleted, copied and pasted.
//!
//! What is dragged is a small canvas of its own that holds only the picked
//! lines ([`World::alone`]). It is painted and shown as any other, in a
//! view that is moved with the pointer, so it costs the same whatever is
//! dragged, and it is as sharp at any size. The canvas under it leaves the
//! lines out meanwhile ([`World::lift`]); the document hears of it once,
//! when the pointer lifts.

use std::collections::HashSet;
use std::sync::Arc;

use egui::{Modifiers, Painter, Pos2, Rect, Shape, Stroke, pos2};
use sue_core::{Arena, EntityId, JobHandle};
use sue_model::picture::LayerStyle;
use sue_picture::endless::pick::{Motion, Numbers, Placed, number, read, replace, thinner};
use sue_picture::endless::{Cell, Change, Extent, Line, World};
use sue_platform::TextureUpload;
use sue_wm::{AppletContext, Theme};

use super::place::SIZE;
use super::restyle::Restyling;
use super::tiles::{Look, Shared, Tiles, let_go, pool};
use super::{Place, Plane};
use crate::canvas::marks;
use crate::doc::Edit;
use crate::studio::{Gesture, SuePaint};
use crate::transform_ui::{
    FrameGrip, FrameOf, Hovered, constrained, frame_cursor, frame_grip, grip_points, scale_ratio,
    stalk_of,
};

/// How near a line a press has to be, in points of the screen.
const REACH: f64 = 8.0;

/// How far the pointer goes, in points, before a press is a drag.
const STILL: f32 = 3.0;

/// The most lines whose middles are traced over the picture.
const TRACED: usize = 200;

/// Of more lines than this no one is looked at to tell which tiles they
/// are on.
const MANY: usize = 256;

/// Where picked lines are now: turned by `turn` degrees and `scale` times
/// as large about the point `from`, which went to `to` (in units of
/// `cell`).
#[derive(Clone, Debug, PartialEq)]
struct Turned {
    cell: Cell,
    from: [f64; 2],
    to: [f64; 2],
    scale: f64,
    turn: f64,
}

impl Turned {
    fn still(cell: Cell, at: [f64; 2]) -> Self {
        Self {
            cell,
            from: at,
            to: at,
            scale: 1.0,
            turn: 0.0,
        }
    }

    /// The same in units of `cell`, when that is not too far off.
    fn within(&self, cell: &Cell) -> Option<Self> {
        let map = self.cell.map(cell)?;
        Some(Self {
            cell: cell.clone(),
            from: map.at(self.from),
            to: map.at(self.to),
            ..*self
        })
    }

    /// Where a unit to the right and one down go.
    fn ways(&self) -> [[f64; 2]; 2] {
        let (sin, cos) = match self.turn {
            0.0 => (0.0, 1.0),
            turn => turn.to_radians().sin_cos(),
        };
        let s = self.scale;
        [[cos * s, sin * s], [-sin * s, cos * s]]
    }

    fn at(&self, at: [f64; 2]) -> [f64; 2] {
        let [right, down] = self.ways();
        let by = [at[0] - self.from[0], at[1] - self.from[1]];
        [0, 1].map(|axis| self.to[axis] + right[axis] * by[0] + down[axis] * by[1])
    }

    fn motion(&self) -> Option<Motion> {
        Motion::new((&self.cell, self.from), (&self.cell, self.to), self.ways())
    }

    /// Where the view `place` has to be for a canvas that holds the lines
    /// as they were, so that they show where they are now.
    fn place(&self, place: &Place, viewport: Rect) -> Option<Place> {
        let now = self.within(&place.cell)?;
        let point = |at: [f64; 2]| pos2(at[0] as f32, at[1] as f32);
        let mut view = place.view;
        let to = view.to_screen(viewport, SIZE, point(now.to));
        view.zoom *= now.scale as f32;
        // Seen mirrored, a turn goes the other way round.
        let turn = now.turn as f32;
        view.rotation += if view.flip_h == view.flip_v {
            turn
        } else {
            -turn
        };
        view.pan += to - view.to_screen(viewport, SIZE, point(now.from));
        let mut out = Place {
            cell: place.cell.clone(),
            view,
        };
        out.settle(viewport);
        Some(out)
    }
}

/// The lines of one layer that are picked.
#[derive(Debug)]
pub(crate) struct Pick {
    pub(super) layer: EntityId,
    pub(super) numbers: Numbers,
    /// The state of the layer they were read at.
    stamp: u64,
    pub(super) lines: Arc<Vec<Placed>>,
    extent: Extent,
    /// How many of them lay something down.
    pub(super) count: usize,
    /// They alone, as they are to look, and how that is painted.
    pub(super) alone: Arc<Shared>,
    pub(super) tiles: Tiles,
    /// The state of `alone`, which goes up when they look otherwise.
    pub(super) look: u64,
    pub(super) style: LayerStyle,
    turned: Turned,
    /// They show on their own in the place of what the canvas shows of
    /// them.
    pub(super) up: bool,
    /// The canvas leaves them out.
    out: bool,
}

/// What a worker read of picked lines.
#[derive(Debug)]
pub(super) struct Read {
    layer: EntityId,
    numbers: Numbers,
    stamp: u64,
    lines: Vec<Placed>,
    alone: World,
    style: LayerStyle,
}

/// Which lines are to be picked.
#[derive(Debug)]
enum Which {
    /// These and the eraser lines that belong to them.
    These(Vec<i64>),
    /// The one that is within so many units of a place in the cell. With
    /// others already picked it comes to them, or goes from them.
    At(Cell, [f64; 2], f64),
    /// Those the way goes round, in units of the cell.
    Around(Cell, Vec<[f64; 2]>),
    All,
    /// These as they are now.
    Again,
}

/// Picked lines and what is still being read of them.
#[derive(Debug, Default)]
pub(crate) struct Picked {
    pub(super) pick: Option<Box<Pick>>,
    pub(super) reading: Option<JobHandle<Read>>,
    /// All of this layer are to be picked, as soon as the last line drawn
    /// is known too.
    all: Option<EntityId>,
    /// What Tool Property asks of them.
    pub(super) restyling: Restyling,
}

impl Picked {
    /// `pick` in the place of what was picked. Those lines may be the last
    /// of their kind, and many: a worker frees them.
    fn pick(&mut self, pick: Option<Box<Pick>>) {
        let same = match (&self.pick, &pick) {
            (Some(was), Some(is)) => was.layer == is.layer && was.numbers == is.numbers,
            _ => false,
        };
        self.restyling.read(same);
        if let Some(was) = std::mem::replace(&mut self.pick, pick) {
            let_go(was);
        }
    }

    /// The lines of `layer` that are picked.
    fn numbers(&self, layer: EntityId) -> Option<Numbers> {
        let pick = self.pick.as_ref().filter(|pick| pick.layer == layer)?;
        Some(Arc::clone(&pick.numbers))
    }

    fn stop_reading(&mut self) {
        self.all = None;
        if let Some(reading) = self.reading.take() {
            reading.cancel();
        }
    }
}

/// A drag of what is picked.
#[derive(Debug)]
pub(crate) struct Hold {
    grip: FrameGrip,
    pressed: Pos2,
    /// The pointer now, and where it was pressed in units of `cell`.
    last: Pos2,
    start: [f64; 2],
    cell: Cell,
    /// Where the lines were as it began.
    base: Turned,
    moved: bool,
}

/// Lines that were copied.
#[derive(Clone, Debug)]
pub(crate) struct Clip {
    lines: Arc<Vec<Placed>>,
    turned: Turned,
    /// The middle of them, in units of the same cell.
    middle: [f64; 2],
    /// Where a unit of that cell to the right and one down went on the
    /// screen.
    seen: [[f64; 2]; 2],
}

/// Where a unit to the right and one down go on the screen in `place`.
fn ways_of(place: &Place) -> [[f64; 2]; 2] {
    let view = &place.view;
    let zoom = f64::from(view.zoom);
    let (sin, cos) = f64::from(view.rotation).to_radians().sin_cos();
    let side = |flip: bool| if flip { -zoom } else { zoom };
    let (x, y) = (side(view.flip_h), side(view.flip_v));
    [[cos * x, sin * x], [-sin * y, cos * y]]
}

impl Read {
    fn of(world: &World, layer: EntityId, which: Which, add: Option<Numbers>) -> Option<Self> {
        let mut numbers = add.map_or_else(Default::default, |known| (*known).clone());
        match which {
            Which::These(these) => numbers.extend(these),
            Which::At(cell, at, radius) => {
                if let Some(line) = world.line_at(layer, &cell, at, radius) {
                    let known = numbers.contains(&line);
                    let mut all = HashSet::from([line]);
                    world.whole_strokes(layer, &mut all);
                    if known {
                        numbers.retain(|number| !all.contains(number));
                    } else {
                        numbers.extend(all);
                    }
                }
            }
            Which::Around(cell, path) => numbers.extend(world.lines_around(layer, &cell, &path)),
            Which::All => numbers = world.all_lines(layer),
            Which::Again => {}
        }
        world.add_erasers(layer, &mut numbers);
        let lines = world.numbered(layer, &numbers);
        let style = world.layer_style(layer)?;
        Some(Self {
            layer,
            numbers: Arc::new(lines.iter().map(|(_, line)| line.order).collect()),
            stamp: world.layer_stamp(layer)?,
            alone: World::alone(&lines, style),
            lines,
            style,
        })
    }

    /// `None` when there is nothing to be seen of them.
    fn picked(self) -> Option<Box<Pick>> {
        let extent = self.alone.extent()?;
        let [left, top, right, bottom] = extent.rect;
        let middle = [(left + right) * 0.5, (top + bottom) * 0.5];
        let alone = Shared::default();
        if let Ok(mut world) = alone.world.write() {
            *world = self.alone;
        }
        Some(Box::new(Pick {
            layer: self.layer,
            numbers: self.numbers,
            stamp: self.stamp,
            count: (self.lines.iter())
                .filter(|(_, line)| !line.kind.erases())
                .count(),
            look: 1,
            style: self.style,
            lines: Arc::new(self.lines),
            turned: Turned::still(extent.cell.clone(), middle),
            extent,
            alone: Arc::new(alone),
            tiles: Tiles::default(),
            up: false,
            out: false,
        }))
    }
}

impl Pick {
    /// The corners of the box around the lines as they are now, in units
    /// of `cell`.
    fn quad(&self, cell: &Cell) -> Option<[[f64; 2]; 4]> {
        let now = self.turned.within(cell)?;
        let [left, top, right, bottom] = self.extent.within(cell);
        Some([[left, top], [right, top], [right, bottom], [left, bottom]].map(|at| now.at(at)))
    }

    /// The same on the screen.
    fn shown(&self, place: &Place, viewport: Rect) -> Option<[Pos2; 4]> {
        let quad = self.quad(&place.cell)?;
        Some(quad.map(|at| {
            let [x, y] = at.map(|v| v.clamp(-1e7, 1e7) as f32);
            place.view.to_screen(viewport, SIZE, pos2(x, y))
        }))
    }

    /// What a press at `pos` takes hold of: a handle or the inside of the
    /// box.
    fn grip(&self, place: &Place, viewport: Rect, pos: Pos2, reach: f32) -> Option<FrameGrip> {
        let quad = self.shown(place, viewport)?;
        let (_, stalk) = stalk_of(&quad, marks::STALK);
        let grip = frame_grip(&quad, stalk, pos, false, reach);
        let points = quad.map(|at| [at.x, at.y]);
        (grip != FrameGrip::Inside || crate::camera::inside(&points, [pos.x, pos.y]))
            .then_some(grip)
    }
}

impl Hold {
    /// Where the lines go with the pointer at `at` (in units of its
    /// cell), the box around them having been `quad`.
    fn turned(&self, quad: [[f64; 2]; 4], at: [f64; 2], modifiers: Modifiers) -> Turned {
        let by = [at[0] - self.start[0], at[1] - self.start[1]];
        let mut now = self.base.clone();
        let quad = quad.map(|at| at.map(|v| v as f32));
        match self.grip {
            FrameGrip::Inside | FrameGrip::Centre => {
                let by = if modifiers.shift {
                    constrained(by.map(|v| v as f32), true).map(f64::from)
                } else {
                    by
                };
                now.to = [now.to[0] + by[0], now.to[1] + by[1]];
            }
            FrameGrip::Turn => {
                let about = crate::transform::middle(&quad);
                let step = if modifiers.shift {
                    15_f32.to_radians()
                } else {
                    0.0
                };
                let [start, at] = [self.start, at].map(|at| at.map(|v| v as f32));
                let turn = f64::from(crate::transform::drag_angle(about, start, at, step));
                let (sin, cos) = turn.sin_cos();
                let about = about.map(f64::from);
                let arm = [now.to[0] - about[0], now.to[1] - about[1]];
                now.to = [
                    about[0] + cos * arm[0] - sin * arm[1],
                    about[1] + sin * arm[0] + cos * arm[1],
                ];
                now.turn = (now.turn + turn.to_degrees()).rem_euclid(360.0);
            }
            FrameGrip::Corner(_) | FrameGrip::Edge(_) => {
                let Some((held, anchor)) = grip_points(&quad, self.grip, modifiers.alt) else {
                    return now;
                };
                let to = [0, 1].map(|axis| held[axis] + by[axis] as f32);
                let ratio = f64::from(scale_ratio(anchor, held, to));
                let anchor = anchor.map(f64::from);
                now.scale *= ratio;
                now.to = [0, 1].map(|axis| anchor[axis] + (now.to[axis] - anchor[axis]) * ratio);
            }
        }
        now
    }
}

impl Plane {
    /// Asks a worker for the lines of `layer` that are to be picked, with
    /// those of `add`.
    fn read_pick(&mut self, layer: EntityId, which: Which, add: Option<Numbers>) {
        self.picked.stop_reading();
        let shared = Arc::clone(&self.shared);
        self.picked.reading = Some(pool().spawn("Endless canvas", move |_| {
            shared
                .look(|world| Read::of(world, layer, which, add))
                .ok_or_else(String::new)
        }));
    }

    /// Takes in what was read, when that is done.
    fn take_pick(&mut self) {
        if self.picked.pick.as_ref().is_some_and(|pick| pick.up) {
            // Not before what is there has come down.
            return;
        }
        let Some(reading) = self.picked.reading.as_mut() else {
            return;
        };
        let read = reading.try_take();
        if read.is_some() {
            self.picked.reading = None;
        }
        if let Some(read) = read {
            self.picked.pick(read.ok().and_then(Read::picked));
        }
    }

    /// Takes the picked lines out of what the canvas shows, or puts them
    /// back; `false` when that has to wait for a worker.
    fn lift(&mut self, out: bool) -> bool {
        let Some(pick) = self.picked.pick.as_mut().filter(|pick| pick.out != out) else {
            return true;
        };
        self.shared
            .wanted
            .store(true, std::sync::atomic::Ordering::Relaxed);
        let Ok(mut world) = self.shared.world.try_write() else {
            return false;
        };
        self.shared
            .wanted
            .store(false, std::sync::atomic::Ordering::Relaxed);
        pick.out = out;
        // As the document has them, which a drag may have changed twice
        // since they were read.
        let few = pick.numbers.len() <= MANY;
        let change = Change {
            all: !few,
            lines: if few {
                world.numbered(pick.layer, &pick.numbers)
            } else {
                Vec::new()
            },
            ..Change::default()
        };
        world.lift(out.then(|| (pick.layer, Arc::clone(&pick.numbers))));
        let stamp = world.stamp();
        drop(world);
        // The document is as it was.
        let saved = self.marked == self.stamp;
        self.learn(&change, stamp);
        if saved {
            self.marked = stamp;
        }
        true
    }

    /// Keeps the picked lines in step with the document: `whole` when it is
    /// known as it is now, `held` while they are dragged or being put down.
    /// `true` when there is more to come.
    fn follow_pick(&mut self, whole: bool, held: bool) -> bool {
        self.take_pick();
        if let Some(layer) = self.picked.all {
            if whole {
                self.read_pick(layer, Which::All, None);
            }
            return true;
        }
        let Some(pick) = self.picked.pick.as_ref() else {
            return self.picked.reading.is_some();
        };
        let (layer, numbers) = (pick.layer, Arc::clone(&pick.numbers));
        if held {
            // The canvas lets go of them once they show on their own.
            if pick.up && !pick.out && pick.tiles.is_fresh() {
                self.lift(true);
            }
            return true;
        }
        if !whole {
            return true;
        }
        if pick.up {
            if pick.out {
                self.lift(false);
            } else if self.tiles.is_fresh() {
                if let Some(pick) = self.picked.pick.as_mut() {
                    pick.up = false;
                }
                if self.picked.reading.is_none() {
                    self.read_pick(layer, Which::Again, Some(numbers));
                }
            }
            return true;
        }
        let stamp = self
            .shared
            .world
            .try_read()
            .ok()
            .map(|world| world.layer_stamp(layer));
        if self.picked.reading.is_none() && stamp.is_some_and(|now| now != Some(pick.stamp)) {
            self.read_pick(layer, Which::Again, Some(numbers));
        }
        self.picked.reading.is_some()
    }
}

impl Plane {
    /// Whether the picked lines are known as the document has them.
    pub(super) fn pick_is_as_it_is(&self) -> bool {
        self.picked.pick.as_deref().is_some_and(|pick| {
            let world = self.shared.world.try_read().ok();
            world.is_some_and(|world| world.layer_stamp(pick.layer) == Some(pick.stamp))
        })
    }
}

impl SuePaint {
    fn endless_picked(&self) -> Option<&Pick> {
        self.doc()?.endless.as_ref()?.picked.pick.as_deref()
    }

    /// Whether the Object tool is in hand, whose box shows.
    fn endless_picks(&self) -> bool {
        let sub = self.toolbox.current();
        sub.tool == crate::tools::Tool::Operation && sub.mode == 0
    }

    /// Whether lines are picked, with the tool in hand that they show with.
    pub(crate) fn endless_has_pick(&self) -> bool {
        self.endless_picked().is_some_and(|pick| {
            self.endless_picks() && self.doc().is_some_and(|doc| doc.layer == Some(pick.layer))
        })
    }

    /// Picks nothing any more. What is being put down gets there.
    pub(crate) fn endless_unpick(&mut self) {
        let Some(plane) = self.doc_mut().and_then(|doc| doc.endless.as_mut()) else {
            return;
        };
        match &plane.picked.pick {
            Some(pick) if pick.up => {
                let layer = pick.layer;
                // Nothing in its place, once it is there.
                plane.read_pick(layer, Which::Again, None);
            }
            _ => {
                plane.picked.stop_reading();
                plane.picked.pick(None);
            }
        }
    }

    /// The Object tool pressed: a handle or the inside of the box takes
    /// hold of what is picked; from anywhere else a way is drawn round
    /// lines, and one that goes nowhere is a click. So a drag never takes
    /// along the sky that everything else is drawn on.
    pub(in crate::canvas) fn endless_object_press(
        &mut self,
        pos: Pos2,
        modifiers: Modifiers,
        viewport: Rect,
        cx: &mut AppletContext<'_>,
    ) {
        let Some(layer) = self.endless_target(cx) else {
            return;
        };
        let Some(place) = self.endless_place() else {
            return;
        };
        let reach = self.grab_reach;
        let at = place.view.to_picture(viewport, SIZE, pos);
        let Some(plane) = self.doc_mut().and_then(|doc| doc.endless.as_mut()) else {
            return;
        };
        if let Some(pick) = (plane.picked.pick.as_deref()).filter(|pick| pick.layer == layer)
            && let Some(grip) = pick.grip(&place, viewport, pos, reach)
            && !(modifiers.shift && grip == FrameGrip::Inside)
            && let Some(base) = pick.turned.within(&place.cell)
        {
            // It stays what it is while it is held.
            plane.picked.stop_reading();
            self.gesture = Some(Gesture::EndlessHold(Box::new(Hold {
                grip,
                pressed: pos,
                last: pos,
                start: [at.x, at.y].map(f64::from),
                cell: place.cell,
                base,
                moved: false,
            })));
            return;
        }
        self.line_loop_press(layer, [at.x, at.y], [0, 0], modifiers.shift);
    }

    /// A way was drawn round lines of `layer` (in units of the cell the
    /// view is over): they are picked, with `add` those that were picked
    /// before too.
    pub(in crate::canvas) fn endless_loop(
        &mut self,
        layer: EntityId,
        path: &[[f32; 2]],
        add: bool,
    ) {
        let (Some(place), Some(&first)) = (self.endless_place(), path.first()) else {
            return;
        };
        let far = |at: &[f32; 2]| (at[0] - first[0]).hypot(at[1] - first[1]) * place.view.zoom;
        if path.iter().all(|at| far(at) <= STILL) {
            self.endless_click(layer, &place.cell, first.map(f64::from), add);
            return;
        }
        if !add {
            self.endless_unpick();
        }
        let Some(plane) = self.doc_mut().and_then(|doc| doc.endless.as_mut()) else {
            return;
        };
        let path = path.iter().map(|at| at.map(f64::from)).collect();
        let known = plane.picked.numbers(layer).filter(|_| add);
        plane.read_pick(layer, Which::Around(place.cell, path), known);
    }

    /// A click at `at` of `cell`: only the line there is picked, or none;
    /// with `add` it comes to what is picked, or goes from it.
    fn endless_click(&mut self, layer: EntityId, cell: &Cell, at: [f64; 2], add: bool) {
        let Some(doc) = self.doc_mut() else {
            return;
        };
        let radius = REACH / f64::from(doc.view.zoom);
        if let Some(plane) = doc.endless.as_mut() {
            let known = plane.picked.numbers(layer).filter(|_| add);
            plane.read_pick(layer, Which::At(cell.clone(), at, radius), known);
        }
    }

    /// Picks every line of the layer in hand, with the tool they show with.
    pub(crate) fn endless_pick_all(&mut self) {
        let Some(layer) = self.doc().and_then(|doc| doc.layer) else {
            return;
        };
        if let Some(plane) = self.doc_mut().and_then(|doc| doc.endless.as_mut()) {
            plane.picked.stop_reading();
            plane.picked.all = Some(layer);
        }
        crate::commands::select::take_up_object(self);
    }

    /// The drag of what is picked went on to `pos`.
    pub(in crate::canvas) fn endless_hold_drag(&mut self, pos: Pos2, viewport: Rect) {
        let modifiers = self.modifiers;
        let Some(place) = self.endless_place() else {
            return;
        };
        let (Some(Gesture::EndlessHold(hold)), Some(plane)) = (
            self.gesture.as_mut(),
            self.docs
                .get_mut(self.active)
                .and_then(|doc| doc.endless.as_mut()),
        ) else {
            return;
        };
        hold.last = pos;
        hold.moved |= pos.distance(hold.pressed) > STILL;
        if !hold.moved {
            return;
        }
        let Some(pick) = plane.picked.pick.as_mut() else {
            return;
        };
        let at = place.view.to_picture(viewport, SIZE, pos);
        let Some(map) = place.cell.map(&hold.cell) else {
            return;
        };
        let at = map.at([at.x, at.y].map(f64::from));
        pick.turned = hold.base.clone();
        let Some(quad) = pick.quad(&hold.cell) else {
            return;
        };
        pick.turned = hold.turned(quad, at, modifiers);
        pick.up = true;
        let scale = pick.turned.scale;
        if !self.line_thicken && matches!(hold.grip, FrameGrip::Corner(_) | FrameGrip::Edge(_)) {
            self.endless_show_thinner(scale);
        }
    }

    /// It lifted: what was dragged is put down, as one step.
    pub(in crate::canvas) fn endless_hold_release(
        &mut self,
        hold: &Hold,
        cx: &mut AppletContext<'_>,
    ) {
        if !hold.moved {
            if hold.grip == FrameGrip::Inside
                && let Some(layer) = self.endless_target(cx)
            {
                self.endless_click(layer, &hold.cell, hold.start, false);
            }
            return;
        }
        let Some(pick) = self.endless_picked() else {
            return;
        };
        if hold.base == pick.turned {
            return;
        }
        let Some(motion) = pick.turned.motion() else {
            return;
        };
        let (layer, numbers, lines) = (
            pick.layer,
            Arc::clone(&pick.numbers),
            Arc::clone(&pick.lines),
        );
        // As thick as before, if it is to be.
        let thin = (!self.line_thicken).then_some(pick.turned.scale);
        let label = match hold.grip {
            FrameGrip::Inside | FrameGrip::Centre => tr!("move-lines"),
            _ => tr!("transform-lines"),
        };
        self.later(cx, &label.clone(), true, move |arena, _| {
            let moved: Vec<(Cell, Line)> = lines
                .iter()
                .map(|(home, line)| motion.line(home, line))
                .map(|(home, line)| match thin {
                    Some(by) => (home, thinner(&line, by)),
                    None => (home, line),
                })
                .collect();
            if !moved.iter().all(|(_, line)| line.is_whole()) {
                return Err(tr!("endless-too-large"));
            }
            let edit = replace(arena, Edit::new(label.clone()), layer, &numbers, &moved);
            Ok(Self::kept(Some(edit), label.clone()))
        });
    }

    /// The drag was given up: the lines go back.
    pub(in crate::canvas) fn endless_hold_cancel(&mut self, hold: &Hold) {
        if let Some(pick) = self
            .doc_mut()
            .and_then(|doc| doc.endless.as_mut())
            .and_then(|plane| plane.picked.pick.as_mut())
        {
            pick.turned = hold.base.clone();
        }
        self.endless_shown_no_more();
    }

    /// Every frame, once the document was looked at: see
    /// [`Plane::follow_pick`]. `true` when there is more to come.
    pub(super) fn endless_pick_frame(&mut self, arena: &Arena, whole: bool) -> bool {
        let held = matches!(self.gesture, Some(Gesture::EndlessHold(_))) || self.has_later();
        let Some(plane) = self.doc_mut().and_then(|doc| doc.endless.as_mut()) else {
            return false;
        };
        let held = held || plane.picked.restyling.shows;
        let gone = |pick: &Pick| arena.get_by_id(pick.layer).is_err();
        if plane.picked.pick.as_deref().is_some_and(gone) {
            plane.lift(false);
            plane.picked.stop_reading();
            plane.picked.pick(None);
        }
        plane.follow_pick(whole, held)
    }

    /// Deletes the picked lines, as one step.
    pub(crate) fn endless_delete(&mut self, label: String, cx: &mut AppletContext<'_>) {
        if !self.endless_has_pick() || self.endless_target(cx).is_none() {
            return;
        }
        let Some(pick) = self.endless_picked() else {
            return;
        };
        let (layer, numbers) = (pick.layer, Arc::clone(&pick.numbers));
        self.endless_unpick();
        self.later(cx, &label.clone(), true, move |arena, _| {
            let edit = replace(arena, Edit::new(label.clone()), layer, &numbers, &[]);
            Ok(Self::kept(Some(edit), label.clone()))
        });
    }

    /// Mirrors the picked lines about the middle of the box around them,
    /// left to right, top to bottom or both, as one step.
    pub(crate) fn endless_flip(
        &mut self,
        horizontal: bool,
        vertical: bool,
        cx: &mut AppletContext<'_>,
    ) {
        if !self.endless_has_pick() || self.endless_target(cx).is_none() {
            return;
        }
        let Some(pick) = self.endless_picked() else {
            return;
        };
        let (layer, numbers, style) = (pick.layer, Arc::clone(&pick.numbers), pick.style);
        let way = |flip: bool| if flip { -1.0 } else { 1.0 };
        let ways = [[way(horizontal), 0.0], [0.0, way(vertical)]];
        let label = tr!("transform-lines");
        self.later(cx, &label.clone(), true, move |arena, _| {
            // As they are by now: a key pressed twice is quicker than the
            // pick is read again.
            let lines = read(arena, layer, &numbers);
            let motion = World::alone(&lines, style).extent().and_then(|extent| {
                let [left, top, right, bottom] = extent.rect;
                let middle = [(left + right) * 0.5, (top + bottom) * 0.5];
                let middle = (&extent.cell, middle);
                Motion::new(middle, middle, ways)
            });
            let edit = motion.map(|motion| {
                let gone: Vec<(Cell, Line)> = (lines.iter())
                    .map(|(home, line)| motion.line(home, line))
                    .collect();
                replace(arena, Edit::new(label.clone()), layer, &numbers, &gone)
            });
            Ok(Self::kept(edit, label.clone()))
        });
    }

    /// Copies the picked lines; `false` when there are none.
    pub(crate) fn endless_copy(&mut self) -> bool {
        let Some(place) = self.endless_place().filter(|_| self.endless_has_pick()) else {
            return false;
        };
        let clip = self.endless_picked().and_then(|pick| {
            let [a, _, c, _] = pick.quad(&place.cell)?;
            Some(Clip {
                lines: Arc::clone(&pick.lines),
                turned: pick.turned.within(&place.cell)?,
                middle: [(a[0] + c[0]) * 0.5, (a[1] + c[1]) * 0.5],
                seen: ways_of(&place),
            })
        });
        let there = clip.is_some();
        if there {
            self.endless_clip = clip;
        }
        there
    }

    /// Lays what was copied down in the middle of the view, as large on
    /// the screen as it was when it was copied, on the layer in hand. What
    /// was rubbed out of it would be rubbed out of what lies under it too,
    /// so with such lines it goes on a layer of its own. So it does where
    /// the layer in hand keeps pixels: they stay lines.
    pub(crate) fn endless_paste(&mut self, cx: &mut AppletContext<'_>) {
        let (Some(clip), Some(place)) = (self.endless_clip.clone(), self.endless_place()) else {
            return;
        };
        let Some(target) = self.endless_target(cx) else {
            return;
        };
        let viewport = self.viewport;
        let middle = place.view.to_picture(viewport, SIZE, viewport.center());
        let middle = [middle.x, middle.y].map(f64::from);
        // From units of the one view by way of the screen to the other's.
        let [[a, c], [b, d]] = ways_of(&place);
        let turned = a * d - b * c;
        let back = |[x, y]: [f64; 2]| [(d * x - b * y) / turned, (a * y - c * x) / turned];
        let [right, down] = clip.seen;
        let go = |[x, y]: [f64; 2]| back([right[0] * x + down[0] * y, right[1] * x + down[1] * y]);
        let from = &clip.turned;
        let off = go([from.to[0] - clip.middle[0], from.to[1] - clip.middle[1]]);
        let motion = Motion::new(
            (&from.cell, from.from),
            (&place.cell, [middle[0] + off[0], middle[1] + off[1]]),
            from.ways().map(go),
        );
        let (Some(motion), Some(picture)) = (motion, self.picture()) else {
            return;
        };
        let alone = self.endless_raster(&cx.world.arena)
            || clip.lines.iter().any(|(_, line)| line.kind.erases());
        let next = self
            .doc()
            .and_then(|doc| doc.endless.as_ref())
            .map_or(1, |plane| plane.next(target));
        let label = tr!("pasted");
        self.later(cx, &label.clone(), true, move |arena, _| {
            let first = if alone { Line::ROOM } else { next };
            let mut laid: Vec<(Cell, Line)> = (clip.lines.iter())
                .map(|(home, line)| motion.line(home, line))
                .collect();
            number(&mut laid, first);
            if !laid.iter().all(|(_, line)| line.is_whole()) {
                return Err(tr!("endless-too-large"));
            }
            let edit = Edit::new(label.clone());
            let (edit, layer) = if alone {
                let name = crate::doc::new_layer_name(arena, picture);
                let (new, layer) =
                    crate::doc::add_raster_layer(arena, picture, Some(target), name, None)?;
                (edit.then(new), layer)
            } else {
                (edit, target)
            };
            let edit = replace(arena, edit, layer, &std::collections::HashSet::new(), &laid);
            let numbers = laid.iter().map(|(_, line)| line.order).collect();
            Ok(Box::new(
                move |paint: &mut Self, cx: &mut AppletContext<'_>| {
                    if Self::apply(cx, edit) {
                        paint.endless_pasted(layer, numbers, cx);
                    }
                },
            ))
        });
    }

    /// The lines `numbers` came onto `layer`: they are picked.
    fn endless_pasted(&mut self, layer: EntityId, numbers: Vec<i64>, cx: &mut AppletContext<'_>) {
        if let Some(doc) = self.doc_mut() {
            doc.layer = Some(layer);
        }
        crate::commands::select::take_up_object(self);
        let Some(picture) = self.picture() else {
            return;
        };
        if let Some(plane) = self.doc_mut().and_then(|doc| doc.endless.as_mut()) {
            if let Some(last) = numbers.last() {
                plane.given.insert(layer, *last);
            }
            // As far as there is time; the rest comes with the next frames.
            plane.follow(&cx.world.arena, picture);
            plane.read_pick(layer, Which::These(numbers), None);
        }
    }

    /// The handle under the pointer, to light, and the cursor there.
    pub(in crate::canvas) fn endless_hover(
        &self,
        pos: Pos2,
        viewport: Rect,
    ) -> Option<(Option<Hovered>, egui::CursorIcon)> {
        let place = self.endless_place()?;
        let pick = self.endless_picked().filter(|_| self.endless_has_pick())?;
        let grip = pick.grip(&place, viewport, pos, self.grab_reach)?;
        let quad = pick.shown(&place, viewport)?;
        let lit = (grip != FrameGrip::Inside).then_some(Hovered::Frame(FrameOf::Picked, grip));
        Some((lit, frame_cursor(&quad, grip)))
    }

    /// Shows what is picked: on its own while it is dragged, and its box.
    /// `true` when there is more to come.
    pub(super) fn endless_show_pick(
        &mut self,
        painter: &Painter,
        viewport: Rect,
        cover: f32,
        textures: &mut dyn TextureUpload,
        theme: &Theme,
    ) -> bool {
        let shows = self.endless_has_pick();
        let lit = match &self.gesture {
            Some(Gesture::EndlessHold(hold)) => Some(hold.grip),
            _ => self.hovered_grip(FrameOf::Picked),
        };
        let Some(place) = self.endless_place() else {
            return false;
        };
        let Some(plane) = self.doc_mut().and_then(|doc| doc.endless.as_mut()) else {
            return false;
        };
        let pixels_per_point = plane.pixels_per_point;
        let busy = plane.tiles.is_busy();
        let Some(pick) = plane.picked.pick.as_deref_mut() else {
            return false;
        };
        let mut more = false;
        // Painted before it is needed, so a drag begins at once.
        if (pick.up || shows && !busy)
            && let Some(there) = pick.turned.place(&place, viewport)
        {
            let look = Look::new(&there, viewport, pixels_per_point);
            let level = look.level();
            more = pick
                .tiles
                .work(&look, level, None, &pick.alone, pick.look)
                .is_some();
            if pick.up {
                let (shapes, late) = pick.tiles.draw_tiles(&look, cover, textures);
                painter.extend(shapes);
                more |= late;
            }
        }
        if shows && let Some(quad) = pick.shown(&place, viewport) {
            pick.trace(painter, &place, viewport, theme);
            frame(painter, &quad, lit, theme);
        }
        more
    }
}

impl Pick {
    /// A hairline along the middle of each line, so that one sees which
    /// ones are picked.
    fn trace(&self, painter: &Painter, place: &Place, viewport: Rect, theme: &Theme) {
        if self.lines.len() > TRACED {
            return;
        }
        let Some(now) = self.turned.within(&place.cell) else {
            return;
        };
        let light = Stroke::new(theme.border_width, theme.border_active);
        for (home, line) in self.lines.iter().filter(|(_, line)| !line.kind.erases()) {
            let Some(map) = home.map(&place.cell) else {
                continue;
            };
            let mut points: Vec<Pos2> = Vec::new();
            for knot in line.flattened() {
                let [x, y] = now.at(map.at(knot.at)).map(|v| v.clamp(-1e7, 1e7) as f32);
                let at = place.view.to_screen(viewport, SIZE, pos2(x, y));
                if points.last().is_none_or(|last| last.distance(at) >= 1.0) {
                    points.push(at);
                }
            }
            if points.len() > 1 && viewport.intersects(Rect::from_points(&points)) {
                painter.add(Shape::line(points, light));
            }
        }
    }
}

/// The box `quad` with its handles, the one that is `lit` as held.
fn frame(painter: &Painter, quad: &[Pos2; 4], lit: Option<FrameGrip>, theme: &Theme) {
    marks::guide(painter, quad.to_vec(), true, theme);
    let (from, stalk) = stalk_of(quad, marks::STALK);
    marks::stalk(painter, from, stalk, lit == Some(FrameGrip::Turn), theme);
    crate::launchers::note_mark(painter.ctx(), "endless.stalk", stalk);
    for at in 0..4 {
        let (a, b) = (quad[at], quad[(at + 1) % 4]);
        marks::handle(painter, a, lit == Some(FrameGrip::Corner(at)), theme);
        crate::launchers::note_mark(painter.ctx(), &format!("endless.corner.{at}"), a);
        let middle = a + (b - a) * 0.5;
        // A small box has no room for more than its corners.
        if a.distance(b) > marks::STALK {
            marks::handle(painter, middle, lit == Some(FrameGrip::Edge(at)), theme);
        }
    }
}
