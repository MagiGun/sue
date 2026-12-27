//! Arc-length pressure along the flattened centerline. Plain ink uses
//! Sue's exact swept discs. A named sub tool replays pen input with its
//! own tip, texture, dynamics and, for wet media, the current backdrop.
use super::*;
use sue_brush::{
    buffer::{Combine, StrokeBuffer, TILE},
    input::{Device, Kind, RATE, Sample, Settings},
    paint::{Colors, wet::RasterBackdrop},
    presets,
    raster::{Disc, PixelRect, RoundTip},
    replay::{self, StoredStroke},
};
use sue_model::{
    BrushPreset,
    brush::{EngineKind, param},
};
use sue_paint::tools::Tool as PaintTool;

pub(super) struct Stroke {
    paint: Paint,
    width: f32,
    knots: Vec<[f64; 2]>,
    preset: Option<BrushPreset>,
}

fn pressure(value: Option<&Json>) -> Result<Vec<[f64; 2]>, String> {
    let Some(value) = value else {
        return Ok(vec![[0., 1.], [1., 1.]]);
    };
    let knots = value
        .as_array()
        .filter(|a| (2..=64).contains(&a.len()))
        .ok_or("Use 2 to 64 [fraction, pressure] knots.")?;
    let mut out = Vec::with_capacity(knots.len());
    let mut previous = -1.;
    for knot in knots {
        let pair = knot
            .as_array()
            .filter(|v| v.len() == 2)
            .ok_or("Expected [fraction, pressure].")?;
        let at = number(&pair[0], 0., 1., "fraction")?;
        if at <= previous {
            return Err("Pressure fractions must increase strictly.".into());
        }
        out.push([at, number(&pair[1], 0., 1., "pressure")?]);
        previous = at;
    }
    if out[0][0] != 0. || previous != 1. {
        return Err("The pressure curve must start at fraction 0 and end at 1.".into());
    }
    Ok(out)
}

fn distance(a: Point, b: Point) -> f64 {
    (f64::from(a[0]) - f64::from(b[0])).hypot(f64::from(a[1]) - f64::from(b[1]))
}

fn length(line: &Polyline) -> f64 {
    line.edges()
        .map(|(i, j)| distance(line.points[i], line.points[j]))
        .sum()
}

fn between(a: Point, b: Point, t: f64) -> Point {
    if t >= 1. {
        return b;
    }
    [0, 1].map(|i| (f64::from(a[i]) * (1. - t) + f64::from(b[i]) * t) as f32)
}

impl Stroke {
    pub(super) fn read(
        value: &Json,
        paint: Paint,
        lines: &[Polyline],
        budget: &mut Budget,
    ) -> Result<Self, String> {
        let width = value
            .get("width")
            .map_or(Ok(2.), |n| number(n, 0.1, 256., "width"))?;
        let knots = pressure(value.get("pressure"))?;
        let preset = match value.get("preset") {
            None => None,
            Some(v) => {
                let p = v
                    .as_str()
                    .and_then(presets::find)
                    .ok_or("Unknown preset. Use an exact painting ID from sue_ink list.")?;
                if p.erase || matches!(p.engine, EngineKind::Blend(_)) {
                    return Err(
                        "Choose a painting preset. Erasers and blenders are unsupported.".into(),
                    );
                }
                Some(p)
            }
        };
        for line in lines {
            let len = length(line);
            budget.travel += len;
            // Bound the work of many short, very wide capsules as well
            // as the travel of long lines. Presets resample by size.
            let step = if preset.is_some() {
                (width * 0.05).clamp(0.25, 2.)
            } else {
                32.
            };
            let count = (line.points.len() + knots.len()) as f64 + (len / step).ceil();
            let side = width + 4.;
            budget.brush_work += count * side * side + 2. * len * side;
            if budget.travel > TRAVEL || budget.brush_work > 134_217_728. {
                return Err("Too much brush travel or coverage. Split the path batch.".into());
            }
        }
        Ok(Self {
            paint,
            width: width as f32,
            knots,
            preset,
        })
    }

    /// Keep every vertex and every pressure knot. In particular a straight
    /// two-point line can swell and taper independently of its endpoints.
    fn contacts(&self, line: &Polyline, spacing: f64) -> Vec<(Point, f32)> {
        let mut points = vec![(line.points[0], self.knots[0][1] as f32)];
        let total = length(line);
        let mut offset = 0.;
        let mut next = 1;
        for (i, j) in line.edges() {
            let (a, b) = (line.points[i], line.points[j]);
            let span = distance(a, b);
            if span == 0. {
                continue;
            }
            let steps = (span / spacing).ceil() as usize;
            for k in 1..=steps {
                let t = k as f64 / steps as f64;
                let fraction = (offset + t * span) / total;
                while next + 1 < self.knots.len() && self.knots[next][0] <= fraction {
                    let [at, p] = self.knots[next];
                    if at < fraction {
                        let local = ((at * total - offset) / span).clamp(0., 1.);
                        points.push((between(a, b, local), p as f32));
                    }
                    next += 1;
                }
                let [lo, p0] = self.knots[next - 1];
                let [hi, p1] = self.knots[next];
                let u = ((fraction - lo) / (hi - lo)).clamp(0., 1.);
                points.push((between(a, b, t), (p0 + (p1 - p0) * u) as f32));
            }
            offset += span;
        }
        points
    }

    fn round(&self, drawing: &mut Drawing, lines: &[Polyline]) -> Result<(), String> {
        let mut buffer = StrokeBuffer::new(Combine::Max);
        for line in lines {
            let mut discs: Vec<Disc> = vec![];
            for (at, pressure) in self.contacts(line, 32.) {
                let radius = pressure * self.width * 0.5;
                // The engine fades very thin ink. Split at the transition
                // so just the hairline fades, not the entire taper.
                if let Some(prev) = discs.last() {
                    let min = Disc::THINNEST;
                    if (prev.radius - min) * (radius - min) < 0. {
                        let t = (min - prev.radius) / (radius - prev.radius);
                        discs.push(Disc::new(between(prev.at, at, f64::from(t)), min, 1.));
                    }
                }
                discs.push(Disc::new(at, radius, 1.));
            }
            buffer.committed().polyline(&discs, RoundTip::hard(1.25));
        }
        for (_, rect) in buffer.take_dirty_rects() {
            drawing.lay(&Field::from_coverage(&buffer, rect), self.paint.lay())?;
        }
        Ok(())
    }

    pub(super) fn draw(
        &self,
        drawing: &mut Drawing,
        lines: &[Polyline],
        seed: u32,
        index: usize,
        budget: &mut Budget,
    ) -> Result<(), String> {
        if self.paint.alpha == 0. {
            return Ok(());
        }
        let Some(preset) = &self.preset else {
            return self.round(drawing, lines);
        };
        let tool = presets::tool_of(preset)
            .and_then(PaintTool::from_id)
            .ok_or("Missing preset tool.")?;
        let sub = tool
            .sub_tools()
            .into_iter()
            .find(|s| s.name == preset.name)
            .ok_or("Missing preset tip.")?;
        let mut brush = engine::line_brush(&sub.tip, Some(preset));
        let alpha = self.paint.alpha * brush.preset.value(param::OPACITY).unwrap_or(1.);
        brush
            .preset
            .set(param::SIZE, self.width)
            .set(param::OPACITY, alpha);
        let resources = brush.resources();
        let hash = brush.hash();
        for (part, line) in lines.iter().enumerate() {
            let points = self.contacts(line, 2.);
            let device = if points.iter().all(|p| p.1 == points[0].1) {
                Device::Constant(points[0].1)
            } else {
                Device::Pen
            };
            let mut settings = Settings::new(device);
            let n = (u64::from(seed) << 16) | ((index as u64) << 9) | part as u64;
            settings.seed = n.wrapping_add(1).wrapping_mul(0x9e37_79b9_7f4a_7c15);
            let rgb = self.paint.rgb;
            let mut input = StoredStroke::new(
                replay::ENGINE,
                hash,
                &settings,
                Colors {
                    main: rgb,
                    sub: rgb,
                },
                vec![],
            );
            for (i, &(xy, p)) in points.iter().enumerate() {
                let kind = if i == 0 { Kind::Down } else { Kind::Move };
                input
                    .samples
                    .push(Sample::new(kind, xy, i as f64 / RATE).pressing(p));
            }
            input.samples.push(Sample::new(
                Kind::Up,
                points[points.len() - 1].0,
                points.len() as f64 / RATE,
            ));
            let backdrop = RasterBackdrop {
                raster: &drawing.raster,
                origin: [0; 2],
            };
            let mut mark = replay::painted(
                &input,
                &brush.preset,
                resources.clone(),
                None,
                Some(&backdrop),
            )
            .map_err(err)?;
            if let Some(reason) = mark.failure() {
                return Err(reason.into());
            }
            let keys = mark.take_dirty();
            budget.ink_tiles += keys.len();
            if budget.ink_tiles > 16384 {
                return Err("Too much brush coverage. Split the path batch.".into());
            }
            if mark.is_wet() {
                for r in mark
                    .merge(&mut drawing.raster, [0; 2], drawing.keep_alpha)
                    .map_err(err)?
                {
                    drawing.rects.push([r.x0, r.y0, r.x1, r.y1]);
                }
            } else {
                // A narrow diagonal can span a gigantic off-canvas box.
                // Finish only the touched tiles, including native edge effects.
                for key in keys {
                    let [x0, y0] = key.origin();
                    let rect = PixelRect {
                        x0,
                        y0,
                        x1: x0 + TILE,
                        y1: y0 + TILE,
                    };
                    let field = mark
                        .field(rect, false)
                        .ok_or("The brush could not paint this path.")?;
                    drawing.lay(&field, mark.lay())?;
                }
            }
        }
        Ok(())
    }
}
