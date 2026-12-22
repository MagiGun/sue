//! Small, bounded readers for primary photo tags. Skip pixel data and
//! unrelated metadata, and never follow a linked or thumbnail IFD.

use super::{Metadata, icc};

const MAX_ENTRIES: usize = 4096;
const MAX_TAG_BYTES: usize = 1024 * 1024;

fn dpi(value: f64) -> Option<f64> {
    // Integer pixels/metre have a quantization step of 0.0254 ppi.
    let value = if (value - value.round()).abs() <= 0.0127 {
        value.round()
    } else {
        value
    };
    (1.0..=10_000.0).contains(&value).then_some(value)
}

fn profile(bytes: &[u8]) -> Result<Vec<u8>, ()> {
    if bytes.len() > icc::LIMIT {
        Err(())
    } else {
        Ok(bytes.to_vec())
    }
}

pub(in crate::raster) fn tiff(bytes: &[u8]) -> Metadata {
    directory(bytes, true).unwrap_or_default()
}

fn exif(bytes: &[u8]) -> Option<Metadata> {
    if bytes.len() > MAX_TAG_BYTES {
        return None;
    }
    directory(bytes.strip_prefix(b"Exif\0\0").unwrap_or(bytes), false)
}

fn directory(bytes: &[u8], standalone: bool) -> Option<Metadata> {
    let little = match bytes.get(..4)? {
        b"II\x2a\0" => true,
        b"MM\0\x2a" => false,
        _ => return None,
    };
    let short = |s: &[u8]| {
        let b = [s[0], s[1]];
        if little {
            u16::from_le_bytes(b)
        } else {
            u16::from_be_bytes(b)
        }
    };
    let long = |s: &[u8]| {
        let b = [s[0], s[1], s[2], s[3]];
        if little {
            u32::from_le_bytes(b)
        } else {
            u32::from_be_bytes(b)
        }
    };
    let start = long(bytes.get(4..8)?) as usize;
    if start < 8 {
        return None;
    }
    let ifd = bytes.get(start..)?;
    let count = usize::from(short(ifd.get(..2)?));
    if count > MAX_ENTRIES {
        return None;
    }
    let mut result = Metadata::default();
    let mut density = [0.; 2];
    let mut unit = 2; // TIFF default is inches.
    let mut rgb = false;
    for field in ifd.get(2..2 + count * 12)?.as_chunks::<12>().0 {
        let tag = short(field);
        let ty = short(&field[2..]);
        let len = long(&field[4..]) as usize;
        let arg = &field[8..12];
        match (tag, ty, len) {
            (262, 3, 1) => rgb = short(arg) == 2,
            (274, 3, 1) => result.orientation = short(arg),
            (282 | 283, 5, 1) => {
                if let Some(pair) = bytes.get(long(arg) as usize..).and_then(|b| b.get(..8)) {
                    let divisor = long(&pair[4..]);
                    if divisor != 0 {
                        density[usize::from(tag - 282)] =
                            f64::from(long(pair)) / f64::from(divisor);
                    }
                }
            }
            (296, 3, 1) => unit = short(arg),
            (34675, 7, _) if standalone => {
                result.profile = Some(if result.profile.is_some() {
                    Err(())
                } else {
                    bytes
                        .get(long(arg) as usize..)
                        .and_then(|b| b.get(..len))
                        .ok_or(())
                        .and_then(profile)
                });
            }
            _ => {}
        }
    }
    // TIFF decoders can expand CMYK into RGB. Never run an embedded RGB
    // transform on those pixels just because the output tile is RGBA.
    if result.profile.is_some() && !rgb {
        result.profile = Some(Err(()));
    }
    if matches!(unit, 2 | 3) {
        result.density = density.map(|v| dpi(if unit == 3 { v * 2.54 } else { v }));
    }
    Some(result)
}

#[derive(Default)]
struct Pieces<'a> {
    slots: Vec<Option<&'a [u8]>>,
    total: usize,
    bad: bool,
}

impl<'a> Pieces<'a> {
    fn push(&mut self, part: &'a [u8]) -> Option<()> {
        let (&[sequence, count], data) = part.split_first_chunk::<2>()?;
        if count == 0 || sequence == 0 || sequence > count || data.is_empty() {
            return None;
        }
        if self.slots.is_empty() {
            self.slots.resize(usize::from(count), None);
        }
        self.total = self.total.checked_add(data.len())?;
        if self.total > icc::LIMIT
            || self.slots.len() != usize::from(count)
            || self.slots[usize::from(sequence - 1)]
                .replace(data)
                .is_some()
        {
            return None;
        }
        Some(())
    }

    fn join(self) -> Option<Result<Vec<u8>, ()>> {
        if self.bad || self.slots.iter().any(Option::is_none) {
            return Some(Err(()));
        }
        if self.slots.is_empty() {
            return None;
        }
        let mut bytes = Vec::with_capacity(self.total);
        for part in self.slots.into_iter().flatten() {
            bytes.extend_from_slice(part);
        }
        Some(Ok(bytes))
    }
}

pub(in crate::raster) fn jpeg(bytes: &[u8]) -> Metadata {
    let mut result = Metadata::default();
    let mut jfif = [None; 2];
    let mut pieces = Pieces::default();
    let mut rest = bytes.get(2..).unwrap_or_default();
    for _ in 0..MAX_ENTRIES {
        let Some(tail) = rest.strip_prefix(&[0xff]) else {
            break;
        };
        rest = tail;
        while rest.first() == Some(&0xff) {
            rest = &rest[1..];
        }
        let Some((&marker, tail)) = rest.split_first() else {
            break;
        };
        if matches!(marker, 0xda | 0xd9) {
            break;
        } // scan or end
        if matches!(marker, 0x01 | 0xd0..=0xd8) {
            rest = tail;
            continue;
        }
        let &[hi, lo, ..] = tail else { break };
        let len = usize::from(u16::from_be_bytes([hi, lo]));
        let Some(data) = tail.get(2..len) else { break };
        rest = &tail[len..];
        match marker {
            0xe0 if data.starts_with(b"JFIF\0") && data.len() >= 12 => {
                let unit = match data[7] {
                    1 => 1.,
                    2 => 2.54,
                    _ => continue,
                };
                jfif = [8, 10]
                    .map(|i| dpi(f64::from(u16::from_be_bytes([data[i], data[i + 1]])) * unit));
            }
            0xe1 if data.starts_with(b"Exif\0\0") => {
                if let Some(tags) = exif(data) {
                    result = tags;
                }
            }
            0xe2 => {
                if let Some(part) = data.strip_prefix(b"ICC_PROFILE\0")
                    && pieces.push(part).is_none()
                {
                    pieces.bad = true;
                }
            }
            _ => {}
        }
    }
    if result.density == [None; 2] {
        result.density = jfif;
    }
    result.profile = pieces.join();
    result
}

fn compressed_profile(data: &[u8]) -> Result<Vec<u8>, ()> {
    let end = data.iter().take(80).position(|b| *b == 0).ok_or(())?;
    if end == 0 || data.get(end + 1) != Some(&0) {
        return Err(());
    }
    miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(&data[end + 2..], icc::LIMIT)
        .map_err(|_| ())
}

pub(in crate::raster) fn png(bytes: &[u8]) -> Metadata {
    let mut result = Metadata::default();
    let mut physical = [None; 2];
    let mut rest = bytes.get(8..).unwrap_or_default();
    let mut has_srgb = false;
    for _ in 0..MAX_ENTRIES {
        let Some((header, tail)) = rest.split_first_chunk::<8>() else {
            break;
        };
        let len = u32::from_be_bytes([header[0], header[1], header[2], header[3]]) as usize;
        let kind = &header[4..];
        if kind == b"IEND" {
            break;
        }
        let Some((data, tail)) = tail.split_at_checked(len) else {
            break;
        };
        let Some((crc, tail)) = tail.split_first_chunk::<4>() else {
            break;
        };
        rest = tail;
        if !matches!(kind, b"pHYs" | b"eXIf" | b"iCCP" | b"sRGB") {
            continue;
        }
        if len > MAX_TAG_BYTES || crate::pictures::crc32(kind, data) != u32::from_be_bytes(*crc) {
            if kind == b"iCCP" {
                result.profile = Some(Err(()));
            }
            continue;
        }
        match kind {
            b"pHYs" if len == 9 && data[8] == 1 => {
                physical = [0, 4].map(|i| {
                    dpi(f64::from(u32::from_be_bytes([
                        data[i],
                        data[i + 1],
                        data[i + 2],
                        data[i + 3],
                    ])) * 0.0254)
                });
            }
            b"eXIf" => {
                if let Some(tags) = exif(data) {
                    result.orientation = tags.orientation;
                    result.density = tags.density;
                }
            }
            b"iCCP" => {
                result.profile = Some(if result.profile.is_none() {
                    compressed_profile(data)
                } else {
                    Err(())
                });
            }
            b"sRGB" => has_srgb = true,
            _ => {}
        }
    }
    if physical != [None; 2] {
        result.density = physical;
    }
    if result.profile.is_some() && has_srgb {
        result.profile = Some(Err(()));
    }
    result
}

pub(in crate::raster) fn webp(bytes: &[u8]) -> Metadata {
    let mut result = Metadata::default();
    let mut rest = bytes.get(12..).unwrap_or_default();
    for _ in 0..MAX_ENTRIES {
        let Some((header, tail)) = rest.split_first_chunk::<8>() else {
            break;
        };
        let len = u32::from_le_bytes([header[4], header[5], header[6], header[7]]) as usize;
        let Some((data, tail)) = tail.split_at_checked(len) else {
            break;
        };
        rest = tail.get(len % 2..).unwrap_or_default();
        match &header[..4] {
            b"EXIF" => {
                if let Some(tags) = exif(data) {
                    result.orientation = tags.orientation;
                    result.density = tags.density;
                }
            }
            b"ICCP" => {
                result.profile = Some(if result.profile.is_none() {
                    profile(data)
                } else {
                    Err(())
                });
            }
            _ => {}
        }
    }
    result
}
