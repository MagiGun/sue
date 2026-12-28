//! Author exact cel exposures in ordinary animation folders. Drawing ids
//! drive the timeline. Ink ids let callers paint inside a folder cel.
use super::{Answer, EntityId, Json, Tool, err, json, tool};
use std::collections::HashSet;
use sue_core::{Arena, CHILD, Time, txn::Rename};
use sue_model::{Sequence, picture};
use sue_paint::anim::{self, cels, color_pins, editing::range};
use sue_paint::{doc, three::world};
use sue_wm::{AppletContext, ArenaEdit};

mod edit;
mod report;
#[cfg(test)]
mod tests;

pub(super) fn cel_tool() -> Tool {
    tool(
        "sue_cel",
        concat!(
            "Author animation drawings by UUID on the active picture. Use sue_canvas timeline first for custom timing. ",
            "Folder adds an animation folder and returns layer. On a still it also creates a 24-frame timeline at 24 fps. ",
            "List folders or give layer to list its drawings, including unassigned ones. Inspect an exposure by layer and frame. ",
            "New creates a drawing using Sue's native cel template. Duplicate makes an independent copy. Assign links the same cel. ",
            "Blank inserts an empty exposure. Hold removes a key to continue the preceding exposure. Rename affects every use of a cel. ",
            "Frames are exact and zero-based. A new key splits a hold and runs to the next key or timeline end. ",
            "Replacing an existing key, including a blank or planned drawing, requires replace=true. Artwork is retained. ",
            "Use ink as layer for sue_path, sue_ink or sue_inspect when ink_editable. Use the animation folder layer for sue_color_pins. ",
            "The playhead stays put. Use sue_canvas seek to view a frame or move_exposure to retime a boundary. Use sue_world for World Space planes."
        ),
        json!({
            "action":{"enum":["folder","list","inspect","new","duplicate","assign","blank","hold","rename"]},
            "layer":{"type":"string","format":"uuid","description":"Animation folder UUID from folder or list. Omit for folder or to list folders."},
            "frame":{"type":"integer","minimum":0,"maximum":99999,"description":"Required for inspect, new, duplicate, assign, blank and hold."},
            "cel":{"type":"string","format":"uuid","description":"Drawing in this folder. Required for assign and rename. Duplicate defaults to the drawing exposed at frame."},
            "name":{"type":"string","minLength":1,"maxLength":128,"description":"Required for rename. Optional for folder, new and duplicate. Use unique names within a folder and unique folder names for sheet exchange."},
            "replace":{"type":"boolean","description":"Allow changing the single key at frame. Required for hold. Defaults to false."},
            "offset":{"type":"integer","minimum":0,"description":"Use next_offset for the next page of list."}
        }),
        &["action"],
        |s, a| s.on_picture(a, run),
    )
}

fn validate(a: &Json) -> Result<&str, String> {
    let action = a["action"].as_str().ok_or("Supply a cel action.")?;
    let fields: &[&str] = match action {
        "folder" => &["name"],
        "list" => &["layer", "offset"],
        "inspect" => &["layer", "frame"],
        "new" => &["layer", "frame", "name", "replace"],
        "duplicate" => &["layer", "frame", "cel", "name", "replace"],
        "assign" => &["layer", "frame", "cel", "replace"],
        "blank" | "hold" => &["layer", "frame", "replace"],
        "rename" => &["layer", "cel", "name"],
        _ => return Err("Unknown cel action.".into()),
    };
    for key in a.as_object().ok_or("Expected an object.")?.keys() {
        if key != "action" && !fields.contains(&key.as_str()) {
            return Err(format!("Unexpected {key} for {action}."));
        }
    }
    if let Some(name) = a["name"].as_str()
        && (name.trim().is_empty() || name.chars().count() > 128 || name.contains(char::is_control))
    {
        return Err("Choose a name with 1 to 128 printable characters.".into());
    }
    Ok(action)
}

fn uuid(a: &Json, key: &str) -> Result<EntityId, String> {
    a[key]
        .as_str()
        .and_then(|s| {
            let id = s.parse::<EntityId>().ok()?;
            (!id.is_nil() && id.to_string().eq_ignore_ascii_case(s)).then_some(id)
        })
        .ok_or_else(|| format!("Supply a {key} UUID from sue_cel list."))
}

struct Picture<'a> {
    arena: &'a Arena,
    page: EntityId,
    seq: &'a Sequence,
    frames: u32,
    protected: HashSet<EntityId>,
}

struct Exposure<'a> {
    at: Option<u32>,
    last: u32,
    cel: Option<EntityId>,
    wanted: Option<&'a str>,
}

struct Access {
    editable: bool,
    visible: bool,
    world: bool,
}

impl<'a> Picture<'a> {
    fn open(arena: &'a Arena, page: EntityId) -> Result<Self, String> {
        let seq = anim::timeline(arena, page)
            .ok_or("Create a timeline with sue_canvas timeline or sue_cel folder first.")?;
        // A cel can be used on more than one timeline. Renaming the
        // shared drawing must also honor a locked row on another take.
        let mut protected = HashSet::new();
        for entry in anim::setup::timelines(arena, page) {
            let take = anim::timeline(arena, entry.aside.unwrap_or(page))
                .ok_or("Invalid project timeline.")?;
            for row in take.tracks.iter().filter(|r| r.locked) {
                protected.extend(anim::setup::track_layer(row));
                protected.extend(anim::track_folder(row));
                if anim::setup::is_cel_track(row) {
                    protected.extend(
                        anim::visible_keys(row, take.rate, 0..u32::MAX)
                            .filter_map(|(_, cel, _)| cel),
                    );
                }
            }
        }
        Ok(Self {
            arena,
            page,
            seq,
            frames: anim::length(arena, page),
            protected,
        })
    }

    fn access(&self, mut id: EntityId) -> Option<Access> {
        let arena = self.arena;
        let mut access = Access {
            editable: range::layer_editable(arena, id),
            visible: true,
            world: false,
        };
        for _ in 0..=32 {
            if arena.relations().sources(id, CHILD) != [self.page] {
                return None;
            }
            let entity = arena.get_by_id(id).ok()?;
            let style = picture::LayerStyle::of(entity);
            access.visible &= style.visible && style.opacity > 0.;
            access.world |= world::is_world(arena, id) || world::owner(arena, id).is_some();
            access.editable &= !access.world && !self.protected.contains(&id);
            match arena.relations().sources(id, doc::MEMBER).as_slice() {
                [] => return Some(access),
                [parent] if doc::is_folder(arena, *parent) => id = *parent,
                _ => return None,
            }
        }
        None
    }

    fn row(&self, layer: EntityId) -> Result<usize, String> {
        let index = anim::track_of(self.seq, layer)
            .filter(|_| {
                anim::is_animation_folder(self.arena, layer) && self.access(layer).is_some()
            })
            .ok_or("Choose an animation folder on the current picture's active timeline.")?;
        if self.seq.tracks[index + 1..]
            .iter()
            .any(|t| anim::setup::is_cel_track(t) && anim::track_folder(t) == Some(layer))
        {
            return Err("This animation folder has multiple rows on the active timeline.".into());
        }
        Ok(index)
    }

    fn drawing(&self, layer: EntityId, id: EntityId) -> Result<Access, String> {
        self.access(id)
            .filter(|_| {
                anim::cel_folder(self.arena, id) == Some(layer)
                    && !anim::is_animation_folder(self.arena, id)
            })
            .ok_or_else(|| "Choose a top-level cel from this animation folder.".into())
    }

    fn exposure(&self, index: usize, frame: u32) -> Result<Exposure<'_>, String> {
        let row = &self.seq.tracks[index];
        let mut keys = anim::visible_keys(row, self.seq.rate, frame..self.frames);
        let first = keys.next();
        let Some((at, cel, wanted)) = first.filter(|&(at, _, _)| at <= frame) else {
            return Ok(Exposure {
                at: None,
                cel: None,
                wanted: None,
                last: first.map_or(self.frames, |v| v.0) - 1,
            });
        };
        let next = keys.next().map_or(self.frames, |v| v.0);
        if next <= frame {
            return Err("This frame has overlapping assignment keys.".into());
        }
        Ok(Exposure {
            at: Some(at),
            last: next - 1,
            cel,
            wanted,
        })
    }

    fn frame(&self, a: &Json) -> Result<u32, String> {
        a["frame"]
            .as_u64()
            .filter(|&n| n < u64::from(self.frames))
            .map(|n| n as u32)
            .ok_or_else(|| format!("Supply a zero-based frame below {}.", self.frames))
    }
}

fn run(cx: &mut AppletContext<'_>, page: EntityId, a: &Json) -> Answer {
    let action = validate(a)?;
    if action == "folder" {
        if picture::is_locked(cx.arena().get_by_id(page).map_err(err)?) {
            return Err("The picture is locked.".into());
        }
        edit::check_folder_name(cx.arena(), page, a)?;
        let (edit, layer, index) = anim::add_folder(cx.arena(), page, None);
        let edit = edit::named(edit, layer, a);
        cx.apply(ArenaEdit(edit)).map_err(err)?;
        let picture = Picture::open(cx.arena(), page)?;
        return Ok(report::folder(&picture, index));
    }
    let picture = Picture::open(cx.arena(), page)?;
    if action == "list" {
        let offset = a.get("offset").map_or(Ok(0), |v| {
            v.as_u64()
                .and_then(|n| usize::try_from(n).ok())
                .ok_or("Supply a nonnegative offset.")
        })?;
        return if a.get("layer").is_none() {
            Ok(report::folders(&picture, offset))
        } else {
            let layer = uuid(a, "layer")?;
            Ok(report::drawings(
                &picture,
                layer,
                picture.row(layer)?,
                offset,
            ))
        };
    }
    let layer = uuid(a, "layer")?;
    let index = picture.row(layer)?;
    if action == "inspect" {
        return report::exposure(&picture, layer, index, picture.frame(a)?);
    }
    let plan = edit::prepare(&picture, layer, index, action, a)?;
    cx.apply(ArenaEdit(plan.edit)).map_err(err)?;
    let picture = Picture::open(cx.arena(), page)?;
    let mut reply = match plan.target {
        edit::Target::Frame(frame) => report::exposure(&picture, layer, index, frame)?,
        edit::Target::Drawing(id) => report::drawing(&picture, layer, index, id)?,
    };
    reply["action"] = action.into();
    reply["previous"] = plan.previous;
    reply["source_cel"] = json!(plan.source.map(|id| id.to_string()));
    Ok(reply)
}
