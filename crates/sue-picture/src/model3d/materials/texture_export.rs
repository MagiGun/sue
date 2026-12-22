//! A retained model may be out of the decoded model cache. Check the
//! expanded sizes before a texture export asks a codec to allocate any
//! image. A temporary GLB decode does not occupy a shared cache slot.

use std::collections::HashSet;
use std::sync::{Arc, PoisonError};

use super::{Edits, Encoded, Entity, Materials};
use crate::model3d::{Gltf, PARSED, file_key, parse, vrm};

const MIB: u64 = 1024 * 1024;
const MAX_WORK: u64 = if cfg!(target_arch = "wasm32") {
    96 * MIB
} else {
    224 * MIB
};

fn large() -> String {
    tr!("model-textures-size")
}

fn missing() -> String {
    tr!("model-textures-missing")
}

impl Materials {
    pub(crate) fn for_texture_export(model: &Entity) -> Result<Self, String> {
        let file = model.ext::<Encoded>().ok_or_else(missing)?;
        if file.format == "obj" {
            // Retained plain OBJ files never load sidecars. An OBJ with
            // embedded material pictures was packed as a GLB on import.
            if file.bytes.len() > 32 << 20 {
                return Err(large());
            }
            return Self::of(model).ok_or_else(missing);
        }
        if file.format != "glb" {
            return Err(missing());
        }
        if file.bytes.len() > 96 << 20 {
            return Err(large());
        }
        let key = file_key(&file.bytes);
        let cached = PARSED
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .find(|(id, _)| *id == key)
            .map(|(_, found)| found.clone());
        let parsed = if let Some(found) = cached {
            found.ok_or_else(missing)?
        } else {
            // Limit the scene description before its JSON is expanded.
            // The first chunk in a retained GLB is the JSON chunk.
            let json = file
                .bytes
                .get(12..16)
                .and_then(|word| <[u8; 4]>::try_from(word).ok())
                .map(u32::from_le_bytes)
                .ok_or_else(missing)?;
            if json > 24 << 20 {
                return Err(large());
            }
            let gltf = Gltf::read(&file.bytes, &|_| None).map_err(|_| missing())?;
            check(&gltf, file.bytes.len() as u64)?;
            Arc::new(parse(&gltf).map_err(|_| missing())?)
        };
        let edits = Edits::of(model, &parsed);
        Ok(Self(parsed, edits))
    }
}

fn check(gltf: &Gltf, mut bytes: u64) -> Result<(), String> {
    let mut largest = 0;
    for (index, _) in gltf.json["images"]
        .as_array()
        .into_iter()
        .flatten()
        .enumerate()
    {
        if index >= 256 {
            return Err(large());
        }
        let Some(source) = gltf.image(index) else {
            continue;
        };
        // Unsupported image formats do not supply a base color in Sue.
        if !source.starts_with(b"\x89PNG") && !source.starts_with(&[0xff, 0xd8]) {
            continue;
        }
        let [w, h] = vrm::dimensions(&source).ok_or_else(missing)?;
        if w == 0 || h == 0 || w.max(h) > 16384 {
            return Err(large());
        }
        let rgba = u64::from(w) * u64::from(h) * 4;
        // The decoded raster and retained texture briefly coexist.
        largest = largest.max(rgba);
        bytes = bytes.saturating_add(rgba);
        if bytes.saturating_add(largest) > MAX_WORK {
            return Err(large());
        }
    }
    // A skinned model may have no Geometry component. Count repeated
    // mesh instances and the shape arrays expanded across every point.
    let json = &gltf.json;
    let mut points = 0_u64;
    let mut indices = 0_u64;
    let mut primitives = 0;
    let mut shapes = HashSet::new();
    let count = |attribute: &serde_json::Value| {
        let index = usize::try_from(attribute.as_u64()?).ok()?;
        json["accessors"][index]["count"].as_u64()
    };
    for (index, node) in json["nodes"].as_array().into_iter().flatten().enumerate() {
        if index >= 8192 {
            return Err(large());
        }
        let Some(mesh) = node["mesh"].as_u64() else {
            continue;
        };
        let mesh = &json["meshes"][mesh as usize];
        for prim in mesh["primitives"].as_array().into_iter().flatten() {
            primitives += 1;
            let n = count(&prim["attributes"]["POSITION"]).unwrap_or(0);
            points = points.saturating_add(n);
            indices = indices.saturating_add(count(&prim["indices"]).unwrap_or(n));
            if primitives > 4096 || points > 1_500_000 || indices > 1_500_000 {
                return Err(large());
            }
            for (i, target) in prim["targets"].as_array().into_iter().flatten().enumerate() {
                if i >= 256 {
                    return Err(large());
                }
                if target["POSITION"].is_null() {
                    continue;
                }
                let name = mesh["extras"]["targetNames"][i].as_str();
                if name.is_some_and(|s| s.len() > 512) {
                    return Err(large());
                }
                shapes.insert(name.map_or_else(|| format!("Shape {}", i + 1), str::to_owned));
                if shapes.len() > 256 {
                    return Err(large());
                }
            }
            let work = points * (144 + 12 * shapes.len() as u64) + indices * 12;
            if work + bytes + largest > MAX_WORK {
                return Err(large());
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_small_file_cannot_request_an_oversize_decode() {
        let source = crate::model3d::sample::painted_gltf(false);
        let mut gltf = Gltf::read(&source, &|_| None).unwrap();
        check(&gltf, source.len() as u64).unwrap();
        let mut header = crate::model3d::sample::four_colors_png();
        header[16..20].copy_from_slice(&16384_u32.to_be_bytes());
        header[20..24].copy_from_slice(&16384_u32.to_be_bytes());
        // A decoder would fail the old CRC. Refuse on size first.
        gltf.beside[0] = Some(header);
        let model = Entity::empty("Oversized", sue_model::class::MODEL)
            .with_ext(Encoded::new("glb", gltf.to_glb()));
        assert!(matches!(Materials::for_texture_export(&model),Err(e) if e==large()));
        let mut repeated = Gltf::read(&source, &|_| None).unwrap();
        repeated.json["accessors"][0]["count"] = u64::MAX.into();
        assert_eq!(check(&repeated, 1024).unwrap_err(), large());
    }
}
