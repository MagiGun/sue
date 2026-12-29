//! Sparse 2D transform keys on an existing layer. Frame numbers refer to
//! the active take. The layer's curves are shared across takes in real time.

use super::{Answer, EntityId, Json, Tool, err, json, tool};
use std::collections::{BTreeMap, BTreeSet};
use sue_core::{Arena, CHILD, Entity, Rate, Time};
use sue_model::{Curve, Interpolation, Key, picture};
use sue_paint::{
    anim::{
        self, cadence,
        editing::range,
        motion::{
            self, Ease,
            batch::{Op, Selection},
            transform::{Draft, Update},
        },
    },
    camera, doc, three,
};
use sue_wm::{AppletContext, ArenaEdit};

#[cfg(test)]
mod tests;

const MAX_KEYS: usize = 512;
const PAGE: usize = 128;

// Camera-tool coordinate limits, with the layer graph's lower and the
// transform handles' upper scale limit. Scale is a ratio, never a percent.
const FIELDS: [(&str, &str, f64, f64); 7] = [
    ("x", motion::POSITION_X, -1e6, 1e6),
    ("y", motion::POSITION_Y, -1e6, 1e6),
    ("scale", motion::SCALE, 0.001, 100.0),
    ("rotation", motion::ROTATION, -36_000.0, 36_000.0),
    ("center_x", motion::CENTER_X, -1e6, 1e6),
    ("center_y", motion::CENTER_Y, -1e6, 1e6),
    ("opacity", motion::OPACITY, 0.0, 1.0),
];

pub(super) fn tool_spec() -> Tool {
    let frame = json!({"type":"integer","minimum":0,"maximum":99999});
    let mut fields = json!({
        "frame":frame,
        "ease":{"type":"string","enum":Ease::ALL.map(Ease::name),
            "description":"Outgoing ease for the supplied values. Omit to keep existing easing and manual handles. New keys default to linear."}
    });
    for (name, _, lo, hi) in FIELDS {
        fields[name] = json!({"type":"number","minimum":lo,"maximum":hi});
    }
    tool(
        "sue_motion",
        concat!(
            "List, preview or apply sparse 2D layer motion, including on animation folders. ",
            "Shared layer keys affect every take using this layer. Frames are zero-based on the active timeline. ",
            "x and y are offsets in picture pixels, positive right and down. center_x and center_y are absolute picture pixels. ",
            "Rotation is clockwise in degrees, scale is a ratio (1 unchanged), and opacity is 0 to 1. ",
            "The local pose samples movement at motion_frame and opacity at frame, before enclosing folders, rigs or cameras. ",
            "Raw keys include exact times and are paged by channel then time. One channel value counts as one raw key. ",
            "Preview keys, clear or move, then apply the same request with if_revision for a single undo step. No seeking."
        ),
        json!({
            "action":{"type":"string","enum":["list","preview","apply"]},
            "layer":{"type":"string","format":"uuid","description":"2D layer or folder UUID in the active picture."},
            "frame":{"type":"integer","minimum":0,"maximum":99999,"description":"Query the pose here, default 0. Each edit has its own frame."},
            "offset":{"type":"integer","minimum":0,"description":"List or preview. Continue from next_offset."},
            "keys":{"type":"array","minItems":1,"maxItems":MAX_KEYS,
                "description":"Use once per frame with at least one value. Omitted channels remain unchanged.",
                "items":{"type":"object","required":["frame"],"additionalProperties":false,"properties":fields}},
            "replace":{"type":"boolean","description":"Keys only. True requires at least one existing key on a supplied channel and permits replacing it. Specifying ease resets its manual handles."},
            "clear":{"type":"object","additionalProperties":false,"required":["start","end","channels"],
                "description":"Instead of keys, remove only the selected channels' keys within [start,end).",
                "properties":{
                    "start":frame,"end":{"type":"integer","minimum":1,"maximum":100000},
                    "channels":{"type":"array","uniqueItems":true,"minItems":1,"maxItems":FIELDS.len(),
                        "items":{"type":"string","enum":FIELDS.map(|f|f.0)}}
                }},
            "move":{"type":"object","additionalProperties":false,"required":["start","end","channels"],
                "description":"Instead of keys, edit the selected channels' keys within [start,end) together, with one of: frames and/or add (shift time and value), first and last (retime onto these frames), scale with optional pivot, default 0. Fails without changes if a key would meet or pass one that stays.",
                "properties":{
                    "start":frame,"end":{"type":"integer","minimum":1,"maximum":100000},
                    "channels":{"type":"array","uniqueItems":true,"minItems":1,"maxItems":FIELDS.len(),
                        "items":{"type":"string","enum":FIELDS.map(|f|f.0)}},
                    "frames":{"type":"integer","minimum":-99999,"maximum":99999},"add":{"type":"number"},
                    "first":frame,"last":frame,"scale":{"type":"number"},"pivot":{"type":"number"}
                }}
        }),
        &["action", "layer"],
        |session, args| session.on_picture(args, run),
    )
}

fn target<'a>(arena: &'a Arena, picture: EntityId, arg: &Json) -> Result<&'a Entity, String> {
    let layer = arg
        .as_str()
        .and_then(|s| {
            let id = s.parse::<EntityId>().ok()?;
            (!id.is_nil() && id.to_string().eq_ignore_ascii_case(s)).then_some(id)
        })
        .ok_or("Use a layer UUID from sue_layer or an animation folder UUID from sue_cel.")?;
    if camera::is_camera(arena, layer)
        || three::is_3d(arena, layer)
        || !motion::fx::target(arena, picture, layer)
    {
        return Err("Choose a 2D layer or folder in this picture. For cameras use sue_camera2d or sue_world.".into());
    }
    let mut id = layer;
    for _ in 0..=32 {
        if arena.relations().sources(id, CHILD) != [picture]
            || three::world::owner(arena, id).is_some()
        {
            return Err("Choose an unambiguous 2D layer outside World Space.".into());
        }
        match arena.relations().sources(id, doc::MEMBER).as_slice() {
            [] => return arena.get_by_id(layer).map_err(err),
            [parent] if doc::is_folder(arena, *parent) => id = *parent,
            _ => break,
        }
    }
    Err("Check this layer's folder membership.".into())
}

#[derive(Clone, Copy)]
struct Clock {
    frames: u32,
    rate: Rate,
}

impl Clock {
    fn time(self, frame: u32) -> Time {
        Time::from_frames(i64::from(frame), self.rate)
    }

    fn boundary(self, arg: &Json, end: bool) -> Result<u32, String> {
        let last = if end { self.frames } else { self.frames - 1 };
        arg.as_u64()
            .filter(|&f| f <= u64::from(last))
            .map(|f| f as u32)
            .ok_or_else(|| format!("Use an integer frame from 0 to {last}."))
    }

    // Curves can also appear on another take with a different rate. Never
    // merge or erase multiple subframe keys hidden by a rounded frame index.
    fn within<'a>(
        self,
        draft: &'a Draft<'_>,
        channel: &str,
        start: u32,
        end: u32,
    ) -> Result<&'a [Key], String> {
        let keys = draft.curve(channel).map_or(&[][..], Curve::keys);
        let range = |frame| keys.partition_point(|k| k.time < self.time(frame));
        let selected = &keys[range(start)..range(end)];
        if selected.iter().any(|key| {
            let at = anim::frame_index(key.time, self.rate);
            Time::from_frames(at, self.rate) != key.time
        }) {
            return Err("A key falls between frames here. Edit it on its original timeline or in the graph.".into());
        }
        Ok(selected)
    }
}

#[derive(Default)]
struct Counts {
    inserted: usize,
    replaced: usize,
    removed: usize,
}

fn put(draft: &mut Draft<'_>, clock: Clock, a: &Json) -> Result<Counts, String> {
    let keys = a["keys"]
        .as_array()
        .filter(|v| (1..=MAX_KEYS).contains(&v.len()))
        .ok_or("Supply 1 to 512 keys for different frames.")?;
    let replace = a["replace"].as_bool().unwrap_or(false);
    let mut seen = BTreeSet::new();
    let mut batches = BTreeMap::new();
    let mut counts = Counts::default();
    for (i, key) in keys.iter().enumerate() {
        let object = key
            .as_object()
            .ok_or_else(|| format!("keys[{i}] must be an object."))?;
        let frame = clock
            .boundary(&key["frame"], false)
            .map_err(|e| format!("keys[{i}].frame: {e}"))?;
        let time = clock.time(frame);
        if !seen.insert(time) {
            return Err(format!("Combine the values for frame {frame} in one key."));
        }
        let ease = key
            .get("ease")
            .map(|v| {
                v.as_str()
                    .and_then(Ease::from_name)
                    .ok_or_else(|| format!("keys[{i}].ease must be linear, smooth or hold."))
            })
            .transpose()?;
        let mut any = false;
        for (field, v) in object {
            if field == "frame" || field == "ease" {
                continue;
            }
            let &(name, channel, lo, hi) = FIELDS
                .iter()
                .find(|f| f.0 == field.as_str())
                .ok_or_else(|| format!("Unknown field keys[{i}].{field}."))?;
            let value = v
                .as_f64()
                .filter(|n| n.is_finite() && (lo..=hi).contains(n))
                .ok_or_else(|| format!("keys[{i}].{name} must be a number from {lo} to {hi}."))?;
            if clock.within(draft, channel, frame, frame + 1)?.is_empty() {
                counts.inserted += 1;
            } else if replace {
                counts.replaced += 1;
            } else {
                return Err(format!(
                    "{name} already has a key at frame {frame}. To overwrite, supply replace=true."
                ));
            }
            batches
                .entry(channel)
                .or_insert_with(BTreeMap::new)
                .insert(time, (value, ease));
            any = true;
        }
        if !any {
            return Err(format!("Supply at least one motion value in keys[{i}]."));
        }
    }
    if replace && counts.replaced == 0 {
        return Err("No supplied channel has a key to replace. Omit replace to add keys.".into());
    }
    for (&channel, values) in &batches {
        draft.stage(channel, Update::Keys(values));
    }
    Ok(counts)
}

fn clear(draft: &mut Draft<'_>, clock: Clock, clear: &Json) -> Result<Counts, String> {
    if !clear.as_object().is_some_and(|o| o.len() == 3) {
        return Err("Use only start, end and channels in clear.".into());
    }
    let start = clock.boundary(&clear["start"], false)?;
    let end = clock.boundary(&clear["end"], true)?;
    if start >= end {
        return Err("Use start < end. The end frame is excluded.".into());
    }
    let names = clear["channels"]
        .as_array()
        .filter(|v| (1..=FIELDS.len()).contains(&v.len()))
        .ok_or("Choose one or more channels to clear.")?;
    let mut seen = BTreeSet::new();
    let mut counts = Counts::default();
    for v in names {
        let &(name, channel, _, _) = FIELDS
            .iter()
            .find(|f| Some(f.0) == v.as_str())
            .ok_or("Choose x, y, rotation, scale, center_x, center_y or opacity.")?;
        if !seen.insert(channel) {
            return Err(format!("Choose {name} only once."));
        }
        let count = clock.within(draft, channel, start, end)?.len();
        if count > 0 {
            counts.removed += count;
            draft.stage(channel, Update::Clear(clock.time(start)..clock.time(end)));
        }
    }
    Ok(counts)
}

fn shift(draft: &mut Draft<'_>, clock: Clock, a: &Json) -> Result<usize, String> {
    let number = |name: &str| match a.get(name) {
        None => Ok(None),
        Some(v) => v
            .as_f64()
            .filter(|n| n.is_finite())
            .map(Some)
            .ok_or_else(|| format!("move.{name} must be a number.")),
    };
    let whole = |name: &str| {
        number(name)?
            .map(|n| {
                (n.fract() == 0.0 && n.abs() < 1e6)
                    .then_some(n as i64)
                    .ok_or_else(|| format!("move.{name} must be a whole frame."))
            })
            .transpose()
    };
    let shift = (whole("frames")?, number("add")?);
    let span = (whole("first")?, whole("last")?);
    let scale = (number("scale")?, number("pivot")?);
    let op = match (shift, span, scale) {
        ((None, None), (None, None), (Some(factor), pivot)) => Op::Scale {
            pivot: pivot.unwrap_or(0.0),
            factor,
        },
        ((None, None), (Some(first), Some(last)), (None, None)) => Op::Retime { first, last },
        ((frames, value), (None, None), (None, None)) if frames.is_some() || value.is_some() => {
            Op::Move {
                frames: frames.unwrap_or(0),
                value: value.unwrap_or(0.0),
            }
        }
        _ => {
            return Err(
                "In move use frames and/or add, or first and last, or scale with pivot.".into(),
            );
        }
    };
    let start = clock.boundary(&a["start"], false)?;
    let end = clock.boundary(&a["end"], true)?;
    let mut seen = BTreeSet::new();
    let mut count = 0;
    for v in a["channels"].as_array().into_iter().flatten() {
        let &(name, channel, lo, hi) = FIELDS
            .iter()
            .find(|f| Some(f.0) == v.as_str())
            .ok_or("Choose x, y, rotation, scale, center_x, center_y or opacity.")?;
        if !seen.insert(channel) {
            return Err(format!("Choose {name} only once."));
        }
        let times: Vec<_> = clock
            .within(draft, channel, start, end)?
            .iter()
            .map(|key| key.time)
            .collect();
        if times.is_empty() {
            continue;
        }
        let keys = Selection {
            channel,
            times: &times,
            rate: clock.rate,
            length: clock.frames,
        };
        let fits = draft
            .curve(channel)
            .and_then(|curve| keys.fit(curve, op, |_| [lo, hi]));
        if fits != Some(op) {
            return Err(format!(
                "The {name} keys would meet or pass another key, or leave the timeline or the range {lo} to {hi}."
            ));
        }
        if draft.stage_group(&keys, op) {
            count += times.len();
        }
    }
    if count == 0 {
        return Err("That moves no key. List the layer to see its keys.".into());
    }
    Ok(count)
}

// Page in fixed channel order. An arbitrarily late page only visits the
// requested keys, without allocating a list proportional to the shot.
fn page(draft: &Draft<'_>, clock: Clock, offset: usize) -> Result<(Vec<Json>, usize), String> {
    let mut rows = Vec::new();
    let mut count = 0usize;
    for (name, channel, _, _) in FIELDS {
        let Some(curve) = draft.curve(channel) else {
            continue;
        };
        let skip = offset.saturating_sub(count);
        count += curve.keys().len();
        for key in curve.keys().iter().skip(skip).take(PAGE - rows.len()) {
            let frame = anim::frame_index(key.time, clock.rate);
            if !key.value.is_finite() {
                return Err(format!(
                    "Invalid {name} value at frame {frame}. Check the graph."
                ));
            }
            let mut raw = json!({
                "frame":frame,"time_flicks":key.time.flicks(),"on_frame":Time::from_frames(frame,clock.rate)==key.time,
                "channel":name,"value":key.value,"ease":Ease::of(key.interpolation).name(),
                "manual":draft.manual(channel,key.time)
            });
            if let Interpolation::Bezier { out, incoming } = key.interpolation {
                if !out.into_iter().chain(incoming).all(f64::is_finite) {
                    return Err(format!(
                        "Invalid handles on {name} at frame {frame}. Check the graph."
                    ));
                }
                raw["out"] = json!(out);
                raw["incoming"] = json!(incoming);
            }
            rows.push(raw);
        }
    }
    Ok((rows, count))
}

fn run(cx: &mut AppletContext<'_>, picture: EntityId, args: &Json) -> Answer {
    let action = args["action"]
        .as_str()
        .ok_or("Choose list, preview or apply.")?;
    let listing = action == "list";
    let writes = args.get("keys").is_some();
    let removal = args.get("clear").is_some();
    let moves = args.get("move").is_some();
    if listing && (writes || removal || moves || args.get("replace").is_some()) {
        return Err("List accepts only layer, frame and offset.".into());
    }
    if !listing && [writes, removal, moves].iter().filter(|&&on| on).count() != 1 {
        return Err("Supply one of keys, clear or move for preview and apply.".into());
    }
    if !writes && args.get("replace").is_some() {
        return Err("Use replace only with keys.".into());
    }
    if action == "apply" && args.get("offset").is_some() {
        return Err("Use offset only with list or preview.".into());
    }
    let offset = args["offset"]
        .as_u64()
        .unwrap_or(0)
        .try_into()
        .map_err(|_| "Invalid offset.")?;
    let arena = cx.arena();
    let seq =
        anim::timeline(arena, picture).ok_or("First create a timeline on the active picture.")?;
    // Match the native motion preset clock limits. The largest legal
    // selection must still have monotonic, distinct flick boundaries.
    if !(0.01..=10_000.0).contains(&seq.rate.as_f64()) {
        return Err("This timeline rate is outside the supported motion range.".into());
    }
    let clock = Clock {
        frames: anim::length(arena, picture),
        rate: seq.rate,
    };
    let size = picture::size(arena.get_by_id(picture).map_err(err)?)
        .filter(|s| s.iter().all(|n| (1..=doc::MAX_SIDE).contains(n)))
        .ok_or("Invalid picture dimensions.")?;
    let frame = super::document::picture_frame(arena, picture, args, 0)?;
    let master = clock.time(frame);
    let entity = target(arena, picture, &args["layer"])?;
    let layer = entity.id();
    let mut draft = Draft::read(entity);
    let issue = if !range::layer_editable(arena, layer) {
        Some(
            "Unlock the picture, layer, enclosing folder or linked timeline row before editing motion.",
        )
    } else if draft.dormant() {
        Some("This layer has paused keys. Enable its keyframes in Paint before editing motion.")
    } else {
        None
    };
    if !listing && let Some(reason) = issue {
        return Err(reason.into());
    }
    let counts = if writes {
        put(&mut draft, clock, args)?
    } else if removal {
        clear(&mut draft, clock, &args["clear"])?
    } else {
        Counts::default()
    };
    let moved = if moves {
        shift(&mut draft, clock, &args["move"])?
    } else {
        0
    };
    let movement = cadence::movement_time(arena, layer, master);
    let pose = if draft.changed() {
        draft.pose(movement, master, size)
    } else {
        motion::pose(arena, layer, master, size).unwrap_or_else(|| motion::Pose::still(size))
    };
    let opacity = pose
        .opacity
        .unwrap_or_else(|| picture::LayerStyle::of(entity).opacity);
    if !pose
        .position
        .into_iter()
        .chain(pose.center)
        .chain([pose.scale, pose.rotation, opacity])
        .all(f32::is_finite)
    {
        return Err("Non-finite pose. Check the layer's motion graph.".into());
    }
    let (keys, count) = page(&draft, clock, offset)?;
    let next = offset.saturating_add(keys.len());
    let apply = action == "apply" && draft.changed();
    let response = json!({
        "keys":keys,"key_count":count,"offset":offset,"truncated":next<count,
        "next_offset":(next<count).then_some(next),
        "picture":picture.to_string(),"layer":layer.to_string(),"name":entity.name().chars().take(128).collect::<String>(),
        "frames":clock.frames,"fps":clock.rate.as_f64(),"frame":frame,
        "motion_frame":anim::frame_index(movement,clock.rate),"opacity_frame":frame,
        "pose":{"x":pose.position[0],"y":pose.position[1],"scale":pose.scale,"rotation":pose.rotation,
                "center_x":pose.center[0],"center_y":pose.center[1],"opacity":opacity},
        "opacity_keyed":pose.opacity.is_some(),"keyframes_enabled":draft.changed() || motion::keyframes_on(entity),
        "editable":issue.is_none(),"reason":issue,
        "inserted":counts.inserted,"replaced":counts.replaced,"removed":counts.removed,"moved":moved,
        "would_change":draft.changed(),"applied":apply,
    });
    if apply {
        let label = if removal {
            sue_lang::tr!("paint", "delete-keyframe")
        } else if moves {
            sue_lang::tr!("paint", "graph-edit-curve")
        } else {
            sue_lang::tr!("paint", "add-keyframe")
        };
        let edit = draft
            .edit(arena, label)
            .ok_or("This layer cannot be edited. List it again.")?;
        cx.apply(ArenaEdit(edit)).map_err(err)?;
    }
    Ok(response)
}
