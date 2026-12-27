//! One versioned, checksummed material chunk. Only recognized properties
//! cross profiles. A local PNG is decoded and re-encoded without its path,
//! text, EXIF or any other source metadata.

use std::path::Path;

use sue_core::{
    Chunk, Shared, SueFile,
    codec::{Reader, Writer},
};
use sue_platform::fs;

use super::{
    Decision, Entry, Item, MAX_BYTES, MAX_ENTRIES, PATTERN, Source, TIP, bounded, invalid, keep,
    large, read, supported,
};
use crate::material_props::{MaterialProps, Order};

const TAG: [u8; 4] = *b"MATP";
const VERSION: u32 = 1;
const MAX_SIDE: u32 = 4096;
const MAX_AREA: u32 = 4 * 1024 * 1024;
pub(super) const MAX_PIXELS: u32 = 16 * 1024 * 1024;
const MAX_SAMPLES: u32 = 4 * 1024 * 1024;
const MAX_TAGS: usize = 128;
pub(super) const MAX_TEXT: usize = 192;

// Bound the amount of coverage and color data the brush registries
// retain after installation, independently of the decode budget.
fn samples(left: &mut u32, kind: &str, paper: bool, size: [u32; 2]) -> Result<(), String> {
    let side = size[0].max(size[1]);
    let tips = if kind == TIP { side.min(320).pow(2) } else { 0 };
    let texture = if paper { side.min(128).pow(2) } else { 0 };
    *left = left.checked_sub(tips + texture).ok_or_else(large)?;
    Ok(())
}

fn plain(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= MAX_TEXT
        && text.trim() == text
        && !text.chars().any(char::is_control)
}

fn valid(name: &str, kind: &str, tags: &[String]) -> bool {
    plain(name)
        && !name.ends_with('.')
        && !name.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|'])
        && !kind.is_empty()
        && kind.len() <= 80
        && kind
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
        && tags.len() <= MAX_TAGS
        && tags.iter().all(|tag| plain(tag) && !tag.contains(','))
}

fn text(input: &mut Reader<'_>) -> Result<String, String> {
    let bytes = input.bytes().map_err(|_| invalid())?;
    if bytes.len() > MAX_TEXT {
        return Err(large());
    }
    std::str::from_utf8(bytes)
        .map(str::to_owned)
        .map_err(|_| invalid())
}

pub(super) fn local(path: &Path) -> Result<(), String> {
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(invalid)?;
    fs::local_sibling(path, name).map_err(|_| invalid())?;
    Ok(())
}

pub(super) fn properties(path: &Path) -> Result<MaterialProps, String> {
    let sidecar = MaterialProps::path_for(path);
    match fs::metadata(&sidecar) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(MaterialProps::default());
        }
        Err(error) => return Err(error.to_string()),
        Ok(_) => {}
    }
    local(&sidecar)?;
    let data = bounded(&sidecar, 64 * 1024)?;
    let mut props = MaterialProps::from_text(std::str::from_utf8(&data).map_err(|_| invalid())?);
    props.unknown.clear();
    Ok(props)
}

fn number(data: &[u8]) -> Result<u32, String> {
    Ok(u32::from_be_bytes(data.try_into().map_err(|_| invalid())?))
}

/// Limit work before the PNG decoder can allocate. In particular a
/// second IHDR must never change the dimensions checked here.
fn header(data: &[u8], packed: bool) -> Result<[u32; 2], String> {
    if data.len() < 33 || !data.starts_with(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR") {
        return Err(invalid());
    }
    let size = [number(&data[16..20])?, number(&data[20..24])?];
    if size.contains(&0) || size.iter().any(|&v| v > MAX_SIDE) || size[0] * size[1] > MAX_AREA {
        return Err(large());
    }
    if packed
        && (data[24..29] != [8, 6, 0, 0, 0]
            || sue_core::codec::crc32(&data[12..29]) != number(&data[29..33])?)
    {
        return Err(invalid());
    }
    let mut rest = &data[33..];
    for _ in 0..8192 {
        if rest.len() < 12 {
            return Err(invalid());
        }
        let len = number(&rest[..4])? as usize;
        let kind = &rest[4..8];
        if len > rest.len() - 12 || kind == b"IHDR" {
            return Err(invalid());
        }
        if packed && sue_core::codec::crc32(&rest[4..len + 8]) != number(&rest[len + 8..len + 12])?
        {
            return Err(invalid());
        }
        if kind == b"IEND" {
            return if len == 0 && rest.len() == 12 {
                Ok(size)
            } else {
                Err(invalid())
            };
        }
        if packed && kind != b"IDAT" {
            return Err(invalid());
        }
        rest = &rest[len + 12..];
    }
    Err(large())
}

/// Only straight RGBA8 pixels get exported or installed. The encoder's
/// output also lets the library compare a registered file by content.
pub(super) fn picture(
    data: &[u8],
    packed: bool,
    brush: bool,
    left: &mut u32,
) -> Result<([u32; 2], Vec<u8>), String> {
    let [w, h] = header(data, packed)?;
    // Sampling a brush or a paper visits its whole enclosing square.
    let work = if brush { w.max(h).pow(2) } else { w * h };
    *left = left.checked_sub(work).ok_or_else(large)?;
    let tile = sue_io::decode_png(data).map_err(|_| invalid())?.tile;
    let size = [tile.width(), tile.height()];
    if size != [w, h] && size != [h, w] {
        return Err(invalid());
    }
    Ok((size, sue_io::encode_png(&tile).map_err(|_| invalid())?))
}

pub(super) fn encode(entries: &[Entry]) -> Result<Vec<u8>, String> {
    if entries.is_empty() {
        return Err(invalid());
    }
    if entries.len() > MAX_ENTRIES {
        return Err(large());
    }
    let mut items = Vec::with_capacity(entries.len());
    let (mut left, mut space, mut retained) = (MAX_PIXELS, MAX_BYTES, MAX_SAMPLES);
    for entry in entries {
        let material = &entry.material;
        if !supported(entry) || !valid(&material.name, &material.kind, &entry.tags) {
            return Err(invalid());
        }
        let (props, size, png) = match &material.source {
            Source::File(path) => {
                local(path)?;
                let props = properties(path)?;
                let brush = material.kind == TIP || props.paper;
                let (size, png) = picture(&read(path)?, false, brush, &mut left)?;
                samples(&mut retained, &material.kind, props.paper, size)?;
                (props, size, png)
            }
            Source::Builtin(_) => (
                MaterialProps {
                    tile: true,
                    ..Default::default()
                },
                [0; 2],
                Vec::new(),
            ),
        };
        space = space.checked_sub(png.len()).ok_or_else(large)?;
        include(
            &mut items,
            Item {
                name: material.name.clone(),
                kind: material.kind.clone(),
                size,
                scale: props.scale,
                tile: props.tile,
                paper: props.paper,
                top: props.order == Order::Top,
                favorite: entry.favorite,
                tags: entry.tags.clone(),
                decision: Decision::Unsupported,
                png: Shared::new(png),
                target: None,
                local_name: None,
                pattern: None,
            },
        )?;
    }
    let mut out = Writer::new();
    out.len(items.len());
    for item in items {
        out.str(&item.kind);
        out.str(&item.name);
        out.bool(item.favorite);
        out.len(item.tags.len());
        for tag in &item.tags {
            out.str(tag);
        }
        out.f32(item.scale);
        out.bool(item.tile);
        out.bool(item.paper);
        out.bool(item.top);
        if out.as_bytes().len() + item.png.len() > MAX_BYTES {
            return Err(large());
        }
        out.bytes(&item.png);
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

/// Prove this is a single frame before the general reader allocates its
/// directory. Drop its temporary copy before decoding the first picture.
fn payload(bytes: &[u8]) -> Result<&[u8], String> {
    if bytes.len() > MAX_BYTES {
        return Err(large());
    }
    let mut reader = Reader::new(bytes);
    if reader.raw(8).map_err(|_| invalid())? != sue_core::file::MAGIC
        || reader.u32().map_err(|_| invalid())? != sue_core::file::CONTAINER_VERSION
        || !reader.bytes().map_err(|_| invalid())?.is_empty()
        || reader.raw(4).map_err(|_| invalid())? != TAG
    {
        return Err(invalid());
    }
    if reader.u32().map_err(|_| invalid())? != VERSION {
        return Err(tr!("material-pack-data-version"));
    }
    let len = reader.u64().map_err(|_| invalid())?;
    // The checksum is followed by exactly the twenty-byte empty end frame.
    let mut end = [0; 20];
    end[..4].copy_from_slice(b"END\0");
    if len.checked_add(24) != Some(reader.remaining() as u64) || !bytes.ends_with(&end) {
        return Err(invalid());
    }
    let file = SueFile::from_bytes(bytes).map_err(|_| invalid())?;
    if file.chunks().len() != 1 {
        return Err(invalid());
    }
    reader.raw(len as usize).map_err(|_| invalid())
}

fn item(input: &mut Reader<'_>, left: &mut u32, space: &mut usize) -> Result<Item, String> {
    let kind = text(input)?;
    let name = text(input)?;
    let favorite = input.bool().map_err(|_| invalid())?;
    let count = input.len(1).map_err(|_| invalid())?;
    if count > MAX_TAGS {
        return Err(large());
    }
    let mut tags = Vec::with_capacity(count);
    for _ in 0..count {
        tags.push(text(input)?);
    }
    let scale = input.f32().map_err(|_| invalid())?;
    if !valid(&name, &kind, &tags) || !(0.01..=10.0).contains(&scale) {
        return Err(invalid());
    }
    let tile = input.bool().map_err(|_| invalid())?;
    let paper = input.bool().map_err(|_| invalid())?;
    let top = input.bool().map_err(|_| invalid())?;
    let artwork = input.bytes().map_err(|_| invalid())?;
    let (size, png) = if keep(&kind).is_some() {
        picture(artwork, true, kind == TIP || paper, left)?
    } else {
        if kind == PATTERN && (!artwork.is_empty() || paper || top || !tile || scale != 1.) {
            return Err(invalid());
        }
        // Unknown groups are visible but never decoded or installed.
        ([0; 2], Vec::new())
    };
    *space = space.checked_sub(png.len()).ok_or_else(large)?;
    Ok(Item {
        name,
        kind,
        size,
        tile,
        paper,
        scale,
        top,
        favorite,
        tags: super::super::tags_of(&tags.join(",")),
        decision: Decision::Unsupported,
        png: Shared::new(png),
        local_name: None,
        target: None,
        pattern: None,
    })
}

// Apply the same rule when writing and reading. An exported selection
// must still fit the per-material tag limit after combining repeats.
fn include(items: &mut Vec<Item>, incoming: Item) -> Result<(), String> {
    if let Some(first) = items.iter_mut().find(|it| {
        it.kind == incoming.kind
            && it.props() == incoming.props()
            && if it.png.is_empty() {
                it.name == incoming.name
            } else {
                it.png == incoming.png
            }
    }) {
        first.favorite |= incoming.favorite;
        super::review::merge_tags(&mut first.tags, &incoming.tags);
        if first.tags.len() > MAX_TAGS {
            return Err(large());
        }
    } else {
        items.push(incoming);
    }
    Ok(())
}

pub(super) fn decode(bytes: &[u8]) -> Result<Vec<Item>, String> {
    let mut input = Reader::new(payload(bytes)?);
    let count = input.len(1).map_err(|_| invalid())?;
    if count == 0 {
        return Err(invalid());
    }
    if count > MAX_ENTRIES {
        return Err(large());
    }
    let (mut left, mut space, mut retained) = (MAX_PIXELS, MAX_BYTES, MAX_SAMPLES);
    let mut items: Vec<Item> = Vec::with_capacity(count);
    for _ in 0..count {
        let incoming = item(&mut input, &mut left, &mut space)?;
        samples(&mut retained, &incoming.kind, incoming.paper, incoming.size)?;
        include(&mut items, incoming)?;
    }
    if !input.is_empty() {
        return Err(invalid());
    }
    Ok(items)
}
