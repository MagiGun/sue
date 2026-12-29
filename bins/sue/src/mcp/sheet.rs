//! Dialogue and camera instructions are sparse annotations on the active
//! timeline. A reviewed request changes one heading or one instruction.
use super::{Answer, EntityId, Json, Tool, err, json, tool};
use sue_paint::anim::{
    self,
    xdts::{self, CueKind, Cues},
};
use sue_wm::{AppletContext, ArenaEdit};

mod report;
#[cfg(test)]
mod tests;
pub(super) use report::summary;

const FIELDS: [(&str, CueKind); 2] = [("dialogue", CueKind::Dialogue), ("camera", CueKind::Camera)];
const PAGE: usize = 16;

pub(super) fn tool_spec() -> Tool {
    tool(
        "sue_sheet",
        concat!(
            "Inspect or edit dialogue and camera annotations on the active exposure sheet. Use sue_cel for drawings. ",
            "List headings by field and track. Read one frame or page through a track's explicit records. All indices start at zero. ",
            "Preview then apply one heading, column move or frame and values. Append at the current column count or rename a lower track. ",
            "Resend the reviewed fields with if_revision on apply. One undo per change. These cues do not move a camera or play audio."
        ),
        json!({
            "action":{"enum":["list","read","preview","apply"]},
            "field":{"enum":["dialogue","camera"],"description":"Required except on list. XDTS fields 3 and 5."},
            "track":{"type":"integer","minimum":0,"maximum":4095,"description":"Column number within the field. Empty and repeated headings are valid."},
            "heading":{"type":"string","maxLength":65536,"description":"Up to 64 KiB. Preview or apply a heading. Use the next track number to append. Do not include frame or values."},
            "move_to":{"type":"integer","minimum":0,"maximum":4095,"description":"Move track with all its rows to this existing slot in the same field."},
            "remove_empty":{"type":"boolean","const":true,"description":"Remove one empty track only when can_remove_empty is true."},
            "frame":{"type":"integer","minimum":0,"maximum":99999,"description":"Zero-based timeline frame. On read omit to list stored rows."},
            "values":{"type":"array","maxItems":7,"items":{"type":"string"},
                "description":"Dialogue [speaker, optional line]. Camera [direction, x, y, magnification percent, angle, center x, center y] with optional trailing fields. Preserve empty strings. SYMBOL_HYPHEN continues the preceding cue. [] clears."},
            "offset":{"type":"integer","minimum":0,"description":"Use next_offset from list or read to continue the same page sequence."}
        }),
        &["action"],
        |s, a| s.on_picture(a, run),
    )
}

fn validate(a: &Json) -> Result<&str, String> {
    let action = a["action"].as_str().ok_or("Choose a sheet action.")?;
    let fields: &[&str] = match action {
        "list" => &["field", "offset"],
        "read" if a.get("frame").is_some() => &["field", "track", "frame"],
        "read" => &["field", "track", "offset"],
        "preview" | "apply" if a.get("move_to").is_some() => &["field", "track", "move_to"],
        "preview" | "apply" if a.get("remove_empty").is_some() => {
            &["field", "track", "remove_empty"]
        }
        "preview" | "apply" if a.get("heading").is_some() => &["field", "track", "heading"],
        "preview" | "apply" => &["field", "track", "frame", "values"],
        _ => return Err("Choose list, read, preview or apply.".into()),
    };
    for key in a.as_object().ok_or("Expected sheet arguments.")?.keys() {
        if key != "action" && !fields.contains(&key.as_str()) {
            return Err(format!("Unexpected {key} for this sheet operation."));
        }
    }
    Ok(action)
}

fn index(a: &Json, key: &str) -> Result<usize, String> {
    a[key]
        .as_u64()
        .and_then(|n| usize::try_from(n).ok())
        .ok_or_else(|| format!("Supply a zero-based {key}."))
}

fn run(cx: &mut AppletContext<'_>, picture: EntityId, a: &Json) -> Answer {
    let action = validate(a)?;
    let arena = cx.arena();
    let seq = anim::timeline(arena, picture)
        .ok_or("Create a timeline before working with sheet cues.")?;
    let frames = anim::length(arena, picture);
    let cues = Cues::of(seq)?;
    let mut reply = json!({
        "picture":picture.to_string(),"action":action,"frames":frames,
        "rate":super::rates::pair(seq.rate),
        "editable":!sue_model::picture::is_locked(arena.get_by_id(picture).map_err(err)?),
        "fields":summary(&cues)
    });
    let offset = if a.get("offset").is_some() {
        index(a, "offset")?
    } else {
        0
    };
    if action == "list" {
        report::columns(&cues, a["field"].as_str(), offset, &mut reply);
        return Ok(reply);
    }
    let (name, kind) = FIELDS
        .into_iter()
        .find(|(field, _)| a["field"] == *field)
        .ok_or("Choose dialogue or camera.")?;
    let track = index(a, "track")?;
    reply["field"] = name.into();
    reply["track"] = track.into();
    let names = cues.names(kind);
    let heading = names.get(track);
    let rename = a.get("heading").is_some();
    if heading.is_none() && (!rename || track != names.len()) {
        return Err("Choose an existing track or append a heading at the column count.".into());
    }
    report::heading(heading.map(String::as_str), true, &mut reply);
    reply["can_remove_empty"] = cues.can_remove_empty(kind, track).into();
    let frame = if a.get("frame").is_some() {
        let f = u32::try_from(index(a, "frame")?)
            .ok()
            .filter(|&f| f < frames)
            .ok_or("Choose a frame inside this timeline.")?;
        reply["frame"] = f.into();
        Some(f)
    } else {
        None
    };
    if action == "read" {
        report::rows(&cues, kind, track, frame, offset, &mut reply);
        return Ok(reply);
    }
    let edit = if a.get("move_to").is_some() || a.get("remove_empty").is_some() {
        let op = if a.get("move_to").is_some() {
            let to = index(a, "move_to")?;
            reply["move_to"] = to.into();
            xdts::ColumnEdit::MoveTo(to)
        } else if a["remove_empty"] == true {
            reply["remove_empty"] = true.into();
            xdts::ColumnEdit::RemoveEmpty
        } else {
            return Err("Supply remove_empty as true.".into());
        };
        drop(cues);
        xdts::arrange_column(arena, picture, kind, track, op)?
    } else if let Some(next) = a["heading"].as_str() {
        if next.len() > 65_536 {
            return Err("Keep one heading within 64 KiB.".into());
        }
        reply["append"] = heading.is_none().into();
        reply["new_heading"] = json!(next);
        drop(cues);
        xdts::set_heading(arena, picture, kind, track, next)?
    } else {
        let f = frame.ok_or("Supply frame and values, or a heading.")?;
        let values = a["values"]
            .as_array()
            .filter(|v| v.len() <= 7)
            .ok_or("Supply an array of strings. Use [] to clear.")?;
        if values
            .iter()
            .filter_map(Json::as_str)
            .map(str::len)
            .sum::<usize>()
            > 65_536
        {
            return Err("Keep one instruction within 64 KiB.".into());
        }
        let values = values
            .iter()
            .map(|v| {
                v.as_str()
                    .map(String::from)
                    .ok_or("Use exact strings for cue values, including camera numbers.")
            })
            .collect::<Result<Vec<_>, _>>()?;
        report::rows(&cues, kind, track, Some(f), 0, &mut reply);
        let restart = values.is_empty()
            && cues.cell(kind, track, f).is_some()
            && cues
                .cell(kind, track, f + 1)
                .is_some_and(|v| v[0] == xdts::HOLD);
        reply["restart_frame"] = json!(restart.then_some(f + 1));
        reply["new_values"] = json!(values);
        drop(cues);
        xdts::set_cue(arena, picture, kind, track, f, &values)?
    };
    reply["would_change"] = edit.is_some().into();
    if action == "apply"
        && let Some(edit) = edit
    {
        cx.apply(ArenaEdit(edit)).map_err(err)?;
    }
    Ok(reply)
}
