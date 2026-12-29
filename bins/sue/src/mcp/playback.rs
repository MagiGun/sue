//! Configure Paint playback without starting it, seeking or preparing frames.

use super::{Answer, EntityId, Json, Tool, err, json, tool};
use sue_model::picture;
use sue_paint::anim::{
    self,
    setup::{Playback, Settings},
};
use sue_wm::{AppletContext, ArenaEdit};

#[cfg(test)]
mod tests;

pub(super) fn tool_spec() -> Tool {
    tool(
        "sue_playback",
        concat!(
            "Inspect playback settings on the active picture's timeline. ",
            "The zero-based playback range includes start and excludes end. ",
            "Preview returns proposed settings and the uncompressed RGBA bytes per preview frame. ",
            "Actual cache use and coverage vary. No frames are rendered or played. ",
            "Repeat with apply and the preview revision as if_revision for one undoable edit."
        ),
        json!({
            "action":{"type":"string","enum":["inspect","preview","apply"]},
            "render_first":{"type":"boolean","description":"Prepare frames before playback. False keeps preparation off even when setting preview_divisor."},
            "preview_divisor":{"type":"integer","enum":[1,2,4],"description":"Full (1), half (2) or quarter (4) resolution on each axis. Setting this enables render_first unless explicitly overridden."},
            "real_time":{"type":"boolean","description":"Allow skipping late frames to keep time. False requests every frame."},
            "render_camera":{"type":"boolean","description":"Use the 2D camera view during playback."}
        }),
        &["action"],
        |s, a| s.on_picture(a, run),
    )
}

fn run(cx: &mut AppletContext<'_>, picture: EntityId, args: &Json) -> Answer {
    let arena = cx.arena();
    let seq = anim::timeline(arena, picture).ok_or("Create a timeline before setting playback.")?;
    let frames = anim::length(arena, picture);
    let (start, last) = Settings::of(arena, picture).range(frames);
    let end = last + 1;
    let current = Playback::of(arena, picture);
    let mut next = current;
    // Session::execute validates types and the divisor enum and removes if_revision.
    if args["action"] == "inspect" && args.as_object().is_some_and(|obj| obj.len() > 1) {
        return Err("Use preview or apply to supply playback settings.".into());
    }
    if let Some(divisor) = args["preview_divisor"].as_u64() {
        next.preview_divisor = divisor as u32;
        next.render_first = true;
    }
    if let Some(enabled) = args["render_first"].as_bool() {
        next.render_first = enabled;
    }
    if let Some(enabled) = args["real_time"].as_bool() {
        next.real_time = enabled;
    }
    if let Some(enabled) = args["render_camera"].as_bool() {
        next.render_camera = enabled;
    }

    let size =
        picture::size(arena.get_by_id(picture).map_err(err)?).ok_or("Missing canvas size.")?;
    let [w, h] = size.map(|side| side.div_ceil(next.preview_divisor));
    let bytes = (u64::from(w) * u64::from(h))
        .checked_mul(4)
        .ok_or("Preview frame byte count is too large.")?;
    let applied = args["action"] == "apply" && current != next;
    let reply = json!({
        "picture":picture.to_string(), "fps":seq.rate.as_f64(), "rate":super::rates::pair(seq.rate), "frames":frames,
        "start":start, "end":end, "playback_frames":end-start,
        "render_first":next.render_first, "preview_divisor":next.preview_divisor,
        "real_time":next.real_time, "render_camera":next.render_camera,
        "preview_size":[w,h], "raw_bytes_per_frame":bytes,
        "would_change":current != next, "applied":applied
    });
    if applied {
        cx.apply(ArenaEdit(next.apply(picture))).map_err(err)?;
    }
    Ok(reply)
}
