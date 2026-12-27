//! Enlarge a camera preview. Adjacent output pixels share the same four
//! source texels for a whole span, often all paper or a single flat color.

use super::{PixelFormat, RasterTile2D, in_bands};

type Pixel = [u8; 4];

pub(super) fn enlarge(tile: &RasterTile2D, [w, h]: [u32; 2], step: u32) -> Option<RasterTile2D> {
    let pixels = tile.bytes()?.as_chunks::<4>().0;
    let mut out = RasterTile2D::new(w, h, PixelFormat::Rgba8).ok()?;
    let width = tile.width() as usize;
    let source = |n: usize, count: u32| {
        ((n as f32 + 0.5) / step as f32).clamp(0.5, count as f32 - 0.5) - 0.5
    };
    // The left tap starts at column zero and advances at most one column
    // per pixel. Record its runs and fractions once for all worker bands.
    let mut starts = Vec::with_capacity(width + 1);
    let mut fractions = Vec::with_capacity(w as usize);
    for x in 0..w as usize {
        let u = source(x, tile.width());
        let left = u as usize;
        if left == starts.len() {
            starts.push(x);
        }
        fractions.push(u - left as f32);
    }
    starts.push(w as usize);
    in_bands(
        out.bytes_mut()?.as_chunks_mut::<4>().0,
        w as usize,
        |first, band| {
            for (row, line) in band.chunks_exact_mut(w as usize).enumerate() {
                let v = source(first + row, tile.height());
                let y = v as usize;
                let fy = v - y as f32;
                let top = &pixels[y * width..][..width];
                let bottom = &pixels[(y + 1).min(tile.height() as usize - 1) * width..][..width];
                for (x, &[start, end]) in starts.array_windows::<2>().enumerate() {
                    let right = (x + 1).min(width - 1);
                    let (a, b, c, d) = (top[x], top[right], bottom[x], bottom[right]);
                    if (a[3] | b[3] | c[3] | d[3]) == 0 {
                        // The output is already clear, including RGB under zero alpha.
                        continue;
                    }
                    let span = &mut line[start..end];
                    if a == b && a == c && a == d {
                        span.fill(a);
                    } else {
                        mixed(span, &fractions[start..end], fy, [a, b, c, d]);
                    }
                }
            }
        },
    );
    Some(out)
}

// Unpack once per span. Keep warp::sample's order of operations, including
// multiplying the two weights before alpha, to preserve rounding at edges.
fn mixed(span: &mut [Pixel], fractions: &[f32], fy: f32, taps: [Pixel; 4]) {
    let colors = taps.map(|[r, g, b, a]| {
        [
            f32::from(r),
            f32::from(g),
            f32::from(b),
            f32::from(a) / 255.,
        ]
    });
    for (pixel, &fx) in span.iter_mut().zip(fractions) {
        let weights = [
            (1. - fx) * (1. - fy),
            fx * (1. - fy),
            (1. - fx) * fy,
            fx * fy,
        ];
        let mut sum = [0.; 4];
        for (&[r, g, b, a], weight) in colors.iter().zip(weights) {
            let opacity = a * weight;
            sum[0] += r * opacity;
            sum[1] += g * opacity;
            sum[2] += b * opacity;
            sum[3] += opacity;
        }
        let [r, g, b, alpha] = sum;
        if alpha > 1e-6 {
            *pixel = [
                (r / alpha).round() as u8,
                (g / alpha).round() as u8,
                (b / alpha).round() as u8,
                (alpha * 255.).round() as u8,
            ];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::warp;

    // The original per-pixel sampler, including its clipped edge path.
    fn reference(tile: &RasterTile2D, [w, h]: [u32; 2], step: u32) -> RasterTile2D {
        let pixels = tile.bytes().unwrap();
        let mut out = RasterTile2D::new(w, h, PixelFormat::Rgba8).unwrap();
        let stride = w as usize * 4;
        let source =
            |n: usize, count: u32| ((n as f32 + 0.5) / step as f32).clamp(0.5, count as f32 - 0.5);
        in_bands(out.bytes_mut().unwrap(), stride, |first, band| {
            for (row, line) in band.chunks_exact_mut(stride).enumerate() {
                let y = source(first + row, tile.height());
                for (x, pixel) in line.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                    *pixel = warp::sample(
                        pixels,
                        tile.width(),
                        tile.height(),
                        source(x, tile.width()),
                        y,
                    );
                }
            }
        });
        out
    }

    fn scene(size: [u32; 2], step: u32, dense: bool) -> RasterTile2D {
        let [w, h] = size.map(|n| n.div_ceil(step));
        let mut tile = RasterTile2D::new(w, h, PixelFormat::Rgba8).unwrap();
        let mut seed = 0x5947_36cf_u32;
        let pixels = tile.bytes_mut().unwrap().as_chunks_mut::<4>().0;
        for (i, pixel) in pixels.iter_mut().enumerate() {
            let (x, y) = (i as u32 % w, i as u32 / w);
            if dense {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                *pixel = seed.to_le_bytes();
            } else if x == w / 2 || y == h / 2 {
                *pixel = [47, 23, 19, 255];
            } else if (w / 4..3 * w / 4).contains(&x) && (h / 3..2 * h / 3).contains(&y) {
                *pixel = [11, 202, 96, 97];
            }
        }
        tile
    }

    fn compare(tile: &RasterTile2D, size: [u32; 2], step: u32) {
        let expected = reference(tile, size, step);
        let got = enlarge(tile, size, step).unwrap();
        assert_eq!([got.width(), got.height()], size);
        let before = expected.bytes().unwrap();
        let after = got.bytes().unwrap();
        if let Some(i) = before.iter().zip(after).position(|(a, b)| a != b) {
            let pixel = i / 4 * 4;
            panic!(
                "size {size:?}, step {step}, byte {i}: {:?} expected {:?}",
                &after[pixel..pixel + 4],
                &before[pixel..pixel + 4]
            );
        }
    }

    #[test]
    fn preview_matches_per_pixel_sampling_on_full_and_partial_grids() {
        for size in [
            [1_u32, 83],
            [107, 1],
            [12, 11],
            [132, 96],
            [51, 137],
            [497, 43],
            [20000, 1],
        ] {
            for step in [2, 3, 4, 5, 7, 13, 31, 127] {
                if step <= size[0].max(size[1]) {
                    for dense in [true, false] {
                        compare(&scene(size, step, dense), size, step);
                    }
                }
            }
        }
    }

    #[test]
    fn preview_respects_hidden_rgb_and_faint_edges() {
        let mut tile = RasterTile2D::new(7, 5, PixelFormat::Rgba8).unwrap();
        let pixels = tile.bytes_mut().unwrap().as_chunks_mut::<4>().0;
        for (i, pixel) in pixels.iter_mut().enumerate() {
            *pixel = match i % 7 {
                0..=2 => [i as u8, 73, 255, 0],
                3 => [212, 9, 101, 1],
                4 => [250, 255, 0, 254],
                _ => [31, 20, 43, 1],
            };
        }
        for step in [2, 3, 6, 17, 71] {
            compare(&tile, [7 * step, 5 * step], step);
            compare(&tile, [6 * step + 1, 4 * step + 1], step);
        }
        // At the corner of a lone faint texel, some weights fall below
        // the sampler's cutoff while other pixels round to zero alpha
        // and retain straight RGB.
        let mut corner = RasterTile2D::new(2, 2, PixelFormat::Rgba8).unwrap();
        corner.bytes_mut().unwrap()[12..].copy_from_slice(&[88, 214, 7, 1]);
        compare(&corner, [128, 128], 64);
    }

    #[test]
    #[ignore = "headless timing comparison, run with --ignored --nocapture"]
    fn world_upscale_timing() {
        use sue_core::clock::Instant;
        for size in [[2334_u32, 1658], [4096, 3072]] {
            for step in [size[0].div_ceil(1024), size[0].div_ceil(320)] {
                for dense in [false, true] {
                    let tile = scene(size, step, dense);
                    let run = |fast| {
                        let start = Instant::now();
                        let out = if fast {
                            enlarge(&tile, size, step).unwrap()
                        } else {
                            reference(&tile, size, step)
                        };
                        (out, start.elapsed())
                    };
                    // Warm up both paths. Alternate order and report the median.
                    let (mut before, mut after) = (Vec::new(), Vec::new());
                    for (i, fast) in [false, true, false, true].into_iter().enumerate() {
                        let (a, ta) = run(fast);
                        let (b, tb) = run(!fast);
                        assert!(
                            a.bytes() == b.bytes(),
                            "size {size:?}, step {step}, dense {dense}"
                        );
                        if i > 0 {
                            before.push(if fast { tb } else { ta });
                            after.push(if fast { ta } else { tb });
                        }
                    }
                    before.sort_unstable();
                    after.sort_unstable();
                    let kind = if dense { "textured" } else { "sparse" };
                    println!(
                        "{size:?} step {step} {kind}, identical RGBA. Per pixel {:?}, spans {:?}",
                        before[1], after[1]
                    );
                }
            }
        }
    }
}
