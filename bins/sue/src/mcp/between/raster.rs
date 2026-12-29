//! Raster guidance stays in the request. Reconstruct the same native plan
//! for every call so no rejected edit can affect a later preview or apply.
use super::*;
use sue_paint::anim::between::raster as model;

mod regions;
#[cfg(test)]
mod tests;

pub(in super::super) fn tool_spec() -> Tool {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let point = json!({
        "type":"array","minItems":2,"maxItems":2,
        "items":{"type":"number","minimum":0,"maximum":doc::MAX_SIDE},
        "description":"[x,y] in picture pixels from the top left, within canvas_size. Pixel centers are half integers."
    });
    let mask = json!({
        "type":"array","maxItems":model::MAX_VERTICES,"items":point,
        "description":"Simple polygon on this key. Give at least three vertices without repeating the first. Supply both masks or neither."
    });
    let guide = json!({
        "type":"object","additionalProperties":false,"required":["from","to"],
        "properties":{
            "from":point,"to":point,
            "offset":{"type":"array","minItems":2,"maxItems":2,
                "items":{"type":"number","minimum":-between::MAX_OFFSET,"maximum":between::MAX_OFFSET},
                "description":"Optional midpoint bend [dx,dy] in pixels, positive right and down. Zero at both keys."}
        }
    });
    let region = json!({
        "type":"object","additionalProperties":false,"required":["guides"],
        "properties":{
            "guides":{"type":"array","maxItems":model::MAX_GUIDES,"items":guide,
                "description":"Match points inside their respective masks. One guide translates, several deform. [] switches in place. Keep at least one guide across all regions."},
            "turn_about":{"type":"integer","minimum":0,"maximum":model::MAX_GUIDES-1,
                "description":"Optional zero-based index of a moving pivot. Fit a shared turn across two or more guides. Supply an offset only for the pivot. Preview returns editable offsets for every guide."},
            "first_mask":mask,"last_mask":mask,
            "switch_at":{"type":"number","minimum":0,"maximum":1,
                "description":"Use the last key's pixels from this eased motion fraction onward. Defaults to 0.5. Both exact keys stay intact."}
        }
    });
    let frame = json!({"type":"integer","minimum":0,"maximum":99999});
    tool(
        "sue_raster_between",
        &sue_lang::tr!("paint", "between-raster-mcp-tool"),
        json!({
            "action":{"enum":["plan","preview","apply"]},
            "layer":{"type":"string","format":"uuid","description":"UUID of the animation folder from sue_cel list."},
            "frame":{"type":"integer","minimum":0,"maximum":99999,"description":"First key or a frame it holds before the next key."},
            "frames":{"type":"array","minItems":1,"maxItems":between::MAX_FRAMES,"items":frame,
                "description":"Strictly increasing absolute frame starts inside the gap. Required for apply. Omit for a suggested schedule."},
            "timing":{"enum":["linear","ease_in","ease_out","smooth"],"description":"Motion spacing across the gap. Defaults to linear."},
            "regions":{"type":"array","minItems":1,"maxItems":model::MAX_REGIONS,"items":region,
                "description":sue_lang::tr!("paint","between-raster-mcp-regions")},
            "preview_frame":{"type":"integer","minimum":0,"maximum":99999,
                "description":"Preview only. Absolute frame, including either key. Defaults near the middle. held_frame identifies the displayed drawing."},
            "size":{"type":"array","minItems":2,"maxItems":2,"items":{"type":"integer","minimum":1,"maximum":2048},
                "description":"Preview only. Add [width,height] to include a PNG of the isolated cel within proof_bounds. Omit for numeric output."}
        }),
        &["action", "layer", "frame"],
        |s, a| s.on_picture(a, run),
    )
}

fn run(cx: &mut AppletContext<'_>, page: EntityId, a: &Json) -> Answer {
    let action = a["action"].as_str().ok_or("Supply an action.")?;
    let size = match action {
        "plan" | "apply" if a.get("size").is_some() || a.get("preview_frame").is_some() => {
            return Err("Use size and preview_frame only on preview.".into());
        }
        "apply" if a.get("frames").is_none() => {
            return Err("Apply requires explicit frames from a reviewed schedule.".into());
        }
        "plan" | "apply" => None,
        "preview" => input::size(a)?,
        _ => return Err("Choose plan, preview or apply.".into()),
    };
    let layer = input::layer(a)?;
    let frame = input::frame(&a["frame"])?;
    let (name, timing) = input::timing(a)?;
    let arena = cx.arena();
    check_target(arena, page, layer, frame)?;
    let mut plan = model::plan(arena, page, layer, frame)?;
    if let Some(value) = a.get("regions") {
        plan.regions = regions::decode(value, plan.size)?;
    }
    // Even a preview of an exact key must reject invalid guidance.
    plan.validate(arena)?;
    let limit = plan.frame_limit(arena);
    let frames = input::schedule(plan.start, plan.end, a, limit)?;
    let mut reply = json!({
        "action":action,"picture":page.to_string(),"layer":layer.to_string(),"frame":frame,
        "first":plan.first.to_string(),"last":plan.last.to_string(),
        "moving_layers":plan.layers().map(|id|id.to_string()),
        "canvas_size":plan.size,"key_bounds":plan.key_bounds(),
        "start_frame":plan.start,"end_frame":plan.end,
        "frame_limit":limit,"frames":frames,"timing":name,
        "regions":regions::encode(&plan.regions),
        "note":sue_lang::tr!("paint","between-raster-mcp-note")
    });
    if action == "apply" {
        // Session::execute has already required and checked if_revision.
        let (edit, inserted) = plan.generate(arena, &frames, timing)?;
        reply["inserted"] = Json::Array(
            inserted
                .iter()
                .map(|(frame, id)| json!({"frame":frame,"cel":id.to_string()}))
                .collect(),
        );
        cx.apply(ArenaEdit(edit)).map_err(err)?;
    } else if action == "preview" {
        let (shown, held, weight) = report::held_sample(plan.start, plan.end, &frames, timing, a)?;
        reply["preview_frame"] = shown.into();
        reply["held_frame"] = held.into();
        reply["weight"] = json!(weight);
        reply["region_samples"] = regions::sample(&plan.regions, weight);
        // Use native pixels for small drawings and a bounded raster proof
        // for larger ones. A guide can sit over a gap or move off canvas.
        let proof_size = size.unwrap_or_else(|| {
            let divisor = plan.size[0].max(plan.size[1]).div_ceil(256);
            plan.size.map(|n| n.div_ceil(divisor))
        });
        let image = plan.bitmap(arena, weight, proof_size)?;
        reply["proof_bounds"] = json!(image.bounds);
        reply["proof_pixels"] = pixels(&image);
        if size.is_some() {
            report::proof(&image, &mut reply)?;
        }
    }
    Ok(reply)
}

// Describe the actual preview after masking, stacking and canvas clipping.
// Empty proofs have no bounds or color, even if a guide is still visible.
fn pixels(image: &between::Bitmap) -> Json {
    let [width, height] = image.size;
    let mut bounds = [width, height, 0, 0];
    let mut visible = 0u32;
    let mut rgb = [0u64; 3];
    let mut alpha = 0u64;
    for (i, pixel) in image.rgba.as_chunks::<4>().0.iter().enumerate() {
        let a = u64::from(pixel[3]);
        if a == 0 {
            continue;
        }
        let (x, y) = (i as u32 % width, i as u32 / width);
        bounds[0] = bounds[0].min(x);
        bounds[1] = bounds[1].min(y);
        bounds[2] = bounds[2].max(x + 1);
        bounds[3] = bounds[3].max(y + 1);
        visible += 1;
        alpha += a;
        for (total, &value) in rgb.iter_mut().zip(pixel) {
            *total += a * u64::from(value);
        }
    }
    json!({
        "size":image.size,"visible":visible,
        "bounds":(visible > 0).then_some(bounds),
        "mean_rgb":(alpha > 0).then(|| rgb.map(|n| (n + alpha / 2) / alpha))
    })
}
