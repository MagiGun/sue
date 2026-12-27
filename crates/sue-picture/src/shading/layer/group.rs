//! Work on a single silhouette without flattening the artist's layers.
//! Wrap only contiguous sibling flats, and only when the artist accepts.
use super::*;
use crate::composite::{FrameView, RenderOptions, render_view};
use std::collections::HashSet;
use sue_core::txn::{Rename, SetProperty};

fn mismatch() -> String {
    tr!("shade-flats-select")
}

pub(super) fn selected(
    arena: &Arena,
    picture: EntityId,
    active: EntityId,
    ids: &[EntityId],
) -> Result<Vec<EntityId>, String> {
    let mut selected: HashSet<_> = ids.iter().copied().collect();
    selected.insert(active);
    if selected.len() == 1 {
        return Ok(Vec::new());
    }
    let stack = doc::layers(arena, picture);
    let start = stack
        .iter()
        .position(|l| selected.contains(&l.id))
        .ok_or_else(mismatch)?;
    let end = start.saturating_add(selected.len());
    let block = stack.get(start..end).ok_or_else(mismatch)?;
    let parent = doc::folder_of(arena, active);
    // An inherited fade or mask normally applies to each flat
    // independently. Isolating the flats would apply it only once,
    // changing the artist's drawing even with our light hidden.
    for folder in doc::folders_around(arena, active) {
        if doc::folder_blend(arena, folder) != BlendMode::Through {
            break;
        }
        let entity = arena.get_by_id(folder).map_err(|_| mismatch())?;
        if LayerStyle::of(entity).opacity < 1.0
            || (doc::mask_on(arena, folder) && doc::mask_of(arena, folder).is_some())
            || !anim::motion::key_times(arena, folder).is_empty()
        {
            return Err(tr!("shade-flats-fade"));
        }
    }
    let draft = block[0].style.draft;
    for layer in block {
        let id = layer.id;
        if !selected.contains(&id)
            || doc::folder_of(arena, id) != parent
            || doc::is_folder(arena, id)
            || anim::cel_folder(arena, id).is_some()
            || layer.style.draft != draft
            || layer.style.blend != BlendMode::Normal
            || layer.style.clip
            || doc::raster(arena, id).is_none_or(|tile| tile.format() != PixelFormat::Rgba8)
            || anim::timeline(arena, picture)
                .is_some_and(|seq| anim::track_for_layer(arena, seq, id).is_some())
        {
            return Err(mismatch());
        }
        check(arena, picture, id)?;
    }
    // A new group changes the effective base from the top flat to
    // the whole silhouette. Never redirect an existing clipped layer.
    if stack[end..].iter().any(|row| row.style.clip)
        && crate::composite::has_clipped_layer(arena, picture, stack[end - 1].id)
    {
        return Err(tr!("shade-flats-clipping"));
    }
    Ok(block.iter().map(|row| row.id).collect())
}

pub(super) fn sample(
    arena: &Arena,
    page: EntityId,
    base: EntityId,
    bundle: &[EntityId],
    size: [u32; 2],
) -> Result<RasterTile2D, String> {
    if size.contains(&0) || size[0] as usize * size[1] as usize > MAX_PIXELS {
        return Err(tr!("shade-layer-size"));
    }
    let mut show = HashSet::from([base]);
    if bundle.is_empty() {
        if doc::folder_blend(arena, base) != BlendMode::Normal
            || anim::is_animation_folder(arena, base)
            || anim::cel_folder(arena, base).is_some()
        {
            return Err(tr!("shade-flats-folder"));
        }
        let members = doc::members(arena, page, base);
        if members.is_empty() {
            return Err(tr!("shade-layer-empty"));
        }
        let timeline = anim::timeline(arena, page);
        for id in members {
            if world::owner(arena, id).is_some()
                || crate::three::world::is_world(arena, id)
                || anim::is_animation_folder(arena, id)
                || !anim::motion::key_times(arena, id).is_empty()
                || timeline.is_some_and(|seq| anim::track_for_layer(arena, seq, id).is_some())
            {
                return Err(mismatch());
            }
            show.insert(id);
        }
    } else {
        show.extend(bundle);
    }
    show.extend(doc::folders_around(arena, base));
    let view = FrameView::default().hiding(
        picture::layers(arena, page)
            .into_iter()
            .filter(|id| !show.contains(id)),
    );
    let pixels = render_view(
        arena,
        page,
        [0, 0, size[0], size[1]],
        RenderOptions {
            paper: false,
            drafts: true,
        },
        Some(&view),
    );
    RasterTile2D::from_bytes(size[0], size[1], PixelFormat::Rgba8, pixels)
        .map_err(|e| e.to_string())
}

pub(super) fn add(
    input: &Prepared,
    arena: &Arena,
    layer: Entity,
    mut edit: doc::Edit,
) -> Result<(doc::Edit, EntityId, EntityId), String> {
    let page = input.picture;
    let source = input.base;
    let id = layer.id();
    let keys = doc::keys_above(arena, page, Some(source), 2);
    // The folder uses the first key. A shadow on a folder must land
    // beside it, since a normal new-layer command lands inside it.
    let (key, base) = if input.bundle.is_empty() {
        (keys[0].clone(), source)
    } else {
        let (create, group) =
            doc::folder_insert(arena, page, &input.bundle).ok_or_else(mismatch)?;
        edit = edit
            .then(create)
            .then(Rename::new(group, tr!("shade-flats-name")))
            .then(SetProperty::new(
                group,
                picture::BLEND,
                BlendMode::Normal.name(),
            ));
        edit = anim::setup::with_layer_track(arena, page, group, edit);
        (keys[1].clone(), group)
    };
    let mut spawn =
        SpawnEntity::new(layer).with_relation(Relation::new(page, CHILD, id).ordered(key));
    if let Some(parent) = doc::folder_of(arena, source) {
        spawn = spawn.with_relation(Relation::new(parent, doc::MEMBER, id));
    }
    Ok((
        if input.bundle.is_empty() {
            crate::shading::timing::expose(
                arena,
                page,
                input.shadow().unwrap_or(source),
                id,
                edit.then(spawn),
            )
        } else {
            anim::setup::with_layer_track(arena, page, id, edit.then(spawn))
        },
        id,
        base,
    ))
}
