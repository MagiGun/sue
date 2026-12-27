//! The grain of a pencil or stick. One sample stays on the sheet.
//! The other describes the material left behind by this particular
//! worn face. Its angle, scale and offset stay fixed in layer space
//! through every dab and every re-planned tail of the stroke.

use super::{Texture, TextureMode, cos_sin, smoothstep, unit};
use crate::math::chance;

/// What a dry brush leaves on the paper. Store the material on the
/// brush itself so a renamed copy or a saved line keeps its character.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DryMedium {
    /// A worn graphite point.
    Graphite,
    /// A hard fine lead.
    Mechanical,
    /// A brittle charcoal stick.
    Charcoal,
    /// A wax crayon.
    Crayon,
    /// Soft, blending pastel.
    Pastel,
    /// Powdered chalk.
    Chalk,
}

impl DryMedium {
    /// Materials in the brush editor.
    pub const ALL: [Self; 6] = [
        Self::Graphite,
        Self::Mechanical,
        Self::Charcoal,
        Self::Crayon,
        Self::Pastel,
        Self::Chalk,
    ];

    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Graphite => "graphite",
            Self::Mechanical => "mechanical",
            Self::Charcoal => "charcoal",
            Self::Crayon => "crayon",
            Self::Pastel => "pastel",
            Self::Chalk => "chalk",
        }
    }

    pub(crate) fn read(bytes: &[u8]) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|medium| medium.name().as_bytes() == bytes)
    }
}

/// An anisotropic deposit sampled in the paper's frame. Precompute
/// the transform once at pen-down, including for large wet pastels.
#[derive(Clone, Copy, Debug)]
pub(super) struct Deposit {
    medium: DryMedium,
    along: [f32; 2],
    across: [f32; 2],
    footprint: f32,
    flecks: f32,
    pigment: f32,
    paper: f32,
}

impl Deposit {
    pub(super) fn new(medium: DryMedium, seed: u64, scale: f32) -> Self {
        let scale = if scale.is_finite() && scale > 1.0e-3 {
            scale
        } else {
            1.0
        };
        // Length and width in grain texels, maximum width in pixels,
        // and relative contributions of loose material and sheet.
        // Graphite drags out in fine slivers. A hard lead stays fine
        // even enlarged. Charcoal breaks in clumps. Wax catches in
        // flakes. Pastel smears and chalk leaves more loose powder.
        let (length, width, limit, pigment, paper) = match medium {
            DryMedium::Graphite => {
                // A point leaves short flecks. With more of the worn
                // face on the sheet, longer slivers ride over the tooth.
                let face = smoothstep(0.25, 1.22, scale);
                (
                    1.10 + 4.52 * face,
                    1.0,
                    0.79,
                    0.69 + 0.10 * face,
                    0.63 - 0.25 * face,
                )
            }
            DryMedium::Mechanical => (1.7, 0.70, 0.50, 0.60, 0.62),
            DryMedium::Charcoal => (3.3, 0.74, 0.74, 0.75, 0.45),
            DryMedium::Crayon => (2.1, 0.86, 0.81, 0.84, 0.45),
            DryMedium::Pastel => (4.2, 0.98, 0.79, 0.62, 0.52),
            DryMedium::Chalk => (1.3, 0.72, 0.64, 0.71, 0.48),
        };
        let wear = (scale * width / limit).max(1.0);
        let turn = if medium == DryMedium::Graphite {
            36.0
        } else {
            90.0
        };
        let (cos, sin) = cos_sin(turn * (chance(seed, 0, 0x6c65_6164) - 0.5));
        let along = wear / length;
        let across = wear / width;
        Self {
            medium,
            along: [cos * along, sin * along],
            across: [-sin * across, cos * across],
            footprint: (across / scale).max(1.30),
            flecks: 0.26 + 0.65 * (1.0 - smoothstep(0.13, 0.30, scale)),
            pigment,
            paper,
        }
    }

    pub(super) fn sample(
        &self,
        texture: &Texture<'_>,
        u: f32,
        v: f32,
        tooth: f32,
        mean: f32,
    ) -> f32 {
        let fine = tooth - mean;
        // High fibers interrupt the sides of each sliver. Use the
        // tooth already sampled for this pixel, even across tile edges.
        let x = self.along[0] * u + self.along[1] * v + texture.origin[0];
        let y = self.across[0] * u + self.across[1] * v + texture.origin[1] + 3.0 * fine;
        // Small lead fragments break across the paper grain. Quantize
        // in the rotated, scaled lead frame to keep these flecks stable
        // across dab and tile boundaries with no small repeating tile.
        let loose = if self.medium == DryMedium::Graphite {
            let a = (x * 1.03).floor() as i64;
            let b = (y * 0.81).floor() as i64;
            let speck = chance(a as u64, b as u64, 0x7369_6c74) - 0.5;
            let grit = texture
                .paper
                .sample(x + speck, y + 0.92 * speck, self.footprint)
                - mean;
            0.77 * grit + self.flecks * speck
        } else {
            // Keep wax flakes and chalk dust small even when the
            // stick is broad. A little irregular scatter breaks up
            // the surface instead of stamping the paper's large clouds.
            let a = (x * 0.91).floor() as i64;
            let b = (y * 1.17).floor() as i64;
            let dust = chance(a as u64, b as u64, 0x6475_7374) - 0.5;
            let loose = texture.paper.sample(x, y, self.footprint) - mean;
            let (film, density) = match self.medium {
                DryMedium::Mechanical => (0.58, 0.23),
                DryMedium::Charcoal => (0.64, 0.32),
                DryMedium::Crayon => (0.53, 0.37),
                DryMedium::Pastel => (0.60, 0.23),
                DryMedium::Chalk => (0.55, 0.43),
                DryMedium::Graphite => unreachable!(),
            };
            film * loose + density * dust
        };
        mean + self.pigment * loose + self.paper * fine
    }

    /// The coverage already includes the artist's pressure curve and
    /// the tip mask. Use it at the rim too, where contact falls away.
    /// Keep other texture modes available with their ordinary response.
    /// A deposit of fine lead leaves a film even in a shallow
    /// depression. Let a little more tooth through under a light hand.
    pub(super) fn film(&self, t: f32, c: f32) -> Option<f32> {
        if self.medium == DryMedium::Chalk {
            // A chalk pass lays a dusty film between the sharper specks.
            return Some(c * (0.15 + 0.85 * t));
        }
        (self.medium == DryMedium::Graphite).then(|| {
            let load = 0.42 * t + 0.58 * smoothstep(0.12, 0.96, t);
            c * (load + (1.0 - load) * (0.248 + 0.48 * load) * c)
        })
    }

    pub(super) fn contact(&self, mode: TextureMode, t: f32, c: f32) -> f32 {
        use DryMedium::{Chalk, Charcoal, Crayon, Graphite, Mechanical, Pastel};
        use TextureMode::{Height, Subtract};
        match (self.medium, mode) {
            // A grazing point catches on the tops of fibers. A hard
            // lead keeps a continuous trace under light pressure.
            (Graphite, Height) => t + 0.30 * (1.0 - c) * t * (1.0 - t),
            (Mechanical, Subtract) => unit(0.66 + 1.60 * (t - 0.66) + 0.45 * (1.0 - c) * (1.0 - t)),
            // Crushed charcoal fills hollows as it is pressed in.
            // Wax bridges the peaks but keeps skipping deep valleys.
            (Charcoal, Subtract) => {
                // Fine dust sits under the broken lumps. Scale the loss
                // with the contact area so it cannot erase a light line.
                let lumps = smoothstep(0.49 - 0.05 * c, 0.97 - 0.13 * c, t);
                1.0 - (1.0 - lumps) * (0.87 - 0.12 * c) * c
            }
            (Crayon, Subtract) => 0.12 * t + 0.88 * smoothstep(0.40, 0.85, t + 0.035 * c),
            // A veil of soft pastel remains between smears. Chalk
            // breaks more sharply into bright grains and bare paper.
            (Pastel, Subtract) => 1.0 - (1.0 - smoothstep(0.36, 0.94, t)) * (0.44 + 0.56 * c),
            (Chalk, Height) => smoothstep(0.18, 0.79, t),
            _ => t,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paint::{Behaviours, PaperChoice, TextureChoice};
    use crate::texture::{Paper, StrokeTexture};
    use std::sync::Arc;

    fn graphite() -> TextureChoice {
        let preset = crate::presets::find("sue.pencil.pencil").unwrap();
        Behaviours::from_preset(&preset).texture.unwrap()
    }

    #[test]
    fn the_side_of_the_lead_leaves_longer_slivers_than_the_point() {
        let paper = Arc::new(Paper::builtin("grain").unwrap());
        let mut choice = graphite();
        choice.settings.rotation = 0.0;
        // Measure variation three pixels apart, along and across the
        // lead. A different opacity or isotropic magnification alone
        // cannot account for the change in their ratio.
        let ratio = |size, medium| {
            let mut along = 0.0;
            let mut across = 0.0;
            for seed in [7, 28, 109] {
                let grain =
                    StrokeTexture::for_medium(Arc::clone(&paper), &choice, size, seed, medium);
                let texture = grain.texture();
                for y in -24..24 {
                    for x in -64..64 {
                        let (u, v) = (x as f32 + 0.5, y as f32 + 0.5);
                        let a = texture.apply(0.88, [u, v]);
                        along += (a - texture.apply(0.88, [u + 3.0, v])).powi(2);
                        across += (a - texture.apply(0.88, [u, v + 3.0])).powi(2);
                    }
                }
            }
            along / across
        };
        let point = ratio(6.0, Some(DryMedium::Graphite));
        let side = ratio(96.0, Some(DryMedium::Graphite));
        let original = ratio(96.0, None);
        eprintln!(
            "along / across variation, point {point:.2}, side {side:.2}, original {original:.2}"
        );
        assert!(side < 0.75 * point && side < 0.75 * original);
        let flat = StrokeTexture::for_medium(
            Arc::clone(&paper),
            &choice,
            96.0,
            7,
            Some(DryMedium::Graphite),
        );
        choice.settings.rotation = 90.0;
        let turned = StrokeTexture::for_medium(paper, &choice, 96.0, 7, Some(DryMedium::Graphite));
        for i in -60..60 {
            let x = i as f32 + 0.5;
            assert_eq!(
                turned.texture().apply(0.8, [x, 2.5]),
                flat.texture().apply(0.8, [2.5, -x])
            );
        }
        assert_eq!(turned.texture().apply(0.0, [1.5, 2.5]), 0.0);
        assert_eq!(turned.texture().apply_with(0.65, [1.5, 2.5], 0.0), 0.65);
    }

    #[test]
    fn fixed_and_picture_textures_keep_their_exact_sampling() {
        let paper = Arc::new(Paper::builtin("grain").unwrap());
        let mut fixed = graphite();
        fixed.settings.vary_stroke = false;
        let mut custom = graphite();
        custom.paper = PaperChoice::Picture([5; 32]);
        for choice in [fixed, custom] {
            let plain = StrokeTexture::new(Arc::clone(&paper), &choice, 28.0, 109);
            let tagged = StrokeTexture::for_medium(
                Arc::clone(&paper),
                &choice,
                28.0,
                109,
                Some(DryMedium::Graphite),
            );
            for i in -100..100 {
                let p = [i as f32 + 0.5, 29.5];
                assert_eq!(
                    plain.texture().apply(0.8, p),
                    tagged.texture().apply(0.8, p)
                );
            }
        }
    }
}
