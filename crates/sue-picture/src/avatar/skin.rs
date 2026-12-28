//! CPU rendering for avatar previews and still exports.

use super::{
    Channel, Pose,
    model::{Part, Puppet},
};
use std::sync::OnceLock;

mod raster;
#[cfg(test)]
mod tests;

/// Decoded texture for one part, in the same order as the puppet's parts.
pub struct Texture {
    /// Width and height of the cropped image.
    pub size: [u32; 2],
    /// Straight-alpha RGBA, top row first.
    pub rgba: Vec<u8>,
    // A mesh rebind never changes its pixels. New art gets a new texture.
    half: OnceLock<Option<Box<Texture>>>,
}

impl Texture {
    pub(super) fn new(size: [u32; 2], rgba: Vec<u8>) -> Self {
        Self {
            size,
            rgba,
            half: OnceLock::new(),
        }
    }

    pub(super) fn buffer_bytes(&self) -> usize {
        self.rgba.capacity()
            + self
                .half
                .get()
                .and_then(Option::as_deref)
                .map_or(0, |next| std::mem::size_of::<Self>() + next.buffer_bytes())
    }

    // Only the levels needed by visible parts of a reduced render exist.
    // Even a one-row strip needs fewer additional texels than its source.
    fn smaller(&self) -> Result<&Self, String> {
        self.half
            .get_or_init(|| self.reduce().map(Box::new))
            .as_deref()
            .ok_or_else(|| tr!("avatar-skin-memory"))
    }

    fn reduce(&self) -> Option<Self> {
        let [w, h] = self.size.map(|v| v as usize);
        if self.size == [1, 1]
            || w == 0
            || h == 0
            || w.checked_mul(h)?.checked_mul(4)? != self.rgba.len()
        {
            return None;
        }
        let size = self.size.map(|n| (n / 2).max(1));
        let [width, height] = size.map(|v| v as usize);
        let mut rgba = Vec::new();
        rgba.try_reserve_exact(width * height * 4).ok()?;
        let source = self.rgba.as_chunks::<4>().0;
        // Exact area weights for a floor-halved axis. With 2m+1 source
        // texels, output i starts at 2i + i/m and ends at 2i + 2 + (i+1)/m.
        // Share the extra texel across the whole image, preserving its UVs.
        let weights = |n: usize, i: usize| -> [u64; 3] {
            if n == 1 {
                [1, 0, 0]
            } else if n.is_multiple_of(2) {
                [1, 1, 0]
            } else {
                [(n / 2 - i) as u64, (n / 2) as u64, (i + 1) as u64]
            }
        };
        let area = weights(w, 0).iter().sum::<u64>() * weights(h, 0).iter().sum::<u64>();
        for y in 0..height {
            let wy = weights(h, y);
            for x in 0..width {
                let wx = weights(w, x);
                let mut rgb = [0u64; 3];
                let mut alpha = 0;
                for (dy, sy) in wy.into_iter().enumerate() {
                    if sy == 0 {
                        break;
                    }
                    let start = (2 * y + dy) * w + 2 * x;
                    for (dx, sx) in wx.into_iter().enumerate() {
                        if sx == 0 {
                            break;
                        }
                        let [r, g, b, a] = source[start + dx];
                        let weight = sx * sy * u64::from(a);
                        alpha += weight;
                        rgb[0] += weight * u64::from(r);
                        rgb[1] += weight * u64::from(g);
                        rgb[2] += weight * u64::from(b);
                    }
                }
                let a = ((alpha + area / 2) / area) as u8;
                if a == 0 {
                    rgba.extend([0; 4]);
                } else {
                    rgba.extend(rgb.map(|n| ((n + alpha / 2) / alpha) as u8));
                    rgba.push(a);
                }
            }
        }
        Some(Self::new(size, rgba))
    }
}

/// Apply the rig in picture coordinates. Deltas add and opacity factors multiply.
/// A malformed binding hides its part and leaves its original vertices in place.
#[must_use]
pub fn pose_part(part: &Part, pose: Pose) -> (Vec<[f32; 2]>, f32) {
    evaluate(part, pose).unwrap_or_else(|| (part.vertices.clone(), 0.))
}

fn evaluate(part: &Part, pose: Pose) -> Option<(Vec<[f32; 2]>, f32)> {
    let mut opacity = part.opacity;
    if !(0.0..=1.0).contains(&opacity) {
        return None;
    }
    let mut vertices = part.vertices.clone();
    let mut bound = [false; Channel::ALL.len()];
    for binding in &part.bindings {
        let channel = *Channel::ALL.get(binding.parameter)?;
        let axis = channel.axis();
        if bound[binding.parameter]
            || binding.forms.len() != axis.len()
            || binding.forms.iter().any(|form| {
                !(0.0..=1.0).contains(&form.opacity)
                    || (!form.deltas.is_empty() && form.deltas.len() != vertices.len())
            })
        {
            return None;
        }
        bound[binding.parameter] = true;
        let value = pose.get(channel);
        let hi = axis
            .partition_point(|&v| v < value)
            .clamp(1, axis.len() - 1);
        let lo = hi - 1;
        let t = (value - axis[lo]) / (axis[hi] - axis[lo]);
        let a = &binding.forms[lo];
        let b = &binding.forms[hi];
        opacity *= a.opacity * (1. - t) + b.opacity * t;
        for (form, weight) in [(a, 1. - t), (b, t)] {
            if weight == 0. || form.deltas.is_empty() {
                continue;
            }
            for (p, delta) in vertices.iter_mut().zip(&form.deltas) {
                p[0] += delta[0] * weight;
                p[1] += delta[1] * weight;
            }
        }
    }
    vertices
        .iter()
        .flatten()
        .all(|v| v.is_finite())
        .then_some((vertices, opacity))
}

#[derive(Clone, Copy)]
enum Mask {
    None,
    Store(usize),
    Read(usize),
}

// Assign storage only to referenced bases. Once the last child is painted,
// another base in this strip may reuse that slot, even for interleaved groups.
fn masks(parts: &[Part]) -> Option<(Vec<Mask>, usize)> {
    let mut last = vec![0; parts.len()];
    for (i, part) in parts.iter().enumerate() {
        if let Some(base) = part.clip_to {
            if base >= i || parts[base].clip_to.is_some() {
                return None;
            }
            last[base] = i;
        }
    }
    let mut count = 0;
    let mut free = Vec::new();
    let mut masks = vec![Mask::None; parts.len()];
    for (i, part) in parts.iter().enumerate() {
        if let Some(base) = part.clip_to {
            let Mask::Store(slot) = masks[base] else {
                return None;
            };
            masks[i] = Mask::Read(slot);
            if last[base] == i {
                free.push(slot);
            }
        } else if last[i] > i {
            let slot = free.pop().unwrap_or_else(|| {
                count += 1;
                count - 1
            });
            masks[i] = Mask::Store(slot);
        }
    }
    Some((masks, count))
}

/// Draw the complete picture in back-to-front order into straight-alpha RGBA.
///
/// # Errors
/// Rejects an empty or oversized output, missing or malformed textures, bad
/// meshes or bindings and references to a missing, later or clipped base.
pub fn render(
    puppet: &Puppet,
    textures: &[Texture],
    pose: Pose,
    size: [u32; 2],
) -> Result<Vec<u8>, String> {
    let [width, height] = size.map(|v| v as usize);
    let pixels = width
        .checked_mul(height)
        .filter(|n| (1..=16 * 1024 * 1024).contains(n));
    let Some(pixels) = pixels.filter(|_| !puppet.size.contains(&0)) else {
        return Err(tr!("avatar-skin-size"));
    };
    if puppet.parts.len() != textures.len() {
        return Err(tr!("avatar-skin-texture"));
    }
    // Validate all byte lengths and the aggregate texture budget before
    // allocating a cache for any part, including on malformed input.
    let mut budget = super::build::MAX_CROPS;
    for texture in textures {
        let [w, h] = texture.size.map(u64::from);
        let area = w * h;
        if area == 0 || area > budget || area * 4 != texture.rgba.len() as u64 {
            return Err(tr!("avatar-skin-texture"));
        }
        budget -= area;
    }
    let (masks, count) = masks(&puppet.parts).ok_or_else(|| tr!("avatar-skin-clip"))?;
    let scale = [
        f64::from(size[0]) / f64::from(puppet.size[0]),
        f64::from(size[1]) / f64::from(puppet.size[1]),
    ];
    let mut meshes = Vec::with_capacity(puppet.parts.len());
    for (part, texture) in puppet.parts.iter().zip(textures) {
        meshes.push(raster::Mesh::new(part, texture, pose, scale)?);
    }
    // Keep at most 8 MiB of float color and mask storage, regardless of how
    // many masks are live or how large the final PNG is. Prefer whole rows.
    let capacity = (2 * 1024 * 1024 / (4 + count)).clamp(1, pixels);
    let band = if capacity < width {
        capacity
    } else {
        capacity / width * width
    };
    let mut color = vec![[0.; 4]; band];
    let mut alpha = vec![0.; band * count];
    let mut rgba = Vec::new();
    rgba.try_reserve_exact(pixels * 4)
        .map_err(|_| tr!("avatar-skin-memory"))?;
    rgba.resize(pixels * 4, 0);
    for (i, dst) in rgba.chunks_mut(band * 4).enumerate() {
        let buf = &mut color[..dst.len() / 4];
        buf.fill([0.; 4]);
        for (mesh, &mask) in meshes.iter().zip(&masks) {
            let coverage = match mask {
                Mask::None => raster::Coverage::Plain,
                Mask::Store(slot) => {
                    let base = &mut alpha[slot * band..slot * band + buf.len()];
                    base.fill(0.);
                    raster::Coverage::Store(base)
                }
                Mask::Read(slot) => {
                    raster::Coverage::Read(&alpha[slot * band..slot * band + buf.len()])
                }
            };
            mesh.draw(width, i * band, buf, coverage);
        }
        raster::finish(buf, dst);
    }
    Ok(rgba)
}
