//! Detail on Sue's standalone clay drawing head. The controls here are
//! derived from the currently shaped mesh and the ordinary pose. Nothing
//! extra is serialized, inferred from names or applied to imported rigs.

mod loops;
mod shell;
#[cfg(test)]
mod tests;

use std::ops::Range;

use super::{
    Body, Mat3, Pose, add, apply, asset, at, bell, cross, dot, follows, length, neighbors, scale,
    smoothstep, sub, transpose, unit_or,
};

type Point = [f32; 3];
type Skin = [(u16, f32); 4];

#[derive(Clone, Copy, Default)]
struct Mark {
    shade: f32,
    follow: f32,
    exterior: f32,
    lip: f32,
}

pub(super) struct Marks {
    tags: Vec<Mark>,
    mouth: Option<[usize; 4]>,
}

struct Lid {
    point: usize,
    eye: usize,
    follow: f32,
    exterior: bool,
}

struct Mouth {
    top: usize,
    low: usize,
    half: f32,
    arch: Range<usize>,
    tongue: Range<usize>,
}

pub(crate) struct Head {
    radii: [f32; 2],
    lids: Vec<Lid>,
    mouth: Option<Mouth>,
    lips: Vec<(usize, f32)>,
}

impl Marks {
    pub(super) fn finish(
        self,
        points: &mut Vec<Point>,
        skin: &mut Vec<Skin>,
        tris: &mut Vec<u32>,
        original: &[Point],
        ends: &[[Point; 2]],
        body: &Body,
    ) -> (Vec<Point>, Head) {
        let mut mesh = shell::Mesh {
            points,
            skin,
            tris,
            colors: Vec::with_capacity(self.tags.len() + 2400),
        };
        let mut lids = Vec::new();
        let mut lips = Vec::new();
        let open = 1. - body.slider("eyes_closed").clamp(0., 1.);
        for (point, mark) in self.tags.into_iter().enumerate() {
            mesh.colors.push([(1. - mark.shade).clamp(0., 1.); 3]);
            if mark.exterior > 0.01 || mark.follow.abs() > 0.001 {
                let eye = usize::from(mesh.points[point][0] < 0.);
                lids.push(Lid {
                    point,
                    eye,
                    follow: mark.follow * open,
                    exterior: mark.exterior > 0.67,
                });
            }
            if mark.lip.abs() > 0.001 {
                lips.push((point, mark.lip));
            }
        }
        // Measure the shipped eye shells *after* morphing and scaling.
        // Use a sphere slightly inside the original corneal envelope.
        let radii = [0, 1].map(|eye| {
            let joint = 5 + eye;
            let mut total = 0.;
            let mut count = 0_usize;
            for (&p, skin) in original.iter().zip(&asset().skin) {
                if follows(skin, &[at::EYES[eye]]) > 0.9 {
                    total += length(sub(p, ends[joint][0]));
                    count += 1;
                }
            }
            let radius = 0.97 * total / count.max(1) as f32;
            mesh.eye(joint, ends[joint], radius);
            radius
        });
        let mouth = self.mouth.map(|anchors| mesh.mouth(anchors));
        (
            mesh.colors,
            Head {
                radii,
                lids,
                mouth,
                lips,
            },
        )
    }
}

impl Head {
    /// Keep the extra oral surfaces out of the jaw and skull handle fit.
    pub(super) fn joint_points(&self, total: usize) -> usize {
        self.mouth.as_ref().map_or(total, |m| m.arch.start)
    }

    /// Work in the posed skull's axes before the layer transform. Only
    /// the marked vertices move. Guides and normals use the result too.
    pub(super) fn pose(
        &self,
        points: &mut [Point],
        rest: &[Point],
        pose: &Pose,
        placed: &[(Point, Mat3)],
        size: f32,
    ) {
        let frame = &placed[1].1;
        let back = transpose(frame);
        let pitch = [5, 6].map(|joint| {
            pose.0
                .get(joint)
                .map_or(0., |v| v[0])
                .clamp(-30., 30.)
                .to_radians()
        });
        for lid in &self.lids {
            let center = placed[5 + lid.eye].0;
            let mut p = apply(&back, sub(points[lid.point], center));
            // The upper lid follows a little farther than the lower.
            // Follow pitch only. Glancing sideways does not pull skin
            // across the nose. The blink slider fades this movement out.
            let follow = if lid.follow > 0. {
                0.60
            } else if pitch[lid.eye] > 0. {
                0.54
            } else {
                0.37
            };
            let (s, c) = (pitch[lid.eye] * follow * lid.follow.abs()).sin_cos();
            p = [p[0], p[1] * c - p[2] * s, p[1] * s + p[2] * c];
            // Leave the back of the socket inside the globe. The visible
            // lid edge must always cover it, including a complete blink.
            let safe = self.radii[lid.eye] * size * 1.025;
            if lid.exterior && dot(p, p) < safe * safe {
                p = scale(unit_or(p, [0., 0., 1.]), safe);
            }
            points[lid.point] = add(center, apply(frame, p));
        }
        let Some(mouth) = &self.mouth else { return };
        let up = apply(frame, [0., 1., 0.]);
        let half = (mouth.half * size).max(1e-6);
        // Measure the actual aperture, so the jaw joint, expression
        // morphs and their combinations all share one response.
        let gap = dot(sub(points[mouth.top], points[mouth.low]), up).max(0.);
        let roll = half * smoothstep(0., 1., gap / half);
        for &(i, lip) in &self.lips {
            let by = [0., 0.021 * lip * roll, 0.048 * lip.abs() * roll];
            points[i] = add(points[i], apply(frame, by));
        }
        for (anchor, range, lift) in [
            (
                mouth.top,
                mouth.arch.clone(),
                -(0.30 * gap).min(0.23 * half),
            ),
            (
                mouth.low,
                mouth.tongue.clone(),
                (0.43 * gap).min(0.49 * half),
            ),
        ] {
            let at = add(points[anchor], scale(up, lift));
            for i in range {
                points[i] = add(at, apply(frame, scale(sub(rest[i], rest[anchor]), size)));
            }
        }
    }
}
