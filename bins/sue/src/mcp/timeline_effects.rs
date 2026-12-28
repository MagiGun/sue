//! Edit Timeline Effects through the same staged curves and single undo
//! step as Paint. The requested frame never moves the user's playhead.

use super::{Answer, EntityId, Json, Tool, err, json, tool};
use sue_core::{Arena, CHILD, Entity, Rate, Time};
use sue_model::{Animation, picture};
use sue_paint::{
    anim::{
        self,
        editing::range,
        motion::{
            self, Ease,
            fx::{self, Draft, Kind, Stage},
        },
    },
    composite, doc,
    three::world,
};
use sue_wm::{AppletContext, ArenaEdit};

mod input;
mod report;
#[cfg(test)]
mod tests;

const EDITS: usize = 64;
const SIDE: u32 = 1024;

// Channel identities are stored as fx.<stage>.<parameter>. Keep discovery,
// validation and output on the engine's table, independent of translated UI.
fn name(kind: Kind) -> &'static str {
    kind.params()[0]
        .name
        .split('.')
        .nth(1)
        .expect("FX stage name")
}

fn parameter(param: &fx::Param) -> &'static str {
    param.name.rsplit('.').next().expect("FX parameter name")
}

pub(super) fn tool_spec() -> Tool {
    let stages = Kind::ALL.map(name);
    let frame = json!({"type":"integer","minimum":0,"maximum":99999});
    let mut values = json!({});
    for param in Kind::ALL.into_iter().flat_map(Kind::params) {
        values[parameter(param)] = json!({"type":"number"});
    }
    let edit = json!({
        "type":"object","additionalProperties":false,"required":["op"],
        "properties":{
            "op":{"type":"string","enum":["key","delete_key","enable","remove","order"]},
            "stage":{"type":"string","enum":stages,"description":"Required except for order."},
            "frame":frame,
            "values":{"type":"object","properties":values,"additionalProperties":false,
                      "minProperties":1,"description":"Key only. Use parameter names and ranges from inspect.available. Omitted values use the current sample or initial settings."},
            "ease":{"type":"string","enum":Ease::ALL.map(Ease::name),"description":"Key only. Outgoing interpolation. Omit to retain the current easing."},
            "replace":{"type":"boolean","description":"Key only. Must be true to overwrite a key, false or omitted to insert."},
            "enabled":{"type":"boolean","description":"Required for enable. False bypasses the stage while retaining all keys."},
            "stages":{"type":"array","minItems":1,"maxItems":stages.len(),"uniqueItems":true,
                      "items":{"type":"string","enum":stages},"description":"Order only. All current stages in the order they should run."}
        }
    });
    tool(
        "sue_timeline_effects",
        concat!(
            "Inspect sampled layer effects, available parameters, stage order and key times on the active timeline. ",
            "Frames start at zero. Key and delete_key affect all channels of one stage at the edit frame (default the requested frame). ",
            "Key creates a missing stage. Deleting its final key removes it. Remove deletes an entire stage. ",
            "Preview an ordered edits list without changing the document. Resend the same edits with apply for one undo. Pass the preview's revision as if_revision to reject stale edits. ",
            "Neither action moves the playhead."
        ),
        json!({
            "action":{"type":"string","enum":["inspect","preview","apply"]},
            "layer":{"type":"string","format":"uuid","description":"Picture layer or folder ID from sue_layer or sue_cel."},
            "frame":frame,
            "edits":{"type":"array","minItems":1,"maxItems":EDITS,"items":edit},
            "size":{"type":"array","minItems":2,"maxItems":2,"items":{"type":"integer","minimum":1,"maximum":SIDE},
                    "description":"Preview only. Maximum [width,height] for an inline PNG of the proposed frame, with paper on white."},
            "offset":{"type":"integer","minimum":0,"description":"Inspect or preview only. Next key page from next_offset."}
        }),
        &["action", "layer", "frame"],
        |s, a| s.on_picture(a, run),
    )
}

struct Target<'a> {
    arena: &'a Arena,
    picture: EntityId,
    layer: EntityId,
    entity: &'a Entity,
    rate: Rate,
    length: u32,
    frame: u32,
    issue: Option<&'static str>,
}

impl<'a> Target<'a> {
    fn read(arena: &'a Arena, picture: EntityId, a: &Json) -> Result<Self, String> {
        let rate = anim::timeline(arena, picture)
            .ok_or("Create a timeline first.")?
            .rate;
        let length = anim::length(arena, picture);
        let frame = input::frame(&a["frame"], length)?;
        let layer = a["layer"]
            .as_str()
            .and_then(|s| s.parse::<EntityId>().ok())
            .filter(|&id| fx::target(arena, picture, id))
            .ok_or("Choose a supported 2D drawing, image, fill or folder in the active picture.")?;
        // An invalid second parent could hide a lock from the usual path.
        let mut id = layer;
        for depth in 0..=32 {
            if arena.relations().sources(id, CHILD) != [picture]
                || world::is_world(arena, id)
                || world::owner(arena, id).is_some()
            {
                return Err("Choose an ordinary 2D layer in the active picture.".into());
            }
            match arena.relations().sources(id, doc::MEMBER).as_slice() {
                [] => break,
                [parent] if depth < 32 && doc::is_folder(arena, *parent) => id = *parent,
                _ => return Err("Check the layer's parent folders.".into()),
            }
        }
        let entity = arena.get_by_id(layer).map_err(err)?;
        let issue = if !range::layer_editable(arena, layer) {
            Some("The picture, layer, enclosing folder or timeline row is locked.")
        } else if !motion::keyframes_on(entity)
            && entity
                .ext::<Animation>()
                .is_some_and(|anim| anim.channels().any(|(_, c)| !c.keys().is_empty()))
        {
            Some("Enable this layer's paused keyframes before editing effects.")
        } else {
            None
        };
        Ok(Self {
            arena,
            picture,
            layer,
            entity,
            rate,
            length,
            frame,
            issue,
        })
    }

    fn time(&self, frame: u32) -> Time {
        Time::from_frames(i64::from(frame), self.rate)
    }
}

fn run(cx: &mut AppletContext<'_>, picture: EntityId, args: &Json) -> Answer {
    let target = Target::read(cx.arena(), picture, args)?;
    let action = args["action"].as_str().ok_or("Choose an action.")?;
    let edits = input::edits(action, args)?;
    let mut draft = Draft::read(target.entity);
    let mut keyed = Vec::new();
    if !edits.is_empty() {
        if let Some(issue) = target.issue {
            return Err(issue.into());
        }
        for (i, edit) in edits.iter().enumerate() {
            input::change(&target, &mut draft, edit, &mut keyed)
                .map_err(|e| format!("edits[{i}]: {e}"))?;
        }
        if action == "preview" && draft == Draft::read(target.entity) {
            return Err("These edits cancel each other out.".into());
        }
    }
    let reply = report::describe(&target, &draft, &keyed, args)?;
    if action == "apply" {
        let label = sue_lang::tr!("paint", "timeline-fx-title");
        let edit = draft
            .edit(target.arena, picture, target.layer, label)
            .ok_or("No net effect change. Inspect the layer and check the edits.")?;
        cx.apply(ArenaEdit(edit)).map_err(err)?;
    }
    Ok(reply)
}
