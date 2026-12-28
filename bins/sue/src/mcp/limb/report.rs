//! Measurements use the native draft, including clamped reach. A PNG is
//! optional and uses the same sampled frame as the numeric report.
use super::*;

const PAGE: usize = 64;

fn page(a: &Json, count: usize, reply: &mut Json) -> Result<std::ops::Range<usize>, String> {
    let offset = a["offset"].as_u64().unwrap_or(0);
    if offset > count as u64 {
        return Err("Offset exceeds this list. Use next_offset from inspect.".into());
    }
    let start = offset as usize;
    let end = (start + PAGE).min(count);
    reply["offset"] = start.into();
    reply["next_offset"] = json!((end < count).then_some(end));
    Ok(start..end)
}

pub(super) fn choices(arena: &Arena, rig: &Rig, a: &Json, reply: &mut Json) -> Result<(), String> {
    // The dialog suggests a nearby layer and placeholder points. They
    // are not a binding, so never return them as the artist's rig.
    let upper = rig.parts().upper;
    let count = rig.choices().iter().filter(|&&id| id != upper).count();
    let range = page(a, count, reply)?;
    let choices = rig
        .choices()
        .iter()
        .copied()
        .filter(|&id| id != upper)
        .skip(range.start)
        .take(range.len())
        .map(|id| {
            let name = arena
                .get_by_id(id)
                .ok()
                .map(|e| e.name().chars().take(128).collect::<String>());
            json!({"layer":id.to_string(),"name":name})
        })
        .collect();
    reply["choice_count"] = count.into();
    reply["choices"] = Json::Array(choices);
    Ok(())
}

pub(super) fn pose(
    arena: &Arena,
    rig: &Rig,
    starts: &[u32],
    (frame, time): (u32, Time),
    a: &Json,
    reply: &mut Json,
) -> Result<(), String> {
    let parts = rig.parts();
    // Keep explicit key addresses literal. Measurements and the image
    // both follow the upper part's movement at the requested playhead.
    let sampled_frame = rig.movement_frame(frame);
    let movement = anim::timeline(arena, rig.picture()).map_or(time, |seq| {
        Time::from_frames(i64::from(sampled_frame), seq.rate)
    });
    let target = rig.targets(movement);
    // Paint leaves unkeyed artwork at rest, even when a new bend limit
    // would clamp the neutral goal once animation starts.
    let solved = if rig.has_keys() {
        rig.solved(movement)
    } else {
        limb::solve(rig.rest(), target, 180., rig.follow())
    }
    .ok_or("Cannot solve the limb at this frame.")?;
    let range = page(a, starts.len(), reply)?;
    reply["key_frames"] = json!(&starts[range]);
    reply["at_key"] = starts.binary_search(&frame).is_ok().into();
    reply["ease"] = json!(rig.ease(time).map(Ease::name));
    reply["sampled_frame"] = sampled_frame.into();
    reply["sampled_at_key"] = starts.binary_search(&sampled_frame).is_ok().into();
    reply["sampled_ease"] = json!(rig.ease(movement).map(Ease::name));
    reply["lower"] = parts.lower.to_string().into();
    reply["end"] = json!(parts.end.map(|id| id.to_string()));
    reply["rest"] = json!(rig.rest());
    reply["max_bend"] = rig.max_bend().into();
    reply["follow"] = rig.follow().into();
    reply["root"] = json!(target.root);
    reply["goal"] = json!(target.goal);
    reply["flip"] = target.flip.into();
    reply["twist"] = target.twist.into();
    reply["joints"] = json!(solved.joints);
    reply["rotations"] = json!(solved.rotations);
    reply["bend"] = solved.bend.into();
    reply["reached"] = solved.reached.into();
    reply["coordinates"] = concat!(
        "Joints in root, middle, tip order. Parent pixels from top left, right and down. ",
        "Rotations from the original drawing and signed bend in clockwise degrees. ",
        "canvas_to_parent [a,b,c,d,x,y] maps a canvas point [u,v] to [a*u+b*v+x,c*u+d*v+y]."
    )
    .into();

    let mut view =
        anim::frame_view(arena, rig.picture(), frame, None, Some(true)).unwrap_or_default();
    rig.preview(arena, &mut view, time, false);
    let inverse = doc::folder_of(arena, parts.upper)
        .and_then(|id| view.warp(arena, id))
        .unwrap_or([1., 0., 0., 1., 0., 0.]);
    if !inverse.iter().all(|v| v.is_finite()) {
        return Err("Non-finite parent transform.".into());
    }
    reply["canvas_to_parent"] = json!(inverse);
    let mut hidden = Vec::new();
    let mut local = Vec::new();
    for id in [Some(parts.upper), Some(parts.lower), parts.end]
        .into_iter()
        .flatten()
    {
        if std::iter::once(id)
            .chain(doc::folders_around(arena, id))
            .any(|layer| {
                view.hidden.contains(&layer)
                    || arena.get_by_id(layer).is_ok_and(|entity| {
                        let style = picture::LayerStyle::of(entity);
                        !style.visible
                            || style.draft
                            || view.opacity_of(layer).unwrap_or(style.opacity) <= 0.
                    })
            })
        {
            hidden.push(id.to_string());
        }
        if motion::pose(arena, id, time, rig.size()).is_some_and(|p| !p.is_still()) {
            local.push(id.to_string());
        }
    }
    reply["hidden_parts"] = json!(hidden);
    reply["local_motion_parts"] = json!(local);
    if let Some(side) = a["side"].as_u64() {
        let (pixels, [w, h]) =
            composite::preview_frame(arena, rig.picture(), [side as u32; 2], &view, None)
                .ok_or("Unable to preview this frame.")?;
        let png = sue_io::encode_png_rgba(w, h, &pixels)?;
        reply["size"] = json!([w, h]);
        reply["image_block"] = json!({
            "type":"image","mimeType":"image/png","data":sue_io::publish::base64(&png)
        });
    }
    Ok(())
}
