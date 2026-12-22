//! Static FBX 7.x. Resolve the scene once, baking each instance into
//! measured, right-handed triangle data. Sue then stores and edits the
//! same self-contained GLB it uses for other imported models. The reader
//! is memory-only, including images. FBX paths are never opened.

mod ascii;
mod binary;
mod glb;
mod mesh;
mod read;
mod scene;
#[cfg(test)]
mod tests;
mod transform;
pub(super) mod triangulate;

use super::{Gltf, Parsed, Placement, Surface};

const GENERATOR: &str = "Sue static FBX 1";
const MIB: usize = 1024 * 1024;
const MAX_FILE: usize = if cfg!(target_arch = "wasm32") {
    32 * MIB
} else {
    64 * MIB
};
const MAX_POINTS: usize = 320_000;
const MAX_CORNERS: usize = 750_000;
const MAX_DEPTH: usize = 48;

fn invalid() -> String {
    tr!("model-fbx-invalid")
}

fn large() -> String {
    tr!("model-fbx-size")
}

fn charge(left: &mut usize, count: usize) -> Result<(), String> {
    *left = left.checked_sub(count).ok_or_else(large)?;
    Ok(())
}

pub(super) fn import(bytes: Vec<u8>, name: &str) -> Result<super::Entity, String> {
    let gltf = read(&bytes)?;
    drop(bytes);
    let parsed = super::parse(&gltf)?;
    if !gltf.beside.is_empty() {
        // The general glTF reader tolerates missing pictures. Don't
        // silently lose a corrupt embedded diffuse map during conversion.
        let mut used = std::collections::HashSet::new();
        for mesh in gltf.json["meshes"].as_array().ok_or_else(invalid)? {
            for primitive in mesh["primitives"].as_array().ok_or_else(invalid)? {
                if let Some(slot) = primitive["material"].as_u64()
                    && let Some(i) = gltf.json["materials"][slot as usize]
                        ["pbrMetallicRoughness"]["baseColorTexture"]["index"].as_u64()
                {
                    used.insert(i);
                }
            }
        }
        if used.len() != parsed.textures.len() {
            return Err(tr!("model-fbx-texture"));
        }
    }
    Ok(super::plain_model(name, &parsed, gltf.to_glb()))
}

fn read(bytes: &[u8]) -> Result<Gltf, String> {
    if bytes.len() > MAX_FILE {
        return Err(large());
    }
    let mut budget = read::Budget::new();
    let tree = if bytes.starts_with(binary::MAGIC) {
        binary::read(bytes, &mut budget)?
    } else {
        ascii::read(bytes, &mut budget)?
    };
    scene::convert(&tree)
}

/// Only our converter emits this tag. Its flattened nodes already have
/// their authored corner normals in model space, including mirrored
/// scales. Other glTF files keep Sue's normal crease and skinning rules.
pub(super) fn read_normals(
    gltf: &Gltf,
    primitive: &serde_json::Value,
    count: usize,
    out: &mut Vec<[f32; 3]>,
) -> Result<(), String> {
    if gltf.json["asset"]["generator"] != GENERATOR {
        return Ok(());
    }
    if count > MAX_POINTS.saturating_sub(out.len()) {
        return Err(large());
    }
    let index = &primitive["attributes"]["NORMAL"];
    if index
        .as_u64()
        .is_none_or(|i| gltf.json["accessors"][i as usize]["count"].as_u64() != Some(count as u64))
    {
        return Err(invalid());
    }
    let Some((3, normals)) = gltf.numbers(index) else {
        return Err(invalid());
    };
    if normals.len() != count * 3 {
        return Err(invalid());
    }
    for &normal in normals.as_chunks::<3>().0 {
        let length = normal.iter().map(|n| n * n).sum::<f32>();
        if !(0.999..=1.001).contains(&length) {
            return Err(invalid());
        }
        out.push(normal);
    }
    Ok(())
}

pub(super) fn surface(parsed: &Parsed, points: &[[f32; 3]], place: &Placement) -> Option<Surface> {
    if parsed.fbx_normals.is_empty() || parsed.fbx_normals.len() != points.len() {
        return None;
    }
    let rotation = place.matrix();
    let normals = parsed
        .tris
        .iter()
        .map(|&corner| {
            let [x, y, z] = parsed.fbx_normals[corner as usize];
            rotation.map(|[a, b, c]| a * x + b * y + c * z)
        })
        .collect();
    Some(Surface {
        positions: parsed.tris.iter().map(|&at| points[at as usize]).collect(),
        indices: (0..parsed.tris.len() as u32).collect(),
        normals,
        ..Surface::default()
    })
}
