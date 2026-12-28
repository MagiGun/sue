//! Walk live drawings without changing ordinary Previous/Next Cel,
//! which intentionally visit blank and named, unfilled timings too.

use sue_core::Arena;
use sue_model::picture;
use sue_wm::{AppletContext, Call, Command, Facts, Flags, ItemState};

use super::when;
use crate::{anim, studio::SuePaint, three::world};

#[cfg(test)]
mod tests;

const PREVIOUS: &str = "anim.cel.prev_drawing";
const NEXT: &str = "anim.cel.next_drawing";

pub(super) const COMMANDS: &[Command<SuePaint>] = &[
    Command::new(PREVIOUS, "select-previous-assigned-drawing", "anim", step)
        .icon("chevron-left")
        .state(available)
        .with(Flags::RECORDABLE),
    Command::new(NEXT, "select-next-assigned-drawing", "anim", step)
        .icon("chevron-right")
        .state(available)
        .with(Flags::RECORDABLE),
];

fn available(paint: &SuePaint, facts: &Facts<'_>, call: Call<'_>) -> ItemState {
    when(destination(paint, facts.arena, call.name).is_some())
}

fn step(paint: &mut SuePaint, cx: &mut AppletContext<'_>, call: Call<'_>) {
    let arena = &cx.world.arena;
    if let Some((track, frame)) = destination(paint, arena, call.name) {
        paint.clear_cel_lock();
        paint.pick_timing(arena, track, frame, false);
    }
}

// A hold is a single stop in either direction. Use cel_at for the
// effective key when two clips have the same start. An out-of-range key
// must never wrap the playhead to a different drawing.
fn destination(paint: &SuePaint, arena: &Arena, command: &str) -> Option<(usize, u32)> {
    let doc = paint.doc()?;
    let sequence = anim::timeline(arena, doc.picture)?;
    let row = sequence
        .tracks
        .get(doc.track)
        .filter(|row| row.kind == anim::CELS)?;
    if paint.world_stroke_active()
        || (!paint.timeline_on
            && anim::track_folder(row)
                .and_then(|id| world::owner(arena, id))
                .is_some())
    {
        return None;
    }
    let rate = sequence.rate;
    let clips = row.clips();
    let end =
        clips.partition_point(|clip| anim::frame_index(clip.start, rate) <= i64::from(doc.frame));
    let current = anim::cel_at(row, rate, doc.frame);
    let length = anim::length(arena, doc.picture);
    let drawing = |clip: &sue_model::Clip| {
        let frame = u32::try_from(anim::frame_index(clip.start, rate)).ok()?;
        let cel = anim::cel_at(row, rate, frame)?;
        (frame < length
            && frame != doc.frame
            && Some(cel) != current
            && picture::picture_of(arena, cel) == Some(doc.picture)
            && anim::may_show(arena, sequence, doc.track, cel)
            && !anim::is_animation_folder(arena, cel))
        .then_some((doc.track, frame))
    };
    if command == PREVIOUS {
        clips[..end.saturating_sub(1)]
            .iter()
            .rev()
            .find_map(drawing)
    } else {
        clips[end..].iter().find_map(drawing)
    }
}
