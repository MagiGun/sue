//! A bounded geometric view. Short authored paths expose the artist's
//! control points at a glance. The detail page always uses stored samples.
use super::*;
use std::{cmp::Reverse, collections::BinaryHeap};
use sue_paint::color;
use vector::{CONTROL, CORNER, Line};

const PAGE: usize = 16;
const PREVIEW: usize = 20;
const POINTS: usize = 256;

fn index(args: &Json, key: &str) -> Result<usize, String> {
    args.get(key).map_or(Ok(0), |v| {
        v.as_u64()
            .and_then(|n| usize::try_from(n).ok())
            .ok_or_else(|| format!("Supply a nonnegative {key}."))
    })
}

fn preview(line: &Line, dot: bool) -> Vec<usize> {
    let n = line.samples.len();
    if dot {
        return vec![0];
    }
    let marked: Vec<_> = line
        .marks
        .iter()
        .enumerate()
        .filter_map(|(i, m)| (*m & CONTROL != 0).then_some(i))
        .take(PREVIEW + 1)
        .collect();
    if marked.len() <= PREVIEW && marked.first() == Some(&0) && marked.last() == Some(&(n - 1)) {
        return marked;
    }
    let count = PREVIEW.min(n);
    (0..count).map(|i| i * (n - 1) / (count - 1)).collect()
}

fn describe(lines: &[Line], number: usize, detail: Option<usize>) -> Json {
    let line = &lines[number];
    let samples = &line.samples;
    let mut length = 0.;
    let mut arc = Vec::with_capacity(samples.len());
    arc.push(length);
    for pair in samples.windows(2) {
        length += (pair[1].at[0] - pair[0].at[0]).hypot(pair[1].at[1] - pair[0].at[1]);
        arc.push(length);
    }
    let dot = length < 0.0001;
    let selected: Vec<_> = match detail {
        Some(at) => (at..(at + POINTS).min(samples.len())).collect(),
        None => preview(line, dot),
    };
    let points: Vec<_> = selected
        .iter()
        .map(|&i| {
            let p = samples[i];
            [p.at[0], p.at[1], p.pressure]
        })
        .collect();
    let fractions: Vec<_> = selected
        .iter()
        .map(|&i| if dot { 0. } else { arc[i] / length })
        .collect();
    let marked = |mask: u8| {
        selected
            .iter()
            .copied()
            .filter(|&i| line.marks.get(i).is_some_and(|m| *m & mask != 0))
            .collect::<Vec<_>>()
    };
    let alpha = (line.tip.opacity.clamp(0., 1.) * 255.).round() as u8;
    let color = format!("{}{:02x}", color::hex(color::bytes(line.colors[0])), alpha);
    let mut result = json!({
        "index":number,"color":color,"width":line.tip.size,"length":length,
        "bounds":vector::bounds(lines,&[number]),"ink_bounds":vector::transform::ink_bounds(lines,&[number]),
        "closed":!dot && samples[0].at==samples[samples.len()-1].at,"dot":dot,
        "copies":line.copies.len().max(1),"eraser":line.tip.eraser,
        "point_count":samples.len(),"point_indices":selected,"points":points,"arc_fractions":fractions,
        "control_indices":marked(CONTROL),"corner_indices":marked(CORNER),
        "taper_start":line.tip.taper_start,"taper_end":line.tip.taper_end
    });
    if let Some(at) = detail {
        let range = &samples[at..at + selected.len()];
        result["width_multipliers"] = json!(range.iter().map(|p| p.width).collect::<Vec<_>>());
        result["alpha_multipliers"] = json!(range.iter().map(|p| p.alpha).collect::<Vec<_>>());
    }
    result
}

// Merge assignment starts, keeping just one pending key per linked row.
// Playback uses the last key at a tied frame and requires all rows for
// the folder to agree. Holds alone never start another exposure.
fn exposure_summary(
    arena: &Arena,
    page: EntityId,
    cel: EntityId,
    folder: EntityId,
) -> (Option<u32>, usize) {
    let Some(sequence) = anim::timeline(arena, page) else {
        return (None, 0);
    };
    let end = anim::length(arena, page);
    let mut rows = Vec::new();
    let mut pending = BinaryHeap::new();
    for track in &sequence.tracks {
        if !anim::setup::is_cel_track(track) || anim::track_folder(track) != Some(folder) {
            continue;
        }
        let index = rows.len();
        let mut keys = anim::visible_keys(track, sequence.rate, 0..end)
            .map(move |(frame, key, _)| (Reverse(frame), index, key == Some(cel)));
        let Some(start) = keys.next() else {
            return (None, 0);
        };
        pending.push(start);
        rows.push((keys, false));
    }
    let (mut first, mut count, mut showing) = (None, 0, 0usize);
    while let Some((Reverse(frame), index, now)) = pending.pop() {
        let (keys, was) = &mut rows[index];
        showing = showing - usize::from(*was) + usize::from(now);
        *was = now;
        if let Some(next) = keys.next() {
            pending.push(next);
        }
        if showing == rows.len()
            && pending
                .peek()
                .is_none_or(|(Reverse(next), ..)| *next != frame)
        {
            first.get_or_insert(frame);
            count += 1;
        }
    }
    (first, count)
}

fn describe_layer(arena: &Arena, page: EntityId, layer: EntityId, lines: &[Line]) -> Answer {
    let chain = edit::path(arena, page, layer)?;
    let tile = edit::source(arena, layer)?;
    let entity = arena.get_by_id(layer).map_err(err)?;
    let mut issue = edit::writable(arena, page, &chain).err();
    if issue.is_none() && !vector::can_replay(lines) {
        issue = Some("A brush on this layer is unavailable.".to_owned());
    }
    let membership = chain
        .windows(2)
        .find(|pair| anim::is_animation_folder(arena, pair[1]));
    let (first, exposures) = membership.map_or((None, 0), |pair| {
        exposure_summary(arena, page, pair[0], pair[1])
    });
    let all: Vec<_> = (0..lines.len()).collect();
    let stored = lines
        .iter()
        .map(|line| line.samples.len().max(2))
        .sum::<usize>();
    let room = strokes::SAMPLES.saturating_sub(stored);
    if issue.is_none() && (room < 2 || lines.len() >= strokes::LINES) {
        issue = Some("This drawing is full. Start another vector layer.".to_owned());
    }
    Ok(json!({
        "picture":page.to_string(),"layer":layer.to_string(),"ink":layer.to_string(),
        "name":entity.name().chars().take(128).collect::<String>(),"class":entity.class(),
        "size":[tile.width(),tile.height()],"layer_offset":picture::LayerStyle::of(entity).offset,
        "editable":issue.is_none(),"edit_issue":issue,
        "folder":membership.map(|pair|pair[1].to_string()),"cel":membership.map(|pair|pair[0].to_string()),
        "frame":first,"exposure_count":exposures,
        "stroke_count":lines.len(),"bounds":vector::bounds(lines,&all),
        "stored_points":stored,"point_room":room,"stroke_room":strokes::LINES-lines.len(),
        "coordinates":"Layer pixels [x,y,pressure] from the top left, right and down. Bounds are centerline [min_x,min_y,max_x,max_y]. Ink bounds estimate brush reach before clipping. Indices are zero-based. Arc fractions follow the stored direction, 0 at the start and 1 at the end, 0 for dots."
    }))
}

fn overview(result: &mut Json, lines: &[Line], start: usize) {
    let end = start.saturating_add(PAGE).min(lines.len());
    let strokes: Vec<_> = (start..end).map(|i| describe(lines, i, None)).collect();
    result["strokes"] = Json::Array(strokes);
    result["offset"] = start.into();
    result["next_offset"] = json!((end < lines.len()).then_some(end));
}

pub(super) fn inspect(arena: &Arena, page: EntityId, layer: EntityId, args: &Json) -> Answer {
    edit::path(arena, page, layer)?;
    let geometry = edit::geometry(arena, layer)?;
    let lines = strokes::read(geometry)?;
    let mut result = describe_layer(arena, page, layer, &lines)?;
    result["action"] = "inspect".into();
    if args.get("stroke").is_some() {
        let stroke = index(args, "stroke")?;
        let line = lines
            .get(stroke)
            .ok_or("Choose a zero-based stroke index from inspect.")?;
        let at = index(args, "point_offset")?;
        if at >= line.samples.len() {
            return Err("Point offset is beyond the stroke.".into());
        }
        let next = at + POINTS;
        result["strokes"] = Json::Array(vec![describe(&lines, stroke, Some(at))]);
        result["point_offset"] = at.into();
        result["next_point_offset"] = json!((next < line.samples.len()).then_some(next));
    } else {
        overview(&mut result, &lines, index(args, "offset")?);
    }
    Ok(result)
}

pub(super) fn written(
    arena: &Arena,
    page: EntityId,
    layer: EntityId,
    args: &Json,
    first: usize,
    lines: &[Line],
) -> Answer {
    let mut result = describe_layer(arena, page, layer, lines)?;
    result["action"] = args["action"].clone();
    result["added"] = (lines.len() - first).into();
    overview(&mut result, lines, first);
    Ok(result)
}
