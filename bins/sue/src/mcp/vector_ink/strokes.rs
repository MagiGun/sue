//! Input points are editable pressure knots. The normal vector figure
//! tool supplies intermediate pen packets along the same polyline.
use super::*;
use sue_brush::{input::Device, replay};
use sue_model::{AttributeData, Domain, PrimKind};
use sue_paint::color;
use vector::{CONTROL, CORNER, Line};

pub(super) const BATCH: usize = 64;
pub(super) const CONTROL_LIMIT: usize = 4096;
// Keep authored keys within the limits of the inbetween planner.
pub(super) const LINES: usize = 256;
pub(super) const SAMPLES: usize = 131_072;
const TEXT: usize = 8 * 1024 * 1024;
const BUDGET: &str =
    "Vector layer exceeds 256 strokes, 131072 stored points or 8 MiB of brush data.";

fn rgba(value: Option<&Json>) -> Result<([f32; 3], f32), String> {
    let Some(value) = value else {
        return Ok(([0.; 3], 1.));
    };
    let message = "Use sRGB #RRGGBB or #RRGGBBAA with nonzero alpha.";
    let hex = value
        .as_str()
        .and_then(|s| s.strip_prefix('#'))
        .filter(|s| matches!(s.len(), 6 | 8) && s.bytes().all(|b| b.is_ascii_hexdigit()))
        .ok_or(message)?;
    let rgb = color::parse_hex(&hex[..6]).ok_or(message)?;
    let alpha = if hex.len() == 8 {
        u8::from_str_radix(&hex[6..], 16).map_err(|_| message)?
    } else {
        255
    };
    if alpha == 0 {
        return Err(message.into());
    }
    Ok((color::unit(rgb), f32::from(alpha) / 255.))
}

#[derive(Default)]
struct Budget {
    controls: usize,
    travel: f32,
    coverage: f32,
}

fn line(args: &Json, size: [u32; 2], budget: &mut Budget) -> Result<Line, String> {
    fields(args, &["width", "color", "points", "closed", "corners"])?;
    let flag = |key: &str| {
        args.get(key).map_or(Ok(false), |v| {
            v.as_bool()
                .ok_or_else(|| format!("Use a boolean for {key}."))
        })
    };
    let closed = flag("closed")?;
    let corners = flag("corners")?;
    let diameter = args.get("width").map_or(Ok(3.), |v| {
        v.as_f64()
            .filter(|w| (0.1..=512.).contains(w))
            .ok_or("Use width from 0.1 to 512 pixels.")
    })? as f32;
    let (rgb, opacity) = rgba(args.get("color"))?;
    let values = args["points"]
        .as_array()
        .filter(|v| !v.is_empty())
        .ok_or("Supply at least one point.")?;
    budget.controls += values.len();
    if budget.controls > CONTROL_LIMIT {
        return Err("Supply at most 4096 input points per call.".into());
    }
    let mut points = Vec::with_capacity(values.len() + 1);
    let mut pressure = Vec::with_capacity(values.len() + 1);
    for (index, value) in values.iter().enumerate() {
        let point = value
            .as_array()
            .filter(|p| matches!(p.len(), 2 | 3))
            .ok_or("Use [x,y] or [x,y,pressure] points.")?;
        let coordinate = |axis: usize| {
            point[axis]
                .as_f64()
                .filter(|&n| n >= 0. && n < f64::from(size[axis]) && (n as f32) < size[axis] as f32)
                .map(|n| n as f32)
                .ok_or_else(|| {
                    format!(
                        "Point {index} must be inside the {} x {} layer.",
                        size[0], size[1]
                    )
                })
        };
        let at = [coordinate(0)?, coordinate(1)?];
        if points.last() == Some(&at) {
            return Err(format!(
                "Point {index} repeats the previous position. Supply a single point for a dot."
            ));
        }
        points.push(at);
        pressure.push(point.get(2).map_or(Ok(1.), |v| {
            v.as_f64()
                .filter(|p| (0.0..=1.0).contains(p))
                .ok_or("Use pressure from 0 to 1.")
        })? as f32);
    }
    if pressure.iter().all(|&p| p == 0.) {
        return Err("Supply at least one nonzero pressure.".into());
    }
    if closed {
        if !points
            .iter()
            .skip(2)
            .any(|&p| p != points[0] && p != points[1])
        {
            return Err("A closed stroke needs three distinct positions.".into());
        }
        if points.last() != points.first() {
            points.push(points[0]);
            pressure.push(pressure[0]);
        }
    }
    let length: f32 = points
        .windows(2)
        .map(|ab| (ab[1][0] - ab[0][0]).hypot(ab[1][1] - ab[0][1]))
        .sum();
    budget.travel += length;
    budget.coverage += (length + diameter) * diameter;
    if budget.travel > 65_536. || budget.coverage > 16_777_216. {
        return Err("Too much vector travel or brush coverage. Split the batch.".into());
    }
    let tip = brush::Tip {
        size: diameter,
        opacity,
        size_by: brush::Dynamics::pressure(0.),
        ..brush::Tip::default()
    };
    let mut line = vector::figure_engine_line(&points, tip, [rgb, [1.; 3]], true);
    let engine = line.engine.as_mut().ok_or("Missing vector pen.")?;
    engine.device = Device::Pen;
    // Mark only the user's points for Correct Line. Native interpolation
    // divides each segment into equal steps. A dot has a landing and lift.
    let mut start = 0;
    let mut knot = 0_usize;
    for (end, flag) in line.marks.iter_mut().enumerate() {
        if *flag & CONTROL == 0 {
            continue;
        }
        *flag = if corners { CONTROL | CORNER } else { CONTROL };
        let p = pressure[knot.saturating_sub(1)];
        let q = pressure[knot.min(pressure.len() - 1)];
        for i in start..end {
            let t = (i - start) as f32 / (end - start) as f32;
            engine.pen[i].pressure = Some(p + (q - p) * t);
        }
        engine.pen[end].pressure = Some(q);
        start = end;
        knot += 1;
    }
    engine.show(&mut line.samples);
    Ok(line)
}

pub(super) fn extend(args: &Json, size: [u32; 2], lines: &mut Vec<Line>) -> Result<(), String> {
    if args.get("strokes").is_none() && args["action"] != "append" {
        return Ok(());
    }
    let strokes = args["strokes"]
        .as_array()
        .filter(|v| (1..=BATCH).contains(&v.len()))
        .ok_or("Supply 1 to 64 strokes.")?;
    if lines.len() + strokes.len() > LINES {
        return Err(BUDGET.into());
    }
    let mut budget = Budget::default();
    let mut count: usize = lines.iter().map(|l| l.samples.len().max(2)).sum();
    for (i, value) in strokes.iter().enumerate() {
        let stroke = line(value, size, &mut budget).map_err(|e| format!("Stroke {i}. {e}"))?;
        count += stroke.samples.len();
        if count > SAMPLES {
            return Err(BUDGET.into());
        }
        lines.push(stroke);
    }
    Ok(())
}

fn check(geometry: &Geometry) -> Result<(), String> {
    if geometry.prims().len() > LINES
        || geometry.points().len() > SAMPLES
        || geometry.count(Domain::Vertex) > SAMPLES
    {
        return Err(BUDGET.into());
    }
    if geometry
        .prims()
        .iter()
        .any(|p| p.kind != PrimKind::Polyline)
    {
        return Err("Only native polyline strokes are supported.".into());
    }
    let mut bytes = 0;
    for (_, name, data) in geometry.attributes() {
        if let AttributeData::Text(values) = data {
            for text in values {
                bytes += text.len();
                if bytes > TEXT {
                    return Err(BUDGET.into());
                }
                if name == "copies" && text.len() > 256 {
                    return Err("Too many symmetry copies in a vector stroke.".into());
                }
            }
        }
    }
    Ok(())
}

pub(super) fn read(geometry: &Geometry) -> Result<Vec<Line>, String> {
    check(geometry)?;
    let mut lines = vector::lines(geometry);
    if let Some(AttributeData::Text(copies)) = geometry.attribute(Domain::Primitive, "copies") {
        // The reader expands an empty field to one identity copy. Keep
        // existing strokes in their original representation on append.
        for (line, value) in lines.iter_mut().zip(copies) {
            if value.is_empty() {
                line.copies.clear();
            }
        }
    }
    for line in &lines {
        if line.samples.is_empty()
            || !line.tip.size.is_finite()
            || !line.tip.opacity.is_finite()
            || !line.tip.taper_start.is_finite()
            || !line.tip.taper_end.is_finite()
            || !line.colors[0].iter().all(|n| n.is_finite())
            || line.samples.iter().any(|s| {
                !s.at.iter().all(|n| n.abs() <= 1_000_000.)
                    || !s.pressure.is_finite()
                    || !s.width.is_finite()
                    || !s.alpha.is_finite()
            })
        {
            return Err("This vector layer contains invalid samples.".into());
        }
    }
    Ok(lines)
}

// A write must preserve all existing controls and recorded brushes. Refuse
// geometry with extra or unsupported attributes instead of normalizing it.
fn prefix(old: &Geometry, new: &Geometry) -> bool {
    if !new.points().starts_with(old.points())
        || !new.prims().starts_with(old.prims())
        || old
            .prims()
            .iter()
            .any(|p| old.prim_points(p) != new.prim_points(p))
    {
        return false;
    }
    old.attributes().all(|(domain, key, before)| {
        use AttributeData::{Float, Int, Text};
        match (before, new.attribute(domain, key)) {
            (
                Float {
                    width: w,
                    values: a,
                },
                Some(Float {
                    width: u,
                    values: b,
                }),
            ) => {
                w == u
                    && a.len() <= b.len()
                    && a.iter().zip(b).all(|(x, y)| x.to_bits() == y.to_bits())
            }
            (
                Int {
                    width: w,
                    values: a,
                },
                Some(Int {
                    width: u,
                    values: b,
                }),
            ) => w == u && b.starts_with(a),
            (Text(a), Some(Text(b))) if domain == Domain::Detail && key == "brushes" => {
                a == b
                    || a[0].is_empty()
                    || b[0]
                        .strip_prefix(a[0].as_str())
                        .is_some_and(|tail| tail.starts_with('\n'))
            }
            (Text(a), Some(Text(b))) => b.starts_with(a),
            _ => false,
        }
    })
}

pub(super) fn encode(lines: &[Line], old: Option<&Geometry>) -> Result<Geometry, String> {
    let geometry = vector::to_geometry(lines);
    check(&geometry)?;
    if old.is_some_and(|g| !prefix(g, &geometry)) {
        return Err(
            "This layer has unsupported vector data. Append to a new vector layer instead.".into(),
        );
    }
    Ok(geometry)
}

/// Render only new lines onto a private copy-on-write tile. Never replay
/// the artist's old strokes to update a neighboring stroke.
pub(super) fn paint(lines: &[Line], raster: &mut RasterTile2D) -> Result<Vec<[i32; 4]>, String> {
    let mut rects = Vec::new();
    for stroke in lines {
        let engine = stroke.engine.as_ref().ok_or("Missing vector pen.")?;
        let brush = engine.brush.as_ref().ok_or("Missing vector brush.")?;
        let changed = replay::paint(
            &engine.stored(stroke),
            &brush.preset,
            brush.resources(),
            raster,
            [0, 0],
            false,
        )
        .map_err(err)?;
        rects.extend(changed.into_iter().map(|r| [r.x0, r.y0, r.x1, r.y1]));
    }
    Ok(rects)
}
