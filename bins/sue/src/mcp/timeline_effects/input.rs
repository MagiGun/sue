//! Apply operations only to a private FX draft. Validate every field here,
//! including nested values not checked by the common MCP dispatcher.
use super::*;

pub(super) fn frame(value: &Json, length: u32) -> Result<u32, String> {
    value
        .as_u64()
        .filter(|&n| n < u64::from(length))
        .map(|n| n as u32)
        .ok_or_else(|| format!("Use a whole frame from 0 through {}.", length - 1))
}

pub(super) fn edits<'a>(action: &str, a: &'a Json) -> Result<&'a [Json], String> {
    if action != "preview" && a.get("size").is_some() {
        return Err("Only preview accepts size.".into());
    }
    if action == "apply" && a.get("offset").is_some() {
        return Err("Apply edits without a key page offset.".into());
    }
    match (action, a.get("edits")) {
        ("inspect" | "preview", None) => Ok(&[]),
        ("inspect", _) => Err("Use preview to review edits.".into()),
        ("apply" | "preview", Some(value)) => value
            .as_array()
            .filter(|ops| (1..=EDITS).contains(&ops.len()))
            .map(Vec::as_slice)
            .ok_or_else(|| format!("Supply 1 to {EDITS} ordered edits.")),
        _ => Err("Supply edits to apply.".into()),
    }
}

fn kind(value: &Json) -> Result<Kind, String> {
    Kind::ALL
        .into_iter()
        .find(|&k| value.as_str() == Some(name(k)))
        .ok_or_else(|| "Choose a stage from inspect.available.".into())
}

fn order(draft: &mut Draft, list: &Json) -> Result<(), String> {
    let list = list
        .as_array()
        .filter(|v| !v.is_empty() && v.len() == draft.stages().len())
        .ok_or("Supply every current stage in application order.")?;
    let mut changed = false;
    for (i, item) in list.iter().enumerate() {
        let kind = kind(item)?;
        let at = draft
            .stages()
            .iter()
            .position(|s| s.kind() == kind)
            .filter(|&index| index >= i)
            .ok_or("List each current stage exactly once.")?;
        changed |= i != at;
        draft.swap(i, at);
    }
    if !changed {
        return Err("These stages are already in that order.".into());
    }
    Ok(())
}

fn key(stage: &mut Stage, time: Time, a: &Json, existing: bool) -> Result<(), String> {
    let write_over = match a.get("replace") {
        None => false,
        Some(v) => v.as_bool().ok_or("Use true or false for replace.")?,
    };
    if existing && !write_over {
        return Err("A key exists here. Set replace to true to change it.".into());
    }
    if !existing && write_over {
        return Err("There is no key to replace at that frame.".into());
    }
    let ease = match a.get("ease") {
        None => stage.ease(time),
        Some(v) => v
            .as_str()
            .and_then(Ease::from_name)
            .ok_or("Choose a supported outgoing ease.")?,
    };
    let mut values = stage.values(time);
    if let Some(patch) = a.get("values") {
        let params = stage.kind().params();
        let patch = patch
            .as_object()
            .filter(|m| !m.is_empty() && m.len() <= params.len())
            .ok_or("Supply a nonempty object of parameters for this stage.")?;
        for (field, raw) in patch {
            let i = params
                .iter()
                .position(|p| parameter(p) == field.as_str())
                .ok_or_else(|| format!("Unknown parameter {field} on {}.", name(stage.kind())))?;
            let p = params[i];
            values[i] = raw
                .as_f64()
                .filter(|n| (p.low..=p.high).contains(n))
                .ok_or_else(|| {
                    format!(
                        "Use a number from {} through {} for {field}.",
                        p.low, p.high
                    )
                })?;
        }
    }
    if existing && values == stage.values(time) && ease == stage.ease(time) {
        return Err("This key already has these values and easing.".into());
    }
    stage.key(time, &values, ease);
    Ok(())
}

pub(super) fn change(
    target: &Target<'_>,
    draft: &mut Draft,
    a: &Json,
    keyed: &mut Vec<(Kind, Time)>,
) -> Result<(), String> {
    let op = a["op"]
        .as_str()
        .ok_or("Supply an operation object with op.")?;
    let allowed: &[&str] = match op {
        "key" => &["op", "stage", "frame", "values", "ease", "replace"],
        "delete_key" => &["op", "stage", "frame"],
        "enable" => &["op", "stage", "enabled"],
        "remove" => &["op", "stage"],
        "order" => &["op", "stages"],
        _ => return Err("Unknown timeline effect operation.".into()),
    };
    let object = a.as_object().ok_or("Supply an edit object.")?;
    if let Some(field) = object.keys().find(|k| !allowed.contains(&k.as_str())) {
        return Err(format!("Unexpected field {field} for {op}."));
    }
    if op == "order" {
        return order(draft, &a["stages"]);
    }
    let kind = kind(&a["stage"])?;
    let frame = match a.get("frame") {
        Some(v) => frame(v, target.length)?,
        None => target.frame,
    };
    let time = target.time(frame);
    let mut occupied = false;
    let index = if let Some(i) = draft.stages().iter().position(|s| s.kind() == kind) {
        if matches!(op, "key" | "delete_key") {
            let times = draft.stages()[i].times();
            // The first instant after this boundary is the only candidate
            // we need to check, even on a non-integral frame duration.
            let after = times.partition_point(|&t| t <= time);
            if times
                .get(after)
                .is_some_and(|&t| anim::frame_index(t, target.rate) == i64::from(frame))
            {
                return Err(
                    "This frame contains a subframe key. Edit it in the graph first.".into(),
                );
            }
            occupied = after > 0 && times[after - 1] == time;
        }
        i
    } else if op == "key" {
        draft.add(kind, time)
    } else {
        return Err("This stage is absent.".into());
    };
    let stage = draft.stage_mut(index).ok_or("Missing effect stage.")?;
    match op {
        "key" => {
            key(stage, time, a, occupied)?;
            keyed.push((kind, time));
        }
        "delete_key" if occupied => draft.delete_key(index, time),
        "delete_key" => return Err("There is no key at this exact frame.".into()),
        "enable" => {
            let enabled = a["enabled"]
                .as_bool()
                .ok_or("Supply enabled as true or false.")?;
            if stage.enabled == enabled {
                return Err("The stage already has this enabled state.".into());
            }
            stage.enabled = enabled;
        }
        "remove" => draft.remove(index),
        _ => unreachable!(),
    }
    Ok(())
}
