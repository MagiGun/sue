//! ICC press profiles. A proof uses the same separation that goes to
//! paper, followed by the press's own transform back to screen sRGB.
//! Images and documents keep their original RGB data.

use std::sync::Arc;

use moxcms::{
    BarycentricWeightScale, ColorProfile, DataColorSpace, Layout, LutWarehouse, ParsingOptions,
    ProfileClass, RenderingIntent, Transform8BitExecutor, TransformExecutor, TransformF32Executor,
    TransformOptions,
};
use sue_core::Depth;

mod opening;
mod separation;

pub use opening::FileInks;
pub(crate) use opening::Opening;
pub(crate) use separation::on_white;
pub use separation::{BLACK, ExactColor, Inks, Plate, Separation};

/// Limit the file read at the picker as well as the ICC tables parsed.
pub const MAX_PROFILE_BYTES: usize = 16 * 1024 * 1024;

/// Why an ICC press profile or an image could not be used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PressError {
    /// The file exceeds [`MAX_PROFILE_BYTES`].
    TooLarge,
    /// An invalid or incomplete ICC file.
    Invalid,
    /// The profile describes a different device or color space.
    NotPress,
    /// No usable pair of separation and proof tables.
    Unsupported,
    /// A buffer has the wrong shape or the conversion failed.
    Pixels,
}

/// One CMYK output profile and its compiled transforms, for 8 and for 16
/// bits. Clones share them and the original bytes to embed in a file.
#[derive(Clone)]
pub struct PressProfile {
    bytes: Arc<[u8]>,
    separate: Arc<Transform8BitExecutor>,
    preview: Arc<Transform8BitExecutor>,
    separate_fine: Arc<TransformF32Executor>,
    preview_fine: Arc<TransformF32Executor>,
    /// Paper's share of a pure gray, black to white: the rest is black ink.
    gray: Arc<Vec<f32>>,
    relative: bool,
}

/// A depth a press converts at.
pub trait PressDepth: Depth {
    /// Whole pixels, RGB `to_inks` or inks to RGB.
    #[doc(hidden)]
    fn convert(press: &PressProfile, to_inks: bool, from: &[Self], to: &mut [Self]) -> bool;
}

impl PressDepth for u8 {
    fn convert(press: &PressProfile, to_inks: bool, from: &[Self], to: &mut [Self]) -> bool {
        let transform = if to_inks {
            &press.separate
        } else {
            &press.preview
        };
        transform.transform(from, to).is_ok()
    }
}

impl PressDepth for u16 {
    /// In floats: the 16-bit transforms of moxcms 0.8 keep 8 bits of a
    /// sample with one set of weights and none with the other.
    fn convert(press: &PressProfile, to_inks: bool, from: &[Self], to: &mut [Self]) -> bool {
        const STRIP: usize = 1024;
        let (transform, channels): (&dyn TransformExecutor<f32>, _) = if to_inks {
            (&*press.separate_fine, [3, 4])
        } else {
            (&*press.preview_fine, [4, 3])
        };
        let mut source = [0.0_f32; STRIP * 4];
        let mut made = [0.0_f32; STRIP * 4];
        from.chunks(STRIP * channels[0])
            .zip(to.chunks_mut(STRIP * channels[1]))
            .all(|(from, to)| {
                let source = &mut source[..from.len()];
                let made = &mut made[..to.len()];
                for (value, sample) in source.iter_mut().zip(from) {
                    *value = sample.unit();
                }
                let done = transform.transform(source, made).is_ok();
                for (sample, value) in to.iter_mut().zip(made) {
                    *sample = Self::of_unit(*value);
                }
                done
            })
    }
}

impl std::fmt::Debug for PressProfile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PressProfile")
            .field("bytes", &self.bytes.len())
            .field("relative", &self.relative)
            .finish_non_exhaustive()
    }
}

fn channels(table: &LutWarehouse) -> (u8, u8) {
    match table {
        LutWarehouse::Lut(t) => (t.num_input_channels, t.num_output_channels),
        LutWarehouse::Multidimensional(t) => (t.num_input_channels, t.num_output_channels),
    }
}

impl PressProfile {
    /// Parses a bounded ICC v2 or v4 press profile and builds both
    /// transforms before it can replace an existing profile. Prefer the
    /// relative colorimetric pair, falling back to the perceptual pair.
    ///
    /// # Errors
    /// Rejects malformed profiles, RGB displays and one-way input
    /// profiles. Never fills in a missing transform with simulated ink.
    pub fn from_icc(bytes: Vec<u8>) -> Result<Self, PressError> {
        if bytes.len() > MAX_PROFILE_BYTES {
            return Err(PressError::TooLarge);
        }
        if bytes.len() < 132 || &bytes[36..40] != b"acsp" || !matches!(bytes[8], 2 | 4) {
            return Err(PressError::Invalid);
        }
        let word = |at: usize| {
            u32::from_be_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]) as usize
        };
        // A press has a small table of tags. Bound the parser's work
        // even if many entries point to the very same large table.
        let count = word(128);
        if word(0) != bytes.len() || count > 1024 || 132 + 12 * count > bytes.len() {
            return Err(PressError::Invalid);
        }
        if &bytes[12..20] != b"prtrCMYK" {
            return Err(PressError::NotPress);
        }
        // Some profiles share a table between rendering intents. Limit
        // the total bytes a reader can visit, including such aliases.
        let mut budget = MAX_PROFILE_BYTES * 4;
        let end = 132 + count * 12;
        for entry in (132..end).step_by(12) {
            let start = word(entry + 4);
            let length = word(entry + 8);
            if start < end || start > bytes.len() || length > bytes.len() - start || length < 8 {
                return Err(PressError::Invalid);
            }
            budget = budget.checked_sub(length).ok_or(PressError::TooLarge)?;
        }
        let press = ColorProfile::new_from_slice_with_options(
            &bytes,
            ParsingOptions {
                max_profile_size: MAX_PROFILE_BYTES + 1,
                ..ParsingOptions::default()
            },
        )
        .map_err(|_| PressError::Invalid)?;
        if press.profile_class != ProfileClass::OutputDevice
            || press.color_space != DataColorSpace::Cmyk
            || !matches!(press.pcs, DataColorSpace::Lab | DataColorSpace::Xyz)
        {
            return Err(PressError::NotPress);
        }
        let srgb = ColorProfile::new_srgb();
        for (intent, from, to) in [
            (
                RenderingIntent::RelativeColorimetric,
                &press.lut_a_to_b_colorimetric,
                &press.lut_b_to_a_colorimetric,
            ),
            (
                RenderingIntent::Perceptual,
                &press.lut_a_to_b_perceptual,
                &press.lut_b_to_a_perceptual,
            ),
        ] {
            if from.as_ref().map(channels) != Some((4, 3))
                || to.as_ref().map(channels) != Some((3, 4))
            {
                continue;
            }
            let options = TransformOptions {
                rendering_intent: intent,
                ..TransformOptions::default()
            };
            // moxcms calls the four-byte CMYK layout Rgba. The fourth
            // byte here is always black ink, never the picture's alpha.
            let Ok(separate) =
                srgb.create_transform_8bit(Layout::Rgb, &press, Layout::Rgba, options)
            else {
                continue;
            };
            let Ok(preview) =
                press.create_transform_8bit(Layout::Rgba, &srgb, Layout::Rgb, options)
            else {
                continue;
            };
            // The usual weights know 256 places along a channel.
            let fine = TransformOptions {
                barycentric_weight_scale: BarycentricWeightScale::High,
                ..options
            };
            let Ok(separate_fine) =
                srgb.create_transform_f32(Layout::Rgb, &press, Layout::Rgba, fine)
            else {
                continue;
            };
            let Ok(preview_fine) =
                press.create_transform_f32(Layout::Rgba, &srgb, Layout::Rgb, fine)
            else {
                continue;
            };
            let mut press = Self {
                bytes: bytes.into(),
                separate,
                preview,
                separate_fine,
                preview_fine,
                gray: Arc::default(),
                relative: intent == RenderingIntent::RelativeColorimetric,
            };
            press.gray = Arc::new(separation::gray_tone(&press));
            return Ok(press);
        }
        Err(PressError::Unsupported)
    }

    /// The original profile bytes, including its press characterization.
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// Whether this pair uses relative colorimetric rendering. Otherwise
    /// both directions use perceptual rendering.
    #[must_use]
    pub const fn relative(&self) -> bool {
        self.relative
    }

    /// Converts sRGB triplets to four straight ink amounts per pixel, all
    /// by the profile. [`Separation`] is what a picture prints with.
    ///
    /// # Errors
    /// [`PressError::Pixels`] if the slices do not describe the same
    /// number of pixels or the transform cannot run.
    pub fn separate_into<S: PressDepth>(
        &self,
        rgb: &[S],
        cmyk: &mut [S],
    ) -> Result<(), PressError> {
        same_pixels(rgb.len(), cmyk.len())?;
        S::convert(self, true, rgb, cmyk)
            .then_some(())
            .ok_or(PressError::Pixels)
    }

    /// Converts four ink amounts per pixel to the sRGB they print as.
    ///
    /// # Errors
    /// [`PressError::Pixels`] as for [`Self::separate_into`].
    pub fn develop_into<S: PressDepth>(&self, cmyk: &[S], rgb: &mut [S]) -> Result<(), PressError> {
        same_pixels(rgb.len(), cmyk.len())?;
        S::convert(self, false, cmyk, rgb)
            .then_some(())
            .ok_or(PressError::Pixels)
    }

    /// The pure gray, 0 to 1, that prints with `black` ink, 0 to 1.
    fn gray_of(&self, black: f32) -> f32 {
        let paper = 1.0 - black;
        let above = self.gray.partition_point(|&share| share < paper);
        let (Some(low), Some(high)) = (self.gray.get(above.wrapping_sub(1)), self.gray.get(above))
        else {
            // Full ink, or none.
            return if above == 0 { 0.0 } else { 1.0 };
        };
        (above as f32 - (high - paper) / (high - low)) / 255.0
    }

    /// The canvas color to paint `inks` with: how they print, and for
    /// black ink alone the pure gray that prints with as much of it.
    #[must_use]
    pub fn color_of(&self, inks: Inks) -> [u8; 3] {
        if inks[..3] == [0; 3] {
            return [u8::of_unit(self.gray_of(inks[3].unit())); 3];
        }
        let mut rgb = [0_u16; 3];
        // One whole pixel always has the right shape.
        let _ = self.develop_into(&inks, &mut rgb);
        rgb.map(Depth::byte)
    }

    /// The color to paint `inks` with in a picture whose exact colors are
    /// `known`: the one it already has for them, or the way they print moved
    /// to the nearest color without inks of its own. Black ink alone stays a
    /// pure gray while grays print in black (`black_only`); anything else
    /// keeps off the pure grays, whose inks are not its to change.
    #[must_use]
    pub fn color_for(&self, black_only: bool, known: &[ExactColor], inks: Inks) -> [u8; 3] {
        if let Some(color) = known.iter().find(|color| color.inks == inks) {
            return color.rgb;
        }
        let first = self.color_of(inks);
        let gray = black_only && inks[..3] == [0; 3];
        let free = |rgb: [u8; 3]| {
            let is_gray = rgb[0] == rgb[1] && rgb[1] == rgb[2];
            is_gray == gray && known.iter().all(|color| color.rgb != rgb)
        };
        if free(first) {
            return first;
        }
        // A picture's few colors leave room close by.
        for reach in 1..=16_i16 {
            let mut best: Option<(i16, [u8; 3])> = None;
            for r in -reach..=reach {
                for g in -reach..=reach {
                    for b in -reach..=reach {
                        let off = [r, g, b];
                        if off.iter().all(|step| step.abs() < reach) {
                            continue;
                        }
                        let moved: [i16; 3] = std::array::from_fn(|c| i16::from(first[c]) + off[c]);
                        let Ok(rgb) = <[u8; 3]>::try_from(
                            moved
                                .iter()
                                .filter_map(|&v| u8::try_from(v).ok())
                                .collect::<Vec<_>>(),
                        ) else {
                            continue;
                        };
                        let far = off.iter().map(|step| step * step).sum();
                        if best.is_none_or(|(least, _)| far < least) && free(rgb) {
                            best = Some((far, rgb));
                        }
                    }
                }
            }
            if let Some((_, rgb)) = best {
                return rgb;
            }
        }
        first
    }
}

/// Whether both buffers hold the same number of whole pixels.
fn same_pixels(rgb: usize, cmyk: usize) -> Result<(), PressError> {
    if rgb.is_multiple_of(3) && cmyk.is_multiple_of(4) && rgb / 3 == cmyk / 4 {
        Ok(())
    } else {
        Err(PressError::Pixels)
    }
}

#[cfg(test)]
mod tests;
