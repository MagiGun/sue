//! Keep fine lines sharp through a turn. Use interpolating cubic
//! weights inside the source. Preserve the linear footprint at its
//! transparent boundary, and never mix in hidden RGB.
use crate::warp::sample;

// Resample the changing edge across its neighboring pixels. Clamp
// coverage and color to the four central texels to avoid halos on
// flat paint. Hidden RGB is never included in the interpolation.
pub(in crate::anim::between::raster::motion) fn ink(
    source: &[u8],
    width: u32,
    height: u32,
    x: f32,
    y: f32,
) -> [u8; 4] {
    let (u, v) = (x - 0.5, y - 0.5);
    let (l, top) = (u.floor(), v.floor());
    if !(l >= 1. && top >= 1. && l + 2. < width as f32 && top + 2. < height as f32) {
        return sample(source, width, height, x, y);
    }
    let w = width as usize;
    let p = source.as_chunks::<4>().0;
    let at = (top as usize) * w + l as usize;
    let centers = [p[at], p[at + 1], p[at + w], p[at + w + 1]];
    if centers.iter().all(|c| c[3] == 0) {
        return [0; 4];
    }
    if centers.iter().all(|c| *c == centers[0]) {
        return centers[0];
    }
    if l == u && v == top {
        return if centers[0][3] > 0 {
            centers[0]
        } else {
            [0; 4]
        };
    }
    let coeff = |t: f32| {
        let f = 1. - t;
        let outer = -0.5 * t * f;
        let a = outer * f;
        let b = outer * t;
        [a, f - 2. * a + b, t + a - 2. * b, b]
    };
    let wx = coeff(u - l);
    let wy = coeff(v - top);
    let mut sum = [0f32; 4];
    for (j, dy) in wy.into_iter().enumerate() {
        let i = at - w - 1 + j * w;
        for (t, dx) in p[i..i + 4].iter().zip(wx) {
            let weight = f32::from(t[3]) * dx * dy;
            for k in 0..3 {
                sum[k] += f32::from(t[k]) * weight;
            }
            sum[3] += weight;
        }
    }
    let mut lo = [255; 4];
    let mut hi = [0; 4];
    for c in centers {
        for k in 0..4 {
            if k == 3 || c[3] > 0 {
                lo[k] = lo[k].min(c[k]);
                hi[k] = hi[k].max(c[k]);
            }
        }
    }
    let alpha = (sum[3].round() as u8).clamp(lo[3], hi[3]);
    if alpha == 0 {
        return [0; 4];
    }
    if sum[3] < 0.5 {
        return sample(source, width, height, x, y);
    }
    let mut output = [alpha; 4];
    for k in 0..3 {
        output[k] = ((sum[k] / sum[3]).round() as u8).clamp(lo[k], hi[k]);
    }
    output
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cubic_stays_within_the_contact_colors_and_never_adds_hidden_rgb() {
        let clear = [11, 245, 37, 0];
        let red = [210, 25, 12, 192];
        let mut pixels = [clear; 64];
        for row in pixels.as_chunks_mut::<8>().0 {
            row[2..4].fill(red);
        }
        let raw = pixels.as_flattened();
        for i in 0..=128 {
            let x = i as f32 / 16.;
            let p = ink(raw, 8, 8, x, 4.);
            assert!(p[3] <= 192);
            if p[3] > 0 {
                assert_eq!(p[..3], red[..3]);
            } else {
                assert_eq!(p, [0; 4]);
            }
            if x <= 1.5 || x >= 4.5 {
                assert_eq!(p, [0; 4]);
            }
        }
        assert_eq!(ink(raw, 8, 8, 2.5, 3.5), red);
        assert_eq!(ink(raw, 8, 8, 4., 3.5), [210, 25, 12, 96]);
        assert_eq!(ink(raw, 8, 8, 3., 3.5), red);
    }

    #[test]
    fn fine_ink_has_steeper_sides_without_halos_or_color_changes_on_flat_paint() {
        let paper = [219, 177, 143, 255];
        let line = [28, 15, 53, 255];
        let mut pixels = [paper; 64];
        for row in pixels.as_chunks_mut::<8>().0 {
            row[3] = line;
        }
        let raw = pixels.as_flattened();
        assert_eq!(ink(raw, 8, 8, 3.5, 3.5), line);
        assert_eq!(ink(raw, 8, 8, 2., 3.5), paper);
        assert_eq!(ink(raw, 8, 8, 5., 3.5), paper);
        assert!(ink(raw, 8, 8, 3.25, 3.5)[0] < sample(raw, 8, 8, 3.25, 3.5)[0]);
        for i in 0..=64 {
            let p = ink(raw, 8, 8, i as f32 / 8., 4.);
            assert_eq!(p[3], sample(raw, 8, 8, i as f32 / 8., 4.)[3]);
            for k in 0..3 {
                assert!((line[k]..=paper[k]).contains(&p[k]));
            }
        }
    }
}
