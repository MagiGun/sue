//! Photoshop stores the merged RGB over white when the first extra plane
//! is transparency. Layer RGB and mask channels are always independent.
//! A fourth channel can also be a saved selection, even on a flat file.

use std::io::{Read, Seek, SeekFrom};
use std::ops::Range;

use super::Reader;

#[cfg(test)]
mod tests;

// Global and layer tags with eight-byte lengths in a PSB.
pub(super) const LONG: [&[u8; 4]; 13] = [
    b"LMsk", b"Lr16", b"Lr32", b"Layr", b"Mt16", b"Mt32", b"Mtrn", b"Alph", b"FMsk", b"lnk2",
    b"FEid", b"FXid", b"PxSD",
];

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Alpha {
    #[default]
    Opaque,
    Straight,
    White,
}

impl Alpha {
    pub(super) fn channels(self) -> u16 {
        if self == Self::Opaque { 3 } else { 4 }
    }

    /// `fine` is the finer part of 16-bit pixels, or empty.
    pub(super) fn restore(self, pixels: &mut [u8], fine: &mut [i8]) {
        let rgba = pixels.as_chunks_mut::<4>().0;
        match self {
            Self::Opaque => {
                for pixel in rgba {
                    pixel[3] = 255;
                }
            }
            Self::Straight => {}
            Self::White => {
                // Some writers store straight RGB despite the signed count.
                // A channel darker than the uncovered white rules out a
                // white matte. Decide once, never change modes along an edge.
                if rgba
                    .iter()
                    .any(|&[r, g, b, a]| a != 0 && r.min(g).min(b) < 255 - a)
                {
                    return;
                }
                if !fine.is_empty() {
                    let _ = super::deep::with_samples(pixels, fine, |samples| {
                        super::deep::off_white(samples);
                        Ok(())
                    });
                    return;
                }
                for pixel in rgba {
                    let alpha = u16::from(pixel[3]);
                    match alpha {
                        0 => pixel.fill(0),
                        255 => {}
                        _ => {
                            for c in &mut pixel[..3] {
                                let color = u16::from(*c) - (255 - alpha);
                                *c = ((color * 255 + alpha / 2) / alpha) as u8;
                            }
                        }
                    }
                }
            }
        }
    }
}

/// Straight to white-matted, rounded once. Only the merged RGB goes here.
pub(super) fn over_white(color: u8, alpha: u8) -> u8 {
    255 - ((u16::from(255 - color) * u16::from(alpha) + 127) / 255) as u8
}

#[derive(Default)]
pub(super) struct Section {
    /// Relative to the beginning of the layer and mask section.
    pub(super) layers: Range<u64>,
    pub(super) alpha: Alpha,
}

const SHORT: &str = "the document is cut short";

/// Shared by full decode and the seek-only thumbnail path. The latter
/// needs the sign of the layer count but never inflates a layer plane.
pub(super) fn inspect<R: Read + Seek + ?Sized>(
    input: &mut R,
    length: u64,
    big: bool,
    depth: u16,
    legacy_header: bool,
    cancelled: impl Fn() -> bool,
) -> Result<Section, String> {
    if length == 0 {
        return Ok(Section::default());
    }
    let start = input.stream_position().map_err(|_| SHORT)?;
    let mut read = |pos: u64, dst: &mut [u8]| -> Result<(), String> {
        if pos
            .checked_add(dst.len() as u64)
            .is_none_or(|end| end > length)
        {
            return Err(SHORT.into());
        }
        input
            .seek(SeekFrom::Start(start.checked_add(pos).ok_or(SHORT)?))
            .and_then(|_| input.read_exact(dst))
            .map_err(|_| SHORT.to_owned())
    };
    let mut raw = [0; 8];
    let width = if big { 8 } else { 4 };
    read(0, &mut raw[8 - width..])?;
    let size = u64::from_be_bytes(raw);
    if size == 1 {
        return Err(SHORT.into());
    }
    let info = width as u64..(width as u64).checked_add(size).ok_or(SHORT)?;
    let mut record = Section::default();
    if !info.is_empty() {
        record.layers = info.clone();
        let mut count = [0; 2];
        read(info.start, &mut count)?;
        let count = i16::from_be_bytes(count);
        if count > 0 {
            return Ok(record);
        }
        if count < 0 {
            record.alpha = Alpha::White;
        }
        // Old Sue files have an empty global mask, no global tags, a
        // fixed channel directory and a Unicode name on every record.
        // Recognize even pale straight RGB that could also be matted.
        if legacy_header && depth == 8 && length.checked_sub(info.end) == Some(4) {
            let mut buf = [0; 400];
            let size = (info.end - info.start).min(buf.len() as u64) as usize;
            read(info.start, &mut buf[..size])?;
            let mut global = [0; 4];
            read(info.end, &mut global)?;
            if global == [0; 4]
                && ((count == 0 && size == 2)
                    || (count < 0 && legacy_record(&buf[2..size], big).is_some()))
            {
                record.alpha = Alpha::Straight;
            }
        }
        if count != 0 || record.alpha != Alpha::Opaque {
            return Ok(record);
        }
    }
    // A 16-bit file can keep its entire layer table under Lr16.
    // Mtrn and Mt16 signal transparency even without a signed count.
    let mut pos = info.end;
    if length.saturating_sub(pos) < 4 {
        return Ok(record);
    }
    let mut word = [0; 4];
    read(pos, &mut word)?;
    pos = (pos + 4)
        .checked_add(u64::from(u32::from_be_bytes(word)))
        .filter(|&end| end <= length)
        .ok_or(SHORT)?;
    while length.saturating_sub(pos) >= 12 {
        if cancelled() {
            return Err(SHORT.into());
        }
        read(pos, &mut word)?;
        // Some writers pad a block up to the next multiple of four.
        if word[0] == 0 {
            if word == [0; 4] {
                break;
            }
            pos += word.iter().take_while(|&&b| b == 0).count() as u64;
            if length - pos < 12 {
                break;
            }
            read(pos, &mut word)?;
        }
        if &word != b"8BIM" && &word != b"8B64" {
            break;
        }
        read(pos + 4, &mut word)?;
        let mut raw = [0; 8];
        let n = if big && LONG.contains(&&word) { 8 } else { 4 };
        read(pos + 8, &mut raw[8 - n..])?;
        let from = pos + 8 + n as u64;
        pos = from
            .checked_add(u64::from_be_bytes(raw))
            .filter(|&end| end <= length)
            .ok_or(SHORT)?;
        match &word {
            b"Mtrn" if depth == 8 => {
                record.alpha = Alpha::White;
                break;
            }
            b"Mt16" if depth == 16 => record.alpha = Alpha::White,
            b"Lr16" if depth == 16 && from < pos => {
                if pos - from < 2 {
                    return Err(SHORT.into());
                }
                record.layers = from..pos;
                let mut count = [0; 2];
                read(from, &mut count)?;
                if i16::from_be_bytes(count) < 0 {
                    record.alpha = Alpha::White;
                    break;
                }
            }
            _ => {}
        }
    }
    Ok(record)
}

fn legacy_record(bytes: &[u8], big: bool) -> Option<()> {
    let mut r = Reader { bytes, at: 0, big };
    r.take(16).ok()?;
    let channels = r.u16().ok()?;
    if !matches!(channels, 4 | 5) {
        return None;
    }
    for &id in [-1, 0, 1, 2, -2].iter().take(usize::from(channels)) {
        if r.u16().ok()? as i16 != id {
            return None;
        }
        r.long().ok()?;
    }
    if r.take(4).ok()? != b"8BIM" {
        return None;
    }
    r.take(6).ok()?;
    if r.u8().ok()? & !3 != 8 || r.u8().ok()? != 0 {
        return None;
    }
    r.u32().ok()?;
    let mask = r.u32().ok()?;
    if !matches!((channels, mask), (5, 20) | (4, 0)) {
        return None;
    }
    r.take(mask as usize).ok()?;
    if r.u32().ok()? != 0 {
        return None;
    }
    let length = usize::from(r.u8().ok()?);
    r.take((length + 1).next_multiple_of(4) - 1).ok()?;
    (r.take(8).ok()? == b"8BIMluni").then_some(())
}
