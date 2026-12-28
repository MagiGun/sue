//! Native avatar drafts for vision and text-only clients. Template creates a
//! new picture. Apply edits the rig. Publication uses the session workspace.
use super::{Answer, EntityId, Json, Session, Tool, err, files, json, tool};
use sue_core::{Arena, CHILD};
use sue_model::picture;
use sue_paint::{
    anim::motion::Ease,
    avatar::{
        self, Channel, Expression, Format, Keyform, Pin, Pose, Rig, Role, Setup, Studio, Take,
    },
    doc,
};
use sue_wm::{AppletContext, ArenaEdit};

mod draft;
mod output;
mod report;
mod schema;
mod take;
#[cfg(test)]
mod tests;

const MAX_SAMPLES: usize = 64;

pub(super) fn tool_spec() -> Tool {
    schema::spec()
}

fn dispatch(session: &mut Session, a: &Json) -> Answer {
    let mut cache = session.avatar_cache.take();
    let result = match a["action"].as_str() {
        Some("list") => {
            fields(a, &["action"])?;
            Ok(report::catalog())
        }
        Some("template") => template(session, a),
        Some("export") => output::publish(session, a, &mut cache),
        _ => {
            let id = session.active_picture()?;
            session.context(|cx| run(cx, id, a, &mut cache))
        }
    };
    // Keep just one modest capture across adjacent queries. An edit,
    // a new source or a different tool releases it.
    session.avatar_cache = cache.filter(|studio| studio.buffer_bytes() <= 40 * 1024 * 1024);
    result
}

fn template(session: &mut Session, a: &Json) -> Answer {
    fields(a, &["action", "name", "width", "height"])?;
    let dim = |key: &str, default: u32| -> Result<u32, String> {
        if let Some(n) = a.get(key) {
            n.as_u64()
                .and_then(|v| u32::try_from(v).ok())
                .filter(|v| (128..=4096).contains(v))
                .ok_or_else(|| format!("Use a {key} from 128 to 4096 pixels."))
        } else {
            Ok(default)
        }
    };
    let size = [dim("width", 1200)?, dim("height", 1350)?];
    let name = if let Some(value) = a.get("name") {
        value.as_str().ok_or("Use a name for the drawing.")?
    } else {
        "Avatar"
    };
    files::filename(name)?;
    let (edit, page, face) = avatar::template(name, size)?;
    session
        .context(|cx| cx.apply(ArenaEdit(edit)))
        .map_err(err)?;
    session.request(sue_wm::ShellRequest::OpenIn {
        applet: session.paint.clone(),
        entity: page,
    });
    if session.picture() != Ok(page) {
        return Err("The new avatar drawing could not take focus.".into());
    }
    let arena = &session.runtime.engine.world.arena;
    let rig = Rig::load(arena, page)?;
    let parts: Vec<_> = rig
        .parts
        .iter()
        .map(|p| json!({"id":p.layer.to_string(),"role":p.role.id()}))
        .collect();
    Ok(
        json!({"action":"template","picture":page.to_string(),"layer":face.to_string(),"name":name,"size":size,
        "layers":parts,"changed":true,"saved":true,"hint":"Paint on the listed layer IDs. The guide is a draft. Hidden blink and mouth alternatives are included by the rig."}),
    )
}

fn fields(value: &Json, allowed: &[&str]) -> Result<(), String> {
    let object = value.as_object().ok_or("Expected an object.")?;
    if let Some(field) = object.keys().find(|k| !allowed.contains(&k.as_str())) {
        return Err(format!(
            "Unexpected {field}. Choose from {}.",
            allowed.join(", ")
        ));
    }
    Ok(())
}

fn uuid(a: &Json, field: &str) -> Result<EntityId, String> {
    a[field]
        .as_str()
        .and_then(|s| {
            let id = s.parse::<EntityId>().ok()?;
            (!id.is_nil() && id.to_string().eq_ignore_ascii_case(s)).then_some(id)
        })
        .ok_or_else(|| format!("Use a {field} UUID from the current picture."))
}

struct Draft {
    page: EntityId,
    size: [u32; 2],
    saved: bool,
    fresh: bool,
    rig: Rig,
}

impl Draft {
    fn open(arena: &Arena, page: EntityId, a: &Json) -> Result<Self, String> {
        if a.get("picture").is_some() && uuid(a, "picture")? != page {
            return Err("That picture is no longer active. Check sue_state before editing.".into());
        }
        let size = picture::size(arena.get_by_id(page).map_err(err)?)
            .filter(|s| s.iter().all(|n| (1..=doc::MAX_SIDE).contains(n)))
            .ok_or("Choose a picture with valid canvas dimensions.")?;
        let saved = Rig::saved(arena, page);
        let fresh = !saved || a["action"] == "suggest" || a["reset"] == true;
        let mut rig = Rig::load(arena, page)?;
        if saved && fresh {
            let mut suggestion = Rig::suggest(arena, page);
            suggestion.expressions = rig.expressions;
            suggestion.pose = rig.pose;
            suggestion.take = rig.take;
            rig = suggestion;
        }
        Ok(Self {
            page,
            size,
            saved,
            fresh,
            rig,
        })
    }

    // Rasters may be hidden alternates and their pixels may be locked.
    // Only the owning picture's rig changes. Reject ambiguous ownership.
    fn path(&self, arena: &Arena, mut layer: EntityId) -> Result<(), String> {
        for depth in 0..=32 {
            if arena.relations().sources(layer, CHILD) != [self.page] {
                return Err("Use a raster layer belonging only to this picture.".into());
            }
            match arena.relations().sources(layer, doc::MEMBER).as_slice() {
                [] => return Ok(()),
                [folder] if depth < 32 && doc::is_folder(arena, *folder) => layer = *folder,
                _ => break,
            }
        }
        Err("Resolve invalid or ambiguous avatar layer folders first.".into())
    }

    fn member(&self, arena: &Arena, value: &Json, field: &str) -> Result<EntityId, String> {
        let id = uuid(value, field)?;
        if self.rig.part(id).is_none() {
            return Err(format!(
                "Choose a {field} from sue_avatar inspect. Use raster layers outside World Space."
            ));
        }
        self.path(arena, id)?;
        Ok(id)
    }

    fn capture(&self, arena: &Arena, previous: Option<Studio>) -> Result<Studio, String> {
        for (i, part) in self
            .rig
            .parts
            .iter()
            .filter(|p| p.role != Role::Ignore)
            .enumerate()
        {
            if i >= avatar::MAX_PARTS {
                return Err(format!(
                    "Use at most {} parts. Assign role ignore to unused layers.",
                    avatar::MAX_PARTS
                ));
            }
            self.path(arena, part.layer)?;
        }
        if let Some(mut cached) = previous
            && cached.rebind(arena, self.page, &self.rig)
        {
            return Ok(cached);
        }
        Studio::capture(arena, self.page, &self.rig)
    }
}

fn run(cx: &mut AppletContext<'_>, page: EntityId, a: &Json, cache: &mut Option<Studio>) -> Answer {
    let read = match a["action"].as_str() {
        Some("inspect" | "suggest") => {
            fields(a, &["action", "picture", "layer", "offset", "key_offset"])?;
            true
        }
        Some("preview") => false,
        Some("apply") => {
            if ["image", "edge", "samples", "frame"]
                .iter()
                .any(|key| a.get(*key).is_some())
            {
                return Err("Omit image, edge, samples and frame to apply the draft.".into());
            }
            false
        }
        _ => return Err("Choose a sue_avatar action such as inspect or preview.".into()),
    };
    if !read
        && [
            "name",
            "include_expressions",
            "inochi_live",
            "inochi_texture",
            "vrm_author",
            "vrm_commercial",
            "vrm_springs",
            "vrm_user",
        ]
        .into_iter()
        .any(|k| a.get(k).is_some())
    {
        return Err("Use filename and player options only on export.".into());
    }
    let arena = cx.arena();
    let mut model = Draft::open(arena, page, a)?;
    let focus = a
        .get("layer")
        .map(|_| model.member(arena, a, "layer"))
        .transpose()?;
    if !read {
        model.adjust(arena, a)?;
        if let Some(proposal) = a.get("take") {
            model.edit_take(proposal)?;
        }
        model.sample_frame(a)?;
    }
    // Missing artwork must not hide the list required to repair a rig.
    let capture = model.capture(arena, cache.take());
    if !read && let Err(issue) = &capture {
        return Err(issue.clone());
    }
    let mut reply = report::describe(arena, &model, capture.as_ref().ok(), focus, a)?;
    match capture {
        Err(issue) => reply["capture_issue"] = issue.into(),
        Ok(studio) => {
            if a["action"] == "preview" {
                output::preview(&studio, model.rig.pose, a, &mut reply)?;
            }
            *cache = Some(studio);
        }
    }
    if a["action"] == "apply" {
        let edit = model
            .rig
            .edit(arena, page)?
            .ok_or("The saved avatar already matches this draft.")?;
        cx.apply(ArenaEdit(edit)).map_err(err)?;
        reply["saved"] = true.into();
    }
    Ok(reply)
}
