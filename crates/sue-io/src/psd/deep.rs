//! Photoshop channels of 16 bits: big-endian samples from 0 to 65535,
//! kept here as the byte everything shows and its finer part (as in
//! [`sue_core::RasterTile2D`]).

use sue_core::{join16, split16};

use super::Writer;
use crate::raster::{Managed, ToSrgb};

/// One channel: the samples as bytes, and their finer part in a document
/// of 16 bits (empty otherwise).
pub(super) type Plane = (Vec<u8>, Vec<i8>);

/// Stored samples of `depth` bits as a plane.
pub(super) fn plane(raw: &[u8], depth: u16) -> Plane {
    if depth == 16 {
        raw.as_chunks::<2>()
            .0
            .iter()
            .map(|pair| split16(u16::from_be_bytes(*pair)))
            .unzip()
    } else {
        (raw.to_vec(), Vec::new())
    }
}

/// Bytes and their finer part as 16-bit samples.
fn joined(bytes: &[u8], fine: &[i8]) -> Vec<u16> {
    bytes
        .iter()
        .zip(fine)
        .map(|(byte, fine)| join16(*byte, *fine))
        .collect()
}

/// Lets `work` change the 16-bit samples of `bytes` and `fine`.
pub(super) fn with_samples(
    bytes: &mut [u8],
    fine: &mut [i8],
    work: impl FnOnce(&mut [u16]) -> Result<(), String>,
) -> Result<(), String> {
    let mut samples = joined(bytes, fine);
    work(&mut samples)?;
    for ((byte, fine), value) in bytes.iter_mut().zip(fine).zip(samples) {
        (*byte, *fine) = split16(value);
    }
    Ok(())
}

pub(super) fn over_white(color: u16, alpha: u16) -> u16 {
    let ink = u64::from(65_535 - color) * u64::from(alpha);
    65_535 - ((ink + 32_767) / 65_535) as u16
}

/// Takes the white out from behind straight RGBA pixels of 16 bits.
pub(super) fn off_white(samples: &mut [u16]) {
    for pixel in samples.as_chunks_mut::<4>().0 {
        let alpha = u64::from(pixel[3]);
        match alpha {
            0 => pixel.fill(0),
            65_535 => {}
            _ => {
                for sample in &mut pixel[..3] {
                    // Photoshop counts to 32768 inside, so a sample may
                    // lie a step below what the white allows.
                    let color = u64::from(*sample).saturating_sub(65_535 - alpha);
                    *sample = ((color * 65_535 + alpha / 2) / alpha).min(65_535) as u16;
                }
            }
        }
    }
}

/// Converts RGBA pixels, of 16 bits when they have a finer part.
pub(super) fn to_srgb<'a>(
    profile: &[u8],
    planes: impl IntoIterator<Item = (&'a mut [u8], &'a mut [i8])>,
) -> Result<bool, String> {
    let (Some(plain), Some(deep)) = (
        ToSrgb::<u8>::new(profile),
        <u16 as Managed>::to_srgb(profile),
    ) else {
        return Ok(false);
    };
    for (bytes, fine) in planes {
        if fine.is_empty() {
            plain.apply(bytes)?;
        } else {
            with_samples(bytes, fine, |samples| deep.apply(samples))?;
        }
    }
    Ok(true)
}

impl Writer {
    /// The merged picture of 16 bits, RLE, planar: RGB over white, then
    /// alpha.
    pub(super) fn merged16(
        &mut self,
        bytes: &[u8],
        fine: &[i8],
        width: u32,
        height: u32,
    ) -> Result<(), String> {
        let mut table = self.row_table(height as usize * 4);
        let stride = width as usize * 4;
        let mut row = Vec::with_capacity(stride / 2);
        for slot in 0..4 {
            for y in 0..height as usize {
                row.clear();
                for at in (y * stride..(y + 1) * stride).step_by(4) {
                    let value = |at: usize| join16(bytes[at], fine.get(at).copied().unwrap_or(0));
                    let mut sample = value(at + slot);
                    if slot != 3 {
                        sample = over_white(sample, value(at + 3));
                    }
                    row.extend_from_slice(&sample.to_be_bytes());
                }
                self.packed_row(&mut table, &row)?;
            }
        }
        Ok(())
    }

    /// A channel of 16 bits as Photoshop writes its own: each sample as
    /// the step from the one before it in the row, then deflated.
    pub(super) fn zip16(
        &mut self,
        bytes: &[u8],
        fine: &[i8],
        width: u32,
        step: usize,
        slot: usize,
    ) {
        if bytes.is_empty() {
            self.u16(0);
            return;
        }
        self.u16(3);
        let row = width as usize * step;
        let mut plane = Vec::with_capacity(bytes.len() / step * 2);
        for (y, line) in bytes.chunks_exact(row).enumerate() {
            let mut last = 0_u16;
            for at in (slot..row).step_by(step) {
                let part = fine.get(y * row + at).copied().unwrap_or(0);
                let value = join16(line[at], part);
                plane.extend_from_slice(&value.wrapping_sub(last).to_be_bytes());
                last = value;
            }
        }
        // Level 1: a picture of many layers is saved without a wait.
        self.bytes
            .extend(miniz_oxide::deflate::compress_to_vec_zlib(&plane, 1));
    }
}
