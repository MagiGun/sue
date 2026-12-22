//! Bound expanded data before decoding a VRM. The compressed file size
//! alone cannot limit repeated mesh instances, textures or morph arrays.

use std::collections::HashSet;

use serde_json::Value;

use super::{Gltf, invalid};

fn large() -> String {
    tr!("model-vrm-limits")
}

fn index(value: &Value) -> Result<usize, String> {
    value
        .as_u64()
        .and_then(|n| usize::try_from(n).ok())
        .ok_or_else(invalid)
}

pub(super) fn check(gltf: &Gltf) -> Result<usize, String> {
    let json = &gltf.json;
    let nodes = json["nodes"].as_array().ok_or_else(invalid)?;
    let skins = json["skins"].as_array().ok_or_else(invalid)?;
    if nodes.len() > 4096 || skins.len() > 64 {
        return Err(large());
    }
    if gltf.buffers.len() != 1
        || !json["buffers"][0]["uri"].is_null()
        || json["asset"]["version"] != "2.0"
        || gltf.buffers[0]
            .len()
            .checked_sub(index(&json["buffers"][0]["byteLength"])?)
            .is_none_or(|padding| padding > 3)
    {
        return Err(invalid());
    }
    let mut unique = HashSet::new();
    for skin in skins {
        let list = skin["joints"].as_array().ok_or_else(invalid)?;
        if list.len() > 1024 {
            return Err(large());
        }
        let mut seen = HashSet::new();
        for joint in list {
            let n = index(joint)?;
            if n >= nodes.len() || !seen.insert(n) {
                return Err(invalid());
            }
            unique.insert(n);
        }
        if unique.len() > 1024 {
            return Err(large());
        }
        if !skin["inverseBindMatrices"].is_null() {
            let bind = &json["accessors"][index(&skin["inverseBindMatrices"])?];
            if bind["type"] != "MAT4" || index(&bind["count"])? != list.len() {
                return Err(invalid());
            }
        }
    }
    let mut points = 0_u64;
    let mut indices = 0_u64;
    let mut parts = 0;
    let mut shapes = HashSet::new();
    let mut deltas = 0_u64;
    for node in nodes {
        if node["name"].as_str().is_some_and(|s| s.len() > 512) {
            return Err(large());
        }
        for child in node["children"].as_array().into_iter().flatten() {
            if index(child)? >= nodes.len() {
                return Err(invalid());
            }
        }
        if node["mesh"].is_null() {
            continue;
        }
        if !node["skin"].is_null() && index(&node["skin"])? >= skins.len() {
            return Err(invalid());
        }
        let mesh = &json["meshes"][index(&node["mesh"])?];
        for prim in mesh["primitives"].as_array().ok_or_else(invalid)? {
            parts += 1;
            if parts > 2048 {
                return Err(large());
            }
            if prim["mode"].as_u64().unwrap_or(4) != 4 {
                continue;
            }
            let accessor =
                |value: &Value| -> Result<&Value, String> { Ok(&json["accessors"][index(value)?]) };
            let attrs = prim["attributes"].as_object().ok_or_else(invalid)?;
            let positions = accessor(attrs.get("POSITION").ok_or_else(invalid)?)?;
            let count = positions["count"].as_u64().ok_or_else(invalid)?;
            if positions["type"] != "VEC3" || count == 0 {
                return Err(invalid());
            }
            points = points.saturating_add(count);
            let corners = if prim["indices"].is_null() {
                count
            } else {
                let a = accessor(&prim["indices"])?;
                if a["type"] != "SCALAR" {
                    return Err(invalid());
                }
                a["count"].as_u64().ok_or_else(invalid)?
            };
            indices = indices.saturating_add(corners);
            if points > 400_000 || indices > 2_400_000 || attrs.len() > 64 {
                return Err(large());
            }
            for attr in attrs.values() {
                if accessor(attr)?["count"].as_u64() != Some(count) {
                    return Err(invalid());
                }
            }
            for (i, target) in prim["targets"].as_array().into_iter().flatten().enumerate() {
                if i >= 256 {
                    return Err(large());
                }
                if target["POSITION"].is_null() {
                    continue;
                }
                let moves = accessor(&target["POSITION"])?;
                if moves["count"].as_u64() != Some(count) || moves["type"] != "VEC3" {
                    return Err(invalid());
                }
                let name = mesh["extras"]["targetNames"][i].as_str();
                if name.is_some_and(|s| s.len() > 256) {
                    return Err(large());
                }
                shapes.insert(name.map_or_else(|| format!("Shape {}", i + 1), str::to_owned));
                deltas += count;
                if shapes.len() > 256 || deltas > 8_000_000 {
                    return Err(large());
                }
            }
            // Every distinct shape is ultimately expanded over every point.
            if points * shapes.len() as u64 > 8_000_000 {
                return Err(large());
            }
        }
    }
    images(gltf)?;
    Ok(nodes.len())
}

fn images(gltf: &Gltf) -> Result<(), String> {
    let mut bytes = 0;
    let mut pixels = 0;
    for (i, image) in gltf.json["images"]
        .as_array()
        .into_iter()
        .flatten()
        .enumerate()
    {
        if i >= 128 {
            return Err(large());
        }
        if image["uri"]
            .as_str()
            .is_some_and(|uri| !uri.starts_with("data:"))
        {
            return Err(invalid());
        }
        let data = gltf.image(i).ok_or_else(invalid)?;
        bytes += data.len();
        let [w, h] = dimensions(&data).ok_or_else(invalid)?;
        if w == 0 || h == 0 || w > 4096 || h > 4096 || bytes > 128 << 20 {
            return Err(large());
        }
        pixels += w * h;
        if pixels > 24 << 20 {
            return Err(large());
        }
    }
    Ok(())
}

/// Only formats the existing model renderer can decode. Check dimensions
/// before a decoder can allocate a full RGBA buffer from a small image.
pub(in crate::model3d) fn dimensions(bytes: &[u8]) -> Option<[u32; 2]> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR") {
        return Some([
            u32::from_be_bytes(bytes.get(16..20)?.try_into().ok()?),
            u32::from_be_bytes(bytes.get(20..24)?.try_into().ok()?),
        ]);
    }
    let mut rest = bytes.strip_prefix(&[0xff, 0xd8])?;
    let word = |b: &[u8]| Some(u16::from_be_bytes(b.get(..2)?.try_into().ok()?));
    while rest.first() == Some(&0xff) {
        while rest.first() == Some(&0xff) {
            rest = &rest[1..];
        }
        let (&code, segment) = rest.split_first()?;
        let length = usize::from(word(segment)?);
        if length < 2 || length > segment.len() || matches!(code, 0xd9 | 0xda) {
            return None;
        }
        if matches!(code, 0xc0..=0xc2) && length >= 8 {
            return Some([
                u32::from(word(&segment[5..])?),
                u32::from(word(&segment[3..])?),
            ]);
        }
        rest = &segment[length..];
    }
    None
}
