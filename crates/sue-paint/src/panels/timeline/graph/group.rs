//! Several chosen keys of the shown curve: a box drawn round them, and
//! dragging a key, or a side of the frame they lie in, for all at once.

use super::*;
use crate::anim::motion::batch::{Op, Selection};
use crate::canvas::marks;
use egui::{CornerRadius, CursorIcon, Rangef};

/// What a drag on the chosen keys has hold of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Grip {
    /// The key at this time, and the others with it.
    Key(Time),
    /// The first or the last key, which spreads the keys over time.
    First,
    Last,
    /// The highest or the lowest value, which stretches the values.
    High,
    Low,
}

impl Grip {
    pub(super) fn cursor(self) -> CursorIcon {
        match self {
            Self::Key(_) => CursorIcon::Grabbing,
            Self::First | Self::Last => CursorIcon::ResizeHorizontal,
            Self::High | Self::Low => CursorIcon::ResizeVertical,
        }
    }
}

pub(super) struct Hold {
    pub(super) grip: Grip,
    pub(super) revision: u64,
    pub(super) origin: Pos2,
    pub(super) op: Option<Op>,
}

/// A box being drawn, with the keys chosen before it that stay so.
pub(super) struct Marquee {
    pub(super) from: Pos2,
    pub(super) to: Pos2,
    pub(super) kept: Vec<Time>,
}

#[derive(Default)]
pub(super) struct Group {
    /// Two or more exact key times, in order. A key alone is
    /// [`Graph::selected`], with its handles and exact values.
    pub(super) times: Vec<Time>,
    /// Choosing without Shift or Ctrl, for a pen or a finger.
    pub(super) picking: bool,
    pub(super) hold: Option<Hold>,
    pub(super) marquee: Option<Marquee>,
}

/// How far from a key or a side a press still takes it.
pub(super) fn reach(ui: &Ui) -> f32 {
    marks::grab_reach(Density::of(ui)) / 1.5
}

/// The lowest and the highest value of the chosen keys.
fn extent(keys: &[Key], times: &[Time]) -> Option<[f64; 2]> {
    times
        .iter()
        .filter_map(|&time| Some(keys[Pick::key(time).index(keys)?].value))
        .fold(None, |range, value| {
            let [low, high] = range.unwrap_or([value; 2]);
            Some([value.min(low), value.max(high)])
        })
}

/// The frame round the chosen keys. A side stays inside the plot as long
/// as its key does, so there is always something to take hold of.
fn frame(
    (plot, view): (Rect, View),
    source: Source<'_>,
    keys: &[Key],
    times: &[Time],
    reach: f32,
) -> Option<Rect> {
    let [low, high] = extent(keys, times)?;
    let at = |time: &Time, value: f64| {
        let frame = time.seconds() * source.rate.as_f64();
        view.pos(plot, [frame, value * source.multiplier()])
    };
    let first = at(times.first()?, high);
    let last = at(times.last()?, low);
    let pad = reach * 1.5;
    let side = |key: f32, out: f32, plot: Rangef| {
        if plot.contains(key) {
            plot.clamp(key + out)
        } else {
            key + out
        }
    };
    let (x, y) = (plot.x_range(), plot.y_range());
    Some(Rect::from_min_max(
        pos2(side(first.x, -pad, x), side(first.y, -pad, y)),
        pos2(side(last.x, pad, x), side(last.y, pad, y)),
    ))
}

/// The sides that can be dragged, with their middles. Keys on one value
/// have no height to stretch.
fn sides(frame: Rect, keys: &[Key], times: &[Time]) -> impl Iterator<Item = (Grip, Pos2)> {
    let tall = extent(keys, times).is_some_and(|[low, high]| low < high);
    let (left, right) = (frame.left_center(), frame.right_center());
    [(Grip::First, left), (Grip::Last, right)]
        .into_iter()
        .chain(
            [
                (Grip::High, frame.center_top()),
                (Grip::Low, frame.center_bottom()),
            ]
            .into_iter()
            .filter(move |_| tall),
        )
}

impl<'a> Source<'a> {
    pub(super) fn picks(self, times: &'a [Time]) -> Selection<'a> {
        Selection {
            channel: self.name(),
            times,
            rate: self.rate,
            length: self.length,
        }
    }

    /// What dragging `grip` by `delta`, in frames and shown units, does
    /// to the chosen keys. It stops at the keys and values it may not
    /// pass.
    pub(super) fn group_op(self, times: &[Time], grip: Grip, delta: [f64; 2]) -> Option<Op> {
        if self.read_only() || !delta.into_iter().all(f64::is_finite) {
            return None;
        }
        let picks = self.picks(times);
        let [first, last] = picks.span()?;
        let frames = delta[0].round() as i64;
        let value = delta[1] / self.multiplier();
        let [low, high] = extent(self.keys(), times)?;
        let op = match grip {
            Grip::Key(_) => Op::Move { frames, value },
            Grip::First => Op::Retime {
                first: first.saturating_add(frames),
                last,
            },
            Grip::Last => Op::Retime {
                first,
                last: last.saturating_add(frames),
            },
            Grip::High => Op::Scale {
                pivot: low,
                factor: 1.0 + value / (high - low),
            },
            Grip::Low => Op::Scale {
                pivot: high,
                factor: 1.0 - value / (high - low),
            },
        };
        picks.fit(self.curve()?, op, |value| self.limits(value))
    }
}

impl Group {
    pub(super) fn holds(&self, time: Time) -> bool {
        self.times.binary_search(&time).is_ok()
    }

    /// What the gesture has the chosen keys do now.
    pub(super) fn op(&self) -> Option<Op> {
        self.hold.as_ref()?.op
    }

    pub(super) fn busy(&self) -> bool {
        self.hold.is_some() || self.marquee.is_some()
    }

    /// The side of the frame at `pos`, anywhere along it.
    pub(super) fn side_at(
        &self,
        (plot, view): (Rect, View),
        source: Source<'_>,
        pos: Pos2,
        reach: f32,
    ) -> Option<Grip> {
        if self.times.is_empty() || source.read_only() || !plot.expand(reach).contains(pos) {
            return None;
        }
        let keys = source.keys();
        let frame = frame((plot, view), source, keys, &self.times, reach)?;
        if !frame.expand(reach).contains(pos) {
            return None;
        }
        sides(frame, keys, &self.times)
            .map(|(grip, middle)| {
                let away = match grip {
                    Grip::High | Grip::Low => pos.y - middle.y,
                    _ => pos.x - middle.x,
                };
                (grip, away.abs())
            })
            .filter(|&(_, away)| away <= reach)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(grip, _)| grip)
    }

    /// The chosen keys, or while a box is drawn the ones it would take.
    pub(super) fn shown(&self, plot: Rect, view: View, source: Source<'_>) -> Vec<Time> {
        let Some(marquee) = &self.marquee else {
            return self.times.clone();
        };
        let area = Rect::from_two_pos(marquee.from, marquee.to);
        let keys = source.keys();
        let inside = |key: &&Key| {
            source
                .point(keys, Pick::key(key.time))
                .is_some_and(|point| area.contains(view.pos(plot, point)))
        };
        let mut times = marquee.kept.clone();
        times.extend(keys.iter().filter(inside).map(|key| key.time));
        times.sort_unstable();
        times.dedup();
        times
    }

    /// The chosen keys at `times` on `keys`, where a gesture has them
    /// now, and the frame to drag them by or the box being drawn.
    pub(super) fn paint(
        &self,
        ui: &Ui,
        (plot, view): (Rect, View),
        source: Source<'_>,
        (keys, times): (&[Key], &[Time]),
        theme: &Theme,
    ) {
        let painter = ui
            .painter()
            .with_clip_rect(plot.expand(theme.space(Space::P8)));
        let box_line = theme.hairline_active();
        if let Some(marquee) = &self.marquee {
            let area = Rect::from_two_pos(marquee.from, marquee.to).intersect(plot);
            painter.rect_stroke(area, CornerRadius::ZERO, box_line, egui::StrokeKind::Inside);
        } else if let Some(frame) = frame((plot, view), source, keys, times, reach(ui)) {
            painter.rect_stroke(
                frame,
                CornerRadius::ZERO,
                box_line,
                egui::StrokeKind::Inside,
            );
            let held = self.hold.as_ref().map(|hold| hold.grip);
            for (grip, middle) in sides(frame, keys, times).filter(|_| !source.read_only()) {
                marks::handle(&painter, middle, held == Some(grip), theme);
            }
        }
        let stride = times.len().div_ceil(plot.width() as usize).max(1);
        for &time in times.iter().step_by(stride) {
            if let Some(point) = source.point(keys, Pick::key(time)) {
                view::key_mark(&painter, view.pos(plot, point), true, theme);
            }
        }
    }
}

impl Graph {
    /// Every chosen key, one or several.
    pub(super) fn chosen(&self) -> Vec<Time> {
        if self.group.times.is_empty() {
            self.selected.map(|pick| pick.time).into_iter().collect()
        } else {
            self.group.times.clone()
        }
    }

    /// Choose exactly these keys. One alone gets its handles back.
    pub(super) fn choose_keys(&mut self, times: Vec<Time>) {
        self.selected = match self.selected {
            Some(pick) if times.contains(&pick.time) => Some(Pick::key(pick.time)),
            _ => times.first().map(|&time| Pick::key(time)),
        };
        self.group.times = if times.len() > 1 { times } else { Vec::new() };
    }

    /// Add a key to the chosen ones, or take it out.
    pub(super) fn toggle(&mut self, time: Time) {
        let mut times = self.chosen();
        match times.binary_search(&time) {
            Ok(index) => {
                times.remove(index);
            }
            Err(index) => times.insert(index, time),
        }
        self.choose_keys(times);
    }

    /// Forget keys that an undo or another edit took away.
    pub(super) fn refresh_group(&mut self, keys: &[Key]) {
        if self.group.times.is_empty() {
            return;
        }
        let exists = |time: &Time| Pick::key(*time).index(keys).is_some();
        if !self.group.times.iter().all(exists) {
            let times = self.group.times.iter().copied().filter(exists).collect();
            self.choose_keys(times);
        }
    }

    pub(super) fn commit_group(
        &mut self,
        source: Source<'_>,
        grip: Grip,
        op: Op,
        action: &mut Action,
    ) {
        if source.read_only() || self.cancelled {
            return;
        }
        let picks = source.picks(&self.group.times);
        let Some(shown) = picks.preview(source.entity, op) else {
            return;
        };
        action.edit = picks.edit(source.arena, source.entity.id(), op);
        if action.edit.is_none() {
            return;
        }
        let to = |time: Time| {
            let index = self.group.times.binary_search(&time).ok()?;
            Some(shown.times[index])
        };
        if let Grip::Key(time) = grip
            && let Some(time) = to(time)
        {
            action.frame = Some(source.snap(anim::frame_index(time, source.rate) as f64));
        }
        self.selected = self.selected.and_then(|pick| to(pick.time)).map(Pick::key);
        self.group.times = shown.times;
        action.shown = Some(shown.curve);
    }
}
