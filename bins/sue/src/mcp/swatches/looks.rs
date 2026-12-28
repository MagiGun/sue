//! Named variants share Paint's saved looks and palette undo tree.
use super::*;
use std::collections::{HashMap, HashSet};

pub(super) const MAX_SELECTION: usize = 256;

fn selection(args: &Json, mut ids: Vec<EntityId>) -> Result<Vec<EntityId>, String> {
    if let Some(input) = args.get("swatches") {
        let values = input
            .as_array()
            .filter(|values| (1..=MAX_SELECTION).contains(&values.len()))
            .ok_or_else(|| {
                format!("Choose 1 to {MAX_SELECTION} swatches or omit swatches for all.")
            })?;
        let mut selected = HashSet::new();
        for value in values {
            if !selected.insert(uuid(value)?) {
                return Err("Choose each swatch once.".into());
            }
        }
        ids.retain(|id| selected.remove(id));
        if !selected.is_empty() {
            return Err("Choose project swatches from list.".into());
        }
    }
    if ids.is_empty() {
        return Err("Add project colors before saving a look.".into());
    }
    Ok(ids)
}

#[derive(Default)]
struct Users {
    fills: usize,
    locked: usize,
    pins: usize,
}

// Totals cover all members and all pictures, even when the requested page is empty.
fn preflight(arena: &Arena, members: &[(EntityId, Color)], clock: Clock, start: usize) -> Answer {
    let mut users: HashMap<_, _> = members
        .iter()
        .map(|&(id, _)| (id, Users::default()))
        .collect();
    let mut pictures = HashSet::new();
    let mut locks = palette::FillLocks::new(arena);
    report::links(arena, |id, link| {
        let Some(usage) = users.get_mut(&id) else {
            return;
        };
        match link {
            report::Link::Fill(layer) => {
                usage.fills += 1;
                usage.locked += usize::from(locks.locked(layer));
                pictures.extend(picture::picture_of(arena, layer));
            }
            report::Link::Pin(..) => usage.pins += 1,
        }
    });
    let mut swatches = Vec::new();
    let (mut keys, mut unsupported, mut locked) = (0usize, 0usize, 0usize);
    for (i, &(id, saved)) in members.iter().enumerate() {
        locked += usize::from(palette::writable(arena, id).is_err());
        if let Some(time) = clock.time()
            && animation::occupied(arena, id, time)
        {
            if animation::exact(arena, id, time).is_some() {
                keys += 1;
            } else {
                unsupported += 1;
            }
        }
        if (start..start.saturating_add(PAGE)).contains(&i) {
            let usage = &users[&id];
            let mut entry = report::summary(arena, clock, id, usage.fills)?;
            let saved = report::color_value(saved);
            entry["saved_color"] = saved["color"].clone();
            entry["saved_rgba"] = saved["rgba"].clone();
            entry["locked_uses"] = usage.locked.into();
            entry["pin_count"] = usage.pins.into();
            swatches.push(entry);
        }
    }
    Ok(json!({
        "count":members.len(), "offset":start, "next_offset":report::next(start, members.len()),
        "swatches":swatches, "existing_keys":keys, "requires_replace":keys > 0,
        "unsupported_keys":unsupported, "locked_swatches":locked, "picture_count":pictures.len(),
        "uses":users.values().map(|u| u.fills).sum::<usize>(),
        "locked_uses":users.values().map(|u| u.locked).sum::<usize>(),
        "pin_count":users.values().map(|u| u.pins).sum::<usize>()
    }))
}

pub(super) fn run(s: &mut Session, action: &str, clock: Clock, args: &Json) -> Answer {
    let arena = &s.runtime.engine.world.arena;
    let ids = palette::list(arena);
    let looks = animation::looks(arena, &ids);
    let start = report::offset(args, "offset")?;
    if action == "looks" && args.get("name").is_none() {
        let page = looks
            .iter()
            .skip(start)
            .take(PAGE)
            .map(|(name, members)| json!({"name":name,"count":members.len()}))
            .collect::<Vec<_>>();
        let mut result = json!({"looks":page,"count":looks.len(),"offset":start,"next_offset":report::next(start,looks.len())});
        report::context(&mut result, clock, action);
        return Ok(result);
    }
    let name = args["name"]
        .as_str()
        .filter(|name| !name.contains(char::is_control))
        .map(str::trim)
        .filter(|name| (1..=80).contains(&name.chars().count()))
        .ok_or("Supply a printable look name with 1 to 80 characters.")?;
    let saved = looks.get(name);
    let replace = args["replace"] == true;
    let timeline = || {
        clock
            .time()
            .ok_or("Open a picture with a timeline to save or apply a look.")
    };
    let mut result = json!({"name":name});
    report::context(&mut result, clock, action);
    let change = if action == "save_look" {
        let time = timeline()?;
        if saved.is_some() != replace {
            return Err(if replace {
                "No saved look by that name to replace."
            } else {
                "This look exists. Inspect it with looks and confirm replacement with replace=true."
            }
            .into());
        }
        let selected = selection(args, ids)?;
        if let Some(previous) = saved
            && previous.len() == selected.len()
            && previous.iter().zip(&selected).all(|(&(id, value), &next)| {
                id == next && animation::sample(arena, id, time) == Some(value)
            })
        {
            return Err("This look already contains those colors.".into());
        }
        result["count"] = selected.len().into();
        result["previous_count"] = saved.map_or(0, Vec::len).into();
        if replace {
            animation::replace_look(arena, &selected, name, time)
        } else {
            animation::save_look(arena, &selected, name, time)
        }
    } else {
        let members = saved.ok_or("No saved look by that name. List variants with looks.")?;
        result["count"] = members.len().into();
        match action {
            "looks" => {
                let mut detail = preflight(arena, members, clock, start)?;
                report::context(&mut detail, clock, action);
                detail["name"] = name.into();
                return Ok(detail);
            }
            "forget_look" => animation::forget_look(arena, name),
            "apply_look" => {
                let time = timeline()?;
                if args.get("frame").is_none() {
                    return Err("Supply an exact zero-based frame to key a look.".into());
                }
                let mut existing = 0;
                for &(id, _) in members {
                    if animation::unsupported(arena, id, time) {
                        return Err(format!(
                            "Swatch {id} has a partial or unsupported color key. Choose another frame."
                        ));
                    }
                    existing += usize::from(animation::occupied(arena, id, time));
                }
                if (existing > 0) != replace {
                    return Err(if replace {
                        "No existing keys at this frame to replace.".into()
                    } else {
                        format!(
                            "This frame has {existing} existing keys. Inspect with looks and confirm with replace=true."
                        )
                    });
                }
                let base = args["base"] == true;
                let transition = edit::transition(args, Transition::Hold)?;
                result["base"] = base.into();
                result["transition"] = report::transition(transition).into();
                result["existing_keys"] = existing.into();
                animation::apply_look(arena, name, time, transition, base)
            }
            _ => return Err("Unknown look action.".into()),
        }
    };
    apply(
        s,
        change.ok_or("This look operation is invalid or would make no change.")?,
    )?;
    Ok(result)
}
