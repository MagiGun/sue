//! Edit one clip of a recording on an audio track. No other clip moves
//! or gets shorter. Clips may lie over each other, the mix adds them up.

use super::{FADES, RAMPS, fades};
use crate::anim::AUDIO;
use sue_core::{Arena, ComponentKind, EntityId, PCMFloat1D, Time};
use sue_model::{Clip, Sequence};

#[cfg(test)]
mod tests;

/// A clip by its track and its id there. Ids stay when clips change
/// places, so a chosen clip stays chosen.
pub type Place = (usize, u64);

/// What is done to a clip. Times are on the timeline, lengths in seconds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Op {
    /// Start here, on this or another audio track.
    Move {
        /// The audio track.
        track: usize,
        /// The new start.
        start: Time,
    },
    /// Move the first moment that plays. The end stays where it is.
    Start(Time),
    /// Move the end. The start stays where it is.
    End(Time),
    /// Set how long the clip fades in and out.
    Fades([f64; 2]),
    /// Cut it in two here.
    Split(Time),
    /// Take it off its track.
    Delete,
}

fn recording(arena: &Arena, source: EntityId) -> Option<&PCMFloat1D> {
    arena
        .get_by_id(source)
        .ok()?
        .component(ComponentKind::PCMFloat1D)?
        .as_pcm()
}

fn set_fade(clip: &mut Clip, side: usize, seconds: f64) {
    clip.properties.remove(RAMPS[side]);
    if seconds > 0.0 {
        clip.properties.set(FADES[side], seconds);
    } else {
        clip.properties.remove(FADES[side]);
    }
}

/// `clip` as moving, trimming or fading leaves it, held inside its
/// recording and the timeline. The other operations leave it alone. A
/// drag draws this, so what it shows is what it keeps.
#[must_use]
pub fn shaped(clip: &Clip, pcm: &PCMFloat1D, op: Op) -> Clip {
    let mut out = clip.clone();
    let shown = fades(clip);
    let least = Time::from_samples(1, pcm.sample_rate());
    // Where the whole recording would start and end.
    let whole = clip.start - clip.source_in;
    let last = whole + Time::from_samples(pcm.frames() as i64, pcm.sample_rate());
    match op {
        Op::Move { start, .. } => out.start = start.max(Time::ZERO),
        Op::Start(at) => {
            out.start = at.min(clip.end() - least).max(whole).max(Time::ZERO);
            out.source_in = out.start - whole;
            out.duration = clip.end() - out.start;
        }
        Op::End(at) => out.duration = at.max(clip.start + least).min(last) - clip.start,
        Op::Fades(lengths) => {
            for (side, seconds) in lengths.into_iter().enumerate() {
                if seconds != shown[side] && seconds.is_finite() {
                    set_fade(&mut out, side, seconds.clamp(0.0, clip.duration.seconds()));
                }
            }
        }
        Op::Split(_) | Op::Delete => {}
    }
    // A fade goes with its end of the clip. One that a cut left standing
    // in the recording starts anew at the end that moved.
    let trimmed = [
        out.source_in != clip.source_in,
        out.source_in + out.duration != clip.source_in + clip.duration,
    ];
    for side in 0..2 {
        if trimmed[side] && clip.properties.get(RAMPS[side]).is_some() {
            set_fade(&mut out, side, shown[side]);
        }
    }
    out
}

/// Cuts `clip` at `at` and returns the right half. A cut through a ramp
/// leaves both halves on that same ramp, so no level jumps there.
fn split(clip: &mut Clip, at: Time) -> Option<Clip> {
    if at <= clip.start || at >= clip.end() {
        return None;
    }
    let ends = [clip.source_in, clip.source_in + clip.duration];
    let shown = fades(clip).map(|seconds| seconds.min(clip.duration.seconds()));
    let through = [
        (at - clip.start).seconds() < shown[0],
        (clip.end() - at).seconds() < shown[1],
    ];
    for side in 0..2 {
        if through[side] && clip.properties.get(RAMPS[side]).is_none() {
            clip.properties.set(FADES[side], shown[side]);
            clip.properties.set(RAMPS[side], ends[side]);
        }
    }
    let mut right = clip.clone();
    right.start = at;
    right.source_in = clip.source_in + (at - clip.start);
    right.duration = clip.end() - at;
    clip.duration = at - clip.start;
    if !through[0] {
        set_fade(&mut right, 0, 0.0);
    }
    if !through[1] {
        set_fade(clip, 1, 0.0);
    }
    Some(right)
}

fn new_id(sequence: &mut Sequence) -> u64 {
    let clips = sequence.tracks.iter().flat_map(|track| track.clips());
    let top = clips.map(|clip| clip.id).max().unwrap_or(0);
    sequence.next_id = sequence.next_id.max(top.saturating_add(1));
    sequence.alloc_id()
}

/// `sequence` with `op` done to the clip at `place`, and the clip that
/// is chosen afterwards: the right half of a cut, none once it is gone.
/// `None` when nothing changes or a track is locked.
#[must_use]
pub fn change(
    arena: &Arena,
    sequence: &Sequence,
    place: Place,
    op: Op,
) -> Option<(Sequence, Option<Place>)> {
    let open = |track: usize| {
        let track = sequence.tracks.get(track)?;
        (track.kind == AUDIO && !track.locked).then_some(track)
    };
    let (track, id) = place;
    let row = open(track)?;
    let index = row.clips().iter().position(|clip| clip.id == id)?;
    let old = &row.clips()[index];
    let mut out = sequence.clone();
    if op == Op::Delete {
        out.tracks[track].remove(index);
        return Some((out, None));
    }
    let to = match op {
        Op::Move { track, .. } => track,
        _ => track,
    };
    open(to)?;
    let mut clip = shaped(old, recording(arena, old.source)?, op);
    let right = match op {
        Op::Split(at) => Some(split(&mut clip, at)?),
        _ => None,
    };
    if to == track && clip == *old {
        return None;
    }
    if clip.id == 0 {
        clip.id = new_id(&mut out);
    }
    let mut chosen = (to, clip.id);
    out.tracks[track].remove(index);
    out.tracks[to].insert(clip);
    if let Some(mut right) = right {
        right.id = new_id(&mut out);
        chosen.1 = right.id;
        out.tracks[to].insert(right);
    }
    Some((out, Some(chosen)))
}
