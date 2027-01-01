//! Lines in other colors, of another width or with another brush: what
//! Tool Property asks of the lines the Object tool has picked.

use std::sync::Arc;

use sue_brush::input::{Device, Kind as Phase, Pipeline, Sample, Settings};
use sue_brush::paint::registry;
use sue_model::brush::param;

use super::brush::{Brush, Brushed, Reading, Spot, Turned, ended};
use super::cell::Cell;
use super::fit::{fitted, fitted_pens};
use super::line::{Knot, Line};
use super::pick::Placed;
use crate::brush::engine;
use crate::vector::LineBrush;

/// How wide lines are to be at their widest.
#[derive(Clone, Debug, PartialEq)]
pub enum Size {
    /// So many times as wide as each of them is.
    Times(f64),
    /// Each as wide as so many units of a cell.
    Wide(Cell, f64),
}

/// What is to be different about some lines. What takes away stays as it
/// is, and a filled shape has a color and an opacity alone.
#[derive(Clone, Debug, Default)]
pub struct Restyle {
    /// The main color (sRGB, 0 to 1).
    pub main: Option<[f32; 3]>,
    /// The sub color, of lines whose brush lays two.
    pub sub: Option<[f32; 3]>,
    /// The opacity, 0 to 1.
    pub opacity: Option<f32>,
    /// The width.
    pub size: Option<Size>,
    /// The brush they are to be drawn with, along the way they go and as
    /// wide as they are.
    pub brush: Option<Arc<LineBrush>>,
}

impl Restyle {
    /// The change of both, `later` where the two ask for the same.
    #[must_use]
    pub fn then(self, later: Self) -> Self {
        Self {
            main: later.main.or(self.main),
            sub: later.sub.or(self.sub),
            opacity: later.opacity.or(self.opacity),
            size: later.size.or(self.size),
            brush: later.brush.or(self.brush),
        }
    }

    /// `lines`, in the order they were drawn, as they are to be.
    #[must_use]
    pub fn of(&self, lines: &[Placed]) -> Vec<(Cell, Line)> {
        let mut out: Vec<(Cell, Line)> = Vec::with_capacity(lines.len());
        let mut from = 0;
        while from < lines.len() {
            // All parts of a stroke at once.
            let stroke = lines[from].1.stroke();
            let many = lines[from + 1..]
                .iter()
                .take_while(|(_, line)| stroke.is_some() && line.stroke() == stroke)
                .count();
            let parts = &lines[from..=from + many];
            from += parts.len();
            let times = self.times(parts);
            let first = out.len();
            for (home, line) in parts {
                let mut line = self.one(line, times);
                let last = out[first..]
                    .last()
                    .and_then(|(_, last)| last.brushed.as_ref());
                if let (Some(last), Some(brushed)) = (last, &mut line.brushed)
                    && last.goes_on
                    && (times != 1.0 || self.brush.is_some())
                    && let Some(before) = out.last().and_then(|(_, last)| ended(last))
                {
                    // It goes on with other dabs than it did.
                    *brushed = Arc::new(Brushed {
                        before,
                        ..(**brushed).clone()
                    });
                }
                out.push(((**home).clone(), line));
            }
        }
        out
    }

    /// How many times as wide the stroke `parts` is to be.
    fn times(&self, parts: &[Placed]) -> f64 {
        match &self.size {
            None => 1.0,
            Some(Size::Times(times)) => *times,
            Some(Size::Wide(cell, wide)) => {
                let now = (parts.iter())
                    .filter_map(|(home, line)| Some(widest(line) * home.map(cell)?.scale))
                    .fold(0.0, f64::max);
                if now > 0.0 { wide / now } else { 1.0 }
            }
        }
    }

    fn one(&self, line: &Line, times: f64) -> Line {
        let mut out = line.clone();
        if line.kind.erases() {
            return out;
        }
        out.color = self.main.unwrap_or(line.color);
        if let Some(brush) = &self.brush
            && !line.kind.is_filled()
        {
            out = redrawn(&out, brush).unwrap_or(out);
        }
        if let (Some(sub), Some(brushed)) = (self.sub, &mut out.brushed) {
            *brushed = Arc::new(Brushed {
                sub,
                ..(**brushed).clone()
            });
        }
        if let Some(opacity) = self.opacity {
            out.opacity = opacity.clamp(0.0, 1.0);
        }
        if times != 1.0 && times.is_finite() && times > 0.0 && !line.kind.is_filled() {
            for knot in &mut out.knots {
                knot.radius = Knot {
                    radius: knot.radius * times,
                    ..*knot
                }
                .kept()
                .radius;
            }
            if let Some(brushed) = &mut out.brushed {
                let reach = brushed
                    .reach_along(&out.knots)
                    .max(brushed.reach * times.min(1.0));
                *brushed = Arc::new(Brushed {
                    reach,
                    ..(**brushed).clone()
                });
            }
        }
        out
    }
}

/// How wide `line` is at its widest, in units of its cell.
#[must_use]
pub fn widest(line: &Line) -> f64 {
    (line.knots.iter().step_by(2).map(|knot| knot.radius)).fold(0.0, f64::max) * 2.0
}

/// `line` as the pen would have drawn it with `brush`: along the same way,
/// pressed as hard at each place as the line is wide there. `None` when it
/// is no line to draw.
fn redrawn(line: &Line, brush: &LineBrush) -> Option<Line> {
    let wide = widest(line);
    // One pixel of the screen where it was drawn.
    let unit = line.brushed.as_ref().map_or(1.0, |brushed| brushed.unit);
    let size = (wide / unit) as f32;
    if size <= 0.0 || !size.is_finite() {
        return None;
    }
    let whole = (!engine::is_plain(&brush.preset)).then(|| Brush::of(brush.clone()));
    let mut preset = match &whole {
        Some(whole) => whole.for_pen()?,
        None => brush.preset.clone(),
    };
    preset.set(param::SIZE, size);
    // The way is there already, and how it begins and ends with it.
    preset.input.stabilization = 0;
    preset.input.flick = false;
    preset.taper = Default::default();
    let mut settings = Settings::new(Device::Pen);
    settings.step = Some((size * 0.05).clamp(0.5, 4.0));
    settings.seed = line.order as u64;
    let way = dense(line, unit);
    let off = way.first()?.at;
    let mut pipeline = Pipeline::new(&preset, &registry(), settings);
    let (mut time, mut last) = (0.0, off);
    for (at, knot) in way.iter().enumerate() {
        // As fast as a hand that takes its time.
        time += (knot.at[0] - last[0]).hypot(knot.at[1] - last[1]) / unit / 600.0 + 1e-4;
        last = knot.at;
        let place = [0, 1].map(|axis| ((knot.at[axis] - off[axis]) / unit) as f32);
        let kind = if at == 0 { Phase::Down } else { Phase::Move };
        let mut sample = Sample::new(kind, place, time);
        sample.pressure = Some((knot.radius * 2.0 / wide).clamp(0.0, 1.0) as f32);
        pipeline.push(sample);
        if at + 1 == way.len() {
            sample.kind = Phase::Up;
            sample.time += 1e-4;
            pipeline.push(sample);
        }
    }
    let reading = match &whole {
        Some(whole) => Some(Reading::new(whole, pipeline.extra_keys(), 0.0)?),
        None => None,
    };
    let still = Turned::of([[1.0, 0.0], [0.0, 1.0]]);
    let spots: Vec<Spot> = (pipeline.take_committed().iter())
        .map(|point| {
            let at = [0, 1].map(|axis| f64::from(point.pos[axis]) * unit + off[axis]);
            let mut knot = Knot::new(at, f64::from(point.size.max(0.0)) * 0.5 * unit);
            knot.strength = match &reading {
                Some(reading) => reading.strength(point),
                None => {
                    let dabs = (point.size / point.spacing.max(1e-3)).max(1.0);
                    let flow = 1.0 - (1.0 - point.flow.clamp(0.0, 1.0)).powf(dabs);
                    (point.opacity * point.density * flow).clamp(0.0, 1.0)
                }
            };
            let pen = reading.as_ref().map(|reading| reading.pen(point, &still));
            (knot, pen.unwrap_or_default())
        })
        .collect();
    let Some((whole, reading)) = whole.zip(reading) else {
        let path: Vec<Knot> = spots.into_iter().map(|(knot, _)| knot).collect();
        return Some(Line {
            knots: fitted(&path),
            brushed: None,
            hardness: preset.value(param::HARDNESS).unwrap_or(1.0),
            opacity: 1.0,
            ..line.clone()
        });
    };
    let (knots, pens) = fitted_pens(&spots);
    let was = line.brushed.as_deref();
    let brushed = Brushed {
        paper: was.map_or([0.0; 2], |was| was.paper),
        goes_on: line.part > 0 && was.is_some_and(|was| was.goes_on),
        ..Brushed::new(
            whole,
            was.map_or(settings.seed, |was| was.seed),
            was.map_or(line.color, |was| was.sub),
            &Cell::default(),
            unit,
        )
    }
    .along(&knots, &pens);
    Some(Line {
        knots,
        brushed: Some(Arc::new(brushed)),
        hardness: 1.0,
        opacity: reading.opacity(),
        ..line.clone()
    })
}

/// The way of `line` as close together as a pen's samples lie, where a
/// pixel of the screen is `unit` units.
fn dense(line: &Line, unit: f64) -> Vec<Knot> {
    let mut out: Vec<Knot> = Vec::new();
    for knot in line.flattened() {
        if let Some(last) = out.last().copied() {
            let long = (knot.at[0] - last.at[0]).hypot(knot.at[1] - last.at[1]) / unit;
            let steps = (long / 3.0).ceil().clamp(1.0, 4000.0) as u32;
            out.extend((1..steps).map(|step| last.mix(&knot, f64::from(step) / f64::from(steps))));
        }
        out.push(knot);
    }
    out
}

#[cfg(test)]
mod tests;
