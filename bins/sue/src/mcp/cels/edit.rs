//! Plan every operation from the current timeline before applying one
//! transaction. A duplicate copies the original drawing independently of
//! the exposure currently shown at the destination.
use super::*;

pub(super) enum Target {
    Frame(u32),
    Drawing(EntityId),
}

pub(super) struct Plan {
    pub edit: doc::Edit,
    pub target: Target,
    pub previous: Json,
    pub source: Option<EntityId>,
}

pub(super) fn named(edit: doc::Edit, id: EntityId, a: &Json) -> doc::Edit {
    match a["name"].as_str() {
        Some(name) => edit.then(Rename::new(id, name)),
        None => edit,
    }
}

// Exposure sheets identify both folders and drawings by name. A duplicate
// would prevent even an otherwise valid timeline from being exported.
pub(super) fn check_folder_name(arena: &Arena, page: EntityId, a: &Json) -> Result<(), String> {
    if anim::timeline(arena, page).is_none() {
        return Ok(());
    }
    let picture = Picture::open(arena, page)?;
    let name = a["name"]
        .as_str()
        .map_or_else(|| anim::folder_name(arena, page), str::to_owned);
    if anim::folders(picture.seq)
        .into_iter()
        .any(|i| anim::track_name(arena, &picture.seq.tracks[i]) == name)
    {
        return Err("Choose a unique animation folder name for exposure sheets.".into());
    }
    Ok(())
}

fn writable(access: Access) -> Result<(), String> {
    if access.world {
        return Err("Use sue_world for World Space animation planes.".into());
    }
    if !access.editable {
        return Err("The picture, drawing, folder or a related timeline track is locked.".into());
    }
    Ok(())
}

fn check_source(p: &Picture<'_>, layer: EntityId, id: EntityId) -> Result<(), String> {
    writable(p.drawing(layer, id)?)?;
    if !doc::is_folder(p.arena, id) {
        return Ok(());
    }
    // Duplicating a folder must preserve the entire drawing. Reject a
    // malformed hierarchy before native duplication could omit a member.
    let mut pending = vec![id];
    let mut seen = HashSet::new();
    while let Some(folder) = pending.pop() {
        if !seen.insert(folder)
            || anim::is_animation_folder(p.arena, folder)
            || sue_paint::camera::is_camera(p.arena, folder)
        {
            return Err("Choose a drawing without nested animation or camera tracks.".into());
        }
        for child in p.arena.relations().targets(folder, doc::MEMBER) {
            if p.access(child).is_none_or(|a| a.world) {
                return Err("A member of this cel has invalid or World Space ownership.".into());
            }
            if doc::is_folder(p.arena, child) {
                pending.push(child);
            }
        }
    }
    Ok(())
}

fn timing(p: &Picture<'_>, index: usize, frame: u32, cel: Option<EntityId>) -> doc::Edit {
    let updated = anim::assign(p.seq, index, frame, cel, p.page, p.frames);
    let label = if cel.is_some() {
        sue_lang::tr!("paint", "assign-animation-cel")
    } else {
        sue_lang::tr!("paint", "blank-from-here")
    };
    anim::set(p.page, updated, &label)
}

pub(super) fn prepare(
    p: &Picture<'_>,
    layer: EntityId,
    index: usize,
    action: &str,
    a: &Json,
) -> Result<Plan, String> {
    writable(p.access(layer).ok_or("Invalid animation folder.")?)?;
    if let Some(name) = a["name"].as_str()
        && p.arena
            .relations()
            .targets(layer, doc::MEMBER)
            .iter()
            .any(|&id| p.arena.get_by_id(id).is_ok_and(|e| e.name() == name))
    {
        return Err("This folder already has a cel with that name. Choose a unique name.".into());
    }
    if action == "rename" {
        let id = uuid(a, "cel")?;
        writable(p.drawing(layer, id)?)?;
        let name = a["name"].as_str().ok_or("Supply the new cel name.")?;
        let edit =
            doc::Edit::new(sue_lang::tr!("paint", "rename-layer")).then(Rename::new(id, name));
        return Ok(Plan {
            edit,
            target: Target::Drawing(id),
            source: None,
            previous: report::drawing(p, layer, index, id)?,
        });
    }
    let frame = p.frame(a)?;
    let shown = p.exposure(index, frame)?;
    let key = shown.at == Some(frame);
    if key {
        if a["replace"] != true {
            return Err(format!(
                "Frame {frame} already has a key. Inspect it first, then set replace=true to change it."
            ));
        }
        // Imported sub-frame timing can round to this frame. Assignment
        // replaces an exact start only, so never create an overlapping key.
        let at = Time::from_frames(i64::from(frame), p.seq.rate);
        if !p.seq.tracks[index]
            .clips()
            .iter()
            .any(|clip| clip.start == at)
        {
            return Err("This key does not start on an exact frame boundary.".into());
        }
    }
    if let Some(id) = shown.cel {
        writable(p.drawing(layer, id)?)?;
    }
    let mut source = None;
    let edit = match action {
        "new" | "duplicate" => {
            if doc::folders_around(p.arena, layer).len() >= 32 {
                return Err("The folder is too deep to add another drawing.".into());
            }
            let (edit, id) = if action == "duplicate" {
                let original = match a.get("cel") {
                    Some(_) => uuid(a, "cel")?,
                    None => shown
                        .cel
                        .ok_or("The frame is empty. Supply a source cel UUID.")?,
                };
                check_source(p, layer, original)?;
                source = Some(original);
                cels::duplicate_cel_at(p.arena, p.page, layer, frame, original)?
            } else {
                cels::new_cel_at(p.arena, p.page, layer, frame)?
            };
            named(edit, id, a)
        }
        "assign" => {
            let id = uuid(a, "cel")?;
            writable(p.drawing(layer, id)?)?;
            if key && shown.cel == Some(id) {
                return Err("This key already shows that drawing.".into());
            }
            timing(p, index, frame, Some(id))
        }
        "blank" => {
            if key && shown.cel.is_none() && shown.wanted.is_none() {
                return Err("This key already specifies a blank.".into());
            }
            timing(p, index, frame, None)
        }
        "hold" => {
            if !key || frame == 0 {
                return Err("Hold needs an existing key after a preceding exposure.".into());
            }
            let prior = p.exposure(index, frame - 1)?;
            if prior.at.is_none() {
                return Err("There is no earlier exposure to hold.".into());
            }
            if let Some(id) = prior.cel {
                writable(p.drawing(layer, id)?)?;
            }
            let updated = anim::unassign(p.seq, index, frame, p.frames);
            anim::set(p.page, updated, &sue_lang::tr!("paint", "hold-previous"))
        }
        _ => return Err("Unknown cel edit.".into()),
    };
    Ok(Plan {
        edit,
        source,
        target: Target::Frame(frame),
        previous: report::exposure(p, layer, index, frame)?,
    })
}
