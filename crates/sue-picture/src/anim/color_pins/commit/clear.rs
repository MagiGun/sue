//! An explicit cleanup of a pin's generated layers. Removing a mark or
//! changing a prediction never requests this operation.

use super::{Region, TAG, Targets, owner};
use crate::anim::{
    self,
    color_pins::{Pin, Pins, Review},
};
use crate::doc::{self, Edit, swatches};
use std::collections::{HashMap, HashSet};
use sue_core::{
    Arena, CHILD, ComponentData, ComponentKind, EntityId, OrderKey, ReversibleTransaction,
    TxnError, Value,
};
use sue_model::{Sequence, picture};

#[cfg(test)]
mod tests;

impl Review {
    /// Clear the selected saved pin's original fills on these distinct
    /// drawings. The count is suitable for confirmation. A hold counts
    /// once and all exposures of that drawing share the result. Drawing
    /// identities are ready at construction, independently of tracking.
    /// No marks, folders, assignment keys or palette entries are removed.
    ///
    /// # Errors
    /// Returns an error for a stale review, an unknown pin, no matching
    /// layers, or any ambiguous, edited, locked or shared target.
    pub fn clear_generated_fills(&self, arena: &Arena, pin: u32) -> Result<(Edit, usize), String> {
        if self.failure().is_some() || arena.revision() != self.revision {
            return Err(tr!("color-pins-changed"));
        }
        let pin = self
            .pins
            .get(pin)
            .ok_or_else(|| tr!("color-pins-invalid"))?;
        let plan = Plan {
            page: self.picture,
            folder: self.folder,
            pin: pin.clone(),
            drawings: self
                .drawings
                .iter()
                .map(|drawing| (drawing.frame, drawing.ink))
                .collect(),
        };
        let targets = plan
            .checked(arena)
            .ok_or_else(|| tr!("color-pins-clear-unsafe"))?;
        if targets.is_empty() {
            return Err(tr!("color-pins-clear-empty"));
        }
        let count = targets.len();
        let layers = targets.iter().map(|entry| entry.layer).collect::<Vec<_>>();
        // The native layer edit removes owned masks and retains the original
        // entities, handles, links and stack positions for one exact undo.
        let edit = doc::delete_layers(arena, self.picture, &layers)?;
        let clear = Clear {
            plan,
            targets,
            revision: Some(self.revision),
            edit,
        };
        Ok((
            Edit::new(tr!("color-pins-clear-generated")).then(clear),
            count,
        ))
    }
}

struct Plan {
    page: EntityId,
    folder: EntityId,
    pin: Pin,
    drawings: Vec<(u32, EntityId)>,
}

// The tag includes the original mask ID and digest, offset, ink, pin,
// literal color and palette link. Keep no source pixels or tracker state.
#[derive(PartialEq)]
struct Target {
    layer: EntityId,
    mask: EntityId,
    parent: EntityId,
    order: OrderKey,
    tag: Value,
}

struct Clear {
    plan: Plan,
    targets: Vec<Target>,
    revision: Option<u64>,
    edit: Edit,
}

impl ReversibleTransaction<Arena> for Clear {
    fn label(&self) -> String {
        tr!("color-pins-clear-generated")
    }

    fn apply(&mut self, arena: &mut Arena) -> Result<(), TxnError> {
        // Confirmation may be delayed. On redo revision counters have
        // advanced, so recheck exactly the same set of approved targets.
        if self
            .revision
            .is_some_and(|revision| revision != arena.revision())
            || self.plan.checked(arena).as_ref() != Some(&self.targets)
        {
            return Err(TxnError::new(tr!("color-pins-changed")));
        }
        self.edit.apply(arena)?;
        self.revision = None;
        Ok(())
    }

    fn revert(&mut self, arena: &mut Arena) -> Result<(), TxnError> {
        self.edit.revert(arena)
    }
}

impl Plan {
    fn checked(&self, arena: &Arena) -> Option<Vec<Target>> {
        let Self {
            page,
            folder,
            pin,
            drawings,
        } = self;
        let sequence = anim::timeline(arena, *page)?;
        let track = &sequence.tracks[anim::track_of(sequence, *folder)?];
        if track.locked
            || picture::is_locked(arena.get_by_id(*page).ok()?)
            || !anim::is_animation_folder(arena, *folder)
            || Pins::read(arena, *folder)?.get(pin.id)? != pin
        {
            return None;
        }

        // Search by recorded ownership even when the user moved a layer
        // outside the cel. Never resolve duplicate tags by stack order.
        let wanted: HashSet<_> = drawings.iter().map(|&(_, ink)| ink).collect();
        let parents: HashSet<_> = wanted
            .iter()
            .filter_map(|&ink| doc::folder_of(arena, ink))
            .collect();
        let mut found = HashMap::new();
        for (_, entity) in arena.iter() {
            let Some((ink, id)) = owner(entity) else {
                // An unrecognized fill tag beside reviewed ink cannot be
                // treated as an absent fill. It may be a newer format.
                if entity.property(TAG).is_some()
                    && doc::folder_of(arena, entity.id()).is_some_and(|id| parents.contains(&id))
                {
                    return None;
                }
                continue;
            };
            if id == pin.id && wanted.contains(&ink) && found.insert(ink, entity.id()).is_some() {
                return None;
            }
        }
        let locks = Targets::read(arena, *page)?;
        let mut targets = Vec::with_capacity(found.len());
        for &(frame, ink) in drawings {
            let Some(&layer) = found.get(&ink) else {
                continue;
            };
            let cel = anim::cel_at(track, sequence.rate, frame)?;
            let parent = locks.parent(arena, *page, ink)?;
            let ancestors = doc::folders_around(arena, ink);
            if anim::cel_folder(arena, cel) != Some(*folder)
                || !ancestors.contains(&cel)
                || ancestors.iter().any(|&id| !doc::is_folder(arena, id))
                || doc::folder_of(arena, *ancestors.last()?).is_some()
                || anim::is_animation_folder(arena, parent)
                || super::ink_for_cel(arena, cel) != Some(ink)
            {
                return None;
            }
            let target = self.untouched(arena, ink, layer, parent)?;
            if locks.locked.contains(&layer) || locks.locked.contains(&target.mask) {
                return None;
            }
            targets.push(target);
        }
        if found.len() != targets.len() || (!targets.is_empty() && shared(arena, *page, &targets)) {
            return None;
        }
        Some(targets)
    }

    fn untouched(
        &self,
        arena: &Arena,
        ink: EntityId,
        layer: EntityId,
        parent: EntityId,
    ) -> Option<Target> {
        let pin = self.pin.id;
        let (original, mask) = Region::original(arena, parent, layer, ink, pin)?;
        let fill = arena.get_by_id(layer).ok()?;
        let tile = arena.get_by_id(mask).ok()?;
        // A repaint may retain custom styles, names, effects and metadata.
        // Deletion would lose them. Only the native fill and mask shape
        // and their three private relations are eligible here.
        let edges = arena.relations();
        let child = edges.get(self.page, CHILD, layer)?;
        let ties = edges.involving(layer);
        if ties.len() != 3
            || edges.involving(mask).len() != 1
            || ties.iter().any(|tie| !tie.properties.is_empty())
            || child.order >= edges.get(self.page, CHILD, ink)?.order
            || fill.name() != tr!("color-pin-fill", value = pin)
            || tile.name() != tr!("mask")
            || fill.components().next().is_some()
            || tile.base_kind() != Some(ComponentKind::RasterTile2D)
            || tile.components().count() != 1
            || [fill, tile]
                .iter()
                .any(|entity| entity.exts().next().is_some() || entity.metadata().next().is_some())
            || fill.properties().len() != 2 + usize::from(original.link.is_some())
            || original
                .link
                .is_some_and(|id| swatches::color(arena, id).is_none())
            || tile.properties().len() != 2
            || tile.property(picture::X)? != &Value::Int(original.at[0])
            || tile.property(picture::Y)? != &Value::Int(original.at[1])
        {
            return None;
        }
        Some(Target {
            layer,
            mask,
            parent,
            order: child.order,
            tag: fill.property(TAG)?.clone(),
        })
    }
}

fn references(value: &Value, removed: &HashSet<EntityId>) -> bool {
    match value {
        Value::Entity(id) => removed.contains(id),
        Value::List(values) => values.iter().any(|v| references(v, removed)),
        Value::Map(values) => values.values().any(|v| references(v, removed)),
        _ => false,
    }
}

// An ordinary mask or clipping base can acquire unrelated dependents.
// Refuse the entire operation if any would be left pointing at a deletion.
fn shared(arena: &Arena, page: EntityId, targets: &[Target]) -> bool {
    let removed: HashSet<_> = targets.iter().flat_map(|t| [t.layer, t.mask]).collect();
    let mut previous = HashMap::new();
    for layer in doc::layers(arena, page) {
        let parent = doc::folder_of(arena, layer.id);
        if layer.style.clip && previous.get(&parent).is_some_and(|id| removed.contains(id)) {
            return true;
        }
        previous.insert(parent, layer.id);
    }
    let linked =
        |properties: &sue_core::Properties| properties.iter().any(|(_, v)| references(v, &removed));
    if arena
        .relations()
        .iter()
        .any(|edge| linked(&edge.properties))
    {
        return true;
    }
    arena.iter().any(|(_, entity)| {
        if removed.contains(&entity.id()) {
            return false;
        }
        if linked(entity.properties()) {
            return true;
        }
        if let Some(ComponentData::ASTNode(node)) = entity.component(ComponentKind::ASTNode)
            && node.children().iter().any(|id| removed.contains(id))
        {
            return true;
        }
        entity.exts().any(|ext| {
            // Read long timelines by reference. Other registered components
            // expose their entity links via the project's remapping visitor.
            if let Some(seq) = ext.as_any().downcast_ref::<Sequence>() {
                return linked(&seq.properties)
                    || seq.tracks.iter().any(|track| {
                        linked(&track.properties)
                            || track.clips().iter().any(|clip| {
                                removed.contains(&clip.source) || linked(&clip.properties)
                            })
                    });
            }
            let mut found = false;
            ext.clone_box().remap_entities(&mut |id| {
                found |= removed.contains(&id);
                id
            });
            found
        })
    })
}
