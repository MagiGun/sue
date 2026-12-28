//! Decode a fresh set of corrections against the automatic matches.
//! Swapping a destination invalidates two old sets of guides, so finish
//! every swap before setting directions or installing new anchors.
use super::*;
use std::collections::HashSet;

fn fields(object: &Json, allowed: &[&str]) -> Result<(), String> {
    let obj = object.as_object().ok_or("Expected an object.")?;
    if let Some(field) = obj.keys().find(|k| !allowed.contains(&k.as_str())) {
        return Err(format!(
            "Unexpected {field}. Expected only {}.",
            allowed.join(", ")
        ));
    }
    Ok(())
}

pub(super) fn action(a: &Json) -> Result<&str, String> {
    let action = a["action"]
        .as_str()
        .ok_or("Supply a vector inbetween action.")?;
    let mut allowed = vec![
        "action",
        "layer",
        "frame",
        "frames",
        "pairs",
        "first_only",
        "last_only",
        "timing",
        "switch_at",
        "follow",
    ];
    match action {
        "plan" => allowed.push("offset"),
        "preview" => allowed.extend(["preview_frame", "size", "offset"]),
        "apply" if a.get("frames").is_none() => {
            return Err(
                "Apply requires explicit frames. Use the frames returned by plan or preview."
                    .into(),
            );
        }
        "apply" => {}
        _ => return Err("Choose plan, preview or apply.".into()),
    }
    fields(a, &allowed)?;
    Ok(action)
}

pub(super) fn layer(a: &Json) -> Result<EntityId, String> {
    a["layer"]
        .as_str()
        .and_then(|text| {
            let id = text.parse::<EntityId>().ok()?;
            (!id.is_nil() && id.to_string().eq_ignore_ascii_case(text)).then_some(id)
        })
        .ok_or_else(|| "Supply an animation folder UUID from sue_cel list.".into())
}

pub(super) fn frame(value: &Json) -> Result<u32, String> {
    value
        .as_u64()
        .filter(|&f| f < 100_000)
        .map(|f| f as u32)
        .ok_or_else(|| "Use integer frame numbers from zero to 99999.".into())
}

pub(super) fn schedule(plan: &Plan, a: &Json, limit: usize) -> Result<Vec<u32>, String> {
    if limit == 0 {
        return Err("No new drawing fits the inbetween memory budget.".into());
    }
    let Some(value) = a.get("frames") else {
        // Same initial stride as the interactive review. It is a suggestion
        // only. An apply request must give the exact assignment starts.
        let available = plan.end - plan.start - 1;
        let stride = available / (limit as u32 + 1) + 1;
        return Ok((1..=available / stride)
            .map(|i| plan.start + i * stride)
            .collect());
    };
    let requested = value
        .as_array()
        .filter(|items| (1..=limit).contains(&items.len()))
        .ok_or_else(|| {
            format!("Supply 1 to {limit} inbetween frames for this gap and drawing size.")
        })?;
    let mut frames = Vec::with_capacity(requested.len());
    let mut previous = plan.start;
    for value in requested {
        let f = frame(value)?;
        if f <= previous || f >= plan.end {
            return Err(format!(
                "Frame {f} must follow {previous} and precede {}. Existing assignments cannot be replaced.",
                plan.end
            ));
        }
        frames.push(f);
        previous = f;
    }
    Ok(frames)
}

pub(super) fn timing(a: &Json) -> Result<(&str, Timing), String> {
    let name = match a.get("timing") {
        Some(value) => value.as_str().ok_or("Supply a timing name.")?,
        None => "linear",
    };
    Ok((
        name,
        match name {
            "linear" => Timing::Linear,
            "ease_in" => Timing::EaseIn,
            "ease_out" => Timing::EaseOut,
            "smooth" => Timing::Smooth,
            _ => return Err("Choose linear, ease_in, ease_out or smooth.".into()),
        },
    ))
}

pub(super) fn size(a: &Json) -> Result<Option<[u32; 2]>, String> {
    let Some(value) = a.get("size") else {
        return Ok(None);
    };
    let error = "Use size [width,height] with integer sides from 1 to 2048.";
    let parts = value.as_array().filter(|v| v.len() == 2).ok_or(error)?;
    let side = |v: &Json| {
        v.as_u64()
            .filter(|n| (1..=2048).contains(n))
            .map(|n| n as u32)
            .ok_or(error)
    };
    Ok(Some([side(&parts[0])?, side(&parts[1])?]))
}

fn anchor(value: &Json) -> Result<Anchor, String> {
    fields(value, &["from", "to", "offset"])?;
    let fraction = |field: &str| {
        value[field]
            .as_f64()
            .filter(|n| (0.0..=1.).contains(n))
            .map(|n| n as f32)
            .ok_or_else(|| format!("Anchor {field} must be a fraction from 0 to 1."))
    };
    let offset = if let Some(raw) = value.get("offset") {
        let limit = f64::from(between::MAX_OFFSET);
        let values = raw
            .as_array()
            .filter(|v| v.len() == 2)
            .ok_or("Use offset [dx,dy].")?;
        let axis = |v: &Json| {
            v.as_f64()
                .filter(|n| n.abs() <= limit)
                .map(|n| n as f32)
                .ok_or_else(|| format!("Use a bend from -{limit} to {limit} pixels."))
        };
        [axis(&values[0])?, axis(&values[1])?]
    } else {
        [0.; 2]
    };
    Ok(Anchor {
        from: fraction("from")?,
        to: fraction("to")?,
        offset,
    })
}

fn anchors(value: &Json) -> Result<Vec<Anchor>, String> {
    let points = value
        .as_array()
        .filter(|points| points.len() <= between::MAX_ANCHORS)
        .ok_or("Supply an array of up to 16 feature anchors.")?;
    let parsed = points.iter().map(anchor).collect::<Result<Vec<_>, _>>()?;
    if parsed
        .windows(2)
        .any(|ab| ab[0].from >= ab[1].from || ab[0].to >= ab[1].to)
    {
        return Err("Use increasing, noncrossing anchor fractions on both strokes.".into());
    }
    Ok(parsed)
}

fn one_side(a: &Json, field: &str, count: usize) -> Result<Option<HashSet<usize>>, String> {
    let Some(raw) = a.get(field) else {
        return Ok(None);
    };
    let invalid = || sue_lang::tr!("paint", "between-mcp-invalid-list", field = field);
    let list = raw
        .as_array()
        .filter(|v| v.len() < count)
        .ok_or_else(invalid)?;
    let mut indices = HashSet::with_capacity(list.len());
    for value in list {
        let index = value
            .as_u64()
            .filter(|&n| n < count as u64)
            .ok_or_else(invalid)?;
        if !indices.insert(index as usize) {
            return Err(invalid());
        }
    }
    Ok(Some(indices))
}

/// Apply exclusions after swaps so an explicit new partner survives even
/// if it originally belonged to a stroke the caller wants to release.
/// A supplied side is the whole list. Two inconsistent lists must never
/// detach additional pairs behind the caller's back.
fn separate(
    plan: &mut Plan,
    a: &Json,
    sources: &HashSet<usize>,
    targets: &HashSet<usize>,
) -> Result<(), String> {
    let [first, last] = plan.stroke_counts();
    let from = one_side(a, "first_only", first)?;
    let to = one_side(a, "last_only", last)?;
    if from.is_none() && to.is_none() {
        return Ok(());
    }
    let conflict = || sue_lang::tr!("paint", "between-mcp-conflict");
    if from.as_ref().is_some_and(|set| !set.is_disjoint(sources))
        || to.as_ref().is_some_and(|set| !set.is_disjoint(targets))
    {
        return Err(conflict());
    }
    let mut kept = Vec::with_capacity(plan.pairs.len());
    for pair in &plan.pairs {
        if !from.as_ref().is_some_and(|set| set.contains(&pair.from))
            && !to.as_ref().is_some_and(|set| set.contains(&pair.to))
        {
            kept.push(pair.clone());
        }
    }
    if kept.is_empty() {
        return Err(sue_lang::tr!("paint", "between-keep-match"));
    }
    // All proposed free ends were removed above. Verify cardinalities
    // against the actual native counts, including automatic extras.
    if from.is_some_and(|set| set.len() != first - kept.len())
        || to.is_some_and(|set| set.len() != last - kept.len())
    {
        return Err(conflict());
    }
    plan.replace_pairs(kept)
}

pub(super) fn correct(plan: &mut Plan, a: &Json) -> Result<(), String> {
    if let Some(value) = a.get("switch_at") {
        plan.switch_at = value
            .as_f64()
            .filter(|n| (0.0..=1.).contains(n))
            .ok_or("Use switch_at from 0 to 1.")? as f32;
    }
    if let Some(value) = a.get("follow") {
        plan.follow = value.as_bool().ok_or("Use true or false for follow.")?;
    }
    // An automatic plan may leave two compatible but unlikely partners
    // free. Agents can restore them and replay every pair in one call.
    let [first, last] = plan.stroke_counts();
    let count = first.min(last);
    let changes = match a.get("pairs") {
        Some(value) => value
            .as_array()
            .filter(|v| (1..=count).contains(&v.len()))
            .ok_or_else(|| format!("Supply 1 to {count} pair adjustments."))?
            .as_slice(),
        None => &[],
    };
    let index = |v: &Json, count: usize| {
        v.as_u64()
            .filter(|&n| n < count as u64)
            .map(|n| n as usize)
            .ok_or_else(|| format!("Use stroke indices from 0 through {}.", count - 1))
    };
    let mut sources = HashSet::new();
    let mut targets = HashSet::new();
    let mut guides = Vec::with_capacity(changes.len());
    for item in changes {
        fields(item, &["from", "to", "reverse", "anchors"])?;
        let from = index(&item["from"], first)?;
        if !sources.insert(from) {
            return Err(format!("Repeated first stroke {from}."));
        }
        if let Some(value) = item.get("to") {
            let to = index(value, last)?;
            if !targets.insert(to) {
                return Err(format!("Repeated last stroke {to}."));
            }
            let unchanged = plan
                .pair_index(from)
                .is_some_and(|i| plan.pairs[i].to == to);
            if !unchanged && !plan.rematch(from, to) {
                return Err(format!(
                    "Stroke {from} cannot match {to}. Check dot, contour and recorded brush types."
                ));
            }
        } else if item.get("reverse").is_none() && item.get("anchors").is_none() {
            return Err(
                "Supply a destination (to), reverse or anchors for each source stroke.".into(),
            );
        }
        guides.push((from, item));
    }
    separate(plan, a, &sources, &targets)?;
    for (from, item) in guides {
        let index = plan.pair_index(from).ok_or_else(|| {
            format!("First stroke {from} has no partner. Choose a compatible last stroke with to.")
        })?;
        let pair = &mut plan.pairs[index];
        if let Some(value) = item.get("reverse") {
            let reverse = value.as_bool().ok_or("Use true or false for reverse.")?;
            if pair.reverse != reverse {
                pair.reverse = reverse;
                pair.anchors.clear();
            }
        }
        if let Some(value) = item.get("anchors") {
            pair.anchors = anchors(value)?;
        }
    }
    // Plan::preview and Plan::generate validate the native endpoint, seam,
    // dot and minimum separation invariants before anything is published.
    Ok(())
}
