//! Named project colors. The palette owns its swatches as ordered children.
//! A fill names a swatch by stable id and keeps a literal fallback color.
//! Drawing a stroke with the same color never creates a reference.

use std::collections::HashSet;
use std::sync::Arc;

use sue_core::txn::{DespawnEntity, Rename, SetProperty, SpawnEntity};
use sue_core::{
    Arena, CHILD, Color, Entity, EntityId, OrderKey, Relation, ReversibleTransaction, TxnError,
    Value,
};
use sue_model::picture;

use super::{Edit, FILL_COLOR, FILL_LAYER, new_fill_layer};

pub mod animation;
mod locks;
pub use locks::{FillLocks, writable};

/// Ordered collection of swatches in a project.
pub const PALETTE: &str = "sue.paint.project_palette";
/// One named project color.
pub const SWATCH: &str = "sue.paint.project_swatch";
/// The swatch's straight color (`Color`).
pub const COLOR: &str = "swatch.color";
/// A fill layer's optional project swatch (`Entity`).
pub const LINK: &str = "fill.swatch";

/// All project swatches in palette order. The UI keeps this list of ids
/// between palette edits. With multiple imported palettes each contributes.
#[must_use]
pub fn list(arena: &Arena) -> Vec<EntityId> {
    arena
        .iter()
        .filter(|(_, entity)| entity.class() == PALETTE)
        .flat_map(|(_, palette)| arena.relations().children(palette.id()))
        .filter(|id| color(arena, *id).is_some())
        .collect()
}

/// The saved color of a real swatch. A wrong class cannot redirect a fill
/// to unrelated properties in a damaged project.
#[must_use]
pub fn color(arena: &Arena, id: EntityId) -> Option<Color> {
    let entity = arena.get_by_id(id).ok()?;
    match entity.property(COLOR) {
        Some(Value::Color(value)) if entity.class() == SWATCH => Some(*value),
        _ => None,
    }
}

/// The id a fill references, even while its swatch is missing.
#[must_use]
pub fn link(entity: &Entity) -> Option<EntityId> {
    if entity.class() != FILL_LAYER {
        return None;
    }
    entity.property(LINK)?.as_entity()
}

/// The current color for rendering, thumbnails, rasterization and export.
#[must_use]
pub fn fill_color(arena: &Arena, entity: &Entity) -> Color {
    link(entity)
        .and_then(|id| color(arena, id))
        .unwrap_or_else(|| match entity.property(FILL_COLOR) {
            Some(Value::Color(value)) => *value,
            _ => Color::srgb8(255, 255, 255),
        })
}

/// The visible color's cache key. Renaming a swatch is a project edit
/// without changing the appearance of every fill using it.
#[must_use]
pub fn color_stamp(value: Color) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut stamp = std::collections::hash_map::DefaultHasher::new();
    (
        value.space,
        value.rgb.map(f32::to_bits),
        value.alpha.to_bits(),
    )
        .hash(&mut stamp);
    stamp.finish()
}

/// Fill layer references across all pictures, including hidden layers and
/// closed pages. Only explicit destructive actions and dialogs count them.
#[must_use]
pub fn uses(arena: &Arena, id: EntityId) -> usize {
    arena
        .iter()
        .filter(|(_, entity)| link(entity) == Some(id))
        .count()
}

/// The palette and documents have separate histories. Validate each
/// transition before swapping any delta, including on undo and redo.
#[derive(Clone)]
enum Require {
    Nothing,
    Exists(EntityId),
    Unused(HashSet<EntityId>),
    Palette(EntityId),
    Metadata(Arc<HashSet<EntityId>>),
    Colors(Arc<HashSet<EntityId>>),
}

impl Require {
    fn check(&self, arena: &Arena) -> Result<(), TxnError> {
        match self {
            Self::Exists(id) if color(arena, *id).is_none() => {
                Err(TxnError::new(tr!("project-color-missing")))
            }
            Self::Palette(id) => locks::palette(arena, *id),
            Self::Metadata(ids) | Self::Colors(ids) => {
                for &id in ids.iter() {
                    writable(arena, id)?;
                }
                if matches!(self, Self::Colors(_)) {
                    locks::linked(arena, ids)?;
                }
                Ok(())
            }
            Self::Unused(ids) => {
                for &id in ids {
                    writable(arena, id)?;
                }
                if let Some((_, fill)) = arena
                    .iter()
                    .find(|(_, entity)| link(entity).is_some_and(|id| ids.contains(&id)))
                {
                    return Err(TxnError::new(tr!("project-color-used", name = fill.name())));
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }
}

struct Checked {
    edit: Edit,
    forward: Require,
    backward: Require,
}

impl ReversibleTransaction<Arena> for Checked {
    fn label(&self) -> String {
        self.edit.label()
    }

    fn apply(&mut self, arena: &mut Arena) -> Result<(), TxnError> {
        self.forward.check(arena)?;
        self.edit.apply(arena)
    }

    fn revert(&mut self, arena: &mut Arena) -> Result<(), TxnError> {
        self.backward.check(arena)?;
        self.edit.revert(arena)
    }
}

fn checked(edit: Edit, forward: Require, backward: Require) -> Edit {
    Edit::new(edit.label()).then(Checked {
        edit,
        forward,
        backward,
    })
}

fn colors(edit: Edit, ids: HashSet<EntityId>) -> Edit {
    let guard = Require::Colors(Arc::new(ids));
    checked(edit, guard.clone(), guard)
}

fn metadata(edit: Edit, ids: HashSet<EntityId>) -> Edit {
    let guard = Require::Metadata(Arc::new(ids));
    checked(edit, guard.clone(), guard)
}

// Imported color sets can have thousands of entries. Bisect the available
// interval so the keys stay short even for a very large single import.
fn append_orders(out: &mut Vec<OrderKey>, left: &OrderKey, right: Option<&OrderKey>, count: usize) {
    if count == 0 {
        return;
    }
    let key = OrderKey::between(Some(left), right);
    let half = count / 2;
    append_orders(out, left, Some(&key), half);
    out.push(key.clone());
    append_orders(out, &key, right, count - half - 1);
}

/// Adds named colors in order as a single edit. Equal colors intentionally
/// keep different identities. The first edit also creates their palette.
#[must_use]
pub fn add(arena: &Arena, colors: &[(String, Color)]) -> Option<(Edit, Vec<EntityId>)> {
    if colors.is_empty() {
        return None;
    }
    let mut edit = Edit::new(tr!("project-colors-add"));
    let (root, forward) =
        if let Some((_, palette)) = arena.iter().find(|(_, entity)| entity.class() == PALETTE) {
            (palette.id(), Require::Palette(palette.id()))
        } else {
            let palette = Entity::empty(tr!("project-colors"), PALETTE);
            let id = palette.id();
            edit = edit.then(SpawnEntity::new(palette));
            (id, Require::Nothing)
        };
    let first = arena.relations().next_order(root, CHILD);
    let mut orders = Vec::with_capacity(colors.len());
    orders.push(first.clone());
    append_orders(&mut orders, &first, None, colors.len() - 1);
    let mut made = Vec::with_capacity(colors.len());
    for ((name, color), order) in colors.iter().zip(orders) {
        let entry = Entity::empty(name, SWATCH).with_property(COLOR, *color);
        let id = entry.id();
        made.push(id);
        edit = edit.then(
            SpawnEntity::new(entry).with_relation(Relation::new(root, CHILD, id).ordered(order)),
        );
    }
    let backward = Require::Unused(made.iter().copied().collect());
    Some((checked(edit, forward, backward), made))
}

/// Changes a swatch once. All fills read the result through their id.
#[must_use]
pub fn recolor(arena: &Arena, id: EntityId, value: Color) -> Option<Edit> {
    (color(arena, id)? != value).then(|| {
        let edit = Edit::new(tr!("project-color-edit")).then(SetProperty::new(id, COLOR, value));
        colors(edit, HashSet::from([id]))
    })
}

/// Renames a swatch, ignoring empty or unchanged names.
#[must_use]
pub fn rename(arena: &Arena, id: EntityId, name: &str) -> Option<Edit> {
    color(arena, id)?;
    let name = name.trim();
    (!name.is_empty() && arena.get_by_id(id).ok()?.name() != name).then(|| {
        let edit = Edit::new(tr!("project-color-rename")).then(Rename::new(id, name));
        metadata(edit, HashSet::from([id]))
    })
}

/// Removes a swatch if it is unused when the edit runs.
#[must_use]
pub fn remove(arena: &Arena, id: EntityId) -> Option<Edit> {
    color(arena, id)?;
    let edit = Edit::new(tr!("project-color-remove")).then(DespawnEntity::new(id));
    Some(checked(
        edit,
        Require::Unused(HashSet::from([id])),
        Require::Palette(arena.relations().parent(id, CHILD)?),
    ))
}

/// Creates an editable fill with a project link. The edit belongs to the
/// owning picture or story, independently of the swatch's own history.
#[must_use]
pub fn new_fill(
    arena: &Arena,
    picture: EntityId,
    current: Option<EntityId>,
    id: EntityId,
) -> Option<(Edit, EntityId)> {
    let value = color(arena, id)?;
    let name = arena.get_by_id(id).ok()?.name();
    let (edit, layer) = new_fill_layer(arena, picture, current, name, value);
    Some((
        checked(
            edit.then(SetProperty::new(layer, LINK, id)),
            Require::Exists(id),
            Require::Nothing,
        ),
        layer,
    ))
}

/// Assigns a swatch to this fill. With `None`, keeps its current visible
/// color as a literal, so further palette edits leave the fill alone.
#[must_use]
pub fn bind(arena: &Arena, layer: EntityId, id: Option<EntityId>) -> Option<Edit> {
    bind_at(arena, layer, id, None)
}

/// As [`bind`], keeping the displayed frame's color when unlinking an
/// animated fill. A still picture continues to use the base color.
#[must_use]
pub fn bind_at(
    arena: &Arena,
    layer: EntityId,
    id: Option<EntityId>,
    time: Option<sue_core::Time>,
) -> Option<Edit> {
    let fill = arena.get_by_id(layer).ok()?;
    let old = link(fill);
    if fill.class() != FILL_LAYER || picture::is_locked(fill) || old == id {
        return None;
    }
    let backward = old
        .filter(|old| color(arena, *old).is_some())
        .map_or(Require::Nothing, Require::Exists);
    let (label, literal, property, forward) = match id {
        Some(id) => (
            tr!("project-color-link"),
            color(arena, id)?,
            SetProperty::new(layer, LINK, id),
            Require::Exists(id),
        ),
        None => (
            tr!("project-color-unlink"),
            time.and_then(|at| animation::sample(arena, old?, at))
                .unwrap_or_else(|| fill_color(arena, fill)),
            SetProperty::remove(layer, LINK),
            Require::Nothing,
        ),
    };
    let edit = Edit::new(label)
        .then(SetProperty::new(layer, FILL_COLOR, literal))
        .then(property);
    Some(checked(edit, forward, backward))
}

#[cfg(test)]
mod tests;
