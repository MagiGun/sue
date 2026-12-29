//! An existing exposure track is already a complete drawing plane.
//! Link its root without converting, copying, retiming or reparenting it.
use super::{Arena, CHILD, Entity, EntityId, Relation, SpawnEntity, cels, doc};
use crate::anim::{self, setup};
use std::collections::HashSet;
use sue_core::{ReversibleTransaction, Time, TxnError, Value};
use sue_model::{Sequence, Track};

#[cfg(test)]
mod tests;

// A camera placed inside a selected animation folder would itself
// become a cel. Land immediately above the outer track in its group.
pub(super) fn land_camera(
    arena: &Arena,
    picture: EntityId,
    below: Option<EntityId>,
    camera: Entity,
) -> SpawnEntity {
    let Some(folder) =
        anim::outside_animation(arena, below).filter(|&id| anim::is_animation_folder(arena, id))
    else {
        return doc::landed(arena, picture, below, camera);
    };
    let order = doc::key_above(arena, picture, Some(folder));
    let id = camera.id();
    let spawn =
        SpawnEntity::new(camera).with_relation(Relation::new(picture, CHILD, id).ordered(order));
    if let Some(parent) = doc::folder_of(arena, folder) {
        spawn.with_relation(Relation::new(parent, doc::MEMBER, id))
    } else {
        spawn
    }
}

// There must be a single authority for both the preview and the brush.
pub(super) fn row(sequence: &Sequence, folder: EntityId) -> Option<&Track> {
    let mut rows = sequence
        .tracks
        .iter()
        .filter(|track| anim::track_folder(track) == Some(folder));
    let track = rows.next()?;
    (track.kind == anim::CELS
        && rows.next().is_none()
        && track.properties.get(setup::TRACK_LAYER).is_none())
    .then_some(track)
}

fn take(
    arena: &Arena,
    owner: EntityId,
    picture: EntityId,
    folder: EntityId,
    children: &HashSet<EntityId>,
) -> bool {
    let Some(sequence) = anim::timeline(arena, owner) else {
        return false;
    };
    let Some(track) = row(sequence, folder) else {
        return false;
    };
    if track.locked
        || sequence.tracks.iter().any(|other| {
            setup::track_layer(other) == Some(folder)
                || (other.kind == anim::CELS
                    && anim::track_folder(other) != Some(folder)
                    && other
                        .clips()
                        .iter()
                        .any(|clip| children.contains(&clip.source)))
        })
    {
        return false;
    }
    let length = anim::length(arena, owner);
    let mut previous = None;
    let mut drawn = false;
    for clip in track.clips() {
        let frame = anim::frame_index(clip.start, sequence.rate);
        if frame < 0
            || frame >= i64::from(length)
            || clip.start != Time::from_frames(frame, sequence.rate)
            || previous.is_some_and(|last| frame <= last)
        {
            return false;
        }
        previous = Some(frame);
        let blank = clip.properties.get(anim::BLANK).and_then(Value::as_bool) == Some(true);
        if !(children.contains(&clip.source) || blank && clip.source == picture) {
            return false;
        }
        drawn |= !blank;
    }
    // A dormant take can legitimately expose this folder as all blanks.
    drawn || owner != picture
}

pub(super) fn candidate(arena: &Arena, picture: EntityId, folder: EntityId) -> bool {
    if crate::camera::is_camera(arena, folder)
        || !anim::color_pins::editable(arena, picture, folder)
    {
        return false;
    }
    let children: HashSet<_> = arena
        .relations()
        .targets(folder, doc::MEMBER)
        .into_iter()
        .collect();
    if children.is_empty()
        || !children
            .iter()
            .all(|&id| cels::drawing(arena, picture, folder, id))
        || !take(arena, picture, picture, folder, &children)
    {
        return false;
    }
    // The same camera link also exists while another take is active.
    arena
        .relations()
        .targets(picture, setup::OTHER_TIMELINE)
        .into_iter()
        .all(|owner| {
            arena.relations().sources(owner, setup::OTHER_TIMELINE) == [picture]
                && arena
                    .get_by_id(owner)
                    .is_ok_and(|e| e.class() == setup::TIMELINE_CLASS)
                && take(arena, owner, picture, folder, &children)
        })
}

// A pending edit may outlive the folder contents that were inspected.
// Recheck at application, before creating the sole camera relation.
pub(super) struct Check {
    pub picture: EntityId,
    pub world: EntityId,
    pub folder: EntityId,
}

impl ReversibleTransaction<Arena> for Check {
    fn label(&self) -> String {
        tr!("world-model-attach")
    }

    fn apply(&mut self, arena: &mut Arena) -> Result<(), TxnError> {
        if !anim::is_animation_folder(arena, self.folder)
            || !super::can_attach(arena, self.picture, self.world, self.folder)
        {
            return Err(TxnError::new(tr!("world-track-source")));
        }
        Ok(())
    }

    fn revert(&mut self, _: &mut Arena) -> Result<(), TxnError> {
        Ok(())
    }
}
