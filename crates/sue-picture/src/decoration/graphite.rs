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
            // The long bevel carries the mark. One corner is worn
            // down to a facet, with a narrow split on the high side.
            let along = u + 0.24 * v;
            let side = v - 0.15 * u;
            let split = (1.0 - 18.0 * (side + 0.43 + 0.12 * u).abs()).clamp(0.0, 1.0);
            let face = (0.71 - (along - 0.065).abs())
                .min(0.767 - v + 0.13 * u - 0.12 * u * u)
                .min(0.79 + side + 0.13 * along - 0.075 * along * along)
                .min(0.77 - 0.67 * u - 0.70 * v)
                .min(0.81 + 0.83 * u - 0.69 * v)
                .min(0.73 + 0.76 * u + 0.65 * v - 0.23 * split);
            let chip = grain.sample(31.0 + x * 0.34, y * 0.45, 1.0) - mean;
            let grit = grain.sample(103.0 + x, 109.0 + y, 1.0) - mean;
            let edge = (0.48
                + 3.7 * (face + (0.156 - 0.046 * v) * chip + (0.103 - 0.042 * v) * grit))
                .clamp(0.0, 1.0);
            let lead =
                (0.97 + 0.75 * chip + 0.60 * grit - 0.11 * side - 0.12 * split).clamp(0.0, 1.0);
            let margin = ((1.0 - u.abs().max(v.abs())) * 12.0).clamp(0.0, 1.0);
            cover.push(edge * lead * margin);
        }
    }
    TipShape {
        name: sue_brush::presets::GRAPHITE.to_owned(),
        side: SIDE,
        long: 1,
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
