//! Shared palette edits can change fills in closed pictures and parked
//! timelines. Check these dependencies when a transaction runs, so a
//! later lock also protects the artwork during palette undo and redo.
use super::{PALETTE, SWATCH, link};
use crate::{
    anim::{self, setup},
    doc,
};
use std::collections::{HashMap, HashSet};
use sue_core::{Arena, CHILD, EntityId, TxnError};
use sue_model::picture;

#[cfg(test)]
mod tests;

pub(super) fn palette(arena: &Arena, id: EntityId) -> Result<(), TxnError> {
    let entity = arena
        .get_by_id(id)
        .ok()
        .filter(|e| e.class() == PALETTE)
        .ok_or_else(|| TxnError::new(tr!("project-color-stale")))?;
    if picture::is_locked(entity) {
        return Err(TxnError::new(tr!("is-locked", name = entity.name())));
    }
    Ok(())
}

/// A swatch must have one unlocked palette owner. Metadata edits and
/// read-only status reports need no scan of the linked artwork.
pub fn writable(arena: &Arena, id: EntityId) -> Result<(), TxnError> {
    let owners = arena.relations().sources(id, CHILD);
    let [owner] = owners.as_slice() else {
        return Err(TxnError::new(tr!("project-color-stale")));
    };
    palette(arena, *owner)?;
    let entity = arena
        .get_by_id(id)
        .ok()
        .filter(|e| e.class() == SWATCH)
        .ok_or_else(|| TxnError::new(tr!("project-color-stale")))?;
    if picture::is_locked(entity) {
        return Err(TxnError::new(tr!("is-locked", name = entity.name())));
    }
    Ok(())
}

/// Per-operation cache for linked fills. Borrowing the arena prevents
/// this index from outliving a change to the project or its locks.
pub struct FillLocks<'a> {
    arena: &'a Arena,
    rows: HashMap<EntityId, HashSet<EntityId>>,
}

impl<'a> FillLocks<'a> {
    #[must_use]
    pub fn new(arena: &'a Arena) -> Self {
        Self {
            arena,
            rows: HashMap::new(),
        }
    }

    /// Include ancestors and every linked take. A blank's placeholder
    /// source does not identify artwork protected by that row.
    #[must_use]
    pub fn locked(&mut self, layer: EntityId) -> bool {
        let arena = self.arena;
        let Some(page) = picture::picture_of(arena, layer) else {
            return true;
        };
        if arena.get_by_id(page).map_or(true, picture::is_locked) {
            return true;
        }
        let blocked = self.rows.entry(page).or_insert_with(|| {
            let mut ids = HashSet::new();
            for entry in setup::timelines(arena, page) {
                let Some(seq) = anim::timeline(arena, entry.aside.unwrap_or(page)) else {
                    continue;
                };
                for row in seq.tracks.iter().filter(|row| row.locked) {
                    ids.extend(setup::track_layer(row));
                    ids.extend(anim::track_folder(row));
                    if setup::is_cel_track(row) {
                        ids.extend(
                            anim::visible_keys(row, seq.rate, 0..u32::MAX)
                                .filter_map(|(_, cel, _)| cel),
                        );
                    }
                }
            }
            ids
        });
        let mut id = layer;
        for _ in 0..=32 {
            if blocked.contains(&id)
                || arena.relations().sources(id, CHILD) != [page]
                || arena.get_by_id(id).map_or(true, picture::is_locked)
            {
                return true;
            }
            match arena.relations().sources(id, doc::MEMBER).as_slice() {
                [] => return false,
                [parent] if doc::is_folder(arena, *parent) => id = *parent,
                _ => return true,
            }
        }
        true
    }
}

// One pass for an entire look. Changes are rejected before touching
// any swatch, including the first unlocked member of a mixed group.
pub(super) fn linked(arena: &Arena, ids: &HashSet<EntityId>) -> Result<(), TxnError> {
    let mut locks = FillLocks::new(arena);
    for (_, fill) in arena.iter() {
        if let Some(id) = link(fill)
            && ids.contains(&id)
            && locks.locked(fill.id())
        {
            let Some(page) = picture::picture_of(arena, fill.id()) else {
                return Err(TxnError::new(tr!("project-color-stale")));
            };
            return Err(TxnError::new(tr!(
                "project-color-locked-use",
                color = arena.get_by_id(id).map_or("", |e| e.name()),
                layer = fill.name(),
                picture = arena.get_by_id(page).map_or("", |e| e.name())
            )));
        }
    }
    Ok(())
}
