//! Review a held exposure using Paint's vector or raster planner.
//! Every request resolves the source cels afresh. No preview or partial
//! edit survives an unsuccessful call.
use super::{Answer, EntityId, Json, Tool, err, json, tool};
use sue_core::{Arena, CHILD};
use sue_model::picture;
use sue_paint::{
    anim::{
        self,
        between::{self, Anchor, Plan, Timing},
        editing::range,
    },
    doc,
    three::world,
    vector,
};
use sue_wm::{AppletContext, ArenaEdit};

mod input;
mod raster;
mod report;
pub(super) use raster::tool_spec as raster_tool_spec;
#[cfg(test)]
mod tests;

pub(super) fn tool_spec() -> Tool {
    // Tool contracts stay in English regardless of the first caller's UI.
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let one_side = |description: String| {
        json!({
            "type":"array","maxItems":255,"uniqueItems":true,
            "items":{"type":"integer","minimum":0,"maximum":255},
            "description":description
        })
    };
    let fraction = json!({"type":"number","minimum":0,"maximum":1});
    let anchor = json!({
        "type":"object","additionalProperties":false,"required":["from","to"],
        "properties":{
            "from":fraction,"to":fraction,
            "offset":{"type":"array","minItems":2,"maxItems":2,
                "items":{"type":"number","minimum":-between::MAX_OFFSET,"maximum":between::MAX_OFFSET},
                "description":"Optional [dx,dy] in picture pixels at half motion, positive right and down. Zero at either key."}
        }
    });
    let pair = json!({
        "type":"object","additionalProperties":false,"required":["from"],
        "properties":{
            "from":{"type":"integer","minimum":0,"description":"Stroke index in the first cel."},
            "to":{"type":"integer","minimum":0,"description":"Pair with this last stroke. Trade partners or replace an unpaired stroke. Recomputes direction and clears anchors on changed pairs."},
            "reverse":{"type":"boolean","description":"Set the last stroke direction after swaps. A direction change clears old anchors."},
            "anchors":{"type":"array","maxItems":between::MAX_ANCHORS,"items":anchor,
                "description":"Replace feature matches. Use increasing arc fractions on both paths after orientation and seam alignment. Match ends to ends. Keep equal seam offsets on closed paths. One anchor per dot. [] clears."}
        }
    });
    tool(
        "sue_between",
        &sue_lang::tr!("paint", "between-mcp-tool"),
        json!({
            "action":{"enum":["plan","preview","apply"]},
            "layer":{"type":"string","format":"uuid","description":"UUID of the animation folder containing both vector cels."},
            "frame":{"type":"integer","minimum":0,"maximum":99999,"description":"First key or any frame it holds before the next key."},
            "frames":{"type":"array","minItems":1,"maxItems":between::MAX_FRAMES,
                "items":{"type":"integer","minimum":0,"maximum":99999},
                "description":"Absolute inbetween starts, strictly increasing inside the gap. Required on apply. Omit on plan or preview for Paint's suggested schedule."},
            "timing":{"enum":["linear","ease_in","ease_out","smooth"],"description":"Motion spacing by elapsed frames between the keys. Defaults to linear."},
            "switch_at":{"type":"number","minimum":0,"maximum":1,"description":"Change one-sided ink and stacking order at this eased motion fraction. Defaults to 0.5. At 0 change on the first generated drawing, at 1 wait for the last key."},
            "follow":{"type":"boolean","description":"Translate unpaired strokes with nearby paired ink. Set false to hold them in place."},
            "first_only":one_side(sue_lang::tr!("paint", "between-mcp-first-only")),
            "last_only":one_side(sue_lang::tr!("paint", "between-mcp-last-only")),
            "pairs":{"type":"array","minItems":1,"maxItems":256,"items":pair,
                "description":"Optional corrections to automatic matches. Supply unique from and to indices. Swaps happen first, then directions, then anchors. Resend corrections on every call."},
            "preview_frame":{"type":"integer","minimum":0,"maximum":99999,"description":"Preview only. Absolute frame including either key. Defaults near the middle. held_frame identifies the displayed drawing."},
            "size":{"type":"array","minItems":2,"maxItems":2,
                "items":{"type":"integer","minimum":1,"maximum":2048},
                "description":"Preview only. Optional [width,height] for an inline PNG of the strokes within proof_bounds."},
            "offset":{"type":"integer","minimum":0,"description":"Plan or preview only. Use next_offset for more strokes, 16 per page. Paired strokes come first, followed by first-only and last-only ink."}
        }),
        &["action", "layer", "frame"],
        |s, a| s.on_picture(a, run),
    )
}

fn check_target(arena: &Arena, page: EntityId, layer: EntityId, frame: u32) -> Result<(), String> {
    let seq = anim::timeline(arena, page).ok_or("Create an animation timeline first.")?;
    let row = anim::track_of(seq, layer)
        .filter(|_| anim::is_animation_folder(arena, layer))
        .ok_or("Choose an animation folder on the active picture.")?;
    if frame >= anim::length(arena, page) {
        return Err("Choose a frame on this timeline.".into());
    }
    let size = picture::size(arena.get_by_id(page).map_err(err)?).ok_or("Missing picture size.")?;
    if size.iter().any(|&n| !(1..=doc::MAX_SIDE).contains(&n)) {
        return Err("Invalid picture size for inbetweens.".into());
    }
    // The native planner checks both direct cel memberships, unique row,
    // exact key times and locks. Also reject ambiguous folder ancestry
    // and unsorted imported rows before a binary search can skip a key.
    let mut id = layer;
    for depth in 0..=32 {
        if arena.relations().sources(id, CHILD) != [page]
            || world::is_world(arena, id)
            || world::owner(arena, id).is_some()
        {
            return Err("Use an ordinary animation folder on the active picture.".into());
        }
        match arena.relations().sources(id, doc::MEMBER).as_slice() {
            [] => break,
            [outer] if depth < 32 && doc::is_folder(arena, *outer) => id = *outer,
            _ => return Err("The animation folder has an invalid parent chain.".into()),
        }
    }
    if !range::layer_editable(arena, layer) || seq.tracks[row].locked {
        return Err("The picture, animation folder, parent or timeline row is locked.".into());
    }
    if !seq.tracks[row].clips().is_sorted_by_key(|clip| clip.start) {
        return Err("Repair the out-of-order assignments on this timeline row.".into());
    }
    Ok(())
}

fn run(cx: &mut AppletContext<'_>, page: EntityId, a: &Json) -> Answer {
    let action = input::action(a)?;
    let layer = input::layer(a)?;
    let frame = input::frame(&a["frame"])?;
    let arena = cx.arena();
    check_target(arena, page, layer, frame)?;
    let mut plan = between::plan(arena, page, layer, frame)?;
    input::correct(&mut plan, a)?;
    let limit = plan.frame_limit(arena);
    let frames = input::schedule(plan.start, plan.end, a, limit)?;
    let (name, timing) = input::timing(a)?;
    let mut reply = json!({
        "action":action,"picture":page.to_string(),"layer":layer.to_string(),"frame":frame,
        "first":plan.first.to_string(),"last":plan.last.to_string(),
        "ink_layers":plan.ink_layers().map(|ink|ink.to_string()),
        "ink_only":plan.ink_layers()!=[plan.first,plan.last],
        "start_frame":plan.start,"end_frame":plan.end,
        "pair_count":plan.pairs.len(),"frame_limit":limit,"frames":frames,"timing":name,
        "stroke_counts":plan.stroke_counts(),"first_only":plan.unpaired(false),"last_only":plan.unpaired(true),
        "switch_at":plan.switch_at,"follow":plan.follow,
        "bounds":plan.bounds(arena).ok_or("Invalid vector guide bounds.")?
    });
    if action == "apply" {
        let (edit, inserted) = plan.generate(arena, &frames, timing)?;
        reply["inserted"] = Json::Array(
            inserted
                .iter()
                .map(|(frame, id)| json!({"frame":frame,"cel":id.to_string()}))
                .collect(),
        );
        cx.apply(ArenaEdit(edit)).map_err(err)?;
    } else {
        report::review(arena, &plan, &frames, timing, a, &mut reply)?;
    }
    Ok(reply)
}
