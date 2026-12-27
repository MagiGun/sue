//! Navigation and exposure controls limited to the active skeleton.
//! A joint curve can have a key between two full poses, so the nearest
//! stop is the union of compatible channels, excluding lens and placement.

use super::{Animation, Arena, Ease, Edit, EntityId, Layout, Time, actor, keyframes_on};
use crate::{anim, doc, three};
use sue_model::picture;

/// Pose keys around the current playhead.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Timing {
    /// Nearest earlier pose, including a single keyed joint.
    pub previous: Option<Time>,
    /// Nearest later pose.
    pub next: Option<Time>,
    /// The first curve's interpolation if the playhead is on a pose.
    pub here: Option<Ease>,
    /// The curves have different outgoing interpolation modes.
    pub mixed: bool,
    /// A graph edit keyed only some of the figure channels at this time.
    pub partial: bool,
}

/// Find pose keys without copying or sorting a layer's animation.
#[must_use]
pub fn timing(arena: &Arena, layer: EntityId, time: Time) -> Option<Timing> {
    let entity = arena.get_by_id(layer).ok()?;
    if !keyframes_on(entity) {
        return None;
    }
    let animation = entity.ext::<Animation>()?;
    let layout = Layout::of(actor(arena, layer)?)?;
    let mut result = Timing::default();
    layout.visit(|name| {
        let keys = animation.channel(name)?.keys();
        if keys.is_empty() {
            return None;
        }
        let i = keys.partition_point(|k| k.time < time);
        if let Some(prev) = i.checked_sub(1).map(|i| keys[i].time) {
            result.previous = Some(result.previous.map_or(prev, |t| prev.max(t)));
        }
        let matches = keys.get(i).is_some_and(|k| k.time == time);
        result.partial |= !matches;
        if matches {
            let mode = Ease::of(keys[i].interpolation);
            result.mixed |= *result.here.get_or_insert(mode) != mode;
        }
        if let Some(next) = keys.get(i + usize::from(matches)).map(|k| k.time) {
            result.next = Some(result.next.map_or(next, |t| next.min(t)));
        }
        Some(())
    })?;
    result.partial &= result.here.is_some();
    Some(result)
}

/// A pose edit needs permission on its model, native track and parents,
/// including the camera of a World actor.
#[must_use]
pub fn editable(arena: &Arena, layer: EntityId) -> bool {
    let Some(pic) = picture::picture_of(arena, layer) else {
        return false;
    };
    if arena.get_by_id(pic).ok().is_none_or(picture::is_locked)
        || actor(arena, layer).is_none_or(picture::is_locked)
    {
        return false;
    }
    let sequence = anim::timeline(arena, pic);
    let allowed = |id| {
        three::scene::editable(arena, id)
            && sequence.is_none_or(|sequence| {
                std::iter::once(id)
                    .chain(doc::folders_around(arena, id))
                    .all(|target| {
                        sequence.tracks.iter().all(|row| {
                            !row.locked
                                || (anim::setup::track_layer(row) != Some(target)
                                    && anim::track_folder(row) != Some(target))
                        })
                    })
            })
    };
    allowed(layer) && three::world::owner(arena, layer).is_none_or(allowed)
}

/// Set the outgoing easing of only the figure's pose.
#[must_use]
pub fn set_ease(arena: &Arena, layer: EntityId, time: Time, ease: Ease) -> Option<Edit> {
    if !editable(arena, layer) || timing(arena, layer, time)?.here.is_none() {
        return None;
    }
    let layout = Layout::of(actor(arena, layer)?)?;
    anim::motion::ease_where(arena, layer, &[time], ease, |name| {
        name.starts_with(&layout.stem)
    })
}

/// Remove this pose without deleting camera or World keys. When the
/// last full pose is removed, the model returns to its original pose.
#[must_use]
pub fn remove(arena: &Arena, layer: EntityId, time: Time) -> Option<Edit> {
    let around = timing(arena, layer, time)?;
    if !editable(arena, layer) || around.here.is_none() {
        return None;
    }
    let layout = Layout::of(actor(arena, layer)?)?;
    let mut tracks = anim::motion::graph::Tracks::new(arena, layer);
    layout.visit(|name| {
        tracks.update(name, |data| {
            data.manual.remove(&time);
            data.curve.remove(time).is_some()
        });
        Some(())
    })?;
    Some(tracks.finish(arena, layer, tr!("figure-key-remove")))
}
