//! Capture one drawing for Shading Assist, render off the UI thread and
//! insert a clipped layer: Multiply for one shadow color, Normal for each
//! color's own. No arena or history goes to the worker.

use sue_core::txn::SpawnEntity;
use sue_core::{
    Arena, CHILD, Entity, EntityId, OrderKey, PixelFormat, RasterTile2D, Relation, Shared,
};
use sue_model::picture::{self, LayerStyle};
use sue_model::{BlendMode, class};

use super::{MAX_PIXELS, Settings};
use crate::{anim, doc, select::Selection, three::world};

mod group;
#[cfg(test)]
mod own_tests;
mod recipe;
#[cfg(test)]
mod tests;
pub(crate) use recipe::blend;
pub use recipe::{Rendered, link, valid_selection};

/// The input shared by preview and final render. The source and mask
/// tiles share their pixel storage with the layer until the next edit.
#[derive(Clone, Debug)]
pub struct Prepared {
    request: Shared<()>,
    has_selection: bool,
    picture: EntityId,
    layer: EntityId,
    base: EntityId,
    bundle: Vec<EntityId>,
    existing: Option<recipe::Existing>,
    area: Option<Shared<Vec<u8>>>,
    base_opacity: f32,
    shadow_opacity: f32,
    shadow_mask: Option<Mask>,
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
        || (!matches!(entity.class(), class::LAYER | class::IMAGE) && !doc::is_folder(arena, layer))
    {
        return Err(bad());
    }
    let sequence = anim::timeline(arena, page);
    for id in std::iter::once(layer).chain(doc::folders_around(arena, layer)) {
        if world::owner(arena, id).is_some() {
            return Err(tr!("shade-layer-world"));
        }
        let member = arena.get_by_id(id).map_err(|_| bad())?;
        if picture::is_locked(member) || super::timing::locked(arena, page, id) {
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
            if anim::setup::timelines(arena, page)
                .into_iter()
                .filter_map(|entry| entry.aside)
                .filter_map(|owner| anim::timeline(arena, owner))
                .any(|saved| {
                    anim::track_of(saved, folder).is_some_and(|at| {
                        saved.tracks[at].locked
                            && anim::cels::first_frame_of(saved, at, id).is_some()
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

fn read_mask(arena: &Arena, base: EntityId, offset: [i64; 2]) -> Result<Option<Mask>, String> {
    let mask = if let Some(id) = doc::mask_of(arena, base).filter(|_| doc::mask_on(arena, base)) {
        let bad = || tr!("shade-layer-mask");
        let tile = doc::raster(arena, id).ok_or_else(bad)?.clone();
        let mut origin = LayerStyle::of(arena.get_by_id(id).map_err(|_| bad())?).offset;
        if !doc::mask_linked(arena, base) {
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
    Ok(mask)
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
    prepare_picked(arena, picture, layer, &[], selection)
}

/// Sample a source, a generated light, an isolated folder or a contiguous
/// set of ordinary flats. The artwork remains untouched until acceptance.
pub fn prepare_picked(
    arena: &Arena,
    picture: EntityId,
    layer: EntityId,
    selected: &[EntityId],
    selection: Option<&Selection>,
) -> Result<Prepared, String> {
    let bundle = group::selected(arena, picture, layer, selected)?;
    let existing = if bundle.is_empty() {
        recipe::find(arena, picture, layer)?
    } else {
        None
    };
    let base = existing
        .as_ref()
        .map(|old| old.base)
        .or_else(|| bundle.last().copied())
        .unwrap_or(layer);
    let style = check(arena, picture, base)?;
    let canvas = arena
        .get_by_id(picture)
        .ok()
        .and_then(picture::size)
        .ok_or_else(|| tr!("the-picture-has-no-size"))?;
    if selection.is_some_and(|s| s.size() != canvas) {
        return Err(tr!("shade-layer-selection"));
    }

    let grouped = !bundle.is_empty() || doc::is_folder(arena, base);
    let sampled = if grouped {
        Some(group::sample(arena, picture, base, &bundle, canvas)?)
    } else {
        None
    };
    let source = sampled
        .as_ref()
        .or_else(|| doc::raster(arena, base))
        .filter(|r| r.format() == PixelFormat::Rgba8 && r.bytes().is_some())
        .ok_or_else(|| tr!("shade-layer-raster"))?;
    let size = [source.width(), source.height()];
    if size.iter().any(|&s| s == 0 || s > doc::MAX_SIDE)
        || size[0] as usize * size[1] as usize > MAX_PIXELS
    {
        return Err(tr!("shade-layer-size"));
    }
    let offset = if grouped { [0, 0] } else { style.offset };
    if (0..2).any(|i| offset[i] >= i64::from(canvas[i]) || offset[i] <= -i64::from(size[i])) {
        return Err(tr!("shade-layer-hidden"));
    }
    let mask = if grouped {
        None
    } else {
        read_mask(arena, base, offset)?
    };
    let (shadow_opacity, shadow_mask) = if let Some(old) = &existing {
        let item = arena
            .get_by_id(old.id)
            .map_err(|_| tr!("shade-layer-stale"))?;
        (
            LayerStyle::of(item).opacity,
            read_mask(arena, old.id, offset)?,
        )
    } else {
        (1.0, None)
    };
    let has_selection = selection.is_some();
    let area = if has_selection {
        coverage(size, offset, selection, None)?
    } else if let Some(previous) = &existing {
        recipe::area(arena, previous.id, size)?
    } else {
        None
    };
    let selection = if let Some(layer_mask) = &mask {
        let mut shown = coverage(size, offset, None, Some(layer_mask))?;
        match (shown.take(), area.as_ref()) {
            (Some(live), Some(local)) => {
                let values = live
                    .iter()
                    .zip(local.iter())
                    .map(|(&a, &b)| ((u16::from(a) * u16::from(b) + 127) / 255) as u8)
                    .collect();
                Some(Shared::new(values))
            }
            (Some(live), None) => Some(live),
            (None, _) => area.clone(),
        }
    } else {
        area.clone()
    };
    Ok(Prepared {
        request: Shared::new(()),
        has_selection,
        picture,
        layer,
        base,
        bundle,
        base_opacity: if grouped { 1.0 } else { style.opacity },
        shadow_opacity,
        shadow_mask,
        existing,
        area,
        revision: arena.revision(),
        source: source.clone(),
        offset,
        mask,
        selection,
    })
}

impl Prepared {
    /// Picks and the selection may change while a worker runs without an
    /// edit to the arena. Compare only the part of the live selection
    /// that could change the shadow and reuse the worker's coverage.
    #[must_use]
    pub fn matches_input(&self, picked: &[EntityId], selection: Option<&Selection>) -> bool {
        let expected = if self.bundle.is_empty() {
            std::slice::from_ref(&self.layer)
        } else {
            self.bundle.as_slice()
        };
        if picked != expected || self.has_selection != selection.is_some() {
            return false;
        }
        let Some(selection) = selection else {
            return true;
        };
        let [w, h] = self.size();
        let [sw, sh] = selection.size().map(i64::from);
        let [x0, y0] = self.offset;
        let stored = self.area.as_deref();
        for y in 0..h {
            let py = i64::from(y) + y0;
            for x in 0..w {
                let px = i64::from(x) + x0;
                let value = if (0..sw).contains(&px) && (0..sh).contains(&py) {
                    selection.mask()[(py * sw + px) as usize]
                } else {
                    0
                };
                if value != stored.map_or(255, |a| a[(y * w + x) as usize]) {
                    return false;
                }
            }
        }
        true
    }

    #[must_use]
    pub fn base_opacity(&self) -> f32 {
        self.base_opacity
    }

    /// Existing light opacity and layer mask are applied at composition
    /// time. A new variation starts at full opacity without that mask.
    #[must_use]
    pub fn shadow_at(&self, x: u32, y: u32) -> f32 {
        self.shadow_opacity
            * self
                .shadow_mask
                .as_ref()
                .map_or(1., |m| m.at(i64::from(x), i64::from(y)))
    }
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
        self.validate(arena, &shadow)?;
        // Raw raster insertion has no recipe. Keep existing artist
        // adjustments intact, and never stack two lighting passes.
        if self.existing.is_some() {
            return Err(tr!("shade-light-edited"));
        }
        self.spawn(arena, shadow, BlendMode::Multiply)
            .map(|(edit, id, _)| (edit, id))
    }

    fn validate(&self, arena: &Arena, shadow: &RasterTile2D) -> Result<(), String> {
        let stale = || tr!("shade-layer-stale");
        if arena.revision() != self.revision
            || [shadow.width(), shadow.height()] != self.size()
            || shadow.format() != PixelFormat::Rgba8
        {
            return Err(stale());
        }
        Ok(())
    }

    fn spawn(
        &self,
        arena: &Arena,
        shadow: RasterTile2D,
        blend: BlendMode,
    ) -> Result<(doc::Edit, EntityId, EntityId), String> {
        let stale = || tr!("shade-layer-stale");
        let (page, source) = (self.picture, self.base);
        let style = check(arena, page, source)?;
        let name = tr!("shade-layer-name");
        let entity = Entity::new(&name, shadow)
            .with_class(class::LAYER)
            .with_property(picture::BLEND, blend.name())
            .with_property(picture::CLIP, true)
            .with_property(picture::X, self.offset[0])
            .with_property(picture::Y, self.offset[1])
            .with_property(picture::DRAFT, style.draft);
        let id = entity.id();
        let edit = doc::Edit::new(name);
        if !self.bundle.is_empty() || doc::is_folder(arena, source) {
            return group::add(self, arena, entity, edit);
        }
        let shown = self.shadow().unwrap_or(source);
        let edit = above(arena, page, source, shown, entity, edit).ok_or_else(stale)?;
        Ok((edit, id, source))
    }
}

/// Puts the clipped `entity` right above `source`, shown whenever `shown`
/// is. A cel becomes a folder cel holding both, with the same exposures
/// and drawing mark; `None` when it cannot, as one no frame shows.
pub(crate) fn above(
    arena: &Arena,
    page: EntityId,
    source: EntityId,
    shown: EntityId,
    entity: Entity,
    edit: doc::Edit,
) -> Option<doc::Edit> {
    let id = entity.id();
    if anim::cel_folder(arena, source).is_none() {
        let added = edit.then(doc::landed(arena, page, Some(source), entity));
        return Some(super::timing::expose(arena, page, shown, id, added));
    }
    let (wrap, folder) = doc::new_folder(arena, page, Some(source), true);
    let keys = anim::cels::wrap_cel(arena, page, source, folder)?;
    // new_folder uses the midpoint above the source. Insert the layer
    // between them in that same transaction.
    let low = &arena.relations().get(page, CHILD, source)?.order;
    let high = doc::key_above(arena, page, Some(source));
    let order = OrderKey::between(Some(low), Some(&high));
    let spawn = SpawnEntity::new(entity)
        .with_relation(Relation::new(page, CHILD, id).ordered(order))
        .with_relation(Relation::new(folder, doc::MEMBER, id));
    Some(edit.then(wrap).then(keys).then(spawn))
}
