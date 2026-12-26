//! A worn graphite point. The cut face has a few flats, a chipped
//! perimeter and small pits. All three travel with the tip, independently
//! of the paper texture fixed to the layer.

use crate::brush::TipShape;
use sue_brush::texture::Paper;

pub(super) fn tip() -> TipShape {
    const SIDE: u32 = 96;
    let grain = Paper::builtin("grain").expect("the built-in drawing paper");
    let mean = grain.mean();
    let mut cover = Vec::with_capacity((SIDE * SIDE) as usize);
    for y in 0..SIDE {
        for x in 0..SIDE {
            let (x, y) = (x as f32 + 0.5, y as f32 + 0.5);
            let u = x * 2.0 / SIDE as f32 - 1.0;
            let v = y * 2.0 / SIDE as f32 - 1.0;
            // Distance inside each of the flats, in radii. Nothing
            // clips this to a disc: a corner can project past one radius.
            let face = (0.86 - (u + 0.18 * v).abs())
                .min(0.82 - (v - 0.12 * u).abs())
                .min(0.88 - (0.62 * u + 0.78 * v + 0.06).abs())
                .min(0.83 - (0.80 * u - 0.60 * v - 0.08).abs());
            let chip = grain.sample(31.0 + x * 0.38, y * 0.38, 1.0) - mean;
            let grit = grain.sample(103.0 + x, 109.0 + y, 1.0) - mean;
            let edge = (0.5 + 5.0 * (face + 0.85 * chip + 0.65 * grit)).clamp(0.0, 1.0);
            let lead = (1.07 + 1.65 * chip + 1.9 * grit).clamp(0.0, 1.0);
            cover.push(edge * lead);
        }
    }
    TipShape {
        name: sue_brush::presets::GRAPHITE.to_owned(),
        side: SIDE,
        cover,
        colors: None,
        opaque_rgba: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn graphite_has_a_repeatable_broken_rim() {
        let mask = tip();
        assert_eq!(mask, tip());
        let mut rim = [0; 3];
        for (at, &alpha) in mask.cover.iter().enumerate() {
            let n = mask.side as usize;
            let d = |p: usize| (p as f32 + 0.5) * 2.0 / n as f32 - 1.0;
            let r2 = d(at % n).powi(2) + d(at / n).powi(2);
            if (0.72..0.9).contains(&r2) {
                rim[if alpha == 0.0 {
                    0
                } else if alpha < 0.8 {
                    1
                } else {
                    2
                }] += 1;
            }
        }
        assert!(rim.iter().all(|&count| count > 30), "{rim:?}");
    }
}
