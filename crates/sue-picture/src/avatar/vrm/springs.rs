//! Each loose drawing swings about its own artist-editable anchor. The top
//! edge stays on the head or torso, while mesh rows gain influence toward
//! the tip. VRM 0 names the stiffness key "stiffiness" in its file schema.
//! <https://github.com/vrm-c/vrm-specification/blob/master/specification/0.0/README.md>

use super::{Rig, Role, Space, Studio, Value, bones, json, too_large};

#[derive(Clone, Copy)]
struct Binding {
    joint: u8,
    pivot: f32,
    extent: f32,
    strength: f32,
}

pub(super) struct Springs {
    parts: Vec<Option<Binding>>,
    pub(super) joints: Vec<usize>,
    pub(super) inverse: Vec<[f32; 16]>,
    pub(super) groups: Vec<Value>,
}

impl Springs {
    pub(super) fn new(
        studio: &Studio,
        rig: &Rig,
        space: &Space,
        nodes: &mut Vec<Value>,
        enabled: bool,
    ) -> Result<Self, String> {
        let mut motion = Self {
            parts: vec![None; studio.parts().len()],
            joints: (0..nodes.len()).collect(),
            inverse: bones::inverse_bind(),
            groups: Vec::new(),
        };
        if !enabled {
            return Ok(motion);
        }
        for (i, part) in studio.parts().iter().enumerate() {
            let setup = rig.part(part.layer).ok_or_else(too_large)?;
            if let Some(base) = studio.mesh(i).and_then(|mesh| mesh.clip_to) {
                motion.parts[i] = motion.parts[base];
                continue;
            }
            let Some((parent, weight, stiffness, drag)) = settings(setup.role) else {
                continue;
            };
            let strength = (weight * setup.strength).clamp(0., 1.);
            let extent = part.bounds[3] as f32 - part.pivot[1];
            if strength <= 0. || extent <= 1. {
                continue;
            }
            let [x, y, z] = space.point(part.pivot, setup.role);
            let length = (y - space.point([part.pivot[0], part.bounds[3] as f32], setup.role)[1])
                .clamp(0.02, 0.21);
            let label = format!("Sue Spring {} {}", setup.role.id(), i + 1);
            let node = nodes.len();
            let joint = u8::try_from(motion.joints.len()).map_err(|_| too_large())?;
            let children = &mut nodes[parent]["children"];
            if children.is_null() {
                *children = json!([]);
            }
            children
                .as_array_mut()
                .ok_or_else(too_large)?
                .push(json!(node));
            nodes.push(json!({"name":label,"translation":[x,y-bones::height(parent),z],"children":[node+1]}));
            nodes.push(json!({"name":format!("{label} tip"),"translation":[0.,-length,0.]}));
            motion.groups.push(json!({
                "comment":label,"bones":[node],"center":bones::HIPS,
                "stiffiness":stiffness,"gravityPower":0.,
                "gravityDir":{"x":0.,"y":-1.,"z":0.},
                "dragForce":drag,"hitRadius":0.,"colliderGroups":[]
            }));
            motion.joints.push(node);
            motion.inverse.push(bones::inverse([x, y, z]));
            motion.parts[i] = Some(Binding {
                joint,
                pivot: part.pivot[1],
                extent,
                strength,
            });
        }
        Ok(motion)
    }

    pub(super) fn weight(&self, i: usize, y: f32, joints: &mut [u8; 4], weights: &mut [f32; 4]) {
        let Some(b) = self.parts[i] else { return };
        let t = ((y - b.pivot) / b.extent).clamp(0., 1.);
        let w = b.strength * t * t * (3. - 2. * t);
        if w == 0. {
            return;
        }
        weights[0] *= 1. - w;
        weights[1] *= 1. - w;
        let n = if weights[1] > 0. {
            2
        } else if weights[0] > 0. {
            1
        } else {
            0
        };
        joints[n] = b.joint;
        weights[n] = w;
    }
}

fn settings(role: Role) -> Option<(usize, f32, f32, f32)> {
    use Role::*;
    use bones::{CHEST, HEAD};
    Some(match role {
        EarringL | EarringR => (HEAD, 0.88, 1.85, 0.40),
        SideHairL | SideHairR => (HEAD, 0.54, 2.45, 0.48),
        BackHair => (HEAD, 0.26, 3.25, 0.52),
        Bangs => (HEAD, 0.20, 2.25, 0.55),
        Ribbon => (CHEST, 0.52, 1.65, 0.55),
        _ => return None,
    })
}
