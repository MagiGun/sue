//! Actor Timing uses Paint's planner for both the dry run and the single undo step.
//! Row indices belong to the active take. A caller can pin them with if_revision.

use super::{Answer, EntityId, Json, Tool, err, json, tool};
use std::collections::HashMap;
use sue_core::{Arena, Rate};
use sue_model::{Sequence, Track};
use sue_paint::anim::{
    self,
    cadence::{self, Lane, Request, Span},
    editing::range,
    setup,
};
use sue_wm::{AppletContext, ArenaEdit};

const ROWS: usize = 64;
const SAMPLES: usize = 100;

pub(super) fn tool_spec() -> Tool {
    let fps = json!({"type":"integer","minimum":0,"maximum":240,
        "description":"Local fps up to the timeline rate. Zero or the timeline rate clears the override. Omit to leave this lane alone."});
    tool(
        "sue_timing",
        concat!(
            "List Actor Timing rows and inspect both lanes at frame (default 0) without seeking. ",
            "Use the zero-based row indices from list. Linked animation folders support drawings and motion. ",
            "Standalone layer rows support motion. Camera and audio rows stay on the project clock. ",
            "Preview or apply one or both rates on [start,end) in project frames. ",
            "For example, use drawings 12 on a 60 fps timeline, then drawings 0 for action on ones. ",
            "Only respace moves existing exposure starts. Blanks stay fixed. The tick grid and exposure starts can differ. ",
            "Tick, exposure and change lists each show up to 100 items and flag truncation. ",
            "Review changes before apply and send the preview revision as if_revision. Apply is one undo step."
        ),
        json!({
            "action":{"type":"string","enum":["list","preview","apply"]},
            "rows":{"type":"array","minItems":1,"maxItems":ROWS,"uniqueItems":true,
                "items":{"type":"integer","minimum":0},
                "description":"Zero-based timeline rows. Required for preview and apply. Optional filter for list."},
            "frame":{"type":"integer","minimum":0,"maximum":99999,"description":"List only. Query a timeline frame without moving the playhead."},
            "offset":{"type":"integer","minimum":0,"description":"List only, without rows. Use next_offset for more rows."},
            "span_offset":{"type":"integer","minimum":0,"description":"List with a single row. Use that lane's next_span_offset to read later spans."},
            "start":{"type":"integer","minimum":0,"maximum":99999,"description":"First included frame. Required for preview and apply."},
            "end":{"type":"integer","minimum":1,"maximum":100000,"description":"Exclusive end frame. Required for preview and apply."},
            "drawings":fps, "motion":fps,
            "respace":{"type":"boolean","description":"With explicit drawings only. Keep the first drawing and every blank in place. After each blank, keep the next drawing in place too. Space the rest on the shared ticks. Default false."}
        }),
        &["action"],
        |session, args| session.on_picture(args, run),
    )
}

fn rows(args: &Json, count: usize) -> Result<Vec<usize>, String> {
    let values = args["rows"]
        .as_array()
        .filter(|v| (1..=ROWS).contains(&v.len()))
        .ok_or("Supply 1 to 64 row indices from list.")?;
    let mut indices = Vec::with_capacity(values.len());
    for (i, value) in values.iter().enumerate() {
        let index = value
            .as_u64()
            .and_then(|v| usize::try_from(v).ok())
            .filter(|&v| v < count)
            .ok_or_else(|| format!("rows[{i}] must be a zero-based index from list."))?;
        if indices.contains(&index) {
            return Err(format!("Row {index} appears twice. Choose each row once."));
        }
        indices.push(index);
    }
    Ok(indices)
}

fn request(args: &Json, count: usize, length: u32) -> Result<Request, String> {
    let position = |key: &str| {
        args[key]
            .as_u64()
            .filter(|&f| f <= u64::from(length))
            .map(|f| f as u32)
            .ok_or_else(|| format!("Supply {key} in timeline frames, up to {length}."))
    };
    let frames = position("start")?..position("end")?;
    if frames.is_empty() {
        return Err("Use start < end. The end frame is excluded.".into());
    }
    let rate = |key: &str| {
        args.get(key)
            .map(|value| {
                value
                    .as_u64()
                    .filter(|&n| n <= 240)
                    .map(|n| n as u32)
                    .ok_or_else(|| format!("Use 1 to 240 fps for {key}, or 0 to reset."))
            })
            .transpose()
    };
    let drawings = rate("drawings")?;
    let motion = rate("motion")?;
    if drawings.is_none() && args.get("respace").is_some() {
        return Err(
            "Use respace only with an explicit drawings rate. For ones use drawings 0.".into(),
        );
    }
    if drawings.is_none() && motion.is_none() {
        return Err("Specify drawings, motion or both. Use 0 to reset a lane.".into());
    }
    Ok(Request {
        tracks: rows(args, count)?,
        frames,
        drawings,
        motion,
        respace: args["respace"].as_bool().unwrap_or(false),
    })
}

fn lane_info(
    track: &Track,
    lane: Lane,
    rate: Rate,
    frame: u32,
    offset: usize,
    budget: &mut usize,
) -> Json {
    let Some(spans) = cadence::spans(track, lane) else {
        return json!({"valid":false,"spans":null,"reason":"Unreadable timing data. Check this row in Paint."});
    };
    let local = cadence::fps(track, lane, frame);
    let end = offset.saturating_add(*budget).min(spans.len());
    let page = &spans[offset.min(end)..end];
    *budget -= page.len();
    let records: Vec<_> = page
        .iter()
        .map(|s| {
            json!({
                "start":s.start, "end":s.end, "fps":s.fps, "anchor":s.anchor
            })
        })
        .collect();
    json!({
        "valid":true, "local_fps":local,
        "fps":local.map_or(rate.as_f64(), |n| rate.as_f64().min(f64::from(n))),
        "tick":cadence::sample(track,lane,rate,frame),
        "next":cadence::next(track,lane,rate,frame),
        "spans":records, "span_count":spans.len(), "truncated":end < spans.len(),
        "next_span_offset":(end < spans.len()).then_some(end)
    })
}

fn list(arena: &Arena, picture: EntityId, seq: &Sequence, args: &Json) -> Answer {
    let frame = super::document::picture_frame(arena, picture, args, 0)?;
    let offset = |key: &str| {
        args.get(key).map_or(Ok(0), |v| {
            v.as_u64()
                .and_then(|i| usize::try_from(i).ok())
                .ok_or("Use a nonnegative offset.")
        })
    };
    let count = seq.tracks.len();
    let (indices, next) = if args.get("rows").is_some() {
        if args.get("offset").is_some() {
            return Err("Omit offset when filtering by rows.".into());
        }
        (rows(args, count)?, None)
    } else {
        let start = offset("offset")?.min(count);
        let end = start.saturating_add(ROWS).min(count);
        ((start..end).collect(), (end < count).then_some(end))
    };
    if args.get("span_offset").is_some() && (args.get("rows").is_none() || indices.len() != 1) {
        return Err("To page through spans, use rows with a single index.".into());
    }
    let start = offset("span_offset")?;
    // Keep a budget for each lane. Even a row with thousands of spans can
    // be paged independently by requesting just that row and its next offset.
    let mut drawings_left = SAMPLES / 2;
    let mut motion_left = SAMPLES / 2;
    let mut items = Vec::with_capacity(indices.len());
    for index in indices {
        let track = &seq.tracks[index];
        let owner = cadence::owner(arena, picture, track);
        let linked = anim::track_folder(track).or_else(|| setup::track_layer(track));
        let kind = match track.kind.as_str() {
            anim::CELS => "cels",
            setup::LAYER => "layer",
            setup::CAMERA => "camera",
            anim::AUDIO => "audio",
            _ => "other",
        };
        let reason = owner.is_none().then_some(match kind {
            "audio" | "camera" => "Camera and audio tracks use the timeline rate.",
            "cels" => "Use a linked animation folder in this picture.",
            "layer" => "Choose a standalone layer. Paper, camera and World folders and layers inside a cel cannot be timed separately.",
            _ => "This row does not support Actor Timing.",
        });
        let locked = track.locked || owner.is_some_and(|id| !range::layer_editable(arena, id));
        let drawings = lane_info(
            track,
            Lane::Drawings,
            seq.rate,
            frame,
            start,
            &mut drawings_left,
        );
        let motion = lane_info(
            track,
            Lane::Motion,
            seq.rate,
            frame,
            start,
            &mut motion_left,
        );
        let can_draw = owner.is_some() && track.kind == anim::CELS;
        items.push(json!({
            "index":index, "kind":kind, "name":anim::track_name(arena,track).chars().take(128).collect::<String>(),
            "owner":owner.map(|id|id.to_string()), "layer":linked.map(|id|id.to_string()),
            "eligible":owner.is_some(), "reason":reason, "locked":locked,
            "supports_drawings":can_draw, "supports_motion":owner.is_some(),
            "cel":can_draw.then(||anim::cel_at(track,seq.rate,frame)).flatten().map(|id|id.to_string()),
            "drawings":drawings, "motion":motion
        }));
    }
    Ok(json!({
        "frame":frame,"row_count":count,"rows":items,"next_offset":next,
        "timing":"local_fps null follows the timeline. tick is the current sample, next is its exclusive end. Spans use [start,end) in project frames."
    }))
}

// All rows use the same grid. First drawings can be off-grid, so report
// actual exposure changes separately from the ticks.
fn grid(req: &Request, fps: u32, rate: Rate) -> Answer {
    let local = (fps > 0
        && u64::from(fps) * u64::from(rate.denominator()) < u64::from(rate.numerator()))
    .then_some(fps);
    let mut ticks = Vec::new();
    let count = if let Some(hz) = local {
        let span =
            Span::new(req.frames.start, req.frames.end, hz).ok_or("Invalid timing interval.")?;
        span.ticks(rate)
            .inspect(|&f| {
                if ticks.len() < SAMPLES {
                    ticks.push(f);
                }
            })
            .count()
    } else {
        ticks.extend(req.frames.clone().take(SAMPLES));
        req.frames.len()
    };
    Ok(json!({
        "local_fps":local, "fps":local.map_or(rate.as_f64(), f64::from),
        "ticks":ticks,"tick_count":count,"truncated":ticks.len()<count
    }))
}

fn exposures(seq: &Sequence, req: &Request, plan: &cadence::Plan, out: &mut Json) {
    let mut items = Vec::new();
    let mut positions = HashMap::new();
    let mut count = 0usize;
    for &row in &req.tracks {
        let track = &seq.tracks[row];
        if track.kind != anim::CELS {
            continue;
        }
        let keys = anim::visible_keys(track, seq.rate, req.frames.clone());
        count += keys.len();
        for (at, cel, wanted) in keys.take(SAMPLES - items.len()) {
            if let Some(id) = cel {
                positions.insert((row, at, id), items.len());
            }
            items.push(json!({
                "row":row, "previous_start":at, "start":at, "held":at<req.frames.start,
                "cel":cel.map(|id|id.to_string()), "planned":wanted.map(|s|s.chars().take(128).collect::<String>())
            }));
        }
    }
    for change in &plan.changes {
        if let Some(&i) = positions.get(&(change.row, change.from, change.layer)) {
            items[i]["start"] = change.to.into();
        }
    }
    out["exposure_count"] = count.into();
    out["exposures_truncated"] = (items.len() < count).into();
    out["exposures"] = Json::Array(items);
}

fn run(cx: &mut AppletContext<'_>, picture: EntityId, args: &Json) -> Answer {
    let arena = cx.arena();
    let seq =
        anim::timeline(arena, picture).ok_or("Create a timeline before using Actor Timing.")?;
    let length = anim::length(arena, picture);
    let fps = seq.rate.as_f64();
    let action = args["action"].as_str().ok_or("Supply an action.")?;
    let fields: &[&str] = match action {
        "list" => &["rows", "frame", "offset", "span_offset"],
        "preview" | "apply" => &["rows", "start", "end", "drawings", "motion", "respace"],
        _ => return Err("Use list, preview or apply.".into()),
    };
    for key in args.as_object().ok_or("Supply an object.")?.keys() {
        if key != "action" && !fields.contains(&key.as_str()) {
            return Err(format!("Unexpected {key} for {action}."));
        }
    }
    let mut result = if action == "list" {
        list(arena, picture, seq, args)?
    } else {
        let req = request(args, seq.tracks.len(), length)?;
        let plan = cadence::plan(arena, picture, &req)?;
        let changes: Vec<_> = plan
            .changes
            .iter()
            .take(SAMPLES)
            .map(|c| json!({"row":c.row,"from":c.from,"to":c.to,"layer":c.layer.to_string()}))
            .collect();
        let mut reply = json!({
            "rows":req.tracks,"start":req.frames.start,"end":req.frames.end,"respace":req.respace,
            "would_change":plan.edit.is_some(),"applied":action=="apply" && plan.edit.is_some(),
            "shifted":plan.shifted, "drawing_count":plan.drawings, "changes":changes,
            "change_count":plan.changes.len(), "changes_truncated":plan.changes.len()>SAMPLES
        });
        if let Some(fps) = req.drawings {
            let mut lane = grid(&req, fps, seq.rate)?;
            exposures(seq, &req, &plan, &mut lane);
            reply["drawings"] = lane;
        }
        if let Some(fps) = req.motion {
            reply["motion"] = grid(&req, fps, seq.rate)?;
        }
        if action == "apply"
            && let Some(edit) = plan.edit
        {
            cx.apply(ArenaEdit(edit)).map_err(err)?;
        }
        reply
    };
    result["picture"] = picture.to_string().into();
    result["frames"] = length.into();
    result["fps"] = fps.into();
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::super::{Session, files::Private};
    use super::*;

    fn timing(s: &mut Session, a: Json) -> Json {
        s.execute("sue_timing", &a).unwrap()
    }

    fn rejected(s: &mut Session, a: &Json) {
        let before = (s.runtime.revision(), s.runtime.engine.history.depth());
        assert!(s.execute("sue_timing", a).is_err(), "{a}");
        assert_eq!(
            before,
            (s.runtime.revision(), s.runtime.engine.history.depth())
        );
    }

    fn scene(s: &mut Session) -> (Json, usize) {
        s.execute(
            "sue_canvas",
            &json!({"action":"new","width":32,"height":24,"transparent":true}),
        )
        .unwrap();
        s.execute(
            "sue_canvas",
            &json!({"action":"timeline","frames":120,"fps":60}),
        )
        .unwrap();
        let folder = s
            .execute("sue_cel", &json!({"action":"folder","name":"Dash"}))
            .unwrap()["layer"]
            .clone();
        let rows = timing(s, json!({"action":"list"}));
        let row = rows["rows"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["owner"] == folder)
            .unwrap();
        assert_eq!(row["supports_drawings"], true);
        assert_eq!(row["supports_motion"], true);
        (folder, row["index"].as_u64().unwrap() as usize)
    }

    #[test]
    fn preview_matches_retimed_reuse_and_blank_with_one_undo_and_independent_reset() {
        let root = Private::new().unwrap();
        let mut s = Session::boot(&root.0, true).unwrap();
        let (folder, row) = scene(&mut s);
        let first = s
            .execute("sue_cel", &json!({"action":"new","layer":folder,"frame":0}))
            .unwrap()["cel"]
            .clone();
        let second = s
            .execute("sue_cel", &json!({"action":"new","layer":folder,"frame":1}))
            .unwrap()["cel"]
            .clone();
        s.execute(
            "sue_cel",
            &json!({"action":"assign","layer":folder,"frame":2,"cel":first}),
        )
        .unwrap();
        s.execute(
            "sue_cel",
            &json!({"action":"blank","layer":folder,"frame":12}),
        )
        .unwrap();
        s.execute(
            "sue_cel",
            &json!({"action":"assign","layer":folder,"frame":17,"cel":second}),
        )
        .unwrap();

        let query = json!({"action":"list","rows":[row],"frame":9});
        let before = timing(&mut s, query.clone());
        let depth = s.runtime.engine.history.depth();
        let mut args = json!({"action":"preview","rows":[row],"start":0,"end":15,"drawings":12,"motion":30,"respace":true});
        let proof = timing(&mut s, args.clone());
        assert_eq!(proof["changed"], false);
        assert_eq!(proof["would_change"], true);
        assert_eq!(proof["revision"], before["revision"]);
        assert_eq!(proof["drawings"]["ticks"], json!([0, 5, 10]));
        assert_eq!(proof["motion"]["ticks"], json!([0, 2, 4, 6, 8, 10, 12, 14]));
        assert_eq!(proof["shifted"], 2);
        assert_eq!(proof["drawings"]["exposures"][2]["previous_start"], 2);
        assert_eq!(proof["drawings"]["exposures"][2]["start"], 10);
        assert_eq!(proof["drawings"]["exposures"][3]["start"], 12);
        assert!(proof["drawings"]["exposures"][3]["cel"].is_null());
        assert_eq!(s.runtime.engine.history.depth(), depth);

        args["action"] = "apply".into();
        args["if_revision"] = proof["revision"].clone();
        let done = timing(&mut s, args.clone());
        assert_eq!(done["changes"], proof["changes"]);
        assert_eq!(done["applied"], true);
        assert_eq!(s.runtime.engine.history.depth(), depth + 1);
        rejected(&mut s, &args);
        let after = timing(&mut s, query.clone());
        let active = &after["rows"][0];
        assert_eq!(active["cel"], second);
        assert_eq!(active["drawings"]["local_fps"], 12);
        assert_eq!(active["drawings"]["tick"], 5);
        assert_eq!(active["drawings"]["next"], 10);
        assert_eq!(active["motion"]["tick"], 8);
        assert_eq!(active["motion"]["spans"][0]["end"], 15);
        let keys = s
            .execute("sue_canvas", &json!({"action":"exposures","layer":folder}))
            .unwrap();
        let positions: Vec<_> = keys["exposures"]
            .as_array()
            .unwrap()
            .iter()
            .map(|entry| entry["frame"].clone())
            .collect();
        assert_eq!(json!(positions), json!([0, 5, 10, 12, 17]));
        for (kind, expected) in [("undo", before), ("redo", after)] {
            let moved = s.execute("sue_action", &json!({"kind":kind})).unwrap();
            assert_eq!(moved["history_moved"], true);
            assert_eq!(timing(&mut s, query.clone())["rows"], expected["rows"]);
        }
        timing(
            &mut s,
            json!({"action":"apply","rows":[row],"start":4,"end":10,"motion":0}),
        );
        let split = timing(&mut s, query);
        assert_eq!(split["rows"][0]["drawings"]["tick"], 5);
        assert_eq!(split["rows"][0]["motion"]["tick"], 9);
        assert!(split["rows"][0]["motion"]["local_fps"].is_null());
        let page = timing(
            &mut s,
            json!({"action":"list","rows":[row],"span_offset":1,"frame":11}),
        );
        let motion = &page["rows"][0]["motion"];
        assert_eq!(motion["span_count"], 2);
        assert_eq!(
            motion["spans"][0],
            json!({"start":10,"end":15,"fps":30,"anchor":0})
        );
        assert!(motion["next_span_offset"].is_null());
        let grid = timing(
            &mut s,
            json!({"action":"preview","rows":[row],"start":7,"end":20,"drawings":24}),
        );
        assert_eq!(grid["drawings"]["ticks"], json!([7, 10, 12, 15, 17]));
        assert_eq!(grid["drawings"]["exposures"][0]["held"], true);
        assert_eq!(grid["drawings"]["exposures"][0]["start"], 5);
        assert_eq!(grid["shifted"], 0);
        let restore = timing(
            &mut s,
            json!({"action":"preview","rows":[row],"start":0,"end":15,"drawings":0,"respace":true}),
        );
        assert_eq!(restore["drawings"]["tick_count"], 15);
        assert_eq!(restore["drawings"]["exposures"][2]["start"], 2);
        let full = timing(
            &mut s,
            json!({"action":"preview","rows":[row],"start":0,"end":15,"drawings":60,"respace":true}),
        );
        assert!(full["drawings"]["local_fps"].is_null());
        assert_eq!(full["drawings"], restore["drawings"]);
    }

    #[test]
    fn public_tool_guards_rows_fields_locks_and_oversubscribed_exposures() {
        let root = Private::new().unwrap();
        let mut s = Session::boot(&root.0, true).unwrap();
        let (folder, row) = scene(&mut s);
        s.execute("sue_camera2d", &json!({"action":"new_camera"}))
            .unwrap();
        let list = timing(&mut s, json!({"action":"list"}));
        let rows = list["rows"].as_array().unwrap();
        let cam = rows.iter().find(|r| r["kind"] == "camera").unwrap();
        assert_eq!(cam["eligible"], false);
        assert!(cam["reason"].is_string());
        let layer = rows.iter().find(|r| r["kind"] == "layer").unwrap();
        assert_eq!(layer["supports_drawings"], false);
        assert_eq!(layer["supports_motion"], true);
        let sample = timing(
            &mut s,
            json!({"action":"preview","rows":[row,layer["index"]],"start":0,"end":120,"motion":0}),
        );
        assert_eq!(sample["motion"]["tick_count"], 120);
        assert_eq!(sample["motion"]["ticks"].as_array().unwrap().len(), SAMPLES);
        assert_eq!(sample["motion"]["truncated"], true);
        let depth = s.runtime.engine.history.depth();
        let noop = timing(
            &mut s,
            json!({"action":"apply","rows":[row,layer["index"]],"start":0,"end":120,"motion":60}),
        );
        assert_eq!(noop["motion"], sample["motion"]);
        assert_eq!(noop["applied"], false);
        assert_eq!(s.runtime.engine.history.depth(), depth);
        rejected(
            &mut s,
            &json!({"action":"apply","rows":[row,layer["index"]],"start":0,"end":12,"drawings":12}),
        );

        let good = json!({"action":"apply","rows":[row],"start":0,"end":20,"motion":12});
        for invalid in [
            json!([]),
            json!([row, row]),
            json!([-1]),
            json!([1.5]),
            json!([true]),
            json!([999]),
            json!(vec![0; 65]),
            json!([row, cam["index"]]),
        ] {
            let mut bad = good.clone();
            bad["rows"] = invalid;
            rejected(&mut s, &bad);
        }
        for (field, value) in [
            ("frame", json!(4)),
            ("offset", json!(0)),
            ("start", json!(20)),
            ("end", json!(121)),
            ("motion", json!(61)),
            ("motion", json!(241)),
            ("motion", json!(-1)),
            ("motion", json!(3.5)),
            ("respace", json!(true)),
            ("respace", json!(false)),
            ("respace", json!("yes")),
        ] {
            let mut bad = good.clone();
            bad[field] = value;
            rejected(&mut s, &bad);
        }
        rejected(&mut s, &json!({"action":"list","frame":120}));
        rejected(&mut s, &json!({"action":"list","drawings":12}));
        rejected(
            &mut s,
            &json!({"action":"apply","rows":[row],"start":0,"end":2}),
        );
        for f in [0, 1] {
            s.execute("sue_cel", &json!({"action":"new","layer":folder,"frame":f}))
                .unwrap();
        }
        rejected(
            &mut s,
            &json!({"action":"apply","rows":[row],"start":0,"end":2,"drawings":12,"respace":true}),
        );
        s.execute("sue_layer", &json!({"action":"select","layer":folder}))
            .unwrap();
        s.execute("sue_action", &json!({"id":"layer.toggle.lock"}))
            .unwrap();
        let locked = timing(&mut s, json!({"action":"list","rows":[row]}));
        assert_eq!(locked["rows"][0]["locked"], true);
        assert_eq!(locked["rows"][0]["eligible"], true);
        rejected(&mut s, &good);
    }

    #[test]
    fn unreadable_spans_are_never_reported_as_defaults() {
        let mut row = Track::new("Actor", anim::CELS);
        row.properties
            .set(Lane::Motion.key(), sue_core::Value::Int(7));
        let mut budget = 5;
        let report = lane_info(&row, Lane::Motion, Rate::FPS_60, 0, 0, &mut budget);
        assert_eq!(report["valid"], false);
        assert!(report["spans"].is_null());
    }
}
