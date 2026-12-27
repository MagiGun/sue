//! Box reduction for picture sources in video. Each sample is a finished
//! straight RGBA8 pixel, just as if the full frame had been flattened.

use super::{Arena, EntityId, FrameView, Layer, RenderOptions, Source, gather_view, picture};
use crate::composite::{
    gather::prepare,
    render_view,
    rows::{RowSource, pixel, pixel_plain, rows},
};

/// Composite a picture or animation frame and average square blocks of
/// pixels to fit its longest side in `max`. Partial blocks on the right
/// and bottom contain only the pixels inside the canvas. A zero limit
/// requests a single pixel.
#[must_use]
pub fn reduced_view(
    arena: &Arena,
    picture: EntityId,
    max: u32,
    options: RenderOptions,
    view: Option<&FrameView>,
) -> Option<(Vec<u8>, [u32; 2])> {
    let size @ [width, height] = picture::size(arena.get_by_id(picture).ok()?)?;
    let rect = [0, 0, width, height];
    let count = (width as usize).checked_mul(height as usize)?;
    let step = width.max(height).div_ceil(max.max(1));
    if step == 1 {
        count.checked_mul(4)?;
        return Some((render_view(arena, picture, rect, options, view), size));
    }

    let out @ [w, h] = size.map(|n| n.div_ceil(step));
    let stride = (w as usize).checked_mul(4)?;
    let bytes = stride.checked_mul(h as usize)?;
    let mut pixels = Vec::new();
    pixels.try_reserve_exact(bytes).ok()?;
    pixels.resize(bytes, 0);
    let mut layers = gather_view(arena, picture, options, view);
    prepare(&mut layers, rect);
    let plain = layers.iter().all(Layer::plain);
    let mut visible = layers.iter().rev().filter(|layer| layer.style.visible);
    let top = visible.next().filter(|layer| {
        plain
            && matches!(layer.source, Source::Raster { .. })
            && !layer.style.clip
            && layer.style.opacity == 1.
            && layer.style.blend == sue_model::BlendMode::Normal
            && layer.mask.is_none()
            && layer.bend.is_none()
    });
    let alone = visible.next().is_none();

    // Each worker needs one accumulator per output column, even if the
    // entire frame reduces to one block. A large image can overflow u32.
    rows(&mut pixels, stride, 0, count, |ty, row| {
        let mut sums = vec![[0_u64; 4]; w as usize];
        let mut sources = Vec::new();
        let y0 = ty * step;
        let y1 = y0.saturating_add(step).min(height);
        for y in y0..y1 {
            if let Some(raw) = top.and_then(|layer| direct_row(layer, width, y, alone)) {
                for (sum, block) in sums.iter_mut().zip(raw.chunks(step as usize)) {
                    for &rgba in block {
                        // A clear texel contributes transparent black,
                        // regardless of hidden RGB in the surface.
                        if rgba[3] != 0 {
                            add(sum, rgba);
                        }
                    }
                }
                continue;
            }
            if plain {
                sources.clear();
                sources.extend(layers.iter().map(|layer| layer.row(y)));
            }
            for (tx, sum) in sums.iter_mut().enumerate() {
                let x0 = tx as u32 * step;
                for x in x0..x0.saturating_add(step).min(width) {
                    let color = if plain {
                        pixel_plain(&layers, &sources, x, y)
                    } else {
                        pixel(&layers, x, y)
                    };
                    // Round before summing, exactly as render_view does.
                    add(sum, color.map(|v| (v.clamp(0., 1.) * 255.).round() as u8));
                }
            }
        }
        for (tx, (slot, sum)) in row.as_chunks_mut::<4>().0.iter_mut().zip(sums).enumerate() {
            let columns = (width - tx as u32 * step).min(step);
            let n = u64::from(columns) * u64::from(y1 - y0);
            *slot = sum.map(|total| (total / n) as u8);
        }
    });
    Some((pixels, out))
}

fn add(sum: &mut [u64; 4], rgba: [u8; 4]) {
    for (total, value) in sum.iter_mut().zip(rgba) {
        *total += u64::from(value);
    }
}

// A plain top raster is already the composited row when opaque. A
// single raster also keeps its straight color at partial alpha.
fn direct_row<'a>(layer: &'a Layer<'_>, width: u32, y: u32, alone: bool) -> Option<&'a [[u8; 4]]> {
    let RowSource::Pixels { bytes, left, .. } = layer.row(y) else {
        return None;
    };
    let start = usize::try_from(left.checked_neg()?).ok()?;
    let pixels = bytes
        .as_chunks::<4>()
        .0
        .get(start..)?
        .get(..width as usize)?;
    (alone || pixels.iter().all(|p| p[3] == 255)).then_some(pixels)
}
