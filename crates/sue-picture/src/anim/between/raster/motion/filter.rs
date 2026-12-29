//! Match the affine filter when a bend shortens a local piece of ink.
//! Triangles sharing an edge use one sample grid in a destination pixel.
//! Reuse the warp renderer's edge ownership and a small scratch tile.

mod ink;
use super::{Image, Triangle, area, bounds, charge};
use crate::warp;
pub(super) use ink::ink;

pub(super) fn average([nx, ny]: [u32; 2], read: impl Fn(u32, u32) -> [u8; 4]) -> [u8; 4] {
    if nx == 1 && ny == 1 {
        return read(0, 0);
    }
    let mut rgb = [0_u64; 3];
    let mut coverage = 0_u64;
    for j in 0..ny {
        for i in 0..nx {
            let pixel = read(i, j);
            let alpha = u64::from(pixel[3]);
            coverage += alpha;
            for (sum, c) in rgb.iter_mut().zip(pixel) {
                *sum += u64::from(c) * alpha;
            }
        }
    }
    let count = u64::from(nx * ny);
    let alpha = (coverage + count / 2) / count;
    if alpha == 0 {
        return [0; 4];
    }
    let [r, g, b] = rgb.map(|sum| ((sum + coverage / 2) / coverage) as u8);
    [r, g, b, alpha as u8]
}

// Source distance of one horizontal and one vertical destination step.
// Each face is affine. The local derivative includes both the common
// transform and the residual pin correction.
fn samples((from, to): &(Triangle, Triangle)) -> [u32; 2] {
    let edges =
        |[a, b, c]: Triangle| [b, c].map(|p| [f64::from(p[0] - a[0]), f64::from(p[1] - a[1])]);
    let [[u, v], [s, t]] = edges(*from);
    let [[a, c], [b, d]] = edges(*to);
    let det = (a * d - b * c).abs();
    if det < 1e-6 {
        return [1, 1];
    }
    [
        (u * d - s * c).hypot(v * d - t * c),
        (s * a - u * b).hypot(t * a - v * b),
    ]
    .map(|span| {
        let n = span / det;
        // The affine fit permits at most 64 per inverse component.
        // Bound the additional contraction of a local sliver too.
        if n > 1.5 { n.ceil().min(96.) as u32 } else { 1 }
    })
}

pub(super) fn bent(
    out: &mut Image,
    source: &Image,
    faces: &[(Triangle, Triangle)],
    work: &mut u64,
) -> Result<(), String> {
    let size = out.size();
    let draw = |pixels: &mut [u8], target, triangles: &[(Triangle, Triangle)]| {
        let [w, h] = source.size();
        warp::draw_bend_with((pixels, target), triangles, false, |x, y| {
            ink(&source.pixels, w, h, x, y)
        });
    };
    let bounds_and_taps: Vec<_> = faces
        .iter()
        .map(|face| (bounds(face.1, size), samples(face)))
        .collect();
    let mut direct = false;
    let mut dirty = [size[0], size[1], 0, 0];
    for &(rect @ [l, t, r, b], taps) in &bounds_and_taps {
        if taps == [1, 1] {
            direct = true;
        } else if area(rect) > 0 {
            dirty = [
                dirty[0].min(l),
                dirty[1].min(t),
                dirty[2].max(r),
                dirty[3].max(b),
            ];
        }
    }
    if direct {
        // Sampling an unmoved line between its texel centers would
        // soften it. Keep this pass outside the contracting faces.
        draw(&mut out.pixels, size, faces);
    }
    if dirty[0] >= dirty[2] || dirty[1] >= dirty[3] {
        return Ok(());
    }

    const TILE: u32 = 512;
    let mut scratch = Image::blank([0, 0, TILE, TILE])?.pixels;
    let mut active = Vec::with_capacity(faces.len());
    let mut affected = Vec::with_capacity(faces.len());
    let mut pending = vec![dirty];
    while let Some(rect @ [x, y, r, b]) = pending.pop() {
        charge(work, faces.len() as u64)?;
        active.clear();
        affected.clear();
        let mut taps = [1_u32, 1];
        let mut cost = area(rect);
        for (&face, &([l, t, right, bottom], grid)) in faces.iter().zip(&bounds_and_taps) {
            let overlap = [x.max(l), y.max(t), r.min(right), b.min(bottom)];
            if overlap[0] < overlap[2] && overlap[1] < overlap[3] {
                cost += area(overlap);
                taps = [taps[0].max(grid[0]), taps[1].max(grid[1])];
                active.push(face);
                if grid != [1, 1] {
                    affected.push(overlap);
                }
            }
        }
        if affected.is_empty() {
            continue;
        }
        let [nx, ny] = taps;
        let (sw, sh) = ((r - x) * nx, (b - y) * ny);
        if u64::from(sw) * u64::from(sh) > u64::from(TILE * TILE) {
            if sw >= sh {
                let mid = (x + r) / 2;
                pending.extend([[x, y, mid, b], [mid, y, r, b]]);
            } else {
                let mid = (y + b) / 2;
                pending.extend([[x, y, r, mid], [x, mid, r, b]]);
            }
            continue;
        }

        // The caller charged one pass over the output and face boxes.
        // Count every extra tap, including overlaps and a direct pass.
        charge(work, cost * u64::from(nx * ny - u32::from(!direct)))?;
        for (_, to) in &mut active {
            *to = to.map(|[u, v]| [(u - x as f32) * nx as f32, (v - y as f32) * ny as f32]);
        }
        let tile = &mut scratch[..(sw * sh * 4) as usize];
        tile.fill(0);
        draw(tile, [sw, sh], &active);
        let pixels = tile.as_chunks::<4>().0;
        let dst = out.pixels.as_chunks_mut::<4>().0;
        if affected.len() == active.len() {
            affected.clear();
            affected.push(rect);
        }
        for &[l, t, right, bottom] in &affected {
            for j in t..bottom {
                for i in l..right {
                    let at = ((j - y) * ny * sw + (i - x) * nx) as usize;
                    dst[(j * size[0] + i) as usize] =
                        average(taps, |dx, dy| pixels[at + (dy * sw + dx) as usize]);
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn squeezing_two_islands_does_not_blur_the_stationary_line_between_them() {
        let mut source = Image::blank([0, 0, 24, 4]).unwrap();
        for row in source.pixels.as_chunks_mut::<4>().0.as_chunks_mut::<24>().0 {
            for x in [0, 12, 23] {
                row[x] = [9, 25, 51, 255];
            }
        }
        let mut faces = Vec::new();
        for (left, width, shift) in [(0., 0.25, 0.), (10., 1., 10.), (20., 0.25, 23.)] {
            let a = [left, 0.];
            let b = [left + 4., 0.];
            let c = [left + 4., 4.];
            let d = [left, 4.];
            for from in [[a, b, c], [a, c, d]] {
                faces.push((from, from.map(|[x, y]| [shift + (x - left) * width, y])));
            }
        }
        let mut out = Image::blank(source.rect).unwrap();
        let mut work = 10_000;
        bent(&mut out, &source, &faces, &mut work).unwrap();
        for row in out.pixels.as_chunks::<4>().0.as_chunks::<24>().0 {
            assert_eq!(row[0], [9, 25, 51, 64]);
            assert_eq!(row[11], [0; 4]);
            assert_eq!(row[12], [9, 25, 51, 255]);
            assert_eq!(row[13], [0; 4]);
            assert_eq!(row[23], [9, 25, 51, 64]);
        }
    }

    #[test]
    fn contraction_crosses_both_a_triangle_edge_and_the_scratch_tile_boundary() {
        let mut source = Image::blank([0, 0, 1028, 257]).unwrap();
        for row in source
            .pixels
            .as_chunks_mut::<4>()
            .0
            .as_chunks_mut::<1028>()
            .0
        {
            row[512] = [19, 27, 101, 255];
        }
        let a = [0., 0.];
        let b = [1028., 0.];
        let c = [1028., 257.];
        let d = [0., 257.];
        let faces = [[a, b, c], [a, c, d]].map(|from| (from, from.map(|[x, y]| [x / 4., y])));
        let mut out = Image::blank([0, 0, 257, 257]).unwrap();
        let mut work = 0;
        assert!(bent(&mut out, &source, &faces, &mut work).is_err());
        work = 1_000_000;
        bent(&mut out, &source, &faces, &mut work).unwrap();
        for row in out.pixels.as_chunks::<4>().0.as_chunks::<257>().0 {
            assert_eq!(row[127], [0; 4]);
            assert_eq!(row[128], [19, 27, 101, 64]);
            assert_eq!(row[129], [0; 4]);
        }
    }
}
