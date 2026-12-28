//! Separate exposure timing from the drawing's own identity. An unassigned
//! drawing remains available, and a folder cel's ink can be a different UUID.
use super::*;
use std::collections::HashMap;
use sue_model::class;

const PAGE: usize = 48;

fn next(offset: usize, total: usize) -> Option<usize> {
    let end = offset.saturating_add(PAGE);
    (end < total).then_some(end)
}

fn name(s: &str) -> String {
    s.chars().take(128).collect()
}

pub(super) fn folder(p: &Picture<'_>, index: usize) -> Json {
    let track = &p.seq.tracks[index];
    let layer = anim::track_folder(track).filter(|&id| {
        anim::is_animation_folder(p.arena, id) && picture::picture_of(p.arena, id) == Some(p.page)
    });
    let access = layer.and_then(|id| p.access(id));
    json!({
        "picture":p.page.to_string(),"frames":p.frames,"fps":anim::fps(p.seq),
        "layer":layer.map(|id|id.to_string()),"name":name(&anim::track_name(p.arena,track)),
        "editable":!track.locked && access.as_ref().is_some_and(|a|a.editable),
        "world":access.as_ref().is_some_and(|a|a.world),
        "visible":access.is_some_and(|a|a.visible),"key_count":track.clips().len()
    })
}

pub(super) fn folders(p: &Picture<'_>, offset: usize) -> Json {
    let indices = anim::folders(p.seq);
    let rows = indices
        .iter()
        .skip(offset)
        .take(PAGE)
        .map(|&i| folder(p, i))
        .collect::<Vec<_>>();
    json!({
        "picture":p.page.to_string(),"frames":p.frames,"fps":anim::fps(p.seq),
        "folders":rows,"count":indices.len(),"next_offset":next(offset,indices.len())
    })
}

#[derive(Default)]
struct Usage {
    first: Option<u32>,
    count: usize,
    frames: u32,
}

fn usage(p: &Picture<'_>, index: usize, only: Option<EntityId>) -> HashMap<EntityId, Usage> {
    let mut all = HashMap::<EntityId, Usage>::new();
    let mut keys = anim::visible_keys(&p.seq.tracks[index], p.seq.rate, 0..p.frames).peekable();
    while let Some((at, cel, _)) = keys.next() {
        if let Some(id) = cel
            && only.is_none_or(|wanted| wanted == id)
        {
            let entry = all.entry(id).or_default();
            entry.first.get_or_insert(at);
            entry.count += 1;
            entry.frames += keys.peek().map_or(p.frames, |v| v.0).saturating_sub(at);
        }
    }
    all
}

pub(super) fn drawings(p: &Picture<'_>, layer: EntityId, index: usize, offset: usize) -> Json {
    let cels = anim::cels(p.arena, p.page, layer);
    let mut used = usage(p, index, None);
    let items = cels
        .iter()
        .skip(offset)
        .take(PAGE)
        .map(|&id| {
            describe(p, layer, id, used.remove(&id).unwrap_or_default())
                .unwrap_or_else(|e| json!({"cel":id.to_string(),"editable":false,"error":e}))
        })
        .collect::<Vec<_>>();
    let mut result = folder(p, index);
    result["cels"] = Json::Array(items);
    result["count"] = cels.len().into();
    result["next_offset"] = json!(next(offset, cels.len()));
    result
}

pub(super) fn drawing(p: &Picture<'_>, layer: EntityId, index: usize, id: EntityId) -> Answer {
    describe(
        p,
        layer,
        id,
        usage(p, index, Some(id)).remove(&id).unwrap_or_default(),
    )
}

fn describe(p: &Picture<'_>, layer: EntityId, id: EntityId, usage: Usage) -> Answer {
    let access = p.drawing(layer, id)?;
    let e = p.arena.get_by_id(id).map_err(err)?;
    let ink = color_pins::ink_for_cel(p.arena, id)
        .filter(|&ink| ink == id || doc::folders_around(p.arena, ink).contains(&id))
        .filter(|&ink| p.access(ink).is_some());
    let source = ink.and_then(|id| doc::raster(p.arena, id));
    let entity = ink.and_then(|id| p.arena.get_by_id(id).ok());
    let issue = match (ink, source, entity) {
        (Some(ink), Some(raster), Some(layer)) => {
            if !p.access(ink).is_some_and(|a| a.editable && a.visible) {
                Some("The ink or its parent is hidden, locked or in World Space.")
            } else if !matches!(layer.class(), class::LAYER | class::IMAGE)
                || layer.property("sue_paint.file_object").is_some()
                || layer.property(doc::linked::SOURCE).is_some()
                || sue_paint::vector::is_vector(p.arena, ink)
            {
                Some("Choose an editable raster to use sue_path or sue_ink.")
            } else if raster.width().max(raster.height()) > doc::MAX_SIDE
                || u64::from(raster.width()) * u64::from(raster.height()) > 67_108_864
            {
                Some("This raster exceeds the local drawing tool limits.")
            } else {
                None
            }
        }
        _ => Some("No unique visible RGBA8 ink. Inspect the cel with sue_layer."),
    };
    Ok(json!({
        "picture":p.page.to_string(),"layer":layer.to_string(),
        "cel":id.to_string(),"name":name(e.name()),"class":e.class(),
        "folder_cel":doc::is_folder(p.arena,id),"role":cels::drawing::Role::of(e).map(cels::drawing::Role::name),
        "editable":access.editable,"visible":access.visible,
        "first_exposure":usage.first,"exposure_count":usage.count,"exposed_frames":usage.frames,
        "ink":ink.map(|id|id.to_string()),"ink_editable":issue.is_none(),"ink_issue":issue,
        "ink_size":source.map(|r|[r.width(),r.height()]),
        "ink_offset":entity.map(|e|picture::LayerStyle::of(e).offset),
        "alpha_locked":entity.map(picture::is_alpha_locked)
    }))
}

pub(super) fn exposure(p: &Picture<'_>, layer: EntityId, index: usize, frame: u32) -> Answer {
    let shown = p.exposure(index, frame)?;
    let mut result = if let Some(id) = shown.cel {
        drawing(p, layer, index, id)?
    } else {
        json!({
            "picture":p.page.to_string(),"layer":layer.to_string(),"cel":null,"name":null,
            "ink":null,"ink_editable":false,"editable":p.access(layer).is_some_and(|a|a.editable)
        })
    };
    let status = if shown.at.is_none() {
        "empty"
    } else if shown.cel.is_some() {
        "drawing"
    } else if shown.wanted.is_some() {
        "planned"
    } else {
        "blank"
    };
    result["status"] = status.into();
    result["wanted"] = json!(shown.wanted.map(name));
    result["frame"] = frame.into();
    result["frames"] = p.frames.into();
    result["first_frame"] = shown.at.unwrap_or(0).into();
    result["last_frame"] = shown.last.into();
    result["key"] = (shown.at == Some(frame)).into();
    result["held"] = shown.at.is_some_and(|at| at < frame).into();
    Ok(result)
}
