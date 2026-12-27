//! The function of an actual drawing in a shot. This travels with the
//! cel across retimes, repeated exposures and takes. A frame note or an
//! in-between request can coexist with it on the same row.

use sue_core::txn::SetProperty;
use sue_core::{Arena, Entity, EntityId, Value};
use sue_model::Sequence;
use sue_model::picture::{is_locked, picture_of};

use crate::anim::{self, Edit};

/// The role of the drawing, stored on its layer or top-level cel folder.
pub const PROPERTY: &str = "anim.cel.role";

/// A key drawing, a breakdown of the motion, or an in-between.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// A principal pose in the action.
    Key,
    /// An important transition between two poses.
    Breakdown,
    /// A drawing filling the spacing between poses.
    Between,
}

impl Role {
    /// Mark choices available in the editor and local API.
    pub const ALL: [Self; 3] = [Self::Key, Self::Breakdown, Self::Between];

    /// Language-independent value for the project and the command name.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Key => "key",
            Self::Breakdown => "breakdown",
            Self::Between => "between",
        }
    }

    /// Unrecognized values have no visible mark.
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|role| role.name() == name)
    }

    /// Reads a drawing without touching the timeline or traversing the stack.
    #[must_use]
    pub fn of(entity: &Entity) -> Option<Self> {
        entity
            .property(PROPERTY)
            .and_then(Value::as_str)
            .and_then(Self::parse)
    }
}

/// The editable drawing at this exposure. A blank or a planned cel has
/// no artwork to mark. A folder cel is marked on the folder itself.
#[must_use]
pub fn target(arena: &Arena, picture: EntityId, track: usize, frame: u32) -> Option<&Entity> {
    let sequence = anim::timeline(arena, picture)?;
    let row = sequence.tracks.get(track)?;
    let folder = anim::track_folder(row)?;
    let id = anim::cel_at(row, sequence.rate, frame)?;
    let cel = arena.get_by_id(id).ok()?;
    (row.kind == anim::CELS
        && anim::cel_folder(arena, id) == Some(folder)
        && picture_of(arena, id) == Some(picture)
        && anim::editing::range::editable(arena, row)
        && !is_locked(cel))
    .then_some(cel)
}

/// Set or clear a role without changing layer names, timing or track marks.
#[must_use]
pub fn mark(
    arena: &Arena,
    picture: EntityId,
    track: usize,
    frame: u32,
    role: Option<Role>,
) -> Option<Edit> {
    let cel = target(arena, picture, track, frame)?;
    if Role::of(cel) == role {
        return None;
    }
    let property = match role {
        Some(role) => SetProperty::new(cel.id(), PROPERTY, role.name()),
        None => SetProperty::remove(cel.id(), PROPERTY),
    };
    Some(Edit::new(tr!("cel-drawing-role")).then(property))
}

/// The previous or next distinct key pose on this track. Skip blank
/// assignments and the complete current exposure, including its hold.
#[must_use]
pub fn jump(
    arena: &Arena,
    sequence: &Sequence,
    track: usize,
    frame: u32,
    back: bool,
) -> Option<u32> {
    let row = sequence
        .tracks
        .get(track)
        .filter(|row| row.kind == anim::CELS)?;
    let folder = anim::track_folder(row)?;
    let current = anim::cel_at(row, sequence.rate, frame);
    let clips = row.clips();
    let end = clips.partition_point(|clip| anim::key_frame(clip, sequence.rate) <= frame);
    let find = |clip: &sue_model::Clip| {
        let id = anim::key_cel(clip)?;
        (Some(id) != current
            && Role::of(arena.get_by_id(id).ok()?) == Some(Role::Key)
            && anim::cel_folder(arena, id) == Some(folder))
        .then(|| anim::key_frame(clip, sequence.rate))
    };
    if back {
        clips[..end].iter().rev().find_map(find)
    } else {
        clips[end..].iter().find_map(find)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc::{NewPicture, create};
    use sue_core::{ReversibleTransaction, UndoStack};

    #[test]
    fn drawing_roles_skip_holds_and_change_independently_of_exposure_notes() {
        let mut arena = Arena::new();
        let (mut made, picture) = create(&NewPicture {
            width: 8,
            height: 8,
            ..NewPicture::default()
        })
        .unwrap();
        made.apply(&mut arena).unwrap();
        anim::new_timeline(&arena, picture, 10, 16)
            .apply(&mut arena)
            .unwrap();
        let folder =
            anim::track_folder(&anim::timeline(&arena, picture).unwrap().tracks[0]).unwrap();
        let mut history = UndoStack::new();
        for (frame, role) in [
            (1, Role::Key),
            (4, Role::Breakdown),
            (6, Role::Between),
            (9, Role::Key),
        ] {
            let (edit, _) = anim::new_cel(&arena, picture, folder, frame).unwrap();
            history.apply(&mut arena, edit).unwrap();
            let edit = mark(&arena, picture, 0, frame + 1, Some(role)).unwrap();
            history.apply(&mut arena, edit).unwrap();
            assert!(mark(&arena, picture, 0, frame, Some(role)).is_none());
        }
        let seq = anim::timeline(&arena, picture).unwrap();
        assert_eq!(jump(&arena, seq, 0, 3, true), None);
        assert_eq!(jump(&arena, seq, 0, 3, false), Some(9));
        assert_eq!(jump(&arena, seq, 0, 6, true), Some(1));
        assert_eq!(jump(&arena, seq, 0, 11, true), Some(1));
        assert_eq!(jump(&arena, seq, 0, 11, false), None);
        let seq = anim::editing::with_track_label(
            seq,
            0,
            4,
            Some(anim::editing::TrackLabel::ReverseSheet),
        );
        sue_core::txn::SetExtension::set(picture, seq.clone())
            .apply(&mut arena)
            .unwrap();
        let edit = mark(&arena, picture, 0, 5, None).unwrap();
        history.apply(&mut arena, edit).unwrap();
        assert_eq!(anim::timeline(&arena, picture), Some(&seq));
        assert_eq!(Role::of(target(&arena, picture, 0, 4).unwrap()), None);
        history.undo(&mut arena).unwrap();
        assert_eq!(
            Role::of(target(&arena, picture, 0, 4).unwrap()),
            Some(Role::Breakdown)
        );
        history.redo(&mut arena).unwrap();
        assert!(mark(&arena, picture, 0, 0, Some(Role::Key)).is_none());
        assert!(mark(&arena, picture, 1, 0, Some(Role::Key)).is_none());
    }
}
