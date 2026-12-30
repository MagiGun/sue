//! Inspect and edit Paint's actual layer stack by UUID. Selection stays
//! in the applet. Changes to the document share its normal undo history.
use super::{Answer, EntityId, Json, Session, Tool, err, json, tool};
use std::collections::HashSet;
use sue_core::{Arena, CHILD, txn::Rename};
use sue_model::{BlendMode, class, picture};
use sue_paint::{anim, camera, doc, manga, three, vector};
use sue_wm::ArenaEdit;

mod at;
mod placement;
#[cfg(test)]
mod tests;

const PAGE: usize = 80;
const DEPTH: usize = 32;

pub(super) fn layer_tool() -> Tool {
    tool(
        "sue_layer",
        concat!(
            "List Paint layers bottom first, inspect or select by layer UUID, or update several properties in one undo step. ",
            "Use at with point [x,y] to find paint top first, including covered layers. Uses the Select Layer hit test with masks, clipping, frame visibility and no onion skins. ",
            "Defaults match sue_inspect canvas. A rendered world or filtered folder may be one hit. Ancestors are nearest first. Cel first_frame and last_frame are inclusive. ",
            "Select also works on hidden layers. Only select changes the active layer. ",
            "The folder action creates an empty folder, optionally inside another folder. ",
            "Move a layer or a whole folder to the top of a folder or root, or immediately above a sibling. ",
            "Move a complete unlocked animation folder into a 2D camera or an ordinary folder. Use timeline tools for individual cels. List and inspect return the available blend names. ",
            "Folders report expanded. For the unfiltered Layers panel, row_hidden means a parent folder is closed. collapsed_ancestor is the nearest such folder UUID or null. ",
            "effective_visible includes ancestor visibility and base opacity. timeline_hidden reports frame exclusions."
        ),
        json!({
            "action":{"enum":["list","inspect","at","select","update","folder","move"]},
            "offset":{"type":"integer","minimum":0,"description":"For list and at, use next_offset from the previous page."},
            "point":{"type":"array","minItems":2,"maxItems":2,"items":{"type":"integer","minimum":0},
                "description":"For at, whole picture pixels [x,y] from top left, right and down, before output cropping."},
            "frame":{"type":"integer","minimum":0,"maximum":99999,"description":"For at, zero-based frame. Defaults to the playhead, or zero on a still."},
            "camera":{"type":"boolean","description":"For at, render 2D cameras (default true). False uses editing coordinates."},
            "paper":{"type":"boolean","description":"For at, include paper (default true)."},
            "drafts":{"type":"boolean","description":"For at, include draft layers (default false)."},
            "layer":{"type":"string","format":"uuid","description":"Layer id from list. Required for inspect, select, update and move."},
            "name":{"type":"string","minLength":1,"maxLength":128,"description":"Name for update or folder."},
            "visible":{"type":"boolean"},
            "expanded":{"type":"boolean","description":"For update on a folder, show or hide its rows in the Layers panel. Does not change the drawing."},
            "opacity":{"type":"number","minimum":0,"maximum":1,"description":"Base layer opacity, before timeline overrides."},
            "blend":{"type":"string","enum":BlendMode::FOLDER.map(BlendMode::name),"description":"The through mode is for folders only."},
            "clip":{"type":"boolean","description":"Clip to the nearest unclipped layer below in this folder."},
            "alpha_locked":{"type":"boolean","description":"Preserve existing alpha when painting a raster layer."},
            "folder":{"type":"string","description":"Parent folder UUID or root. For move, omit only when above supplies the destination."},
            "above":{"type":"string","format":"uuid","description":"For move, place immediately over this layer in its folder."}
        }),
        &["action"],
        Session::layer,
    )
}

fn validate(a: &Json) -> Result<&str, String> {
    let action = a["action"].as_str().ok_or("Supply a layer action.")?;
    let fields: &[&str] = match action {
        "list" => &["offset"],
        "at" => &["point", "frame", "offset", "camera", "paper", "drafts"],
        "inspect" | "select" => &["layer"],
        "folder" => &["name", "folder"],
        "move" => &["layer", "folder", "above"],
        "update" => &[
            "layer",
            "name",
            "visible",
            "expanded",
            "opacity",
            "blend",
            "clip",
            "alpha_locked",
        ],
        _ => return Err("Unknown layer action.".into()),
    };
    for key in a.as_object().ok_or("Expected an object.")?.keys() {
        if key != "action" && !fields.contains(&key.as_str()) {
            return Err(format!("Unexpected {key} for {action}."));
        }
    }
    if action == "update" && !fields[1..].iter().any(|&field| a.get(field).is_some()) {
        return Err("Supply at least one layer property to update.".into());
    }
    if let Some(name) = a["name"].as_str()
        && (name.trim().is_empty() || name.chars().count() > 128 || name.contains(char::is_control))
    {
        return Err("Choose a layer name with 1 to 128 printable characters.".into());
    }
    Ok(action)
}

pub(super) fn uuid(a: &Json, key: &str) -> Result<EntityId, String> {
    a[key]
        .as_str()
        .and_then(|s| {
            let id = s.parse::<EntityId>().ok()?;
            (!id.is_nil() && id.to_string().eq_ignore_ascii_case(s)).then_some(id)
        })
        .ok_or_else(|| format!("Supply a {key} UUID from the current picture."))
}

/// Share the same membership and lock checks with native source editors.
pub(super) fn layer_locked(
    arena: &Arena,
    picture: EntityId,
    layer: EntityId,
) -> Result<bool, String> {
    let stack = Stack::read(arena, picture);
    stack.index(layer)?;
    stack.locked(&stack.chain(layer)?)
}

/// Look up native relations afresh for each request. A layer is a child
/// of the picture even when it also belongs to a nested folder.
struct Stack<'a> {
    arena: &'a Arena,
    picture: EntityId,
    rows: Vec<doc::LayerInfo>,
    track_locks: HashSet<EntityId>,
}

impl<'a> Stack<'a> {
    fn read(arena: &'a Arena, picture: EntityId) -> Self {
        let mut track_locks = HashSet::new();
        // A drawing is shared between takes. Honor a lock in any of
        // them, including when the artist is inspecting a different one.
        for entry in anim::setup::timelines(arena, picture) {
            let Some(sequence) = anim::timeline(arena, entry.aside.unwrap_or(picture)) else {
                continue;
            };
            for track in sequence.tracks.iter().filter(|t| t.locked) {
                track_locks.extend(anim::setup::track_layer(track));
                track_locks.extend(anim::track_folder(track));
                if anim::setup::is_cel_track(track) {
                    // The source of a blank key is a placeholder. Its
                    // picture UUID must never lock unrelated layers.
                    track_locks.extend(
                        anim::visible_keys(track, sequence.rate, 0..u32::MAX)
                            .filter_map(|(_, cel, _)| cel),
                    );
                }
            }
        }
        Self {
            arena,
            picture,
            rows: doc::layers(arena, picture),
            track_locks,
        }
    }

    fn index(&self, id: EntityId) -> Result<usize, String> {
        self.rows
            .iter()
            .position(|row| row.id == id)
            .ok_or_else(|| "Choose a layer in the current picture.".into())
    }

    /// The layer followed by its enclosing folders, innermost first.
    /// Reject ambiguous membership instead of following the first edge.
    fn chain(&self, mut id: EntityId) -> Result<Vec<EntityId>, String> {
        let mut path = Vec::new();
        for _ in 0..=DEPTH {
            if self.arena.relations().sources(id, CHILD) != [self.picture] {
                return Err("The layer or folder is outside the current picture.".into());
            }
            path.push(id);
            match self.arena.relations().sources(id, doc::MEMBER).as_slice() {
                [] => return Ok(path),
                [folder] if doc::is_folder(self.arena, *folder) => id = *folder,
                _ => return Err("Invalid layer folder membership.".into()),
            }
        }
        Err("Cyclic or excessively deep layer folders.".into())
    }

    fn locked(&self, path: &[EntityId]) -> Result<bool, String> {
        let locked = |id: EntityId| {
            self.track_locks.contains(&id)
                || self.arena.get_by_id(id).map_or(true, picture::is_locked)
        };
        if locked(self.picture) || path.iter().copied().any(locked) {
            return Ok(true);
        }
        for &layer in path {
            if three::is_3d(self.arena, layer)
                && three::model_of(self.arena, layer).is_some_and(locked)
            {
                return Ok(true);
            }
            if let Some(owner) = three::world::owner(self.arena, layer)
                && self.chain(owner)?.into_iter().any(locked)
            {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn editable(&self, id: EntityId) -> Result<Vec<EntityId>, String> {
        let path = self.chain(id)?;
        if self.locked(&path)? {
            return Err("The layer, its container or its timeline track is locked.".into());
        }
        Ok(path)
    }

    fn update(&self, id: EntityId, a: &Json) -> Result<doc::Edit, String> {
        self.editable(id)?;
        let row = &self.rows[self.index(id)?];
        let folder = doc::is_folder(self.arena, id);
        let mut edit = doc::Edit::new(sue_lang::tr!("paint", "layer-settings"));
        if let Some(value) = a.get("expanded") {
            if !folder {
                return Err("Only layer folders can be expanded or collapsed.".into());
            }
            let expanded = value.as_bool().ok_or("Use true or false for expanded.")?;
            if expanded != doc::is_open(self.arena, id) {
                edit = edit.then(doc::set(id, doc::OPEN, expanded));
            }
        }
        if let Some(name) = a["name"].as_str().map(str::trim)
            && name != row.name
        {
            edit = edit.then(Rename::new(id, name));
        }
        if let Some(blend) = a["blend"].as_str() {
            let modes = modes(folder);
            if !modes.contains(&blend) {
                return Err("Choose a blend mode from inspect for this layer.".into());
            }
            if blend != row.style.blend.name() {
                edit = edit.then(doc::set(id, picture::BLEND, blend));
            }
        }
        if let Some(opacity) = a["opacity"].as_f64()
            && opacity as f32 != row.style.opacity
        {
            edit = edit.then(doc::set(id, picture::OPACITY, opacity));
        }
        if a.get("alpha_locked").is_some() {
            let entity = self.arena.get_by_id(id).map_err(err)?;
            if row.kind != picture::LayerKind::Raster
                || !matches!(entity.class(), class::LAYER | class::IMAGE)
            {
                return Err("Alpha lock needs a raster drawing layer.".into());
            }
        }
        for (field, key, old) in [
            ("visible", picture::VISIBLE, row.style.visible),
            ("clip", picture::CLIP, row.style.clip),
            ("alpha_locked", picture::ALPHA_LOCKED, row.alpha_locked),
        ] {
            if let Some(value) = a[field].as_bool()
                && value != old
            {
                edit = edit.then(doc::set(id, key, value));
            }
        }
        Ok(edit)
    }
}

fn modes(folder: bool) -> Vec<&'static str> {
    if folder {
        BlendMode::FOLDER.map(BlendMode::name).to_vec()
    } else {
        BlendMode::ALL.map(BlendMode::name).to_vec()
    }
}

fn kind(arena: &Arena, id: EntityId, class: &str, base: picture::LayerKind) -> &'static str {
    match class {
        class::FOLDER if anim::is_animation_folder(arena, id) => "AnimationFolder",
        class::FOLDER if camera::is_camera(arena, id) => "CameraFolder",
        class::FOLDER => "Folder",
        class::PAPER => "Paper",
        vector::CLASS => "Vector",
        three::CLASS if three::world::is_world(arena, id) => "WorldCamera",
        three::CLASS => "3D",
        doc::TEXT => "Text",
        doc::CORRECTION => "Correction",
        doc::FILL_LAYER => "Fill",
        doc::GRADIENT_LAYER => "Gradient",
        doc::MATERIAL_LAYER if sue_paint::movie::of_layer(arena, id).is_some() => "Movie",
        doc::MATERIAL_LAYER => "Material",
        manga::FRAME => "Frame",
        manga::BALLOON => "Balloon",
        manga::EFFECT => "Effect",
        _ if base == picture::LayerKind::Raster => "Raster",
        _ => "Other",
    }
}

impl Stack<'_> {
    fn item(
        &self,
        index: usize,
        active: Option<EntityId>,
        view: Option<&sue_paint::composite::FrameView>,
    ) -> Answer {
        let row = &self.rows[index];
        let arena = self.arena;
        let id = row.id;
        let entity = arena.get_by_id(id).map_err(err)?;
        let path = self.chain(id)?;
        let parent = path.get(1).copied();
        // A closed folder hides its descendants, never its own row or ink.
        let collapsed = path.iter().skip(1).find(|&&p| !doc::is_open(arena, p));
        let visible = path.iter().all(|&layer| {
            arena.get_by_id(layer).is_ok_and(|e| {
                let style = picture::LayerStyle::of(e);
                style.visible && style.opacity > 0.
            })
        });
        let mut item = json!({
            "id":id.to_string(), "name":row.name, "index":index,
            "kind":kind(arena, id, entity.class(), row.kind), "class":entity.class(),
            "active":active == Some(id), "folder":parent.map(|p|p.to_string()),
            "row_hidden":collapsed.is_some(), "collapsed_ancestor":collapsed.map(ToString::to_string),
            "depth":path.len()-1, "visible":row.style.visible, "effective_visible":visible,
            "locked":row.locked, "effective_locked":self.locked(&path)?, "alpha_locked":row.alpha_locked,
            "opacity":row.style.opacity, "blend":row.style.blend.name(), "clip":row.style.clip,
            "offset":row.style.offset, "draft":row.style.draft, "reference":doc::is_reference(arena, id),
            "keyframes":anim::motion::keyframes_on(entity)
        });
        if entity.class() == class::FOLDER {
            item["expanded"] = doc::is_open(arena, id).into();
        }
        if let Some(view) = view {
            item["timeline_hidden"] = path.iter().any(|layer| view.hidden.contains(layer)).into();
            if let Some(value) = view.opacity_of(id) {
                item["frame_opacity"] = value.into();
            }
        }
        if let Some(folder) = path
            .iter()
            .skip(1)
            .find(|&&p| anim::is_animation_folder(arena, p))
        {
            item["animation_folder"] = folder.to_string().into();
        }
        if let Some(role) = anim::cels::drawing::Role::of(entity) {
            item["role"] = role.name().into();
        }
        if row.style.clip {
            item["clip_base"] = json!(
                self.rows[..index]
                    .iter()
                    .rev()
                    .find(|l| !l.style.clip && doc::folder_of(arena, l.id) == parent)
                    .map(|base| base.id.to_string())
            );
        }
        if let Some(mask) = doc::mask_of(arena, id) {
            item["mask"] = mask.to_string().into();
            item["mask_enabled"] = doc::mask_on(arena, id).into();
            item["mask_linked"] = doc::mask_linked(arena, id).into();
        }
        if let Some(owner) = three::world::owner(arena, id) {
            item["world"] = owner.to_string().into();
            item["world_member"] = three::world::member(arena, id).to_string().into();
        }
        if let Some(tile) = doc::raster(arena, id) {
            item["size"] = json!([tile.width(), tile.height()]);
        }
        Ok(item)
    }
}

impl Session {
    fn layer_report(&self, stack: &Stack<'_>, target: Option<EntityId>, offset: usize) -> Answer {
        let applet = self.runtime.applets.get(&self.paint).ok_or("Open Paint.")?;
        let active = applet
            .active_item()
            .filter(|&id| picture::picture_of(stack.arena, id) == Some(stack.picture));
        let frame = applet.playhead(stack.arena).map(|cursor| cursor.frame);
        let view =
            frame.and_then(|f| anim::frame_view(stack.arena, stack.picture, f, None, Some(false)));
        let mut report = json!({
            "picture":stack.picture.to_string(), "active_layer":active.map(|id|id.to_string()),
            "frame":frame, "order":"bottom_first", "layer_count":stack.rows.len()
        });
        if let Some(id) = target {
            report["layer"] = id.to_string().into();
            report["item"] = stack.item(stack.index(id)?, active, view.as_ref())?;
            report["blend_modes"] = json!(modes(doc::is_folder(stack.arena, id)));
        } else {
            let end = offset.saturating_add(PAGE).min(stack.rows.len());
            report["layers"] = Json::Array(
                (offset..end)
                    .map(|i| stack.item(i, active, view.as_ref()))
                    .collect::<Result<_, _>>()?,
            );
            report["blend_modes"] = json!(modes(false));
            report["folder_blend_modes"] = json!(modes(true));
            if end < stack.rows.len() {
                report["next_offset"] = end.into();
            }
        }
        Ok(report)
    }

    fn layer(&mut self, a: &Json) -> Answer {
        let action = validate(a)?;
        let picture = self.active_picture()?;
        let arena = &self.runtime.engine.world.arena;
        let stack = Stack::read(arena, picture);
        let (id, edit) = match action {
            "at" => return self.layers_at(&stack, a),
            "list" => {
                let offset = a["offset"].as_u64().unwrap_or(0);
                return self.layer_report(
                    &stack,
                    None,
                    usize::try_from(offset).unwrap_or(usize::MAX),
                );
            }
            "inspect" => return self.layer_report(&stack, Some(uuid(a, "layer")?), 0),
            "folder" => {
                let (edit, id) = stack.new_folder(a)?;
                (id, Some(edit))
            }
            "select" => {
                let id = uuid(a, "layer")?;
                stack.chain(id)?;
                let applet = self
                    .runtime
                    .applets
                    .get_mut(&self.paint)
                    .ok_or("Open Paint.")?;
                if !applet.set_active_item(arena, id) {
                    return Err("Finish the current edit before selecting this layer.".into());
                }
                (id, None)
            }
            "update" => {
                let id = uuid(a, "layer")?;
                (id, Some(stack.update(id, a)?))
            }
            "move" => {
                let id = uuid(a, "layer")?;
                (id, Some(stack.move_layer(id, a)?))
            }
            _ => return Err("Unknown layer action.".into()),
        };
        if let Some(edit) = edit {
            if edit.is_empty() {
                return self.layer_report(&stack, Some(id), 0);
            }
            self.context(|cx| cx.apply(ArenaEdit(edit))).map_err(err)?;
        }
        self.frames(3);
        let stack = Stack::read(&self.runtime.engine.world.arena, picture);
        self.layer_report(&stack, Some(id), 0)
    }
}
