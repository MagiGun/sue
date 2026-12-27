//! Capture one drawing for Shading Assist, render off the UI thread and
//! insert a clipped Multiply layer. No arena or history goes to the worker.

use sue_core::txn::SpawnEntity;
use sue_core::{
    Arena, CHILD, Entity, EntityId, OrderKey, PixelFormat, RasterTile2D, Relation, Shared,
};
use sue_model::picture::{self, LayerStyle};
use sue_model::{BlendMode, class};

use super::{MAX_PIXELS, Settings};
use crate::{anim, doc, select::Selection, three::world};

#[cfg(test)]
mod tests;

/// The input shared by preview and final render. The source and mask
/// tiles share their pixel storage with the layer until the next edit.
#[derive(Clone, Debug)]
pub struct Prepared {
    picture: EntityId,
    layer: EntityId,
    revision: u64,
    source: RasterTile2D,
    offset: [i64; 2],
    mask: Option<Mask>,
    selection: Option<Shared<Vec<u8>>>,
}

#[derive(Clone, Debug)]
struct Mask {
    tile: RasterTile2D,
    /// Mask top left relative to the source raster.
    offset: [i64; 2],
}

impl Mask {
    fn at(&self, x: i64, y: i64) -> f32 {
        doc::cover(
            &self.tile,
            x.saturating_sub(self.offset[0]),
            y.saturating_sub(self.offset[1]),
        )
    }
}

/// A sibling cannot independently follow a moving drawing or become an
/// extra cel. Check the whole folder path, including the exposure track.
fn check(arena: &Arena, page: EntityId, layer: EntityId) -> Result<LayerStyle, String> {
    let bad = || tr!("shade-layer-raster");
    let entity = arena.get_by_id(layer).map_err(|_| bad())?;
    if picture::picture_of(arena, layer) != Some(page)
        || !matches!(entity.class(), class::LAYER | class::IMAGE)
    {
        return Err(bad());
    }
    let sequence = anim::timeline(arena, page);
    for id in std::iter::once(layer).chain(doc::folders_around(arena, layer)) {
        if world::owner(arena, id).is_some() {
            return Err(tr!("shade-layer-world"));
        }
        let member = arena.get_by_id(id).map_err(|_| bad())?;
        if picture::is_locked(member)
            || sequence.is_some_and(|s| {
                s.tracks.iter().any(|t| {
                    t.locked
                        && (anim::setup::track_layer(t) == Some(id)
                            || anim::track_folder(t) == Some(id))
                })
            })
        {
            return Err(tr!("shade-layer-locked"));
        }
        let style = LayerStyle::of(member);
        if !style.visible || style.opacity <= 0.0 {
            return Err(tr!("shade-layer-hidden"));
        }
        if let Some(folder) = anim::cel_folder(arena, id) {
            let assigned = sequence.and_then(|seq| {
                let track = anim::track_of(seq, folder)?;
                anim::cels::first_frame_of(seq, track, id)
            });
            if id == layer
                && anim::setup::timelines(arena, page)
                    .into_iter()
                    .filter_map(|entry| entry.aside)
                    .filter_map(|owner| anim::timeline(arena, owner))
                    .any(|saved| {
                        anim::track_of(saved, folder).is_some_and(|at| {
                            saved.tracks[at].locked
                                && anim::cels::first_frame_of(saved, at, layer).is_some()
                        })
                    })
            {
                return Err(tr!("shade-layer-locked"));
            }
            if assigned.is_none() {
                return Err(tr!("shade-layer-assign"));
            }
        }
    }
    let style = LayerStyle::of(entity);
    if style.clip {
        return Err(tr!("shade-layer-clip"));
    }
    if !anim::motion::key_times(arena, layer).is_empty() {
        return Err(tr!("shade-layer-motion"));
    }
    Ok(style)
}

/// Map the document selection and the layer's enabled mask into raster
/// coordinates once. A folder mask already affects both siblings.
fn coverage(
    size: [u32; 2],
    offset: [i64; 2],
    selection: Option<&Selection>,
    mask: Option<&Mask>,
) -> Result<Option<Shared<Vec<u8>>>, String> {
    if selection.is_none() && mask.is_none() {
        return Ok(None);
    }
    let mut values = Vec::new();
    values
        .try_reserve_exact(size[0] as usize * size[1] as usize)
        .map_err(|_| tr!("shade-layer-size"))?;
    for y in 0..i64::from(size[1]) {
        for x in 0..i64::from(size[0]) {
            let selected = selection.map_or(1.0, |s| {
                let [px, py] = [x + offset[0], y + offset[1]];
                if px < 0 || py < 0 || px >= i64::from(s.size()[0]) || py >= i64::from(s.size()[1])
                {
                    0.0
                } else {
                    s.at(px as u32, py as u32)
                }
            });
            let shown = mask.map_or(1.0, |m| m.at(x, y));
            values.push((selected * shown * 255.0).round() as u8);
        }
    }
    // A white mask must not change paper detection.
    if values.iter().all(|&v| v == 255) {
        return Ok(None);
    }
    Ok(Some(Shared::new(values)))
}

/// Capture an ordinary raster or animation drawing for a preview or worker.
/// A selection, if present, covers the picture, including translated layers.
///
/// # Errors
/// The layer cannot take a shadow, its raster is too large, or the
/// selection does not belong to this canvas.
pub fn prepare(
    arena: &Arena,
    picture: EntityId,
    layer: EntityId,
    selection: Option<&Selection>,
) -> Result<Prepared, String> {
    let style = check(arena, picture, layer)?;
    let canvas = arena
        .get_by_id(picture)
        .ok()
        .and_then(picture::size)
        .ok_or_else(|| tr!("the-picture-has-no-size"))?;
    if selection.is_some_and(|s| s.size() != canvas) {
        return Err(tr!("shade-layer-selection"));
    }
    let source = doc::raster(arena, layer)
        .filter(|r| r.format() == PixelFormat::Rgba8 && r.bytes().is_some())
        .ok_or_else(|| tr!("shade-layer-raster"))?;
    let size = [source.width(), source.height()];
    if size.iter().any(|&s| s == 0 || s > doc::MAX_SIDE)
        || size[0] as usize * size[1] as usize > MAX_PIXELS
    {
        return Err(tr!("shade-layer-size"));
    }
    let offset = style.offset;
    if (0..2).any(|i| offset[i] >= i64::from(canvas[i]) || offset[i] <= -i64::from(size[i])) {
        return Err(tr!("shade-layer-hidden"));
    }
    let mask = if let Some(id) = doc::mask_of(arena, layer).filter(|_| doc::mask_on(arena, layer)) {
        let bad = || tr!("shade-layer-mask");
        let tile = doc::raster(arena, id).ok_or_else(bad)?.clone();
        let mut origin = LayerStyle::of(arena.get_by_id(id).map_err(|_| bad())?).offset;
        if !doc::mask_linked(arena, layer) {
            for i in 0..2 {
                origin[i] = origin[i].saturating_sub(offset[i]);
            }
        }
        Some(Mask {
            tile,
            offset: origin,
        })
    } else {
        None
    };
    let selection = coverage(size, offset, selection, mask.as_ref())?;
    Ok(Prepared {
        picture,
        layer,
        revision: arena.revision(),
        source: source.clone(),
        offset,
        mask,
        selection,
    })
}

impl Prepared {
    #[must_use]
    pub fn picture(&self) -> EntityId {
        self.picture
    }

    #[must_use]
    pub fn layer(&self) -> EntityId {
        self.layer
    }

    #[must_use]
    pub fn size(&self) -> [u32; 2] {
        [self.source.width(), self.source.height()]
    }

    #[must_use]
    pub fn offset(&self) -> [i64; 2] {
        self.offset
    }

    /// Original straight RGBA8 pixels for a reduced preview.
    #[must_use]
    pub fn source(&self) -> &[u8] {
        self.source.bytes().unwrap_or_default()
    }

    /// Enabled layer mask at one source pixel, independent of which
    /// part of the drawing is selected for the new effect.
    #[must_use]
    pub fn mask_at(&self, x: u32, y: u32) -> f32 {
        self.mask
            .as_ref()
            .map_or(1., |m| m.at(i64::from(x), i64::from(y)))
    }

    /// Coverage in raster coordinates, including the enabled layer mask.
    #[must_use]
    pub fn selection(&self) -> Option<&[u8]> {
        self.selection.as_ref().map(|v| v.as_slice())
    }

    /// Make a tile for insertion on a worker. A standalone preview has
    /// source alpha and mask coverage baked in. Undo that attenuation for
    /// the actual layer, where clipping supplies both live, exactly once.
    /// The document selection stays baked into the shadow.
    ///
    /// # Errors
    /// Invalid settings, insufficient space or no shadow on this drawing.
    pub fn render(&self, settings: Settings) -> Result<RasterTile2D, String> {
        let [width, height] = self.size();
        let src = self.source();
        let mut pixels = super::render(src, self.size(), self.selection(), settings)
            .ok_or_else(|| tr!("shade-layer-size"))?;
        let mut any = false;
        for (i, pixel) in pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            if pixel[3] == 0 {
                continue;
            }
            let shown = self.mask.as_ref().map_or(1.0, |m| {
                m.at((i % width as usize) as i64, (i / width as usize) as i64)
            });
            let base = f32::from(src[i * 4 + 3]) * shown;
            if base > 0.0 {
                pixel[3] = (f32::from(pixel[3]) * 255.0 / base).round() as u8;
                any = true;
            }
        }
        if !any {
            return Err(tr!("shade-layer-empty"));
        }
        RasterTile2D::from_bytes(width, height, PixelFormat::Rgba8, pixels)
            .map_err(|e| e.to_string())
    }

    /// Put a completed shadow immediately above the source without
    /// taking the base away from other clipped layers. An assigned cel
    /// becomes a folder cel with the same exposures and drawing mark.
    ///
    /// # Errors
    /// The document changed since preparation or the tile is incompatible.
    pub fn insert(
        &self,
        arena: &Arena,
        shadow: RasterTile2D,
    ) -> Result<(doc::Edit, EntityId), String> {
        let stale = || tr!("shade-layer-stale");
        if arena.revision() != self.revision
            || [shadow.width(), shadow.height()] != self.size()
            || shadow.format() != PixelFormat::Rgba8
        {
            return Err(stale());
        }
        let (page, source) = (self.picture, self.layer);
        let style = check(arena, page, source)?;
        let name = tr!("shade-layer-name");
        let entity = Entity::new(&name, shadow)
            .with_class(class::LAYER)
            .with_property(picture::BLEND, BlendMode::Multiply.name())
            .with_property(picture::CLIP, true)
            .with_property(picture::X, self.offset[0])
            .with_property(picture::Y, self.offset[1])
            .with_property(picture::DRAFT, style.draft);
        let id = entity.id();
        let edit = doc::Edit::new(name);
        let edit = if anim::cel_folder(arena, source).is_some() {
            let (wrap, folder) = doc::new_folder(arena, page, Some(source), true);
            let keys = anim::cels::wrap_cel(arena, page, source, folder).ok_or_else(stale)?;
            // new_folder uses the midpoint above the source. Insert the
            // shadow between them in that same transaction.
            let low = &arena
                .relations()
                .get(page, CHILD, source)
                .ok_or_else(stale)?
                .order;
            let high = doc::key_above(arena, page, Some(source));
            let order = OrderKey::between(Some(low), Some(&high));
            let spawn = SpawnEntity::new(entity)
                .with_relation(Relation::new(page, CHILD, id).ordered(order))
                .with_relation(Relation::new(folder, doc::MEMBER, id));
            edit.then(wrap).then(keys).then(spawn)
        } else {
            let added = edit.then(doc::landed(arena, page, Some(source), entity));
            anim::setup::with_layer_track(arena, page, id, added)
        };
        Ok((edit, id))
    }
}
