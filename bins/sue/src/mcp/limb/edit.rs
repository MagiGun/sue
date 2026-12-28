//! Only the MCP contract and cross-timeline guards live here. The draft
//! owns part eligibility, solver limits, interpolation, and all key edits.
use super::*;
use std::collections::HashSet;

pub(super) fn fields(value: &Json, allowed: &[&str]) -> Result<(), String> {
    let object = value.as_object().ok_or("Expected an object.")?;
    if let Some(k) = object.keys().find(|k| !allowed.contains(&k.as_str())) {
        return Err(format!("Unexpected {k}. Use only {}.", allowed.join(", ")));
    }
    Ok(())
}

pub(super) fn uuid(a: &Json, name: &str) -> Result<EntityId, String> {
    a[name]
        .as_str()
        .and_then(|s| {
            let id = s.parse::<EntityId>().ok()?;
            (!id.is_nil() && id.to_string().eq_ignore_ascii_case(s)).then_some(id)
        })
        .ok_or_else(|| format!("Supply a {name} UUID from sue_layer on the current picture."))
}

fn point(v: &Json) -> Result<Point, String> {
    let bad = "Supply a pair of finite pixel coordinates [x,y].";
    let pair = v.as_array().filter(|p| p.len() == 2).ok_or(bad)?;
    let axis = |v: &Json| v.as_f64().filter(|n| n.is_finite()).ok_or(bad);
    Ok([axis(&pair[0])?, axis(&pair[1])?])
}

pub(super) fn parts(arena: &Arena, rig: &mut Rig, a: &Json) -> Result<(), String> {
    let previous = rig.parts();
    if rig.saved() {
        if (a.get("lower").is_some() && uuid(a, "lower")? != previous.lower)
            || (a.get("end").is_some() && Some(uuid(a, "end")?) != previous.end)
        {
            return Err(
                "This layer belongs to a different limb. Inspect its saved parts first.".into(),
            );
        }
        if a.get("rest").is_some() != (a["rebind"] == true) {
            return Err(
                "To change the rest pose of a saved rig, supply rest and rebind true together."
                    .into(),
            );
        }
    } else {
        if a["rebind"] == true || a.get("rest").is_none() {
            return Err("A new rig needs lower and three rest points. Omit rebind.".into());
        }
        let parts = Parts {
            upper: previous.upper,
            lower: uuid(a, "lower")?,
            end: a.get("end").map(|_| uuid(a, "end")).transpose()?,
        };
        rig.assign(arena, parts)?;
    }
    if let Some(v) = a.get("rest") {
        let points = v
            .as_array()
            .filter(|p| p.len() == 3)
            .ok_or("Use three rest points.")?;
        for (index, v) in points.iter().enumerate() {
            if !rig.bind(index, point(v)?) {
                return Err(format!(
                    "Rest point {index} is outside the allowed parent area."
                ));
            }
        }
    }
    if let Some(bend) = a.get("max_bend")
        && !rig.set_max_bend(bend.as_f64().ok_or("Use a numeric max_bend.")?)
    {
        return Err("Use a bend limit in degrees from 0 through 180.".into());
    }
    if let Some(follow) = a.get("follow") {
        if rig.parts().end.is_none() {
            return Err("Only a separate hand or foot can follow the lower rotation.".into());
        }
        rig.set_follow(follow.as_bool().ok_or("Use true or false for follow.")?);
    }
    if rig.solved(Time::ZERO).is_none() {
        return Err("Place consecutive rest joints at least half a pixel apart.".into());
    }
    Ok(())
}

// Layer IDs are shared across takes. A locked row on another timeline
// protects its original artwork too. Check the common parent chain once.
pub(super) fn check(
    arena: &Arena,
    rig: &Rig,
    layer: EntityId,
    discover: bool,
) -> Result<(), String> {
    let page = rig.picture();
    let parts = rig.parts();
    let mut members = vec![parts.upper];
    if !discover {
        if !rig.linked() {
            return Err("This chain is incomplete. Repair its parts in Paint first.".into());
        }
        members.push(parts.lower);
        members.extend(parts.end);
    }
    if !members.contains(&layer) {
        return Err("Select a direct limb member. For a bound folder, use the folder UUID.".into());
    }
    let mut path = HashSet::new();
    for &part in &members {
        if !range::layer_editable(arena, part) {
            return Err("A limb part, its parent, row or picture is locked.".into());
        }
        if rig.saved() && part != parts.upper && part != layer {
            let linked = Rig::open(arena, page, part)?;
            if !linked.saved() || linked.parts() != parts {
                return Err(
                    "The limb parts no longer link to each other. Repair them in Paint.".into(),
                );
            }
        }
        let mut id = part;
        for depth in 0..=32 {
            if arena.relations().sources(id, CHILD) != [page]
                || world::is_world(arena, id)
                || world::owner(arena, id).is_some()
            {
                return Err("Use ordinary 2D layers belonging to this picture.".into());
            }
            path.insert(id);
            match arena.relations().sources(id, doc::MEMBER).as_slice() {
                [] => break,
                [parent] if depth < 32 && doc::is_folder(arena, *parent) => {
                    if part != parts.upper {
                        // The draft already checked these are siblings.
                        break;
                    }
                    id = *parent;
                }
                _ => return Err("Invalid or ambiguous folder membership.".into()),
            }
        }
    }
    for entry in setup::timelines(arena, page) {
        let seq = anim::timeline(arena, entry.aside.unwrap_or(page)).ok_or("Missing timeline.")?;
        let mut rows = HashSet::new();
        for row in &seq.tracks {
            if setup::is_cel_track(row)
                && (anim::track_folder(row).is_some_and(|id| path.contains(&id))
                    || row.clips().iter().any(|clip| path.contains(&clip.source)))
            {
                return Err("Use standalone cutouts outside cel exposures.".into());
            }
            for id in [setup::track_layer(row), anim::track_folder(row)]
                .into_iter()
                .flatten()
                .filter(|id| path.contains(id))
            {
                if row.locked {
                    return Err("A locked timeline row uses this layer or its parent.".into());
                }
                if !rows.insert(id) {
                    return Err("Multiple timeline rows refer to the same part or parent.".into());
                }
            }
        }
    }
    Ok(())
}

fn key(rig: &mut Rig, time: Time, item: &Json, existing: bool) -> Result<(), String> {
    fields(
        item,
        &["frame", "root", "goal", "flip", "twist", "ease", "replace"],
    )?;
    let flag = |v: &Json| v.as_bool().ok_or("Use true or false for flip and replace.");
    let replace = item.get("replace").map_or(Ok(false), flag)?;
    if existing != replace {
        return Err(if existing {
            "This pose is already keyed. Inspect it and use replace true to overwrite it."
        } else {
            "There is no key to replace here."
        }
        .into());
    }
    let ease = match item.get("ease") {
        Some(v) => v
            .as_str()
            .and_then(Ease::from_name)
            .ok_or("Choose hold, linear or smooth easing.")?,
        None => rig.ease(time).unwrap_or(Ease::Smooth),
    };
    if existing
        && ["root", "goal", "flip", "twist"]
            .iter()
            .all(|&k| item.get(k).is_none())
    {
        if item.get("ease").is_none() {
            return Err("Supply a control or easing to update the key.".into());
        }
        rig.set_ease(time, ease);
        return Ok(());
    }
    let mut targets = rig.targets(time);
    if let Some(v) = item.get("root") {
        targets.root = point(v)?;
    }
    if let Some(v) = item.get("goal") {
        targets.goal = point(v)?;
    }
    if let Some(v) = item.get("flip") {
        targets.flip = flag(v)?;
    }
    if let Some(v) = item.get("twist") {
        if rig.parts().end.is_none() {
            return Err("Twist requires a separate hand or foot.".into());
        }
        targets.twist = v.as_f64().ok_or("Use a numeric twist in degrees.")?;
    }
    if !rig.key(time, targets, ease) {
        return Err("Keep offsets within eight canvas widths and heights of rest and twist within 3600 degrees.".into());
    }
    // Value changes preserve hand-edited tangents. Only override them
    // when the caller explicitly requested a new interpolation.
    if existing && item.get("ease").is_some() {
        rig.set_ease(time, ease);
    }
    Ok(())
}

pub(super) fn adjust(
    rig: &mut Rig,
    clock: &Clock,
    starts: &[u32],
    a: &Json,
) -> Result<bool, String> {
    if ["keys", "move_key", "delete_key"]
        .iter()
        .filter(|&&k| a.get(k).is_some())
        .count()
        > 1
    {
        return Err("Choose only one of keys, move_key or delete_key.".into());
    }
    if let Some(items) = a.get("keys") {
        let keys = items
            .as_array()
            .filter(|v| (1..=MAX_KEYS).contains(&v.len()))
            .ok_or_else(|| format!("Supply 1 to {MAX_KEYS} keys."))?;
        let mut previous = None;
        for item in keys {
            let frame = clock.frame(&item["frame"])?;
            if previous.is_some_and(|old| frame <= old) {
                return Err("Supply distinct key frames in increasing order.".into());
            }
            key(
                rig,
                clock.at(frame),
                item,
                starts.binary_search(&frame).is_ok(),
            )
            .map_err(|e| format!("Frame {frame}. {e}"))?;
            previous = Some(frame);
        }
    } else if let Some(v) = a.get("move_key") {
        fields(v, &["from", "to"])?;
        let from = clock.at(clock.frame(&v["from"])?);
        let to = clock.at(clock.frame(&v["to"])?);
        if !rig.move_key(from, to) {
            return Err("Move an existing pose to a different, unkeyed frame.".into());
        }
    } else if let Some(v) = a.get("delete_key") {
        if !rig.delete_key(clock.at(clock.frame(v)?)) {
            return Err("There is no limb key at this frame.".into());
        }
    } else {
        if rig.saved()
            && a["action"] == "apply"
            && ["rest", "max_bend", "follow"]
                .iter()
                .all(|&k| a.get(k).is_none())
        {
            return Err("Supply a change to the rig or its keys.".into());
        }
        return Ok(false);
    }
    Ok(true)
}
