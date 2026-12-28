//! Color pins use Paint's own review, stable ink references and reversible
//! edit. Frame numbers are resolved against the active picture on each call.
use super::{Answer, EntityId, Json, Tool, err, json, tool};
use std::ops::RangeInclusive;
use sue_core::{Arena, CHILD, Rate};
use sue_model::{Track, picture};
use sue_paint::anim::{self, color_pins as pins, editing::range};
use sue_paint::doc::{self, swatches};
use sue_wm::{AppletContext, ArenaEdit};

mod input;
mod proof;
mod report;
pub(super) use report::Pages;
#[cfg(test)]
mod tests;

pub(super) fn pins_tool() -> Tool {
    let mark = json!({
        "type":"object","additionalProperties":false,"required":["frame","x","y"],
        "properties":{
            "frame":{"type":"integer","minimum":0},
            "x":{"type":"number","minimum":0},"y":{"type":"number","minimum":0}
        }
    });
    let pin = json!({
        "type":"object","additionalProperties":false,
        "properties":{
            "id":{"type":"integer","minimum":1,"maximum":u32::MAX,"description":"Omit to create. Supply a saved id to correct that pin."},
            "color":{"type":"string","pattern":"^#[0-9a-fA-F]{6}([0-9a-fA-F]{2})?$","description":"Literal sRGB #RRGGBB or #RRGGBBAA. Clears any swatch link."},
            "swatch":{"type":"string","format":"uuid","description":"Project swatch UUID from list, mutually exclusive with color."},
            "exclude":{"type":"boolean","description":"Reserve this region without painting it. New exclusions default to black if later enabled without setting a color."},
            "marks":{"type":"array","minItems":1,"maxItems":pins::MAX_DRAWINGS,"items":mark,
                "description":"Supply marks inside the review range. Holds share one mark per drawing. Each correction replaces only this pin's mark on that drawing."}
        }
    });
    let mut entry = tool(
        "sue_color_pins",
        concat!(
            "Auto Paint Frames. Track enclosed regions in animation ink. A pin is an editable color mark. List folders, then list with layer for exposures, saved pins, marks and project swatches. ",
            "Candidates takes a frame and returns interior points for up to the 256 largest closed regions. ",
            "Frames are zero-based. Use ink-local pixels from top left, before offsets or camera. ",
            "Preview tracks up to 512 distinct drawings once from the first mark encountered per pin. Issue coordinates are last estimates. Correct marks by frame. ",
            "Repeat preview settings without pagination using apply and if_revision to save marks and create or update masked fills in one undo. ",
            "Only resolved regions paint. Holds and reused drawings change everywhere. Prior fills on unresolved or excluded regions remain. ",
            "Use save_marks to validate and store explicit instructions without tracking, even on longer timelines. ",
            "It returns tracked=false. Use preview for issues. If a pass reaches a capacity limit, narrow its range at the reported frame. ",
            "Use proof at a frame with picture-space samples or image=true to view the proposed paint in context before applying. It shows all visible layers over paper without the camera. ",
            "List includes limits.max_drawings and limits.review_bytes. List, candidates, preview and preview_clear never edit. Use preview_clear with a saved pin number and optional frame range to check removal, then clear_fills with the same arguments and if_revision to remove just the unmodified generated fills. Ink and marks stay."
        ),
        json!({
            "action":{"enum":["list","candidates","preview","proof","apply","save_marks","preview_clear","clear_fills"]},
            "pin":{"type":"integer","minimum":1,"maximum":u32::MAX,"description":"Saved pin number for preview_clear and clear_fills."},
            "layer":{"type":"string","format":"uuid","description":"Animation folder UUID. Required except when listing folders."},
            "frame":{"type":"integer","minimum":0,"description":"Exposed drawing for candidates or proof."},
            "image":{"type":"boolean","description":"For proof, include the PNG in the reply. Off by default. Image replies cannot be batched."},
            "side":{"type":"integer","minimum":16,"maximum":1024,"description":"Longest proof edge. Defaults to 1024. Reduced samples refer to preview pixels."},
            "samples":{"type":"array","minItems":1,"maxItems":64,"items":{"type":"array","minItems":2,"maxItems":2,"items":{"type":"integer","minimum":0}},"description":"For proof, [x,y] pairs in original picture coordinates. Opaque RGBA8 returned in order."},
            "start_frame":{"type":"integer","minimum":0,"description":"Inclusive review start. Defaults to 0."},
            "end_frame":{"type":"integer","minimum":0,"description":"Inclusive review end. Defaults to the last frame."},
            "reverse":{"type":"boolean","description":"Track from last to first in the same inclusive range."},
            "gap":{"type":"integer","minimum":0,"maximum":3,"description":"Bridge openings up to this many pixels. Defaults to the saved gap or 0."},
            "pins":{"type":"array","minItems":1,"maxItems":pins::MAX_PINS,"items":pin,
                "description":"Merge into saved pins. Omit to reuse them. Each new pin needs marks and one of color, swatch or exclude=true. Preview IDs become stable only on save_marks or apply."},
            "offset":{"type":"integer","minimum":0,"description":"Use next_offset for more list entries, candidates or preview drawings."},
            "issue_offset":{"type":"integer","minimum":0,"description":"Use next_issue_offset for more preview issues."}
        }),
        &["action"],
        |s, a| {
            let page = s.active_picture()?;
            let mut pages = s.auto_paint_pages.take();
            let result = s.context(|cx| run(cx, page, a, &mut pages));
            s.auto_paint_pages = pages;
            result
        },
    );
    entry.schema["title"] = json!(sue_lang::text("paint", "color-pins-title"));
    entry
}

struct Folder<'a> {
    arena: &'a Arena,
    page: EntityId,
    layer: EntityId,
    track: &'a Track,
    rate: Rate,
    frames: u32,
}

// Require an unambiguous path all the way to the current picture. In
// particular a damaged exposure must not redirect a pin to another row.
fn ancestry(arena: &Arena, page: EntityId, id: EntityId) -> Result<Vec<EntityId>, String> {
    let mut path = vec![id];
    path.extend(doc::folders_around(arena, id));
    for (i, &item) in path.iter().enumerate() {
        if path.len() > 33
            || arena.relations().sources(item, CHILD) != [page]
            || (i > 0 && !doc::is_folder(arena, item))
            || arena.relations().sources(item, doc::MEMBER).as_slice()
                != path.get(i + 1).copied().as_slice()
        {
            return Err("Choose a drawing in a single folder on this picture.".into());
        }
    }
    Ok(path)
}

impl<'a> Folder<'a> {
    fn open(arena: &'a Arena, page: EntityId, layer: EntityId) -> Result<Self, String> {
        let seq = anim::timeline(arena, page).ok_or("Create an animation timeline first.")?;
        let index = anim::track_of(seq, layer)
            .filter(|_| anim::is_animation_folder(arena, layer))
            .ok_or("Choose an animation folder on the active timeline.")?;
        ancestry(arena, page, layer)?;
        Ok(Self {
            arena,
            page,
            layer,
            track: &seq.tracks[index],
            rate: seq.rate,
            frames: anim::length(arena, page),
        })
    }

    fn editable(&self) -> bool {
        !self.track.locked && pins::editable(self.arena, self.page, self.layer)
    }

    fn ink(&self, frame: u32) -> Result<EntityId, String> {
        let cel = anim::cel_at(self.track, self.rate, frame)
            .ok_or_else(|| format!("Frame {frame} has no exposed drawing."))?;
        let ink = pins::ink_for_cel(self.arena, cel).ok_or_else(|| {
            format!("Frame {frame} needs one visible RGBA8 ink layer or a unique reference layer.")
        })?;
        let path = ancestry(self.arena, self.page, ink)?;
        if !path.windows(2).any(|pair| pair == [cel, self.layer]) {
            return Err(format!(
                "Frame {frame} is outside the selected animation folder."
            ));
        }
        Ok(ink)
    }

    fn frame(&self, a: &Json, key: &str) -> Result<u32, String> {
        a[key]
            .as_u64()
            .filter(|&f| f < u64::from(self.frames))
            .map(|f| f as u32)
            .ok_or_else(|| format!("Supply a zero-based {key} below {}.", self.frames))
    }

    fn range(&self, a: &Json) -> Result<RangeInclusive<u32>, String> {
        let start = a
            .get("start_frame")
            .map_or(Ok(0), |_| self.frame(a, "start_frame"))?;
        let end = a
            .get("end_frame")
            .map_or(Ok(self.frames - 1), |_| self.frame(a, "end_frame"))?;
        if start > end {
            return Err("Keep start_frame <= end_frame. Use reverse to track backwards.".into());
        }
        Ok(start..=end)
    }
}

fn run(cx: &mut AppletContext<'_>, page: EntityId, a: &Json, cache: &mut Option<Pages>) -> Answer {
    let action = a["action"].as_str().ok_or("Supply a color pin action.")?;
    let mut allowed = vec!["action", "layer"];
    match action {
        "list" => allowed.push("offset"),
        "preview_clear" | "clear_fills" => allowed.extend(["pin", "start_frame", "end_frame"]),
        "candidates" => allowed.extend(["frame", "gap", "offset"]),
        "preview" | "proof" | "apply" | "save_marks" => {
            if action == "proof" {
                allowed.extend(["frame", "samples", "side", "image"]);
            }
            allowed.extend(["pins", "gap", "start_frame", "end_frame", "reverse"]);
            if action == "preview" {
                allowed.extend(["offset", "issue_offset"]);
            }
        }
        _ => return Err("Unknown color pin action.".into()),
    }
    input::fields(a, &allowed)?;
    let arena = cx.arena();
    let offset = input::offset(a, "offset")?;
    if action == "list" && a.get("layer").is_none() {
        return report::folders(arena, page, offset);
    }
    let folder = Folder::open(arena, page, input::uuid(a, "layer")?)?;
    let mut saved = pins::Pins::read(arena, folder.layer)
        .ok_or("This animation folder has unreadable or newer color pin data.")?;
    if action == "list" {
        return Ok(report::list(&folder, &saved, offset));
    }
    if let Some(gap) = a["gap"].as_u64() {
        saved.gap = gap as u32;
    }
    if action == "candidates" {
        return report::candidates(&folder, folder.frame(a, "frame")?, saved.gap, offset);
    }
    if !folder.editable() {
        return Err("The animation folder, timeline row, picture or an ancestor is locked.".into());
    }
    let frames = folder.range(a)?;
    let issue_offset = input::offset(a, "issue_offset")?;
    let reverse = a["reverse"].as_bool().unwrap_or(false);
    let added = input::merge(&folder, &frames, &mut saved, a)?;
    if action == "save_marks" {
        let edit = pins::save_marks(arena, page, folder.layer, &saved)?;
        let result = report::saved(arena, &saved, a, frames, &added);
        cx.apply(ArenaEdit(edit)).map_err(err)?;
        return Ok(result);
    }
    let offsets = [offset, issue_offset];
    if action == "preview"
        && let Some(pages) = cache.as_ref()
        && pages.matches(&folder, &frames, reverse, &saved, &added)
    {
        return Ok(pages.reply(arena, a, offsets));
    }
    let mut review =
        pins::Review::try_new(arena, page, folder.layer, frames.clone(), reverse, saved)
            .map_err(|e| report::review_error(&e, &folder, &frames, reverse))?;
    for drawing in review.drawings() {
        if folder.ink(drawing.frame)? != drawing.ink {
            return Err("A drawing has an ambiguous exposure at this frame.".into());
        }
    }
    if matches!(action, "preview_clear" | "clear_fills") {
        let pin = a["pin"]
            .as_u64()
            .and_then(|id| u32::try_from(id).ok())
            .filter(|id| *id > 0)
            .ok_or("Supply the saved pin number from list.")?;
        let (edit, count) = review.clear_generated_fills(arena, pin)?;
        let layer = folder.layer.to_string();
        let repeats = review.drawings().iter().any(|drawing| drawing.repeated);
        if action == "clear_fills" {
            cx.apply(ArenaEdit(edit)).map_err(err)?;
        }
        return Ok(json!({
            "layer":layer, "pin":pin,
            "range":[*frames.start(),*frames.end()],
            "drawings":review.drawings().len(), "fills":count,"shared_drawings":repeats,
            "cleared":action=="clear_fills", "pins_preserved":true
        }));
    }
    while !review.ready() {
        if let Err(msg) = review.step(arena) {
            return Err(review
                .failure()
                .map_or(msg, |e| report::review_error(e, &folder, &frames, reverse)));
        }
    }
    if action == "proof" {
        return proof::report(&folder, &review, frames, a);
    }
    let pages = Pages::build(&folder, &review, frames, reverse, added);
    if action == "apply" {
        let edit = review.edit(arena, false)?;
        cx.apply(ArenaEdit(edit)).map_err(err)?;
    }
    let reply = pages.reply(cx.arena(), a, offsets);
    if action == "preview"
        && (!reply["next_offset"].is_null() || !reply["next_issue_offset"].is_null())
    {
        *cache = Some(pages);
    }
    Ok(reply)
}
