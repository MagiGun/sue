//! The notes of a copy that came back, brought into the project.

use sha2::{Digest, Sha256};
use sue_core::txn::{ReplaceComponent, SetProperty, SpawnEntity};
use sue_core::{Arena, EntityId, OrderKey, RasterTile2D, Relation, StringBuffer, Value};
use sue_model::{comments, picture};

use super::{
    DONE_TURNS, Edit, NOTE, REMOVED, SHEET, SHEET_WAS, SIZE, TEXT_WAS, cut, despawn, drawn_on,
    joined, remember, removed, sheet_of, sheet_stamp, spread, stamp, text_of, turns,
};

/// What came in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Merged {
    /// Notes the project did not have.
    pub new: usize,
    /// Notes it had that say or show something else now, or are gone.
    pub changed: usize,
}

/// How two states of the same thing stand to each other.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Newer {
    Same,
    Ours,
    Theirs,
    /// Both sides changed it.
    Parted,
}

/// Which of two states is the newer one, from what each side remembers of
/// its own former states.
fn newer(ours: (&str, &str), theirs: (&str, &str)) -> Newer {
    let blank = stamp(b"");
    let ((now, was), (their_now, their_was)) = (ours, theirs);
    if now == their_now {
        return Newer::Same;
    }
    let knows = |was: &str, state: &str| was.split_whitespace().any(|known| known == state);
    let length = |was: &str| was.split_whitespace().count();
    match (knows(was, their_now), knows(their_was, now)) {
        (true, true) if length(their_was) > length(was) => Newer::Theirs,
        (true, _) => Newer::Ours,
        (false, true) => Newer::Theirs,
        // Something never written is older than anything.
        _ if now == blank => Newer::Theirs,
        _ if their_now == blank => Newer::Ours,
        _ => Newer::Parted,
    }
}

/// The edit that brings the notes of `from`, a copy made for review, into
/// `arena`, by their ids: notes and answers not here yet are added, one
/// changed there is changed here, and one changed on both sides keeps
/// both. Done twice, the second one changes nothing. `None` when `from`
/// has no picture of `arena`.
#[must_use]
pub fn merge(arena: &Arena, from: &Arena) -> Option<(Edit, Merged)> {
    let pictures: Vec<EntityId> = from
        .iter()
        .filter(|(_, entity)| picture::is_picture(entity))
        .map(|(_, entity)| entity.id())
        .filter(|id| arena.get_by_id(*id).is_ok_and(picture::is_picture))
        .collect();
    if pictures.is_empty() {
        return None;
    }
    let mut edit = Edit::new(tr!("review-notes-in"));
    let mut merged = Merged::default();
    for picture in pictures {
        let known = arena.relations().targets(picture, NOTE);
        let mut gone = removed(arena, picture);
        let before = gone.len();
        for id in removed(from, picture) {
            if gone.contains(&id) {
                continue;
            }
            gone.push(id);
            if known.contains(&id) {
                edit = despawn(arena, id, edit);
                merged.changed += 1;
            }
        }
        if gone.len() > before {
            edit = edit.then(SetProperty::new(
                picture,
                REMOVED,
                Value::Text(joined(&gone)),
            ));
        }
        let mut order = arena.relations().next_order(picture, NOTE);
        for id in from.relations().targets(picture, NOTE) {
            if gone.contains(&id) {
                continue;
            }
            if known.contains(&id) {
                let steps = edit.len();
                edit = changes(arena, from, id, edit);
                merged.changed += usize::from(edit.len() > steps);
            } else if arena.get_by_id(id).is_err()
                && let Some(added) = whole(from, picture, id, &order)
            {
                edit = added.into_iter().fold(edit, Edit::then);
                order = OrderKey::between(Some(&order), None);
                merged.new += 1;
            }
        }
    }
    Some((edit, merged))
}

/// The steps that put note `id` of `from` on `picture` as it is there.
fn whole(
    from: &Arena,
    picture: EntityId,
    id: EntityId,
    order: &OrderKey,
) -> Option<Vec<SpawnEntity>> {
    let mut steps = vec![
        SpawnEntity::new(from.get_by_id(id).ok()?.clone())
            .with_relation(Relation::new(picture, NOTE, id).ordered(order.clone())),
    ];
    let replies = from.relations().targets(id, comments::REPLY);
    let orders = OrderKey::sequence(None, replies.len());
    for (reply, order) in replies.into_iter().zip(orders) {
        steps.push(
            SpawnEntity::new(from.get_by_id(reply).ok()?.clone())
                .with_relation(Relation::new(id, comments::REPLY, reply).ordered(order)),
        );
    }
    if let Some(sheet) = sheet_of(from, id) {
        steps.push(
            SpawnEntity::new(from.get_by_id(sheet).ok()?.clone())
                .with_relation(Relation::new(id, SHEET, sheet)),
        );
    }
    Some(steps)
}

/// `edit` followed by what the note `id`, on both sides, takes from
/// `from`.
fn changes(arena: &Arena, from: &Arena, id: EntityId, mut edit: Edit) -> Edit {
    let (Some(ours), Some(theirs)) = (comments::thread(arena, id), comments::thread(from, id))
    else {
        return edit;
    };
    let mut order = arena.relations().next_order(id, comments::REPLY);
    let mut answer = |edit: Edit, entity: sue_core::Entity| {
        let reply = entity.id();
        let relation = Relation::new(id, comments::REPLY, reply).ordered(order.clone());
        order = OrderKey::between(Some(&order), None);
        edit.then(SpawnEntity::new(entity).with_relation(relation))
    };

    // The words.
    let (our_stamp, their_stamp) = (
        stamp(ours.first.text.as_bytes()),
        stamp(theirs.first.text.as_bytes()),
    );
    let (our_was, their_was) = (text_of(arena, id, TEXT_WAS), text_of(from, id, TEXT_WAS));
    match newer((&our_stamp, &our_was), (&their_stamp, &their_was)) {
        Newer::Same | Newer::Ours => {}
        Newer::Theirs => {
            let was = remember(arena, id, TEXT_WAS, &format!("{their_was} {our_stamp}"));
            edit = edit
                .then(SetProperty::new(id, TEXT_WAS, Value::Text(was)))
                .then(ReplaceComponent::new(
                    id,
                    StringBuffer::from(theirs.first.text.clone()),
                    tr!("review-edit-note"),
                ));
        }
        Newer::Parted => {
            // Ours stays, theirs is said under it. Its id comes from what
            // it says, so it is only ever added once.
            let was = remember(arena, id, TEXT_WAS, &format!("{their_was} {their_stamp}"));
            edit = edit.then(SetProperty::new(id, TEXT_WAS, Value::Text(was)));
            let said = parted_id(id, theirs.first.text.as_bytes());
            if arena.get_by_id(said).is_err() && !theirs.first.text.is_empty() {
                let mut entity =
                    comments::comment(&theirs.first.author, &theirs.first.date, &theirs.first.text)
                        .with_id(said);
                entity.set_name(tr!("review-reply"));
                edit = answer(edit, entity);
            }
        }
    }

    // The answers.
    for reply in &theirs.replies {
        if arena.get_by_id(reply.id).is_err()
            && let Ok(entity) = from.get_by_id(reply.id)
        {
            edit = answer(edit, entity.clone());
        }
    }

    // Done: whoever changed it more often had the last word.
    if turns(from, id) > turns(arena, id) {
        edit = edit
            .then(SetProperty::new(id, comments::RESOLVED, theirs.resolved))
            .then(SetProperty::new(id, DONE_TURNS, turns(from, id)));
    }

    drawing(arena, from, id, edit)
}

/// The id of what the other side says in a note both changed.
fn parted_id(note: EntityId, text: &[u8]) -> EntityId {
    let mut digest = Sha256::new();
    digest.update(note.to_bytes());
    digest.update(text);
    let mut bytes = [0; 16];
    bytes.copy_from_slice(&digest.finalize()[..16]);
    EntityId::from_bytes(bytes)
}

/// `edit` followed by what the drawing of note `id` takes from `from`.
fn drawing(arena: &Arena, from: &Arena, id: EntityId, edit: Edit) -> Edit {
    let (our_stamp, their_stamp) = (sheet_stamp(arena, id), sheet_stamp(from, id));
    let (our_was, their_was) = (text_of(arena, id, SHEET_WAS), text_of(from, id, SHEET_WAS));
    let known = |stamps: String| {
        SetProperty::new(
            id,
            SHEET_WAS,
            Value::Text(remember(arena, id, SHEET_WAS, &stamps)),
        )
    };
    let (our_sheet, their_sheet) = (sheet_of(arena, id), sheet_of(from, id));
    match newer((&our_stamp, &our_was), (&their_stamp, &their_was)) {
        Newer::Same | Newer::Ours => edit,
        Newer::Theirs => {
            let edit = edit.then(known(format!("{their_was} {our_stamp}")));
            let theirs = their_sheet.and_then(|sheet| from.get_by_id(sheet).ok());
            match (our_sheet, theirs) {
                (Some(ours), Some(theirs)) => {
                    let Some(raster) = crate::doc::raster(from, theirs.id()) else {
                        return edit;
                    };
                    let mut edit = edit.then(ReplaceComponent::new(
                        ours,
                        raster.clone(),
                        tr!("review-draw"),
                    ));
                    for key in [picture::X, picture::Y, SIZE] {
                        edit = edit.then(match theirs.property(key) {
                            Some(value) => SetProperty::new(ours, key, value.clone()),
                            None => SetProperty::remove(ours, key),
                        });
                    }
                    edit
                }
                (None, Some(theirs)) if arena.get_by_id(theirs.id()).is_err() => edit.then(
                    SpawnEntity::new(theirs.clone()).with_relation(Relation::new(
                        id,
                        SHEET,
                        theirs.id(),
                    )),
                ),
                (Some(ours), None) => edit.then(sue_core::txn::DespawnEntity::new(ours)),
                _ => edit,
            }
        }
        Newer::Parted => {
            let edit = edit.then(known(format!("{their_was} {our_stamp} {their_stamp}")));
            let (Some(ours), Some(theirs)) = (our_sheet, their_sheet) else {
                return edit;
            };
            let Some((both, [x, y], size)) = laid_over(arena, ours, from, theirs) else {
                return edit;
            };
            edit.then(ReplaceComponent::new(ours, both, tr!("review-draw")))
                .then(SetProperty::new(ours, picture::X, x))
                .then(SetProperty::new(ours, picture::Y, y))
                .then(SetProperty::new(
                    ours,
                    SIZE,
                    Value::Text(format!("{} {}", size[0], size[1])),
                ))
        }
    }
}

/// Two drawings of one note on one sheet, theirs over ours, on the canvas
/// ours was drawn on.
fn laid_over(
    arena: &Arena,
    ours: EntityId,
    from: &Arena,
    theirs: EntityId,
) -> Option<(RasterTile2D, [i64; 2], [u32; 2])> {
    let size = drawn_on(arena.get_by_id(ours).ok()?)?;
    let mut below = spread(arena, ours, size)?;
    let above = spread(from, theirs, size)?;
    let under = below.bytes_mut()?;
    let over = above.bytes()?.as_chunks::<4>().0;
    for (under, over) in under.as_chunks_mut::<4>().0.iter_mut().zip(over) {
        let alpha = f32::from(over[3]) / 255.0;
        if alpha <= 0.0 {
            continue;
        }
        let rest = f32::from(under[3]) / 255.0 * (1.0 - alpha);
        let sum = alpha + rest;
        for channel in 0..3 {
            let mixed = f32::from(over[channel]) * alpha + f32::from(under[channel]) * rest;
            under[channel] = (mixed / sum).round() as u8;
        }
        under[3] = (sum * 255.0).round() as u8;
    }
    let (cut, at) = cut(&below)?;
    Some((cut, at, size))
}
