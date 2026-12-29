//! Inspect or time one storyboard panel without rewriting its source
//! timeline. Preview and apply prepare the same validated transaction.

use super::{Answer, EntityId, Json, Tool, err, json, rates, tool};
use sue_paint::anim::storyboard::{Board, MAX_FRAMES, MAX_PANELS, Transition};
use sue_wm::{AppletContext, ArenaEdit};

#[cfg(test)]
mod tests;

pub(super) fn tool_spec() -> Tool {
    let offset = json!({"type":"integer","minimum":-(MAX_FRAMES as i32),"maximum":MAX_FRAMES});
    let frame = json!({"type":"integer","minimum":0,"maximum":MAX_FRAMES-1});
    tool(
        "sue_storyboard",
        concat!(
            "Inspect one zero-based storyboard panel (default 0) and the board length. ",
            "Preview or apply timing to panel, or append:true with first and optional last to add from the active timeline. ",
            "Source endpoints are inclusive and may run in reverse. A still defaults to a one-second hold. ",
            "Duration, overlap, sound_in and sound_out are board frames. Incoming transitions share frames with the preceding shot. ",
            "Cut is zero overlap. Dissolve and wipe need positive overlap, leaving one unshared frame per panel. ",
            "Signed sound offsets move the audio start or end relative to picture cuts. Negative means earlier, positive later. ",
            "Use the preview revision as if_revision for one undoable apply. Use sue_file export_animatic for AVI."
        ),
        json!({
            "action":{"type":"string","enum":["inspect","preview","apply"]},
            "panel":{"type":"integer","minimum":0,"maximum":MAX_PANELS-1},
            "append":{"type":"boolean"},
            "title":{"type":"string"},
            "first":frame,"last":frame,
            "duration":{"type":"integer","minimum":1,"maximum":MAX_FRAMES},
            "transition":{"type":"string","enum":["cut","dissolve","wipe"]},
            "overlap":{"type":"integer","minimum":0,"maximum":MAX_FRAMES-1},
            "sound_in":offset,"sound_out":offset
        }),
        &["action"],
        |session, args| session.on_picture(args, run),
    )
}

fn prepare(board: &mut Board, args: &Json) -> Result<usize, String> {
    // Session::execute checked integer bounds, types and the transition enum.
    let number = |key: &str| args[key].as_u64().map(|n| n as u32);
    let index = if args["append"].as_bool().unwrap_or(false) {
        if args.get("panel").is_some() {
            return Err("Choose either panel or append.".into());
        }
        let first = number("first").ok_or("Supply the first source frame for append.")?;
        board.add(
            board.active(),
            first,
            number("last").unwrap_or(first),
            String::new(),
        )?
    } else {
        if args.as_object().is_none_or(|obj| {
            obj.keys()
                .all(|key| matches!(key.as_str(), "action" | "panel" | "append"))
        }) {
            return Err("Supply the timing or title to change.".into());
        }
        number("panel").ok_or("Choose a panel to edit or use append:true.")? as usize
    };
    let panel = board
        .panels
        .get_mut(index)
        .ok_or("Choose an existing panel.")?;
    if let Some(title) = args["title"].as_str() {
        title.clone_into(&mut panel.title);
    }
    panel.first = number("first").unwrap_or(panel.first);
    panel.last = number("last").unwrap_or(panel.last);
    panel.duration = number("duration").unwrap_or(panel.duration);
    if let Some(offset) = args["sound_in"].as_i64() {
        panel.sound_in = offset as i32;
    }
    if let Some(offset) = args["sound_out"].as_i64() {
        panel.sound_out = offset as i32;
    }
    let overlap = number("overlap");
    match args["transition"].as_str() {
        Some("cut") => {
            if overlap.is_some_and(|n| n != 0) {
                return Err("Use zero overlap for a cut.".into());
            }
            panel.overlap = 0;
            panel.transition = Transition::Dissolve;
        }
        Some(kind) => {
            panel.overlap = overlap.unwrap_or(panel.overlap);
            if panel.overlap == 0 {
                return Err("Set a positive overlap for a dissolve or wipe.".into());
            }
            panel.transition = if kind == "wipe" {
                Transition::Wipe
            } else {
                Transition::Dissolve
            };
        }
        None => {
            if let Some(overlap) = overlap {
                panel.overlap = overlap;
                if overlap == 0 {
                    panel.transition = Transition::Dissolve;
                }
            }
        }
    }
    Ok(index)
}

fn run(cx: &mut AppletContext<'_>, picture: EntityId, args: &Json) -> Answer {
    let arena = cx.arena();
    let mut board = Board::open(arena, picture)?;
    let (index, edit) = if args["action"] == "inspect" {
        if args.as_object().is_some_and(|obj| {
            obj.keys()
                .any(|key| !matches!(key.as_str(), "action" | "panel"))
        }) {
            return Err("Use preview or apply to change a panel.".into());
        }
        let index = args["panel"].as_u64().unwrap_or(0) as usize;
        if args.get("panel").is_some() && index >= board.panels.len() {
            return Err("Choose an existing panel.".into());
        }
        (index, None)
    } else {
        let index = prepare(&mut board, args)?;
        (index, board.edit(arena, None)?)
    };
    let active = &board.sources()[board.active()];
    let mut reply = json!({
        "picture":picture.to_string(), "panels":board.panels.len(), "frames":board.frames(),
        "camera":board.camera, "rate":rates::pair(board.rate()), "fps":board.rate().as_f64(),
        "active_source":active.name, "active_length":active.length,
        "would_change":edit.is_some(), "applied":false
    });
    if let Some(panel) = board.panels.get(index) {
        let transition = if panel.overlap == 0 {
            "cut"
        } else if panel.transition == Transition::Wipe {
            "wipe"
        } else {
            "dissolve"
        };
        let source = board.source(index).map(|i| &board.sources()[i].name);
        reply["panel"] = json!({
            "index":index, "source":source, "title":panel.title, "first":panel.first, "last":panel.last,
            "start":board.start(index), "duration":panel.duration, "transition":transition,
            "overlap":panel.overlap, "max_overlap":board.max_overlap(index),
            "sound_in":panel.sound_in, "sound_out":panel.sound_out
        });
    }
    if args["action"] == "apply"
        && let Some(edit) = edit
    {
        cx.apply(ArenaEdit(edit)).map_err(err)?;
        reply["applied"] = true.into();
    }
    Ok(reply)
}
