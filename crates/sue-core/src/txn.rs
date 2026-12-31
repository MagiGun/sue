//! Reversible transactions over the [`Arena`].
//!
//! Each transaction stores only its delta: the inserted text, the removed
//! range, the component it attached, the value a property had. The generic
//! ones ([`SpawnEntity`], [`DespawnEntity`], [`SetProperty`], [`SetMeta`],
//! [`Rename`], [`Relate`], [`Unrelate`], [`SetExtension`], [`RasterEdit`]
//! and [`Batch`]) name entities by [`EntityId`], so they stay valid however
//! often an entity is removed and brought back.

use std::fmt;
use std::ops::Range;

use crate::component::deep::heal;
use crate::{
    Arena, AssetHandle, Component, ComponentData, ComponentKind, CoreError, Entity, EntityId,
    PixelFormat, Projection, RasterTile2D, Relation, ReversibleTransaction, StringBuffer, TxnError,
    Value,
};

fn text_mut(arena: &mut Arena, handle: AssetHandle) -> Result<&mut StringBuffer, CoreError> {
    arena
        .get_mut(handle)?
        .string_buffer_mut()
        .ok_or(CoreError::MissingComponent {
            handle,
            kind: ComponentKind::StringBuffer,
        })
}

/// Inserts text into an entity's `StringBuffer`.
#[derive(Clone, Debug)]
pub struct InsertText {
    handle: AssetHandle,
    offset: usize,
    text: String,
}

impl InsertText {
    /// Inserts `text` at byte `offset` of `handle`'s text.
    pub fn new(handle: AssetHandle, offset: usize, text: impl Into<String>) -> Self {
        Self {
            handle,
            offset,
            text: text.into(),
        }
    }
}

impl ReversibleTransaction<Arena> for InsertText {
    fn label(&self) -> String {
        format!("Insert {} character(s)", self.text.chars().count())
    }

    fn apply(&mut self, arena: &mut Arena) -> Result<(), TxnError> {
        text_mut(arena, self.handle)?.insert(self.offset, &self.text)?;
        Ok(())
    }

    fn revert(&mut self, arena: &mut Arena) -> Result<(), TxnError> {
        let range = self.offset..self.offset + self.text.len();
        text_mut(arena, self.handle)?.remove(range)?;
        Ok(())
    }
}

/// Deletes a byte range from an entity's `StringBuffer`, capturing the removed
/// text as its delta when applied.
#[derive(Clone, Debug)]
pub struct DeleteText {
    handle: AssetHandle,
    range: Range<usize>,
    removed: Option<String>,
}

impl DeleteText {
    /// Deletes byte `range` of `handle`'s text.
    #[must_use]
    pub fn new(handle: AssetHandle, range: Range<usize>) -> Self {
        Self {
            handle,
            range,
            removed: None,
        }
    }
}

impl ReversibleTransaction<Arena> for DeleteText {
    fn label(&self) -> String {
        format!("Delete {} byte(s)", self.range.len())
    }

    fn apply(&mut self, arena: &mut Arena) -> Result<(), TxnError> {
        let removed = text_mut(arena, self.handle)?.remove(self.range.clone())?;
        self.removed = Some(removed);
        Ok(())
    }

    fn revert(&mut self, arena: &mut Arena) -> Result<(), TxnError> {
        let removed = self
            .removed
            .as_deref()
            .ok_or_else(|| TxnError::new("DeleteText reverted before it was applied"))?;
        text_mut(arena, self.handle)?.insert(self.range.start, removed)?;
        self.removed = None;
        Ok(())
    }
}

/// One step of a [`TextEdits`] group, in byte offsets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TextOp {
    /// `text` was inserted at `offset`.
    Insert {
        /// Byte offset.
        offset: usize,
        /// The inserted text.
        text: String,
    },
    /// `text` was removed from `offset`.
    Delete {
        /// Byte offset.
        offset: usize,
        /// The removed text, the delta that brings it back.
        text: String,
    },
}

impl TextOp {
    fn apply(&self, buffer: &mut StringBuffer) -> Result<(), TxnError> {
        match self {
            Self::Insert { offset, text } => buffer.insert(*offset, text)?,
            Self::Delete { offset, text } => {
                buffer.remove(*offset..*offset + text.len())?;
            }
        }
        Ok(())
    }

    fn revert(&self, buffer: &mut StringBuffer) -> Result<(), TxnError> {
        match self {
            Self::Insert { offset, text } => {
                buffer.remove(*offset..*offset + text.len())?;
            }
            Self::Delete { offset, text } => buffer.insert(*offset, text)?,
        }
        Ok(())
    }
}

/// A run of typing in one text entity, recorded as the inserts and deletes
/// that happened, so one undo step takes back a burst of typing exactly.
#[derive(Clone, Debug)]
pub struct TextEdits {
    handle: AssetHandle,
    ops: Vec<TextOp>,
}

impl TextEdits {
    /// An empty group for `handle`.
    #[must_use]
    pub fn new(handle: AssetHandle) -> Self {
        Self {
            handle,
            ops: Vec::new(),
        }
    }

    /// The entity the group edits.
    #[must_use]
    pub fn handle(&self) -> AssetHandle {
        self.handle
    }

    /// Adds a step that already happened.
    pub fn push(&mut self, op: TextOp) {
        self.ops.push(op);
    }

    /// The recorded steps, oldest first.
    #[must_use]
    pub fn ops(&self) -> &[TextOp] {
        &self.ops
    }

    /// `true` if nothing was recorded.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.ops.is_empty()
    }
}

impl ReversibleTransaction<Arena> for TextEdits {
    fn label(&self) -> String {
        let typed: usize = self
            .ops
            .iter()
            .map(|op| match op {
                TextOp::Insert { text, .. } => text.chars().count(),
                TextOp::Delete { .. } => 0,
            })
            .sum();
        let deleted: usize = self
            .ops
            .iter()
            .map(|op| match op {
                TextOp::Delete { text, .. } => text.chars().count(),
                TextOp::Insert { .. } => 0,
            })
            .sum();
        match (typed, deleted) {
            (0, deleted) => format!("Delete {deleted} character(s)"),
            (typed, 0) => format!("Type {typed} character(s)"),
            (typed, deleted) => format!("Edit text (+{typed} -{deleted})"),
        }
    }

    fn apply(&mut self, arena: &mut Arena) -> Result<(), TxnError> {
        let buffer = text_mut(arena, self.handle)?;
        for (done, op) in self.ops.iter().enumerate() {
            if let Err(error) = op.apply(buffer) {
                // Atomic: take back what already went in.
                for op in self.ops[..done].iter().rev() {
                    let _ = op.revert(buffer);
                }
                return Err(error);
            }
        }
        Ok(())
    }

    fn revert(&mut self, arena: &mut Arena) -> Result<(), TxnError> {
        let buffer = text_mut(arena, self.handle)?;
        for (undone, op) in self.ops.iter().rev().enumerate() {
            if let Err(error) = op.revert(buffer) {
                let count = self.ops.len();
                for op in &self.ops[count - undone..] {
                    let _ = op.apply(buffer);
                }
                return Err(error);
            }
        }
        Ok(())
    }
}

/// Attaches a projection component to an entity, non-destructively.
#[derive(Clone, Debug)]
pub struct AttachProjection {
    handle: AssetHandle,
    projection: Projection,
    component: Option<ComponentData>,
}

impl AttachProjection {
    /// Attaches `projection` to `handle` using `component`.
    pub fn new(
        handle: AssetHandle,
        projection: Projection,
        component: impl Into<ComponentData>,
    ) -> Self {
        Self {
            handle,
            projection,
            component: Some(component.into()),
        }
    }
}

impl ReversibleTransaction<Arena> for AttachProjection {
    fn label(&self) -> String {
        format!("Project as {}", self.projection)
    }

    fn apply(&mut self, arena: &mut Arena) -> Result<(), TxnError> {
        let kind = self
            .component
            .as_ref()
            .map(ComponentData::kind)
            .ok_or_else(|| TxnError::new("projection component is already attached"))?;
        // Validate first, so a failure keeps the component for a later retry.
        arena.check_attach(self.handle, self.projection, kind)?;
        if let Some(component) = self.component.take() {
            arena.attach_projection(self.handle, self.projection, component)?;
        }
        Ok(())
    }

    fn revert(&mut self, arena: &mut Arena) -> Result<(), TxnError> {
        let component = arena.detach_projection(self.handle, self.projection)?;
        self.component = Some(component);
        Ok(())
    }
}

/// Several transactions as one undo step, applied in order and reverted in
/// reverse; a failure part way takes back what already went in.
pub struct Batch<T> {
    label: String,
    steps: Vec<Box<dyn ReversibleTransaction<T>>>,
}

impl<T> fmt::Debug for Batch<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Batch")
            .field("label", &self.label)
            .field("steps", &self.steps.len())
            .finish()
    }
}

impl<T> Batch<T> {
    /// An empty batch.
    #[must_use]
    pub fn new(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            steps: Vec::new(),
        }
    }

    /// Adds a step.
    #[must_use]
    pub fn then<X: ReversibleTransaction<T> + 'static>(mut self, step: X) -> Self {
        self.steps.push(Box::new(step));
        self
    }

    /// Adds a boxed step.
    pub fn push(&mut self, step: Box<dyn ReversibleTransaction<T>>) {
        self.steps.push(step);
    }

    /// Number of steps.
    #[must_use]
    pub fn len(&self) -> usize {
        self.steps.len()
    }

    /// `true` if there are no steps.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.steps.is_empty()
    }
}

impl<T> ReversibleTransaction<T> for Batch<T> {
    fn label(&self) -> String {
        self.label.clone()
    }

    fn apply(&mut self, target: &mut T) -> Result<(), TxnError> {
        for done in 0..self.steps.len() {
            if let Err(error) = self.steps[done].apply(target) {
                for step in self.steps[..done].iter_mut().rev() {
                    let _ = step.revert(target);
                }
                return Err(error);
            }
        }
        Ok(())
    }

    fn settle(&mut self, target: &mut T) {
        for step in &mut self.steps {
            step.settle(target);
        }
    }

    fn revert(&mut self, target: &mut T) -> Result<(), TxnError> {
        let count = self.steps.len();
        for undone in 0..count {
            let index = count - 1 - undone;
            if let Err(error) = self.steps[index].revert(target) {
                for step in &mut self.steps[index + 1..] {
                    let _ = step.apply(target);
                }
                return Err(error);
            }
        }
        Ok(())
    }

    fn held(&self) -> usize {
        self.steps.iter().map(|step| step.held()).sum()
    }
}

fn handle_of(arena: &Arena, id: EntityId) -> Result<AssetHandle, CoreError> {
    arena.handle_of(id).ok_or(CoreError::UnknownId(id))
}

/// Creates an entity (and, optionally, relations to it). Undo removes it and
/// keeps it, so redo brings back the very same buffers under the same id.
#[derive(Debug)]
pub struct SpawnEntity {
    id: EntityId,
    name: String,
    entity: Option<Entity>,
    relations: Vec<Relation>,
    handle: Option<AssetHandle>,
}

impl SpawnEntity {
    /// Spawns `entity`.
    #[must_use]
    pub fn new(entity: Entity) -> Self {
        Self {
            id: entity.id(),
            name: entity.name().to_owned(),
            entity: Some(entity),
            relations: Vec::new(),
            handle: None,
        }
    }

    /// Also adds `relation` (e.g. to its parent) in the same step.
    #[must_use]
    pub fn with_relation(mut self, relation: Relation) -> Self {
        self.relations.push(relation);
        self
    }

    /// The new entity's id.
    #[must_use]
    pub fn id(&self) -> EntityId {
        self.id
    }

    /// Its handle, once applied.
    #[must_use]
    pub fn handle(&self) -> Option<AssetHandle> {
        self.handle
    }
}

impl ReversibleTransaction<Arena> for SpawnEntity {
    fn label(&self) -> String {
        format!("New {}", self.name)
    }

    fn apply(&mut self, arena: &mut Arena) -> Result<(), TxnError> {
        if self.id.is_nil() || arena.handle_of(self.id).is_some() {
            return Err(CoreError::DuplicateId(self.id).into());
        }
        let entity = self
            .entity
            .take()
            .ok_or_else(|| TxnError::new("the entity already exists"))?;
        let handle = match self.handle {
            Some(previous) => arena.restore(previous, entity),
            None => arena.insert_keep_id(entity)?,
        };
        for (done, relation) in self.relations.iter().enumerate() {
            if let Err(error) = arena.relate(relation.clone()) {
                for relation in &self.relations[..done] {
                    arena.unrelate(relation.from, &relation.kind, relation.to);
                }
                self.entity = arena.despawn(handle).ok();
                return Err(error.into());
            }
        }
        self.handle = Some(handle);
        Ok(())
    }

    fn revert(&mut self, arena: &mut Arena) -> Result<(), TxnError> {
        let handle = handle_of(arena, self.id)?;
        let (entity, relations) = arena.despawn_with_relations(handle)?;
        self.entity = Some(entity);
        self.relations = relations;
        self.handle = Some(handle);
        Ok(())
    }

    fn held(&self) -> usize {
        self.entity.as_ref().map_or(0, Entity::held)
    }
}

/// Removes an entity and the relations that touch it. Undo restores both.
#[derive(Debug)]
pub struct DespawnEntity {
    id: EntityId,
    stash: Option<(AssetHandle, Entity, Vec<Relation>)>,
}

impl DespawnEntity {
    /// Removes the entity with `id`.
    #[must_use]
    pub fn new(id: EntityId) -> Self {
        Self { id, stash: None }
    }
}

impl ReversibleTransaction<Arena> for DespawnEntity {
    fn label(&self) -> String {
        match &self.stash {
            Some((_, entity, _)) => format!("Delete {}", entity.name()),
            None => "Delete".to_owned(),
        }
    }

    fn apply(&mut self, arena: &mut Arena) -> Result<(), TxnError> {
        let handle = handle_of(arena, self.id)?;
        let (entity, relations) = arena.despawn_with_relations(handle)?;
        self.stash = Some((handle, entity, relations));
        Ok(())
    }

    fn revert(&mut self, arena: &mut Arena) -> Result<(), TxnError> {
        let (handle, entity, relations) = self
            .stash
            .take()
            .ok_or_else(|| TxnError::new("nothing to restore"))?;
        arena.restore(handle, entity);
        for relation in relations {
            arena.relate(relation)?;
        }
        Ok(())
    }

    fn held(&self) -> usize {
        self.stash
            .as_ref()
            .map_or(0, |(_, entity, _)| entity.held())
    }
}

/// Sets (or, with `None`, removes) one property of an entity.
#[derive(Debug)]
pub struct SetProperty {
    id: EntityId,
    key: String,
    value: Option<Value>,
}

impl SetProperty {
    /// Sets `key` of `id` to `value`.
    pub fn new(id: EntityId, key: impl Into<String>, value: impl Into<Value>) -> Self {
        Self {
            id,
            key: key.into(),
            value: Some(value.into()),
        }
    }

    /// Removes `key` of `id`.
    pub fn remove(id: EntityId, key: impl Into<String>) -> Self {
        Self {
            id,
            key: key.into(),
            value: None,
        }
    }

    // Applying and reverting are the same swap.
    fn swap(&mut self, arena: &mut Arena) -> Result<(), TxnError> {
        let properties = arena.get_by_id_mut(self.id)?.properties_mut();
        self.value = match self.value.take() {
            Some(value) => properties.set(self.key.clone(), value),
            None => properties.remove(&self.key),
        };
        Ok(())
    }
}

/// A property or setting key as people read it in the history: the part
/// after the last dot, its `_` and `-` as spaces (`sue_paint.tool_size`
/// reads `tool size`).
#[must_use]
pub fn readable_key(key: &str) -> String {
    let last = key.rsplit(['.', ':', '/']).next().unwrap_or(key);
    let words = if last.is_empty() { key } else { last };
    words.replace(['_', '-'], " ").trim().to_owned()
}

impl ReversibleTransaction<Arena> for SetProperty {
    fn label(&self) -> String {
        format!("Set {}", readable_key(&self.key))
    }

    fn apply(&mut self, arena: &mut Arena) -> Result<(), TxnError> {
        self.swap(arena)
    }

    fn revert(&mut self, arena: &mut Arena) -> Result<(), TxnError> {
        self.swap(arena)
    }
}

/// Sets (or, with `None`, removes) one metadata entry of an entity.
#[derive(Debug)]
pub struct SetMeta {
    id: EntityId,
    key: String,
    value: Option<String>,
}

impl SetMeta {
    /// Sets `key` of `id` to `value`.
    pub fn new(id: EntityId, key: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            id,
            key: key.into(),
            value: Some(value.into()),
        }
    }

    /// Removes `key` of `id`.
    pub fn remove(id: EntityId, key: impl Into<String>) -> Self {
        Self {
            id,
            key: key.into(),
            value: None,
        }
    }

    fn swap(&mut self, arena: &mut Arena) -> Result<(), TxnError> {
        let entity = arena.get_by_id_mut(self.id)?;
        self.value = match self.value.take() {
            Some(value) => entity.set_meta(self.key.clone(), value),
            None => entity.remove_meta(&self.key),
        };
        Ok(())
    }
}

impl ReversibleTransaction<Arena> for SetMeta {
    fn label(&self) -> String {
        format!("Set {}", readable_key(&self.key))
    }

    fn apply(&mut self, arena: &mut Arena) -> Result<(), TxnError> {
        self.swap(arena)
    }

    fn revert(&mut self, arena: &mut Arena) -> Result<(), TxnError> {
        self.swap(arena)
    }
}

/// Renames an entity.
#[derive(Debug)]
pub struct Rename {
    id: EntityId,
    name: String,
}

impl Rename {
    /// Renames `id` to `name`.
    pub fn new(id: EntityId, name: impl Into<String>) -> Self {
        Self {
            id,
            name: name.into(),
        }
    }

    fn swap(&mut self, arena: &mut Arena) -> Result<(), TxnError> {
        let entity = arena.get_by_id_mut(self.id)?;
        self.name = entity.set_name(std::mem::take(&mut self.name));
        Ok(())
    }
}

impl ReversibleTransaction<Arena> for Rename {
    fn label(&self) -> String {
        format!("Rename to {}", self.name)
    }

    fn apply(&mut self, arena: &mut Arena) -> Result<(), TxnError> {
        self.swap(arena)
    }

    fn revert(&mut self, arena: &mut Arena) -> Result<(), TxnError> {
        self.swap(arena)
    }
}

/// Adds a relation, or updates its order and data.
#[derive(Debug)]
pub struct Relate {
    relation: Relation,
    previous: Option<Relation>,
}

impl Relate {
    /// Adds `relation`.
    #[must_use]
    pub fn new(relation: Relation) -> Self {
        Self {
            relation,
            previous: None,
        }
    }
}

impl ReversibleTransaction<Arena> for Relate {
    fn label(&self) -> String {
        format!("Link ({})", self.relation.kind)
    }

    fn apply(&mut self, arena: &mut Arena) -> Result<(), TxnError> {
        self.previous = arena.relate(self.relation.clone())?;
        Ok(())
    }

    fn revert(&mut self, arena: &mut Arena) -> Result<(), TxnError> {
        let relation = &self.relation;
        match self.previous.take() {
            Some(previous) => {
                arena.relate(previous)?;
            }
            None => {
                arena.unrelate(relation.from, &relation.kind, relation.to);
            }
        }
        Ok(())
    }
}

/// Removes a relation.
#[derive(Debug)]
pub struct Unrelate {
    from: EntityId,
    kind: String,
    to: EntityId,
    removed: Option<Relation>,
}

impl Unrelate {
    /// Removes the `kind` edge from `from` to `to`.
    pub fn new(from: EntityId, kind: impl Into<String>, to: EntityId) -> Self {
        Self {
            from,
            kind: kind.into(),
            to,
            removed: None,
        }
    }
}

impl ReversibleTransaction<Arena> for Unrelate {
    fn label(&self) -> String {
        format!("Unlink ({})", self.kind)
    }

    fn apply(&mut self, arena: &mut Arena) -> Result<(), TxnError> {
        let removed = arena
            .unrelate(self.from, &self.kind, self.to)
            .ok_or_else(|| TxnError::new(format!("there is no {} link to remove", self.kind)))?;
        self.removed = Some(removed);
        Ok(())
    }

    fn revert(&mut self, arena: &mut Arena) -> Result<(), TxnError> {
        let removed = self
            .removed
            .take()
            .ok_or_else(|| TxnError::new("nothing to relink"))?;
        arena.relate(removed)?;
        Ok(())
    }
}

/// Adds, replaces or removes an extension component.
#[derive(Debug)]
pub struct SetExtension {
    id: EntityId,
    name: String,
    component: Option<Box<dyn Component>>,
}

impl SetExtension {
    /// Adds or replaces `component` on `id`.
    pub fn set(id: EntityId, component: impl Component) -> Self {
        Self::set_boxed(id, Box::new(component))
    }

    /// Adds or replaces a boxed component on `id`.
    #[must_use]
    pub fn set_boxed(id: EntityId, component: Box<dyn Component>) -> Self {
        Self {
            id,
            name: component.type_name().to_owned(),
            component: Some(component),
        }
    }

    /// Removes the component named `name` from `id`.
    pub fn remove(id: EntityId, name: impl Into<String>) -> Self {
        Self {
            id,
            name: name.into(),
            component: None,
        }
    }

    fn swap(&mut self, arena: &mut Arena) -> Result<(), TxnError> {
        let entity = arena.get_by_id_mut(self.id)?;
        self.component = match self.component.take() {
            Some(component) => entity.set_ext(component),
            None => entity.remove_ext(&self.name),
        };
        Ok(())
    }
}

impl ReversibleTransaction<Arena> for SetExtension {
    fn label(&self) -> String {
        format!("Edit {}", self.name)
    }

    fn apply(&mut self, arena: &mut Arena) -> Result<(), TxnError> {
        self.swap(arena)
    }

    fn revert(&mut self, arena: &mut Arena) -> Result<(), TxnError> {
        self.swap(arena)
    }
}

/// Puts another buffer of the same kind on an entity, keeping the one it
/// replaces: a picture turned, cropped or resized changes its size, which a
/// [`RasterEdit`] of rectangles cannot. Revert swaps the old one back, so
/// the entity, its id and handle stay the same.
#[derive(Debug)]
pub struct ReplaceComponent {
    id: EntityId,
    data: ComponentData,
    label: String,
}

impl ReplaceComponent {
    /// Replaces the component of `data`'s kind on `id` with `data`.
    pub fn new(id: EntityId, data: impl Into<ComponentData>, label: impl Into<String>) -> Self {
        Self {
            id,
            data: data.into(),
            label: label.into(),
        }
    }

    fn swap(&mut self, arena: &mut Arena) -> Result<(), TxnError> {
        let entity = arena.get_by_id_mut(self.id)?;
        let kind = self.data.kind();
        let slot = entity
            .component_mut(kind)
            .ok_or_else(|| TxnError::new(format!("the entity has no {kind:?} to replace")))?;
        std::mem::swap(slot, &mut self.data);
        Ok(())
    }

    /// Clears the fine part of the pixels whose bytes changed, when the
    /// new raster was made from the old one by a tool that wrote bytes
    /// alone: it still shares the old one's fine part.
    fn heal(&self, arena: &mut Arena) {
        let ComponentData::RasterTile2D(old) = &self.data else {
            return;
        };
        let left_behind = |new: &RasterTile2D| {
            new.shares_fine_with(old)
                && !new.shares_pixels_with(old)
                && new.format() == old.format()
        };
        let Ok(entity) = arena.get_by_id(self.id) else {
            return;
        };
        if !entity
            .component(ComponentKind::RasterTile2D)
            .and_then(ComponentData::as_raster)
            .is_some_and(left_behind)
        {
            return;
        }
        let Ok(entity) = arena.get_by_id_mut(self.id) else {
            return;
        };
        let Some(ComponentData::RasterTile2D(new)) =
            entity.component_mut(ComponentKind::RasterTile2D)
        else {
            return;
        };
        let whole = [0, 0, new.width(), new.height()];
        let (Some(before), Some(after), Some(mut fine)) =
            (old.bytes(), new.bytes(), new.read_fine(whole))
        else {
            return;
        };
        if heal(&mut fine, before, after, new.format().channels()) {
            new.write_fine(whole, &fine);
        }
    }
}

impl ReversibleTransaction<Arena> for ReplaceComponent {
    fn label(&self) -> String {
        self.label.clone()
    }

    fn apply(&mut self, arena: &mut Arena) -> Result<(), TxnError> {
        self.swap(arena)?;
        self.heal(arena);
        Ok(())
    }

    fn settle(&mut self, arena: &mut Arena) {
        self.heal(arena);
    }

    fn revert(&mut self, arena: &mut Arena) -> Result<(), TxnError> {
        self.swap(arena)
    }

    fn held(&self) -> usize {
        self.data.held()
    }
}

/// The fine part of a [`RasterPatch`]: what the 16-bit samples of its
/// rectangle hold beyond the bytes, before and after.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FinePatch {
    /// The rectangle's fine part before the edit, row by row.
    pub before: Vec<i8>,
    /// The rectangle's fine part after the edit, row by row.
    pub after: Vec<i8>,
}

/// One rectangle of an 8-bit raster, before and after an edit.
///
/// A tool that writes 16-bit samples gives the fine part as well. One
/// that knows bytes alone gives none; on a raster that has a fine part the
/// edit then adds it itself, cleared where the bytes changed, so an old
/// tool never leaves half of a pixel behind and undo restores it exactly.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RasterPatch {
    /// Left edge, in pixels.
    pub x: u32,
    /// Top edge, in pixels.
    pub y: u32,
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// The rectangle's bytes before the edit, row by row.
    pub before: Vec<u8>,
    /// The rectangle's bytes after the edit, row by row.
    pub after: Vec<u8>,
    /// The fine part of 16-bit samples, when the tool wrote them.
    pub fine: Option<Box<FinePatch>>,
}

impl RasterPatch {
    /// The memory its pixels take, in bytes.
    #[must_use]
    pub fn held(&self) -> usize {
        let fine = |fine: &FinePatch| fine.before.len() + fine.after.len();
        self.before.len() + self.after.len() + self.fine.as_deref().map_or(0, fine)
    }

    /// Copies a rectangle of `raster`, row by row. `None` if the raster is
    /// not 8-bit or the rectangle does not fit inside it.
    #[must_use]
    pub fn read(raster: &RasterTile2D, x: u32, y: u32, width: u32, height: u32) -> Option<Vec<u8>> {
        let (stride, pixel, row) = patch_layout(raster, x, y, width, height)?;
        if raster.is_blank_over([x, y, x + width, y + height]) {
            return Some(vec![0; row * height as usize]);
        }
        let bytes = raster.bytes()?;
        let mut out = Vec::with_capacity(row * height as usize);
        for line in 0..height as usize {
            let at = (y as usize + line) * stride + x as usize * pixel;
            out.extend_from_slice(&bytes[at..at + row]);
        }
        Some(out)
    }

    /// A patch of `before` and the rectangle as `raster` holds it now (after
    /// an edit that already happened in place). `None` as for [`Self::read`]
    /// or if `before` has the wrong length.
    #[must_use]
    pub fn capture(
        raster: &RasterTile2D,
        [x, y, width, height]: [u32; 4],
        before: Vec<u8>,
    ) -> Option<Self> {
        let after = Self::read(raster, x, y, width, height)?;
        (after.len() == before.len()).then_some(Self {
            x,
            y,
            width,
            height,
            before,
            after,
            fine: None,
        })
    }

    /// A patch of what `rect` (`[x, y, width, height]`) holds in `before`
    /// and in `after`, two states of one raster, with the fine part when
    /// either has one. `None` as for [`Self::read`], or when the two
    /// differ in size or format.
    #[must_use]
    pub fn between(
        before: &RasterTile2D,
        after: &RasterTile2D,
        [x, y, width, height]: [u32; 4],
    ) -> Option<Self> {
        if [before.width(), before.height()] != [after.width(), after.height()]
            || before.format() != after.format()
        {
            return None;
        }
        let mut patch = Self {
            x,
            y,
            width,
            height,
            before: Self::read(before, x, y, width, height)?,
            after: Self::read(after, x, y, width, height)?,
            fine: None,
        };
        // A fine part both still share was not written: the edit clears
        // it where the bytes changed.
        if (before.fine().is_some() || after.fine().is_some()) && !before.shares_fine_with(after) {
            let rect = [x, y, width, height];
            let zeros = || vec![0; patch.before.len()];
            patch.fine = Some(Box::new(FinePatch {
                before: before.read_fine(rect).unwrap_or_else(zeros),
                after: after.read_fine(rect).unwrap_or_else(zeros),
            }));
        }
        Some(patch)
    }

    /// A patch of `before`, what `raster` held in `rect` before a tool
    /// that writes 16-bit samples ([`RasterTile2D::cut`]), and what it
    /// holds there now. `None` when the sizes do not fit.
    #[must_use]
    pub fn capture_cut(
        raster: &RasterTile2D,
        rect: [u32; 4],
        before: &RasterTile2D,
    ) -> Option<Self> {
        let after = raster.cut(rect)?;
        Self::between(before, &after, [0, 0, rect[2], rect[3]]).map(|patch| Self {
            x: rect[0],
            y: rect[1],
            ..patch
        })
    }

    /// `true` if the patch changes nothing.
    #[must_use]
    pub fn is_same(&self) -> bool {
        self.before == self.after
            && self
                .fine
                .as_ref()
                .is_none_or(|fine| fine.before == fine.after)
    }

    /// `[x, y, width, height]`.
    fn rect(&self) -> [u32; 4] {
        [self.x, self.y, self.width, self.height]
    }

    /// Adds the fine part a tool of 8 bits did not give, from what
    /// `raster` holds, cleared where the patch changes bytes. Nothing on a
    /// raster without one, and nothing when the patch gave it.
    fn heal(&mut self, raster: &RasterTile2D) {
        if self.fine.is_some() || raster.fine().is_none() || self.before.len() != self.after.len() {
            return;
        }
        let Some(before) = raster.read_fine(self.rect()) else {
            return;
        };
        let mut after = before.clone();
        if heal(
            &mut after,
            &self.before,
            &self.after,
            raster.format().channels(),
        ) {
            self.fine = Some(Box::new(FinePatch { before, after }));
        }
    }

    fn write(&self, raster: &mut RasterTile2D, after: bool) -> Result<(), TxnError> {
        let (stride, pixel, row) = patch_layout(raster, self.x, self.y, self.width, self.height)
            .ok_or_else(|| TxnError::new("the patch does not fit the raster"))?;
        let source = if after { &self.after } else { &self.before };
        if source.len() != row * self.height as usize {
            return Err(TxnError::new("the patch has the wrong size"));
        }
        // Only the tiles under the patch change, so a save after an undo
        // re-encodes no other tile.
        let bytes = raster
            .bytes_mut_in([self.x, self.y, self.width, self.height])
            .ok_or_else(|| TxnError::new("the raster is not 8-bit"))?;
        for line in 0..self.height as usize {
            let at = (self.y as usize + line) * stride + self.x as usize * pixel;
            bytes[at..at + row].copy_from_slice(&source[line * row..(line + 1) * row]);
        }
        if let Some(fine) = &self.fine {
            let source = if after { &fine.after } else { &fine.before };
            if !raster.write_fine(self.rect(), source) {
                return Err(TxnError::new("the patch has the wrong size"));
            }
        }
        Ok(())
    }
}

/// Row stride, bytes per pixel and bytes per patch row, if the rectangle
/// fits an 8-bit raster.
fn patch_layout(
    raster: &RasterTile2D,
    x: u32,
    y: u32,
    width: u32,
    height: u32,
) -> Option<(usize, usize, usize)> {
    let fits = width > 0
        && height > 0
        && x.checked_add(width)
            .is_some_and(|right| right <= raster.width())
        && y.checked_add(height)
            .is_some_and(|bottom| bottom <= raster.height());
    if !fits || raster.format() == PixelFormat::RgbaF32 {
        return None;
    }
    let pixel = raster.format().bytes_per_pixel();
    Some((
        raster.width() as usize * pixel,
        pixel,
        width as usize * pixel,
    ))
}

/// Pixels an edit changed in one entity's raster base: a brush stroke, a
/// fill or a filter. Only the touched rectangles are stored, before and
/// after; apply writes `after`, revert writes `before`. Usually recorded
/// with [`crate::UndoStack::record`] once the edit happened in place.
#[derive(Clone, Debug)]
pub struct RasterEdit {
    id: EntityId,
    label: String,
    patches: Vec<RasterPatch>,
}

impl RasterEdit {
    /// An edit of the raster of `id`.
    pub fn new(id: EntityId, label: impl Into<String>, patches: Vec<RasterPatch>) -> Self {
        Self {
            id,
            label: label.into(),
            patches,
        }
    }

    /// The edited entity.
    #[must_use]
    pub fn id(&self) -> EntityId {
        self.id
    }

    /// The changed rectangles.
    #[must_use]
    pub fn patches(&self) -> &[RasterPatch] {
        &self.patches
    }

    /// `true` if nothing changed.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.patches.is_empty()
    }

    fn write(&mut self, arena: &mut Arena, after: bool) -> Result<(), TxnError> {
        let entity = arena.get_by_id_mut(self.id)?;
        let Some(ComponentData::RasterTile2D(raster)) =
            entity.component_mut(ComponentKind::RasterTile2D)
        else {
            return Err(TxnError::new("the entity has no raster"));
        };
        // Check every patch first, so a bad one changes nothing.
        for patch in &self.patches {
            patch_layout(raster, patch.x, patch.y, patch.width, patch.height)
                .ok_or_else(|| TxnError::new("the patch does not fit the raster"))?;
        }
        if self.write_wide(raster, after) {
            return Ok(());
        }
        if after {
            for patch in &mut self.patches {
                patch.heal(raster);
                patch.write(raster, true)?;
            }
        } else {
            for patch in self.patches.iter().rev() {
                patch.write(raster, false)?;
            }
        }
        Ok(())
    }
}

impl RasterEdit {
    /// Writes a large edit (a stroke of a big brush over a big canvas) on
    /// several cores, each a band of the raster's rows. `false`, and
    /// nothing done, for a small one and for one with 16-bit samples.
    /// Every patch was checked to fit `raster`.
    fn write_wide(&self, raster: &mut RasterTile2D, after: bool) -> bool {
        let (stride, pixel) = (
            raster.width() as usize * raster.format().bytes_per_pixel(),
            raster.format().bytes_per_pixel(),
        );
        let source = |patch: &'_ RasterPatch| -> usize {
            if after {
                patch.after.len()
            } else {
                patch.before.len()
            }
        };
        let whole = |patch: &RasterPatch| {
            patch.fine.is_none()
                && source(patch) == patch.width as usize * patch.height as usize * pixel
        };
        if self.patches.iter().map(source).sum::<usize>() < crate::pixels::LARGE
            || raster.fine().is_some()
            || !self.patches.iter().all(whole)
        {
            return false;
        }
        let Some(bytes) = raster.bytes_mut_over(self.patches.iter().map(RasterPatch::rect)) else {
            return false;
        };
        let rows = crate::pixels::TILE_SIZE as usize;
        // The patches each band has a part of, in order.
        let mut parts = vec![Vec::new(); bytes.len().div_ceil(rows * stride)];
        for (index, patch) in self.patches.iter().enumerate() {
            let (top, end) = (patch.y as usize, (patch.y + patch.height) as usize);
            for part in &mut parts[top / rows..end.div_ceil(rows)] {
                part.push(index);
            }
        }
        crate::pixels::in_bands(bytes, rows * stride, |index, band| {
            let top = index * rows;
            let end = top + band.len() / stride;
            // In the order one core would write them: where patches lie on
            // each other the last one stays.
            let write = |index: &usize| {
                let patch = &self.patches[*index];
                let source = if after { &patch.after } else { &patch.before };
                let (y, row) = (patch.y as usize, patch.width as usize * pixel);
                for line in y.max(top)..(y + patch.height as usize).min(end) {
                    let at = (line - top) * stride + patch.x as usize * pixel;
                    let from = (line - y) * row;
                    band[at..at + row].copy_from_slice(&source[from..from + row]);
                }
            };
            if after {
                parts[index].iter().for_each(write);
            } else {
                parts[index].iter().rev().for_each(write);
            }
        });
        true
    }
}

impl ReversibleTransaction<Arena> for RasterEdit {
    fn label(&self) -> String {
        self.label.clone()
    }

    fn apply(&mut self, arena: &mut Arena) -> Result<(), TxnError> {
        self.write(arena, true)
    }

    fn revert(&mut self, arena: &mut Arena) -> Result<(), TxnError> {
        self.write(arena, false)
    }

    /// The bytes are in place already; the fine part of a pixel an 8-bit
    /// tool changed is cleared here.
    fn settle(&mut self, arena: &mut Arena) {
        let fine = arena
            .get_by_id(self.id)
            .ok()
            .and_then(|entity| entity.component(ComponentKind::RasterTile2D))
            .and_then(ComponentData::as_raster)
            .is_some_and(|raster| raster.fine().is_some());
        if !fine || self.patches.iter().all(|patch| patch.fine.is_some()) {
            return;
        }
        let Ok(entity) = arena.get_by_id_mut(self.id) else {
            return;
        };
        let Some(ComponentData::RasterTile2D(raster)) =
            entity.component_mut(ComponentKind::RasterTile2D)
        else {
            return;
        };
        for patch in &mut self.patches {
            if patch.fine.is_none() {
                patch.heal(raster);
                if let Some(fine) = &patch.fine {
                    raster.write_fine(patch.rect(), &fine.after);
                }
            }
        }
    }

    fn held(&self) -> usize {
        self.patches.iter().map(RasterPatch::held).sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CHILD, OpaqueComponent, TimeSpan, UndoStack};

    #[test]
    fn a_set_step_reads_as_words_not_as_a_key() {
        assert_eq!(readable_key("sue_paint.tool_size"), "tool size");
        assert_eq!(readable_key("opacity"), "opacity");
        assert_eq!(readable_key("paint:line-width"), "line width");
        let id = EntityId::from_u128(7);
        assert_eq!(
            SetProperty::new(id, "sue_picture.blend_mode", 1.0).label(),
            "Set blend mode"
        );
    }

    #[test]
    fn a_replaced_component_comes_back_exactly_under_the_same_id() {
        let mut arena = Arena::new();
        let wide = RasterTile2D::new(4, 2, PixelFormat::Rgba8).unwrap();
        let handle = arena.spawn("photo", wide.clone());
        let id = arena.get(handle).unwrap().id();
        let tall = RasterTile2D::new(2, 4, PixelFormat::Rgba8).unwrap();
        let mut history = UndoStack::new();
        history
            .apply(&mut arena, ReplaceComponent::new(id, tall, "Rotate"))
            .unwrap();
        let size = |arena: &Arena| {
            let raster = arena
                .get(handle)
                .unwrap()
                .component(ComponentKind::RasterTile2D)
                .and_then(ComponentData::as_raster)
                .unwrap();
            (raster.width(), raster.height())
        };
        assert_eq!(size(&arena), (2, 4));
        history.undo(&mut arena).unwrap();
        assert_eq!(size(&arena), (4, 2));
        assert_eq!(arena.handle_of(id), Some(handle));
        history.redo(&mut arena).unwrap();
        assert_eq!(size(&arena), (2, 4));
        // An entity without that kind refuses, and nothing changes.
        let text = arena.spawn("note", StringBuffer::from("hi".to_owned()));
        let text_id = arena.get(text).unwrap().id();
        assert!(
            history
                .apply(&mut arena, ReplaceComponent::new(text_id, wide, "Oops"))
                .is_err()
        );
    }

    /// A large edit goes to several cores and leaves what one would: where
    /// patches lie on each other the last stays, undo restores every
    /// byte, and only the tiles written count as changed.
    #[test]
    fn a_large_edit_writes_and_undoes_exactly() {
        let [width, height] = [2000_u32, 1700];
        let blank = RasterTile2D::blank(width, height, PixelFormat::Rgba8).unwrap();
        let first = RasterPatch::read(&blank, 1990, 1690, 10, 10).unwrap();
        assert!(first.iter().all(|byte| *byte == 0));
        let mut arena = Arena::new();
        let layer = arena.spawn("layer", blank);
        let id = arena.get(layer).unwrap().id();
        let raster = |arena: &Arena| {
            let entity = arena.get(layer).unwrap();
            let part = entity.component(ComponentKind::RasterTile2D).unwrap();
            part.as_raster().unwrap().clone()
        };
        let patch = |[x, y, w, h]: [u32; 4], before: u8, after: u8| RasterPatch {
            x,
            y,
            width: w,
            height: h,
            before: vec![before; (w * h * 4) as usize],
            after: vec![after; (w * h * 4) as usize],
            fine: None,
        };
        let patches = vec![
            patch([0, 0, 1600, 1500], 0, 7),
            patch([700, 250, 900, 1300], 7, 9),
            // Below the first: 1,500 is its last row.
            patch([3, 1600, 10, 90], 0, 11),
        ];
        assert!(patches.iter().map(|p| p.after.len()).sum::<usize>() > crate::pixels::LARGE);
        let start = raster(&arena);
        let mut expected = vec![0_u8; (width * height * 4) as usize];
        for patch in &patches {
            for y in patch.y..patch.y + patch.height {
                let at = ((y * width + patch.x) * 4) as usize;
                expected[at..at + patch.width as usize * 4].fill(patch.after[0]);
            }
        }
        let mut edit = RasterEdit::new(id, "Stroke", patches);
        edit.apply(&mut arena).unwrap();
        let painted = raster(&arena);
        assert!(painted.bytes().unwrap() == expected);
        assert!(!painted.is_blank_over([0, 0, 300, 300]));
        assert!(painted.is_blank_over([1800, 0, 2000, 1700]));
        // `painted` still holds the pixels, as a save does: undo writes a
        // copy of its own.
        edit.revert(&mut arena).unwrap();
        assert!(painted.bytes().unwrap() == expected);
        // 1,500 to 1,550 of the second patch was clear before it.
        let undone = raster(&arena);
        for y in 0..height {
            for x in (0..width).step_by(13) {
                let at = ((y * width + x) * 4) as usize;
                let was = if (700..1600).contains(&x) && (1500..1550).contains(&y) {
                    7
                } else {
                    0
                };
                assert_eq!(undone.bytes().unwrap()[at], was, "{x}, {y}");
            }
        }
        assert_eq!(start.tile_revisions().len(), undone.tile_revisions().len());
        edit.apply(&mut arena).unwrap();
        assert!(raster(&arena).bytes().unwrap() == expected);
    }

    #[test]
    fn raster_edits_store_only_their_rectangles_and_undo_exactly() {
        let mut arena = Arena::new();
        let pixels = (0..8 * 6 * 4).map(|byte| byte as u8).collect::<Vec<_>>();
        let raster = RasterTile2D::from_bytes(8, 6, PixelFormat::Rgba8, pixels.clone()).unwrap();
        let layer = arena.spawn("layer", raster);
        let id = arena.get(layer).unwrap().id();
        let bytes = |arena: &Arena| {
            arena
                .get(layer)
                .unwrap()
                .component(ComponentKind::RasterTile2D)
                .unwrap()
                .as_raster()
                .unwrap()
                .bytes()
                .unwrap()
                .to_vec()
        };
        // Paint a 3 by 2 rectangle in place, keeping what was there.
        let before = {
            let tile = arena.get(layer).unwrap();
            let raster = tile.component(ComponentKind::RasterTile2D).unwrap();
            RasterPatch::read(raster.as_raster().unwrap(), 2, 1, 3, 2).unwrap()
        };
        let patch = {
            let entity = arena.get_mut(layer).unwrap();
            let Some(ComponentData::RasterTile2D(raster)) =
                entity.component_mut(ComponentKind::RasterTile2D)
            else {
                panic!("no raster");
            };
            let bytes = raster.bytes_mut().unwrap();
            for y in 1..3 {
                for x in 2..5 {
                    bytes[(y * 8 + x) * 4..(y * 8 + x) * 4 + 4].copy_from_slice(&[9, 9, 9, 9]);
                }
            }
            RasterPatch::capture(raster, [2, 1, 3, 2], before).unwrap()
        };
        assert_eq!(patch.after.len(), 3 * 2 * 4);
        let painted = bytes(&arena);
        let mut history = UndoStack::new();
        history.record(RasterEdit::new(id, "Stroke", vec![patch]));
        history.undo(&mut arena).unwrap();
        assert_eq!(bytes(&arena), pixels, "undo restores every byte");
        history.redo(&mut arena).unwrap();
        assert_eq!(bytes(&arena), painted, "redo paints it again");
        assert_eq!(history.history(), vec!["Stroke"]);

        // A patch outside the raster is refused and changes nothing.
        let wild = RasterPatch {
            x: 6,
            y: 0,
            width: 4,
            height: 1,
            before: vec![0; 16],
            after: vec![1; 16],
            fine: None,
        };
        let mut edit = RasterEdit::new(id, "Bad", vec![wild]);
        assert!(edit.apply(&mut arena).is_err());
        assert_eq!(bytes(&arena), painted);
        assert!(
            RasterPatch::read(
                &RasterTile2D::new(2, 2, PixelFormat::RgbaF32).unwrap(),
                0,
                0,
                1,
                1
            )
            .is_none()
        );
    }

    fn text(arena: &Arena, handle: AssetHandle) -> &str {
        arena.get(handle).unwrap().string_buffer().unwrap().as_str()
    }

    #[test]
    fn text_edits_round_trip_through_the_undo_tree() {
        let mut arena = Arena::new();
        let doc = arena.spawn("doc", StringBuffer::from("Faust"));
        let mut history = UndoStack::new();
        history
            .apply(&mut arena, InsertText::new(doc, 5, "ian"))
            .unwrap();
        history
            .apply(&mut arena, DeleteText::new(doc, 0..1))
            .unwrap();
        assert_eq!(text(&arena, doc), "austian");
        history.undo(&mut arena).unwrap();
        assert_eq!(text(&arena, doc), "Faustian");
        history.undo(&mut arena).unwrap();
        assert_eq!(text(&arena, doc), "Faust");
        history.redo(&mut arena).unwrap();
        history.redo(&mut arena).unwrap();
        assert_eq!(text(&arena, doc), "austian");
        assert_eq!(
            history.history(),
            vec!["Insert 3 character(s)", "Delete 1 byte(s)"]
        );
    }

    #[test]
    fn grouped_typing_undoes_and_redoes_as_one_step() {
        let mut arena = Arena::new();
        let note = arena.spawn("note", StringBuffer::from("ab".to_owned()));
        // The editor already typed "X" at 1 and deleted "b" (now at 2).
        arena
            .get_mut(note)
            .unwrap()
            .string_buffer_mut()
            .unwrap()
            .insert(1, "X")
            .unwrap();
        arena
            .get_mut(note)
            .unwrap()
            .string_buffer_mut()
            .unwrap()
            .remove(2..3)
            .unwrap();
        let mut group = TextEdits::new(note);
        group.push(TextOp::Insert {
            offset: 1,
            text: "X".to_owned(),
        });
        group.push(TextOp::Delete {
            offset: 2,
            text: "b".to_owned(),
        });
        let mut history: UndoStack<Arena> = UndoStack::new();
        history.record(group);
        assert_eq!(text(&arena, note), "aX");
        history.undo(&mut arena).unwrap();
        assert_eq!(text(&arena, note), "ab");
        history.redo(&mut arena).unwrap();
        assert_eq!(text(&arena, note), "aX");
    }

    #[test]
    fn invalid_edits_leave_text_untouched() {
        let mut arena = Arena::new();
        let doc = arena.spawn("doc", StringBuffer::from("é"));
        let mut history = UndoStack::new();
        assert!(
            history
                .apply(&mut arena, InsertText::new(doc, 1, "x"))
                .is_err()
        );
        assert!(
            history
                .apply(&mut arena, DeleteText::new(doc, 0..1))
                .is_err()
        );
        assert_eq!(text(&arena, doc), "é");
        assert!(history.is_empty());
    }

    #[test]
    fn projections_attach_and_detach_reversibly() {
        let mut arena = Arena::new();
        let doc = arena.spawn("script", StringBuffer::from("INT. LAB - NIGHT"));
        let mut history = UndoStack::new();
        let span = TimeSpan::from_seconds(0.0, 5.0).unwrap();
        history
            .apply(
                &mut arena,
                AttachProjection::new(doc, Projection::Timeline, span),
            )
            .unwrap();
        assert!(
            arena
                .get(doc)
                .unwrap()
                .projections()
                .contains(Projection::Timeline)
        );
        history.undo(&mut arena).unwrap();
        assert!(
            !arena
                .get(doc)
                .unwrap()
                .projections()
                .contains(Projection::Timeline)
        );
        history.redo(&mut arena).unwrap();
        let entity = arena.get(doc).unwrap();
        let attached = entity.component(ComponentKind::TimeSpan).unwrap();
        assert_eq!(attached.as_time_span(), Some(span));
    }

    #[test]
    fn generic_edits_undo_and_redo_by_id() {
        let mut arena = Arena::new();
        let mut history = UndoStack::new();
        let folder = Entity::empty("Album", "sue.folder");
        let folder_id = folder.id();
        history.apply(&mut arena, SpawnEntity::new(folder)).unwrap();
        let song = Entity::new("Song", StringBuffer::from("la la"));
        let song_id = song.id();
        history
            .apply(
                &mut arena,
                SpawnEntity::new(song).with_relation(Relation::new(folder_id, CHILD, song_id)),
            )
            .unwrap();
        history
            .apply(&mut arena, SetProperty::new(song_id, "audio.bpm", 120.0))
            .unwrap();
        history
            .apply(&mut arena, SetMeta::new(song_id, "source", "a.wav"))
            .unwrap();
        history
            .apply(&mut arena, Rename::new(song_id, "Hit"))
            .unwrap();
        history
            .apply(
                &mut arena,
                SetExtension::set(
                    song_id,
                    OpaqueComponent {
                        type_name: "x.y".into(),
                        version: 1,
                        bytes: vec![1],
                    },
                ),
            )
            .unwrap();
        let after = arena.get_by_id(song_id).unwrap().clone();
        assert_eq!(after.name(), "Hit");
        assert_eq!(after.properties().f64("audio.bpm"), Some(120.0));
        assert!(after.ext_named("x.y").is_some());

        // Delete the folder: its child link goes with it and comes back.
        history
            .apply(&mut arena, DespawnEntity::new(folder_id))
            .unwrap();
        assert!(arena.relations().is_empty());
        history.undo(&mut arena).unwrap();
        assert_eq!(arena.relations().children(folder_id), vec![song_id]);

        while history.undo(&mut arena).unwrap() {}
        assert!(arena.is_empty());
        while history.redo(&mut arena).unwrap() {}
        assert_eq!(arena.get_by_id(song_id).unwrap(), &after);
        assert!(arena.get_by_id(folder_id).is_err(), "the delete was redone");
        history.undo(&mut arena).unwrap();
        assert_eq!(arena.relations().parent(song_id, CHILD), Some(folder_id));
    }

    #[test]
    fn relations_and_batches_are_atomic() {
        let mut arena = Arena::new();
        let a = arena.insert(Entity::empty("a", "sue.group"));
        let b = arena.insert(Entity::empty("b", "sue.group"));
        let (a, b) = (arena.get(a).unwrap().id(), arena.get(b).unwrap().id());
        let mut history = UndoStack::new();
        history
            .apply(&mut arena, Relate::new(Relation::new(a, CHILD, b)))
            .unwrap();
        // The second step would make a cycle, so the whole batch fails.
        let batch = Batch::new("Bad")
            .then(SetProperty::new(a, "k", 1))
            .then(Relate::new(Relation::new(b, CHILD, a)));
        assert!(history.apply(&mut arena, batch).is_err());
        assert!(arena.get_by_id(a).unwrap().property("k").is_none());
        history
            .apply(&mut arena, Unrelate::new(a, CHILD, b))
            .unwrap();
        assert!(arena.relations().is_empty());
        history.undo(&mut arena).unwrap();
        history.undo(&mut arena).unwrap();
        assert!(arena.relations().is_empty());
        assert!(
            history
                .apply(&mut arena, Unrelate::new(a, CHILD, b))
                .is_err()
        );
    }

    #[test]
    fn mismatched_projection_is_rejected_without_losing_the_component() {
        let mut arena = Arena::new();
        let doc = arena.spawn("doc", StringBuffer::new());
        let mut txn = AttachProjection::new(doc, Projection::Audio, StringBuffer::new());
        assert!(txn.apply(&mut arena).is_err());
        assert!(txn.component.is_some());
    }
}
