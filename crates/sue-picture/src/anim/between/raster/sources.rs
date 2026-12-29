//! Keep the cel hierarchy intact. A single moving layer may be between
//! any number of unchanged layers in a small, flat pair of cel folders.
use super::{Span, anim, doc, picture, unsupported};
use crate::anim::cels::drawing;
use std::collections::HashMap;
use sue_core::{
    Arena, ComponentData, ComponentKind, EntityId, OrderKey, PixelFormat, RasterTile2D,
};
use sue_model::{BlendMode, class};

const MAX_LAYERS: usize = 8;

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Keys {
    pub cels: [EntityId; 2],
    pub layers: [EntityId; 2],
    pub bounds: [[u32; 4]; 2],
    pub block: Vec<EntityId>,
    // Innermost first. The cel folder, if any, is copied with the
    // drawing. The enclosing folders keep their original shared masks.
    groups: Vec<EntityId>,
}

fn folder_error() -> String {
    tr!("between-raster-folder")
}

fn mask_error() -> String {
    tr!("between-raster-mask")
}

fn tile(arena: &Arena, id: EntityId) -> Result<&RasterTile2D, String> {
    doc::raster(arena, id).ok_or_else(unsupported)
}

fn eligible(arena: &Arena, picture: EntityId, id: EntityId, folder: bool) -> Result<(), String> {
    let entity = arena.get_by_id(id).map_err(|_| unsupported())?;
    if !anim::color_pins::editable(arena, picture, id) || picture::is_alpha_locked(entity) {
        return Err(tr!("timeline-locked-rows"));
    }
    let mut style = picture::LayerStyle::of(entity);
    // An explicit Through folder has the same behavior as a new folder
    // whose blend property has never been set.
    if folder && style.blend == BlendMode::Through {
        style.blend = BlendMode::Normal;
    }
    if style != picture::LayerStyle::default()
        || !crate::effects::Effects::of(entity, 72.).is_plain()
        || anim::motion::keyframes_on(entity)
        || crate::three::world::owner(arena, id).is_some()
        || crate::three::world::is_world(arena, id)
        || entity.exts().next().is_some()
        || arena
            .relations()
            .involving(id)
            .into_iter()
            .any(|r| r.from == id && r.kind != doc::MASK && !(folder && r.kind == doc::MEMBER))
    {
        return Err(unsupported());
    }
    if folder {
        if anim::is_animation_folder(arena, id) || entity.components().next().is_some() {
            return Err(folder_error());
        }
    } else if !matches!(entity.class(), class::LAYER | class::IMAGE)
        || entity.base_kind() != Some(ComponentKind::RasterTile2D)
        || entity.components().count() != 1
    {
        return Err(unsupported());
    }
    Ok(())
}

// Preserve the mask as a linked or unlinked asset, never bake its
// partial coverage into new source pixels. Restrict the first version
// to aligned native masks, with a single owner and no motion.
fn matching_masks(arena: &Arena, pair: [EntityId; 2], size: [u32; 2]) -> Result<(), String> {
    let [first, last] = pair;
    let mut previous = None;
    for id in pair {
        let masks = arena.relations().targets(id, doc::MASK);
        if masks.len() > 1 {
            return Err(mask_error());
        }
        if let Some(&mask) = masks.first() {
            let entity = arena.get_by_id(mask).map_err(|_| mask_error())?;
            let raster = doc::raster(arena, mask).ok_or_else(mask_error)?;
            if entity.class() != doc::MASK_CLASS
                || arena.relations().sources(mask, doc::MASK) != [id]
                || arena
                    .relations()
                    .involving(mask)
                    .into_iter()
                    .any(|r| r.from == mask)
                || picture::is_locked(entity)
                || anim::motion::keyframes_on(entity)
                || doc::mask_offset(arena, id) != Some([0, 0])
                || [raster.width(), raster.height()] != size
                || !matches!(raster.format(), PixelFormat::Gray8 | PixelFormat::Rgba8)
                || previous.is_some_and(|other| other != raster)
            {
                return Err(mask_error());
            }
            previous = Some(raster);
        }
    }
    if doc::mask_of(arena, first).is_some() != doc::mask_of(arena, last).is_some()
        || doc::mask_on(arena, first) != doc::mask_on(arena, last)
        || doc::mask_linked(arena, first) != doc::mask_linked(arena, last)
    {
        return Err(mask_error());
    }
    Ok(())
}

fn members(arena: &Arena, held: &Span<'_>, cel: EntityId) -> Result<Vec<EntityId>, String> {
    if !doc::is_folder(arena, cel) {
        return Ok(vec![cel]);
    }
    eligible(arena, held.picture, cel, true)?;
    let children = arena.relations().targets(cel, doc::MEMBER);
    if !(1..=MAX_LAYERS).contains(&children.len())
        || children.iter().any(|&id| doc::is_folder(arena, id))
    {
        return Err(folder_error());
    }
    let layers = doc::members(arena, held.picture, cel);
    if layers.len() != children.len() || layers.iter().any(|id| !children.contains(id)) {
        return Err(folder_error());
    }
    Ok(layers)
}

fn shared_masks(arena: &Arena, folder: EntityId, size: [u32; 2]) -> Result<Vec<EntityId>, String> {
    let mut out = Vec::new();
    for id in std::iter::once(folder).chain(doc::folders_around(arena, folder)) {
        let entity = arena.get_by_id(id).map_err(|_| unsupported())?;
        let style = picture::LayerStyle::of(entity);
        if style.clip || !crate::effects::Effects::of(entity, 72.).is_plain() {
            return Err(tr!("between-raster-parent"));
        }
        if doc::mask_of(arena, id).is_some() && doc::mask_on(arena, id) {
            if style.offset != [0, 0] || anim::motion::keyframes_on(entity) {
                return Err(tr!("between-raster-parent"));
            }
            matching_masks(arena, [id, id], size)?;
            out.push(id);
        }
    }
    Ok(out)
}

#[derive(Clone, Copy, Default)]
pub(super) struct Mask<'a> {
    bytes: &'a [u8],
    rgba: bool,
}

impl<'a> Mask<'a> {
    fn of(arena: &'a Arena, layer: EntityId) -> Self {
        if let Some(id) = doc::mask_of(arena, layer)
            && doc::mask_on(arena, layer)
            && let Some(tile) = doc::raster(arena, id)
            && let Some(bytes) = tile.bytes()
        {
            Self {
                bytes,
                rgba: tile.format() == PixelFormat::Rgba8,
            }
        } else {
            Self::default()
        }
    }

    pub fn active(self) -> bool {
        !self.bytes.is_empty()
    }

    pub fn at(self, i: usize) -> u8 {
        if self.bytes.is_empty() {
            255
        } else if self.rgba {
            self.bytes[4 * i + 3]
        } else {
            self.bytes[i]
        }
    }

    fn apply(self, pixels: &mut [u8]) {
        if self.active() {
            for (i, pixel) in pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                pixel[3] = ((u16::from(pixel[3]) * u16::from(self.at(i)) + 127) / 255) as u8;
                // A proof may be sent as a PNG. Leave the masked colors
                // in the editable layer only.
                if pixel[3] == 0 {
                    *pixel = [0; 4];
                }
            }
        }
    }
}

pub(super) fn over(under: &mut [u8; 4], pixel: [u8; 4]) {
    if pixel[3] == 0 {
        return;
    }
    if pixel[3] == 255 || under[3] == 0 {
        *under = pixel;
        return;
    }
    let unit = |p: [u8; 4]| p.map(|n| f32::from(n) / 255.);
    *under = BlendMode::Normal
        .composite(unit(*under), unit(pixel))
        .map(|n| (n * 255.).round() as u8);
}

impl Keys {
    pub fn open(arena: &Arena, held: &Span<'_>, size: [u32; 2]) -> Result<Self, String> {
        let [first, last] = held.ids;
        let folder = doc::is_folder(arena, first);
        if folder != doc::is_folder(arena, last) {
            return Err(folder_error());
        }
        let mut block = members(arena, held, first)?;
        let second = members(arena, held, last)?;
        if block.len() != second.len() {
            return Err(folder_error());
        }
        if folder {
            if doc::folder_blend(arena, first) != doc::folder_blend(arena, last) {
                return Err(folder_error());
            }
            matching_masks(arena, held.ids, size)?;
        }
        let mut moving = None;
        for (&a, b) in block.iter().zip(second) {
            for id in [a, b] {
                eligible(arena, held.picture, id, false)?;
                let raster = tile(arena, id)?;
                if raster.format() != PixelFormat::Rgba8
                    || [raster.width(), raster.height()] != size
                {
                    return Err(unsupported());
                }
            }
            matching_masks(arena, [a, b], size)?;
            if (block.len() == 1 || tile(arena, a)? != tile(arena, b)?)
                && moving.replace([a, b]).is_some()
            {
                return Err(folder_error());
            }
        }
        let layers = moving.ok_or_else(folder_error)?;
        let mut groups = shared_masks(arena, held.folder, size)?;
        if folder {
            block.push(first);
            groups.insert(0, first);
        }
        let mut keys = Self {
            cels: held.ids,
            layers,
            block,
            groups,
            bounds: [[0; 4]; 2],
        };
        let masks = keys.masks(arena);
        for side in 0..2 {
            let pixels = keys.pixels(arena, side)?;
            let [w, h] = size;
            let mut bounds = [w, h, 0, 0];
            for (i, p) in pixels.as_chunks::<4>().0.iter().enumerate() {
                if p[3] == 0 || masks.iter().any(|mask| mask.at(i) == 0) {
                    continue;
                }
                let x = i as u32 % w;
                let y = i as u32 / w;
                bounds = [
                    bounds[0].min(x),
                    bounds[1].min(y),
                    bounds[2].max(x + 1),
                    bounds[3].max(y + 1),
                ];
            }
            if bounds[2] == 0 {
                return Err(tr!("between-raster-empty"));
            }
            keys.bounds[side] = bounds;
        }
        Ok(keys)
    }

    pub fn pixels<'a>(&self, arena: &'a Arena, side: usize) -> Result<&'a [u8], String> {
        tile(arena, self.layers[side])?
            .bytes()
            .ok_or_else(unsupported)
    }

    pub fn masks<'a>(&self, arena: &'a Arena) -> Vec<Mask<'a>> {
        std::iter::once(self.layers[0])
            .chain(self.groups.iter().copied())
            .map(|layer| Mask::of(arena, layer))
            .collect()
    }

    pub fn proof(&self, arena: &Arena, mut moving: Vec<u8>) -> Result<Vec<u8>, String> {
        let masks = self.masks(arena);
        masks[0].apply(&mut moving);
        // As in composite::gather, every Through mask acts on each
        // member until the first isolated folder. Even an unmasked
        // Normal folder stops the propagation of masks from outside.
        let inherited = if self.block.len() > 1 {
            doc::folders_around(arena, self.layers[0])
                .into_iter()
                .take_while(|&id| doc::folder_blend(arena, id) == BlendMode::Through)
                .filter(|id| self.groups.contains(id))
                .count()
        } else {
            0
        };
        let (through, outer) = masks[1..].split_at(inherited);
        let mut canvas = if self.block.len() == 1 {
            moving
        } else {
            self.stack(arena, &moving, through)?
        };
        for mask in outer {
            mask.apply(&mut canvas);
        }
        Ok(canvas)
    }

    fn stack(&self, arena: &Arena, moving: &[u8], through: &[Mask<'_>]) -> Result<Vec<u8>, String> {
        let mut canvas = vec![0; moving.len()];
        for &id in &self.block[..self.block.len() - 1] {
            let (bytes, cover) = if id == self.layers[0] {
                (moving, Mask::default())
            } else {
                (
                    tile(arena, id)?.bytes().ok_or_else(unsupported)?,
                    Mask::of(arena, id),
                )
            };
            for (i, (dst, &pixel)) in canvas
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .zip(bytes.as_chunks::<4>().0)
                .enumerate()
            {
                let mut pixel = pixel;
                let mut alpha = u16::from(pixel[3]);
                alpha = (alpha * u16::from(cover.at(i)) + 127) / 255;
                for mask in through {
                    alpha = (alpha * u16::from(mask.at(i)) + 127) / 255;
                }
                pixel[3] = alpha as u8;
                over(dst, pixel);
            }
        }
        Ok(canvas)
    }

    pub fn copy(
        &self,
        arena: &Arena,
        held: &Span<'_>,
        name: String,
        order: &[OrderKey],
        raster: &RasterTile2D,
    ) -> Result<(doc::Edit, EntityId), String> {
        let root = self.cels[0];
        let roots = HashMap::from([(root, (Some(held.folder), name))]);
        let (edit, map) = doc::duplicate_block_with(
            arena,
            held.picture,
            &self.block,
            order.to_vec(),
            &roots,
            &|copy| {
                if copy.id() == self.layers[0] {
                    let Some(ComponentData::RasterTile2D(pixels)) =
                        copy.component_mut(ComponentKind::RasterTile2D)
                    else {
                        return Err(unsupported());
                    };
                    *pixels = raster.clone();
                }
                if copy.id() == root {
                    copy.properties_mut()
                        .set(drawing::PROPERTY, drawing::Role::Between.name());
                }
                Ok(())
            },
        )?;
        Ok((edit, map[&root]))
    }
}
