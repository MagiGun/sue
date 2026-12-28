//! Choose each actor's movement sample once per output frame. This is
//! separate from drawing exposure, lighting, opacity and the camera.
use super::{Lane, Span, sample, setup};
use crate::{anim, doc};
use std::{collections::HashMap, sync::Arc};
use sue_core::{Arena, EntityId, Rate, Time};
use sue_model::{Sequence, picture};

/// The single movement lane needed by an open posing draft. Pointer hits,
/// trails and numeric edits can sample it repeatedly without walking the
/// timeline. History shares the intervals, never a copy of the scene.
#[derive(Clone, Debug, Default, PartialEq)]
pub(in crate::anim) struct Clock(Option<(Rate, Arc<[Span]>)>);

impl Clock {
    pub(in crate::anim) fn read(
        arena: &Arena,
        picture: EntityId,
        layer: EntityId,
    ) -> Result<Self, String> {
        let Some(seq) = anim::timeline(arena, picture) else {
            return Ok(Self::default());
        };
        // A cel can still have a dormant standalone track. Its animation
        // folder supplies the displayed movement in that case.
        let Some(row) =
            anim::track_for_layer(arena, seq, layer).or_else(|| setup::track_of_layer(seq, layer))
        else {
            return Ok(Self::default());
        };
        let track = &seq.tracks[row];
        if track.properties.get(Lane::Motion.key()).is_none()
            || super::owner(arena, picture, track).is_none()
        {
            return Ok(Self::default());
        }
        let spans = super::spans(track, Lane::Motion).ok_or_else(|| tr!("actor-timing-unknown"))?;
        Ok(Self(Some((seq.rate, spans.into()))))
    }

    pub(in crate::anim) fn frame(&self, frame: u32) -> u32 {
        let Some((rate, spans)) = &self.0 else {
            return frame;
        };
        let index = spans.partition_point(|span| span.end <= frame);
        spans
            .get(index)
            .map_or(frame, |span| span.sample(*rate, frame))
    }

    pub(in crate::anim) fn at(&self, time: Time) -> Time {
        let Some((rate, _)) = &self.0 else {
            return time;
        };
        let Ok(frame) = u32::try_from(anim::frame_index(time, *rate)) else {
            return time;
        };
        let tick = self.frame(frame);
        if tick == frame {
            time
        } else {
            Time::from_frames(i64::from(tick), *rate)
        }
    }
}

#[derive(Default)]
pub(in crate::anim) struct Samples {
    // An entry exists only on a held frame, and only on a timed row.
    held: HashMap<EntityId, Time>,
    folders: bool,
}
impl Samples {
    pub(in crate::anim) fn new(arena: &Arena, seq: &Sequence, frame: u32) -> Self {
        let mut out = Self::default();
        for track in &seq.tracks {
            if track.properties.get(Lane::Motion.key()).is_none() {
                continue;
            }
            let at = sample(track, Lane::Motion, seq.rate, frame);
            if at == frame {
                continue;
            }
            let id = match track.kind.as_str() {
                anim::CELS => {
                    let Some(folder) =
                        anim::track_folder(track).filter(|&f| anim::is_animation_folder(arena, f))
                    else {
                        continue;
                    };
                    out.folders = true;
                    folder
                }
                setup::LAYER => {
                    let Some(layer) =
                        setup::track_layer(track).filter(|&l| setup::standalone_layer(arena, l))
                    else {
                        continue;
                    };
                    if crate::three::world::is_world(arena, layer)
                        || crate::camera::is_camera(arena, layer)
                    {
                        continue;
                    }
                    layer
                }
                _ => continue,
            };
            out.held
                .insert(id, Time::from_frames(i64::from(at), seq.rate));
        }
        out
    }
    pub(in crate::anim) fn at(&self, arena: &Arena, layer: EntityId, source: Time) -> Time {
        if self.held.is_empty() {
            return source;
        }
        if let Some(&time) = self.held.get(&layer) {
            return time;
        }
        if self.folders {
            for id in doc::folders_around(arena, layer) {
                if anim::is_animation_folder(arena, id) {
                    return self.held.get(&id).copied().unwrap_or(source);
                }
            }
        }
        source
    }
}

/// Sampling time for movement controls on the current take. Raw keys,
/// effects, fades and camera controls always use the original time.
#[must_use]
pub fn movement_time(arena: &Arena, layer: EntityId, time: Time) -> Time {
    let Some(seq) =
        picture::picture_of(arena, layer).and_then(|picture| anim::timeline(arena, picture))
    else {
        return time;
    };
    let Ok(frame) = u32::try_from(anim::frame_index(time, seq.rate)) else {
        return time;
    };
    Samples::new(arena, seq, frame).at(arena, layer, time)
}
