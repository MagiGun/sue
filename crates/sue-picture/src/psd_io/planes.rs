//! PSD coordinates are absolute. A linked Sue mask is positioned
//! relative to the layer, while an unlinked mask uses page coordinates.

use sue_io::psd::PsdMask;

use super::*;

const OUTSIDE: &str = "sue.paint.psd.mask_white_outside";

#[derive(Clone, Copy)]
struct Area {
    at: [i64; 2],
    size: [u32; 2],
}

impl Area {
    fn new(x: i32, y: i32, width: u32, height: u32) -> Self {
        Self {
            at: [i64::from(x), i64::from(y)],
            size: [width, height],
        }
    }

    /// Extend the destination to include every source pixel, even if
    /// the source lies partly or entirely beyond the canvas.
    fn including(mut self, source: Self) -> Result<Self, String> {
        if source.size.contains(&0) {
            return Ok(self);
        }
        for i in 0..2 {
            let end = (self.at[i] + i64::from(self.size[i]))
                .max(source.at[i] + i64::from(source.size[i]));
            self.at[i] = self.at[i].min(source.at[i]);
            self.size[i] = u32::try_from(end - self.at[i]).map_err(|_| tr!("psd-offset"))?;
        }
        Ok(self)
    }

    fn tile(
        self,
        source: Self,
        raw: &[u8],
        format: PixelFormat,
        outside: u8,
        budget: &mut PixelBudget,
    ) -> Result<RasterTile2D, String> {
        let [width, height] = self.size;
        let step = format.bytes_per_pixel();
        let length = budget.reserve(width, height, step)?;
        let [w, h] = source.size.map(|n| n as usize);
        if w.checked_mul(h).and_then(|area| area.checked_mul(step)) != Some(raw.len()) {
            return Err(tr!("psd-plane-size"));
        }
        let mut pixels = vec![outside; length];
        if !raw.is_empty() {
            let x = usize::try_from(source.at[0] - self.at[0]).map_err(|_| tr!("psd-offset"))?;
            let y = usize::try_from(source.at[1] - self.at[1]).map_err(|_| tr!("psd-offset"))?;
            let stride = width as usize;
            for (index, row) in raw.chunks_exact(w * step).enumerate() {
                let start = ((y + index) * stride + x) * step;
                pixels[start..start + row.len()].copy_from_slice(row);
            }
        }
        RasterTile2D::from_bytes(width, height, format, pixels).map_err(|error| error.to_string())
    }
}

fn placed(mut entity: Entity, at: [i64; 2]) -> Entity {
    for (key, value) in [picture::X, picture::Y].into_iter().zip(at) {
        if value != 0 {
            entity = entity.with_property(key, value);
        }
    }
    entity
}

pub(super) fn layer_in(
    record: &PsdLayer,
    pixels: &[u8],
    canvas: [u32; 2],
    budget: &mut PixelBudget,
) -> Result<(Entity, Option<Entity>), String> {
    let base = Area {
        at: [0, 0],
        size: canvas,
    };
    let (mut layer, area) = if let PsdKind::FolderOpen { open } = record.kind {
        (
            Entity::empty(record.name.clone(), class::FOLDER).with_property(doc::OPEN, open),
            base,
        )
    } else {
        let source = Area::new(record.left, record.top, record.width, record.height);
        let area = base.including(source)?;
        let tile = area.tile(source, pixels, PixelFormat::Rgba8, 0, budget)?;
        let name = if record.name.is_empty() {
            tr!("layer-2")
        } else {
            record.name.clone()
        };
        (
            placed(Entity::new(name, tile).with_class(class::LAYER), area.at),
            area,
        )
    };
    let folder = matches!(record.kind, PsdKind::FolderOpen { .. });
    let blend = if folder && &record.blend == b"pass" {
        BlendMode::Through
    } else {
        from_camel(blend_name(record.blend))
    };
    if (folder && blend != BlendMode::Through) || (!folder && blend != BlendMode::Normal) {
        layer = layer.with_property(picture::BLEND, blend.name());
    }
    if record.opacity != 255 {
        layer = layer.with_property(picture::OPACITY, f64::from(record.opacity) / 255.0);
    }
    if !record.visible {
        layer = layer.with_property(picture::VISIBLE, false);
    }
    for (key, enabled) in [
        (picture::CLIP, record.clip),
        (picture::LOCKED, record.locked),
        (picture::ALPHA_LOCKED, record.alpha_locked),
    ] {
        if enabled {
            layer = layer.with_property(key, true);
        }
    }
    let mask = if let Some(mask) = &record.mask {
        layer = layer
            .with_property(doc::MASK_ON, mask.enabled)
            .with_property(doc::MASK_LINKED, mask.linked);
        Some(mask_in(mask, area, budget)?)
    } else {
        None
    };
    Ok((layer, mask))
}

fn mask_in(mask: &PsdMask, layer: Area, budget: &mut PixelBudget) -> Result<Entity, String> {
    let source = Area::new(mask.left, mask.top, mask.width, mask.height);
    // Sue covers zero outside a bitmap. White-outside masks therefore
    // need their white margin over the layer too, even if disabled now.
    let area = if mask.outside != 0 || source.size.contains(&0) {
        layer.including(source)?
    } else {
        source
    };
    let gray = area.tile(
        source,
        &mask.pixels,
        PixelFormat::Gray8,
        mask.outside,
        budget,
    )?;
    let mut entity = Entity::new(tr!("mask"), gray).with_class(doc::MASK_CLASS);
    if mask.outside != 0 {
        entity = entity.with_property(OUTSIDE, true);
    }
    let [x, y] = area.at;
    let at = if mask.linked {
        [x - layer.at[0], y - layer.at[1]]
    } else {
        area.at
    };
    Ok(placed(entity, at))
}

pub(super) fn mask_out(
    arena: &Arena,
    layer: EntityId,
    budget: &mut PixelBudget,
) -> Result<Option<PsdMask>, String> {
    let Some(id) = doc::mask_of(arena, layer) else {
        return Ok(None);
    };
    let mask = doc::raster(arena, id).ok_or_else(|| tr!("psd-plane-size"))?;
    let [x, y] = doc::mask_offset(arena, layer).ok_or_else(|| tr!("psd-offset"))?;
    let (width, height) = (mask.width(), mask.height());
    budget.reserve(width, height, 1)?;
    let pixels = match mask.format() {
        PixelFormat::Gray8 => mask.bytes().map(<[u8]>::to_vec),
        PixelFormat::Rgba8 => mask.bytes().map(|rgba| {
            rgba.as_chunks::<4>()
                .0
                .iter()
                .map(|pixel| pixel[3])
                .collect()
        }),
        PixelFormat::RgbaF32 => mask.f32_samples().map(|rgba| {
            rgba.as_chunks::<4>()
                .0
                .iter()
                .map(|pixel| unit_byte(pixel[3]))
                .collect()
        }),
    }
    .ok_or_else(|| tr!("psd-plane-size"))?;
    let white = arena
        .get_by_id(id)
        .ok()
        .and_then(|entity| entity.property(OUTSIDE))
        .and_then(sue_core::Value::as_bool)
        .unwrap_or(false);
    Ok(Some(PsdMask {
        left: i32::try_from(x).map_err(|_| tr!("psd-offset"))?,
        top: i32::try_from(y).map_err(|_| tr!("psd-offset"))?,
        width,
        height,
        pixels,
        outside: if white { 255 } else { 0 },
        enabled: doc::mask_on(arena, layer),
        linked: doc::mask_linked(arena, layer),
    }))
}
