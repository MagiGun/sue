//! The fine part of a raster: what 16 bits a channel hold beyond 8.
//!
//! A raster of 8-bit samples may carry a second buffer of the same
//! length, one signed byte for each sample. The 16-bit value of a sample
//! is `byte * 257 + fine`, so the byte is always the 16-bit value rounded
//! to 8 bits, and everything that reads [`RasterTile2D::bytes`] sees the
//! picture as it should look without knowing of the fine part. No buffer
//! is the same as a buffer of zeros: exactly the 8-bit value.
//!
//! Only the layers of a picture of 16 bits are marked deep
//! ([`RasterTile2D::set_deep`]); the buffer itself is made when something
//! first writes 16-bit samples. It is shared and copied on write like the
//! bytes, and the tile revisions cover both.
//!
//! A tool that writes bytes alone leaves the fine part of the pixels it
//! changed behind. Recording the edit puts that right in one place
//! ([`crate::txn::RasterEdit`], [`crate::txn::ReplaceComponent`]): where a
//! pixel's bytes changed and its fine part did not, the fine part becomes
//! zero.

use super::{
    PixelFormat, PixelStorage, RasterTile2D, Written, fits_in_memory, mark_tiles, new_revisions,
};
use crate::{CoreError, Shared};

/// The 16-bit value of a sample from its byte and its fine part.
#[inline]
#[must_use]
pub const fn join16(byte: u8, fine: i8) -> u16 {
    let value = byte as i32 * 257 + fine as i32;
    // A fine part left behind by an 8-bit tool can point outside.
    if value < 0 {
        0
    } else if value > 65_535 {
        65_535
    } else {
        value as u16
    }
}

/// The byte (the value rounded to 8 bits) and the fine part of a 16-bit
/// value. [`join16`] gives the value back, but for one in 257 that comes
/// back one step lower.
#[inline]
#[must_use]
pub const fn split16(value: u16) -> (u8, i8) {
    let byte = (value as u32 + 128) / 257;
    let fine = value as i32 - byte as i32 * 257;
    (byte as u8, if fine > 127 { 127 } else { fine as i8 })
}

/// A rectangle of a raster in samples: where each of its rows starts and
/// how long it is.
struct Rows {
    first: usize,
    stride: usize,
    len: usize,
    count: usize,
}

impl Rows {
    fn at(&self, row: usize) -> std::ops::Range<usize> {
        let start = self.first + row * self.stride;
        start..start + self.len
    }
}

impl RasterTile2D {
    /// As [`Self::from_bytes`], from 16-bit samples: a deep raster.
    ///
    /// # Errors
    /// [`CoreError::InvalidBuffer`] if `format` is not of 8-bit samples or
    /// the length is wrong.
    pub fn from_samples16(
        width: u32,
        height: u32,
        format: PixelFormat,
        samples: &[u16],
    ) -> Result<Self, CoreError> {
        fits_in_memory::<u16>(samples.len())?;
        let bytes: Vec<u8> = samples.iter().map(|value| split16(*value).0).collect();
        let mut raster = Self::from_bytes(width, height, format, bytes)?;
        raster.deep = true;
        let fine: Vec<i8> = samples.iter().map(|value| split16(*value).1).collect();
        raster.fine = fine
            .iter()
            .any(|part| *part != 0)
            .then(|| Shared::new(fine));
        Ok(raster)
    }

    /// Bytes with their fine part (as [`Self::bytes`] and [`Self::fine`]
    /// give them), as a deep raster.
    ///
    /// # Errors
    /// [`CoreError::InvalidBuffer`] if `format` is not of 8-bit samples or
    /// a length is wrong.
    pub fn from_parts(
        width: u32,
        height: u32,
        format: PixelFormat,
        bytes: Vec<u8>,
        fine: Option<Vec<i8>>,
    ) -> Result<Self, CoreError> {
        if fine.as_ref().is_some_and(|fine| fine.len() != bytes.len()) {
            return Err(CoreError::InvalidBuffer(
                "the fine part does not match the pixels",
            ));
        }
        let mut raster = Self::from_bytes(width, height, format, bytes)?;
        raster.deep = true;
        raster.fine = fine.map(Shared::new);
        Ok(raster)
    }

    /// `true` for a layer of a picture of 16 bits a channel: tools that
    /// can write 16-bit samples do.
    #[must_use]
    pub fn is_deep(&self) -> bool {
        self.deep || self.fine.is_some()
    }

    /// Marks the raster as one of 16 bits a channel, which changes no
    /// pixel, or as one of 8, which drops the fine part.
    pub fn set_deep(&mut self, deep: bool) {
        let deep = deep && self.format != PixelFormat::RgbaF32;
        if !deep && self.fine.take().is_some() {
            self.revisions = new_revisions(self.width, self.height);
            self.zero = 0;
        }
        self.deep = deep;
    }

    /// The fine part of each sample, or `None` where there is none and
    /// every sample is exactly its byte.
    #[must_use]
    pub fn fine(&self) -> Option<&[i8]> {
        self.fine.as_ref().map(|fine| fine.as_slice())
    }

    /// `true` if `other` reads the very same fine part.
    pub(crate) fn shares_fine_with(&self, other: &Self) -> bool {
        match (&self.fine, &other.fine) {
            (Some(a), Some(b)) => Shared::ptr_eq(a, b),
            _ => false,
        }
    }

    /// The bytes and, on a deep raster, the fine part, mutably, for a
    /// write that stays inside `[x, y, width, height]` (as
    /// [`Self::bytes_mut_in`]). Makes the fine part when a deep raster has
    /// none yet. `None` for float pixels.
    pub fn parts_mut_in(&mut self, rect: [u32; 4]) -> Option<(&mut [u8], Option<&mut [i8]>)> {
        let PixelStorage::U8(bytes) = &mut self.pixels else {
            return None;
        };
        if self.deep && self.fine.is_none() {
            self.fine = Some(Shared::new(vec![0; bytes.len()]));
        }
        let written = Written::of(&self.revisions, self.zero, self.width);
        let channels = self.format.channels();
        let fine = self
            .fine
            .as_mut()
            .map(|fine| written.detach(fine, channels));
        let bytes = written.detach(bytes, channels);
        mark_tiles(&mut self.revisions, self.width, self.height, rect);
        Some((bytes, fine))
    }

    /// The fine part alone, mutably, when there is one.
    pub(crate) fn fine_mut_in(&mut self, rect: [u32; 4]) -> Option<&mut [i8]> {
        let fine = self.fine.as_mut()?;
        let written = Written::of(&self.revisions, self.zero, self.width);
        let fine = written.detach(fine, self.format.channels());
        mark_tiles(&mut self.revisions, self.width, self.height, rect);
        Some(fine)
    }

    /// The rows of `[x, y, width, height]`, if it lies in a raster of
    /// 8-bit samples.
    fn rows(&self, [x, y, width, height]: [u32; 4]) -> Option<Rows> {
        let fits = x.checked_add(width).is_some_and(|x| x <= self.width)
            && y.checked_add(height).is_some_and(|y| y <= self.height);
        if !fits || self.format == PixelFormat::RgbaF32 {
            return None;
        }
        let channels = self.format.channels();
        let stride = self.width as usize * channels;
        Some(Rows {
            first: y as usize * stride + x as usize * channels,
            stride,
            len: width as usize * channels,
            count: height as usize,
        })
    }

    /// Puts the 16-bit samples of `[x, y, width, height]` into `out`, row
    /// by row, in place of what it held. A raster without a fine part
    /// gives its bytes times 257. `false` (and `out` empty) for a
    /// rectangle that does not fit, or float pixels.
    pub fn read16(&self, rect: [u32; 4], out: &mut Vec<u16>) -> bool {
        out.clear();
        let (Some(rows), Some(bytes)) = (self.rows(rect), self.bytes()) else {
            return false;
        };
        out.reserve(rows.len * rows.count);
        for row in 0..rows.count {
            let at = rows.at(row);
            match self.fine() {
                Some(fine) => out.extend(
                    bytes[at.clone()]
                        .iter()
                        .zip(&fine[at])
                        .map(|(byte, fine)| join16(*byte, *fine)),
                ),
                None => out.extend(bytes[at].iter().map(|byte| u16::from(*byte) * 257)),
            }
        }
        true
    }

    /// Writes 16-bit samples, row by row, into `[x, y, width, height]`. A
    /// raster that is not deep keeps them rounded to 8 bits. `false` (and
    /// nothing written) when the rectangle or the length does not fit, or
    /// for float pixels.
    pub fn write16(&mut self, rect: [u32; 4], samples: &[u16]) -> bool {
        let Some(rows) = self
            .rows(rect)
            .filter(|rows| rows.len * rows.count == samples.len())
        else {
            return false;
        };
        let Some((bytes, mut fine)) = self.parts_mut_in(rect) else {
            return false;
        };
        if rows.len == 0 {
            return true;
        }
        for (row, from) in samples.chunks_exact(rows.len).enumerate() {
            let at = rows.at(row);
            for (byte, value) in bytes[at.clone()].iter_mut().zip(from) {
                *byte = split16(*value).0;
            }
            if let Some(fine) = &mut fine {
                for (fine, value) in fine[at].iter_mut().zip(from) {
                    *fine = split16(*value).1;
                }
            }
        }
        true
    }

    /// Every 16-bit sample, or `None` for float pixels.
    #[must_use]
    pub fn samples16(&self) -> Option<Vec<u16>> {
        let mut out = Vec::new();
        self.read16([0, 0, self.width, self.height], &mut out)
            .then_some(out)
    }

    /// As [`Self::from_bytes`] or [`Self::from_samples16`]: a raster of
    /// this one's size and format from new samples, deep if this one is.
    ///
    /// # Errors
    /// [`CoreError::InvalidBuffer`] if the length is wrong.
    pub fn with_samples16(&self, samples: &[u16]) -> Result<Self, CoreError> {
        let mut raster = Self::from_samples16(self.width, self.height, self.format, samples)?;
        raster.set_deep(self.is_deep());
        Ok(raster)
    }

    /// A raster of its own of what `[x, y, width, height]` holds, deep if
    /// this one is: what a tool that writes 16-bit samples works on apart,
    /// or keeps from before ([`crate::txn::RasterPatch::capture_cut`]).
    /// `None` for an empty rectangle, one that does not fit, or float
    /// pixels.
    #[must_use]
    pub fn cut(&self, rect: [u32; 4]) -> Option<Self> {
        let rows = self.rows(rect)?;
        let bytes = self.bytes()?;
        let [x, y, w, h] = rect;
        let out = if self.is_blank_over([x, y, x + w, y + h]) {
            vec![0; rows.len * rows.count]
        } else {
            let mut out = Vec::with_capacity(rows.len * rows.count);
            for row in 0..rows.count {
                out.extend_from_slice(&bytes[rows.at(row)]);
            }
            out
        };
        let mut part = Self::from_bytes(rect[2], rect[3], self.format, out).ok()?;
        part.fine = self.read_fine(rect).map(Shared::new);
        part.deep = self.deep;
        Some(part)
    }

    /// Copies the fine part of the rectangle, row by row; `None` without
    /// one or when the rectangle does not fit.
    pub(crate) fn read_fine(&self, rect: [u32; 4]) -> Option<Vec<i8>> {
        let rows = self.rows(rect)?;
        let fine = self.fine()?;
        let mut out = Vec::with_capacity(rows.len * rows.count);
        for row in 0..rows.count {
            out.extend_from_slice(&fine[rows.at(row)]);
        }
        Some(out)
    }

    /// Writes the fine part of the rectangle, row by row, making the
    /// buffer when there is none (and `part` holds anything).
    pub(crate) fn write_fine(&mut self, rect: [u32; 4], part: &[i8]) -> bool {
        let Some(rows) = self
            .rows(rect)
            .filter(|rows| rows.len > 0 && rows.len * rows.count == part.len())
        else {
            return false;
        };
        if self.fine.is_none() {
            if part.iter().all(|part| *part == 0) {
                return true;
            }
            let len = self.byte_len();
            self.fine = Some(Shared::new(vec![0; len]));
        }
        let Some(fine) = self.fine_mut_in(rect) else {
            return false;
        };
        for (row, from) in part.chunks_exact(rows.len).enumerate() {
            fine[rows.at(row)].copy_from_slice(from);
        }
        true
    }
}

/// Clears what `fine` holds of the pixels whose bytes changed from
/// `before` to `after`: all of it when a color byte changed, and that of
/// the alpha when only the alpha did (an eraser that knows 8 bits leaves
/// the color as fine as it was). `channels` is a pixel's. Answers whether
/// anything was cleared.
pub(crate) fn heal(fine: &mut [i8], before: &[u8], after: &[u8], channels: usize) -> bool {
    let mut healed = false;
    for ((fine, before), after) in fine
        .chunks_exact_mut(channels)
        .zip(before.chunks_exact(channels))
        .zip(after.chunks_exact(channels))
    {
        if before == after || fine.iter().all(|part| *part == 0) {
            continue;
        }
        healed = true;
        if channels == 4 && before[..3] == after[..3] {
            fine[3] = 0;
        } else {
            fine.fill(0);
        }
    }
    healed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_byte_and_its_fine_part_are_the_16_bit_value() {
        for value in 0..=u16::MAX {
            let (byte, fine) = split16(value);
            let back = join16(byte, fine);
            assert!(value - back <= 1, "{value} came back as {back}");
            // The byte is the value rounded to 8 bits.
            let exact = f64::from(value) / 257.0;
            assert!((f64::from(byte) - exact).abs() <= 0.5, "{value}");
            assert_eq!(split16(back), (byte, fine));
        }
        for byte in 0..=u8::MAX {
            assert_eq!(join16(byte, 0), u16::from(byte) * 257);
            assert_eq!(split16(u16::from(byte) * 257), (byte, 0));
        }
        assert_eq!(join16(0, -5), 0);
        assert_eq!(join16(255, 9), u16::MAX);
    }

    #[test]
    fn a_deep_raster_reads_back_what_was_written_and_an_8_bit_one_rounds() {
        let mut raster = RasterTile2D::blank(300, 280, PixelFormat::Rgba8).unwrap();
        let part: Vec<u16> = (0..20 * 10 * 4).map(|i| (i * 79) as u16).collect();
        let rect = [250, 251, 20, 10];
        assert!(raster.write16(rect, &part));
        assert!(raster.fine().is_none(), "8 bits keep no fine part");
        raster.set_deep(true);
        let before = raster.clone();
        assert!(raster.write16(rect, &part));
        assert!(before.fine().is_none(), "a snapshot keeps its pixels");
        let mut back = Vec::new();
        assert!(raster.read16(rect, &mut back));
        assert!(part.iter().zip(&back).all(|(a, b)| a - b <= 1));
        // Only the tiles under the rectangle count as changed.
        assert!(!raster.write16([290, 0, 20, 10], &part));
        let mut near = raster.clone();
        assert!(near.write16([0, 0, 1, 1], &[1, 2, 3, 4]));
        assert_eq!(raster.tile_revisions()[1..], near.tile_revisions()[1..]);
        assert_ne!(raster.tile_revisions()[0], near.tile_revisions()[0]);
        assert_ne!(raster, near);
    }

    #[test]
    fn no_fine_part_equals_a_fine_part_of_zeros() {
        let mut deep = RasterTile2D::blank(8, 8, PixelFormat::Rgba8).unwrap();
        let plain = deep.clone();
        deep.set_deep(true);
        assert!(deep.parts_mut_in([0, 0, 8, 8]).unwrap().1.is_some());
        assert_eq!(deep, plain);
        assert_eq!(plain, deep);
        deep.parts_mut_in([0, 0, 8, 8]).unwrap().1.unwrap()[5] = 1;
        assert_ne!(deep, plain);
        assert_ne!(plain, deep);
        deep.set_deep(false);
        assert_eq!(deep, plain);
    }

    #[test]
    fn healing_clears_a_changed_pixel_and_keeps_color_when_alpha_alone_changed() {
        let before = [1, 2, 3, 4, 1, 2, 3, 4, 1, 2, 3, 4];
        let after = [1, 2, 3, 4, 1, 2, 3, 9, 1, 7, 3, 4];
        let mut fine = [5_i8; 12];
        assert!(heal(&mut fine, &before, &after, 4));
        assert_eq!(fine, [5, 5, 5, 5, 5, 5, 5, 0, 0, 0, 0, 0]);
        assert!(!heal(&mut fine, &after, &after, 4));
    }
}
