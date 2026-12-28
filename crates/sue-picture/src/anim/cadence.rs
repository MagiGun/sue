//! Per-take timing for character drawings and movement. The shot clock,
//! audio, camera and compositing channels keep running at the project rate.
mod map;
pub(super) use map::shift;
pub use map::{Lane, Span, fps, next, sample, spans, visible};
pub(super) mod movement;
pub use movement::movement_time;
#[cfg(test)]
mod tests;

use super::{CELS, editing::range, setup};
use crate::{
    doc::{self, Edit},
    three::world,
};
use std::{collections::HashSet, ops::Range};
use sue_core::{Arena, EntityId, Rate, Time};
use sue_model::{SequenceEdit, Track, picture};

/// The affected animation folder or layer. Lock checks happen when planning.
#[must_use]
pub fn owner(arena: &Arena, picture: EntityId, track: &Track) -> Option<EntityId> {
    let id = match track.kind.as_str() {
        CELS => super::track_folder(track).filter(|&id| super::is_animation_folder(arena, id))?,
        setup::LAYER => {
            setup::track_layer(track).filter(|&id| setup::standalone_layer(arena, id))?
        }
        _ => return None,
    };
    (picture::picture_of(arena, id) == Some(picture)
        && !world::is_world(arena, id)
        && !crate::camera::is_camera(arena, id)
        && arena
            .get_by_id(id)
            .is_ok_and(|e| picture::LayerKind::of(e) != picture::LayerKind::Paper))
    .then_some(id)
}

/// Use zero to return to the project rate, None to leave that lane alone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    pub tracks: Vec<usize>,
    pub frames: Range<u32>,
    pub drawings: Option<u32>,
    pub motion: Option<u32>,
    pub respace: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Change {
    pub row: usize,
    pub from: u32,
    pub to: u32,
    pub layer: EntityId,
}

pub struct Plan {
    /// Only changed rows are retained by this single reversible step.
    pub edit: Option<Edit>,
    pub shifted: usize,
    pub drawings: usize,
    pub changes: Vec<Change>,
}

fn conflict() -> String {
    tr!("actor-timing-ambiguous")
}
fn crowded() -> String {
    tr!("actor-timing-crowded")
}

fn editable(arena: &Arena, picture: EntityId, id: EntityId) -> bool {
    picture::picture_of(arena, id) == Some(picture) && range::layer_editable(arena, id)
}

// The first drawing of each run stays on its beat. A held drawing at the
// left counts once, without splitting it. A blank, including a planned
// drawing with only a name, protects the whole gap on both sides.
fn space(
    arena: &Arena,
    picture: EntityId,
    row: usize,
    track: &mut Track,
    req: &Request,
    rate: Rate,
    plan: &mut Plan,
) -> Result<(), String> {
    let left = req.frames.start;
    let right = req.frames.end;
    let folder = super::track_folder(track).ok_or_else(conflict)?;
    let frame_of = |clip: &sue_model::Clip| super::key_frame(clip, rate);
    let clips = track.clips();
    let first = clips.partition_point(|c| frame_of(c) < left);
    let last = clips.partition_point(|c| frame_of(c) < right);
    let held = first > 0 && clips.get(first).is_none_or(|c| frame_of(c) > left);
    let begin = first - usize::from(held);
    let mut tick = None;
    let mut last_new = None;
    let mut last_original = None;
    let mut checked = HashSet::new();
    let mut moves = Vec::new();
    for (i, clip) in clips.iter().enumerate().take(last).skip(begin) {
        let from = frame_of(clip);
        if last_original.is_some_and(|f| f >= from) && req.respace {
            return Err(conflict());
        }
        last_original = Some(from);
        let Some(id) = super::key_cel(clip) else {
            if last_new.is_some_and(|at| at >= from) {
                return Err(crowded());
            }
            tick = None;
            last_new = None;
            continue;
        };
        if checked.insert(id) {
            if super::cel_folder(arena, id) != Some(folder) {
                return Err(conflict());
            }
            if !editable(arena, picture, id)
                || (doc::is_folder(arena, id)
                    && doc::members(arena, picture, id)
                        .into_iter()
                        .any(|child| !editable(arena, picture, child)))
            {
                return Err(tr!("timeline-locked-rows"));
            }
        }
        plan.drawings += 1;
        if !req.respace {
            continue;
        }
        let to = tick.unwrap_or(from.max(left));
        if to >= right {
            return Err(crowded());
        }
        if from >= left && from != to {
            plan.changes.push(Change {
                row,
                from,
                to,
                layer: id,
            });
            moves.push((i, to));
        }
        last_new = Some(to);
        tick = Some(next(track, Lane::Drawings, rate, to));
    }
    if !moves.is_empty() {
        let clips = track.clips_mut();
        let end = Time::from_frames(i64::from(super::length(arena, picture)), rate);
        // Only the changed start and the preceding boundary move. Retain
        // IDs, tags, references, and all other metadata on both clips.
        for &(i, to) in &moves {
            clips[i].start = Time::from_frames(i64::from(to), rate);
        }
        for (i, _) in moves {
            let here = clips[i].start;
            let after = clips.get(i + 1).map_or(end, |c| c.start);
            if after <= here {
                return Err(conflict());
            }
            clips[i].duration = after - here;
            if i > 0 {
                let old = clips[i - 1].start;
                if here <= old {
                    return Err(conflict());
                }
                clips[i - 1].duration = here - old;
            }
        }
    }
    Ok(())
}

/// Validate every requested row before making the edit available to the
/// caller. Preview and commit use this same plan.
///
/// # Errors
/// The range, actors, rate, locks and every existing drawing must be valid.
pub fn plan(arena: &Arena, picture: EntityId, req: &Request) -> Result<Plan, String> {
    let seq = super::timeline(arena, picture)
        .ok_or_else(|| tr!("make-timeline-first-animation-timeline-new"))?;
    let length = super::length(arena, picture);
    let local = |v: u32| u64::from(v) * u64::from(seq.rate.denominator());
    let project = u64::from(seq.rate.numerator());
    if req.frames.is_empty()
        || req.frames.end > length
        || req.tracks.is_empty()
        || req.tracks.len() > 64
        || (req.drawings.is_none() && (req.motion.is_none() || req.respace))
        || [req.drawings, req.motion]
            .into_iter()
            .flatten()
            .any(|v| v > 240 || local(v) > project)
    {
        return Err(tr!("actor-timing-invalid"));
    }
    let mut seen = HashSet::new();
    let mut after = seq.clone();
    let mut out = Plan {
        edit: None,
        shifted: 0,
        drawings: 0,
        changes: Vec::new(),
    };
    for &row in &req.tracks {
        let track = after.tracks.get_mut(row).ok_or_else(conflict)?;
        let target = owner(arena, picture, track).ok_or_else(|| tr!("actor-timing-unsupported"))?;
        if !seen.insert(target) {
            return Err(conflict());
        }
        if !range::editable(arena, track) || !editable(arena, picture, target) {
            return Err(tr!("timeline-locked-rows"));
        }
        if req.drawings.is_some() && track.kind != CELS {
            return Err(tr!("actor-timing-targets"));
        }
        for (lane, hz) in [(Lane::Drawings, req.drawings), (Lane::Motion, req.motion)] {
            if let Some(v) = hz {
                let fps = (v > 0 && local(v) < project).then_some(v);
                if !map::set(track, lane, req.frames.clone(), fps) {
                    return Err(tr!("actor-timing-unknown"));
                }
            }
        }
        if track.kind == CELS {
            space(arena, picture, row, track, req, seq.rate, &mut out)?;
        }
    }
    out.shifted = out.changes.len();
    let label = tr!("actor-timing-edit");
    out.edit =
        SequenceEdit::between(picture, &label, seq, &after).map(|step| Edit::new(label).then(step));
    Ok(out)
}
