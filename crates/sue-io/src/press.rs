//! ICC press profiles. A proof uses the same separation that goes to
//! paper, followed by the press's own transform back to screen sRGB.
//! Images and documents keep their original RGB data.

use std::sync::Arc;

use moxcms::{
    ColorProfile, DataColorSpace, Layout, LutWarehouse, ParsingOptions, ProfileClass,
    RenderingIntent, Transform8BitExecutor, TransformOptions,
};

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

/// One CMYK output profile and its two compiled transforms. Clones
/// share the transforms and the original bytes to embed in a PDF.
#[derive(Clone)]
pub struct PressProfile {
    bytes: Arc<[u8]>,
    separate: Arc<Transform8BitExecutor>,
    preview: Arc<Transform8BitExecutor>,
    relative: bool,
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
            return Ok(Self {
                bytes: bytes.into(),
                separate,
                preview,
                relative: intent == RenderingIntent::RelativeColorimetric,
            });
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

    /// Converts sRGB triplets to four straight ink amounts per pixel.
    ///
    /// # Errors
    /// [`PressError::Pixels`] if the slices do not describe the same
    /// number of pixels or the transform cannot run.
    pub fn separate_into(&self, rgb: &[u8], cmyk: &mut [u8]) -> Result<(), PressError> {
        if !rgb.len().is_multiple_of(3)
            || !cmyk.len().is_multiple_of(4)
            || rgb.len() / 3 != cmyk.len() / 4
        {
            return Err(PressError::Pixels);
        }
        self.separate
            .transform(rgb, cmyk)
            .map_err(|_| PressError::Pixels)
    }

    /// Proofs straight sRGBA8 into a display buffer, preserving alpha.
    /// Temporary storage stays fixed even for a poster-sized canvas.
    ///
    /// # Errors
    /// [`PressError::Pixels`] for incomplete or unequal buffers, or
    /// when a transform cannot run.
    pub fn proof_into(&self, rgba: &[u8], display: &mut [u8]) -> Result<(), PressError> {
        if rgba.len() != display.len() || !rgba.len().is_multiple_of(4) {
            return Err(PressError::Pixels);
        }
        const STRIP: usize = 1024;
        let mut rgb = [0_u8; 3 * STRIP];
        let mut inks = [0_u8; 4 * STRIP];
        for (source, target) in rgba.chunks(STRIP * 4).zip(display.chunks_mut(STRIP * 4)) {
            let rgb = &mut rgb[..source.len() / 4 * 3];
            let inks = &mut inks[..source.len()];
            for (p, c) in source
                .as_chunks::<4>()
                .0
                .iter()
                .zip(rgb.as_chunks_mut::<3>().0)
            {
                c.copy_from_slice(&p[..3]);
            }
            self.separate_into(rgb, inks)?;
            self.preview
                .transform(inks, rgb)
                .map_err(|_| PressError::Pixels)?;
            for ((p, d), c) in source
                .as_chunks::<4>()
                .0
                .iter()
                .zip(target.as_chunks_mut::<4>().0)
                .zip(rgb.as_chunks::<3>().0)
            {
                d[..3].copy_from_slice(c);
                d[3] = p[3];
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
