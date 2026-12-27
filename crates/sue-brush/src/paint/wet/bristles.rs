//! The contact line across a round oil brush. A sparse tuft leaves a
//! narrow groove in the direction of travel. Its neighbors can refill
//! that groove when the brush turns or pressure changes.
use crate::math::chance;
use crate::raster::PixelRect;

#[derive(Clone, Debug)]
pub(super) struct Bristles {
    // A pair of cross sections and the current distance in tip widths.
    // Preview dabs advance an independent copy of this state.
    seed: u64,
    gaps: Vec<[f32; 2]>,
    depth: f32,
    opening: f32,
    progress: f32,
    strip: u64,
}

fn gap(seed: u64, index: u64, strip: u64) -> f32 {
    let seed = seed ^ strip.wrapping_mul(0x9e37_79b9_7f4a_7c15);
    // Some clusters of bristles cling together, while others spread.
    // Move their boundaries off the regular cross-section grid.
    let offset = chance(seed, index / 3, 0x6f696c77);
    let tuft = chance(seed, (index + (3. * offset) as u64) / 5, 0x6f696c74);
    let hair = chance(seed, index, 0x6f696c68);
    (0.45 * tuft * tuft + 1.08 * hair * hair * hair).min(1.)
}

fn soften(t: f32) -> f32 {
    t * t * (3. - 2. * t)
}

impl Bristles {
    const MAX: usize = 384;

    pub(super) fn new(seed: u64, diameter: f32, strength: f32) -> Self {
        // Interleave coarse gaps between tufts and fine gaps between hairs.
        let hairs = (diameter * 0.6 + diameter.sqrt())
            .round()
            .clamp(9., Self::MAX as f32) as u64;
        let gaps = (0..=hairs)
            .map(|i| [gap(seed, i, 0), gap(seed, i, 1)])
            .collect();
        Self {
            seed,
            gaps,
            depth: (strength * 1.16).clamp(0., 0.63),
            opening: 0.,
            progress: 0.,
            strip: 0,
        }
    }

    fn advance(&mut self, widths: f32) {
        // The hairs part gradually after contact. An abrupt change at
        // the second dab would leave a dark circle at each touchdown.
        self.opening = (self.opening + 1.2 * widths).min(1.);
        self.progress += (0.62 * widths).min(1.);
        if self.progress >= 1. {
            self.progress -= 1.;
            self.strip = self.strip.wrapping_add(1);
            for (i, g) in self.gaps.iter_mut().enumerate() {
                *g = [g[1], gap(self.seed, i as u64, self.strip.wrapping_add(1))];
            }
        }
    }

    pub(super) fn comb(
        &mut self,
        from: [f32; 2],
        to: [f32; 2],
        radius: f32,
        rect: PixelRect,
        cover: &mut [f32],
    ) {
        let dx = to[0] - from[0];
        let dy = to[1] - from[1];
        let step = (dx * dx + dy * dy).sqrt();
        // Dots and very narrow marks retain continuous coverage.
        if radius <= 2. || step < 0.001 {
            return;
        }
        self.advance(step / (radius * 2.));
        let depth = self.depth * ((radius - 2.) / 5.).min(1.) * soften(self.opening);
        let t = soften(self.progress);
        let mut mask = [0.; Self::MAX + 1];
        for (v, [a, b]) in mask.iter_mut().zip(self.gaps.iter().copied()) {
            *v = depth * (a + (b - a) * t);
        }
        let n = self.gaps.len() - 1;
        let scale = 0.5 * n as f32 / (radius * step);
        let across = [-dy * scale, dx * scale];
        let x0 = rect.x0 as f32 + 0.5 - to[0];
        let y0 = rect.y0 as f32 + 0.5 - to[1];
        let width = (rect.x1 - rect.x0) as usize;
        for (y, row) in cover.chunks_exact_mut(width.max(1)).enumerate() {
            let base = n as f32 * 0.5 + across[1] * (y0 + y as f32);
            for (x, alpha) in row.iter_mut().enumerate() {
                if *alpha <= 0. {
                    continue;
                }
                let p = (base + across[0] * (x0 + x as f32)).clamp(0., n as f32);
                let i = (p as usize).min(n - 1);
                let a = mask[i];
                let gap = a + (mask[i + 1] - a) * (p - i as f32);
                *alpha *= 1. - gap;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn oil_paint_hairs_open_smoothly_and_refresh_along_a_long_line() {
        let mut brush = Bristles::new(198, 64., 0.2);
        let rect = PixelRect {
            x0: 0,
            y0: 0,
            x1: 64,
            y1: 64,
        };
        let mut profiles = Vec::new();
        for _ in 0..96 {
            let mut cover = vec![1.; 64 * 64];
            brush.comb([28., 32.], [32., 32.], 32., rect, &mut cover);
            profiles.push(cover.into_iter().step_by(64).collect::<Vec<_>>());
        }
        let minimum = profiles[0].iter().copied().fold(1., f32::min);
        assert!(minimum > 0.99);
        for pair in profiles.windows(2) {
            assert!(
                pair[0]
                    .iter()
                    .zip(&pair[1])
                    .all(|(a, b)| (a - b).abs() < 0.042)
            );
        }
        let change = |a: usize, b: usize| {
            profiles[a]
                .iter()
                .zip(&profiles[b])
                .map(|(x, y)| (x - y).abs())
                .sum::<f32>()
        };
        assert!(change(29, 86) > 1. && change(29, 30) < change(29, 86) * 0.18);
    }

    #[test]
    fn oil_paint_tracks_the_hand_and_never_opens_holes_in_fine_lines() {
        let rect = PixelRect {
            x0: 0,
            y0: 0,
            x1: 64,
            y1: 64,
        };
        let comb = |seed, radius, from| {
            let mut cover = vec![1.; 64 * 64];
            Bristles::new(seed, 64., 0.2).comb(from, [32., 32.], radius, rect, &mut cover);
            cover
        };
        let across = comb(12, 32., [-28., 32.]);
        assert_eq!(across, comb(12, 32., [-28., 32.]));
        assert_ne!(across, comb(513, 32., [-28., 32.]));
        let down = comb(12, 32., [32., -28.]);
        let mut min = 1f32;
        let mut max = 0f32;
        for y in 0..64 {
            for x in 0..64 {
                let v = across[y * 64 + x];
                assert_eq!(v, across[y * 64]);
                assert!((v - down[x * 64 + 63 - y]).abs() < 1.0e-5);
                min = min.min(v);
                max = max.max(v);
            }
        }
        assert!(max - min > 0.11 && min >= 0.65);
        for (from, radius) in [([32., 32.], 32.), ([17., 22.], 1.5)] {
            assert!(comb(43, radius, from).iter().all(|&x| x == 1.));
        }
    }
}
