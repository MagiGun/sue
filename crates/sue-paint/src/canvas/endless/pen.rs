//! Drawing on an endless canvas.
//!
//! The brush engine's own input side turns the pen's samples into the
//! points of a line, as on any layer: the stabilizer, the pressure
//! curves, the starting and ending. What is kept is the line, not dabs:
//! each point's size is its width there, and the color, the opacity and
//! the hardness come along. A brush is as large on the screen as it says,
//! whatever the zoom.
//!
//! The view may move, turn and zoom while a line is drawn: the brush stays
//! as large on the screen as it is, and what was drawn goes with the
//! canvas. So one line can go through any depth. It is kept in parts then,
//! each in a cell of about the level it was drawn at, which are one line
//! to whoever looks (see [`Line::part`]) and one step to undo.

use std::collections::VecDeque;

use egui::{Pos2, Rect};
use sue_brush::input::{Carry, Device, Kind as Phase, Pipeline, Sample, Settings, StrokePoint};
use sue_core::{Arena, EntityId, ReversibleTransaction};
use sue_model::BrushPreset;
use sue_model::brush::{BrushRegistry, param};
use sue_picture::endless::live::Live;
use sue_picture::endless::{Cell, Kind, Knot, Line, fitted, store};
use sue_platform::stylus::{PenKind, PenSample, PenSource};
use sue_wm::{AppletContext, ArenaEdit};

use super::Plane;
use super::place::{Lay, Matrix, is_still, put, share};
use crate::canvas::engine::{
    Correct, brush_of, contact_end, corrected_as, stopped_before_lift, stream_device,
};
use crate::doc::Edit;
use crate::studio::{Gesture, SuePaint};
use crate::tools::{SubTool, Tool};

/// How far what shows of a line may be from its points, in units.
const NEAR: f64 = 0.12;

/// How many levels further in and further out than its cell a part of a
/// line may go before the next one begins: further in it would lose what
/// can be seen of it.
const IN: f64 = 0.6;
const OUT: f64 = 2.5;

/// How far from its cell a part of a line may go, in units, and how many
/// points it may have, once the view moved. All of a part is laid again
/// when tiles of another level come in sight.
const FAR: f64 = (1 << 17) as f64;
const LONG: usize = 2048;

/// How many times as wide as where the pen is a straight line that is
/// still being drawn shows at the most, and how far from there: what is
/// further out is off the screen by far.
const WIDE: f32 = 256.0;
const OFF: f64 = 1e6;

/// How long a frame is taken to be where it is not known.
const FRAME: f64 = 1.0 / 60.0;

/// A line being drawn.
#[derive(Debug)]
pub(crate) struct Stroke {
    layer: EntityId,
    label: String,
    /// The color it was begun with, for the color history; `None` when it
    /// erases.
    color: Option<[u8; 3]>,
    /// How it is painted, without knots.
    paint: Line,
    /// How the screen lies on the canvas. The points on their way are
    /// points of the screen as it lies so.
    lay: Lay,
    /// It moved since the line began.
    moved: bool,
    preset: BrushPreset,
    settings: Settings,
    pipeline: Pipeline,
    /// What came from the pen since the last frame.
    queue: Vec<Sample>,
    raw: Vec<Sample>,
    /// The part being drawn, and those that are done and not in the
    /// document yet.
    part: Part,
    done: VecDeque<Part>,
    /// The number of the first of those that are, and what put them there.
    first: Option<i64>,
    edit: Edit,
    /// Shift: straight from where it began to where the pen is.
    straight: bool,
    correction: u32,
    correct: Correct,
    size: f32,
    source: Option<PenSource>,
    last: Sample,
    lifted: bool,
    /// It covers all it is on, so where its parts meet nothing shows.
    solid: bool,
    /// It was worked out again and shows from its start.
    again: bool,
}

/// A part of a line.
#[derive(Debug)]
struct Part {
    /// The cell its points are in.
    home: Cell,
    /// The points that stay, and how many of them show.
    knots: Vec<Knot>,
    shown: usize,
}

impl Part {
    fn new(home: Cell) -> Self {
        Self {
            home,
            knots: Vec::new(),
            shown: 0,
        }
    }
}

/// The knot `point` stands for, in units of the cell that `onto` leads to
/// from the points of the screen.
fn knot_of(point: &StrokePoint, (onto, scale): &(Matrix, f64)) -> Knot {
    // Dabs lie over each other, as many as fit in one's size.
    let dabs = (point.size / point.spacing.max(1e-3)).max(1.0);
    let flow = 1.0 - (1.0 - point.flow.clamp(0.0, 1.0)).powf(dabs);
    Knot {
        at: put(onto, point.pos.map(f64::from)),
        radius: f64::from(point.size.max(0.0)) * 0.5 * scale,
        strength: (point.opacity * point.density * flow).clamp(0.0, 1.0),
    }
}

impl Stroke {
    /// Goes on through what came since the last frame, `later` seconds
    /// ago; the screen lies as `lay` on the canvas now.
    fn follow(&mut self, lay: Lay, viewport: Rect, later: f64) {
        let mut queue = std::mem::take(&mut self.queue);
        if self.lifted {
            return;
        }
        let motion = self.lay.motion(&lay);
        if motion.is_some_and(|motion| is_still(&motion, viewport)) {
            for sample in queue {
                self.input(sample, None);
            }
            return;
        }
        let Some((motion, whole)) = motion.and_then(|by| Some((by, Carry::new(by)?))) else {
            // The view went where nothing of the line can be seen.
            self.lift(self.last.pos, self.last.time, None);
            return;
        };
        self.pipeline.carry(&whole);
        self.lay = lay;
        self.moved = true;
        if queue.is_empty() && !self.straight {
            // The pen rests, and the canvas goes on under it.
            queue.push(Sample {
                kind: Phase::Move,
                time: self.last.time + later,
                ..self.last
            });
        }
        let all = queue.len() as f64;
        for (at, sample) in queue.into_iter().enumerate() {
            // When it came the canvas still had some of the way to go.
            let left = 1.0 - (at + 1) as f64 / all;
            let since = (left > 0.0)
                .then(|| share(&motion, left))
                .and_then(Carry::new);
            self.input(sample, since.as_ref());
        }
    }

    fn input(&mut self, mut sample: Sample, since: Option<&Carry>) {
        if self.lifted {
            return;
        }
        if sample.kind == Phase::Up {
            self.lift(sample.pos, sample.time, since);
            return;
        }
        if sample.pressure.is_none() {
            sample.pressure = self.last.pressure;
        }
        self.last = sample;
        if self.straight && sample.kind == Phase::Move {
            return;
        }
        self.send(sample, since);
    }

    fn send(&mut self, sample: Sample, since: Option<&Carry>) {
        self.pipeline.push_since(sample, since);
        self.raw.push(sample);
        self.lifted |= sample.kind == Phase::Up;
        if self.lifted || !self.straight {
            self.take();
        }
    }

    /// Takes the points that stay from now on.
    fn take(&mut self) {
        let points = self.pipeline.take_committed();
        let mut onto = self.lay.onto(&self.part.home);
        for point in &points {
            let knot = onto.as_ref().map(|onto| knot_of(point, onto));
            self.solid &= knot.is_none_or(|knot| knot.strength > 0.99);
            let depth = self.lay.depth() - f64::from(point.wide.max(f32::MIN_POSITIVE)).log2();
            let off = depth - self.part.home.level as f64;
            let fits = !self.moved
                || knot.is_some_and(|knot| {
                    (-OUT..=IN).contains(&off)
                        && knot.at.iter().all(|v| v.abs() < FAR)
                        && self.part.knots.len() < LONG
                });
            if fits {
                self.part.knots.extend(knot);
                continue;
            }
            self.part_at(depth, off < 0.0, point.pos);
            onto = self.lay.onto(&self.part.home);
            (self.part.knots).extend(onto.as_ref().map(|onto| knot_of(point, onto)));
        }
    }

    /// The next part of it begins here.
    fn part_here(&mut self) {
        let depth = self.lay.depth();
        let out = depth < self.part.home.level as f64;
        self.part_at(depth, out, self.last.pos);
    }

    /// The next part of it begins where it is now, near `pos` of the
    /// screen, `depth` levels in, going further `out` or not.
    fn part_at(&mut self, depth: f64, out: bool, pos: [f32; 2]) {
        // Going in, it has some way to go too.
        let level = if out {
            depth.round()
        } else {
            depth.ceil() + 1.0
        };
        let home = self.lay.cell_at(level as i64, pos);
        let last = self.part.knots.last().and_then(|last| {
            let map = self.part.home.map(&home)?;
            Some(last.mapped(&map))
        });
        let done = std::mem::replace(&mut self.part, Part::new(home));
        self.done.push_back(done);
        self.part.knots.extend(last);
    }

    /// The pen lifted at `at`.
    fn lift(&mut self, at: [f32; 2], time: f64, since: Option<&Carry>) {
        if self.lifted {
            return;
        }
        let time = time.max(self.last.time);
        // A pen that came to rest before it lifted does not flick.
        let rested = self.preset.input.flick && stopped_before_lift(&self.raw, at, time, 1.0);
        if rested {
            self.preset.input.flick = false;
            self.pipeline.suppress_flick();
        }
        if self.straight || at != self.last.pos {
            let mut last = self.last;
            last.kind = Phase::Move;
            last.pos = at;
            last.time = time;
            self.send(last, since);
        }
        self.send(Sample::new(Phase::Up, at, time), since);
        // What went on while the view moved is as it was drawn.
        if self.correction > 0 && !self.straight && !self.moved {
            self.raw = corrected_as(&self.raw, self.correction, self.size, self.correct);
            self.again();
        }
    }

    /// Works the line out again from its samples.
    fn again(&mut self) {
        let mut pipeline = Pipeline::new(&self.preset, &BrushRegistry::standard(), self.settings);
        pipeline.push_all(&self.raw);
        self.pipeline = pipeline;
        self.part = Part::new(self.part.home.clone());
        self.take();
        self.again = true;
    }

    /// What may still change of it, in the cell of the part being drawn.
    fn tail(&mut self) -> Vec<Knot> {
        if self.lifted {
            return Vec::new();
        }
        if !self.straight {
            let Some(onto) = self.lay.onto(&self.part.home) else {
                return Vec::new();
            };
            let points = self.pipeline.preview_tail();
            return points.iter().map(|point| knot_of(point, &onto)).collect();
        }
        // All of it, in the cell the pen is over.
        let mut pipeline = self.pipeline.clone();
        pipeline.push(Sample {
            kind: Phase::Move,
            ..self.last
        });
        let mut points = pipeline.take_committed();
        points.extend(pipeline.preview_tail());
        if self.part.home != self.lay.cell {
            self.part = Part::new(self.lay.cell.clone());
        }
        let Some(onto) = self.lay.onto(&self.part.home) else {
            return Vec::new();
        };
        let near = |(point, knot): &(&StrokePoint, Knot)| {
            point.wide < WIDE && knot.at.iter().all(|v| v.abs() < OFF)
        };
        let mut knots: Vec<Knot> = (points.iter().rev())
            .map(|point| (point, knot_of(point, &onto)))
            .take_while(near)
            .map(|(_, knot)| knot)
            .collect();
        knots.reverse();
        knots
    }

    /// Where the pen is on the screen.
    pub(super) fn pen(&self) -> Pos2 {
        self.queue.last().unwrap_or(&self.last).pos.into()
    }

    /// Puts back what of it is in the document already.
    pub(in crate::canvas) fn put_back(mut self, arena: &mut Arena) {
        // The lines are its own: nothing came between.
        let _ = self.edit.revert(arena);
    }
}

/// As few of `points` as keep the way through them, after `from`, and how
/// many of them that takes in. Unless it is all there is (`whole`), what
/// may yet be part of a longer stretch stays out.
fn thinned(from: Option<Knot>, points: &[Knot], whole: bool) -> (Vec<Knot>, usize) {
    let mut out = Vec::new();
    let mut at = 0;
    let mut from = match (from, points.first()) {
        (Some(from), _) => from,
        (None, Some(first)) => {
            out.push(*first);
            at = 1;
            *first
        }
        (None, None) => return (out, 0),
    };
    while at < points.len() {
        let mut end = at;
        while end + 1 < points.len()
            && end - at < 64
            && points[at..=end]
                .iter()
                .all(|knot| is_between(&from, knot, &points[end + 1]))
        {
            end += 1;
        }
        if end + 1 == points.len() && !whole {
            break;
        }
        from = points[end];
        out.push(from);
        at = end + 1;
    }
    (out, at)
}

/// Whether the straight way from `a` to `b` passes `knot` as it is.
fn is_between(a: &Knot, knot: &Knot, b: &Knot) -> bool {
    let way = [b.at[0] - a.at[0], b.at[1] - a.at[1]];
    let off = [knot.at[0] - a.at[0], knot.at[1] - a.at[1]];
    let long = way[0] * way[0] + way[1] * way[1];
    if long <= 0.0 {
        return false;
    }
    let t = (off[0] * way[0] + off[1] * way[1]) / long;
    if !(0.0..=1.0).contains(&t) {
        return false;
    }
    let mix = |a: f64, b: f64| a + (b - a) * t;
    (off[0] - way[0] * t).hypot(off[1] - way[1] * t) < NEAR
        && (mix(a.radius, b.radius) - knot.radius).abs() < NEAR
        && (mix(f64::from(a.strength), f64::from(b.strength)) - f64::from(knot.strength)).abs()
            < 0.02
}

impl SuePaint {
    /// The layer lines go to, or a notice saying why there is none.
    pub(in crate::canvas) fn endless_target(&self, cx: &mut AppletContext<'_>) -> Option<EntityId> {
        match self.drawable(&cx.world.arena) {
            Ok(info) => Some(info.id),
            Err(error) => {
                cx.fail(error);
                None
            }
        }
    }

    /// How a line of `sub` is painted.
    pub(super) fn endless_paint(&self, sub: &SubTool) -> Line {
        Line {
            order: 0,
            part: 0,
            kind: if sub.tip.eraser || self.transparent {
                Kind::Erase
            } else {
                Kind::Ink
            },
            color: crate::color::unit(self.drawing_color()),
            opacity: 1.0,
            hardness: 1.0,
            knots: Vec::new(),
        }
    }

    /// A pen, a brush or the eraser pressed.
    pub(in crate::canvas) fn endless_pen_press(
        &mut self,
        pos: Pos2,
        shift: bool,
        sub: &SubTool,
        viewport: Rect,
        cx: &mut AppletContext<'_>,
    ) {
        let Some(layer) = self.endless_target(cx) else {
            return;
        };
        let Some(place) = self.endless_place() else {
            return;
        };
        let Some(brush) = brush_of(sub, self.transparent, false) else {
            return;
        };
        let straight = shift && cx.rice().get_bool("sue_paint.shift_line").unwrap_or(true);
        let mut preset = brush.preset;
        preset.input.flick &= !straight;
        let size = sub.tip.size.max(0.5);
        // The pen's own landing rather than a mouse event that stands in
        // for it.
        let down = self.pen_stream.iter().position(|sample| {
            sample.kind == PenKind::Down
                && Pos2::from(sample.pos).distance(pos) <= crate::canvas::engine::NEAR
        });
        let mut settings = Settings::new(Device::Pen);
        // As far as the eye can follow a curve, and no more.
        settings.step = Some((size * 0.05).clamp(0.5, 4.0));
        let mut first = Vec::new();
        let source = match down {
            Some(at) => {
                let source = self.pen_stream[at].source;
                settings.device = stream_device(&self.pen_stream[at], &self.pen_stream[at + 1..]);
                settings.curve = self.pen_curve;
                let end = contact_end(&self.pen_stream, source, at + 1);
                first.extend(
                    self.pen_stream[at..end]
                        .iter()
                        .filter(|sample| sample.source == source)
                        .map(sample_of),
                );
                self.pen_stream.drain(..end);
                Some(source)
            }
            None => {
                let mut down = Sample::new(Phase::Down, pos.into(), self.clock.0);
                match self.pressure {
                    Some(pressure) => down.pressure = Some(pressure),
                    None => settings.device = Device::MOUSE,
                }
                first.push(down);
                None
            }
        };
        self.extras.stroke_serial = self.extras.stroke_serial.wrapping_add(1);
        settings.seed = self.clock.0.to_bits()
            ^ self
                .extras
                .stroke_serial
                .wrapping_mul(0x9e37_79b9_7f4a_7c15);
        let pipeline = Pipeline::new(&preset, &BrushRegistry::standard(), settings);
        let paint = Line {
            hardness: preset.value(param::HARDNESS).unwrap_or(1.0),
            ..self.endless_paint(sub)
        };
        let last = first
            .first()
            .copied()
            .unwrap_or_else(|| Sample::new(Phase::Down, [0.0; 2], self.clock.0));
        let label = crate::localize(&sub.name);
        let mut stroke = Stroke {
            layer,
            edit: Edit::new(label.clone()),
            label,
            color: (paint.kind == Kind::Ink).then(|| self.drawing_color()),
            solid: paint.is_hard(),
            paint,
            part: Part::new(place.cell.clone()),
            lay: Lay::of(&place, viewport),
            moved: false,
            preset,
            settings,
            pipeline,
            queue: Vec::new(),
            raw: Vec::new(),
            done: VecDeque::new(),
            first: None,
            straight,
            correction: sub.correction,
            correct: Correct {
                by_speed: sub.brush_rows.correction_by_speed,
                by_scale: sub.brush_rows.correction_by_scale,
                bezier: sub.brush_rows.bezier,
                zoom: 1.0,
            },
            size,
            source,
            last,
            lifted: false,
            again: true,
        };
        for sample in first {
            stroke.input(sample, None);
        }
        self.gesture = Some(Gesture::Endless(Box::new(stroke)));
    }

    /// The pointer moved during a line drawn from its events.
    pub(in crate::canvas) fn endless_drag(&mut self, pos: Pos2) {
        let (pressure, time) = (self.pressure, self.clock.0);
        let Some(Gesture::Endless(stroke)) = &mut self.gesture else {
            return;
        };
        if stroke.source.is_none() {
            let mut sample = Sample::new(Phase::Move, pos.into(), time);
            sample.pressure = pressure;
            stroke.queue.push(sample);
        }
    }

    /// Hands the line what its pen did since the last frame, `later`
    /// seconds ago.
    fn endless_feed(&mut self, viewport: Rect, later: f64) {
        let Some(place) = self.endless_place() else {
            return;
        };
        let Some(Gesture::Endless(stroke)) = &mut self.gesture else {
            return;
        };
        if let Some(source) = stroke.source.filter(|_| !stroke.lifted) {
            let end = contact_end(&self.pen_stream, source, 0);
            let samples = self.pen_stream.drain(..end);
            let its = samples.filter(|sample| sample.source == source);
            stroke.queue.extend(its.map(|sample| sample_of(&sample)));
        }
        stroke.follow(Lay::of(&place, viewport), viewport, later);
    }

    /// Once a frame: what is new of the line onto the tiles in sight.
    pub(super) fn endless_pen_frame(&mut self, viewport: Rect, later: f64, arena: &mut Arena) {
        self.endless_feed(viewport, later);
        let Some(doc) = self.docs.get_mut(self.active) else {
            return;
        };
        let Some(plane) = doc.endless.as_mut() else {
            return;
        };
        let Some(Gesture::Endless(stroke)) = &mut self.gesture else {
            // It was given up, by a second finger for one.
            plane.tiles.give_up();
            return;
        };
        plane.lay(stroke, arena);
    }

    /// The pen lifted: the line goes into its layer.
    pub(in crate::canvas) fn endless_release(
        &mut self,
        viewport: Rect,
        cx: &mut AppletContext<'_>,
    ) {
        self.endless_feed(viewport, FRAME);
        let Some(Gesture::Endless(mut stroke)) = self.gesture.take() else {
            return;
        };
        if !stroke.lifted {
            // The pen's own clock is another than that of the events.
            let time = match stroke.source {
                Some(_) => stroke.last.time,
                None => self.clock.0,
            };
            stroke.lift(stroke.last.pos, time, None);
        }
        if let Some(plane) = self.doc_mut().and_then(|doc| doc.endless.as_mut()) {
            plane.lay(&mut stroke, &mut cx.world.arena);
            if stroke.first.is_some() {
                let last = Part::new(stroke.part.home.clone());
                let last = std::mem::replace(&mut stroke.part, last);
                plane.keep_part(&mut stroke, last, &mut cx.world.arena);
            }
        }
        let color = stroke.color;
        if stroke.first.is_some() {
            if !stroke.edit.is_empty() {
                cx.record(ArenaEdit(stroke.edit));
            }
        } else {
            let line = Line {
                knots: fitted(&stroke.part.knots),
                ..stroke.paint
            };
            let (layer, home) = (stroke.layer, stroke.part.home);
            self.endless_keep(layer, &home, vec![line], &stroke.label, cx);
        }
        if let Some(color) = color {
            self.recent.push(color);
        }
    }

    /// Puts `lines`, with their numbers in `home`, on top of all others of
    /// `layer`, as one undo step.
    pub(super) fn endless_keep(
        &mut self,
        layer: EntityId,
        home: &Cell,
        lines: Vec<Line>,
        label: &str,
        cx: &mut AppletContext<'_>,
    ) {
        let Some(plane) = self
            .docs
            .get_mut(self.active)
            .and_then(|doc| doc.endless.as_mut())
        else {
            return;
        };
        let mut edit = Edit::new(label);
        let mut kept = Vec::new();
        let mut order = plane.next(layer);
        for line in lines {
            if !line.is_whole() {
                continue;
            }
            let (cell, line) = store::settled(home, Line { order, ..line });
            order += 1;
            let known = plane.entity(&cx.world.arena, layer, &cell, &kept);
            let (with, id) = store::add(edit, layer, known, &cell, &[line]);
            edit = with;
            kept.push((cell, order - 1, id));
        }
        if kept.is_empty() {
            plane.tiles.give_up();
            return;
        }
        let before = cx.world.arena.revision();
        if !Self::apply(cx, edit) {
            plane.tiles.give_up();
            return;
        }
        plane.kept(&cx.world.arena, before, layer, kept);
    }
}

fn sample_of(sample: &PenSample) -> Sample {
    Sample {
        pos: sample.pos,
        time: sample.time,
        pressure: sample.pressure,
        tilt: sample.tilt,
        twist: sample.twist,
        kind: match sample.kind {
            PenKind::Down => Phase::Down,
            PenKind::Move => Phase::Move,
            PenKind::Up => Phase::Up,
        },
    }
}

/// Whether `tool` draws lines on an endless canvas.
pub(in crate::canvas) fn draws(tool: Tool) -> bool {
    matches!(
        tool,
        Tool::Pen | Tool::Pencil | Tool::Brush | Tool::Airbrush | Tool::Eraser
    )
}

impl Plane {
    /// Shows what is new of `stroke`, and keeps the parts of it that are
    /// done.
    fn lay(&mut self, stroke: &mut Stroke, arena: &mut Arena) {
        if self.tiles.is_left_behind() && !stroke.straight && stroke.done.is_empty() {
            // What is there of it stays on the tiles it is on, until those
            // of the new level have it too.
            stroke.part_here();
        }
        while let Some(mut part) = stroke.done.pop_front() {
            // The point it has in common with the part before it is not one.
            if part.knots.len() < 2 {
                self.tiles.give_up();
                continue;
            }
            self.show(stroke, &mut part, &[], true);
            self.keep_part(stroke, part, arena);
        }
        let tail = stroke.tail();
        let mut part = std::mem::replace(&mut stroke.part, Part::new(Cell::default()));
        self.show(stroke, &mut part, &tail, stroke.lifted);
        stroke.again = false;
        stroke.part = part;
    }

    /// Shows what is new of `part`, all there is of it when it is `whole`,
    /// and its `tail`.
    fn show(&mut self, stroke: &Stroke, part: &mut Part, tail: &[Knot], whole: bool) {
        let shown = self.tiles.drawing();
        if stroke.again || shown.is_none_or(|live| *live.home() != part.home) {
            // Its start, or it was worked out again.
            let paint = stroke.paint.clone();
            let live = Live::new(stroke.layer, paint, part.home.clone(), 0);
            let goes_on = stroke
                .first
                .filter(|_| !stroke.solid)
                .map(|first| first - 1);
            self.tiles.begin(live, goes_on);
            part.shown = 0;
        }
        let from = part.shown.checked_sub(1).map(|at| part.knots[at]);
        let (more, used) = thinned(from, &part.knots[part.shown..], whole);
        part.shown += used;
        // What is too short yet to be told from straight, and the tail.
        let last = part.shown.checked_sub(1).map(|at| part.knots[at]);
        let mut rest = part.knots[part.shown..].to_vec();
        rest.extend(tail);
        let (tail, _) = thinned(last, &rest, true);
        self.tiles.go_on(&more, &tail);
    }

    /// Puts `part` of `stroke` into the document, on top of all others.
    fn keep_part(&mut self, stroke: &mut Stroke, part: Part, arena: &mut Arena) {
        if part.knots.len() < 2 {
            self.tiles.give_up();
            return;
        }
        let order = self.next(stroke.layer);
        let first = stroke.first.unwrap_or(order);
        let line = Line {
            order,
            part: u32::try_from(order - first + 1).unwrap_or(0),
            knots: fitted(&part.knots),
            ..stroke.paint.clone()
        };
        if !line.is_whole() {
            self.tiles.give_up();
            return;
        }
        let (cell, line) = store::settled(&part.home, line);
        let known = self.entity(arena, stroke.layer, &cell, &[]);
        let edit = Edit::new(stroke.label.clone());
        let (mut edit, id) = store::add(
            edit,
            stroke.layer,
            known,
            &cell,
            std::slice::from_ref(&line),
        );
        let before = arena.revision();
        if edit.apply(arena).is_err() {
            self.tiles.give_up();
            return;
        }
        stroke.first = Some(first);
        stroke.edit.push(Box::new(edit));
        self.kept(arena, before, stroke.layer, vec![(cell, order, id)]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_way_is_thinned_to_what_can_be_seen_of_it() {
        // Straight on, then a sharp turn, getting wider on the way back.
        let mut way: Vec<Knot> = (0..40)
            .map(|at| Knot::new([f64::from(at) * 2.0, 5.0], 3.0))
            .collect();
        way.extend((1..40).map(|at| {
            Knot::new(
                [78.0 - f64::from(at), 5.0 + f64::from(at)],
                3.0 + f64::from(at) * 0.1,
            )
        }));
        let (out, used) = thinned(None, &way, true);
        assert_eq!(used, way.len());
        assert_eq!(out.first(), way.first());
        assert_eq!(out.last(), way.last());
        assert!(out.contains(&way[39]) && out.len() <= 5, "{out:?}");
        // The stretch that may still go on is left for later, and goes on
        // from where the last one ended.
        let (first, used) = thinned(None, &way[..30], false);
        assert_eq!((first.len(), used), (1, 1));
        let (rest, more) = thinned(first.last().copied(), &way[used..], true);
        assert_eq!(more + used, way.len());
        assert!(rest.contains(&way[39]));
    }
}
