//! Editable source artwork for Live2D Cubism's PSD importer.
//!
//! Use the original picture geometry, before rigging. A neutral keyform
//! can move vertices in Sue, but must never reshape the source drawing.
//! <https://docs.live2d.com/en/cubism-editor-manual/precautions-for-psd-data/>

/// Timing and expression data for existing models with standard controls.
pub mod motion;

use super::model::{Part, Puppet};
use std::collections::BTreeSet;
use sue_io::psd::{self, PSD_MAX_SIDE, PixelBudget, Psd, PsdLayer};
use sue_model::BlendMode;

#[cfg(test)]
mod tests;

/// Write a classic 8-bit RGB PSD with one raster layer per part, plus
/// hidden source art where applying a clipping mask would lose pixels.
/// Cubism creates its own ArtMeshes and the artist rigs them there.
///
/// # Errors
/// For an invalid texture, placement, neutral exposure or clipping
/// relationship, or a document that exceeds the PSD limits.
pub fn encode(puppet: &Puppet) -> Result<Vec<u8>, String> {
    let [width, height] = puppet.size;
    if width == 0 || height == 0 || puppet.parts.is_empty() {
        return Err(tr!("avatar-cubism-empty"));
    }
    if width.max(height) > PSD_MAX_SIDE || puppet.parts.len() > i16::MAX as usize {
        return Err(tr!("avatar-cubism-size"));
    }
    let mut budget = PixelBudget::default();
    let length = reserve(&mut budget, width, height)?;
    let (names, mut used) = layer_names(puppet);
    let mut layers = Vec::with_capacity(names.len());
    // Hidden source copies shift PSD indices. Keep references in the
    // original part space, including non-adjacent masks.
    let mut indices = Vec::with_capacity(names.len());
    for (index, (part, name)) in puppet.parts.iter().zip(names).enumerate() {
        let base = match part.clip_to {
            None => None,
            Some(i) if i < index && puppet.parts[i].clip_to.is_none() => Some(&layers[indices[i]]),
            Some(_) => return Err(tr!("avatar-cubism-clip", name = part.name)),
        };
        let (layer, mut full) = source(puppet, part, &name, base, &mut budget)?;
        if let Some(raw) = &mut full {
            // A stable suffix identifies these copies on PSD reimport.
            raw.name = unique(&format!("{name} [full]"), &mut used);
        }
        indices.push(layers.len());
        layers.push(layer);
        layers.extend(full);
    }
    if layers.len() > i16::MAX as usize {
        return Err(tr!("avatar-cubism-size"));
    }
    // Allocate the single canvas only after releasing the PNG decoders.
    let mut merged = vec![0; length];
    for layer in layers.iter().filter(|layer| layer.visible) {
        composite(&mut merged, puppet.size, layer);
    }
    let doc = Psd {
        width,
        height,
        layers,
        merged,
        ..Psd::default()
    };
    psd::encode_psd(&doc, false).map_err(|error| tr!("avatar-cubism-write", error = error))
}

fn reserve(budget: &mut PixelBudget, width: u32, height: u32) -> Result<usize, String> {
    budget
        .reserve(width, height, 4)
        .map_err(|_| tr!("avatar-cubism-size"))
}

fn layer_names(puppet: &Puppet) -> (Vec<String>, BTreeSet<String>) {
    let mut names: Vec<String> = puppet
        .parts
        .iter()
        .enumerate()
        .map(|(index, part)| {
            let clean = part.name.replace(char::is_control, " ");
            if clean.trim().is_empty() {
                tr!("layer-number", number = index + 1)
            } else {
                clean.trim().to_owned()
            }
        })
        .collect();
    // Reserve even the names that occur later, so "Eye", "Eye", "Eye (2)"
    // keeps the artist's own "Eye (2)" intact.
    let mut used = names.iter().map(|name| name.to_lowercase()).collect();
    let mut seen = BTreeSet::new();
    for name in &mut names {
        if !seen.insert(name.to_lowercase()) {
            *name = unique(name, &mut used);
        }
    }
    (names, used)
}

fn unique(name: &str, used: &mut BTreeSet<String>) -> String {
    let mut candidate = name.to_owned();
    let mut count = 2;
    while !used.insert(candidate.to_lowercase()) {
        candidate = format!("{name} ({count})");
        count += 1;
    }
    candidate
}

// Hidden layers import too. Keep the authored opacity on a closed lid
// or a replacement mouth so turning it on makes it immediately usable.
fn exposure(puppet: &Puppet, part: &Part) -> Option<(bool, u8)> {
    let mut opacity = part.opacity;
    if !(0.0..=1.0).contains(&opacity) {
        return None;
    }
    let mut seen = BTreeSet::new();
    for binding in &part.bindings {
        let control = puppet.parameters.get(binding.parameter)?;
        if !seen.insert(binding.parameter) || binding.forms.len() != control.axis.len() {
            return None;
        }
        let stop = control
            .axis
            .iter()
            .position(|&value| value == control.default)?;
        let factor = binding.forms.get(stop)?.opacity;
        if !(0.0..=1.0).contains(&factor) {
            return None;
        }
        opacity *= factor;
    }
    let neutral = (opacity * 255.0).round() as u8;
    Some(if neutral == 0 {
        (false, (part.opacity * 255.0).round() as u8)
    } else {
        (true, neutral)
    })
}

// The cropped image is exactly one texture wide and high. Recover its
// upper left from the undeformed grid, even when the first vertex is
// not its top left. Do not silently rescale an incompatible grid.
fn origin(part: &Part, width: u32, height: u32) -> Option<[i32; 2]> {
    if part.vertices.is_empty() || part.vertices.len() != part.uvs.len() {
        return None;
    }
    let mut origin = [0; 2];
    for (axis, extent) in [width, height].into_iter().enumerate() {
        for (index, (vertex, uv)) in part.vertices.iter().zip(&part.uvs).enumerate() {
            if !(0.0..=1.0).contains(&uv[axis]) {
                return None;
            }
            let start = (vertex[axis] - uv[axis] * extent as f32).round();
            if !start.is_finite()
                || f64::from(start) < f64::from(i32::MIN)
                || f64::from(start) + f64::from(extent) > f64::from(i32::MAX)
            {
                return None;
            }
            if index == 0 {
                origin[axis] = start as i32;
            } else if start as i32 != origin[axis] {
                return None;
            }
        }
    }
    Some(origin)
}

// Charge the decoded plane before asking a PNG decoder to allocate it.
fn dimensions(png: &[u8]) -> Option<[u32; 2]> {
    let header = png.strip_prefix(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR")?;
    let width = u32::from_be_bytes(header.get(..4)?.try_into().ok()?);
    let height = u32::from_be_bytes(header.get(4..8)?.try_into().ok()?);
    (width > 0 && height > 0).then_some([width, height])
}

fn source(
    puppet: &Puppet,
    part: &Part,
    name: &str,
    base: Option<&PsdLayer>,
    budget: &mut PixelBudget,
) -> Result<(PsdLayer, Option<PsdLayer>), String> {
    let texture_error = || tr!("avatar-cubism-texture", name = name);
    let [width, height] = dimensions(&part.png).ok_or_else(texture_error)?;
    if width.max(height) > PSD_MAX_SIDE {
        return Err(tr!("avatar-cubism-size"));
    }
    let length = reserve(budget, width, height)?;
    let [left, top] =
        origin(part, width, height).ok_or_else(|| tr!("avatar-cubism-position", name = name))?;
    let (visible, opacity) =
        exposure(puppet, part).ok_or_else(|| tr!("avatar-cubism-opacity", name = name))?;
    let tile = sue_io::decode_png(&part.png)
        .map_err(|_| texture_error())?
        .tile;
    let pixels = tile
        .bytes()
        .filter(|data| data.len() == length && tile.width() == width && tile.height() == height)
        .ok_or_else(texture_error)?;
    let mut layer = PsdLayer::pixels(name, left, top, width, height, pixels.to_vec());
    layer.visible = visible;
    layer.opacity = opacity;
    let mut full = None;
    if let Some(base) = base {
        let (changed, nonempty) = apply_clip(&mut layer, base);
        if !nonempty {
            // Avoid a completely empty ArtMesh. Keep the original drawing
            // hidden for artists to move into the aperture later.
            layer.pixels.copy_from_slice(pixels);
            layer.visible = false;
            layer.opacity = opacity;
        } else if changed {
            reserve(budget, width, height)?;
            let mut raw = PsdLayer::pixels(name, left, top, width, height, pixels.to_vec());
            raw.visible = false;
            raw.opacity = opacity;
            full = Some(raw);
        }
    }
    Ok((layer, full))
}

fn product(a: u8, b: u8) -> u8 {
    ((u16::from(a) * u16::from(b) + 127) / 255) as u8
}

// Live2D asks for applied masks. A Photoshop clip flag would also
// target the wrong object if another drawing intervened. Multiply only
// coverage, never the unassociated RGB, and leave opacity editable.
fn apply_clip(layer: &mut PsdLayer, base: &PsdLayer) -> (bool, bool) {
    let dx = i64::from(layer.left) - i64::from(base.left);
    let dy = i64::from(layer.top) - i64::from(base.top);
    let mut changed = false;
    let mut nonempty = false;
    for (y, row) in layer
        .pixels
        .chunks_exact_mut(layer.width as usize * 4)
        .enumerate()
    {
        let by = dy + y as i64;
        for (x, pixel) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            if pixel[3] == 0 {
                continue;
            }
            let bx = dx + x as i64;
            let mask = if (0..i64::from(base.width)).contains(&bx)
                && (0..i64::from(base.height)).contains(&by)
            {
                base.pixels[(by as usize * base.width as usize + bx as usize) * 4 + 3]
            } else {
                0
            };
            let alpha = product(pixel[3], mask);
            changed |= alpha != pixel[3];
            nonempty |= alpha != 0;
            pixel[3] = alpha;
        }
    }
    layer.visible &= base.visible;
    let opacity = product(layer.opacity, base.opacity);
    changed |= opacity != layer.opacity;
    layer.opacity = opacity;
    (changed, nonempty && opacity != 0)
}

// Make the compatibility composite from the same quantized layer
// values that a reader sees. Off-canvas art remains in the layer planes.
fn composite(canvas: &mut [u8], [width, height]: [u32; 2], layer: &PsdLayer) {
    let left = i64::from(layer.left);
    let top = i64::from(layer.top);
    let x0 = left.max(0);
    let x1 = (left + i64::from(layer.width)).min(i64::from(width));
    if x1 <= x0 {
        return;
    }
    let count = (x1 - x0) as usize * 4;
    let unit = |value: u8| f32::from(value) / 255.0;
    let opacity = unit(layer.opacity);
    for y in top.max(0)..(top + i64::from(layer.height)).min(i64::from(height)) {
        let src = ((y - top) * i64::from(layer.width) + x0 - left) as usize * 4;
        let dst = (y * i64::from(width) + x0) as usize * 4;
        let source = layer.pixels[src..src + count].as_chunks::<4>().0;
        let target = canvas[dst..dst + count].as_chunks_mut::<4>().0;
        for (pixel, out) in source.iter().zip(target) {
            if pixel[3] == 0 {
                continue;
            }
            if pixel[3] == 255 && layer.opacity == 255 {
                *out = *pixel;
                continue;
            }
            let mut color = pixel.map(unit);
            color[3] *= opacity;
            *out = BlendMode::Normal
                .composite(out.map(unit), color)
                .map(|value| (value * 255.0).round() as u8);
        }
    }
}
