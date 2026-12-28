//! Editable pressure lines for local artists and agents. Layer identities
//! survive conversion, including every exposure that reuses the drawing.
use super::{Answer, EntityId, Json, Tool, err, json, tool};
use sue_core::{Arena, CHILD, PixelFormat, RasterTile2D};
use sue_model::{Geometry, picture};
use sue_paint::{anim, brush, doc, vector};
use sue_wm::{AppletContext, ArenaEdit};

mod edit;
mod report;
mod strokes;
#[cfg(test)]
mod tests;

pub(super) fn tool_spec() -> Tool {
    let stroke = json!({
        "type":"object","required":["points"],"additionalProperties":false,
        "properties":{
            "color":{"type":"string","pattern":"^#[0-9a-fA-F]{6}([0-9a-fA-F]{2})?$","description":"sRGB #RRGGBB or #RRGGBBAA. Default opaque black."},
            "width":{"type":"number","minimum":0.1,"maximum":512,"default":3,"description":"Diameter in layer pixels at full pressure."},
            "closed":{"type":"boolean","description":"Join to the first point. Supply at least three distinct points."},
            "corners":{"type":"boolean","description":"Mark input vertices as sharp corners for Correct Line and inbetween guides."},
            "points":{"type":"array","minItems":1,"maxItems":strokes::CONTROL_LIMIT,
                "description":"Polyline of [x,y] or [x,y,pressure]. Layer-local pixels, top left origin, right and down. Pressure 0 to 1, default 1. One point draws a dot.",
                "items":{"type":"array","minItems":2,"maxItems":3,"items":{"type":"number","minimum":0},
                    "prefixItems":[{"type":"number","minimum":0},{"type":"number","minimum":0},{"type":"number","minimum":0,"maximum":1}]}}
        }
    });
    tool(
        "sue_vector",
        concat!(
            "Make native editable vector drawings. Convert a strictly empty raster layer or sue_cel ink in place with convert. ",
            "All exposures reusing that drawing change together. Use new_cel to insert at a frame without an assignment key, ",
            "including inside a hold. It never replaces a key. Use new_layer for a plain top-level vector layer. ",
            "Create and convert can include strokes. Append adds strokes to a vector layer. Each write is one undo. ",
            "Inspect reports stroke indices, bounds, sampled positions, pressure and arc fractions for inbetween guides. ",
            "Use stroke for a page of exact native points. ",
            "The engine stores extra points along segments. Use sue_inspect for pixels and sue_preview for images."
        ),
        json!({
            "action":{"enum":["new_cel","new_layer","convert","append","inspect"]},
            "layer":{"type":"string","format":"uuid","description":"Layer UUID from sue_layer or ink UUID from sue_cel. Required for convert, append and inspect."},
            "folder":{"type":"string","format":"uuid","description":"Animation folder layer UUID from sue_cel folder or list. Required for new_cel only."},
            "frame":{"type":"integer","minimum":0,"maximum":99999,"description":"Exact zero-based assignment frame for new_cel only."},
            "name":{"type":"string","minLength":1,"maxLength":128,"description":"Optional for new_cel and new_layer. Use unique names within an animation folder."},
            "strokes":{"type":"array","minItems":1,"maxItems":strokes::BATCH,"items":stroke,
                "description":"In paint order. Up to 4096 input points and 65536 pixels of travel per batch. Required for append."},
            "offset":{"type":"integer","minimum":0,"description":"Next stroke page from inspect.next_offset. Omit when requesting a specific stroke."},
            "stroke":{"type":"integer","minimum":0,"description":"Inspect one zero-based stroke index in full detail."},
            "point_offset":{"type":"integer","minimum":0,"description":"Next native sample page for inspect with stroke, from next_point_offset."}
        }),
        &["action"],
        |s, args| s.on_picture(args, run),
    )
}

fn fields(value: &Json, allowed: &[&str]) -> Result<(), String> {
    let object = value.as_object().ok_or("Expected an object.")?;
    if let Some(key) = object.keys().find(|key| !allowed.contains(&key.as_str())) {
        return Err(format!(
            "Unexpected {key}. Expected fields are {}.",
            allowed.join(", ")
        ));
    }
    Ok(())
}

fn id(args: &Json, key: &str) -> Result<EntityId, String> {
    args[key]
        .as_str()
        .and_then(|s| {
            let id = s.parse::<EntityId>().ok()?;
            (!id.is_nil() && id.to_string().eq_ignore_ascii_case(s)).then_some(id)
        })
        .ok_or_else(|| format!("Supply a {key} UUID from the current picture."))
}

fn size([w, h]: [u32; 2]) -> Result<[u32; 2], String> {
    if w == 0 || h == 0 || w.max(h) > doc::MAX_SIDE || u64::from(w) * u64::from(h) > 16_777_216 {
        return Err(
            "Use a raster of at most 16777216 pixels within the picture size limits.".into(),
        );
    }
    Ok([w, h])
}

fn run(cx: &mut AppletContext<'_>, page: EntityId, args: &Json) -> Answer {
    let action = args["action"].as_str().ok_or("Supply a vector action.")?;
    fields(
        args,
        match action {
            "new_layer" => &["action", "name", "strokes"],
            "new_cel" => &["action", "name", "strokes", "folder", "frame"],
            "inspect" if args.get("stroke").is_some() => {
                &["action", "layer", "stroke", "point_offset"]
            }
            "inspect" => &["action", "layer", "offset"],
            "append" | "convert" => &["action", "layer", "strokes"],
            _ => return Err("Unknown vector action.".into()),
        },
    )?;
    let arena = cx.arena();
    if action == "inspect" {
        return report::inspect(arena, page, id(args, "layer")?, args);
    }
    let change = match action {
        "new_layer" | "new_cel" => edit::create(arena, page, args)?,
        _ => edit::draw(arena, page, id(args, "layer")?, args)?,
    };
    cx.apply(ArenaEdit(change.edit)).map_err(err)?;
    // Arguments that could invalidate a read are never accepted on a write.
    report::written(
        cx.arena(),
        page,
        change.layer,
        args,
        change.first,
        &change.lines,
    )
}
