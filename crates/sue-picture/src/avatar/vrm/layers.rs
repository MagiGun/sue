//! Skinning and expression shapes for the illustrated surface.
use super::{Pose, Rig, Role, Studio, atlas::Page, bones, expressions::Clip, eyes::Lid, too_large};
use std::collections::BTreeMap;

pub(super) struct Sheet {
    pub(super) name: String,
    pub(super) png: Vec<u8>,
    pub(super) vertices: Vec<[f32; 3]>,
    pub(super) uvs: Vec<[f32; 2]>,
    pub(super) triangles: Vec<[u32; 3]>,
    pub(super) weights: Vec<[f32; 4]>,
    pub(super) joints: Vec<[u8; 4]>,
    pub(super) shapes: BTreeMap<Clip, Vec<[f32; 3]>>,
}

pub(super) struct Space {
    origin: [f32; 2],
    center: [f32; 2],
    width: f32,
    scale: f32,
    left_lid: bool,
    right_lid: bool,
    speaking: bool,
    smiling: bool,
    mouth_y: Option<f32>,
}

impl Space {
    pub(super) fn new(studio: &Studio, rig: &Rig) -> Result<Self, String> {
        let [x, y, r, b] = studio.head();
        let scale = 0.255 / (b - y).max(1.);
        let count = studio.parts().len();
        let mut roles = Vec::with_capacity(count);
        for info in studio.parts() {
            roles.push(rig.part(info.layer).ok_or_else(too_large)?.role);
        }
        let has = |r| roles.contains(&r);
        let origin = studio
            .parts()
            .iter()
            .zip(&roles)
            .find(|(_, r)| **r == Role::Face)
            .map_or([(x + r) * 0.5, b - (b - y) * 0.1], |(p, _)| p.pivot);
        Ok(Self {
            origin,
            scale,
            center: [(x + r) * 0.5, (y + b) * 0.5],
            width: (r - x).max(1.),
            left_lid: has(Role::BlinkL),
            right_lid: has(Role::BlinkR),
            speaking: has(Role::MouthOpen) && (has(Role::MouthClosed) || has(Role::MouthSmile)),
            smiling: has(Role::MouthClosed) && has(Role::MouthSmile),
            mouth_y: studio
                .parts()
                .iter()
                .zip(&roles)
                .find(|(_, r)| **r == Role::MouthClosed)
                .map(|(p, _)| p.articulation[1]),
        })
    }
    // A shallow curved surface gives the nose, cheeks and ears different
    // travel on a turn. Use the same curve on every eye part and shutter.
    pub(super) fn point(&self, [x, y]: [f32; 2], role: Role) -> [f32; 3] {
        use Role::*;
        let dx = (self.origin[0] - x) * self.scale;
        let height = bones::height(bones::HEAD) + (self.origin[1] - y) * self.scale;
        let u = ((x - self.center[0]) / self.width).clamp(-0.64, 0.64);
        let v = ((y - self.center[1]) * self.scale / 0.255).clamp(-0.6, 0.6);
        let shell = (1. - 1.85 * u * u - 0.72 * v * v).clamp(0.16, 1.);
        let depth = match role {
            Body | Chest | Static | Ribbon | Badge => 0.,
            BackHair => -0.12,
            Neck => 0.14,
            EarringL | EarringR | EarL | EarR => 0.25,
            SideHairL | SideHairR => 0.35,
            Head | Bangs | Hat => 0.45 + 0.26 * shell,
            Nose => shell + 0.11,
            EyeL | EyeR | IrisL | IrisR | LashesL | LashesR | BlinkL | BlinkR | BrowL | BrowR => {
                (1. - 1.85 * u * u).max(0.17)
            }
            MouthClosed | MouthSmile | MouthOpen => 0.94,
            _ => shell,
        };
        [
            dx,
            height,
            -depth * (0.204 * self.width * self.scale).clamp(0.012, 0.066),
        ]
    }

    pub(super) fn draw(
        &self,
        studio: &Studio,
        rig: &Rig,
        page: Page,
        springs: &super::Springs,
    ) -> Result<Sheet, String> {
        let mut output = Sheet {
            name: "Illustration".into(),
            png: page.png(studio)?,
            vertices: Vec::new(),
            uvs: Vec::new(),
            triangles: Vec::new(),
            weights: Vec::new(),
            joints: Vec::new(),
            shapes: BTreeMap::new(),
        };
        let left = Lid::plan(studio, rig, &page, true)?;
        let right = Lid::plan(studio, rig, &page, false)?;
        let lids: Vec<_> = [left, right].into_iter().flatten().collect();
        for tile in &page.tiles {
            let i = tile.part;
            let info = &studio.parts()[i];
            let role = rig.part(info.layer).ok_or_else(too_large)?.role;
            let mesh = studio.mesh(i).ok_or_else(too_large)?;
            let mut rest = studio.posed(i, Pose::default()).ok_or_else(too_large)?.0;
            let pivot = info.articulation;
            let start = output.vertices.len();
            let first = start as u32;
            self.rest(role, pivot, &mut rest);
            for lid in &lids {
                lid.rest(i, &mut rest);
            }
            for (n, &p) in rest.iter().enumerate() {
                let v = self.point(p, role);
                let (mut joints, mut weights) = influence(role, v[1]);
                springs.weight(i, p[1], &mut joints, &mut weights);
                output.vertices.push(v);
                output.uvs.push(tile.uv(mesh.uvs[n], page.size));
                output.weights.push(weights);
                output.joints.push(joints);
            }
            for tri in &mesh.triangles {
                // The drawing's top-left origin has the opposite winding from
                // a VRM 0 mesh facing the camera on the negative Z axis.
                let [a, b, c] = tri.map(|id| u32::from(id) + first);
                output.triangles.push([a, c, b]);
            }
            let part = Drawing {
                role,
                pivot,
                rest: &rest,
            };
            for clip in Clip::ALL {
                let Some(shape) = self.target(&part, clip, studio, i, &lids)? else {
                    continue;
                };
                let deltas = output.shapes.entry(clip).or_default();
                deltas.resize(start, [0.; 3]);
                for (&[x, y], &[x0, y0]) in shape.iter().zip(&rest) {
                    let dz = self.point([x, y], role)[2] - self.point([x0, y0], role)[2];
                    deltas.push([(x0 - x) * self.scale, (y0 - y) * self.scale, dz]);
                }
            }
            for lid in &lids {
                if lid.after(i) {
                    lid.add(self, &mut output, page.size);
                }
            }
        }
        for deltas in output.shapes.values_mut() {
            deltas.resize(output.vertices.len(), [0.; 3]);
        }
        output
            .shapes
            .retain(|_, values| values.iter().flatten().any(|n| n.abs() > 1e-8));
        Ok(output)
    }

    fn rest(&self, role: Role, pivot: [f32; 2], v: &mut [[f32; 2]]) {
        use Role::*;
        match role {
            BlinkL | BlinkR => collapse(v, pivot, 1),
            MouthOpen if self.speaking => scale(v, self.mouth_y.unwrap_or(pivot[1]), 0.),
            MouthSmile if self.smiling => scale(v, self.mouth_y.unwrap_or(pivot[1]), 0.),
            _ => (),
        }
    }

    fn target(
        &self,
        part: &Drawing<'_>,
        clip: Clip,
        studio: &Studio,
        i: usize,
        lids: &[Lid<'_>],
    ) -> Result<Option<Vec<[f32; 2]>>, String> {
        use Role::*;
        let role = part.role;
        let mut vertices;
        let posed = || {
            studio
                .posed(i, clip.pose())
                .ok_or_else(too_large)
                .map(|p| p.0)
        };
        let [cx, cy] = part.pivot;
        match clip {
            Clip::LeftEye | Clip::RightEye => {
                let on_left = clip == Clip::RightEye;
                if !(if on_left {
                    matches!(role, EyeL | IrisL | LashesL | BlinkL)
                } else {
                    matches!(role, EyeR | IrisR | LashesR | BlinkR)
                }) {
                    return Ok(None);
                }
                vertices = part.rest.to_vec();
                if lids
                    .iter()
                    .any(|lid| lid.clip == clip && lid.target(i, &mut vertices))
                {
                    return Ok(Some(vertices));
                }
                let alternate = if on_left {
                    self.left_lid
                } else {
                    self.right_lid
                };
                if matches!(role, BlinkL | BlinkR)
                    || (!alternate && matches!(role, LashesL | LashesR))
                {
                    vertices = posed()?;
                } else {
                    collapse(&mut vertices, part.pivot, 1);
                }
            }
            Clip::Left | Clip::Right | Clip::Up | Clip::Down if matches!(role, IrisL | IrisR) => {
                vertices = posed()?;
            }
            Clip::BrowDown | Clip::BrowUp if matches!(role, BrowL | BrowR) => {
                vertices = posed()?;
            }
            Clip::Smile if matches!(role, MouthSmile | MouthClosed) => {
                if self.smiling {
                    if role == MouthSmile {
                        vertices = posed()?;
                    } else {
                        vertices = part.rest.to_vec();
                        scale(&mut vertices, cy, 0.02);
                    }
                } else {
                    vertices = posed()?;
                }
            }
            _ if clip.vowel().is_some() && matches!(role, MouthClosed | MouthOpen | MouthSmile) => {
                let [sx, sy] = clip.vowel().unwrap_or([1., 1.]);
                if self.speaking && role != MouthOpen {
                    vertices = part.rest.to_vec();
                    if role == MouthSmile && self.smiling {
                        let base = self.mouth_y.unwrap_or(cy);
                        for (p, [_, y]) in vertices.iter_mut().zip(posed()?) {
                            p[1] = base - 4.5 * (y - cy);
                        }
                    } else {
                        scale(&mut vertices, cy, -3.5);
                    }
                } else {
                    vertices = posed()?;
                    for p in &mut vertices {
                        p[0] = cx + (p[0] - cx) * sx;
                        p[1] = cy + (p[1] - cy) * sy;
                    }
                }
            }
            _ => return Ok(None),
        }
        Ok(Some(vertices))
    }
}

struct Drawing<'a> {
    role: Role,
    pivot: [f32; 2],
    rest: &'a [[f32; 2]],
}

// The atlas is single sided. Passing through zero turns a drawing away
// from the camera, including when a smile and a vowel arrive together.
fn scale(points: &mut [[f32; 2]], cy: f32, factor: f32) {
    for p in points {
        p[1] = cy + (p[1] - cy) * factor;
    }
}
fn collapse(points: &mut [[f32; 2]], pivot: [f32; 2], axis: usize) {
    for p in points {
        p[axis] = pivot[axis];
    }
}
fn influence(role: Role, y: f32) -> ([u8; 4], [f32; 4]) {
    use bones::{CHEST, HEAD, NECK, SPINE, height};
    let between = |a: usize, b: usize| {
        let w = ((y - height(a)) / (height(b) - height(a))).clamp(0., 1.);
        if w == 0. {
            ([a as u8, 0, 0, 0], [1., 0., 0., 0.])
        } else if w == 1. {
            ([b as u8, 0, 0, 0], [1., 0., 0., 0.])
        } else {
            ([a as u8, b as u8, 0, 0], [1. - w, w, 0., 0.])
        }
    };
    match role {
        Role::Body | Role::Chest | Role::Ribbon | Role::Badge | Role::Static => {
            between(SPINE, CHEST)
        }
        Role::Neck if y < height(NECK) => between(CHEST, NECK),
        Role::Neck => between(NECK, HEAD),
        _ => ([HEAD as u8, 0, 0, 0], [1., 0., 0., 0.]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn brooch_follows_the_chest_at_the_ribbon_attachment() {
        for y in [1.03, 1.13, 1.18, 1.24, 1.37] {
            let badge = influence(Role::Badge, y);
            assert_eq!(badge, influence(Role::Ribbon, y));
            assert_eq!(badge, influence(Role::Body, y));
            for (j, w) in badge.0.into_iter().zip(badge.1) {
                if w > 0. {
                    assert!(matches!(usize::from(j), bones::CHEST | bones::SPINE));
                }
            }
        }
    }
}
