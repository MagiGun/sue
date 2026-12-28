//! The same two-bone draft used by Paint. Each call resolves its UUIDs and
//! times afresh. No proposed pose or edit is stored in the session.
use super::{Answer, EntityId, Json, Tool, err, json, tool};
use sue_core::{Arena, CHILD, Rate, Time};
use sue_model::picture;
use sue_paint::{
    anim::{
        self,
        editing::range,
        motion::{
            self, Ease,
            limb::{self, Parts, Point, Rig},
            pins::{START_FPS, START_LENGTH},
        },
        setup,
    },
    composite, doc,
    three::world,
};
use sue_wm::{AppletContext, ArenaEdit};

mod edit;
mod report;
#[cfg(test)]
mod tests;

const MAX_KEYS: usize = 64;

pub(super) fn tool_spec() -> Tool {
    let frame = json!({"type":"integer","minimum":0,"maximum":99999});
    let point = json!({"type":"array","minItems":2,"maxItems":2,"items":{"type":"number"}});
    let key = json!({
        "type":"object","additionalProperties":false,"required":["frame"],
        "properties":{
            "frame":frame,"root":point,"goal":point,
            "flip":{"type":"boolean","description":"Hold the bend on the opposite side from rest. On a straight rightward limb false bends down."},
            "twist":{"type":"number","minimum":-3600,"maximum":3600,"description":"Extra clockwise rotation of the end part in degrees."},
            "ease":{"enum":["smooth","linear","hold"],"description":"Outgoing interpolation. Defaults to the existing easing or smooth. Flip is always held."},
            "replace":{"type":"boolean","description":"Required true to overwrite a pose already keyed at this exact frame. Omit for new keys."}
        }
    });
    tool(
        "sue_limb",
        concat!(
            "Rig two sibling cutouts and an optional hand or foot. Use standalone raster, vector or folder UUIDs from sue_layer. ",
            "Inspect an unbound upper for sibling candidates or any saved part for its rig. ",
            "A new rig needs layer, lower and rest. Use keys to animate root and goal, the desired wrist or ankle. ",
            "Points are [x,y] pixels from the top left of the common parent before camera motion, right and down. ",
            "Read joints for the actual pose and reached for reach limits. Frames start at zero. ",
            "Preview is read-only. Resend the proposal without side, with action apply and if_revision, for one undo step. ",
            "A still gains Paint's default timeline on apply. No action seeks the playhead."
        ),
        json!({
            "action":{"enum":["inspect","preview","apply"]},
            "layer":{"type":"string","format":"uuid","description":"Upper part or any direct member of a saved rig."},
            "lower":{"type":"string","format":"uuid","description":"Lower arm or leg. Saved rigs keep their original parts."},
            "end":{"type":"string","format":"uuid","description":"Optional hand or foot rotating around the solved tip."},
            "rest":{"type":"array","minItems":3,"maxItems":3,"items":point,
                "description":"Original joint positions in order. Shoulder or hip, elbow or knee, wrist or ankle. Each segment must span at least half a pixel."},
            "rebind":{"type":"boolean","description":"Required true to edit a saved rest pose. This adjusts the basis of every existing key."},
            "max_bend":{"type":"number","minimum":0,"maximum":180,"description":"Rig-wide bend limit in degrees. Straight is zero. Default 180."},
            "follow":{"type":"boolean","description":"End part follows the lower rotation by default. Set false to keep a foot level before twist."},
            "frame":{"type":"integer","minimum":0,"maximum":99999,"description":"Frame to sample after the proposed edits. Defaults to zero."},
            "keys":{"type":"array","minItems":1,"maxItems":MAX_KEYS,"items":key,
                "description":"Key poses in strictly increasing frame order. Omitted controls sample the draft including earlier edits. A first key after frame zero also adds a neutral key at zero."},
            "move_key":{"type":"object","required":["from","to"],"additionalProperties":false,
                "properties":{"from":frame,"to":frame},"description":"Move one saved pose to a free frame instead of supplying keys."},
            "delete_key":{"type":"integer","minimum":0,"maximum":99999,"description":"Delete one exact pose instead of supplying keys or move_key. Keeps the rig."},
            "offset":{"type":"integer","minimum":0,"description":"Inspect only. Use next_offset for more key_frames or unbound sibling choices."},
            "side":{"type":"integer","minimum":1,"maximum":1024,"description":"Preview only. Include a composited PNG with this maximum edge on white."}
        }),
        &["action", "layer"],
        |s, a| s.on_picture(a, run),
    )
}

struct Clock {
    rate: Rate,
    frames: u32,
    new_timeline: bool,
}

impl Clock {
    fn read(arena: &Arena, page: EntityId) -> Self {
        let seq = anim::timeline(arena, page);
        Self {
            rate: seq.map_or(Rate::new(START_FPS, 1), |s| s.rate),
            frames: seq.map_or(START_LENGTH, |_| anim::length(arena, page)),
            new_timeline: seq.is_none(),
        }
    }

    fn frame(&self, value: &Json) -> Result<u32, String> {
        value
            .as_u64()
            .filter(|&f| f < u64::from(self.frames))
            .map(|f| f as u32)
            .filter(|&f| anim::frame_index(self.at(f), self.rate) == i64::from(f))
            .ok_or_else(|| format!("Use an integer frame from 0 through {}.", self.frames - 1))
    }

    fn at(&self, frame: u32) -> Time {
        Time::from_frames(i64::from(frame), self.rate)
    }

    // Never round a subframe key onto a different pose. The model can keep
    // more precise times than the frame-only editing interface can address.
    fn starts(&self, rig: &Rig) -> (Vec<u32>, usize) {
        let mut starts = Vec::new();
        let mut off_grid = 0;
        for time in rig.times() {
            let f = anim::frame_index(time, self.rate);
            if !(0..i64::from(self.frames)).contains(&f) || self.at(f as u32) != time {
                off_grid += 1;
            } else {
                starts.push(f as u32);
            }
        }
        (starts, off_grid)
    }
}

fn run(cx: &mut AppletContext<'_>, page: EntityId, a: &Json) -> Answer {
    let action = a["action"].as_str().ok_or("Choose a limb action.")?;
    match action {
        "inspect" => edit::fields(a, &["action", "layer", "frame", "offset"])?,
        "preview" | "apply"
            if a.get("offset").is_some() || (action == "apply" && a.get("side").is_some()) =>
        {
            return Err("Use offset only for inspect and side only for preview.".into());
        }
        "preview" | "apply" => {}
        _ => return Err("Choose inspect, preview or apply.".into()),
    }
    let arena = cx.arena();
    let clock = Clock::read(arena, page);
    let frame = a.get("frame").map_or(Ok(0), |v| clock.frame(v))?;
    let layer = edit::uuid(a, "layer")?;
    let mut rig = Rig::open(arena, page, layer)?;
    if rig.size().iter().any(|n| !(1..=doc::MAX_SIDE).contains(n)) {
        return Err("Invalid picture dimensions.".into());
    }
    let discover = !rig.saved() && action == "inspect";
    if !discover {
        edit::parts(arena, &mut rig, a)?;
    }
    edit::check(arena, &rig, layer, discover)?;
    let mut reply = json!({
        "action":action,"picture":page.to_string(),"layer":layer.to_string(),
        "upper":rig.parts().upper.to_string(),"parent":doc::folder_of(arena, layer).map(|id|id.to_string()),
        "saved":rig.saved() || action == "apply","canvas":rig.size(),"frame":frame,
        "frames":clock.frames,"rate":[clock.rate.numerator(),clock.rate.denominator()],
        "new_timeline":clock.new_timeline
    });
    if discover {
        report::choices(arena, &rig, a, &mut reply)?;
        return Ok(reply);
    }
    let (mut starts, off_grid) = clock.starts(&rig);
    reply["off_grid_key_count"] = off_grid.into();
    if off_grid > 0 {
        let issue =
            "This rig has subframe or out-of-range keys. Check the active timeline in Paint.";
        if action != "inspect" {
            return Err(issue.into());
        }
        reply["edit_issue"] = issue.into();
    } else if action != "inspect" && edit::adjust(&mut rig, &clock, &starts, a)? {
        starts = clock.starts(&rig).0;
    }
    reply["key_count"] = (starts.len() + off_grid).into();
    report::pose(
        arena,
        &rig,
        &starts,
        (frame, clock.at(frame)),
        a,
        &mut reply,
    )?;
    // Finish all validation and reporting before the sole mutation.
    if action == "apply" {
        let edit = rig
            .edit(arena)?
            .ok_or("The proposal makes no change to this rig.")?;
        cx.apply(ArenaEdit(edit)).map_err(err)?;
    }
    Ok(reply)
}
