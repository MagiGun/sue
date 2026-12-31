//! Drawing on an endless canvas.
//!
//! The brush engine's own input side turns the pen's samples into the
//! points of a line, as on any layer: the stabilizer, the pressure
//! curves, the starting and ending. What is kept is the line, not dabs:
//! each point's size is its width there, and the color, the opacity and
//! the hardness come along. A brush is as large on the screen as it says,
//! whatever the zoom.

use std::collections::HashSet;

use egui::{Pos2, Rect};
use sue_brush::input::{Device, Kind as Phase, Pipeline, Sample, Settings, StrokePoint};
use sue_model::BrushPreset;
use sue_model::brush::{BrushRegistry, param};
use sue_core::EntityId;
use sue_picture::endless::live::Live;
use sue_picture::endless::{Cell, Kind, Knot, Line, fitted, store};
use sue_platform::stylus::{PenKind, PenSample, PenSource};
use sue_wm::AppletContext;

use super::place::{Place, SIZE};
use crate::canvas::engine::{
    Correct, brush_of, contact_end, corrected_as, stopped_before_lift, stream_device,
};
use crate::doc::Edit;
use crate::studio::{Gesture, SuePaint};
use crate::tools::{SubTool, Tool};

/// How far what shows of a line may be from its points, in units.
const NEAR: f64 = 0.12;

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
    /// The cell it began over. Its points are in points of the screen as
    /// it was then: units of this cell times `scale`.
    home: Cell,
    scale: f64,
    preset: BrushPreset,
    settings: Settings,
    pipeline: Pipeline,
    raw: Vec<Sample>,
    /// The points of the line that stay, and how many of them show.
    knots: Vec<Knot>,
    shown: usize,
    /// Shift: straight from where it began to where the pen is.
    straight: bool,
    correction: u32,
    correct: Correct,
    size: f32,
    source: Option<PenSource>,
    last: Sample,
    lifted: bool,
    /// The tiles it shows on.
    on: HashSet<Cell>,
    /// It was worked out again and shows from its start.
    again: bool,
}

impl Stroke {
    /// The knots `points` stand for, in units of the home cell.
    fn knots_of(&self, points: &[StrokePoint]) -> Vec<Knot> {
        points
            .iter()
            .map(|point| {
                // Dabs lie over each other, as many as fit in one's size.
                let dabs = (point.size / point.spacing.max(1e-3)).max(1.0);
                let flow = 1.0 - (1.0 - point.flow.clamp(0.0, 1.0)).powf(dabs);
                Knot {
                    at: point.pos.map(|v| f64::from(v) / self.scale),
                    radius: f64::from(point.size.max(0.0)) * 0.5 / self.scale,
                    strength: (point.opacity * point.density * flow).clamp(0.0, 1.0),
                }
            })
            .collect()
    }

    fn input(&mut self, mut sample: Sample) {
        if self.lifted {
            return;
        }
        if sample.kind == Phase::Up {
            self.lift(sample.pos, sample.time);
            return;
        }
        if sample.pressure.is_none() {
            sample.pressure = self.last.pressure;
        }
        self.last = sample;
        if self.straight && sample.kind == Phase::Move {
            return;
        }
        self.send(sample);
    }

    fn send(&mut self, sample: Sample) {
        self.pipeline.push(sample);
        self.raw.push(sample);
        self.lifted |= sample.kind == Phase::Up;
        let done = self.pipeline.take_committed();
        let done = self.knots_of(&done);
        self.knots.extend(done);
    }

    /// The pen lifted at `at`.
    fn lift(&mut self, at: [f32; 2], time: f64) {
        if self.lifted {
            return;
        }
        let time = time.max(self.last.time);
        // A pen that came to rest before it lifted does not flick.
        let rested = self.preset.input.flick && stopped_before_lift(&self.raw, at, time, 1.0);
        if rested {
            self.preset.input.flick = false;
        }
        if self.straight || at != self.last.pos {
            let mut last = self.last;
            last.kind = Phase::Move;
            last.pos = at;
            last.time = time;
            self.send(last);
        }
        self.send(Sample::new(Phase::Up, at, time));
        if self.correction > 0 && !self.straight {
            self.raw = corrected_as(&self.raw, self.correction, self.size, self.correct);
            self.again();
        } else if rested {
            self.again();
        }
    }

    /// Works the line out again from its samples.
    fn again(&mut self) {
        let mut pipeline =
            Pipeline::new(&self.preset, &BrushRegistry::standard(), self.settings);
        pipeline.push_all(&self.raw);
        let points = pipeline.take_committed();
        self.pipeline = pipeline;
        self.knots = self.knots_of(&points);
        self.again = true;
    }

    /// The part of it that may still change.
    fn tail(&self) -> Vec<Knot> {
        if self.lifted {
            return Vec::new();
        }
        if self.straight {
            let mut pipeline = self.pipeline.clone();
            let mut last = self.last;
            last.kind = Phase::Move;
            pipeline.push(last);
            let mut points = pipeline.take_committed();
            points.extend(pipeline.preview_tail());
            return self.knots_of(&points);
        }
        self.knots_of(&self.pipeline.preview_tail())
    }

    /// Lays what is new of it on `live`.
    fn show(&mut self, live: &mut Live) {
        let from = self.shown.checked_sub(1).map(|at| self.knots[at]);
        let (more, used) = thinned(from, &self.knots[self.shown..], self.lifted);
        self.shown += used;
        // What is too short yet to be told from straight, and the tail.
        let last = self.shown.checked_sub(1).map(|at| self.knots[at]);
        let mut rest = self.knots[self.shown..].to_vec();
        rest.extend(self.tail());
        let (tail, _) = thinned(last, &rest, true);
        live.lay(&more, &tail, &self.on);
    }

    fn live(&self, level: i64) -> Live {
        Live::new(self.layer, self.paint.clone(), self.home.clone(), level)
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
        let scale = f64::from(place.view.zoom);
        let (home, view) = (place.cell.clone(), place);
        let sample = |sample: &PenSample| sample_of(sample, &view, &home, scale, viewport);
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
                        .map(sample),
                );
                self.pen_stream.drain(..end);
                Some(source)
            }
            None => {
                let at = point_of(pos, &view, &home, scale, viewport);
                let mut down = Sample::new(Phase::Down, at, self.clock.0);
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
        let mut stroke = Stroke {
            layer,
            label: crate::localize(&sub.name),
            color: (paint.kind == Kind::Ink).then(|| self.drawing_color()),
            paint,
            home,
            scale,
            preset,
            settings,
            pipeline,
            raw: Vec::new(),
            knots: Vec::new(),
            shown: 0,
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
            on: HashSet::new(),
            again: true,
        };
        for sample in first {
            stroke.input(sample);
        }
        self.gesture = Some(Gesture::Endless(Box::new(stroke)));
    }

    /// The pointer moved during a line drawn from its events.
    pub(in crate::canvas) fn endless_drag(&mut self, pos: Pos2, viewport: Rect) {
        let (pressure, time) = (self.pressure, self.clock.0);
        let Some(place) = self.endless_place() else {
            return;
        };
        let Some(Gesture::Endless(stroke)) = &mut self.gesture else {
            return;
        };
        if stroke.source.is_some() {
            return;
        }
        let at = point_of(pos, &place, &stroke.home, stroke.scale, viewport);
        let mut sample = Sample::new(Phase::Move, at, time);
        sample.pressure = pressure;
        stroke.input(sample);
    }

    /// Hands the line this frame's samples of its pen.
    fn endless_feed(&mut self, viewport: Rect) {
        let Some(place) = self.endless_place() else {
            return;
        };
        let Some(Gesture::Endless(stroke)) = &mut self.gesture else {
            return;
        };
        let Some(source) = stroke.source.filter(|_| !stroke.lifted) else {
            return;
        };
        let end = contact_end(&self.pen_stream, source, 0);
        for sample in self.pen_stream.drain(..end) {
            if sample.source == source {
                let sample = sample_of(&sample, &place, &stroke.home, stroke.scale, viewport);
                stroke.input(sample);
            }
        }
    }

    /// Once a frame: what is new of the line onto the tiles in sight.
    pub(super) fn endless_pen_frame(&mut self, viewport: Rect) {
        self.endless_feed(viewport);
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
        plane.tiles.lay(stroke);
    }

    /// The pen lifted: the line goes into its layer.
    pub(in crate::canvas) fn endless_release(
        &mut self,
        viewport: Rect,
        cx: &mut AppletContext<'_>,
    ) {
        self.endless_feed(viewport);
        let Some(Gesture::Endless(mut stroke)) = self.gesture.take() else {
            return;
        };
        if !stroke.lifted {
            // The pen's own clock is another than that of the events.
            let time = match stroke.source {
                Some(_) => stroke.last.time,
                None => self.clock.0,
            };
            stroke.lift(stroke.last.pos, time);
        }
        if let Some(plane) = self.doc_mut().and_then(|doc| doc.endless.as_mut()) {
            plane.tiles.lay(&mut stroke);
        }
        let line = Line {
            knots: fitted(&stroke.knots),
            ..stroke.paint.clone()
        };
        let Stroke {
            layer,
            home,
            label,
            color,
            ..
        } = *stroke;
        self.endless_keep(layer, &home, vec![line], &label, cx);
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

/// Where the point `pos` of the screen is, in points of the screen as it
/// was when `scale` of them were a unit of `home`.
fn point_of(pos: Pos2, place: &Place, home: &Cell, scale: f64, viewport: Rect) -> [f32; 2] {
    let at = place.view.to_picture(viewport, SIZE, pos);
    let at = [at.x, at.y].map(f64::from);
    let at = place.cell.map(home).map_or(at, |map| map.at(at));
    at.map(|v| (v * scale) as f32)
}

fn sample_of(
    sample: &PenSample,
    place: &Place,
    home: &Cell,
    scale: f64,
    viewport: Rect,
) -> Sample {
    Sample {
        pos: point_of(Pos2::from(sample.pos), place, home, scale, viewport),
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

impl super::Tiles {
    /// Lays what is new of `stroke` on the tiles in sight.
    fn lay(&mut self, stroke: &mut Stroke) {
        let level = self.level();
        let on: HashSet<Cell> = self.sight.iter().cloned().collect();
        // The view moved on, or the line was worked out again: from the
        // start, on the tiles there are now.
        let shown = self.drawing().is_some_and(|live| live.level() == level);
        if !shown || stroke.again || stroke.on != on {
            self.give_up();
            stroke.on = on;
            stroke.shown = 0;
            stroke.again = false;
            self.begin(stroke.live(level));
        }
        if let Some(live) = self.drawing() {
            stroke.show(live);
        }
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
