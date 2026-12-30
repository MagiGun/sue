//! Lossless sampled artwork. The primary tip keeps its separate opacity
//! mask for erasers even when its normal dabs keep the source colors.
//! Paper and the second stamp use the exact coverage the engine hashes.

use std::sync::Arc;

use sue_core::codec::{Reader, Writer};
use sue_model::brush::ContentHash;

use super::{invalid, large, valid_name};
use crate::brush::TipShape;
use crate::vector::BrushPicture;

#[derive(Clone, Debug)]
pub(super) enum Art {
    Tip(Arc<TipShape>),
    Map(BrushPicture),
}

const MAX_SIDE: u32 = 320;
/// How much longer than high a band's repeat may be.
const MAX_LONG: u32 = 4;
pub(super) const MAX_SAMPLES: usize = 4 * 1024 * 1024;

fn samples(width: u32, height: u32) -> Result<usize, String> {
    if !(1..=MAX_SIDE * MAX_LONG).contains(&width) || !(1..=MAX_SIDE).contains(&height) {
        return Err(invalid());
    }
    Ok((width * height) as usize)
}

fn check(value: f32) -> Result<f32, String> {
    (0.0..=1.0)
        .contains(&value)
        .then_some(value)
        .ok_or_else(invalid)
}

fn shape_bytes(shape: &TipShape) -> Result<Vec<u8>, String> {
    let n = samples(shape.width(), shape.side)?;
    if shape.cover.len() != n {
        return Err(invalid());
    }
    let mut out = Writer::new();
    // A stamp is only its side, as it always was. A band adds the
    // squares it is longer in the high half, which no side reaches.
    out.u32(shape.side | ((shape.long - 1) << 16));
    for &value in &shape.cover {
        out.f32(check(value)?);
    }
    match (&shape.colors, &shape.opaque_rgba) {
        (None, None) => out.u8(0),
        (Some(colors), None) if colors.len() == n => {
            out.u8(1);
            for &rgb in colors {
                for c in rgb {
                    out.f32(check(c)?);
                }
            }
        }
        (None, Some(rgba)) if rgba.len() == n => {
            out.u8(2);
            out.raw(rgba.as_flattened());
        }
        _ => return Err(invalid()),
    }
    Ok(out.into_bytes())
}

pub(super) fn shape_hash(shape: &TipShape) -> Result<ContentHash, String> {
    Ok(sue_io::brushes::sut::sha256(&shape_bytes(shape)?))
}

fn suffix_for(hash: ContentHash) -> String {
    format!(
        " [{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}]",
        hash[0], hash[1], hash[2], hash[3], hash[4], hash[5]
    )
}
fn read_shape(name: String, bytes: &[u8], left: &mut usize) -> Result<(ContentHash, Art), String> {
    let mut input = Reader::new(bytes);
    let size = input.u32().map_err(|_| invalid())?;
    let (side, long) = (size & 0xffff, (size >> 16) + 1);
    let n = samples(side * long, side)?;
    *left = left.checked_sub(n).ok_or_else(large)?;
    let float = |input: &mut Reader<'_>| check(input.f32().map_err(|_| invalid())?);
    let cover = (0..n)
        .map(|_| float(&mut input))
        .collect::<Result<Vec<_>, _>>()?;
    let mut colors = None;
    let mut opaque_rgba = None;
    match input.u8().map_err(|_| invalid())? {
        0 => {}
        1 => {
            let mut rgb = Vec::with_capacity(n);
            for _ in 0..n {
                rgb.push([float(&mut input)?, float(&mut input)?, float(&mut input)?]);
            }
            colors = Some(rgb);
        }
        2 => {
            opaque_rgba = Some(
                input
                    .raw(n * 4)
                    .map_err(|_| invalid())?
                    .as_chunks::<4>()
                    .0
                    .to_vec(),
            )
        }
        _ => return Err(invalid()),
    }
    if !input.is_empty() || !valid_name(&name) {
        return Err(invalid());
    }
    let hash = sue_io::brushes::sut::sha256(bytes);
    // A stable label makes the ordinary local Save as Default work too.
    // Never replace an unrelated shape whose author chose the same name.
    let suffix = suffix_for(hash);
    let mut label: String = name
        .trim_end_matches(suffix.as_str())
        .chars()
        .take(52)
        .collect();
    label.push_str(&suffix);
    let shape = TipShape {
        name: label,
        side,
        long,
        cover,
        colors,
        opaque_rgba,
    };
    Ok((hash, Art::Tip(Arc::new(shape))))
}

impl Art {
    pub(super) fn samples(&self) -> usize {
        match self {
            Self::Tip(shape) => shape.cover.len(),
            Self::Map(picture) => picture.coverage.len(),
        }
    }

    pub(super) fn write(&self, out: &mut Writer, hash: ContentHash) -> Result<(), String> {
        match self {
            Self::Tip(shape) => {
                out.u8(0);
                // A collision-resistant label is only needed by the local
                // tip registry. Re-export the portable name.
                let suffix = suffix_for(hash);
                let name = shape.name.trim_end_matches(suffix.as_str());
                let label: String = name.chars().take(52).collect();
                let label = label.replace([';', '=', '\n', '\r'], " ");
                if !valid_name(&label) {
                    return Err(invalid());
                }
                out.str(&label);
                out.bytes(&shape_bytes(shape)?);
            }
            Self::Map(picture) => {
                if picture.rgb.is_some()
                    || samples(picture.width, picture.height)? != picture.coverage.len()
                {
                    return Err(invalid());
                }
                out.u8(1);
                out.u32(picture.width);
                out.u32(picture.height);
                out.bytes(&picture.coverage);
            }
        }
        Ok(())
    }

    pub(super) fn read(
        input: &mut Reader<'_>,
        left: &mut usize,
    ) -> Result<(ContentHash, Self), String> {
        match input.u8().map_err(|_| invalid())? {
            0 => {
                let name = super::file::name(input)?;
                read_shape(name, input.bytes().map_err(|_| invalid())?, left)
            }
            1 => {
                let width = input.u32().map_err(|_| invalid())?;
                let height = input.u32().map_err(|_| invalid())?;
                let n = samples(width, height)?;
                *left = left.checked_sub(n).ok_or_else(large)?;
                let bytes = input.bytes().map_err(|_| invalid())?;
                if bytes.len() != n {
                    return Err(invalid());
                }
                let picture = BrushPicture {
                    width,
                    height,
                    coverage: Arc::from(bytes),
                    rgb: None,
                };
                let hash = picture.hash();
                Ok((
                    hash,
                    Self::Map(crate::material_props::paper(&hash).unwrap_or(picture)),
                ))
            }
            _ => Err(invalid()),
        }
    }
}
