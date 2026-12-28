//! Project-wide named colors, including the live links on Auto Paint Frames
//! masks. Frame numbers always refer to the current picture's time grid.
use super::{Answer, EntityId, Json, Session, Tool, err, json, tool};
use doc::swatches::{
    self as palette,
    animation::{self, ColorKey, Transition},
};
use sue_core::{Arena, Color, ColorSpace, Rate, Time};
use sue_model::picture;
use sue_paint::{anim, color, doc};

mod edit;
mod looks;
mod report;
#[cfg(test)]
mod tests;

const PAGE: usize = 32;

pub(super) fn tool_spec() -> Tool {
    let rgba = json!({
        "type":"string","pattern":"^#[0-9a-fA-F]{6}([0-9a-fA-F]{2})?$",
        "description":"Straight sRGB #RRGGBB or #RRGGBBAA. Six digits preserve the current alpha on recolor and key. A new swatch defaults to opaque."
    });
    let name = json!({"type":"string","minLength":1,"maxLength":128,
        "description":"Printable name. Use up to 80 characters for a look or 128 for a swatch."});
    let frame = json!({"type":"integer","minimum":0,"maximum":99999,"description":"Zero-based frame on the active picture's timeline."});
    let offset = json!({"type":"integer","minimum":0});
    let mut entry = tool(
        "sue_swatches",
        concat!(
            "Open a picture in Paint to work with Project Colors shared across all pictures. List swatch UUIDs or inspect one for linked fills, saved color pins, keys and optional sample_frames. ",
            "Use a swatch UUID with sue_color_pins to paint linked masks. Add colors in one palette edit, rename or recolor the base. ",
            "Use key with frame and color. Replacing a key requires replace=true. Use unkey to remove one exact key. Use move_key or copy_key with frame and an empty to_frame. ",
            "Use looks to page named variants, or looks with name and frame to inspect saved colors, linked users, locks and key conflicts before applying. ",
            "A timeline is required to save_look (snapshot all or selected swatches at frame or the playhead) and apply_look (key the entire look at an explicit frame). ",
            "Use name for look actions. Confirm existing names or destination keys with replace=true. Use if_revision from looks to guard the edit. forget_look removes the named variant and preserves its keys. ",
            "Keys use the current picture's rate and shared elapsed time. The base applies to stills and before the first key. ",
            "Read frame defaults to the playhead. Frames start at zero. The rgba array holds sRGB and opacity bytes from 0 to 255. ",
            "Use next_offset for more swatches or looks and next_key_offset, next_usage_offset and next_pin_offset for inspect pages. ",
            "Palette undo and redo use sue_action commands color.project.undo and color.project.redo."
        ),
        json!({
            "action":{"enum":["list","inspect","add","rename","recolor","key","unkey","move_key","copy_key","looks","save_look","apply_look","forget_look"]},
            "swatch":{"type":"string","format":"uuid","description":"Project swatch UUID for single-color operations."},
            "swatches":{"type":"array","minItems":1,"maxItems":looks::MAX_SELECTION,"uniqueItems":true,"items":{"type":"string","format":"uuid"},
                "description":"save_look only. Select project swatches by UUID. Omit for all."},
            "base":{"type":"boolean","description":"apply_look only. True keys each member's current base color instead of the saved variant. Base colors stay unchanged."},
            "colors":{"type":"array","minItems":1,"maxItems":PAGE,"description":"Named swatches in palette order. Add only.",
                "items":{"type":"object","required":["name","color"],"additionalProperties":false,"properties":{"name":name,"color":rgba}}},
            "color":rgba,"name":name,
            "frame":frame,"to_frame":frame,
            "sample_frames":{"type":"array","minItems":1,"maxItems":64,"items":frame,"description":"Optional additional sample frames for inspect, in request order."},
            "transition":{"enum":["hold","linear"],"description":"From this key to the next. Defaults to hold for a look or a new key. Single-key updates preserve the previous setting if omitted."},
            "replace":{"type":"boolean","description":"Confirm replacing existing keys on this frame or replacing an entire saved look, removing any omitted members."},
            "offset":offset,"key_offset":offset,"usage_offset":offset,"pin_offset":offset
        }),
        &["action"],
        run,
    );
    entry.schema["title"] = json!(sue_lang::text("paint", "project-colors"));
    entry
}

fn fields(args: &Json, allowed: &[&str]) -> Result<(), String> {
    let obj = args.as_object().ok_or("Expected an object.")?;
    if let Some(key) = obj.keys().find(|key| !allowed.contains(&key.as_str())) {
        return Err(format!(
            "Unexpected {key}. Expected only {}.",
            allowed.join(", ")
        ));
    }
    Ok(())
}

fn uuid(value: &Json) -> Result<EntityId, String> {
    value
        .as_str()
        .and_then(|value| {
            let id = value.parse::<EntityId>().ok()?;
            (!id.is_nil() && id.to_string().eq_ignore_ascii_case(value)).then_some(id)
        })
        .ok_or_else(|| "Choose a swatch UUID from list.".into())
}

fn swatch_id(arena: &Arena, args: &Json) -> Result<EntityId, String> {
    let id = uuid(&args["swatch"])?;
    if palette::color(arena, id).is_none() || !palette::list(arena).contains(&id) {
        return Err("This swatch does not belong to a project palette.".into());
    }
    Ok(id)
}

#[derive(Clone, Copy)]
struct Clock {
    picture: EntityId,
    rate: Option<Rate>,
    frames: u32,
    frame: u32,
}

impl Clock {
    fn active(s: &Session, args: &Json) -> Result<Self, String> {
        let picture = s.active_picture()?;
        let arena = &s.runtime.engine.world.arena;
        let rate = anim::timeline(arena, picture).map(|seq| seq.rate);
        let frames = if rate.is_some() {
            anim::length(arena, picture)
        } else {
            1
        };
        let current = s
            .runtime
            .applets
            .get(&s.paint)
            .and_then(|a| a.playhead(arena))
            .map_or(0, |c| c.frame);
        let mut clock = Self {
            picture,
            rate,
            frames,
            frame: current.min(frames - 1),
        };
        if let Some(value) = args.get("frame") {
            clock.frame = clock.position(value)?;
        }
        Ok(clock)
    }

    fn position(self, value: &Json) -> Result<u32, String> {
        value
            .as_u64()
            .filter(|&n| n < u64::from(self.frames))
            .map(|n| n as u32)
            .ok_or_else(|| format!("Choose a zero-based frame below {}.", self.frames))
    }

    fn time(self) -> Option<Time> {
        self.rate
            .map(|rate| Time::from_frames(i64::from(self.frame), rate))
    }
}

fn run(s: &mut Session, args: &Json) -> Answer {
    let action = args["action"]
        .as_str()
        .ok_or("Supply a Project Colors action.")?;
    fields(
        args,
        match action {
            "list" => &["action", "offset", "frame"],
            "looks" => &["action", "name", "offset", "frame"],
            "save_look" => &["action", "name", "swatches", "frame", "replace"],
            "apply_look" => &["action", "name", "frame", "base", "transition", "replace"],
            "forget_look" => &["action", "name"],
            "inspect" => &[
                "action",
                "swatch",
                "frame",
                "sample_frames",
                "key_offset",
                "usage_offset",
                "pin_offset",
            ],
            "add" => &["action", "colors"],
            "rename" => &["action", "swatch", "name"],
            "recolor" => &["action", "swatch", "color"],
            "key" => &[
                "action",
                "swatch",
                "frame",
                "color",
                "transition",
                "replace",
            ],
            "unkey" => &["action", "swatch", "frame"],
            "move_key" | "copy_key" => &["action", "swatch", "frame", "to_frame"],
            _ => return Err("Unknown Project Colors action.".into()),
        },
    )?;
    let clock = Clock::active(s, args)?;
    if matches!(action, "looks" | "save_look" | "apply_look" | "forget_look") {
        return looks::run(s, action, clock, args);
    }
    let arena = &s.runtime.engine.world.arena;
    if action == "list" {
        let ids = palette::list(arena);
        return report::list(arena, clock, action, &ids, report::offset(args, "offset")?);
    }
    if action == "add" {
        let (change, ids) = edit::add(arena, args)?;
        apply(s, change)?;
        return report::list(&s.runtime.engine.world.arena, clock, action, &ids, 0);
    }
    let id = swatch_id(arena, args)?;
    if action == "inspect" {
        let links = report::Links::read(arena, id);
        return report::inspect(arena, clock, id, &links, args);
    }
    let request = edit::prepare(arena, clock, id, action, args)?;
    apply(s, request.edit)?;
    let arena = &s.runtime.engine.world.arena;
    let links = report::Links::read(arena, id);
    let mut response = report::inspect(arena, request.at, id, &links, args)?;
    response["previous"] = request.previous;
    Ok(response)
}

fn apply(s: &mut Session, edit: doc::Edit) -> Result<(), String> {
    // Palette edits, dirty marks and id cache share the UI's own history.
    // A picture undo must never reverse another canvas's palette change.
    s.runtime
        .applets
        .get_mut(&s.paint)
        .ok_or("Open the Paint workspace.")?
        .apply_project_edit(&mut s.runtime.engine.world.arena, "color.project", edit)
        .ok_or("The current applet does not provide project colors.")?
}
