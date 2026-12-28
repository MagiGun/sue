//! Bake tracked regions as ordinary, editable masked fill layers. Each
//! belongs to a drawing and a pin, independent of names, frame numbers
//! and repeated exposures. Swatch links use the project palette's history.

use std::collections::{HashMap, HashSet};

use sha2::{Digest, Sha256};
use sue_core::txn::{Relate, Rename, ReplaceComponent, SetProperty, SpawnEntity};
use sue_core::{
    Arena, CHILD, Color, Entity, EntityId, OrderKey, PixelFormat, RasterTile2D, Relation, Value,
};
use sue_model::{
    class,
    picture::{self, LayerStyle},
};

use crate::anim::{self, cels, setup};
use crate::doc::{self, Edit, swatches};

mod clear;
mod sparse;

const TAG: &str = "anim.color_pin.fill";
const VERSION: i64 = 1;

/// One pin's resolved region on one distinct drawing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fill {
    /// Source ink raster, including when it lives inside a folder cel.
    pub ink: EntityId,
    /// Stable pin number within the drawing.
    pub id: u32,
    /// Straight sRGB with alpha. Also the fallback for a missing swatch.
    pub color: [u8; 4],
    /// A project color by its saved identity.
    pub swatch: Option<EntityId>,
    /// Non-overlapping ink-local rows [y, first x, exclusive end x].
    pub spans: Vec<[u32; 3]>,
}

pub(crate) fn owner(entity: &Entity) -> Option<(EntityId, u32)> {
    let Value::List(data) = entity.property(TAG)? else {
        return None;
    };
    let [Value::Int(VERSION), Value::Entity(ink), Value::Int(pin), ..] = data.as_slice() else {
        return None;
    };
    Some((*ink, u32::try_from(*pin).ok()?))
}

/// Generated flats are skipped when making a new, empty drawing.
pub(crate) fn is_pin_fill(entity: &Entity) -> bool {
    entity.class() == doc::FILL_LAYER && owner(entity).is_some()
}

fn ink_layer(arena: &Arena, id: EntityId) -> bool {
    arena.get_by_id(id).is_ok_and(|e| {
        let style = LayerStyle::of(e);
        matches!(
            e.class(),
            class::LAYER | class::IMAGE | crate::vector::CLASS
        ) && style.visible
            && style.opacity > 0.0
            && !style.clip
            && doc::raster(arena, id).is_some_and(|r| r.format() == PixelFormat::Rgba8)
    })
}

/// Find the ink even after a raster became a folder cel. In an existing
/// folder prefer a previous pin target, then a single reference layer.
/// Ambiguous artwork needs an explicit choice by the caller.
#[must_use]
pub fn ink_for_cel(arena: &Arena, cel: EntityId) -> Option<EntityId> {
    if !doc::is_folder(arena, cel) {
        return ink_layer(arena, cel).then_some(cel);
    }
    let page = picture::picture_of(arena, cel)?;
    let mut pending = vec![cel];
    let mut seen = HashSet::new();
    let mut tagged = HashSet::new();
    let mut inks = Vec::new();
    while let Some(id) = pending.pop() {
        if !seen.insert(id) || picture::picture_of(arena, id) != Some(page) {
            return None;
        }
        let entity = arena.get_by_id(id).ok()?;
        if doc::is_folder(arena, id) {
            if LayerStyle::of(entity).visible && !anim::is_animation_folder(arena, id) {
                pending.extend(arena.relations().targets(id, doc::MEMBER));
            }
        } else if let Some((ink, _)) = owner(entity) {
            tagged.insert(ink);
        } else if ink_layer(arena, id) {
            inks.push(id);
        }
    }
    if !tagged.is_empty() {
        inks.retain(|id| tagged.contains(id));
    } else if inks.len() > 1 {
        inks.retain(|&id| doc::is_reference(arena, id));
    }
    match inks.as_slice() {
        [ink] => Some(*ink),
        _ => None,
    }
}

/// The single generated fill beside this ink. A manual duplicate with
/// the same tags is ambiguous and must never be selected by stack order.
#[must_use]
pub fn result_for(arena: &Arena, ink: EntityId, pin: u32) -> Option<EntityId> {
    let folder = doc::folder_of(arena, ink)?;
    let members = arena.relations().targets(folder, doc::MEMBER);
    let mut matches = members.into_iter().filter(|&id| {
        arena
            .get_by_id(id)
            .is_ok_and(|e| e.class() == doc::FILL_LAYER && owner(e) == Some((ink, pin)))
    });
    let first = matches.next()?;
    matches.next().is_none().then_some(first)
}

/// Keep just the occupied rectangle. Outside a layer mask the cover is
/// zero. A small eye or button should not allocate a page per drawing.
struct Region {
    tile: RasterTile2D,
    at: [i64; 2],
    color: Color,
    link: Option<EntityId>,
}

pub(crate) fn original_result(
    arena: &Arena,
    folder: EntityId,
    id: EntityId,
    ink: EntityId,
    pin: u32,
) -> bool {
    Region::original(arena, folder, id, ink, pin).is_some()
}

impl Region {
    fn new(arena: &Arena, fill: &Fill) -> Option<Self> {
        let source = doc::raster(arena, fill.ink)?;
        let offset = LayerStyle::of(arena.get_by_id(fill.ink).ok()?).offset;
        let [mut top, mut left, mut right] = *fill.spans.first()?;
        let mut bottom = top;
        for &[y, x0, x1] in &fill.spans {
            if x0 >= x1 || x1 > source.width() || y >= source.height() {
                return None;
            }
            top = top.min(y);
            bottom = bottom.max(y);
            left = left.min(x0);
            right = right.max(x1);
        }
        let width = right - left;
        let mut tile = RasterTile2D::new(width, bottom - top + 1, PixelFormat::Gray8).ok()?;
        let pixels = tile.bytes_mut()?;
        for &[y, x0, x1] in &fill.spans {
            let start = (y - top) as usize * width as usize + (x0 - left) as usize;
            let row = pixels.get_mut(start..start + (x1 - x0) as usize)?;
            if row.contains(&255) {
                return None;
            }
            row.fill(255);
        }
        let [r, g, b, alpha] = fill.color;
        let color = Color {
            alpha: f32::from(alpha) / 255.0,
            ..Color::srgb8(r, g, b)
        };
        let at = [
            offset[0].checked_add(i64::from(left))?,
            offset[1].checked_add(i64::from(top))?,
        ];
        let link = fill
            .swatch
            .filter(|&id| swatches::color(arena, id).is_some());
        Some(Self {
            tile,
            at,
            color,
            link,
        })
    }

    // Record only what the next run may replace. A manual mask repaint,
    // move or relink needs the artist's attention. Renames, opacity and
    // changes to a shared swatch leave this proof intact. Entity values
    // are remapped by Duplicate Cel and project copies.
    fn tag(&self, ink: EntityId, pin: u32, mask: EntityId) -> Option<Value> {
        Some(Value::List(vec![
            Value::Int(VERSION),
            Value::Entity(ink),
            Value::from(pin),
            Value::Entity(mask),
            Value::Color(self.color),
            Value::List(self.link.into_iter().map(Value::Entity).collect()),
            Value::Int(self.at[0]),
            Value::Int(self.at[1]),
            Value::from(self.tile.width()),
            Value::from(self.tile.height()),
            Value::Bytes(Sha256::digest(self.tile.bytes()?).to_vec()),
        ]))
    }

    fn create(
        self,
        arena: &Arena,
        page: EntityId,
        folder: EntityId,
        order: OrderKey,
        fill: &Fill,
    ) -> Option<Edit> {
        let name = tr!("color-pin-fill", value = fill.id);
        // The shared project edit checks its swatch again on redo. Put
        // the linked fill at our reserved position inside the cel.
        let (edit, id) = if let Some(swatch) = self.link {
            let (new, id) = swatches::new_fill(arena, page, None, swatch)?;
            (
                new.then(Rename::new(id, name))
                    .then(SetProperty::new(id, doc::FILL_COLOR, self.color))
                    .then(Relate::new(Relation::new(page, CHILD, id).ordered(order))),
                id,
            )
        } else {
            let layer =
                Entity::empty(name, doc::FILL_LAYER).with_property(doc::FILL_COLOR, self.color);
            let id = layer.id();
            let spawn = SpawnEntity::new(layer)
                .with_relation(Relation::new(page, CHILD, id).ordered(order));
            (Edit::new(tr!("color-pins-paint")).then(spawn), id)
        };
        let mask = EntityId::new();
        let tag = self.tag(fill.ink, fill.id, mask)?;
        let tile = Entity::new(tr!("mask"), self.tile)
            .with_id(mask)
            .with_class(doc::MASK_CLASS)
            .with_property(picture::X, self.at[0])
            .with_property(picture::Y, self.at[1]);
        Some(
            edit.then(Relate::new(Relation::new(folder, doc::MEMBER, id)))
                .then(SpawnEntity::new(tile).with_relation(Relation::new(id, doc::MASK, mask)))
                .then(SetProperty::new(id, TAG, tag)),
        )
    }

    // A repaint and a removal must agree on the original mask, ink and
    // palette link. Removal additionally protects the entire layer.
    fn original(
        arena: &Arena,
        folder: EntityId,
        id: EntityId,
        ink: EntityId,
        pin: u32,
    ) -> Option<(Self, EntityId)> {
        let layer = arena.get_by_id(id).ok()?;
        let mask = doc::mask_of(arena, id)?;
        let entity = arena.get_by_id(mask).ok()?;
        let tile = doc::raster(arena, mask)?;
        if layer.class() != doc::FILL_LAYER
            || entity.class() != doc::MASK_CLASS
            || tile.format() != PixelFormat::Gray8
            || arena.relations().sources(id, doc::MEMBER) != [folder]
            || arena.relations().targets(id, doc::MASK) != [mask]
            || arena.relations().sources(mask, doc::MASK) != [id]
            || picture::is_locked(layer)
            || picture::is_locked(entity)
            || picture::is_alpha_locked(layer)
            || picture::is_alpha_locked(entity)
            || LayerStyle::of(layer).offset != [0, 0]
            || !doc::mask_on(arena, id)
            || !doc::mask_linked(arena, id)
        {
            return None;
        }
        let Value::Color(color) = layer.property(doc::FILL_COLOR)? else {
            return None;
        };
        let old = Self {
            tile: tile.clone(),
            at: LayerStyle::of(entity).offset,
            color: *color,
            link: swatches::link(layer),
        };
        if layer.property(TAG)? != &old.tag(ink, pin, mask)? {
            return None;
        }
        Some((old, mask))
    }

    fn update(self, arena: &Arena, folder: EntityId, id: EntityId, fill: &Fill) -> Option<Edit> {
        let (old, mask) = Self::original(arena, folder, id, fill.ink, fill.id)?;
        let layer = arena.get_by_id(id).ok()?;
        let tile = &old.tile;
        let mut edit = Edit::new(tr!("color-pins-paint"));
        let tag = self.tag(fill.ink, fill.id, mask)?;
        if layer.property(TAG)? == &tag {
            return Some(edit);
        }
        if self.link != old.link {
            edit = edit.then(swatches::bind(arena, id, self.link)?);
        }
        if self.color != old.color || self.link != old.link {
            edit = edit.then(SetProperty::new(id, doc::FILL_COLOR, self.color));
        }
        if self.at != old.at {
            edit = edit
                .then(SetProperty::new(mask, picture::X, self.at[0]))
                .then(SetProperty::new(mask, picture::Y, self.at[1]));
        }
        if tile.width() != self.tile.width()
            || tile.height() != self.tile.height()
            || tile.bytes() != self.tile.bytes()
        {
            if let Some(delta) = sparse::patch(mask, tile, &self.tile) {
                edit = edit.then(delta);
            } else {
                edit = edit.then(ReplaceComponent::new(
                    mask,
                    self.tile,
                    tr!("color-pins-paint"),
                ));
            }
        }
        Some(edit.then(SetProperty::new(id, TAG, tag)))
    }
}

/// Only an exposed drawing on the active timeline can be a target. A
/// drawing may also be shared with a locked track on another timeline.
#[derive(Default)]
struct Targets {
    exposed: HashMap<EntityId, EntityId>,
    locked: HashSet<EntityId>,
}

impl Targets {
    fn read(arena: &Arena, page: EntityId) -> Option<Self> {
        let mut targets = Self::default();
        for entry in setup::timelines(arena, page) {
            let sequence = anim::timeline(arena, entry.aside.unwrap_or(page))?;
            for track in &sequence.tracks {
                if track.locked {
                    targets
                        .locked
                        .extend(anim::track_folder(track).or_else(|| setup::track_layer(track)));
                }
                if entry.aside.is_none()
                    && track.kind == anim::CELS
                    && let Some(folder) = anim::track_folder(track)
                {
                    for cel in track.clips().iter().filter_map(anim::key_cel) {
                        targets.exposed.insert(cel, folder);
                    }
                }
            }
        }
        Some(targets)
    }

    fn parent(&self, arena: &Arena, page: EntityId, ink: EntityId) -> Option<EntityId> {
        if !ink_layer(arena, ink) || !anim::motion::key_times(arena, ink).is_empty() {
            return None;
        }
        let mut exposed = false;
        for id in std::iter::once(ink).chain(doc::folders_around(arena, ink)) {
            if picture::picture_of(arena, id) != Some(page)
                || self.locked.contains(&id)
                || picture::is_locked(arena.get_by_id(id).ok()?)
                || arena.relations().sources(id, doc::MEMBER).len() > 1
            {
                return None;
            }
            if let Some(parent) = anim::cel_folder(arena, id) {
                if self.exposed.get(&id) != Some(&parent) {
                    return None;
                }
                exposed = true;
            }
        }
        doc::folder_of(arena, ink).filter(|_| exposed)
    }
}

/// Make or refresh the resolved fills as one undo step. No match by
/// layer name or pixel color. Identical exposures share one fill. An
/// invalid, ambiguous, locked or manually repainted target cancels the
/// whole batch. An unchanged batch also returns `None`.
#[must_use]
pub fn apply(arena: &Arena, picture: EntityId, fills: &[Fill]) -> Option<Edit> {
    prepare(arena, picture, fills).filter(|edit| !edit.is_empty())
}

pub(super) fn prepare(arena: &Arena, picture: EntityId, fills: &[Fill]) -> Option<Edit> {
    if fills.is_empty() || picture::is_locked(arena.get_by_id(picture).ok()?) {
        return None;
    }
    let mut wanted = HashMap::new();
    let mut groups = HashMap::<EntityId, Vec<&Fill>>::new();
    for fill in fills {
        match wanted.insert((fill.ink, fill.id), fill) {
            Some(other) if other != fill => return None,
            Some(_) => {}
            None => groups.entry(fill.ink).or_default().push(fill),
        }
    }
    let stack = doc::layers(arena, picture);
    let mut existing = HashMap::new();
    for layer in &stack {
        if let Some(key) = owner(arena.get_by_id(layer.id).ok()?)
            && wanted.contains_key(&key)
            && existing.insert(key, layer.id).is_some()
        {
            return None;
        }
    }
    let targets = Targets::read(arena, picture)?;
    let mut edit = Edit::new(tr!("color-pins-paint"));
    let mut wraps = Vec::new();
    let mut low = None;
    // Reserve order keys bottom up. For adjacent drawings the new folder
    // above the first and the flats below the second share one interval.
    for (index, layer) in stack.iter().enumerate() {
        let ink = layer.id;
        let Some(group) = groups.remove(&ink) else {
            low = Some(layer.order.clone());
            continue;
        };
        let mut folder = targets.parent(arena, picture, ink)?;
        let mut above = layer.order.clone();
        if anim::is_animation_folder(arena, folder) {
            let high = stack.get(index + 1).map(|next| &next.order);
            if high.is_some_and(|key| key <= &layer.order) {
                return None;
            }
            above = OrderKey::between(Some(&layer.order), high);
            let wrap = Entity::empty(&layer.name, class::FOLDER).with_property(doc::OPEN, true);
            let id = wrap.id();
            edit = edit
                .then(
                    SpawnEntity::new(wrap)
                        .with_relation(Relation::new(picture, CHILD, id).ordered(above.clone()))
                        .with_relation(Relation::new(folder, doc::MEMBER, id)),
                )
                .then(doc::set_folder(arena, ink, Some(id))?);
            wraps.push((ink, id));
            folder = id;
        }
        for fill in group {
            let region = Region::new(arena, fill)?;
            if let Some(&id) = existing.get(&(ink, fill.id)) {
                let update = region.update(arena, folder, id, fill)?;
                if !update.is_empty() {
                    edit = edit.then(update);
                }
            } else {
                if low.as_ref().is_some_and(|key| key >= &layer.order) {
                    return None;
                }
                let key = OrderKey::between(low.as_ref(), Some(&layer.order));
                low = Some(key.clone());
                edit = edit.then(region.create(arena, picture, folder, key, fill)?);
            }
        }
        low = Some(above);
    }
    if !wraps.is_empty() {
        edit = edit.then(cels::wrap_cels(arena, picture, &wraps)?);
    }
    groups.is_empty().then_some(edit)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::anim::cels::drawing::{self, Role};
    use crate::composite::{RenderOptions, render_view};
    use sue_core::{ReversibleTransaction, SueFile, UndoStack};

    pub(super) fn scene() -> (Arena, EntityId, EntityId, [EntityId; 2]) {
        let mut arena = Arena::new();
        let (mut edit, page) = doc::create(&doc::NewPicture {
            width: 12,
            height: 10,
            paper: None,
            ..Default::default()
        })
        .unwrap();
        edit.apply(&mut arena).unwrap();
        anim::new_timeline(&arena, page, 12, 8)
            .apply(&mut arena)
            .unwrap();
        let folder = anim::track_folder(&anim::timeline(&arena, page).unwrap().tracks[0]).unwrap();
        let [a, b] = [0, 3].map(|frame| {
            let (mut edit, id) = cels::new_cel(&arena, page, folder, frame).unwrap();
            edit.apply(&mut arena).unwrap();
            id
        });
        let seq = anim::assign(anim::timeline(&arena, page).unwrap(), 0, 2, None, folder, 8);
        let seq = anim::assign(&seq, 0, 5, Some(a), folder, 8);
        anim::set(page, seq, "Timing").apply(&mut arena).unwrap();
        (arena, page, folder, [a, b])
    }

    pub(super) fn pin(ink: EntityId, id: u32) -> Fill {
        Fill {
            ink,
            id,
            color: [255, 0, 0, 255],
            swatch: None,
            spans: vec![[2, 1, 4], [3, 1, 2], [3, 3, 4]],
        }
    }

    fn pixel(arena: &Arena, page: EntityId, frame: u32, x: u32, y: u32) -> Vec<u8> {
        let view = anim::frame_view(arena, page, frame, None, Some(false)).unwrap();
        render_view(
            arena,
            page,
            [x, y, x + 1, y + 1],
            RenderOptions::default(),
            Some(&view),
        )
    }

    #[test]
    fn two_adjacent_cels_keep_both_timelines_holds_blanks_and_drawings_in_one_undo() {
        let (mut arena, page, folder, [a, b]) = scene();
        drawing::mark(&arena, page, 0, 0, Some(Role::Key))
            .unwrap()
            .apply(&mut arena)
            .unwrap();
        let old = anim::timeline(&arena, page).unwrap().clone();
        setup::create_timeline(&arena, page, 12, 8, &setup::Settings::named("Take 2"))
            .apply(&mut arena)
            .unwrap();
        anim::set(page, old.clone(), "Same drawings")
            .apply(&mut arena)
            .unwrap();
        let other = setup::timelines(&arena, page)
            .into_iter()
            .find_map(|e| e.aside)
            .unwrap();
        let before = picture::layers(&arena, page);
        let mut blue = pin(b, 1);
        blue.color = [0, 0, 255, 255];
        let mut eye = pin(a, 2);
        eye.spans = vec![[7, 2, 4]];
        let fills = [blue, pin(a, 1), eye, pin(a, 1)];
        let edit = apply(&arena, page, &fills).unwrap();
        let mut history = UndoStack::new();
        history.apply(&mut arena, edit).unwrap();
        let [ga, gb] = [a, b].map(|ink| doc::folder_of(&arena, ink).unwrap());
        let [red, eye, blue] =
            [(a, 1), (a, 2), (b, 1)].map(|(ink, id)| result_for(&arena, ink, id).unwrap());
        assert_eq!(anim::cels(&arena, page, folder), [ga, gb]);
        assert_eq!(doc::members(&arena, page, ga), [red, eye, a]);
        assert_eq!(doc::members(&arena, page, gb), [blue, b]);
        assert_eq!(ink_for_cel(&arena, ga), Some(a));
        assert_eq!(ink_for_cel(&arena, gb), Some(b));
        assert_eq!(Role::of(arena.get_by_id(ga).unwrap()), Some(Role::Key));
        assert!(
            doc::layers(&arena, page)
                .windows(2)
                .all(|pair| pair[0].order < pair[1].order)
        );
        for owner in [page, other] {
            let now = anim::timeline(&arena, owner).unwrap();
            assert_eq!(
                anim::keys(&now.tracks[0], now.rate),
                [(0, Some(ga)), (2, None), (3, Some(gb)), (5, Some(ga))]
            );
        }
        for frame in 0..8 {
            let expected = match frame {
                2 => [0; 4],
                3 | 4 => [0, 0, 255, 255],
                _ => [255, 0, 0, 255],
            };
            assert_eq!(pixel(&arena, page, frame, 2, 2), expected);
            assert_eq!(pixel(&arena, page, frame, 2, 3), [0; 4]);
        }
        assert!(apply(&arena, page, &fills).is_none());
        assert!(history.undo(&mut arena).unwrap());
        assert_eq!(picture::layers(&arena, page), before);
        assert_eq!(Role::of(arena.get_by_id(a).unwrap()), Some(Role::Key));
        for owner in [page, other] {
            assert_eq!(anim::timeline(&arena, owner), Some(&old));
        }
        assert!(history.redo(&mut arena).unwrap());
        assert_eq!(result_for(&arena, a, 1), Some(red));
        assert_eq!(result_for(&arena, b, 1), Some(blue));
        assert!(
            doc::raster(&arena, a)
                .unwrap()
                .bytes()
                .unwrap()
                .iter()
                .all(|&v| v == 0)
        );
    }

    #[test]
    fn saved_fills_follow_project_colors_and_refresh_only_their_own_mask_in_place() {
        let (mut arena, page, _, [a, _]) = scene();
        doc::set(a, picture::X, 2_i64).apply(&mut arena).unwrap();
        doc::set(a, picture::Y, -1_i64).apply(&mut arena).unwrap();
        let (mut add, ids) =
            swatches::add(&arena, &[("Sky".into(), Color::srgb8(0, 0, 255))]).unwrap();
        add.apply(&mut arena).unwrap();
        let mut fill = pin(a, 42);
        fill.swatch = Some(ids[0]);
        apply(&arena, page, std::slice::from_ref(&fill))
            .unwrap()
            .apply(&mut arena)
            .unwrap();
        let layer = result_for(&arena, a, 42).unwrap();
        let mask = doc::mask_of(&arena, layer).unwrap();
        assert_eq!(doc::mask_offset(&arena, layer), Some([3, 1]));
        assert_eq!(pixel(&arena, page, 0, 4, 1), [0, 0, 255, 255]);
        let mut file = SueFile::new();
        file.set_arena(&arena);
        let mut arena = SueFile::from_bytes(&file.to_bytes())
            .unwrap()
            .arena(&sue_model::registry())
            .unwrap();
        swatches::recolor(&arena, ids[0], Color::srgb8(0, 255, 0))
            .unwrap()
            .apply(&mut arena)
            .unwrap();
        assert_eq!(pixel(&arena, page, 0, 4, 1), [0, 255, 0, 255]);
        assert!(apply(&arena, page, std::slice::from_ref(&fill)).is_none());
        fill.swatch = None;
        fill.spans = vec![[4, 4, 5]];
        fill.color = [255, 0, 0, 128];
        let mut update = apply(&arena, page, std::slice::from_ref(&fill)).unwrap();
        update.apply(&mut arena).unwrap();
        assert_eq!(result_for(&arena, a, 42), Some(layer));
        assert_eq!(doc::mask_of(&arena, layer), Some(mask));
        assert_eq!(swatches::uses(&arena, ids[0]), 0);
        assert_eq!(pixel(&arena, page, 0, 4, 1), [0; 4]);
        assert_eq!(pixel(&arena, page, 0, 6, 3), [255, 0, 0, 128]);
        update.revert(&mut arena).unwrap();
        assert_eq!(pixel(&arena, page, 0, 4, 1), [0, 255, 0, 255]);
        assert_eq!(doc::mask_offset(&arena, layer), Some([3, 1]));
    }

    #[test]
    fn duplicates_remap_their_pins_and_new_drawings_do_not_inherit_flats() {
        let (mut arena, page, folder, [a, _]) = scene();
        apply(&arena, page, &[pin(a, 8)])
            .unwrap()
            .apply(&mut arena)
            .unwrap();
        let (mut duplicate, copy, _) = cels::duplicate_cel(&arena, page, folder, 1).unwrap();
        duplicate.apply(&mut arena).unwrap();
        let ink = ink_for_cel(&arena, copy).unwrap();
        assert_ne!(ink, a);
        let other = result_for(&arena, ink, 8).unwrap();
        assert_ne!(Some(other), result_for(&arena, a, 8));
        let mut changed = pin(ink, 8);
        changed.color = [0, 0, 255, 255];
        apply(&arena, page, &[changed])
            .unwrap()
            .apply(&mut arena)
            .unwrap();
        assert_eq!(pixel(&arena, page, 0, 1, 2), [255, 0, 0, 255]);
        assert_eq!(pixel(&arena, page, 1, 1, 2), [0, 0, 255, 255]);
        let (mut create, next) = cels::new_cel(&arena, page, folder, 6).unwrap();
        create.apply(&mut arena).unwrap();
        let blank = ink_for_cel(&arena, next).unwrap();
        assert_eq!(doc::members(&arena, page, next), [blank]);
    }

    #[test]
    fn bad_spans_locks_or_a_hand_edited_mask_refuse_the_entire_batch() {
        let (mut arena, page, folder, [a, b]) = scene();
        let mut input = pin(a, 1);
        input.spans.push([3, 1, 2]);
        assert!(apply(&arena, page, &[input, pin(b, 2)]).is_none());
        let mut input = pin(a, 1);
        input.spans.push([10, 0, 1]);
        assert!(apply(&arena, page, &[input]).is_none());
        apply(&arena, page, &[pin(a, 1)])
            .unwrap()
            .apply(&mut arena)
            .unwrap();
        let layer = result_for(&arena, a, 1).unwrap();
        let mask = doc::mask_of(&arena, layer).unwrap();
        let mut batch = [pin(b, 2), pin(a, 1)];
        batch[1].color = [0, 0, 255, 255];
        for id in [folder, a, layer, mask] {
            let mut lock = doc::set(id, picture::LOCKED, true);
            lock.apply(&mut arena).unwrap();
            assert!(apply(&arena, page, &batch).is_none());
            lock.revert(&mut arena).unwrap();
        }
        doc::rewrite(&arena, mask, "Retouch", |pixels, _, _| pixels[3] = 128)
            .unwrap()
            .unwrap()
            .apply(&mut arena)
            .unwrap();
        assert!(apply(&arena, page, &batch).is_none());
        assert_eq!(result_for(&arena, b, 2), None);
        assert_eq!(doc::folder_of(&arena, b), Some(folder));
    }
}
