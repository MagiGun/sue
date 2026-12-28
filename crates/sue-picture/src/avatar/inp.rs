//! Export a layered avatar as an Inochi2D 0.8 puppet.
//!
//! The container follows <https://docs.inochi2d.com/en/latest/spec/inp/>.
//! Field names and array dimensions target the v0.8.2 reference reader.
//! Optional vendor sections hold Session 0.8 tracking and animation controls.

use super::model::{Binding, Form, Parameter, Part, Puppet};
use std::collections::BTreeSet;

mod clips;
mod rig;
mod session;
mod tracking;
use session::Session;
pub use session::{Options, Textures};

#[cfg(test)]
mod tests;

const HEADER: &[u8; 8] = b"TRNSRTS\0";
const PNG: u8 = 0;

/// Encode a self-contained INP, including meshes, exposure controls,
/// textures and Session's initial tracking assignments.
///
/// # Errors
/// A malformed control, mesh, mask, texture or keyform, or a payload that
/// cannot fit in an INP length field.
pub fn encode(puppet: &Puppet) -> Result<Vec<u8>, String> {
    write(puppet, None, None, None)
}

/// Encode the studio's rig and settings for Inochi Session. The thumbnail
/// always represents the neutral pose, including while editing an expression.
///
/// # Errors
/// Invalid artwork, bindings or rig settings prevent export.
pub fn session(
    studio: &super::Studio,
    rig: &super::Rig,
    options: Options,
) -> Result<Vec<u8>, String> {
    if !rig.valid() {
        return Err(tr!("avatar-inp-json"));
    }
    let size = studio.fitted(256);
    let mut bytes = studio.render(super::Pose::default(), size)?;
    let icon = premultiplied(size, &mut bytes)?;
    write(
        &studio.puppet,
        Some(&icon),
        Some(Session { rig, options }),
        Some(&studio.textures),
    )
}

fn write(
    puppet: &Puppet,
    thumbnail: Option<&[u8]>,
    performance: Option<Session<'_>>,
    raw: Option<&[super::skin::Texture]>,
) -> Result<Vec<u8>, String> {
    validate(puppet)?;
    let mut out = HEADER.to_vec();
    // Backfill the JSON byte count. A separate copy of the entire model
    // would be expensive for drawings with many deformation keyforms.
    let at = out.len();
    out.extend_from_slice(&[0; 4]);
    let icon_index = if thumbnail.is_some() {
        puppet.parts.len() as u32
    } else {
        u32::MAX
    };
    rig::write(&mut out, puppet, icon_index, performance).map_err(|_| tr!("avatar-inp-json"))?;
    let length = size(out.len() - at - 4)?;
    out[at..at + 4].copy_from_slice(&length);

    out.extend_from_slice(b"TEX_SECT");
    out.extend_from_slice(&size(
        puppet.parts.len() + usize::from(thumbnail.is_some()),
    )?);
    // The editor already has decoded crops. Convert directly into one
    // reusable, premultiplied working buffer and compress only once.
    let mut scratch = Vec::new();
    for (index, part) in puppet.parts.iter().enumerate() {
        let png = if let Some(image) = raw.and_then(|images| images.get(index)) {
            performance
                .map(|s| s.options)
                .unwrap_or_default()
                .png(image, &mut scratch)
        } else {
            texture(part)
        }
        .map_err(|_| tr!("avatar-inp-texture", name = part.name))?;
        write_texture(&mut out, &png)?;
    }
    if let Some(icon) = thumbnail {
        write_texture(&mut out, icon)?;
    }
    if !puppet.parameters.is_empty() {
        let payload = tracking::bindings(puppet).map_err(|_| tr!("avatar-inp-json"))?;
        out.extend_from_slice(b"EXT_SECT");
        out.extend_from_slice(&size(1 + usize::from(performance.is_some()))?);
        write_vendor(&mut out, tracking::KEY, &payload)?;
        if let Some(session) = performance {
            let events = clips::controls(session).map_err(|_| tr!("avatar-inp-json"))?;
            write_vendor(&mut out, clips::KEY, &events)?;
        }
    }
    Ok(out)
}

fn write_vendor(out: &mut Vec<u8>, key: &[u8], bytes: &[u8]) -> Result<(), String> {
    for data in [key, bytes] {
        out.extend_from_slice(&size(data.len())?);
        out.extend_from_slice(data);
    }
    Ok(())
}

fn write_texture(out: &mut Vec<u8>, png: &[u8]) -> Result<(), String> {
    // Texture payload length counts the PNG only, excluding its tag.
    out.extend_from_slice(&size(png.len())?);
    out.push(PNG);
    out.extend_from_slice(png);
    Ok(())
}

fn size(len: usize) -> Result<[u8; 4], String> {
    u32::try_from(len)
        .map(u32::to_be_bytes)
        .map_err(|_| tr!("avatar-inp-size"))
}

// The 0.8 reader passes the decoded PNG directly to the GPU. Its normal
// blend uses ONE, ONE_MINUS_SRC_ALPHA. Match the 8-bit premultiplication
// used in the reference editor, keeping layer opacity out of the image.
fn texture(part: &Part) -> Result<Vec<u8>, String> {
    let mut tile = sue_io::decode_png(&part.png)?.tile;
    let (width, height) = (tile.width(), tile.height());
    let pixels = tile
        .bytes_mut()
        .ok_or_else(|| tr!("avatar-inp-texture", name = part.name))?;
    premultiplied([width, height], pixels)
}

fn premultiplied([width, height]: [u32; 2], pixels: &mut [u8]) -> Result<Vec<u8>, String> {
    for pixel in pixels.as_chunks_mut::<4>().0 {
        let alpha = u16::from(pixel[3]);
        for value in &mut pixel[..3] {
            *value = (u16::from(*value) * alpha / 255) as u8;
        }
    }
    sue_io::encode_png_rgba(width, height, pixels)
}

// The root owns ID 1. Controls come next so their IDs stay stable when
// the artist adds or removes a layer. 0xffffffff means no reference.
fn control_id(index: usize) -> u32 {
    2 + index as u32
}

fn node_id(puppet: &Puppet, index: usize) -> u32 {
    control_id(puppet.parameters.len() + index)
}

fn validate(puppet: &Puppet) -> Result<(), String> {
    if puppet.size.contains(&0) || puppet.parts.is_empty() {
        return Err(tr!("avatar-inp-empty"));
    }
    if puppet.parameters.len().saturating_add(puppet.parts.len()) > (u32::MAX - 2) as usize {
        return Err(tr!("avatar-inp-size"));
    }
    let mut names = BTreeSet::new();
    for parameter in &puppet.parameters {
        if parameter.id.trim().is_empty()
            || !names.insert(parameter.id.as_str())
            || !valid_axis(parameter)
        {
            return Err(tr!("avatar-inp-parameter", name = parameter.name));
        }
    }
    for (index, part) in puppet.parts.iter().enumerate() {
        if !valid_mesh(part) {
            return Err(tr!("avatar-inp-mesh", name = part.name));
        }
        if part
            .clip_to
            .is_some_and(|source| source >= index || puppet.parts[source].clip_to.is_some())
        {
            return Err(tr!("avatar-inp-mask", name = part.name));
        }
        let mut controls = BTreeSet::new();
        for binding in &part.bindings {
            if !controls.insert(binding.parameter)
                || !puppet
                    .parameters
                    .get(binding.parameter)
                    .is_some_and(|parameter| {
                        parameter.axis.len() == binding.forms.len()
                            && binding.forms.iter().all(|form| valid_form(form, part))
                    })
            {
                return Err(tr!("avatar-inp-form", name = part.name));
            }
        }
    }
    Ok(())
}

fn valid_axis(parameter: &Parameter) -> bool {
    let [min, .., max] = parameter.axis.as_slice() else {
        return false;
    };
    let span = *max - *min;
    if !span.is_finite() || span <= 0.0 || !(*min..=*max).contains(&parameter.default) {
        return false;
    }
    // The reader interpolates in normalized f32 space. Even distinct
    // source stops must not collapse to a zero-width interval there.
    parameter
        .axis
        .windows(2)
        .all(|pair| (pair[0] - *min) / span < (pair[1] - *min) / span)
}

fn valid_mesh(part: &Part) -> bool {
    let count = part.vertices.len();
    (3..=usize::from(u16::MAX) + 1).contains(&count)
        && (0.0..=1.0).contains(&part.opacity)
        && part.vertices.iter().flatten().all(|v| v.is_finite())
        && part.uvs.len() == count
        && part.uvs.iter().flatten().all(|v| (0.0..=1.0).contains(v))
        && !part.triangles.is_empty()
        && part.triangles.len() <= i32::MAX as usize / 3
        && part
            .triangles
            .iter()
            .all(|&[a, b, c]| a != b && b != c && c != a && usize::from(a.max(b).max(c)) < count)
}

fn valid_form(form: &Form, part: &Part) -> bool {
    (0.0..=1.0).contains(&form.opacity)
        && (form.deltas.is_empty() || form.deltas.len() == part.vertices.len())
        && form.deltas.iter().flatten().all(|v| v.is_finite())
}
