//! Cels as Clip Studio Paint keeps them: a cel is any layer right in an
//! animation folder, a layer folder too (a folder cel shows and hides as
//! a whole); a new cel takes the folder structure of the cel before it,
//! a cel made between two is named like `1a`, and the cels can be named
//! again in timeline or layer order.

mod bake;
mod deletion;
pub mod drawing;

pub(crate) use bake::Bake;
pub use deletion::without_layers;

use std::collections::{HashMap, HashSet};

use sue_core::txn::{Relate, Rename, SetExtension, SpawnEntity};
use sue_core::{Arena, CHILD, Entity, EntityId, OrderKey, RasterTile2D, Relation};
use sue_model::{Sequence, SequenceEdit};

use super::{Edit, assign, cel_at, cels, keys, length, timeline, track_of};
use crate::composite::{FrameView, Skin};
use crate::doc::MEMBER;

/// `view` with every folder cel it hides or shows faintly taken down to
/// the layers in it, so a folder cel shows and hides as a whole whatever
/// its blend mode (a Through folder lays its layers on one by one).
#[must_use]
pub fn whole_folders(arena: &Arena, picture: EntityId, mut view: FrameView) -> FrameView {
    let folders: Vec<EntityId> = view
        .hidden
        .iter()
        .copied()
        .filter(|id| crate::doc::is_folder(arena, *id))
        .collect();
    for folder in folders {
        let members = crate::doc::members(arena, picture, folder);
        match view.onion.iter().find(|skin| skin.cel == folder).copied() {
            Some(skin) => {
                // Shown faintly: its layers each take the skin, and the
                // folder itself and the folders in it stay, so a folder
                // that is not Through still lays its faint layers on.
                view.hidden.remove(&folder);
                for member in members {
                    if crate::doc::is_folder(arena, member) {
                        continue;
                    }
                    view.hidden.insert(member);
                    if !view.onion.iter().any(|known| known.cel == member) {
                        view.onion.push(Skin {
                            cel: member,
                            ..skin
                        });
                    }
                }
            }
            None => view.hidden.extend(members),
        }
    }
    view
}

/// The cel `track` shows at or before `frame`, else the folder's top cel:
/// the one a new cel follows.
fn cel_before(
    arena: &Arena,
    picture: EntityId,
    folder: EntityId,
    sequence: &Sequence,
    track: usize,
    frame: u32,
) -> Option<EntityId> {
    let keyed = keys(&sequence.tracks[track], sequence.rate)
        .into_iter()
        .rev()
        .filter(|(at, _)| *at <= frame)
        .find_map(|(_, cel)| cel);
    keyed
        .filter(|cel| crate::doc::folder_of(arena, *cel) == Some(folder))
        .or_else(|| cels(arena, picture, folder).last().copied())
}

/// The cel `track` shows next after `frame`, if any.
fn cel_after(sequence: &Sequence, track: usize, frame: u32) -> Option<EntityId> {
    keys(&sequence.tracks[track], sequence.rate)
        .into_iter()
        .filter(|(at, _)| *at > frame)
        .find_map(|(_, cel)| cel)
}

/// The name of a cel made between `before` and the next one: `before`
/// with the first letter from `a` on that no cel in `taken` has (`1` gives
/// `1a`, `1a` gives `1b`).
#[must_use]
pub fn in_between_name(before: &str, taken: &HashSet<String>) -> String {
    // `1a` continues from its letter; any other name starts at `a`.
    let trimmed = before.strip_suffix(|ch: char| ch.is_ascii_lowercase());
    let (stem, from) = match trimmed {
        Some(stem) if stem.ends_with(|ch: char| ch.is_ascii_digit()) => {
            let last = before.chars().last().map_or('a', |last| {
                char::from_u32(u32::from(last) + 1).unwrap_or('{')
            });
            (stem, last)
        }
        _ => (before, 'a'),
    };
    let free = (u32::from(from)..=u32::from('z'))
        .filter_map(char::from_u32)
        .map(|letter| format!("{stem}{letter}"))
        .find(|name| !taken.contains(name));
    free.unwrap_or_else(|| {
        // Every letter is taken: a number after the name.
        (2..)
            .map(|number| format!("{before} {number}"))
            .find(|name| !taken.contains(name))
            .unwrap_or_default()
    })
}

/// `count` order keys between `low` and `high` in the stack, bottom first.
pub(super) fn keys_between(
    low: Option<&OrderKey>,
    high: Option<&OrderKey>,
    count: usize,
) -> Vec<OrderKey> {
    let mut out = Vec::with_capacity(count);
    let mut low = low.cloned();
    for _ in 0..count {
        let key = match (&low, high) {
            (Some(below), Some(above)) if above > below => {
                OrderKey::between(Some(below), Some(above))
            }
            (None, Some(above)) => OrderKey::between(None, Some(above)),
            (below, _) => OrderKey::between(below.as_ref(), None),
        };
        out.push(key.clone());
        low = Some(key);
    }
    out
}

/// The spawns of an empty copy of the folder cel `source` (its folders
/// and layers, same names and settings, nothing drawn) at `orders`, in
/// the animation folder `folder`, named `name`; and the copy's id.
fn empty_structure(
    arena: &Arena,
    picture: EntityId,
    folder: EntityId,
    source: EntityId,
    name: &str,
    orders: &mut dyn Iterator<Item = OrderKey>,
) -> Result<(Edit, EntityId), String> {
    // A pin's fill belongs to that drawing. A fresh cel needs only its
    // ink layers. Duplicate Cel still copies the fills and remaps the ids.
    let mut block = crate::doc::with_members(arena, picture, &[source]);
    block.retain(|&id| {
        !arena
            .get_by_id(id)
            .is_ok_and(super::color_pins::is_pin_fill)
    });
    let [width, height] = arena
        .get_by_id(picture)
        .ok()
        .and_then(sue_model::picture::size)
        .ok_or_else(|| tr!("the-picture-has-no-size"))?;
    let mut map = std::collections::HashMap::new();
    for id in &block {
        map.insert(*id, EntityId::new());
    }
    let mut edit = Edit::new(tr!("new-animation-cel"));
    for id in &block {
        let original = arena.get_by_id(*id).map_err(|error| error.to_string())?;
        let new = map[id];
        let mut copy = if crate::doc::is_folder(arena, *id) {
            Entity::empty(original.name(), original.class())
        } else {
            let blank = RasterTile2D::blank(width, height, sue_core::PixelFormat::Rgba8)
                .map_err(|error| error.to_string())?;
            let class = if original.class() == crate::vector::CLASS {
                crate::vector::CLASS
            } else {
                sue_model::class::LAYER
            };
            let mut layer = Entity::new(original.name(), blank).with_class(class);
            if class == crate::vector::CLASS {
                layer = layer.with_ext(sue_model::Geometry::new());
            }
            layer
        }
        .with_id(new);
        for (key, value) in original.properties().iter() {
            // Where its pixels sit and its keyframes stay with the drawing.
            if ![
                sue_model::picture::X,
                sue_model::picture::Y,
                super::motion::KEYFRAMES,
            ]
            .contains(&key)
            {
                copy.properties_mut().set(key, value.clone());
            }
        }
        if *id == source {
            copy.set_name(name);
        }
        let order = orders.next().unwrap_or_default();
        edit = edit.then(
            SpawnEntity::new(copy).with_relation(Relation::new(picture, CHILD, new).ordered(order)),
        );
    }
    for id in &block {
        let into = match crate::doc::folder_of(arena, *id) {
            Some(around) if *id != source => map.get(&around).copied().unwrap_or(folder),
            _ => folder,
        };
        edit = edit.then(Relate::new(Relation::new(into, MEMBER, map[id])));
    }
    Ok((edit, map[&source]))
}

/// The edit that makes a new cel in the animation folder `folder` and
/// shows it at the first free frame from `frame` (New Animation Cel), as
/// Clip Studio Paint does. An exposed 3D layer continues with its own model
/// at the pose and camera seen at the playhead. Use Duplicate Animation
/// Cel to keep motion. A folder cel supplies its folders and layers, empty.
/// Between two cels, the new cel takes the previous one's name with a
/// suffix (`1a`) and sits right above it. Otherwise it takes the next
/// number and goes on top of the folder. Returns the cel.
///
/// # Errors
/// If there is no editable frame left, the picture has no timeline or
/// size, or `folder` has no track.
pub fn new_cel(
    arena: &Arena,
    picture: EntityId,
    folder: EntityId,
    frame: u32,
) -> Result<(Edit, EntityId), String> {
    new_cel_with_frame(arena, picture, folder, frame).map(|(edit, cel, _)| (edit, cel))
}

/// Like [`new_cel`], also returning the frame for the playhead.
///
/// # Errors
/// As for [`new_cel`].
pub fn new_cel_with_frame(
    arena: &Arena,
    picture: EntityId,
    folder: EntityId,
    frame: u32,
) -> Result<(Edit, EntityId, u32), String> {
    add_cel(arena, picture, folder, frame, Placement::New)
}

/// Copy the drawing exposed at `frame` and assign the independent copy
/// there on a hold, or at the next free frame on a key. Return the new
/// cel and its actual frame with the single reversible edit.
///
/// # Errors
/// A blank or stale exposure, a protected track or plane, or no room.
pub fn duplicate_cel(
    arena: &Arena,
    picture: EntityId,
    folder: EntityId,
    frame: u32,
) -> Result<(Edit, EntityId, u32), String> {
    add_cel(arena, picture, folder, frame, Placement::Duplicate)
}

pub(super) fn duplicate_source(
    arena: &Arena,
    picture: EntityId,
    folder: EntityId,
    exposure: Option<EntityId>,
) -> Result<EntityId, String> {
    use crate::three::world;
    use sue_model::picture::picture_of;

    let source = exposure
        .filter(|&id| {
            picture_of(arena, folder) == Some(picture)
                && picture_of(arena, id) == Some(picture)
                && super::cel_folder(arena, id) == Some(folder)
        })
        .ok_or_else(|| tr!("duplicate-cel-no-drawing"))?;
    if let Some(camera) = world::owner(arena, folder) {
        world::cels::check_folder(arena, picture, camera, folder)?;
    }
    // A nested animation track would change the timeline independently
    // of this assignment. A plane's camera link must stay on its folder.
    let linked = |id| {
        super::is_animation_folder(arena, id)
            || world::is_world(arena, id)
            || world::direct_owner(arena, id).is_some()
    };
    if linked(source)
        || (crate::doc::is_folder(arena, source)
            && crate::doc::members(arena, picture, source)
                .into_iter()
                .any(linked))
    {
        return Err(tr!("duplicate-cel-linked"));
    }
    Ok(source)
}

/// Create a cel at exactly `frame`, even on an occupied key. This
/// replaces the exposure only and keeps the old drawing available.
/// Callers must confirm that replacing an assignment is intentional.
///
/// # Errors
/// As for [`new_cel`].
pub fn new_cel_at(
    arena: &Arena,
    picture: EntityId,
    folder: EntityId,
    frame: u32,
) -> Result<(Edit, EntityId), String> {
    add_cel(arena, picture, folder, frame, Placement::Exact(None)).map(|(edit, cel, _)| (edit, cel))
}

/// Copy `source` from the same folder and expose the independent
/// drawing at exactly `frame`. The same replacement rule as
/// [`new_cel_at`] applies.
///
/// # Errors
/// As for [`duplicate_cel`], including a source from another folder.
pub fn duplicate_cel_at(
    arena: &Arena,
    picture: EntityId,
    folder: EntityId,
    frame: u32,
    source: EntityId,
) -> Result<(Edit, EntityId), String> {
    add_cel(
        arena,
        picture,
        folder,
        frame,
        Placement::Exact(Some(source)),
    )
    .map(|(edit, cel, _)| (edit, cel))
}

#[derive(Clone, Copy)]
enum Placement {
    New,
    Duplicate,
    Exact(Option<EntityId>),
}

fn add_cel(
    arena: &Arena,
    picture: EntityId,
    folder: EntityId,
    frame: u32,
    placement: Placement,
) -> Result<(Edit, EntityId, u32), String> {
    let sequence = timeline(arena, picture)
        .ok_or_else(|| tr!("make-timeline-first-animation-timeline-new"))?;
    let track = track_of(sequence, folder).ok_or_else(|| tr!("not-an-animation-folder"))?;
    let row = &sequence.tracks[track];
    if !super::editing::range::editable(arena, row) {
        return Err(tr!("timeline-locked-rows"));
    }
    // Read the original before advancing. A later occupied frame can
    // belong to another drawing entirely. Never copy a previous drawing
    // through an explicit blank or a stale link to a different folder.
    let exposure = cel_at(row, sequence.rate, frame);
    let source = match placement {
        Placement::New | Placement::Exact(None) => None,
        Placement::Duplicate => Some(duplicate_source(arena, picture, folder, exposure)?),
        Placement::Exact(Some(id)) => Some(duplicate_source(arena, picture, folder, Some(id))?),
    };
    // A hold can be split exactly where the artist clicked. An actual
    // assignment advances past consecutive keys. Fill a selected blank
    // in place, but never overwrite a planned drawing or a later blank.
    let length = length(arena, picture);
    let mut target = frame;
    if !matches!(placement, Placement::Exact(_)) {
        for (at, cel, wanted) in super::visible_keys(row, sequence.rate, frame..length) {
            if at < target {
                continue;
            }
            if at != target || (at == frame && cel.is_none() && wanted.is_none()) {
                break;
            }
            target =
                super::cadence::next(row, super::cadence::Lane::Drawings, sequence.rate, target);
        }
    }
    if target >= length {
        return Err(tr!("no-free-cel-frame"));
    }
    let playhead = frame;
    let frame = target;
    let existing = cels(arena, picture, folder);
    let name_of = |cel: EntityId| {
        arena
            .get_by_id(cel)
            .map(|entity| entity.name().to_owned())
            .unwrap_or_default()
    };
    let taken: HashSet<String> = existing.iter().map(|cel| name_of(*cel)).collect();
    let before = cel_before(arena, picture, folder, sequence, track, frame);
    let between = before.filter(|_| cel_after(sequence, track, frame).is_some());
    let name = match between {
        Some(before) => in_between_name(&name_of(before), &taken),
        None => {
            let number = existing
                .iter()
                .filter_map(|cel| name_of(*cel).trim().parse::<u32>().ok())
                .max()
                .unwrap_or(0)
                .max(existing.len() as u32);
            match number.checked_add(1) {
                Some(next) => next.to_string(),
                None => in_between_name(&number.to_string(), &taken),
            }
        }
    };
    if let Some(source) = source {
        // Layer duplication remaps the whole hierarchy, masks and attached
        // images. Preserve every inner name and only name the top cel.
        let (copy, cel) = crate::doc::duplicate(arena, picture, source)?;
        let sequence = assign(sequence, track, frame, Some(cel), picture, length);
        let edit = Edit::new(tr!("duplicate-animation-cel"))
            .then(copy)
            // A new drawing starts unmarked, even if based on a key pose.
            .then(sue_core::txn::SetProperty::remove(cel, drawing::PROPERTY))
            .then(Rename::new(cel, name))
            .then(SetExtension::set(picture, sequence));
        return Ok((edit, cel, frame));
    }
    // Right above the cel before (and its layers), or on top of the
    // folder's cels: below the folder's own row.
    let stack = crate::doc::layers(arena, picture);
    let position = |id: EntityId| stack.iter().position(|info| info.id == id);
    let (low, high) = match between.and_then(position) {
        Some(at) => (
            Some(&stack[at].order),
            stack.get(at + 1).map(|info| &info.order),
        ),
        None => {
            let at = position(folder).unwrap_or(stack.len());
            (
                at.checked_sub(1).map(|below| &stack[below].order),
                stack.get(at).map(|info| &info.order),
            )
        }
    };
    // Only a model actually exposed at the playhead carries its pose
    // forward. `before` can reach past a blank or pick an unassigned layer.
    let model = exposure.filter(|&id| {
        crate::three::is_3d(arena, id)
            && crate::three::model_of(arena, id).is_some()
            && duplicate_source(arena, picture, folder, exposure).is_ok()
    });
    let structure = before.filter(|cel| crate::doc::is_folder(arena, *cel));
    let (mut edit, cel) = match (model, structure) {
        (Some(source), _) => {
            let roots = std::collections::HashMap::from([(source, (Some(folder), name))]);
            let orders = keys_between(low, high, 1);
            let time = |at| sue_core::Time::from_frames(i64::from(at), sequence.rate);
            let freeze = super::motion::cel::freeze(arena, source, time(playhead), time(frame));
            let (copy, ids) = crate::doc::duplicate_block_with(
                arena,
                picture,
                &[source],
                orders,
                &roots,
                &freeze,
            )?;
            let cel = ids[&source];
            let edit = Edit::new(tr!("new-animation-cel"))
                .then(copy)
                .then(sue_core::txn::SetProperty::remove(cel, drawing::PROPERTY));
            (edit, cel)
        }
        (None, Some(source)) => {
            let count = crate::doc::with_members(arena, picture, &[source]).len();
            let mut orders = keys_between(low, high, count).into_iter();
            empty_structure(arena, picture, folder, source, &name, &mut orders)?
        }
        (None, None) => {
            let order = keys_between(low, high, 1).pop().unwrap_or_default();
            let (spawn, cel) = crate::doc::add_raster_layer_at(arena, picture, order, name, None)?;
            (
                Edit::new(tr!("new-animation-cel"))
                    .then(spawn)
                    .then(Relate::new(Relation::new(folder, MEMBER, cel))),
                cel,
            )
        }
    };
    let sequence = assign(sequence, track, frame, Some(cel), picture, length);
    edit = edit.then(SetExtension::set(picture, sequence));
    Ok((edit, cel, frame))
}

/// The edit that makes every cel the timeline names and that has no layer
/// yet (Create All Supported Cels): for each animation folder, one empty
/// cel a name, on top of the folder's cels in the order the frames name
/// them, shown on every frame that wanted it. A name the folder already
/// has a cel of is shown with that cel. `None` when no frame wants a cel.
///
/// # Errors
/// If the picture has no size.
pub fn create_supported_cels(arena: &Arena, picture: EntityId) -> Result<Option<Edit>, String> {
    let Some(sequence) = timeline(arena, picture) else {
        return Ok(None);
    };
    let mut out: Sequence = sequence.clone();
    let rate = out.rate;
    let length = length(arena, picture);
    let stack = crate::doc::layers(arena, picture);
    let mut edit = Edit::new(tr!("create-all-supported-cels"));
    let mut any = false;
    for track in 0..out.tracks.len() {
        let wanted = super::editing::wanted_cels(&out.tracks[track], rate);
        let Some(folder) = super::track_folder(&out.tracks[track]) else {
            continue;
        };
        if wanted.is_empty() {
            continue;
        }
        any = true;
        let mut named: Vec<(String, EntityId)> = cels(arena, picture, folder)
            .into_iter()
            .filter_map(|cel| Some((arena.get_by_id(cel).ok()?.name().to_owned(), cel)))
            .collect();
        let mut fresh: Vec<String> = Vec::new();
        for (_, name) in &wanted {
            if !named.iter().any(|(known, _)| known == name) && !fresh.contains(name) {
                fresh.push(name.clone());
            }
        }
        // On top of the folder's cels: right below the folder's own row.
        let at = stack
            .iter()
            .position(|info| info.id == folder)
            .unwrap_or(stack.len());
        let low = at.checked_sub(1).map(|below| &stack[below].order);
        let high = stack.get(at).map(|info| &info.order);
        let orders = keys_between(low, high, fresh.len());
        for (name, order) in fresh.into_iter().zip(orders) {
            let (spawn, cel) =
                crate::doc::add_raster_layer_at(arena, picture, order, name.clone(), None)?;
            edit = edit
                .then(spawn)
                .then(Relate::new(Relation::new(folder, MEMBER, cel)));
            named.push((name, cel));
        }
        for (frame, name) in wanted {
            if let Some((_, cel)) = named.iter().find(|(known, _)| *known == name) {
                out = assign(&out, track, frame, Some(*cel), picture, length);
            }
        }
    }
    Ok(any.then(|| edit.then(SetExtension::set(picture, out))))
}

/// Retarget the exposures of replaced drawings in every take. Build this
/// before removing the sources. A new destination may still be staged.
/// Returns `None` for a protected drawing or when no exposure changes.
/// The document merge and rasterize commands already include this edit.
#[must_use]
pub fn rekeyed(arena: &Arena, picture: EntityId, from: &[EntityId], to: EntityId) -> Option<Edit> {
    timeline(arena, picture)?;
    let editable = |id| {
        sue_model::picture::picture_of(arena, id) == Some(picture)
            && super::editing::range::layer_editable(arena, id)
    };
    let existing = arena.handle_of(to).is_some();
    if existing && !editable(to) {
        return None;
    }
    let mut targets = HashMap::new();
    for &id in from {
        if id == to {
            continue;
        }
        let parent = super::cel_folder(arena, id);
        if !editable(id) || (existing && parent != super::cel_folder(arena, to)) {
            return None;
        }
        targets.insert(id, (parent, to));
    }
    if targets.is_empty() {
        return None;
    }
    let edit = replace_exposures(arena, picture, &targets, Edit::new(tr!("edit-track")));
    (!edit.is_empty()).then_some(edit)
}

/// What Create Folder and Insert Layer adds when the layer it wraps is a
/// cel: the new `folder` takes the cel's name and every key that showed
/// the cel, so the folder is the cel from then on, in the same place on
/// the timeline. A direct cel must not be wrapped if this returns `None`
/// (e.g. one of its timelines is locked).
#[must_use]
pub fn wrap_cel(arena: &Arena, picture: EntityId, cel: EntityId, folder: EntityId) -> Option<Edit> {
    if sue_model::picture::picture_of(arena, cel) != Some(picture)
        || !super::editing::range::layer_editable(arena, cel)
    {
        return None;
    }
    wrap_cels(arena, picture, &[(cel, folder)])
}

/// Substitute all the new folder cels in a single delta per timeline.
/// Separate edits prepared from the same sequence would lose earlier
/// replacements. Keep clip identities, labels, holds and planned blanks.
pub(super) fn wrap_cels(
    arena: &Arena,
    picture: EntityId,
    pairs: &[(EntityId, EntityId)],
) -> Option<Edit> {
    timeline(arena, picture)?;
    let mut targets = HashMap::new();
    let mut edit = Edit::new(tr!("create-folder-and-insert-layer"));
    for &(cel, folder) in pairs {
        let parent = super::cel_folder(arena, cel)?;
        let entity = arena.get_by_id(cel).ok()?;
        targets.insert(cel, (Some(parent), folder));
        edit = edit.then(Rename::new(folder, entity.name()));
        if let Some(role) = drawing::Role::of(entity) {
            use sue_core::txn::SetProperty;
            edit = edit
                .then(SetProperty::new(folder, drawing::PROPERTY, role.name()))
                .then(SetProperty::remove(cel, drawing::PROPERTY));
        }
    }
    Some(replace_exposures(arena, picture, &targets, edit))
}

// One delta per affected sequence. Preserve clip identity, duration, tie
// order and metadata. Legacy unlinked cel tracks accept any picture layer.
fn replace_exposures(
    arena: &Arena,
    picture: EntityId,
    targets: &HashMap<EntityId, (Option<EntityId>, EntityId)>,
    mut edit: Edit,
) -> Edit {
    for entry in super::setup::timelines(arena, picture) {
        let owner = entry.aside.unwrap_or(picture);
        let Some(sequence) = timeline(arena, owner) else {
            continue;
        };
        let mut output = None;
        for (index, track) in sequence
            .tracks
            .iter()
            .enumerate()
            .filter(|(_, t)| t.kind == super::CELS)
        {
            let parent = super::track_folder(track);
            for (i, clip) in track.clips().iter().enumerate() {
                if let Some(&(from, to)) = super::key_cel(clip).and_then(|id| targets.get(&id))
                    && (parent.is_none() || from == parent)
                {
                    let out = output.get_or_insert_with(|| sequence.clone());
                    out.tracks[index].clips_mut()[i].source = to;
                }
            }
        }
        if let Some(output) = output
            && let Some(change) = SequenceEdit::between(owner, tr!("edit-track"), sequence, &output)
        {
            edit = edit.then(change);
        }
    }
    edit
}

/// The edit that names the cels of `folder` 1, 2, 3 in the order the
/// timeline first shows them (Rename in timeline order); the cels it
/// never shows follow in layer order. `None` when no name changes.
#[must_use]
pub fn rename_in_timeline_order(
    arena: &Arena,
    picture: EntityId,
    folder: EntityId,
) -> Option<Edit> {
    let sequence = timeline(arena, picture)?;
    let track = track_of(sequence, folder)?;
    let all = cels(arena, picture, folder);
    let mut order: Vec<EntityId> = Vec::new();
    for (_, cel) in keys(&sequence.tracks[track], sequence.rate) {
        if let Some(cel) = cel
            && all.contains(&cel)
            && !order.contains(&cel)
        {
            order.push(cel);
        }
    }
    order.extend(
        all.iter()
            .filter(|cel| !order.contains(cel))
            .copied()
            .collect::<Vec<_>>(),
    );
    renamed(arena, &order, tr!("renamed-in-timeline-order"))
}

/// The edit that names the cels of `folder` 1, 2, 3 from the bottom of
/// the folder up (Rename in layer order). `None` when no name changes.
#[must_use]
pub fn rename_in_layer_order(arena: &Arena, picture: EntityId, folder: EntityId) -> Option<Edit> {
    renamed(
        arena,
        &cels(arena, picture, folder),
        tr!("renamed-in-layer-order"),
    )
}

/// The edit that names `cels` 1, 2, 3 in order.
fn renamed(arena: &Arena, cels: &[EntityId], label: String) -> Option<Edit> {
    let mut edit = Edit::new(label);
    let mut any = false;
    for (index, cel) in cels.iter().enumerate() {
        let name = (index + 1).to_string();
        if arena
            .get_by_id(*cel)
            .is_ok_and(|entity| entity.name() != name)
        {
            edit = edit.then(Rename::new(*cel, name));
            any = true;
        }
    }
    any.then_some(edit)
}

/// The frame where `track` first shows `cel` (a click on a cel in the
/// Layer palette moves the playhead there).
#[must_use]
pub fn first_frame_of(sequence: &Sequence, track: usize, cel: EntityId) -> Option<u32> {
    keys(sequence.tracks.get(track)?, sequence.rate)
        .into_iter()
        .find(|(_, shown)| *shown == Some(cel))
        .map(|(frame, _)| frame)
}

/// `true` if the cel `cel` of `folder` shows at `frame`.
#[must_use]
pub fn shows_at(sequence: &Sequence, folder: EntityId, cel: EntityId, frame: u32) -> bool {
    track_of(sequence, folder)
        .is_some_and(|track| cel_at(&sequence.tracks[track], sequence.rate, frame) == Some(cel))
}

#[cfg(test)]
mod wrap_tests {
    use sue_core::{Arena, ReversibleTransaction, UndoStack};

    use super::*;
    use crate::doc::{NewPicture, create};

    #[test]
    fn exact_cel_placement_replaces_only_the_exposure_and_keeps_both_source_drawings() {
        let mut arena = Arena::new();
        let (mut edit, page) = create(&NewPicture {
            width: 8,
            height: 8,
            ..NewPicture::default()
        })
        .unwrap();
        edit.apply(&mut arena).unwrap();
        crate::anim::new_timeline(&arena, page, 12, 3)
            .apply(&mut arena)
            .unwrap();
        let folder = crate::anim::track_folder(&timeline(&arena, page).unwrap().tracks[0]).unwrap();
        let [a, b] = [0, 1].map(|frame| {
            let (mut create, id) = new_cel(&arena, page, folder, frame).unwrap();
            create.apply(&mut arena).unwrap();
            id
        });
        let mut history = UndoStack::new();
        let (copy, c) = duplicate_cel_at(&arena, page, folder, 1, a).unwrap();
        history.apply(&mut arena, copy).unwrap();
        let at = |arena: &Arena, frame: u32| {
            let seq = timeline(arena, page).unwrap();
            cel_at(&seq.tracks[0], seq.rate, frame)
        };
        assert_eq!(at(&arena, 0), Some(a));
        assert_eq!(at(&arena, 1), Some(c));
        assert!(cels(&arena, page, folder).contains(&b));
        assert_ne!(c, a);
        let (blank, d) = new_cel_at(&arena, page, folder, 0).unwrap();
        history.apply(&mut arena, blank).unwrap();
        assert_eq!(at(&arena, 0), Some(d));
        assert_eq!(at(&arena, 2), Some(c));
        assert!(new_cel_at(&arena, page, folder, 3).is_err());
        assert!(duplicate_cel_at(&arena, page, folder, 0, page).is_err());
        assert!(history.undo(&mut arena).unwrap());
        assert!(history.undo(&mut arena).unwrap());
        assert_eq!(at(&arena, 0), Some(a));
        assert_eq!(at(&arena, 1), Some(b));
        assert_eq!(cels(&arena, page, folder).len(), 2);
    }

    #[test]
    fn a_cel_wrapped_in_a_folder_hands_the_folder_its_name_and_frames() {
        let mut arena = Arena::new();
        let (mut made, picture) = create(&NewPicture {
            width: 8,
            height: 8,
            ..NewPicture::default()
        })
        .unwrap();
        made.apply(&mut arena).unwrap();
        let mut timeline_edit = super::super::new_timeline(&arena, picture, 10, 6);
        timeline_edit.apply(&mut arena).unwrap();
        let sequence = timeline(&arena, picture).unwrap();
        let folder = super::super::track_folder(&sequence.tracks[0]).unwrap();
        let mut history: UndoStack<Arena> = UndoStack::new();
        let (edit, cel) = new_cel(&arena, picture, folder, 0).unwrap();
        history.apply(&mut arena, edit).unwrap();
        let marked = drawing::mark(&arena, picture, 0, 0, Some(drawing::Role::Key)).unwrap();
        history.apply(&mut arena, marked).unwrap();
        let (wrap, wrapper) = crate::doc::new_folder(&arena, picture, Some(cel), true);
        let kept = wrap_cel(&arena, picture, cel, wrapper).expect("a cel");
        let before = crate::doc::layers(&arena, picture);
        history.apply(&mut arena, wrap.then(kept)).unwrap();
        assert_eq!(arena.get_by_id(wrapper).unwrap().name(), "1");
        let sequence = timeline(&arena, picture).unwrap();
        assert_eq!(cel_at(&sequence.tracks[0], sequence.rate, 0), Some(wrapper));
        assert_eq!(cels(&arena, picture, folder), [wrapper]);
        assert_eq!(
            drawing::Role::of(arena.get_by_id(wrapper).unwrap()),
            Some(drawing::Role::Key)
        );
        assert_eq!(drawing::Role::of(arena.get_by_id(cel).unwrap()), None);
        history.undo(&mut arena).unwrap();
        let sequence = timeline(&arena, picture).unwrap();
        assert_eq!(cel_at(&sequence.tracks[0], sequence.rate, 0), Some(cel));
        assert_eq!(crate::doc::layers(&arena, picture).len(), before.len());
        assert_eq!(
            drawing::Role::of(arena.get_by_id(cel).unwrap()),
            Some(drawing::Role::Key)
        );
        // A layer outside any animation folder is no cel.
        let outside = before
            .iter()
            .find(|info| info.id != folder && crate::doc::folder_of(&arena, info.id).is_none())
            .expect("a layer outside the folder")
            .id;
        assert!(wrap_cel(&arena, picture, outside, wrapper).is_none());
    }
}
