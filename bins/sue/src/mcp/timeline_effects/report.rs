//! Bounded pages in render order. A key added in the graph can cover
//! only one parameter. A stage key from the dialog covers all of them.
use super::*;

const PAGE: usize = 48;

fn available(kind: Kind) -> Json {
    let params = kind
        .params()
        .iter()
        .map(|p| {
            json!({
                "name":parameter(p), "channel":p.name, "initial":p.initial,
                "min":p.low, "max":p.high
            })
        })
        .collect::<Vec<_>>();
    json!({"stage":name(kind), "params":params})
}

fn settings(
    target: &Target<'_>,
    stage: &Stage,
    time: Time,
    keyed: bool,
    writes: &[(Kind, Time)],
) -> Json {
    let kind = stage.kind();
    let all = writes.contains(&(kind, time));
    let mut values = json!({});
    let mut channels = Vec::new();
    for (p, v) in kind.params().iter().zip(stage.values(time)) {
        values[parameter(p)] = v.into();
        if keyed
            && (all
                || target
                    .entity
                    .ext::<Animation>()
                    .and_then(|anim| anim.channel(p.name))
                    .is_some_and(|curve| {
                        curve.keys().binary_search_by_key(&time, |k| k.time).is_ok()
                    }))
        {
            channels.push(parameter(p));
        }
    }
    json!({"stage":name(kind), "values":values, "keyed":keyed,
           "keyed_channels":channels, "ease":stage.ease(time).name()})
}

pub(super) fn describe(
    target: &Target<'_>,
    draft: &Draft,
    writes: &[(Kind, Time)],
    args: &Json,
) -> Answer {
    let offset = match args.get("offset") {
        None => 0,
        Some(n) => n
            .as_u64()
            .and_then(|v| usize::try_from(v).ok())
            .ok_or("Invalid key offset.")?,
    };
    let time = target.time(target.frame);
    let mut total = 0;
    let mut keys = Vec::new();
    let mut stages = Vec::new();
    for stage in draft.stages() {
        let times = stage.times();
        let mut current = settings(
            target,
            stage,
            time,
            times.binary_search(&time).is_ok(),
            writes,
        );
        current["enabled"] = stage.enabled.into();
        current["key_count"] = times.len().into();
        stages.push(current);
        let skip = offset.saturating_sub(total);
        for &at in times.iter().skip(skip).take(PAGE - keys.len()) {
            let mut row = settings(target, stage, at, true, writes);
            let frame = anim::frame_index(at, target.rate);
            row["frame"] = frame.into();
            row["flicks"] = at.flicks().into();
            row["on_frame"] = (Time::from_frames(frame, target.rate) == at).into();
            keys.push(row);
        }
        total += times.len();
    }
    if offset > 0 && offset >= total {
        return Err("Key offset is past the last key.".into());
    }
    let end = offset + keys.len();
    let changed = args.get("edits").is_some();
    let on = motion::keyframes_on(target.entity) || (changed && !stages.is_empty());
    let sample = if on { draft.sample(time) } else { None };
    let mut reply = json!({
        "action":args["action"], "picture":target.picture.to_string(), "layer":target.layer.to_string(),
        "frame":target.frame, "length":target.length, "fps":target.rate.as_f64(),
        "editable":target.issue.is_none(), "edit_issue":target.issue, "would_change":changed,
        "keyframes_on":on, "active":sample.is_some(), "available":Kind::ALL.map(available),
        "stages":stages, "keys":keys, "key_count":total, "offset":offset,
        "next_offset":(end<total).then_some(end)
    });
    if let Some(size) = args.get("size") {
        proof(target, changed, sample, size, &mut reply)?;
    }
    Ok(reply)
}

fn proof(
    target: &Target<'_>,
    changed: bool,
    sample: Option<fx::Sample>,
    size: &Json,
    reply: &mut Json,
) -> Result<(), String> {
    let size = size
        .as_array()
        .filter(|s| s.len() == 2)
        .ok_or("Use [width,height] for size.")?;
    let side = |i: usize| {
        size[i]
            .as_u64()
            .filter(|n| (1..=u64::from(SIDE)).contains(n))
            .map(|v| v as u32)
            .ok_or_else(|| format!("Choose a preview side from 1 through {SIDE}."))
    };
    let limit = [side(0)?, side(1)?];
    let arena = target.arena;
    let [w, h] = picture::size(arena.get_by_id(target.picture).map_err(err)?)
        .ok_or("Missing canvas dimensions.")?;
    let mut view = anim::frame_view(arena, target.picture, target.frame, None, None)
        .ok_or("No frame to preview.")?;
    // With no edits, show precisely what the export renderer sees. In
    // particular, an unchanged proof independently checks a committed edit.
    if changed {
        view.preview_fx(target.layer, sample);
    }
    // The native compositor filters the full layer before reducing a proof.
    // Bound its working set separately from the size of the returned PNG.
    let pixels = u64::from(w) * u64::from(h);
    if w.max(h) > doc::MAX_SIDE
        || pixels > 16_777_216
        || pixels.saturating_mul(view.fx.len() as u64) > 33_554_432
    {
        return Err(
            "This proof exceeds the native pixel budget. Omit size for a numeric preview.".into(),
        );
    }
    let hidden = std::iter::once(target.layer)
        .chain(doc::folders_around(arena, target.layer))
        .any(|id| {
            view.hidden.contains(&id)
                || !arena.get_by_id(id).is_ok_and(|entity| {
                    let style = picture::LayerStyle::of(entity);
                    style.visible && !style.draft
                })
        });
    let (rgba, [width, height]) =
        composite::preview_frame(arena, target.picture, limit, &view, None)
            .ok_or("Cannot render this frame.")?;
    let png = sue_io::encode_png_rgba(width, height, &rgba)?;
    reply["size"] = json!([width, height]);
    reply["hidden"] = hidden.into();
    reply["image_block"] =
        json!({"type":"image","mimeType":"image/png","data":sue_io::publish::base64(&png)});
    Ok(())
}
