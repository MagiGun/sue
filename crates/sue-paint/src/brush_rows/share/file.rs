//! One versioned brush chunk in the regular Sue container. The library's
//! PNG paths cannot preserve both sampled tip coverage and opaque color.
//! No project arena, linked file, compressed image or material path is
//! ever opened when inspecting a brush.

use super::{
    Art, MAX_ASSETS, MAX_BYTES, MAX_ROWS, Package, Row, Tool, art::MAX_SAMPLES, invalid, large,
    valid_name,
};
use std::sync::Arc;
use sue_core::{
    Chunk, EntityId, SueFile,
    codec::{Reader, Writer},
};
use sue_model::BrushPreset;

const TAG: [u8; 4] = *b"BRSH";
const VERSION: u32 = 1;
const INSTALLED_ID: &str = "sue_paint.installed_id";
const MAX_PRESET: usize = 64 * 1024;
const MAX_SETTINGS: usize = 4 * 1024 * 1024;

pub(super) fn name(input: &mut Reader<'_>) -> Result<String, String> {
    let bytes = input.bytes().map_err(|_| invalid())?;
    let text = std::str::from_utf8(bytes).map_err(|_| invalid())?;
    if !valid_name(text) {
        return Err(invalid());
    }
    Ok(text.to_owned())
}

pub(super) fn encode(package: &Package) -> Result<Vec<u8>, String> {
    if package.rows.len() > MAX_ROWS || package.art.len() > MAX_ASSETS {
        return Err(large());
    }
    let mut out = Writer::new();
    out.len(package.rows.len());
    for row in &package.rows {
        row.check(&package.art)?;
        out.str(row.tool.id());
        out.str(&row.name);
        let bytes = if row.id.is_nil() {
            row.preset.to_bytes()
        } else {
            let mut preset = (*row.preset).clone();
            super::put(&mut preset, INSTALLED_ID, row.id.to_bytes().to_vec());
            preset.to_bytes()
        };
        if bytes.len() > MAX_PRESET {
            return Err(large());
        }
        out.bytes(&bytes);
        if out.as_bytes().len() > MAX_SETTINGS {
            return Err(large());
        }
    }
    out.len(package.art.len());
    let mut left = MAX_SAMPLES;
    for (&hash, artwork) in &package.art {
        left = left.checked_sub(artwork.samples()).ok_or_else(large)?;
        artwork.write(&mut out, hash)?;
        if out.as_bytes().len() > MAX_BYTES {
            return Err(large());
        }
    }
    let mut file = SueFile::new();
    file.set(Chunk {
        tag: TAG,
        version: VERSION,
        payload: out.into_bytes(),
    });
    if file.encoded_len() > MAX_BYTES {
        return Err(large());
    }
    Ok(file.to_bytes())
}

pub(super) fn decode(bytes: &[u8]) -> Result<Package, String> {
    let package = decode_shelf(bytes)?;
    if package.needed().len() != package.art.len() {
        return Err(invalid());
    }
    Ok(package)
}

/// The local shelf may also hold images borrowed by saved defaults and
/// registered brush shapes. An exchange file must have no loose artwork.
pub(super) fn decode_shelf(bytes: &[u8]) -> Result<Package, String> {
    if bytes.len() > MAX_BYTES {
        return Err(large());
    }
    // Bound the chunk count *before* the general reader allocates its
    // directory. This format has one payload and the final empty chunk.
    let mut header = Reader::new(bytes);
    let prefix = header
        .raw(sue_core::file::MAGIC.len())
        .map_err(|_| invalid())?;
    if prefix != sue_core::file::MAGIC
        || header.u32().map_err(|_| invalid())? != sue_core::file::CONTAINER_VERSION
        || !header.bytes().map_err(|_| invalid())?.is_empty()
        || header.raw(4).map_err(|_| invalid())? != TAG
    {
        return Err(invalid());
    }
    if header.u32().map_err(|_| invalid())? != VERSION {
        return Err(tr!("brush-share-version"));
    }
    let length = header.u64().map_err(|_| invalid())?;
    // Payload checksum, then tag + version + length + checksum.
    if length.checked_add(4 + 4 + 4 + 8 + 4) != Some(header.remaining() as u64) {
        return Err(invalid());
    }
    let file = SueFile::from_bytes(bytes).map_err(|_| invalid())?;
    let [chunk] = file.chunks() else {
        return Err(invalid());
    };
    if chunk.tag != TAG || chunk.version != VERSION || file.encoded_len() != bytes.len() {
        return Err(invalid());
    }
    let mut input = Reader::new(&chunk.payload);
    let mut package = Package::default();
    let count = input.len(3).map_err(|_| invalid())?;
    if count > MAX_ROWS {
        return Err(large());
    }
    for _ in 0..count {
        let tool = Tool::from_id(&name(&mut input)?).ok_or_else(invalid)?;
        let name = name(&mut input)?;
        let bytes = input.bytes().map_err(|_| invalid())?;
        if bytes.len() > MAX_PRESET || input.offset() > MAX_SETTINGS {
            return Err(large());
        }
        let mut preset = BrushPreset::from_bytes(bytes).map_err(|_| invalid())?;
        if preset.to_bytes() != bytes {
            return Err(invalid());
        }
        let id = preset
            .extra(INSTALLED_ID)
            .and_then(|bytes| bytes.try_into().ok())
            .map(EntityId::from_bytes)
            .unwrap_or(EntityId::NIL);
        preset.extra.retain(|(key, _)| key != INSTALLED_ID);
        package.rows.push(Row {
            id,
            tool,
            name,
            preset: Arc::new(preset),
        });
    }
    let count = input.len(1).map_err(|_| invalid())?;
    if count > MAX_ASSETS {
        return Err(large());
    }
    let mut left = MAX_SAMPLES;
    for _ in 0..count {
        let (hash, art) = Art::read(&mut input, &mut left)?;
        if package.art.insert(hash, art).is_some() {
            return Err(invalid());
        }
    }
    if !input.is_empty() {
        return Err(invalid());
    }
    for row in &package.rows {
        row.check(&package.art)?;
    }
    Ok(package)
}
