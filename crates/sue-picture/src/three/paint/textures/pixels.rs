//! Material space only. Vertex colors, posing, view lighting and the
//! temporary clay display are not part of the editable texture.

use std::borrow::Cow;

use super::{Package, SIDE, Slot};

/// Area filtering for reductions. For enlargement, provide one repeated
/// texel on each side to the normal premultiplied bilinear sampler, so
/// the UV repeat seam never grows a transparent fringe.
fn resized<'a>(rgba: &'a [u8], from: [u32; 2], to: [u32; 2]) -> Cow<'a, [u8]> {
    if from == to {
        return Cow::Borrowed(rgba);
    }
    let reduced = [from[0].min(to[0]), from[1].min(to[1])];
    let small = if reduced == from {
        Cow::Borrowed(rgba)
    } else {
        Cow::Owned(crate::doc::resize_rgba(rgba, from, reduced))
    };
    if reduced == to {
        return small;
    }
    let [w, h] = reduced.map(|n| n as usize);
    let stride = (w + 2) * 4;
    let mut padded = vec![0; (h + 2) * stride];
    for (y, row) in padded.chunks_exact_mut(stride).enumerate() {
        let start = ((y + h - 1) % h) * w * 4;
        let input = &small[start..start + w * 4];
        row[..4].copy_from_slice(&input[input.len() - 4..]);
        row[4..stride - 4].copy_from_slice(input);
        row[stride - 4..].copy_from_slice(&input[..4]);
    }
    let [width, height] = to;
    let x_scale = w as f32 / width as f32;
    let y_scale = h as f32 / height as f32;
    let mut out = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        let v = 1. + (y as f32 + 0.5) * y_scale;
        for x in 0..width {
            let u = 1. + (x as f32 + 0.5) * x_scale;
            out.extend_from_slice(&crate::warp::sample(
                &padded,
                reduced[0] + 2,
                reduced[1] + 2,
                u,
                v,
            ));
        }
    }
    Cow::Owned(out)
}

fn base(slot: &Slot<'_>) -> Vec<u8> {
    let Some(image) = slot.image else {
        let [r, g, b] = slot.color;
        return [r, g, b, 255].repeat((slot.size[0] * slot.size[1]) as usize);
    };
    let mut pixels = resized(&image.rgba, image.size, slot.size).into_owned();
    if slot.color != [255; 3] {
        for px in pixels.as_chunks_mut::<4>().0 {
            for (channel, tint) in px.iter_mut().zip(slot.color) {
                *channel = ((u16::from(*channel) * u16::from(tint) + 127) / 255) as u8;
            }
        }
    }
    pixels
}

/// Straight RGBA for both files. Keep fractional edge colors until the
/// final division, including where the imported texture is transparent.
fn over(base: &mut [u8], paint: &[u8]) {
    for (dst, src) in base
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip(paint.as_chunks::<4>().0)
    {
        match src[3] {
            0 => continue,
            255 => dst.copy_from_slice(src),
            a => {
                let top = u32::from(a) * 255;
                let bottom = u32::from(dst[3]) * (255 - u32::from(a));
                let total = top + bottom;
                for i in 0..3 {
                    dst[i] = ((u32::from(src[i]) * top + u32::from(dst[i]) * bottom + total / 2)
                        / total) as u8;
                }
                dst[3] = ((total + 127) / 255) as u8;
            }
        }
    }
}

pub(super) fn write(
    archive: &mut Package<'_>,
    slot: &Slot<'_>,
    mut progress: impl FnMut(f32) -> Result<(), String>,
) -> Result<(), String> {
    let mut color = base(slot);
    progress(0.15)?;
    if let Some(paint) = slot.paint {
        archive.png(slot, "Base", &color)?;
        progress(0.3)?;
        if slot.size != [SIDE; 2] {
            archive.file(
                &format!("{}/Original paint.png", slot.folder),
                &sue_io::encode_png_rgba(SIDE, SIDE, paint)?,
            )?;
            progress(0.4)?;
        }
        let ink = resized(paint, [SIDE; 2], slot.size);
        progress(0.55)?;
        archive.png(slot, "Paint", &ink)?;
        progress(0.65)?;
        over(&mut color, &ink);
    }
    progress(0.75)?;
    archive.png(slot, "Color", &color)?;
    progress(1.)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ink_layers_are_straight_alpha_and_uv_sampling_repeats() {
        let mut background = [212, 37, 19, 0, 20, 40, 60, 255, 255, 0, 0, 128];
        over(
            &mut background,
            &[5, 120, 35, 128, 220, 80, 0, 128, 0, 0, 255, 128],
        );
        assert_eq!(
            background,
            [5, 120, 35, 128, 120, 60, 30, 255, 85, 0, 170, 192]
        );
        let texels = [0, 255, 0, 255, 255, 0, 0, 0];
        let up = resized(&texels, [2, 1], [4, 2]);
        assert_eq!(&up[..4], &[0, 255, 0, 191]);
        assert_eq!(&up[12..16], &[0, 255, 0, 64]);
        let down = resized(&texels, [2, 1], [1, 1]);
        assert_eq!(&down[..], &[0, 255, 0, 128]);
    }
}
