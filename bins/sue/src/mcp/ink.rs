//! Local pen input for an existing Sue Paint raster. Validate the whole
//! request before painting and commit only the changed tiles, once.

use serde_json::{Value, json};
use sue_brush::input::{Device, Kind, RATE, Sample, Settings};
use sue_brush::paint::{Colors, wet::RasterBackdrop};
use sue_brush::presets;
use sue_brush::replay::{self, StoredStroke};
use sue_core::txn::RasterEdit;
use sue_core::{Arena, CHILD, EntityId, PixelFormat};
use sue_model::brush::param;
use sue_model::{BrushPreset, class, picture};
use sue_paint::{brush::engine, color, doc, three, tools::Tool, vector};
use sue_wm::{AppletContext, ArenaEdit};

mod medium;
mod pen;

const STROKES: usize = 64;
const POINTS: usize = 4096;
const MAX_SIZE: f64 = 512.;
const MAX_LENGTH: f64 = 65_536.;
const MAX_AREA: u64 = 16_777_216;

pub(super) fn schema() -> Value {
    let style = json!({
        "preset": {"type":"string", "description":"Exact ID from action=list. Defaults to the first Pen preset."},
        "bristles": {"type":"number","minimum":0,"maximum":1,"description":"Separation of hairs on a supported image tip. Look for bristles in action=list. Zero uses the original print."},
        "size": {"type":"number", "minimum":0.1, "maximum":MAX_SIZE, "description":"Diameter in layer pixels. Defaults to preset size."},
        "color": {"type":"string", "pattern":"^#[0-9a-fA-F]{6}$", "description":"sRGB #RRGGBB, default black."},
        "speed": {"type":"number", "minimum":100, "maximum":12000, "default":1500, "description":"Approximate travel in source pixels per second before tablet sampling."},
        "controls": pen::controls(),
        "medium": medium::schema(),
        "points": {
            "type":"array", "minItems":1, "maxItems":POINTS,
            "description":"One stroke. Use [x,y], [x,y,pressure], [x,y,pressure,tiltX,tiltY] or [x,y,pressure,tiltX,tiltY,twist]. Source pixels start at top left, right and down. Pressure is 0 to 1 (default 1). Tilt is -1 to 1 per axis. Twist is 0 to 360 degrees. Omitted tilt and twist carry forward from upright, 0 degrees. One point makes a dot.",
            "items":{"type":"array", "minItems":2, "maxItems":6, "not":{"minItems":4,"maxItems":4},"items":{"type":"number"},
                "prefixItems":[{"type":"number", "minimum":0}, {"type":"number", "minimum":0}, {"type":"number", "minimum":0, "maximum":1},
                    {"type":"number","minimum":-1,"maximum":1},{"type":"number","minimum":-1,"maximum":1},{"type":"number","minimum":0,"maximum":360}]}
        }
    });
    let mut properties = style.clone();
    properties["action"] = json!({"type":"string", "enum":["paint","list"], "default":"paint"});
    properties["query"] = json!({"type":"string", "maxLength":128, "description":"For list only, match words in a preset's name, group or ID."});
    properties["layer"] = json!({"type":"string", "format":"uuid", "description":"Visible, unlocked raster layer in the current picture."});
    properties["seed"] = json!({"type":"integer", "minimum":0, "maximum":u32::MAX, "description":"Optional batch seed for reproducible texture and dynamics. Use the returned seed on another layer to repeat the same stroke or batch."});
    properties["strokes"] = json!({
        "type":"array", "minItems":1, "maxItems":STROKES,
        "description":"Instead of points, paint several strokes in order. Each can override preset, size, color, speed, bristles or individual controls and medium fields.",
        "items":{"type":"object", "properties":style, "additionalProperties":false, "required":["points"]}
    });
    json!({
        "name":"sue_ink",
        "description":"List or search Sue's built-in brush presets with action=list and optional query. To paint, give a layer UUID and either points or strokes. Coordinates must be inside the source raster. Up to 4096 points and 65536 pixels of travel per batch. Split very large marks. Changes share one undo step.",
        "inputSchema":{
            "type":"object", "additionalProperties":false, "properties":properties
        }
    })
}

fn fields(value: &Value, allowed: &[&str]) -> Result<(), String> {
    let object = value.as_object().ok_or("Expected an object.")?;
    if let Some(key) = object.keys().find(|key| !allowed.contains(&key.as_str())) {
        return Err(format!("Unexpected field {key:?}."));
    }
    Ok(())
}

fn list(args: &Value) -> Result<Value, String> {
    fields(args, &["action", "query"])?;
    let query = match args.get("query") {
        None => String::new(),
        Some(q) => q
            .as_str()
            .filter(|s| s.chars().count() <= 128)
            .ok_or("query must be a string up to 128 characters.")?
            .to_lowercase(),
    };
    let matches: Vec<_> = presets::builtin().into_iter().filter(|p| {
        let text = format!("{} {} {}", p.id, p.name, p.group).to_lowercase();
        query.split_whitespace().all(|word| text.contains(word))
    }).map(|p| json!({
        "bristles":supports_bristles(&p).then(|| p.value(sue_brush::paint::key::BRISTLES).unwrap_or(0.)),
        "medium":medium::defaults(&p),
        "id":p.id, "name":p.name, "group":p.group, "size":p.value(param::SIZE), "erase":p.erase,
        "dynamics": p.dynamics.iter().filter(|b| b.on).map(|b| json!({"parameter":b.param,"input":b.input})).collect::<Vec<_>>()
    })).collect();
    Ok(json!({"presets":matches}))
}

/// Verify the full chain of ownership. A locked folder applies even when
/// the leaf is visible and unlocked in its own right.
fn available(arena: &Arena, picture: EntityId, mut id: EntityId) -> Result<(), String> {
    for _ in 0..=32 {
        if arena.relations().sources(id, CHILD) != [picture] {
            return Err("The layer or folder does not belong to this picture.".into());
        }
        let entity = arena.get_by_id(id).map_err(|e| e.to_string())?;
        let style = picture::LayerStyle::of(entity);
        if picture::is_locked(entity) || !style.visible || style.opacity <= 0. {
            return Err(format!("{} is locked or hidden.", entity.name()));
        }
        match arena.relations().sources(id, doc::MEMBER).as_slice() {
            [] => return Ok(()),
            [folder] if doc::is_folder(arena, *folder) => id = *folder,
            _ => return Err("Invalid layer folder.".into()),
        }
    }
    Err("Cyclic or excessively deep layer folders.".into())
}

fn supports_bristles(preset: &BrushPreset) -> bool {
    use sue_model::brush::{EngineKind, TipSource};
    matches!(&preset.tip,TipSource::Images{pictures,keep_colors:false,..} if !pictures.is_empty())
        && !preset.erase
        && !matches!(preset.engine, EngineKind::Blend(_) | EngineKind::Ribbon)
        && sue_brush::paint::Behaviours::from_preset(preset)
            .spray
            .is_none()
}

struct Style {
    bristles: Option<f32>,
    medium: medium::Overrides,
    preset: BrushPreset,
    size: Option<f32>,
    rgb: [f32; 3],
    pen: pen::Pen,
}

impl Style {
    fn read(args: &Value, parent: Option<&Self>) -> Result<Self, String> {
        let preset = match args.get("preset") {
            Some(id) => id
                .as_str()
                .and_then(presets::find)
                .ok_or("Unknown brush ID. Use action=list to find a preset.")?,
            None => match parent {
                Some(p) => p.preset.clone(),
                None => presets::of_tool(Tool::Pen.id())
                    .into_iter()
                    .next()
                    .ok_or("No Pen preset.")?,
            },
        };
        let size = match args.get("size") {
            Some(n) => Some(
                n.as_f64()
                    .filter(|n| (0.1..=MAX_SIZE).contains(n))
                    .ok_or("size must be between 0.1 and 512 pixels.")? as f32,
            ),
            None => parent.and_then(|p| p.size),
        };
        let bristles = match args.get("bristles") {
            Some(n) => Some(
                n.as_f64()
                    .filter(|v| (0.0..=1.0).contains(v))
                    .ok_or("bristles must be between 0 and 1.")? as f32,
            ),
            None => parent.and_then(|p| p.bristles),
        };
        let rgb = match args.get("color") {
            Some(value) => value
                .as_str()
                .filter(|s| {
                    s.len() == 7
                        && s.starts_with('#')
                        && s.bytes().skip(1).all(|b| b.is_ascii_hexdigit())
                })
                .and_then(color::parse_hex)
                .map(color::unit)
                .ok_or("color must be #RRGGBB.")?,
            None => parent.map_or([0.; 3], |p| p.rgb),
        };
        let pen = pen::Pen::read(args, parent.map(|s| &s.pen))?;
        let medium = medium::Overrides::read(args, parent.map(|s| s.medium))?;
        Ok(Self {
            preset,
            medium,
            bristles,
            size,
            rgb,
            pen,
        })
    }

    fn brush(&self) -> Result<vector::LineBrush, String> {
        // The same sub tool resolves Sue's named graphite and decoration
        // shapes to actual tip pictures before replay.
        let tool = presets::tool_of(&self.preset)
            .and_then(Tool::from_id)
            .ok_or("No tool for this brush.")?;
        let sub = tool
            .sub_tools()
            .into_iter()
            .find(|s| s.name == self.preset.name)
            .ok_or("No sub tool for this brush.")?;
        let mut brush = engine::line_brush(&sub.tip, Some(&self.preset));
        if let Some(size) = self.size {
            brush.preset.set(param::SIZE, size);
        }
        if let Some(amount) = self.bristles {
            if !supports_bristles(&self.preset) {
                return Err("Choose an image tip with bristles in action=list.".into());
            }
            brush.preset.set(sue_brush::paint::key::BRISTLES, amount);
        }
        self.pen.apply(&mut brush.preset);
        self.medium.apply(&mut brush.preset)?;
        Ok(brush)
    }
}

#[derive(Default)]
struct Budget {
    count: usize,
    length: f64,
    coverage: f64,
}

struct Stroke {
    style: Style,
    device: Device,
    samples: Vec<Sample>,
}

impl Stroke {
    fn read(
        style: Style,
        points: &Value,
        size: [u32; 2],
        budget: &mut Budget,
    ) -> Result<Self, String> {
        let points = points.as_array().ok_or("points must be an array.")?;
        budget.count += points.len();
        if points.is_empty() || budget.count > POINTS {
            return Err("Each stroke needs points, with at most 4096 across the batch.".into());
        }
        let diameter = f64::from(
            style
                .size
                .or_else(|| style.preset.value(param::SIZE))
                .ok_or("This preset needs an explicit size.")?,
        );
        let mut samples = Vec::with_capacity(points.len() + 1);
        let mut previous: Option<Sample> = None;
        budget.coverage += diameter * diameter;
        for point in points {
            let p = point
                .as_array()
                .filter(|p| matches!(p.len(), 2 | 3 | 5 | 6))
                .ok_or("Expected [x,y], with optional pressure, tilt pair and twist.")?;
            let coordinate = |i: usize| {
                p[i].as_f64()
                    .map(|n| n as f32)
                    .filter(|n| (0.0..size[i] as f32).contains(n))
                    .ok_or("Coordinates must be inside the source layer.")
            };
            let pos = [coordinate(0)?, coordinate(1)?];
            let pressure = match p.get(2) {
                Some(v) => v
                    .as_f64()
                    .filter(|n| (0.0..=1.).contains(n))
                    .ok_or("Pressure must be between 0 and 1.")? as f32,
                None => 1.,
            };
            let pose = pen::Pose::read(p, previous)?;
            if let Some(last) = previous {
                let distance = f64::from((pos[0] - last.pos[0]).hypot(pos[1] - last.pos[1]));
                budget.length += distance;
                budget.coverage += diameter * distance;
                if budget.length > MAX_LENGTH || budget.coverage > MAX_AREA as f64 {
                    return Err("Too much brush travel or coverage. Split the batch.".into());
                }
                // Supply intermediate packets at Sue's sampling rate. Without
                // them a two-point pressure ramp is filtered as a single spike.
                let ticks = (distance * RATE / style.pen.speed).ceil().max(1.) as u32;
                let start = last.pressure.unwrap_or(1.);
                for tick in 1..=ticks {
                    let t = tick as f32 / ticks as f32;
                    let xy = [0, 1].map(|i| last.pos[i] + (pos[i] - last.pos[i]) * t);
                    let sample = Sample::new(Kind::Move, xy, last.time + f64::from(tick) / RATE);
                    samples.push(pose.at(
                        sample.pressing(start + (pressure - start) * t),
                        previous,
                        t,
                    ));
                }
            } else {
                samples.push(pose.at(
                    Sample::new(Kind::Down, pos, 0.).pressing(pressure),
                    None,
                    1.,
                ));
            }
            previous = samples.last().copied();
        }
        // A lift has no pressure. Preserve the final contact (also a dot)
        // by lifting separately at that last coordinate.
        let last = previous.ok_or("Missing point.")?;
        let device = if samples.iter().all(|s| s.pressure == last.pressure) {
            Device::Constant(last.pressure.unwrap_or(1.))
        } else {
            Device::Pen
        };
        samples.push(Sample::new(Kind::Up, last.pos, last.time + 1. / RATE));
        Ok(Self {
            style,
            device,
            samples,
        })
    }
}

fn strokes(args: &Value, size: [u32; 2]) -> Result<Vec<Stroke>, String> {
    let style = Style::read(args, None)?;
    let mut budget = Budget::default();
    match (args.get("points"), args.get("strokes")) {
        (Some(points), None) => Ok(vec![Stroke::read(style, points, size, &mut budget)?]),
        (None, Some(batch)) => {
            let batch = batch
                .as_array()
                .filter(|b| (1..=STROKES).contains(&b.len()))
                .ok_or("strokes must contain 1 to 64 strokes.")?;
            batch
                .iter()
                .map(|s| {
                    fields(
                        s,
                        &[
                            "points", "color", "size", "preset", "controls", "speed", "bristles",
                            "medium",
                        ],
                    )?;
                    Stroke::read(
                        Style::read(s, Some(&style))?,
                        &s["points"],
                        size,
                        &mut budget,
                    )
                })
                .collect()
        }
        _ => Err("Provide either points or strokes.".into()),
    }
}

fn draw(
    arena: &Arena,
    picture: EntityId,
    layer: EntityId,
    args: &Value,
) -> Result<(RasterEdit, usize, u32), String> {
    if picture::picture_of(arena, layer) != Some(picture) {
        return Err("Choose a layer of the current picture.".into());
    }
    available(arena, picture, layer)?;
    if let Some(camera) = three::world::owner(arena, layer) {
        available(arena, picture, camera)?;
    }
    let entity = arena.get_by_id(layer).map_err(|e| e.to_string())?;
    if !matches!(entity.class(), class::LAYER | class::IMAGE)
        || picture::LayerKind::of(entity) != picture::LayerKind::Raster
        || entity.property("sue_paint.file_object").is_some()
        || entity.property(doc::linked::SOURCE).is_some()
        || vector::is_vector(arena, layer)
    {
        return Err("Choose an editable raster layer.".into());
    }
    let before = doc::raster(arena, layer)
        .filter(|tile| tile.format() == PixelFormat::Rgba8)
        .ok_or("The layer must use RGBA8 pixels.")?;
    let size = [before.width(), before.height()];
    if size.into_iter().any(|side| side > doc::MAX_SIDE)
        || u64::from(size[0]) * u64::from(size[1]) > 4 * MAX_AREA
    {
        return Err("The source layer is too large for a local ink batch.".into());
    }
    let strokes = strokes(args, size)?;
    // Two new layers often have the same revision. Their first marks
    // should still pick up different grain, just like two pen presses.
    let seed = match args.get("seed") {
        Some(v) => v
            .as_u64()
            .and_then(|n| u32::try_from(n).ok())
            .ok_or("seed must be a whole number from 0 to 4294967295.")?,
        None => (layer.to_u128() as u32).wrapping_add(entity.revision() as u32),
    };
    let keep_alpha = picture::is_alpha_locked(entity);
    let mut after = before.clone();
    let mut rects = Vec::new();
    let mut area = 0;
    let count = strokes.len();
    for (index, stroke) in strokes.into_iter().enumerate() {
        let brush = stroke.style.brush()?;
        let mut settings = Settings::new(stroke.device);
        settings.seed = ((u64::from(seed) << 16) | index as u64)
            .wrapping_add(1)
            .wrapping_mul(0x9e37_79b9_7f4a_7c15);
        let rgb = stroke.style.rgb;
        let mut input = StoredStroke::new(
            replay::ENGINE,
            brush.hash(),
            &settings,
            Colors {
                main: rgb,
                sub: rgb,
            },
            Vec::new(),
        );
        input.samples = stroke.samples;
        // A wet stroke reads all earlier strokes of this same batch.
        let backdrop = RasterBackdrop {
            raster: &after,
            origin: [0; 2],
        };
        let mark = replay::painted(
            &input,
            &brush.preset,
            brush.resources(),
            None,
            Some(&backdrop),
        )
        .map_err(|e| e.to_string())?;
        if let Some(r) = mark.bounds() {
            area += (r.x1 - r.x0) as u64 * (r.y1 - r.y0) as u64;
            if area > MAX_AREA {
                return Err("Brush bounds too large. Split the stroke or batch.".into());
            }
        }
        for r in mark
            .merge(&mut after, [0; 2], keep_alpha)
            .map_err(|e| e.to_string())?
        {
            rects.push([r.x0, r.y0, r.x1, r.y1]);
        }
    }
    let label = sue_lang::tr!("paint", "brush");
    Ok((
        engine::edit_between(layer, &label, before, &after, &rects),
        count,
        seed,
    ))
}

pub(super) fn run(
    cx: &mut AppletContext<'_>,
    picture: EntityId,
    args: &Value,
) -> Result<Value, String> {
    match args.get("action") {
        Some(a) if a == "list" => return list(args),
        Some(a) if a != "paint" => return Err("action must be list or paint.".into()),
        _ => {}
    }
    fields(
        args,
        &[
            "action", "layer", "points", "strokes", "color", "size", "preset", "seed", "controls",
            "bristles", "speed", "medium",
        ],
    )?;
    let layer = args["layer"]
        .as_str()
        .and_then(|s| {
            s.parse::<EntityId>()
                .ok()
                .filter(|id| s.eq_ignore_ascii_case(&id.to_string()))
        })
        .ok_or("Provide the raster layer UUID.")?;
    let (edit, count, seed) = draw(cx.arena(), picture, layer, args)?;
    let changed = !edit.is_empty();
    if changed {
        cx.apply(ArenaEdit(edit)).map_err(|e| e.to_string())?;
    }
    Ok(
        json!({"picture":picture.to_string(), "layer":layer.to_string(), "strokes":count, "changed":changed, "seed":seed}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use sue_core::{ReversibleTransaction, UndoStack};

    mod media;

    fn canvas() -> (Arena, EntityId, EntityId) {
        let mut arena = Arena::new();
        let (mut create, picture) = doc::create(&doc::NewPicture {
            width: 256,
            height: 128,
            paper: None,
            ..Default::default()
        })
        .unwrap();
        create.apply(&mut arena).unwrap();
        let id = picture::layers(&arena, picture)[0];
        (arena, picture, id)
    }

    #[test]
    fn ink_interpolates_the_short_turn_and_inherits_only_requested_controls() {
        let batch = json!({"size":24,"speed":400,"controls":{
            "size":{"input":"tilt","min":0.1},
            "angle":{"input":"twist"},
            "flow":{"input":"speed","min":1.0,"max":0.2}
        },"strokes":[
            {"points":[[8,20,1,-1,0,350],[108,20,1,1,0,10],[128,20]]},
            {"points":[[8,40],[108,40]],"speed":800,"controls":{"size":{"input":"pressure"}}}
        ]});
        let strokes = strokes(&batch, [256, 128]).unwrap();
        let first = &strokes[0];
        assert_eq!(first.samples.len(), 122);
        assert_eq!(first.samples[50].tilt, Some([0., 0.]));
        assert_eq!(first.samples[50].twist, Some(0.));
        assert_eq!(first.samples[120].tilt, Some([1., 0.]));
        assert_eq!(first.samples[120].twist, Some(10.));
        assert_eq!(strokes[1].samples.len(), 52);
        let base = first.style.brush().unwrap().preset;
        let second = strokes[1].style.brush().unwrap().preset;
        let drivers = |brush: &BrushPreset, key: &str| {
            brush
                .dynamics
                .iter()
                .filter(|d| d.param == key)
                .map(|d| d.input.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(drivers(&base, "size"), ["tilt"]);
        assert_eq!(drivers(&second, "size"), ["pressure"]);
        assert_eq!(drivers(&second, "flow"), ["speed"]);
        assert_eq!(drivers(&second, "angle"), ["twist"]);
        assert_eq!(
            base.dynamics
                .iter()
                .find(|d| d.param == "angle")
                .unwrap()
                .max,
            360.
        );
    }

    #[test]
    fn ink_tilt_controls_real_diameter_without_touching_the_preset() {
        let (mut arena, picture, layer) = canvas();
        let batch = json!({"controls":{"size":{"input":"tilt","min":0.1}},
            "size":30,"points":[[10,32,1,0,0],[220,32,1,0,-1]]});
        let (edit, _, _) = draw(&arena, picture, layer, &batch).unwrap();
        let mut history = UndoStack::new();
        history.apply(&mut arena, edit).unwrap();
        let bytes = doc::raster(&arena, layer).unwrap().bytes().unwrap();
        let width = |x: usize| {
            (0..64)
                .filter(|y| bytes[(*y * 256 + x) * 4 + 3] > 64)
                .count()
        };
        assert!(width(185) > 2 * width(42));
        let plain = strokes(&json!({"points":[[45,55]]}), [256, 128]).unwrap();
        assert!(
            !plain[0]
                .style
                .brush()
                .unwrap()
                .preset
                .dynamics
                .iter()
                .any(|d| d.input == "tilt")
        );
        history.undo(&mut arena).unwrap();
        assert!(
            doc::raster(&arena, layer)
                .unwrap()
                .bytes()
                .unwrap()
                .iter()
                .all(|&b| b == 0)
        );
    }

    #[test]
    fn ink_rejects_partial_or_out_of_bounds_pen_parameters_as_a_batch() {
        let tap = json!({"points":[[21,22]]});
        for bad in [
            json!({"points":[[8,9,1,0.1]]}),
            json!({"points":[[8,9,1,-1.1,0.1]]}),
            json!({"points":[[8,9,1,0,0,361]]}),
            json!({"points":[[8,9]],"speed":0}),
            json!({"points":[[8,9]],"controls":{"size":{"input":"pressure","max":1.1}}}),
            json!({"points":[[8,9]],"controls":{"flow":{"input":"unknown"}}}),
            json!({"points":[[8,9]],"controls":{"scatter":{"input":"pressure"}}}),
            json!({"points":[[8,9]],"controls":{"angle":{"input":"twist","amount":1}}}),
        ] {
            assert!(
                strokes(&json!({"strokes":[tap,bad]}), [256, 128]).is_err(),
                "{bad}"
            );
        }
    }

    #[test]
    fn ink_search_pressure_and_batch_round_trip_as_one_edit() {
        let (mut arena, picture, layer) = canvas();
        let found = list(&json!({"action":"list", "query":"PENCIL"})).unwrap();
        let preset = found["presets"][0]["id"].as_str().unwrap();
        assert!(presets::find(preset).is_some());
        let batch = json!({"size":18, "color":"#e11020", "strokes":[
            {"points":[[15,24,0.1],[225,24,1.0]]},
            {"preset":preset, "color":"#2050f0", "points":[[15,88],[225,88]]}
        ]});
        let (edit, count, _) = draw(&arena, picture, layer, &batch).unwrap();
        assert_eq!(count, 2);
        let bytes = |arena: &Arena| doc::raster(arena, layer).unwrap().bytes().unwrap().to_vec();
        let before = bytes(&arena);
        let mut history = UndoStack::new();
        history.apply(&mut arena, edit).unwrap();
        let after = bytes(&arena);
        let alpha = |x: usize| {
            (0..55)
                .map(|y| u32::from(after[(y * 256 + x) * 4 + 3]))
                .sum::<u32>()
        };
        assert!(alpha(175) > alpha(55));
        assert!(
            after[256 * 64 * 4..]
                .as_chunks::<4>()
                .0
                .iter()
                .any(|p| p[3] > 0 && p[2] > p[0])
        );
        history.undo(&mut arena).unwrap();
        assert!(bytes(&arena) == before);
        history.redo(&mut arena).unwrap();
        assert!(bytes(&arena) == after);
    }

    #[test]
    fn material_bristles_are_discoverable_repeatable_and_override_per_mark() {
        let item = list(&json!({"query":"sue.brush.dry_ink"})).unwrap();
        assert!(
            item["presets"][0]["bristles"]
                .as_f64()
                .is_some_and(|s| s > 0.)
        );
        let paint = |preset: &str, amount: f32, seed: u32| {
            let (mut arena, picture, layer) = canvas();
            let args = json!({"preset":preset,"size":40,"bristles":amount,"seed":seed,
            "strokes":[{"points":[[16,35],[235,35]]},
            {"bristles":0,"points":[[16,93],[235,93]]}]});
            let (mut edit, _, _) = draw(&arena, picture, layer, &args)?;
            edit.apply(&mut arena).unwrap();
            Ok::<_, String>(
                doc::raster(&arena, layer)
                    .unwrap()
                    .bytes()
                    .unwrap()
                    .to_vec(),
            )
        };
        let b = "sue.brush.dry_ink";
        let a = paint(b, 1., 701).unwrap();
        let off = paint(b, 0., 701).unwrap();
        assert!(paint(b, 1., 701).unwrap() == a);
        let (dynamic, still) = a.split_at(64 * 256 * 4);
        assert!(dynamic != &off[..dynamic.len()]);
        assert!(still == &off[dynamic.len()..]);
        assert!(paint(b, 1., 702).unwrap() != a);
        assert!(paint("sue.pen.g_pen", 0.8, 701).is_err());
        for invalid in [-0.01, 1.01] {
            assert!(paint(b, invalid, 701).is_err());
        }
    }

    #[test]
    fn ink_varies_identical_washes_across_fresh_layers_and_can_repeat_a_seed() {
        let (mut arena, picture, first) = canvas();
        let new = |arena: &mut Arena| {
            let raster = doc::raster(arena, first).unwrap().clone();
            let (mut add, layer) =
                doc::add_layer_pixels(arena, picture, None, "Paint".into(), raster).unwrap();
            add.apply(arena).unwrap();
            layer
        };
        let second = new(&mut arena);
        let copy = new(&mut arena);
        let mut batch = json!({"preset":"sue.brush.round_watercolor","size":33,"color":"#c45936",
            "strokes":[{"points":[[25,36],[220,36]]},{"points":[[25,93],[220,93]]}]});
        let mut paint = |layer, args: &Value| {
            let (mut edit, _, seed) = draw(&arena, picture, layer, args).unwrap();
            edit.apply(&mut arena).unwrap();
            (
                doc::raster(&arena, layer)
                    .unwrap()
                    .bytes()
                    .unwrap()
                    .to_vec(),
                seed,
            )
        };
        let (a, seed) = paint(first, &batch);
        let (b, other) = paint(second, &batch);
        assert_ne!(seed, other);
        assert!(a.iter().zip(b).filter(|(x, y)| **x != *y).count() > 600);
        batch["seed"] = json!(seed);
        let (c, replay) = paint(copy, &batch);
        assert_eq!(seed, replay);
        assert!(a == c);
        for bad in [
            json!(-1),
            json!(1.5),
            json!(1_u64 << 32),
            json!("0"),
            Value::Null,
        ] {
            batch["seed"] = bad;
            assert!(draw(&arena, picture, first, &batch).is_err());
        }
    }

    #[test]
    fn ink_checks_ownership_folders_alpha_and_every_stroke() {
        let (mut arena, picture, layer) = canvas();
        let tap = json!({"points":[[20,20]]});
        assert!(!draw(&arena, picture, layer, &tap).unwrap().0.is_empty());
        assert!(draw(&arena, EntityId::new(), layer, &tap).is_err());
        for bad in [
            json!({"strokes":[tap, {"points":[[256,10]]}]}),
            json!({"points":[[20,20,1.2]]}),
            json!({"points":[[20,20]], "preset":"unknown"}),
            json!({"points":[[20,20]], "size":10000}),
            json!({"points":[[20,20]], "color":"#FF000X"}),
        ] {
            assert!(draw(&arena, picture, layer, &bad).is_err());
        }
        let (mut group, folder) = doc::new_folder(&arena, picture, Some(layer), true);
        group.apply(&mut arena).unwrap();
        for (key, value) in [(picture::LOCKED, true), (picture::VISIBLE, false)] {
            let mut change = doc::set(folder, key, value);
            change.apply(&mut arena).unwrap();
            assert!(draw(&arena, picture, layer, &tap).is_err());
            change.revert(&mut arena).unwrap();
        }
        doc::set(layer, picture::ALPHA_LOCKED, true)
            .apply(&mut arena)
            .unwrap();
        assert!(draw(&arena, picture, layer, &tap).unwrap().0.is_empty());
    }
}
