//! Responses are bounded independently of the number of pixels and
//! expose the tracker result, never the encoded masks or raster bytes.
use super::*;
use pins::track::{Hit, Problem};
use std::collections::{HashMap, HashSet};

const PAGE: usize = 32;

fn next(offset: usize, size: usize, total: usize) -> Option<usize> {
    let end = offset.saturating_add(size);
    (end < total).then_some(end)
}

fn name(s: &str) -> String {
    s.chars().take(128).collect()
}

pub(super) fn folders(arena: &Arena, page: EntityId, offset: usize) -> Answer {
    let seq = anim::timeline(arena, page).ok_or("Create an animation timeline first.")?;
    let rows = anim::folders(seq);
    let mut folders = Vec::new();
    for &i in rows.iter().skip(offset).take(PAGE) {
        let track = &seq.tracks[i];
        let layer = anim::track_folder(track).filter(|&id| {
            anim::is_animation_folder(arena, id) && picture::picture_of(arena, id) == Some(page)
        });
        folders.push(json!({
            "layer":layer.map(|id| id.to_string()),"name":name(&anim::track_name(arena,track)),
            "editable":layer.is_some_and(|id| pins::editable(arena,page,id)) && !track.locked,
            "exposure_count":track.clips().len()
        }));
    }
    Ok(json!({
        "picture":page.to_string(),"frames":anim::length(arena,page),"limits":limits(),
        "count":rows.len(),"folders":folders,"next_offset":next(offset,PAGE,rows.len())
    }))
}

fn limits() -> Json {
    json!({"max_drawings":pins::MAX_DRAWINGS,"review_bytes":pins::REVIEW_BYTES})
}

pub(super) fn review_error(
    e: &pins::ReviewError,
    folder: &Folder<'_>,
    range: &RangeInclusive<u32>,
    reverse: bool,
) -> String {
    let (reason, frame) = match *e {
        pins::ReviewError::Rejected(ref msg) => return msg.clone(),
        pins::ReviewError::Drawings(f) => (format!("{} distinct drawings", pins::MAX_DRAWINGS), f),
        pins::ReviewError::Masks(f) => (
            format!("{} MiB of masks and spans", pins::REVIEW_BYTES >> 20),
            f,
        ),
        pins::ReviewError::Ink(f) => {
            return format!(
                "Ink at zero-based frame {f} exceeds the region or scanline limit. Simplify the ink or exclude this drawing from the range. Use save_marks to keep instructions without tracking."
            );
        }
    };
    // Starting one frame later can still include the same held drawing.
    let retry = if reverse
        && let Some((next, _, _)) =
            anim::visible_keys(folder.track, folder.rate, frame..*range.end() + 1)
                .find(|(f, _, _)| *f > frame)
    {
        format!("Narrow the range with start_frame={next}.")
    } else if !reverse && frame > *range.start() {
        format!("Narrow the range with end_frame={}.", frame - 1)
    } else {
        "Reduce the drawing size or number of pins.".into()
    };
    format!(
        "Review limit of {reason} reached at zero-based frame {frame}. {retry} Use save_marks to keep instructions without tracking. Nothing changed."
    )
}

/// A save does not make claims about predictions on unexamined drawings.
pub(super) fn saved(
    arena: &Arena,
    pins: &pins::Pins,
    a: &Json,
    frames: RangeInclusive<u32>,
    added: &[u32],
) -> Json {
    let count = pins.pins.iter().map(|p| p.marks.len()).sum::<usize>();
    json!({
        "action":"save_marks","layer":a["layer"],"tracked":false,"limits":limits(),
        "start_frame":frames.start(),"end_frame":frames.end(),"reverse":a["reverse"].as_bool().unwrap_or(false),
        "pins":instructions(arena,pins),"added_ids":added,"gap":pins.gap,"mark_count":count,
        "summary":{"regions":0,"issues":null,"marks":count},
        "next":"Use preview for tracking results and issue coordinates."
    })
}

fn hex([r, g, b, a]: [u8; 4]) -> String {
    format!("#{r:02x}{g:02x}{b:02x}{a:02x}")
}

fn instructions(arena: &Arena, settings: &pins::Pins) -> Vec<Json> {
    settings
        .pins
        .iter()
        .map(|p| {
            json!({
                "id":p.id,"exclude":p.exclude,"color":hex(p.rgba(arena)),
                "swatch":p.swatch.map(|id| id.to_string()),
                "swatch_missing":p.swatch.is_some_and(|id| swatches::color(arena,id).is_none()),
                "mark_count":p.marks.len()
            })
        })
        .collect()
}

// Keep even dormant instructions visible. A removed drawing or a cel now
// targeting a different ink layer has no frame for the client to correct.
fn exposed_at(folder: &Folder<'_>, first: &HashMap<EntityId, u32>, ink: EntityId) -> Option<u32> {
    let path = ancestry(folder.arena, folder.page, ink).ok()?;
    let cel = path.windows(2).find(|p| p[1] == folder.layer)?[0];
    let frame = *first.get(&cel)?;
    (folder.ink(frame).ok()? == ink).then_some(frame)
}

pub(super) fn list(folder: &Folder<'_>, saved: &pins::Pins, offset: usize) -> Json {
    let arena = folder.arena;
    let keys = anim::visible_keys(folder.track, folder.rate, 0..folder.frames);
    let exposure_count = keys.len();
    let mut first = HashMap::new();
    let mut exposures = Vec::new();
    for (i, (frame, cel, _)) in keys.enumerate() {
        if let Some(id) = cel {
            first.entry(id).or_insert(frame);
        }
        if i < offset || i - offset >= PAGE {
            continue;
        }
        let ink = folder.ink(frame).ok();
        let local = cel.filter(|&id| {
            picture::picture_of(arena, id) == Some(folder.page)
                && anim::cel_folder(arena, id) == Some(folder.layer)
        });
        let size = ink
            .and_then(|id| doc::raster(arena, id))
            .map(|r| [r.width(), r.height()]);
        exposures.push(json!({
            "frame":frame,"cel":local.map(|id| id.to_string()),"ink":ink.map(|id| id.to_string()),
            "name":local.and_then(|id| arena.get_by_id(id).ok()).map(|e| name(e.name())),
            "size":size,"blank":cel.is_none(),"unsupported":cel.is_some() && ink.is_none(),
            "editable":ink.is_some_and(|id| pins::editable(arena,folder.page,id))
        }));
    }
    let mark_count = saved.pins.iter().map(|p| p.marks.len()).sum::<usize>();
    let marks = saved
        .pins
        .iter()
        .flat_map(|p| p.marks.iter().map(move |m| (p.id, m)))
        .skip(offset)
        .take(PAGE)
        .map(|(id, m)| {
            json!({
                "id":id,"ink":m.ink.to_string(),"frame":exposed_at(folder,&first,m.ink),
                "x":m.at[0],"y":m.at[1]
            })
        })
        .collect::<Vec<_>>();
    let palette = swatches::list(arena);
    let colors = palette
        .iter()
        .skip(offset)
        .take(PAGE)
        .map(|&id| {
            json!({
                "swatch":id.to_string(),"name":arena.get_by_id(id).ok().map(|e|name(e.name())),
                "color":pins::project_rgba(arena,id).map(hex)
            })
        })
        .collect::<Vec<_>>();
    let longest = exposure_count.max(mark_count).max(palette.len());
    json!({
        "layer":folder.layer.to_string(),"name":name(&anim::track_name(arena,folder.track)),
        "editable":folder.editable(),"frames":folder.frames,"gap":saved.gap,"limits":limits(),
        "pins":instructions(arena,saved),"mark_count":mark_count,"marks":marks,
        "exposure_count":exposure_count,"exposures":exposures,
        "swatch_count":palette.len(),"swatches":colors,"next_offset":next(offset,PAGE,longest)
    })
}

pub(super) fn candidates(folder: &Folder<'_>, frame: u32, gap: u32, offset: usize) -> Answer {
    let ink = folder.ink(frame)?;
    let source = doc::raster(folder.arena, ink).ok_or("Missing ink raster.")?;
    let regions = pins::candidates(folder.arena, ink, gap)
        .ok_or("Could not analyze this ink. Check its size and line fragmentation.")?;
    let rows = regions
        .iter()
        .skip(offset)
        .take(PAGE)
        .map(|c| {
            json!({
                "x":c.at[0],"y":c.at[1],"bounds":c.bounds,"area":c.area
            })
        })
        .collect::<Vec<_>>();
    Ok(json!({
        "layer":folder.layer.to_string(),"frame":frame,"ink":ink.to_string(),
        "size":[source.width(),source.height()],"gap":gap,
        "count":regions.len(),"max_candidates":256,"candidates":rows,
        "bounds_format":"left, top, right exclusive, bottom exclusive",
        "next_offset":next(offset,PAGE,regions.len())
    }))
}

fn problem(why: Problem) -> &'static str {
    match why {
        Problem::Outside => "outside",
        Problem::Ink => "ink",
        Problem::Lost => "lost",
        Problem::Ambiguous => "ambiguous",
        Problem::Conflict => "conflict",
    }
}

// Keep one paginated report, never its raster or mask spans. The upper
// bound is MAX_DRAWINGS * MAX_PINS small numeric results, independent of
// picture dimensions. A commit always recomputes the actual masks.
pub(in super::super) struct Pages {
    page: EntityId,
    layer: EntityId,
    revision: u64,
    frames: RangeInclusive<u32>,
    reverse: bool,
    saved: pins::Pins,
    added: Vec<u32>,
    drawings: Vec<Row>,
    regions: usize,
    skipped: usize,
}

struct Row {
    frame: u32,
    name: String,
    ink: EntityId,
    repeated: bool,
    uncertain: bool,
    hits: Vec<Sample>,
}

struct Sample {
    id: u32,
    x: f32,
    y: f32,
    problem: Option<Problem>,
    open_outline_id: Option<u32>,
    score: f32,
    area: u64,
}

impl From<&Hit> for Sample {
    fn from(hit: &Hit) -> Self {
        Self {
            id: hit.id,
            x: hit.x,
            y: hit.y,
            problem: hit.problem,
            open_outline_id: hit.open_outline_id,
            score: hit.score,
            area: hit
                .spans
                .iter()
                .map(|&[_, left, right]| u64::from(right - left))
                .sum(),
        }
    }
}

fn target(arena: &Arena, saved: &pins::Pins, ink: EntityId, hit: &Sample) -> Json {
    let pin = saved.get(hit.id);
    let area = hit.area;
    json!({
        "id":hit.id,"x":hit.x,"y":hit.y,"score":hit.score,
        "problem":hit.problem.map(problem),"area":area,
        "open_outline_id":hit.open_outline_id,
        "exclude":pin.is_some_and(|p|p.exclude),
        "marked":pin.is_some_and(|p|p.marks.iter().any(|m|m.ink==ink)),
        "existing_fill":pins::result_for(arena,ink,hit.id).map(|id|id.to_string())
    })
}

impl Pages {
    pub(super) fn build(
        folder: &Folder<'_>,
        review: &pins::Review,
        frames: RangeInclusive<u32>,
        reverse: bool,
        added: Vec<u32>,
    ) -> Self {
        let drawings = review
            .drawings()
            .iter()
            .map(|d| Row {
                name: name(&d.name),
                frame: d.frame,
                ink: d.ink,
                repeated: d.repeated,
                uncertain: d.uncertain(),
                hits: d.hits.iter().map(Sample::from).collect(),
            })
            .collect();
        Self {
            page: folder.page,
            layer: folder.layer,
            revision: folder.arena.revision(),
            frames,
            reverse,
            saved: review.pins().clone(),
            added,
            drawings,
            regions: review.regions(),
            skipped: review.skipped(),
        }
    }

    pub(super) fn matches(
        &self,
        folder: &Folder<'_>,
        frames: &RangeInclusive<u32>,
        reverse: bool,
        saved: &pins::Pins,
        added: &[u32],
    ) -> bool {
        self.page == folder.page
            && self.layer == folder.layer
            && self.revision == folder.arena.revision()
            && &self.frames == frames
            && self.reverse == reverse
            && self.added == added
            && &self.saved == saved
    }

    pub(super) fn reply(
        &self,
        arena: &Arena,
        a: &Json,
        [offset, issue_offset]: [usize; 2],
    ) -> Json {
        let saved = &self.saved;
        let drawings = &self.drawings;
        let frames = &self.frames;
        let added = &self.added;
        // Always surface the first unresolved hits, even when they occur far
        // beyond the current page of drawings. Avoid emitting every good match.
        let mut started = HashSet::new();
        let mut issue_count = 0;
        let mut issues = Vec::new();
        let mut excluded = 0;
        for d in drawings {
            for hit in &d.hits {
                started.insert(hit.id);
                if let Some(why) = hit.problem {
                    if issue_count >= issue_offset && issues.len() < PAGE {
                        issues.push(json!({
                            "frame":d.frame,"ink":d.ink.to_string(),"id":hit.id,
                            "open_outline_id":hit.open_outline_id,
                            "problem":problem(why),"x":hit.x,"y":hit.y,"score":hit.score
                        }));
                    }
                    issue_count += 1;
                } else if hit.area == 0 {
                    excluded += 1;
                }
            }
        }
        let unseeded = saved
            .pins
            .iter()
            .map(|p| p.id)
            .filter(|id| !started.contains(id))
            .collect::<Vec<_>>();
        let page_size = PAGE.min(128 / saved.pins.len().max(1));
        let rows = drawings
            .iter()
            .skip(offset)
            .take(page_size)
            .map(|d| {
                let targets = d
                    .hits
                    .iter()
                    .map(|hit| target(arena, saved, d.ink, hit))
                    .collect::<Vec<_>>();
                json!({
                    "frame":d.frame,"ink":d.ink.to_string(),"name":d.name,
                    "repeated":d.repeated,"uncertain":d.uncertain,"targets":targets
                })
            })
            .collect::<Vec<_>>();
        json!({
            "action":a["action"],"layer":a["layer"],"start_frame":frames.start(),"end_frame":frames.end(),
            "tracked":true,"limits":limits(),
            "reverse":a["reverse"].as_bool().unwrap_or(false),"gap":saved.gap,
            "pins":instructions(arena,saved),"added_ids":added,
            "summary":{
                "drawings":drawings.len(),"skipped":self.skipped,"regions":self.regions,
                "repeated":drawings.iter().filter(|d|d.repeated).count(),
                "uncertain_drawings":drawings.iter().filter(|d|d.uncertain).count(),
                "issues":issue_count,"excluded":excluded,"unseeded_ids":unseeded
            },
            "issues":issues,"next_issue_offset":next(issue_offset,PAGE,issue_count),
            "drawings":rows,"next_offset":next(offset,page_size,drawings.len())
        })
    }
}
