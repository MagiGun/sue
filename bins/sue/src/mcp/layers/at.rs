//! A Select Layer probe in picture coordinates. The compositor tests paint
//! independently of layers covering it, so the answer can include the stack
//! under an opaque drawing without hiding or selecting anything.
use super::super::document::picture_frame;
use super::*;
use std::collections::HashMap;
use sue_paint::composite::{self, FrameView, RenderOptions};

#[cfg(test)]
mod tests;

const HITS: usize = 24;

fn point(value: &Json, size: [u32; 2]) -> Result<[u32; 2], String> {
    let values = value
        .as_array()
        .filter(|v| v.len() == 2)
        .ok_or("Supply point as [x,y] in whole canvas pixels.")?;
    let mut xy = [0; 2];
    for i in 0..2 {
        xy[i] = values[i]
            .as_u64()
            .and_then(|n| u32::try_from(n).ok())
            .filter(|&n| n < size[i])
            .ok_or_else(|| {
                format!(
                    "Choose whole pixels inside the {} by {} picture.",
                    size[0], size[1]
                )
            })?;
    }
    Ok(xy)
}

// Plain art only samples one pixel. Timeline effects and live 3D cameras
// can render full surfaces before sampling. Bound those separately.
fn budget(stack: &Stack<'_>, size: [u32; 2], view: Option<&FrameView>) -> Result<(), String> {
    super::super::document::surface_budget(stack.arena, stack.picture, size, view)
}

// Index the current assignment, not the first use of a repeated drawing.
// At a tie cel_at chooses the last key. When several linked rows expose
// the same cel, report their common hold. FrameView handles disagreement.
fn exposures(stack: &Stack<'_>, frame: u32) -> HashMap<EntityId, [u32; 2]> {
    let mut spans = HashMap::<EntityId, [u32; 2]>::new();
    let Some(seq) = anim::timeline(stack.arena, stack.picture) else {
        return spans;
    };
    let end = anim::length(stack.arena, stack.picture);
    for row in seq.tracks.iter().filter(|r| anim::setup::is_cel_track(r)) {
        let Some(cel) = anim::cel_at(row, seq.rate, frame) else {
            continue;
        };
        if let Some(folder) = anim::track_folder(row)
            && anim::cel_folder(stack.arena, cel) != Some(folder)
        {
            continue;
        }
        let mut keys = anim::visible_keys(row, seq.rate, frame..end);
        let Some((first, ..)) = keys.next() else {
            continue;
        };
        let last = keys.find(|&(at, ..)| at > frame).map_or(end, |key| key.0) - 1;
        let span = spans.entry(cel).or_insert([first, last]);
        span[0] = span[0].max(first);
        span[1] = span[1].min(last);
    }
    spans
}

fn name(text: &str) -> String {
    text.chars().take(128).collect()
}

impl Stack<'_> {
    fn hit(
        &self,
        index: usize,
        active: Option<EntityId>,
        frame: u32,
        view: Option<&FrameView>,
        spans: &HashMap<EntityId, [u32; 2]>,
    ) -> Answer {
        let row = &self.rows[index];
        let path = self.chain(row.id)?;
        let mut item = self.item(index, active, view)?;
        item["name"] = name(&row.name).into();
        item["track_locked"] = self.track_locks.contains(&row.id).into();
        if view.is_none() {
            item["timeline_hidden"] = false.into();
        }
        let mut ancestors = Vec::new();
        for &id in &path[1..] {
            let entry = self.arena.get_by_id(id).map_err(err)?;
            let mut ancestor = json!({
                "id":id.to_string(), "name":name(entry.name()),
                "kind":kind(self.arena,id,entry.class(),picture::LayerKind::of(entry)),
                "expanded":doc::is_open(self.arena,id), "locked":picture::is_locked(entry),
                "track_locked":self.track_locks.contains(&id)
            });
            if let Some(mask) = doc::mask_of(self.arena, id) {
                ancestor["mask"] = mask.to_string().into();
                ancestor["mask_enabled"] = doc::mask_on(self.arena, id).into();
            }
            ancestors.push(ancestor);
        }
        item["ancestors"] = Json::Array(ancestors);
        if let Some((cel, &[first, last])) = path
            .iter()
            .find_map(|&id| spans.get(&id).map(|span| (id, span)))
        {
            let entry = self.arena.get_by_id(cel).map_err(err)?;
            item["cel"] = cel.to_string().into();
            item["cel_name"] = name(entry.name()).into();
            item["cel_role"] =
                json!(anim::cels::drawing::Role::of(entry).map(anim::cels::drawing::Role::name));
            item["first_frame"] = first.into();
            item["last_frame"] = last.into();
            item["held"] = (first < frame).into();
            item["key"] = (first == frame).into();
        }
        Ok(item)
    }
}

impl Session {
    pub(super) fn layers_at(&self, stack: &Stack<'_>, args: &Json) -> Answer {
        let arena = stack.arena;
        let picture = stack.picture;
        let size =
            picture::size(arena.get_by_id(picture).map_err(err)?).ok_or("Missing picture size.")?;
        let [x, y] = point(&args["point"], size)?;
        let offset = usize::try_from(args["offset"].as_u64().unwrap_or(0)).map_err(err)?;
        let app = self.runtime.applets.get(&self.paint).ok_or("Open Paint.")?;
        let active = app
            .active_item()
            .filter(|&id| picture::picture_of(arena, id) == Some(picture));
        let frame = picture_frame(
            arena,
            picture,
            args,
            app.playhead(arena).map_or(0, |c| c.frame),
        )?;
        let camera = args["camera"].as_bool().unwrap_or(true);
        let options = RenderOptions {
            paper: args["paper"].as_bool().unwrap_or(true),
            drafts: args["drafts"].as_bool().unwrap_or(false),
        };
        // No onion skins, temporary tools or live preview overrides.
        let view = anim::frame_view(arena, picture, frame, None, Some(camera));
        budget(stack, size, view.as_ref())?;
        let shown =
            composite::painted_in(arena, picture, [x, y, x + 1, y + 1], options, view.as_ref());
        let spans = exposures(stack, frame);
        let mut layers = Vec::new();
        let mut count = 0;
        let mut top = None;
        for (i, row) in stack.rows.iter().enumerate().rev() {
            if !shown.contains(&row.id) {
                continue;
            }
            top.get_or_insert(row.id);
            if count >= offset && layers.len() < HITS {
                layers.push(stack.hit(i, active, frame, view.as_ref(), &spans)?);
            }
            count += 1;
        }
        let next = offset.saturating_add(HITS);
        Ok(json!({
            "picture":picture.to_string(), "active_layer":active.map(|id|id.to_string()),
            "size":size,"point":[x,y],"frame":frame,"camera":camera,"paper":options.paper,
            "drafts":options.drafts,"order":"top_first","layer_count":stack.rows.len(),
            "top_layer":top.map(|id|id.to_string()), "layers":layers, "count":count,
            "offset":offset, "next_offset":(next < count).then_some(next)
        }))
    }
}
