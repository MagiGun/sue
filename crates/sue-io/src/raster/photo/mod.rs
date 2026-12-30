//! Metadata shared by the flat raster codecs. Import transforms happen
//! once, before the tile enters an arena or is used as a material.

mod icc;
pub(crate) use icc::{Managed, ToSrgb};
mod tags;

#[cfg(test)]
mod tests;

pub(super) use tags::{jpeg, png, tiff, webp};

use sue_core::{Entity, PixelFormat, Value};
use sue_model::picture;

use super::{DecodedRaster, RasterInfo};
use crate::meta;

/// Facts that travel with an imported image, separate from its pixels.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct PhotoInfo {
    /// Pixels per inch along the displayed horizontal axis, when known.
    pub dpi: Option<f64>,
    /// Original ICC bytes of a photo converted to sRGB. Never an output tag.
    pub source_icc: Option<Vec<u8>>,
    /// A broken or unsupported profile was present, or a CMYK file had
    /// none. Colors may differ.
    pub icc_ignored: bool,
    /// The profile and the exact inks of a CMYK file.
    pub inks: Option<crate::press::FileInks>,
}

impl PhotoInfo {
    /// Attach the source information to a newly constructed image or layer.
    pub fn attach(self, entity: &mut Entity) {
        if let Some(dpi) = self.dpi {
            entity.properties_mut().set(picture::DPI, dpi);
        }
        if let Some(profile) = self.source_icc {
            entity
                .properties_mut()
                .set(picture::SOURCE_ICC, Value::Bytes(profile));
        }
        if self.icc_ignored {
            entity.set_meta(meta::ICC_IGNORED, "true");
        }
    }

    /// Move photo facts out of a format handler's temporary import bundle
    /// before turning its flat image into an editable canvas.
    pub fn take_from_import(entity: &mut Entity) -> Self {
        Self {
            dpi: entity
                .properties_mut()
                .remove(picture::DPI)
                .and_then(|v| v.as_f64()),
            source_icc: match entity.properties_mut().remove(picture::SOURCE_ICC) {
                Some(Value::Bytes(bytes)) => Some(bytes),
                _ => None,
            },
            icc_ignored: entity.remove_meta(meta::ICC_IGNORED).is_some(),
            inks: None,
        }
    }
}

/// Only the primary image. No embedded thumbnail, location, camera ID or
/// other private EXIF fields are imported into the document.
#[derive(Default)]
pub(super) struct Metadata {
    orientation: u16,
    density: [Option<f64>; 2],
    // None = absent. Some(Err) = present, but unsafe to use.
    profile: Option<Result<Vec<u8>, ()>>,
}

impl Metadata {
    /// The colors went through the file's profile already, or could not.
    pub(super) fn converted(&mut self, done: bool) {
        self.profile = (!done).then_some(Err(()));
    }

    pub(super) fn finish<S: Managed>(
        self,
        width: usize,
        height: usize,
        mut pixels: Vec<S>,
        color_model: &'static str,
        bits_per_sample: u32,
    ) -> Result<DecodedRaster, String> {
        if width == 0
            || height == 0
            || width.checked_mul(height).and_then(|n| n.checked_mul(4)) != Some(pixels.len())
        {
            return Err("invalid photo dimensions".into());
        }
        let mut photo = PhotoInfo::default();
        if let Some(profile) = self.profile {
            if let Ok(bytes) = profile
                && matches!(color_model, "RGB" | "RGB + alpha")
                && let Some(to_srgb) = ToSrgb::<S>::new(&bytes)
            {
                to_srgb.apply(&mut pixels)?;
                photo.source_icc = Some(bytes);
            } else {
                photo.icc_ignored = true;
            }
        }
        orient(&mut pixels, width, height, self.orientation)?;
        let rotated = (5..=8).contains(&self.orientation);
        let (width, height) = if rotated {
            (height, width)
        } else {
            (width, height)
        };
        // Sue stores one print resolution. Prefer the displayed X axis.
        photo.dpi = self.density[usize::from(rotated)].or(self.density[usize::from(!rotated)]);
        let width = u32::try_from(width).map_err(|_| "the image is too wide")?;
        let height = u32::try_from(height).map_err(|_| "the image is too tall")?;
        let tile = S::raster(width, height, PixelFormat::Rgba8, pixels)
            .map_err(|error| error.to_string())?;
        Ok(DecodedRaster {
            tile,
            info: RasterInfo {
                width,
                height,
                color_model,
                bits_per_sample,
            },
            photo,
        })
    }
}

/// Apply all eight EXIF orientations to straight RGBA, moving all four
/// samples together. A quarter turn of a large phone photo needs only a
/// visited bit per pixel, not a second full-sized raster.
fn orient<S: Copy>(
    samples: &mut [S],
    width: usize,
    height: usize,
    orientation: u16,
) -> Result<(), String> {
    let (pixels, _) = samples.as_chunks_mut::<4>();
    match orientation {
        2 => pixels.chunks_exact_mut(width).for_each(<[_]>::reverse),
        3 => pixels.reverse(),
        4 => {
            pixels.reverse();
            pixels.chunks_exact_mut(width).for_each(<[_]>::reverse);
        }
        5..=8 => {
            let count = pixels.len().div_ceil(8);
            let mut seen = Vec::new();
            seen.try_reserve_exact(count)
                .map_err(|_| "not enough memory to orient the photo")?;
            seen.resize(count, 0u8);
            for start in 0..pixels.len() {
                if seen[start / 8] & (1 << (start % 8)) != 0 {
                    continue;
                }
                let mut at = start;
                let mut carried = pixels[start];
                loop {
                    seen[at / 8] |= 1 << (at % 8);
                    let (x, y) = (at % width, at / width);
                    let row = if orientation >= 7 { width - 1 - x } else { x };
                    let col = if matches!(orientation, 6 | 7) {
                        height - 1 - y
                    } else {
                        y
                    };
                    at = row * height + col;
                    std::mem::swap(&mut carried, &mut pixels[at]);
                    if at == start {
                        break;
                    }
                }
            }
        }
        _ => {}
    }
    Ok(())
}
