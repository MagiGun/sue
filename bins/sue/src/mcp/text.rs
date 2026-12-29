//! A typed edit of a native Paint text source, even when projected by a camera.

use super::{Answer, Json, Session, Tool, err, json, layers, tool};
use sue_paint::{
    color,
    text::{self, Patch, Request},
    three::world,
};
use sue_type::raster::Justify;
use sue_wm::ArenaEdit;

#[cfg(test)]
mod tests;

pub(super) fn tool_spec() -> Tool {
    let flag = json!({"type":"boolean"});
    let coordinate = json!({"type":"number","minimum":-1000000,"maximum":1000000});
    tool(
        "sue_text",
        concat!(
            "Inspect, preview or apply editable Paint lettering. Inspect takes a Text layer UUID from sue_layer. ",
            "Create with text, x and y, or supply layer to patch only the specified fields. Coordinates and ",
            "bounds [left,top,right,bottom] are source picture pixels before World Space projection. ",
            "Check blocked, missing and clipped in the preview. Resend the same fields with if_revision to apply. ",
            "One change is one undo step. The layer ID stays the same when editing an attached source."
        ),
        json!({
            "action":{"enum":["inspect","preview","apply"]},
            "layer":{"type":"string","format":"uuid","description":"Existing native text layer. Omit to create a new layer."},
            "text":{"type":"string","minLength":1,"maxLength":4096,"description":"Editable text, including line breaks."},
            "x":coordinate,"y":coordinate,
            "size":{"type":"number","minimum":6,"maximum":400,"description":"Font size in pixels. Defaults to 48."},
            "color":{"type":"string","pattern":"^#[0-9A-Fa-f]{6}$","description":"Opaque sRGB ink. Defaults to #000000."},
            "font":{"type":"string","maxLength":256,"description":"Family name, including bundled Inter or Hack. Empty selects the default."},
            "bold":flag,"italic":flag,"underline":flag,"strike":flag,
            "vertical":{"type":"boolean","description":"Set vertical columns."},
            "center":{"type":"boolean","description":"Center the whole text block at x,y."},
            "justify":{"enum":["start","middle","end"],"description":"Alignment between lines in the block."},
            "tracking":{"type":"number","minimum":-0.3,"maximum":1.5,"description":"Additional letter spacing in ems."},
            "leading":{"type":"number","minimum":0,"maximum":3,"description":"Line height multiplier from 0.5 to 3, or 0 for the font default."}
        }),
        &["action"],
        Session::text,
    )
}

fn patch(a: &Json) -> Result<Patch<'_>, String> {
    let color = if let Some(hex) = a["color"].as_str() {
        if hex.len() != 7
            || !hex.starts_with('#')
            || !hex.as_bytes()[1..].iter().all(u8::is_ascii_hexdigit)
        {
            return Err("Use opaque sRGB ink in #RRGGBB format.".into());
        }
        Some(color::parse_hex(hex).ok_or("Invalid ink color.")?)
    } else {
        None
    };
    let justify = match a["justify"].as_str() {
        Some("start") => Some(Justify::Start),
        Some("middle") => Some(Justify::Middle),
        Some("end") => Some(Justify::End),
        Some(_) => return Err("Use start, middle or end for justify.".into()),
        None => None,
    };
    let number = |key: &str| a[key].as_f64().map(|value| value as f32);
    if a["leading"].as_f64().is_some_and(|n| n != 0. && n < 0.5) {
        return Err("Use leading 0 or a multiplier from 0.5 to 3.".into());
    }
    Ok(Patch {
        text: a["text"].as_str(),
        font: a["font"].as_str(),
        color,
        justify,
        x: number("x"),
        y: number("y"),
        size: number("size"),
        tracking: number("tracking"),
        leading: number("leading"),
        center: a["center"].as_bool(),
        vertical: a["vertical"].as_bool(),
        bold: a["bold"].as_bool(),
        italic: a["italic"].as_bool(),
        underline: a["underline"].as_bool(),
        strike: a["strike"].as_bool(),
    })
}

impl Session {
    fn text(&mut self, a: &Json) -> Answer {
        let picture = self.active_picture()?;
        let arena = &self.runtime.engine.world.arena;
        let layer = a
            .get("layer")
            .map(|_| layers::uuid(a, "layer"))
            .transpose()?;
        let action = a["action"].as_str().ok_or("A text action is required.")?;
        let request = match action {
            "inspect" => {
                if a.as_object()
                    .is_none_or(|args| args.keys().any(|k| k != "action" && k != "layer"))
                {
                    return Err("Inspect accepts only the native text layer ID.".into());
                }
                Request::Inspect
            }
            "preview" => Request::Preview(patch(a)?),
            "apply" => Request::Apply(patch(a)?),
            _ => return Err("Choose inspect, preview or apply.".into()),
        };
        let locked = if let Some(id) = layer {
            layers::layer_locked(arena, picture, id)?
                || arena
                    .get_by_id(id)
                    .is_ok_and(sue_model::picture::is_alpha_locked)
        } else {
            arena
                .get_by_id(picture)
                .is_ok_and(sue_model::picture::is_locked)
        };
        if locked && !matches!(request, Request::Inspect) {
            return Err("Unlock the picture, layer, folders, camera and related timeline tracks before editing.".into());
        }
        let camera = layer.and_then(|id| world::owner(arena, id));
        let member = layer
            .filter(|_| camera.is_some())
            .map(|id| world::member(arena, id));
        let (info, edit) = text::prepare(arena, picture, layer, request)?;
        let [w, h] = info.canvas;
        let clipped = info
            .measure
            .bounds
            .is_some_and(|[x0, y0, x1, y1]| x0 < 0. || y0 < 0. || x1 > w as f32 || y1 > h as f32);
        let align = match info.justify {
            Justify::Start => "start",
            Justify::Middle => "middle",
            Justify::End => "end",
        };
        let blocked = info
            .blocked
            .or(locked.then_some("The layer or its container is locked."));
        let mut output = json!({
            "picture":picture.to_string(), "layer":info.layer.map(|id|id.to_string()),
            "camera":camera.map(|id|id.to_string()),"world_member":member.map(|id|id.to_string()),
            "text":info.text,"font":info.font,"size":info.size,"color":color::hex(info.color),
            "x":info.at[0],"y":info.at[1],"center":info.center,"vertical":info.vertical,
            "tracking":info.tracking,"leading":info.leading,"justify":align,
            "bold":info.style.bold,"italic":info.style.italic,"underline":info.style.underline,"strike":info.style.strike,
            "inline_marks":info.marks,"readings":info.readings,"on_path":info.on_path
        });
        output["canvas"] = json!(info.canvas);
        output["bounds"] = json!(info.measure.bounds);
        output["missing"] = info.measure.missing.into();
        output["clipped"] = clipped.into();
        output["locked"] = locked.into();
        output["editable"] = blocked.is_none().into();
        output["blocked"] = json!(blocked);
        output["would_change"] = info.would_change.into();
        if let Some(edit) = edit {
            self.context(|cx| cx.apply(ArenaEdit(edit))).map_err(err)?;
            self.frames(3);
        }
        Ok(output)
    }
}
