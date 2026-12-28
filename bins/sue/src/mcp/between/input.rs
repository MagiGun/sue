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
    let mut allowed = vec!["action", "layer", "frame", "frames", "pairs", "timing"];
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

pub(super) fn correct(plan: &mut Plan, a: &Json) -> Result<(), String> {
    let Some(value) = a.get("pairs") else {
        return Ok(());
    };
    let count = plan.pairs.len();
    let changes = value
        .as_array()
        .filter(|v| (1..=count).contains(&v.len()))
        .ok_or_else(|| format!("Supply 1 to {count} pair adjustments."))?;
    let index = |v: &Json| {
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
        let from = index(&item["from"])?;
        if !sources.insert(from) {
            return Err(format!("Repeated first stroke {from}."));
        }
        if let Some(value) = item.get("to") {
            let to = index(value)?;
            if !targets.insert(to) {
                return Err(format!("Repeated last stroke {to}."));
            }
            if plan.pairs[from].to != to && !plan.rematch(from, to) {
                return Err(format!(
                    "Stroke {from} cannot swap to {to}. Match dots with dots and recorded strokes with recorded strokes."
                ));
            }
        } else if item.get("reverse").is_none() && item.get("anchors").is_none() {
            return Err(
                "Supply a destination (to), reverse or anchors for each source stroke.".into(),
            );
        }
        guides.push((from, item));
    }
    for (from, item) in guides {
        let pair = &mut plan.pairs[from];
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
