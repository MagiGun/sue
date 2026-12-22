//! Explicit humanoid bindings for self-contained VRM files. Only roles
//! understood by Sue are applied. All other extensions and author/license
//! data remain in the unmodified GLB stored on the entity.

mod limits;
#[cfg(test)]
mod tests;

pub(super) use limits::dimensions;

use std::collections::{HashMap, HashSet};

use serde_json::Value;

use super::{Gltf, Joint, Mat4, moved};
use crate::figure::{JOINTS, human::at};

// In Sue body order. Hands here mean wrists. Fingers, hair, eye and
// jaw controls are deliberately left at the avatar's current settings.
const NAMES: [&str; 21] = [
    "hips",
    "spine",
    "chest",
    "neck",
    "head",
    "leftUpperArm",
    "leftLowerArm",
    "leftHand",
    "rightUpperArm",
    "rightLowerArm",
    "rightHand",
    "leftUpperLeg",
    "leftLowerLeg",
    "leftFoot",
    "rightUpperLeg",
    "rightLowerLeg",
    "rightFoot",
    "leftShoulder",
    "rightShoulder",
    "leftToes",
    "rightToes",
];
type Roles = [Option<usize>; NAMES.len()];

pub(crate) struct Humanoid {
    /// A Sue joint to an imported joint. The source skin's order is kept.
    pub(crate) joints: Roles,
    /// Nearest declared ancestor in Sue order. Unmapped helper bones may
    /// lie between the two. A chest, neck or clavicle can be omitted.
    pub(crate) parents: Roles,
    /// Right-handed model basis, with +X towards the avatar's left.
    pub(crate) basis: [[f32; 3]; 3],
}

fn invalid() -> String {
    tr!("model-vrm-invalid")
}

/// VRM never resolves a path next to the file. Check both chunks before
/// the regular glTF reader copies the binary buffer or parses the JSON.
pub(super) fn read(bytes: &[u8]) -> Result<Gltf, String> {
    let word = |at: usize| -> Option<usize> {
        Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?) as usize)
    };
    let text = word(12).ok_or_else(invalid)?;
    if bytes.len() > 128 << 20 || text > 4 << 20 {
        return Err(tr!("model-vrm-limits"));
    }
    let binary = 20 + text;
    if !bytes.starts_with(b"glTF")
        || word(4) != Some(2)
        || word(8) != Some(bytes.len())
        || !bytes.len().is_multiple_of(4)
        || !text.is_multiple_of(4)
        || bytes.get(16..20) != Some(&b"JSON"[..])
        || bytes.get(binary + 4..binary + 8) != Some(&b"BIN\0"[..])
        || word(binary) != bytes.len().checked_sub(binary + 8)
    {
        return Err(invalid());
    }
    let gltf = Gltf::read(bytes, &|_| None).map_err(|_| invalid())?;
    let ext = &gltf.json["extensions"];
    if ext["VRM"].is_null() && ext["VRMC_vrm"].is_null() {
        return Err(invalid());
    }
    Ok(gltf)
}

/// Parse the 0.x array or 1.0 object. Never infer an avatar from names
/// alone. The same check runs on reopen from the embedded glTF bytes.
pub(super) fn roles(gltf: &Gltf) -> Result<Option<Roles>, String> {
    let ext = &gltf.json["extensions"];
    let (old, new) = (&ext["VRM"], &ext["VRMC_vrm"]);
    let (extension, legacy) = match (old.is_null(), new.is_null()) {
        (true, true) => return Ok(None),
        (true, false) => (new, false),
        (false, true) => (old, true),
        (false, false) => return Err(invalid()),
    };
    let version = extension["specVersion"].as_str().ok_or_else(invalid)?;
    if (legacy && !version.starts_with("0.")) || (!legacy && version != "1.0") {
        return Err(invalid());
    }
    let count = limits::check(gltf)?;
    let entries = &extension["humanoid"]["humanBones"];
    let mut roles = [None; NAMES.len()];
    let mut names = HashSet::new();
    let mut taken = HashSet::new();
    let mut upper_chest = None;
    let mut add = |name: &str, entry: &Value| -> Result<(), String> {
        let node = entry["node"]
            .as_u64()
            .and_then(|n| usize::try_from(n).ok())
            .filter(|&n| n < count)
            .ok_or_else(invalid)?;
        if names.len() >= 80
            || name.len() > 64
            || name.is_empty()
            || !names.insert(name.to_owned())
            || !taken.insert(node)
        {
            return Err(invalid());
        }
        if let Some(index) = NAMES.iter().position(|&s| s == name) {
            roles[index] = Some(node);
        } else if name == "upperChest" {
            upper_chest = Some(node);
        }
        Ok(())
    };
    if legacy {
        for bone in entries.as_array().ok_or_else(invalid)? {
            add(bone["bone"].as_str().ok_or_else(invalid)?, bone)?;
        }
    } else {
        for (name, bone) in entries.as_object().ok_or_else(invalid)? {
            add(name, bone)?;
        }
    }
    roles[at::CHEST] = roles[at::CHEST].or(upper_chest);
    if [at::HIPS, at::SPINE, at::HEAD]
        .into_iter()
        .chain(at::ARMS.into_iter().chain(at::LEGS).flatten())
        .any(|slot| roles[slot].is_none())
    {
        return Err(invalid());
    }
    Ok(Some(roles))
}

pub(super) fn check_tree(parent: &[Option<usize>]) -> Result<(), String> {
    for &above in parent {
        let mut next = above;
        for _ in 0..128 {
            let Some(i) = next else { break };
            next = parent[i];
        }
        if next.is_some() {
            return Err(invalid());
        }
    }
    Ok(())
}

/// Facial shape targets often only list the points which move. Expand
/// them over the checked vertex count, with an optional dense base.
pub(super) fn deltas(gltf: &Gltf, index: &Value, count: usize) -> Result<Vec<f32>, String> {
    let read = || -> Option<Vec<f32>> {
        let a = &gltf.json["accessors"][usize::try_from(index.as_u64()?).ok()?];
        if a["componentType"] != 5126 || a["type"] != "VEC3" || a["count"].as_u64()? != count as u64
        {
            return None;
        }
        let sparse = &a["sparse"];
        let mut out = if !a["bufferView"].is_null() {
            gltf.numbers(index)?.1
        } else if !sparse.is_null() {
            vec![0.; count * 3]
        } else {
            return None;
        };
        if !sparse.is_null() {
            let n = usize::try_from(sparse["count"].as_u64()?).ok()?;
            if n == 0 || n > count {
                return None;
            }
            let stream = |v: &Value| {
                let start = usize::try_from(v["byteOffset"].as_u64().unwrap_or(0)).ok()?;
                gltf.view(&v["bufferView"])?.get(start..)
            };
            let step = match sparse["indices"]["componentType"].as_u64()? {
                5121 => 1,
                5123 => 2,
                5125 => 4,
                _ => return None,
            };
            let indices = stream(&sparse["indices"])?.get(..n * step)?;
            let values = stream(&sparse["values"])?.get(..n * 12)?;
            let mut last = None;
            for (raw, move_by) in indices.chunks_exact(step).zip(values.as_chunks::<12>().0) {
                let mut word = [0; 4];
                word[..step].copy_from_slice(raw);
                let i = u32::from_le_bytes(word) as usize;
                if i >= count || last.is_some_and(|prev| prev >= i) {
                    return None;
                }
                last = Some(i);
                for (k, bytes) in move_by.as_chunks::<4>().0.iter().enumerate() {
                    out[i * 3 + k] = f32::from_le_bytes(*bytes);
                }
            }
        }
        out.iter().all(|n| n.is_finite()).then_some(out)
    };
    read().ok_or_else(invalid)
}

impl Humanoid {
    pub(crate) fn slot(&self, joint: usize) -> Option<usize> {
        self.joints.iter().position(|&n| n == Some(joint))
    }

    /// A declaration disconnected from all skin weights cannot pose the
    /// displayed mesh. Its controls should never be offered as a body.
    pub(super) fn carries_mesh(&self, parsed: &super::Parsed) -> bool {
        let mut connected = vec![false; parsed.bones.len()];
        for (i, slot) in connected.iter_mut().enumerate() {
            let mut bone = Some(i);
            while let Some(joint) = bone {
                if Some(joint) == self.joints[at::HIPS] {
                    *slot = true;
                    break;
                }
                bone = parsed.bones[joint].1;
            }
        }
        parsed.points.iter().flatten().all(|n| n.is_finite())
            && parsed
                .skin
                .iter()
                .chain(&parsed.extra_skin)
                .flatten()
                .any(|&(joint, w)| w > 0. && connected[usize::from(joint)])
    }

    pub(super) fn bind(
        roles: Roles,
        nodes: &[Value],
        parent: &[Option<usize>],
        world: &[Mat4],
        bone_of: &mut HashMap<usize, usize>,
        bones: &mut Vec<(String, Option<usize>, [f32; 3])>,
    ) -> Result<Self, String> {
        let mut parents = [None; NAMES.len()];
        let mut joints = [None; NAMES.len()];
        if !world
            .iter()
            .flatten()
            .flatten()
            .all(|x| x.is_finite() && x.abs() <= 1e7)
        {
            return Err(invalid());
        }
        for (slot, &node) in roles.iter().enumerate() {
            let Some(node) = node else { continue };
            let mut above = parent[node];
            while let Some(index) = above {
                if let Some(found) = roles.iter().position(|&r| r == Some(index)) {
                    parents[slot] = Some(found);
                    break;
                }
                above = parent[index];
            }
            let mut expected = JOINTS[slot].parent;
            while let Some(index) = expected
                && roles[index].is_none()
            {
                expected = JOINTS[index].parent;
            }
            if parents[slot] != expected {
                return Err(invalid());
            }
            let index = *bone_of.entry(node).or_insert_with(|| {
                let name = nodes[node]["name"].as_str().unwrap_or(NAMES[slot]);
                bones.push((name.to_owned(), None, moved(&world[node], [0.; 3])));
                bones.len() - 1
            });
            joints[slot] = Some(index);
        }
        let position = |slot: usize| joints[slot].map(|i| bones[i].2).ok_or_else(invalid);
        let axis = |a: usize, b: usize| {
            let (a, b) = (position(a)?, position(b)?);
            normal([0, 1, 2].map(|i| a[i] - b[i]))
        };
        for [up, low, end] in at::ARMS.into_iter().chain(at::LEGS) {
            axis(low, up)?;
            axis(end, low)?;
        }
        // Derive facing from the actual skeleton, including any transform
        // on the scene root. The two VRM generations can face opposite ways.
        let x = axis(at::ARMS[0][0], at::ARMS[1][0])?;
        let up = axis(at::HEAD, at::HIPS)?;
        let z = normal(cross(x, up))?;
        let y = normal(cross(z, x))?;
        let basis = [0, 1, 2].map(|i| [x[i], y[i], z[i]]);
        Ok(Self {
            joints,
            parents,
            basis,
        })
    }

    /// Prefer the declaration to misleading or untranslated display names.
    /// Two-bone IK is safe only for contiguous three-joint chains.
    pub(super) fn pairs(&self, joints: &mut [Joint], limbs: &mut Vec<[usize; 3]>) {
        for (slot, &joint) in self.joints.iter().enumerate() {
            if let Some(joint) = joint {
                joints[joint].mirror = JOINTS[slot].mirror.and_then(|other| self.joints[other]);
            }
        }
        limbs.clear();
        for limb in at::ARMS.into_iter().chain(at::LEGS) {
            if let [Some(up), Some(low), Some(end)] = limb.map(|slot| self.joints[slot])
                && joints[low].parent == Some(up)
                && joints[end].parent == Some(low)
            {
                limbs.push([up, low, end]);
            }
        }
    }
}

fn normal(v: [f32; 3]) -> Result<[f32; 3], String> {
    let length = v[0].hypot(v[1]).hypot(v[2]);
    if !length.is_finite() || length <= 1e-6 {
        return Err(invalid());
    }
    Ok(v.map(|value| value / length))
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [0, 1, 2].map(|i| a[(i + 1) % 3] * b[(i + 2) % 3] - a[(i + 2) % 3] * b[(i + 1) % 3])
}
