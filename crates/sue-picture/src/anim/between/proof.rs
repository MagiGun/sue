//! A proof shows the same canvas throughout the exposure. Leave the
//! letterbox clear even if an entire stroke would fit inside the bar.
use super::{Bitmap, Line, strokes, vector};
use sue_core::PixelStorage;

// Canvas edges need not land on whole proof pixels. Select pixel centers
// inside them, keeping one sample for an extremely thin canvas.
fn span(side: u32, inset: f32) -> std::ops::Range<u32> {
    let start = (inset - 0.5).ceil() as u32;
    let end = (side as f32 - inset - 0.5).ceil() as u32;
    start..end.max(start + 1)
}

struct Fit {
    scale: f32,
    dx: f32,
    dy: f32,
    bounds: [f32; 4],
    cols: std::ops::Range<u32>,
    rows: std::ops::Range<u32>,
}

fn fit(canvas: [u32; 2], size: [u32; 2]) -> Fit {
    let [w, h] = size.map(|n| n as f32);
    let [cw, ch] = canvas.map(|n| n as f32);
    let scale = (w / cw).min(h / ch);
    let dx = (w - cw * scale).max(0.) * 0.5;
    let dy = (h - ch * scale).max(0.) * 0.5;
    let bounds = [-dx / scale, -dy / scale, cw + dx / scale, ch + dy / scale];
    let cols = span(size[0], dx);
    let rows = span(size[1], dy);
    Fit {
        scale,
        dx,
        dy,
        bounds,
        cols,
        rows,
    }
}

pub(super) fn raster(bytes: &[u8], canvas: [u32; 2], size: [u32; 2]) -> Bitmap {
    let Fit {
        scale,
        dx,
        dy,
        bounds,
        cols,
        rows,
    } = fit(canvas, size);
    let [cw, ch] = canvas.map(|n| n as f32);
    // A single point sample can lose a whole stroke at thumbnail size.
    // Reduce coverage before sampling fractional letterbox positions.
    let reduced;
    let (source, [sw, sh]) = if scale < 1. {
        let crop = [cols.len() as u32, rows.len() as u32];
        reduced = crate::doc::resize_rgba(bytes, canvas, crop);
        if crop == size && dx == 0. && dy == 0. {
            return Bitmap {
                size,
                rgba: reduced,
                bounds,
            };
        }
        (reduced.as_slice(), crop)
    } else {
        (bytes, canvas)
    };
    let mut rgba = vec![0; (size[0] * size[1] * 4) as usize];
    let sx = sw as f32 / (cw * scale);
    let sy = sh as f32 / (ch * scale);
    for y in rows {
        let v = ((y as f32 + 0.5 - dy) * sy).clamp(0.5, sh as f32 - 0.5);
        for x in cols.clone() {
            let u = ((x as f32 + 0.5 - dx) * sx).clamp(0.5, sw as f32 - 0.5);
            let i = ((y * size[0] + x) * 4) as usize;
            rgba[i..i + 4].copy_from_slice(&crate::warp::sample(source, sw, sh, u, v));
        }
    }
    Bitmap { size, rgba, bounds }
}

pub(super) fn render(lines: &[Line], canvas: [u32; 2], size: [u32; 2]) -> Result<Bitmap, String> {
    let Fit {
        scale,
        dx,
        dy,
        bounds,
        cols,
        rows,
    } = fit(canvas, size);
    let [cw, ch] = canvas.map(|n| n as f32);
    let crop = [cols.len() as u32, rows.len() as u32];
    let error = || tr!("the-lines-cannot-be-drawn");

    // Magnify an already clipped cel. Scaling the brush up first can
    // expose ink that was never present in a tiny drawing's pixels.
    let tile = if scale >= 1. {
        vector::render(lines, canvas[0], canvas[1])
    } else {
        // For a large picture render just the fitted rectangle, never
        // the original canvas. Preserve fractional offsets for the guides.
        let x = dx - cols.start as f32;
        let y = dy - rows.start as f32;
        let dest = vector::corners([x, y, x + cw * scale, y + ch * scale]);
        let transform = vector::transform::Mapping::new([0., 0., cw, ch], dest, true)
            .ok_or_else(|| tr!("between-vector-preview-size"))?;
        let indices: Vec<_> = (0..lines.len()).collect();
        let mut projected = transform
            .project(lines, &indices, false)
            .map_err(|_| tr!("between-vector-unsupported"))?;
        strokes::preview_tapers(&mut projected, scale);
        vector::render(&projected, crop[0], crop[1])
    }
    .ok_or_else(error)?;
    let PixelStorage::U8(bytes) = tile.pixels() else {
        return Err(error());
    };
    // An odd number of spare pixels also puts the native cel half a
    // pixel between samples. Keep the same center as the guide mapping.
    let resample = scale > 1. || (scale == 1. && (dx.fract() != 0. || dy.fract() != 0.));
    let rgba = if !resample && size == crop {
        let pixels = bytes.clone();
        drop(tile);
        pixels.into_inner()
    } else {
        let mut dst = vec![0; (size[0] * size[1] * 4) as usize];
        let stride = cols.len() * 4;
        for (row, y) in rows.enumerate() {
            let i = ((y * size[0] + cols.start) * 4) as usize;
            let out = &mut dst[i..i + stride];
            if resample {
                let v = ((y as f32 + 0.5 - dy) / scale).clamp(0.5, ch - 0.5);
                for (pixel, x) in out.as_chunks_mut::<4>().0.iter_mut().zip(cols.clone()) {
                    let u = ((x as f32 + 0.5 - dx) / scale).clamp(0.5, cw - 0.5);
                    *pixel = crate::warp::sample(bytes, canvas[0], canvas[1], u, v);
                }
            } else {
                out.copy_from_slice(&bytes[row * stride..(row + 1) * stride]);
            }
        }
        dst
    };
    Ok(Bitmap { size, rgba, bounds })
}
