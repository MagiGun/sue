//! Keep exposure boundaries when making a lighting variation. Timing belongs
//! to each timeline separately, while drawing pixels are shared across them.

use crate::{
    anim::{self, setup},
    camera, doc,
};
use sue_core::{Arena, EntityId, Time, txn::SetExtension};
use sue_model::{Clip, Sequence};

fn owners(arena: &Arena, page: EntityId) -> impl Iterator<Item = EntityId> {
    setup::timelines(arena, page)
        .into_iter()
        .map(move |entry| entry.aside.unwrap_or(page))
}

pub(super) fn locked(arena: &Arena, page: EntityId, layer: EntityId) -> bool {
    owners(arena, page).any(|owner| {
        anim::timeline(arena, owner).is_some_and(|seq| {
            seq.tracks.iter().any(|t| {
                t.locked
                    && (setup::track_layer(t) == Some(layer)
                        || anim::track_folder(t) == Some(layer))
            })
        })
    })
}

/// Copy intervals only. New clips have a fresh identity and no links or
/// automation from the source. A cel's exposure already comes from its folder.
pub(super) fn expose(
    arena: &Arena,
    page: EntityId,
    model: EntityId,
    light: EntityId,
    mut edit: doc::Edit,
) -> doc::Edit {
    if !setup::standalone_layer(arena, model) {
        return edit;
    }
    for owner in owners(arena, page) {
        let Some(seq) = anim::timeline(arena, owner) else {
            continue;
        };
        let mut track = setup::layer_track(
            &tr!("shade-layer-name"),
            light,
            seq.rate,
            anim::length(arena, owner),
        );
        if let Some(index) = setup::track_of_layer(seq, model) {
            *track.clips_mut() = seq.tracks[index]
                .clips()
                .iter()
                .map(|c| Clip::new(light, c.start, c.duration))
                .collect();
        } else if owner != page {
            // A missing track is always exposed in that timeline.
            continue;
        }
        let mut copy = seq.clone();
        copy.tracks.push(track);
        edit = edit.then(SetExtension::set(owner, copy));
    }
    edit
}

// Track::at uses half-open ranges. Normalize touching, split and overlapping
// holds. A 100,000-frame shot costs only as much as its number of clip edges.
fn intervals(seq: &Sequence, layer: EntityId, end: Time) -> Vec<(Time, Time)> {
    let Some(index) = setup::track_of_layer(seq, layer) else {
        return vec![(Time::ZERO, end)];
    };
    let mut out: Vec<(Time, Time)> = Vec::new();
    for clip in seq.tracks[index].clips() {
        let lo = clip.start.max(Time::ZERO);
        let hi = clip.end().min(end);
        if hi <= lo {
            continue;
        }
        if let Some((_, until)) = out.last_mut()
            && lo <= *until
        {
            *until = (*until).max(hi);
        } else {
            out.push((lo, hi));
        }
    }
    out
}

pub(crate) fn check_bake(
    arena: &Arena,
    page: EntityId,
    base: EntityId,
    light: EntityId,
    flatten: bool,
) -> Result<(), String> {
    for id in [base, light]
        .into_iter()
        .flat_map(|id| std::iter::once(id).chain(doc::folders_around(arena, id)))
    {
        if camera::is_camera(arena, id) || !anim::motion::key_times(arena, id).is_empty() {
            return Err(tr!("shade-bake-motion"));
        }
        if locked(arena, page, id) {
            return Err(tr!("shade-layer-locked"));
        }
    }
    for owner in owners(arena, page) {
        let Some(seq) = anim::timeline(arena, owner) else {
            continue;
        };
        let end = Time::from_frames(i64::from(anim::length(arena, owner)), seq.rate);
        let drawing = intervals(seq, base, end);
        let lights = intervals(seq, light, end);
        // A direct bake keeps the original drawing track, so additional light
        // exposure while its base is off is harmless. A new merged raster has
        // no such track.
        if flatten && drawing != [(Time::ZERO, end)] {
            return Err(tr!("shade-bake-exposure"));
        }
        let mut spans = lights.iter().peekable();
        for (lo, hi) in drawing {
            while spans.peek().is_some_and(|(_, until)| *until <= lo) {
                spans.next();
            }
            if !spans
                .peek()
                .is_some_and(|(start, until)| *start <= lo && hi <= *until)
            {
                return Err(tr!("shade-bake-exposure"));
            }
        }
    }
    Ok(())
}

/// Drop only the standalone tracks of layers actually removed by this bake.
pub(crate) fn remove_tracks(
    arena: &Arena,
    page: EntityId,
    gone: &[EntityId],
    mut edit: doc::Edit,
) -> doc::Edit {
    for owner in owners(arena, page) {
        let Some(seq) = anim::timeline(arena, owner) else {
            continue;
        };
        let removed =
            |t: &sue_model::Track| setup::track_layer(t).is_some_and(|id| gone.contains(&id));
        if seq.tracks.iter().any(removed) {
            let mut copy = seq.clone();
            copy.tracks.retain(|track| !removed(track));
            edit = edit.then(SetExtension::set(owner, copy));
        }
    }
    edit
}
