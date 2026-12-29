//! Change frame rate without changing the drawing on a numbered frame.
//! Layer and camera channels share one Animation, including manual arms.

use super::{Arena, Edit, EntityId, Rate, Time, graph};
use crate::anim::frame_index;
use sue_model::{Animation, Interpolation};

// Preserve exact frame boundaries first, then interpolate a sub-frame
// within the two rounded boundaries. This avoids drift on repeated edits.
fn remap(time: Time, old: Rate, new: Rate) -> Time {
    if old == new {
        return time;
    }
    let frame = frame_index(time, old);
    let base = Time::from_frames(frame, old);
    let to = Time::from_frames(frame, new);
    if base == time {
        return to;
    }
    let next = frame.saturating_add(1);
    let width = i128::from(Time::from_frames(next, old).flicks()) - i128::from(base.flicks());
    let span = i128::from(Time::from_frames(next, new).flicks()) - i128::from(to.flicks());
    if width <= 0 || span <= 0 {
        return to;
    }
    let offset = (i128::from(time.flicks()) - i128::from(base.flicks())).clamp(0, width);
    // Subframe edges must stay strictly between the two frame samples.
    // Only a one-flick target frame has no interior position available.
    let first = i128::from(offset > 0 && span > 1);
    let dt = ((offset * span + width / 2) / width).clamp(first, span - 1);
    Time(to.flicks().saturating_add(dt as i64))
}

/// Keep trimmed visual clips on the same frames as their motion keys.
/// A single full-length layer or camera still covers the whole shot.
/// Audio and other studios' tracks stay on their own time bases.
pub(in crate::anim) fn retime_visual_clips(
    sequence: &mut sue_model::Sequence,
    old: Rate,
    previous: u32,
    length: u32,
) {
    use crate::anim::setup::{CAMERA, LAYER};

    let new = sequence.rate;
    let old_end = Time::from_frames(i64::from(previous), old);
    let new_end = Time::from_frames(i64::from(length), new);
    for track in &mut sequence.tracks {
        if track.kind != LAYER && track.kind != CAMERA {
            continue;
        }
        if let [clip] = track.clips_mut().as_mut_slice()
            && clip.start == Time::ZERO
            && clip.end() == old_end
        {
            clip.duration = new_end;
        } else if old != new {
            for clip in track.clips_mut() {
                let end = remap(clip.end(), old, new);
                clip.start = remap(clip.start, old, new);
                clip.duration = end - clip.start;
            }
        }
        if old == new {
            continue;
        }
        for transition in &mut track.transitions {
            let end = remap(transition.end(), old, new);
            transition.start = remap(transition.start, old, new);
            transition.duration = end - transition.start;
        }
    }
}

fn change(channel: &mut graph::Channel, old: Rate, new: Rate, end: Time) -> bool {
    let keys = channel.curve.keys();
    if keys.is_empty() || (old == new && keys.last().is_some_and(|key| key.time < end)) {
        return false;
    }
    let mut moved = graph::Channel::default();
    for (index, key) in keys.iter().enumerate() {
        if key.time >= end {
            break;
        }
        let mut shifted = *key;
        shifted.time = remap(key.time, old, new);
        moved.manual.remove(&shifted.time);
        if channel.manual.contains(&key.time)
            && let Some(next) = keys.get(index + 1).filter(|next| next.time < end)
            && let Interpolation::Bezier {
                ref mut out,
                ref mut incoming,
            } = shifted.interpolation
        {
            let dt = remap(next.time, old, new) - shifted.time;
            let old_dt = next.time - key.time;
            if dt > Time::ZERO && old_dt > Time::ZERO {
                let scale = dt.seconds() / old_dt.seconds();
                out[0] *= scale;
                incoming[0] *= scale;
                moved.manual.insert(shifted.time);
            }
        }
        moved.curve.insert(shifted);
    }
    if moved.curve == channel.curve && moved.manual == channel.manual {
        return false;
    }
    *channel = moved;
    true
}

pub(in crate::anim) fn retime_layer(
    arena: &Arena,
    layer: EntityId,
    old: Rate,
    new: Rate,
    length: u32,
) -> Option<Edit> {
    arena.get_by_id(layer).ok()?.ext::<Animation>()?;
    let end = Time::from_frames(i64::from(length), old);
    let mut tracks = graph::Tracks::new(arena, layer);
    let mut any = false;
    for name in tracks.names() {
        any |= tracks.update(&name, |channel| change(channel, old, new, end));
    }
    any.then(|| tracks.finish(arena, layer, tr!("edit-timeline")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_index_matches_rounded_boundaries_and_keeps_subframes() {
        for rate in [
            Rate::new(13, 1),
            Rate::new(23, 1),
            Rate::new(24000, 1001),
            Rate::new(12, 1),
            Rate::new(60000, 1001),
        ] {
            let target = Rate::new(17, 1);
            for frame in -50..2048 {
                let start = Time::from_frames(frame, rate);
                assert_eq!(frame_index(start, rate), frame);
                assert_eq!(frame_index(Time(start.0 - 1), rate), frame - 1);
                assert_eq!(frame_index(Time(start.0 + 1), rate), frame);
                assert_eq!(remap(start, rate, target), Time::from_frames(frame, target));
                assert_eq!(
                    frame_index(remap(Time(start.0 - 1), rate, target), target),
                    frame - 1
                );
            }
        }
    }
}
