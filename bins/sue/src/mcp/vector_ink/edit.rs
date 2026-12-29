//! Validate the complete path and stage both representations before a
//! single arena edit. No current selection or playhead is needed.
use super::*;
use sue_core::{Entity, ReversibleTransaction, Time, TxnError, txn::SetExtension};
use sue_model::{SequenceEdit, class};
use sue_paint::anim::{editing::range, setup};
use sue_paint::three::world;

pub(super) struct Change {
    pub edit: doc::Edit,
    pub layer: EntityId,
    pub first: usize,
    pub lines: Vec<vector::Line>,
}

pub(super) fn path(
    arena: &Arena,
    page: EntityId,
    layer: EntityId,
) -> Result<Vec<EntityId>, String> {
    let mut chain = vec![layer];
    chain.extend(doc::folders_around(arena, layer));
    for (i, &id) in chain.iter().enumerate() {
        if chain.len() > 33
            || arena.relations().sources(id, CHILD) != [page]
            || (i != 0 && !doc::is_folder(arena, id))
            || arena.relations().sources(id, doc::MEMBER).as_slice()
                != chain.get(i + 1).copied().as_slice()
        {
            return Err("Choose a layer with one unambiguous path to the active picture.".into());
        }
    }
    Ok(chain)
}

pub(super) fn writable(arena: &Arena, page: EntityId, chain: &[EntityId]) -> Result<(), String> {
    if !range::layer_editable(arena, chain[0])
        || picture::is_locked(arena.get_by_id(page).map_err(err)?)
    {
        return Err("The layer, picture, folder or its track is locked.".into());
    }
    // Appending to an existing live vector modifies the native source.
    // Conversion, animated planes and projected raster ink remain separate.
    // The camera and its own parents and timeline rows also protect edits.
    let camera = world::owner(arena, chain[0]);
    let camera_path = if let Some(owner) = camera {
        if !world::is_live_plane(arena, chain[0])
            || !vector::is_vector(arena, chain[0])
            || !range::layer_editable(arena, owner)
        {
            return Err(
                "Choose an editable live vector layer or a layer outside World Space.".into(),
            );
        }
        path(arena, page, owner)?
    } else {
        Vec::new()
    };
    let protected: Vec<_> = chain.iter().copied().chain(camera_path).collect();
    for &id in &protected {
        let entity = arena.get_by_id(id).map_err(err)?;
        let style = picture::LayerStyle::of(entity);
        if !style.visible
            || style.opacity <= 0.
            || picture::is_locked(entity)
            || picture::is_alpha_locked(entity)
        {
            return Err("Choose visible, unlocked artwork without an alpha lock.".into());
        }
        if (world::is_world(arena, id) && Some(id) != camera)
            || world::owner(arena, id).is_some_and(|other| Some(other) != camera)
        {
            return Err("Choose a drawing with a single editable source path.".into());
        }
        if entity.property("sue_paint.file_object").is_some()
            || entity.property(doc::linked::SOURCE).is_some()
        {
            return Err("Linked artwork cannot be changed as local vector ink.".into());
        }
    }
    // A drawing reused on another take must also honor that take's locks.
    for entry in setup::timelines(arena, page) {
        let seq = anim::timeline(arena, entry.aside.unwrap_or(page))
            .ok_or("Missing project timeline.")?;
        for row in seq.tracks.iter().filter(|row| row.locked) {
            if setup::track_layer(row).is_some_and(|id| protected.contains(&id))
                || anim::track_folder(row).is_some_and(|id| protected.contains(&id))
                || (setup::is_cel_track(row)
                    && row
                        .clips()
                        .iter()
                        .any(|clip| protected.contains(&clip.source)))
            {
                return Err("A locked timeline row uses this drawing.".into());
            }
        }
    }
    Ok(())
}

pub(super) fn source(arena: &Arena, layer: EntityId) -> Result<&RasterTile2D, String> {
    let raster = doc::raster(arena, layer)
        .filter(|r| r.format() == PixelFormat::Rgba8)
        .ok_or("Choose an RGBA8 layer.")?;
    size([raster.width(), raster.height()])?;
    Ok(raster)
}

pub(super) fn geometry(arena: &Arena, layer: EntityId) -> Result<&Geometry, String> {
    arena
        .get_by_id(layer)
        .ok()
        .filter(|e| e.class() == vector::CLASS)
        .and_then(|e| e.ext::<Geometry>())
        .ok_or_else(|| "Choose a native vector layer. Use convert on a blank raster first.".into())
}

// Changing only the class preserves the ink ID, the layer handle and
// every relation. SetExtension and the touched raster tiles undo beside it.
struct Convert(EntityId);

impl ReversibleTransaction<Arena> for Convert {
    fn label(&self) -> String {
        sue_lang::tr!("paint", "vector-layer")
    }
    fn apply(&mut self, arena: &mut Arena) -> Result<(), TxnError> {
        arena.get_by_id_mut(self.0)?.set_class(vector::CLASS);
        Ok(())
    }
    fn revert(&mut self, arena: &mut Arena) -> Result<(), TxnError> {
        arena.get_by_id_mut(self.0)?.set_class(class::LAYER);
        Ok(())
    }
}

pub(super) fn draw(
    arena: &Arena,
    page: EntityId,
    layer: EntityId,
    args: &Json,
) -> Result<Change, String> {
    writable(arena, page, &path(arena, page, layer)?)?;
    let raster = source(arena, layer)?;
    let old = if args["action"] == "convert" {
        let entity = arena.get_by_id(layer).map_err(err)?;
        if entity.class() != class::LAYER
            || picture::LayerKind::of(entity) != picture::LayerKind::Raster
            || entity.ext::<Geometry>().is_some()
            || raster
                .bytes()
                .is_none_or(|bytes| bytes.iter().any(|b| *b != 0))
        {
            return Err("Convert needs an empty raster layer. No existing drawing or hidden RGB may be discarded.".into());
        }
        None
    } else {
        Some(geometry(arena, layer)?)
    };
    let mut lines = old.map(strokes::read).transpose()?.unwrap_or_default();
    if !vector::can_replay(&lines) {
        return Err("A brush on this layer is unavailable.".into());
    }
    let first = lines.len();
    strokes::extend(args, [raster.width(), raster.height()], &mut lines)?;
    let updated = strokes::encode(&lines, old)?;
    let label = if old.is_none() {
        sue_lang::tr!("paint", "vector-layer")
    } else {
        sue_lang::tr!("paint", "brush")
    };
    let mut edit = doc::Edit::new(&label);
    if old.is_none() {
        edit = edit.then(Convert(layer));
    }
    if lines.len() > first {
        let mut after = raster.clone();
        let rects = strokes::paint(&lines[first..], &mut after)?;
        let pixels = brush::engine::edit_between(layer, &label, raster, &after, &rects);
        if !pixels.is_empty() {
            edit = edit.then(pixels);
        }
    }
    edit = edit.then(SetExtension::set(layer, updated));
    Ok(Change {
        edit,
        layer,
        first,
        lines,
    })
}

struct Slot<'a> {
    folder: EntityId,
    sequence: &'a sue_model::Sequence,
    index: usize,
    frame: u32,
    frames: u32,
}

fn slot<'a>(arena: &'a Arena, page: EntityId, args: &Json) -> Result<Slot<'a>, String> {
    let folder = id(args, "folder")?;
    let chain = path(arena, page, folder)?;
    if chain.len() > 32 || !anim::is_animation_folder(arena, folder) {
        return Err("Choose a standard animation folder with room for another level.".into());
    }
    writable(arena, page, &chain)?;
    let sequence =
        anim::timeline(arena, page).ok_or("Create a timeline and animation folder first.")?;
    let mut rows = anim::folders(sequence)
        .into_iter()
        .filter(|&i| anim::track_folder(&sequence.tracks[i]) == Some(folder));
    let index = rows
        .next()
        .ok_or("Choose an animation folder on the current timeline.")?;
    let row = &sequence.tracks[index];
    if rows.next().is_some() || !range::editable(arena, row) {
        return Err("Choose a single unlocked animation row.".into());
    }
    let frames = anim::length(arena, page);
    let frame = args["frame"]
        .as_u64()
        .filter(|&f| f < u64::from(frames))
        .ok_or_else(|| format!("Supply a zero-based frame below {frames}."))?
        as u32;
    // Assignment updates holds. Never let it coalesce an existing key,
    // including an explicit blank, a planned cel or imported subframe keys.
    let mut previous = None;
    for clip in row.clips() {
        let at = anim::frame_index(clip.start, sequence.rate);
        if at < 0
            || at >= i64::from(frames)
            || previous.is_some_and(|p| p >= at)
            || clip.start != Time::from_frames(at, sequence.rate)
        {
            return Err("This row requires distinct keys on exact frame boundaries.".into());
        }
        if at == i64::from(frame) {
            return Err(
                "This frame already has a key. Use sue_cel inspect to find its ink.".into(),
            );
        }
        previous = Some(at);
    }
    if let Some(held) = anim::cel_at(row, sequence.rate, frame) {
        // Linked flats wrap the original drawing in a cel folder. The
        // ink keeps its own lock when its exposure is split.
        let source = anim::color_pins::ink_for_cel(arena, held).unwrap_or(held);
        let chain = path(arena, page, source)?;
        if !chain.windows(2).any(|pair| pair == [held, folder]) {
            return Err("The preceding cel does not belong to this folder.".into());
        }
        writable(arena, page, &chain)?;
    }
    Ok(Slot {
        folder,
        sequence,
        index,
        frame,
        frames,
    })
}

fn name(arena: &Arena, args: &Json, slot: Option<&Slot<'_>>) -> Result<String, String> {
    let given = args
        .get("name")
        .map(|v| {
            v.as_str()
                .filter(|n| {
                    !n.trim().is_empty()
                        && n.chars().count() <= 128
                        && !n.contains(char::is_control)
                })
                .ok_or("Choose a name of 1 to 128 printable characters.")
        })
        .transpose()?;
    let Some(slot) = slot else {
        return Ok(given.map_or_else(|| sue_lang::tr!("paint", "vector-layer"), str::to_owned));
    };
    let keys = arena.relations().targets(slot.folder, doc::MEMBER);
    let used: std::collections::HashSet<_> = keys
        .iter()
        .filter_map(|&id| arena.get_by_id(id).ok().map(|e| e.name()))
        .collect();
    if let Some(given) = given {
        if used.contains(given) {
            return Err("This folder already has a cel with that name.".into());
        }
        return Ok(given.to_owned());
    }
    Ok((1..=used.len() + 1)
        .map(|n| n.to_string())
        .find(|s| !used.contains(s.as_str()))
        .unwrap_or_default())
}

pub(super) fn create(arena: &Arena, page: EntityId, args: &Json) -> Result<Change, String> {
    let picture = arena.get_by_id(page).map_err(err)?;
    if picture::is_locked(picture) {
        return Err("The picture is locked.".into());
    }
    let dimensions = size(picture::size(picture).ok_or("Missing canvas size.")?)?;
    let slot = (args["action"] == "new_cel")
        .then(|| slot(arena, page, args))
        .transpose()?;
    let name = name(arena, args, slot.as_ref())?;
    let mut lines = Vec::new();
    strokes::extend(args, dimensions, &mut lines)?;
    let geometry = strokes::encode(&lines, None)?;
    let mut raster =
        RasterTile2D::blank(dimensions[0], dimensions[1], PixelFormat::Rgba8).map_err(err)?;
    strokes::paint(&lines, &mut raster)?;
    let entity = Entity::new(name, raster)
        .with_class(vector::CLASS)
        .with_ext(geometry);
    let layer = entity.id();
    let spawn = doc::landed(arena, page, slot.as_ref().map(|s| s.folder), entity);
    let edit = if let Some(slot) = slot {
        let label = sue_lang::tr!("paint", "new-animation-cel");
        let after = anim::assign(
            slot.sequence,
            slot.index,
            slot.frame,
            Some(layer),
            page,
            slot.frames,
        );
        let assignment = SequenceEdit::between(page, &label, slot.sequence, &after)
            .ok_or("No change to the assignment.")?;
        doc::Edit::new(label).then(spawn).then(assignment)
    } else {
        let edit = doc::Edit::new(sue_lang::tr!("paint", "new-vector-layer")).then(spawn);
        setup::with_layer_track(arena, page, layer, edit)
    };
    Ok(Change {
        edit,
        layer,
        first: 0,
        lines,
    })
}
