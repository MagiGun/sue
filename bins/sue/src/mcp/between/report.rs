//! Compact numeric proofs for text-only clients. Pair objects contain only
//! valid request fields, so the caller can reuse or edit them verbatim.
use super::*;

const PAGE: usize = 16;

fn endpoints(plan: &Plan, arena: &Arena, from: usize, last: bool) -> Result<Vec<[f32; 2]>, String> {
    (0..=4)
        .map(|i| {
            plan.point(arena, from, last, i as f32 * 0.25)
                .ok_or_else(|| "Could not resolve this stroke on the source drawing.".into())
        })
        .collect()
}

fn sample(line: &vector::Line, stroke: &mut Json) -> Result<(), String> {
    let count = line.samples.len();
    if count == 0 {
        return Err("The sampled stroke has no points.".into());
    }
    // Keep the actual recorded points, including the first and last.
    // Avoid inventing an interpolated pressure at a stationary pen lift.
    let n = count.min(9);
    let indices = (0..n).map(|i| i * (count - 1) / (n - 1).max(1));
    let points: Vec<_> = indices.clone().map(|i| line.samples[i].at).collect();
    let pressure: Vec<_> = indices.map(|i| line.samples[i].pressure).collect();
    let bounds = vector::transform::ink_bounds(std::slice::from_ref(line), &[0])
        .ok_or("Could not bound the sampled stroke.")?;
    stroke["point_count"] = count.into();
    stroke["points"] = json!(points);
    stroke["pressure"] = json!(pressure);
    stroke["ink_bounds"] = json!(bounds);
    stroke["diameter"] = json!(line.tip.size);
    stroke["rgb"] = json!(line.colors[0].map(|c| (c * 255.).round() as u8));
    Ok(())
}

pub(super) fn proof(image: &between::Bitmap, reply: &mut Json) -> Result<(), String> {
    let png = sue_io::encode_png_rgba(image.size[0], image.size[1], &image.rgba)?;
    if png.len() > 6 * 1024 * 1024 {
        return Err("Inline image too large. Reduce the preview size.".into());
    }
    reply["size"] = json!(image.size);
    reply["proof_bounds"] = json!(image.bounds);
    reply["image_block"] = json!({
        "type":"image","mimeType":"image/png","data":sue_io::publish::base64(&png)
    });
    Ok(())
}

// Both raster and vector proofs must sample the same scheduled drawing,
// including gaps before the first insertion and the exact last key.
pub(super) fn held_sample(
    start: u32,
    end: u32,
    frames: &[u32],
    timing: Timing,
    a: &Json,
) -> Result<(u32, u32, f32), String> {
    let middle = start + (end - start) / 2;
    let preview_frame = a
        .get("preview_frame")
        .map_or(Ok(middle.max(frames[0])), input::frame)?;
    if !(start..=end).contains(&preview_frame) {
        return Err(format!("Choose preview_frame from {start} through {end}."));
    }
    let held = if preview_frame == end {
        end
    } else {
        frames
            .iter()
            .rev()
            .copied()
            .find(|&f| f <= preview_frame)
            .unwrap_or(start)
    };
    let weight = timing.frame_weight(held - start, end - start);
    Ok((preview_frame, held, weight))
}

pub(super) fn review(
    arena: &Arena,
    plan: &Plan,
    frames: &[u32],
    timing: Timing,
    a: &Json,
    reply: &mut Json,
) -> Result<(), String> {
    let extra: Vec<_> = [false, true]
        .into_iter()
        .flat_map(|last| plan.unpaired(last).into_iter().map(move |i| (last, i)))
        .collect();
    let total = plan.pairs.len() + extra.len();
    let offset = a.get("offset").map_or(Ok(0), |v| {
        v.as_u64()
            .filter(|&n| n < total as u64)
            .map(|n| n as usize)
            .ok_or("Use the returned next_offset for another page of strokes.")
    })?;
    let size = input::size(a)?;
    let (preview_frame, held, weight) = held_sample(plan.start, plan.end, frames, timing, a)?;
    let preview = a["action"] == "preview";
    // The same native validation runs on a plan even when only reporting
    // endpoints. Invalid anchors must fail before an agent accepts a plan.
    let lines = plan.preview(arena, weight)?;
    let last_order = plan.last_order(weight);
    let mut pairs = Vec::new();
    let mut strokes = Vec::new();
    for pair in plan.pairs.iter().skip(offset).take(PAGE) {
        let anchors = pair
            .anchors
            .iter()
            .map(|p| json!({"from":p.from, "to":p.to, "offset":p.offset}))
            .collect::<Vec<_>>();
        pairs.push(json!({
            "from":pair.from,"to":pair.to,"reverse":pair.reverse,"anchors":anchors
        }));
        let mut stroke = json!({
            "from":pair.from,"to":pair.to,
            "closed":plan.loop_pair(pair.from),"dot":plan.dot_pair(pair.from),
            "first_points":endpoints(plan, arena, pair.from, false)?,
            "last_points":endpoints(plan, arena, pair.from, true)?
        });
        if preview {
            let index = if last_order { pair.to } else { pair.from };
            stroke["index"] = index.into();
            sample(&lines[index], &mut stroke)?;
        }
        strokes.push(stroke);
    }
    // Only actual matches belong in the replayable pairs array. Keep
    // the native index and endpoints of each one-sided stroke even on
    // frames where it has no corresponding generated stroke.
    for &(last, index) in extra
        .iter()
        .skip(offset.saturating_sub(plan.pairs.len()))
        .take(PAGE - pairs.len())
    {
        let points = (0..=4)
            .map(|i| plan.stroke_point(arena, index, last, i as f32 * 0.25))
            .collect::<Option<Vec<_>>>()
            .ok_or("Could not resolve this unpaired stroke.")?;
        let mut stroke = if last {
            json!({"from":null,"to":index,"last_points":points})
        } else {
            json!({"from":index,"to":null,"first_points":points})
        };
        if preview {
            stroke["visible"] = (last == last_order).into();
            if last == last_order {
                stroke["index"] = index.into();
                sample(&lines[index], &mut stroke)?;
            }
        }
        strokes.push(stroke);
    }
    drop(lines);
    let end = offset + strokes.len();
    reply["offset"] = offset.into();
    reply["next_offset"] = json!((end < total).then_some(end));
    reply["pairs"] = Json::Array(pairs);
    reply["strokes"] = Json::Array(strokes);
    if preview {
        reply["last_order"] = last_order.into();
        reply["preview_frame"] = preview_frame.into();
        reply["held_frame"] = held.into();
        reply["weight"] = json!(weight);
        if let Some(size) = size {
            proof(&plan.bitmap(arena, weight, size)?, reply)?;
        }
    }
    Ok(())
}
