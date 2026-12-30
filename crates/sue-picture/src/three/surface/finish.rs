//! Material lighting, matched by the drag preview in mesh.wgsl.
//! Base colors arrive in display space. Approximate linear light by
//! squaring, then convert the result back for the comic renderer.
use super::{Texture, dot, normalized};
use std::sync::Arc;
type Color = [f32; 3];

/// What the clear parts of a material's picture do.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Clear {
    /// Nothing: the material is solid all over.
    #[default]
    Solid,
    /// They are holes, wherever the picture is clearer than this.
    Holes(f32),
    /// What is behind them shows through, as much as they are clear.
    Through,
    /// As [`Self::Through`], with later triangles over earlier ones
    /// whichever is nearer: a drawing cut into pieces that move.
    Pieces,
}

/// A triangle's finish. Maps use linear factors in Surface::textures.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Finish {
    /// Metallic fraction from zero to one.
    pub metallic: f32,
    /// Zero for polished, one for fully rough.
    pub roughness: f32,
    /// Green roughness and blue metalness, or u32::MAX for none.
    pub metal_rough: u32,
    /// Red ambient occlusion, or u32::MAX for none.
    pub occlusion: u32,
    /// Weight of the occlusion map in indirect light.
    pub strength: f32,
    /// What the clear parts of the base picture do.
    pub clear: Clear,
    /// How solid the whole material is, from zero to one.
    pub opacity: f32,
}

impl Default for Finish {
    fn default() -> Self {
        Self {
            metallic: 0.,
            roughness: 1.,
            metal_rough: u32::MAX,
            occlusion: u32::MAX,
            strength: 0.,
            clear: Clear::Solid,
            opacity: 1.,
        }
    }
}

impl Finish {
    /// The same holes on a matte surface.
    pub(crate) fn matte(self) -> Self {
        Self {
            clear: self.clear,
            opacity: self.opacity,
            ..Self::default()
        }
    }

    /// Every point of the surface is solid.
    #[must_use]
    pub fn is_solid(&self) -> bool {
        self.clear == Clear::Solid
    }

    /// How solid the surface is where its picture has `alpha`.
    #[must_use]
    pub fn solidity(&self, alpha: f32) -> f32 {
        let alpha = alpha * self.opacity;
        match self.clear {
            Clear::Solid => 1.,
            Clear::Holes(limit) => f32::from(u8::from(alpha >= limit)),
            Clear::Through | Clear::Pieces => alpha,
        }
    }

    /// For the drag preview, which has no half clear points: the alpha
    /// of the picture from which a point shows. In sixtieths, so that the
    /// usual half is exact, and one based. Zero for a solid material and
    /// 63 for one that never shows.
    pub(crate) fn preview_limit(&self) -> u32 {
        let limit = match self.clear {
            Clear::Solid => return 0,
            Clear::Holes(limit) => limit,
            Clear::Through | Clear::Pieces => 0.5,
        };
        if self.opacity < limit || self.opacity <= 0. {
            return 63;
        }
        1 + (limit / self.opacity * 60.).round().clamp(0., 60.) as u32
    }

    /// Metalness, gloss and ambient visibility at these coordinates.
    pub(crate) fn sample(&self, textures: &[Arc<Texture>], [u, v]: [f32; 2]) -> Color {
        let sample = |id: u32| textures.get(id as usize).map_or([1.; 3], |t| t.at(u, v));
        let mr = sample(self.metal_rough);
        let occlusion = if self.occlusion == self.metal_rough {
            mr[0]
        } else {
            sample(self.occlusion)[0]
        };
        [
            self.metallic * mr[2],
            1. - self.roughness * mr[1],
            1. - (1. - occlusion) * self.strength,
        ]
    }
}

pub(super) struct Lighting {
    pub normal: Color,
    pub toward: Color,
    pub light: Color,
    pub sunlit: f32,
    pub ambient: f32,
    pub intensity: f32,
}

fn fifth(x: f32) -> f32 {
    let square = x * x;
    square * square * x
}

/// GGX direct reflection with a finite lamp peak. Ambient light comes
/// from a cool upper hemisphere and a warm ground bounce. Polish narrows
/// the reflected horizon. Occlusion affects indirect light only.
pub(super) fn shade(
    base: Color,
    [metal, gloss, visibility]: Color,
    matte: f32,
    Lighting {
        normal: n,
        toward: v,
        light: l,
        sunlit,
        ambient,
        intensity,
    }: Lighting,
) -> (Color, f32) {
    let amount = (metal + gloss).min(1.);
    if amount <= 0. && visibility >= 1. {
        return (base, matte.clamp(0., 1.));
    }
    let nv = dot(n, v).clamp(0., 1.);
    let nl = dot(n, l).clamp(0., 1.);
    let fill = ambient * (0.86 + 0.14 * nv.sqrt());
    let lit = (matte - fill * (1. - visibility)).clamp(0., 1.);
    if amount <= 0. {
        return (base, lit);
    }

    let h = normalized([0, 1, 2].map(|k| v[k] + l[k]));
    let nh = dot(n, h).clamp(0., 1.);
    let rough = 1. - gloss;
    let alpha = (rough * rough).max(0.06);
    let a2 = alpha * alpha;
    let denom = 1. + (a2 - 1.) * nh * nh;
    let distribution = a2 / (denom * denom);
    let k = 0.125 * (rough + 1.) * (rough + 1.);
    let masking = |cosine| cosine * (1. - k) + k;
    let peak = distribution * nl / (4. * masking(nl) * masking(nv));
    let direct = amount * (1. - ambient) * intensity * sunlit * peak / (1. + 0.1 * peak);
    let fresnel = fifth(1. - dot(v, h).clamp(0., 1.));
    let edge = fifth(1. - nv) * gloss;

    let reflected_y = 2. * nv * n[1] - v[1];
    let blur = 0.12 + 0.88 * rough;
    let t = (0.5 + 0.5 * reflected_y / blur).clamp(0., 1.);
    let sky = t * t * (3. - 2. * t);
    let environment = amount * visibility * ambient * (1. - 0.5 * rough);
    let sky_fill = 0.5 + 0.5 * n[1];
    let rgb = [0, 1, 2].map(|i| {
        let pigment = base[i] * base[i];
        let reflectance = 0.04 + (pigment - 0.04) * metal;
        let specular = reflectance + (1. - reflectance) * fresnel;
        let indirect = reflectance + (1. - reflectance) * edge;
        let ground = [0.34, 0.26, 0.2][i];
        let blue = [0.88, 1., 1.18][i];
        let irradiance = ground + (blue - ground) * sky_fill;
        let reflection = ground + (blue - ground) * sky;
        let diffuse_light = (lit + fill * visibility * amount * (irradiance - 1.)).max(0.);
        let diffuse = pigment * (1. - metal) * (1. - 0.04 * amount) * diffuse_light * diffuse_light;
        (diffuse + direct * specular + environment * indirect * reflection)
            .clamp(0., 1.)
            .sqrt()
    });
    // Keep color times brightness for tone extraction, guides, creases
    // and fog, including neutral highlights on colored pigment.
    let brightness = rgb.into_iter().fold(lit, f32::max);
    (rgb.map(|value| value / brightness.max(1e-8)), brightness)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::three::{Surface, View3D, draw, render_surface};

    fn rgb(
        base: Color,
        material: Color,
        n: Color,
        lamp: Color,
        sunlit: f32,
        ambient: f32,
    ) -> Color {
        let (color, lit) = shade(
            base,
            material,
            ambient,
            Lighting {
                normal: n,
                toward: [0., 0., 1.],
                light: lamp,
                sunlit,
                ambient,
                intensity: 1.,
            },
        );
        color.map(|v| v * lit)
    }

    #[test]
    fn gloss_concentrates_the_lamp_and_metal_tints_the_reflection() {
        let straight = [0., 0., 1.];
        let lamp = |metal, gloss, light, sunlit| {
            rgb(
                [0.25, 0.11, 0.04],
                [metal, gloss, 1.],
                straight,
                light,
                sunlit,
                0.,
            )
        };
        let polish = lamp(0., 1., straight, 1.);
        let rough = lamp(0., 0.3, straight, 1.);
        assert!(polish[0] > 4. * rough[0]);
        assert_eq!(polish[0], polish[2], "dielectric peak stays neutral");
        let side = [0.8, 0., 0.6];
        assert!(lamp(0., 1., side, 1.)[0] < rough[0]);
        let metal = lamp(1., 1., straight, 1.);
        assert!(metal[0] > metal[1] * 2. && metal[1] > metal[2] * 2.);
        assert_eq!(
            lamp(1., 1., straight, 0.),
            [0.; 3],
            "shadow hides direct reflection"
        );
    }

    #[test]
    fn ambient_reflects_sky_and_ground_and_occlusion_only_gates_indirect_light() {
        let white = [1.; 3];
        let lamp = [0., 0., 1.];
        // A bright key light can saturate the display even with all
        // the ambient light occluded. Remove the fill before clipping.
        let saturated = shade(
            white,
            [0., 0., 0.],
            1.6,
            Lighting {
                normal: lamp,
                toward: lamp,
                light: lamp,
                sunlit: 1.,
                ambient: 0.5,
                intensity: 2.,
            },
        );
        assert_eq!(saturated, (white, 1.));
        let sky = rgb(white, [1., 1., 1.], [0., 0.6, 0.8], lamp, 0., 0.6);
        let ground = rgb(white, [1., 1., 1.], [0., -0.6, 0.8], lamp, 0., 0.6);
        assert!(sky[2] > sky[0] && ground[0] > ground[2]);
        assert!(sky[2] > ground[2] * 2.);
        assert_eq!(rgb(white, [1., 1., 0.], lamp, lamp, 0., 0.6), [0.; 3]);
        assert_eq!(
            rgb(white, [0., 1., 0.], lamp, lamp, 1., 0.),
            rgb(white, [0., 1., 1.], lamp, lamp, 1., 0.)
        );
    }

    #[test]
    fn material_changes_affect_both_render_qualities_but_leave_line_art_alone() {
        let mut surface = Surface::smooth(
            vec![[-1., -1., 0.], [1., -1., 0.], [1., 1., 0.], [-1., 1., 0.]],
            vec![0, 1, 2, 0, 2, 3],
        );
        surface.colors = vec![[0.16, 0.1, 0.08]; 4];
        for fast in [false, true] {
            let view = View3D {
                yaw: 0.,
                pitch: 0.,
                light: 0.,
                light_height: 0.,
                style: 0,
                fast,
                ..View3D::default()
            };
            let render = |s: &Surface| render_surface(s, &view, [128; 2], s.frame());
            surface.finishes = Arc::default();
            let matte = render(&surface);
            surface.finishes = Arc::from(
                [Finish {
                    roughness: 0.1,
                    ..Finish::default()
                }; 2],
            );
            let shiny = render(&surface);
            assert_eq!(matte.depth, shiny.depth);
            assert_eq!(matte.normal, shiny.normal);
            let center = 64 * 128 + 64;
            assert!(shiny.covered(center));
            assert!(
                shiny.color[center][0] * shiny.light[center]
                    > matte.color[center][0] * matte.light[center] + 0.2
            );
            let lines = View3D { style: 1, ..view };
            let a = draw(&matte, &lines).unwrap();
            let b = draw(&shiny, &lines).unwrap();
            assert_eq!(a.bytes(), b.bytes());
        }
    }
}
