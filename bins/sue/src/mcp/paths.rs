//! Explicit layer-space drawing. Sue's SVG reader flattens the curves,
//! the brush engine lays coverage and one raster edit records the batch.
use super::{Answer, EntityId, Json, Tool, err, json, tool};
use sue_brush::paint::{
    finish::Field,
    lay::{Lay, lay_field},
};
use sue_core::{Arena, CHILD, PixelFormat, RasterTile2D, txn::RasterEdit};
use sue_model::{BlendMode, class, picture};
use sue_paint::{anim, brush::engine, color, doc, three, vector};
use sue_wm::icons::path::{self, Point, Polyline, Segment};
use sue_wm::{AppletContext, ArenaEdit};

mod fill;
mod stroke;
#[cfg(test)]
mod tests;

const PATHS: usize = 128;
const BYTES: usize = 65_536;
const COORD: f32 = 80_000.;
const TRAVEL: f64 = 65_536.;

pub(super) fn path_tool() -> Tool {
    let color = json!({"type":"string","pattern":"^#[0-9a-fA-F]{6}([0-9a-fA-F]{2})?$"});
    let unit = json!({"type":"number","minimum":0,"maximum":1});
    let path = json!({
        "type":"object", "required":["d"], "additionalProperties":false,
        "anyOf":[{"required":["fill"]},{"required":["stroke"]}],
        "properties":{
            "d":{"type":"string","maxLength":BYTES,
                "description":"Absolute M x y, L x y, Q cx cy x y, C x1 y1 x2 y2 x y, Z. Repeat coordinate groups or start a new contour with M. Coordinates up to +/-80000."},
            "fill":color, "stroke":color,
            "opacity":{"type":"number","minimum":0,"maximum":1,"description":"Multiply the fill and stroke alpha separately. Default 1."},
            "width":{"type":"number","minimum":0.1,"maximum":256,"description":"Stroke diameter in layer pixels. Default 2."},
            "pressure":{"type":"array","minItems":2,"maxItems":64,
                "description":"Stroke knots [arc length fraction, pressure], strictly increasing from 0 to 1. Repeats on each contour. Example [[0,0],[0.4,1],[1,0.1]]. Default full pressure.",
                "items":{"type":"array","minItems":2,"maxItems":2,"items":unit}},
            "preset":{"type":"string","description":"Optional exact painting preset ID from sue_ink list, e.g. sue.pen.g_pen. Uses that brush's dynamics. Omit for a precise round stroke with width scaled by pressure."}
        }
    });
    tool(
        "sue_path",
        concat!(
            "Paint ordered SVG-style paths directly on a visible, unlocked RGBA8 drawing layer, in one undo step. ",
            "Use source pixels from top left, right and down, independent of canvas transforms and UI selection. ",
            "Give fill or stroke or both as #RRGGBB or #RRGGBBAA. Each path fills first (even-odd, open contours implicitly closed), then strokes (Z closes). ",
            "Edges antialias and clip at the raster. Limit 128 paths, 512 contours, 8192 segments and 65536 pixels of stroke travel. ",
            "Returns changed_pixels and bounds [left,top,right,bottom] with exclusive right and bottom, or null for no change."
        ),
        json!({
            "layer":{"type":"string","format":"uuid","description":"Drawing layer UUID from sue_layer."},
            "paths":{"type":"array","minItems":1,"maxItems":PATHS,"items":path},
            "seed":{"type":"integer","minimum":0,"maximum":u32::MAX,"description":"For repeatable preset grain."}
        }),
        &["layer", "paths"],
        |s, a| s.on_picture(a, run),
    )
}

#[derive(Clone, Copy)]
struct Paint {
    rgb: [f32; 3],
    alpha: f32,
}

impl Paint {
    fn read(value: &Json, opacity: f32) -> Result<Self, String> {
        let message = "Use #RRGGBB or #RRGGBBAA for colors.";
        let text = value
            .as_str()
            .and_then(|s| s.strip_prefix('#'))
            .filter(|s| matches!(s.len(), 6 | 8) && s.bytes().all(|c| c.is_ascii_hexdigit()))
            .ok_or(message)?;
        let rgb = color::unit(color::parse_hex(&text[..6]).ok_or(message)?);
        let alpha = if text.len() == 8 {
            f32::from(u8::from_str_radix(&text[6..], 16).map_err(|_| message)?) / 255.
        } else {
            1.
        };
        Ok(Self {
            rgb,
            alpha: alpha * opacity,
        })
    }

    fn lay(self) -> Lay {
        Lay::Paint {
            color: self.rgb,
            opacity: self.alpha,
            mode: BlendMode::Normal,
        }
    }
}

#[derive(Default)]
struct Budget {
    contours: usize,
    segments: usize,
    points: usize,
    travel: f64,
    brush_work: f64,
    ink_tiles: usize,
    fill_pixels: u64,
    crossings: u64,
}

fn number(v: &Json, low: f64, high: f64, what: &str) -> Result<f64, String> {
    v.as_f64()
        .filter(|n| (low..=high).contains(n))
        .ok_or_else(|| format!("{what} must be between {low} and {high}."))
}

/// Check commands and coordinates before subdividing. The shared reader
/// also supports relative moves and arcs, outside this tool's contract.
fn contours(data: &Json, budget: &mut Budget) -> Result<Vec<Polyline>, String> {
    let d = data
        .as_str()
        .filter(|s| !s.trim().is_empty() && s.len() <= BYTES)
        .ok_or("Supply d as path data of 1 to 65536 bytes.")?;
    if let Some((i, _)) = d.bytes().enumerate().find(|&(_, c)| {
        c.is_ascii_alphabetic() && !matches!(c, b'M' | b'L' | b'Q' | b'C' | b'Z' | b'e' | b'E')
    }) {
        return Err(format!(
            "Unsupported command at byte {i}. Use absolute M, L, Q, C and Z."
        ));
    }
    let paths =
        path::parse(d).map_err(|e| format!("Invalid d at byte {} ({:?}).", e.at, e.fault))?;
    if paths.is_empty() {
        return Err("Draw at least one segment after M. Use M x y Z for a dot.".into());
    }
    budget.contours += paths.len();
    budget.segments += paths.iter().map(|p| p.segments.len()).sum::<usize>();
    if budget.contours > 512 || budget.segments > 8192 {
        return Err("Split the batch into at most 512 contours and 8192 segments.".into());
    }
    let valid = |p: Point| p.iter().all(|v| v.abs() <= COORD);
    let mut lines = Vec::with_capacity(paths.len());
    for p in paths {
        if !valid(p.start)
            || !p.segments.iter().all(|s| match *s {
                Segment::Line(a) => valid(a),
                Segment::Quad(a, b) => valid(a) && valid(b),
                Segment::Cubic(a, b, c) => valid(a) && valid(b) && valid(c),
                Segment::Arc { .. } => false,
            })
        {
            return Err("Keep all endpoints and control points within +/-80000 pixels.".into());
        }
        let line = p.flatten(0.02);
        budget.points += line.points.len();
        if budget.points > 131_072 {
            return Err("Too many curve subdivisions. Split the batch.".into());
        }
        lines.push(line);
    }
    Ok(lines)
}

struct Path {
    lines: Vec<Polyline>,
    fill: Option<Paint>,
    stroke: Option<stroke::Stroke>,
}

impl Path {
    fn read(value: &Json, budget: &mut Budget) -> Result<Self, String> {
        let fields = value.as_object().ok_or("Each path must be an object.")?;
        for name in fields.keys() {
            match name.as_str() {
                "width" | "pressure" | "preset" if !fields.contains_key("stroke") => {
                    return Err(format!("Supply stroke to use {name}."));
                }
                "d" | "stroke" | "fill" | "opacity" | "width" | "pressure" | "preset" => (),
                _ => return Err(format!("Unknown path field {name}.")),
            }
        }
        let opacity = value
            .get("opacity")
            .map_or(Ok(1.), |v| number(v, 0., 1., "opacity"))? as f32;
        let lines = contours(&value["d"], budget)?;
        let fill = value
            .get("fill")
            .map(|v| Paint::read(v, opacity))
            .transpose()?;
        let stroke = value
            .get("stroke")
            .map(|v| stroke::Stroke::read(value, Paint::read(v, opacity)?, &lines, budget))
            .transpose()?;
        if fill.is_none() && stroke.is_none() {
            return Err("Supply fill or stroke or both.".into());
        }
        if fill.is_some() && !lines.iter().any(|l| l.points.len() >= 3) {
            return Err(
                "A fill needs at least three distinct points or a curve enclosing an area.".into(),
            );
        }
        Ok(Self {
            lines,
            fill,
            stroke,
        })
    }
}

fn available(arena: &Arena, picture: EntityId, mut id: EntityId) -> Result<(), String> {
    let locked_exposure = anim::timeline(arena, picture).is_some_and(|s| {
        s.tracks.iter().any(|t| {
            t.locked && anim::setup::is_cel_track(t) && t.clips().iter().any(|c| c.source == id)
        })
    });
    if locked_exposure || !anim::editing::range::layer_editable(arena, id) {
        return Err("The layer, picture, enclosing folder or timeline track is locked.".into());
    }
    for _ in 0..=32 {
        if arena.relations().sources(id, CHILD) != [picture] {
            return Err("Choose a layer and folders of the current picture.".into());
        }
        let entity = arena.get_by_id(id).map_err(err)?;
        let style = picture::LayerStyle::of(entity);
        if !style.visible || style.opacity <= 0. {
            return Err(format!("{} is hidden.", entity.name()));
        }
        match arena.relations().sources(id, doc::MEMBER).as_slice() {
            [] => return Ok(()),
            [parent] if doc::is_folder(arena, *parent) => id = *parent,
            _ => return Err("Invalid folder membership.".into()),
        }
    }
    Err("Cyclic or excessively deep folders.".into())
}

struct Drawing {
    raster: RasterTile2D,
    keep_alpha: bool,
    rects: Vec<[i32; 4]>,
}

impl Drawing {
    fn lay(&mut self, field: &Field, lay: Lay) -> Result<(), String> {
        let r = field.rect;
        if r.x1 <= 0
            || r.y1 <= 0
            || r.x0 >= self.raster.width() as i32
            || r.y0 >= self.raster.height() as i32
        {
            return Ok(());
        }
        if let Some(rect) =
            lay_field(field, &mut self.raster, [0; 2], lay, self.keep_alpha).map_err(err)?
        {
            self.rects.push([rect.x0, rect.y0, rect.x1, rect.y1]);
        }
        Ok(())
    }
}

fn draw(arena: &Arena, pic: EntityId, a: &Json) -> Result<(RasterEdit, Json), String> {
    let id = a["layer"]
        .as_str()
        .and_then(|s| {
            s.parse::<EntityId>()
                .ok()
                .filter(|id| !id.is_nil() && s.eq_ignore_ascii_case(&id.to_string()))
        })
        .ok_or("Supply a drawing layer UUID.")?;
    if picture::picture_of(arena, id) != Some(pic) {
        return Err("Choose a layer in the current picture.".into());
    }
    available(arena, pic, id)?;
    if let Some(camera) = three::world::owner(arena, id) {
        available(arena, pic, camera)?;
    }
    let entity = arena.get_by_id(id).map_err(err)?;
    if !matches!(entity.class(), class::LAYER | class::IMAGE)
        || picture::LayerKind::of(entity) != picture::LayerKind::Raster
        || entity.property("sue_paint.file_object").is_some()
        || entity.property(doc::linked::SOURCE).is_some()
        || vector::is_vector(arena, id)
    {
        return Err("Choose a raster drawing layer. Linked objects and vector layers cannot take raster paths.".into());
    }
    let before = doc::raster(arena, id)
        .filter(|r| r.format() == PixelFormat::Rgba8)
        .ok_or("The layer must have RGBA8 pixels.")?;
    if before.width().max(before.height()) > doc::MAX_SIDE
        || u64::from(before.width()) * u64::from(before.height()) > 67_108_864
    {
        return Err("The source layer is too large for a path batch.".into());
    }
    let seed = match a.get("seed") {
        Some(v) => v
            .as_u64()
            .and_then(|n| u32::try_from(n).ok())
            .ok_or("Expected an unsigned 32-bit seed.")?,
        None => (id.to_u128() as u32).wrapping_add(entity.revision() as u32),
    };
    let values = a["paths"]
        .as_array()
        .filter(|v| (1..=PATHS).contains(&v.len()))
        .ok_or("Supply 1 to 128 paths.")?;
    let mut budget = Budget::default();
    let paths = values
        .iter()
        .enumerate()
        .map(|(i, value)| Path::read(value, &mut budget).map_err(|e| format!("paths[{i}] {e}")))
        .collect::<Result<Vec<_>, _>>()?;

    // Work on a copy-on-write raster until the entire batch succeeds.
    // Wet presets see all the earlier paint, including their own fill.
    let mut drawing = Drawing {
        raster: before.clone(),
        keep_alpha: picture::is_alpha_locked(entity),
        rects: Vec::new(),
    };
    for (i, path) in paths.iter().enumerate() {
        if let Some(paint) = path.fill.filter(|p| p.alpha > 0.) {
            fill::draw(&mut drawing, &path.lines, paint, &mut budget)
                .map_err(|e| format!("paths[{i}] {e}"))?;
        }
        if let Some(stroke) = &path.stroke {
            stroke
                .draw(&mut drawing, &path.lines, seed, i, &mut budget)
                .map_err(|e| format!("paths[{i}] {e}"))?;
        }
    }
    let label = sue_lang::tr!("paint", "brush");
    let edit = engine::edit_between(id, &label, before, &drawing.raster, &drawing.rects);
    let (changed, bounds) = changes(&edit);
    Ok((
        edit,
        json!({
            "picture":pic.to_string(),"layer":id.to_string(),"seed":seed,
            "paths":paths.len(),"contours":budget.contours,"alpha_locked":drawing.keep_alpha,
            "changed_pixels":changed,"bounds":bounds
        }),
    ))
}

/// Report actual pixel changes, excluding holes, clipped strokes,
/// unaffected alpha-locked pixels and identical overpainting.
fn changes(edit: &RasterEdit) -> (usize, Option<[u32; 4]>) {
    let mut count = 0;
    let mut bounds = [u32::MAX, u32::MAX, 0, 0];
    for patch in edit.patches() {
        for (i, (old, new)) in patch
            .before
            .as_chunks::<4>()
            .0
            .iter()
            .zip(patch.after.as_chunks::<4>().0)
            .enumerate()
        {
            if old != new {
                let x = patch.x + i as u32 % patch.width;
                let y = patch.y + i as u32 / patch.width;
                bounds = [
                    bounds[0].min(x),
                    bounds[1].min(y),
                    bounds[2].max(x + 1),
                    bounds[3].max(y + 1),
                ];
                count += 1;
            }
        }
    }
    (count, (count != 0).then_some(bounds))
}

fn run(cx: &mut AppletContext<'_>, pic: EntityId, a: &Json) -> Answer {
    let (edit, report) = draw(cx.arena(), pic, a)?;
    if !edit.is_empty() {
        cx.apply(ArenaEdit(edit)).map_err(err)?;
    }
    Ok(report)
}
