//! Read the compatibility image without opening any layers.

use std::io::{Read, Seek, SeekFrom};

use sue_core::{PixelFormat, RasterTile2D};

use super::{PSB_MAX_SIDE, Reader, matte, unpackbits, unpredict};

/// A downsampled PSD/PSB composite and its original size. Raw and
/// PackBits files need only the row index and one scanline at a time.
/// Deflated composites need the planes inflated together and have a
/// separate limit on both the compressed and expanded data.
pub fn merged_preview<R: Read + Seek + ?Sized>(
    input: &mut R,
    side: u32,
    cancelled: impl Fn() -> bool,
) -> Option<(RasterTile2D, [u32; 2])> {
    if side == 0 || cancelled() {
        return None;
    }
    let end = input.seek(SeekFrom::End(0)).ok()?;
    input.rewind().ok()?;
    let mut header = [0; 26];
    input.read_exact(&mut header).ok()?;
    let mut reader = Reader {
        bytes: &header,
        at: 0,
        big: false,
    };
    if reader.take(4).ok()? != b"8BPS" {
        return None;
    }
    let big = match reader.u16().ok()? {
        1 => false,
        2 => true,
        _ => return None,
    };
    reader.take(6).ok()?;
    let channels = reader.u16().ok()?;
    let height = reader.u32().ok()?;
    let width = reader.u32().ok()?;
    let depth = reader.u16().ok()?;
    let mode = reader.u16().ok()?;
    let cmyk = mode == 4;
    if !(3 + u16::from(cmyk)..=56).contains(&channels)
        || !matches!(depth, 8 | 16)
        || !matches!(mode, 3 | 4)
        || width.min(height) == 0
        || width.max(height) > PSB_MAX_SIDE
    {
        return None;
    }

    // Inspect only enough of the layer directory to identify the
    // merged alpha plane. Broken layer data need not break a preview.
    let mut legacy = channels == 4 && !cmyk;
    let mut profile = super::profile::Profile::default();
    for section in 0..2 {
        let mut data = [0; 4];
        input.read_exact(&mut data).ok()?;
        let skip = i64::from(u32::from_be_bytes(data));
        legacy &= skip == 0 || (section == 1 && skip == 28);
        let pos = input.stream_position().ok()?;
        let next = pos.checked_add(skip as u64)?;
        if next >= end {
            return None;
        }
        if section == 1 && skip > 0 {
            profile = super::profile::Profile::read(input, skip as u64, &cancelled);
            if cancelled() {
                return None;
            }
        }
        if input.seek(SeekFrom::Start(next)).ok()? >= end {
            return None;
        }
    }
    let mut size_bytes = [0; 8];
    input
        .read_exact(&mut size_bytes[if big { 0 } else { 4 }..])
        .ok()?;
    let length = u64::from_be_bytes(size_bytes);
    let directory = input.stream_position().ok()?;
    let composite = directory.checked_add(length)?;
    if composite >= end {
        return None;
    }
    input.seek(SeekFrom::Start(composite)).ok()?;
    let mut kind = [0; 2];
    input.read_exact(&mut kind).ok()?;
    let compression = u16::from_be_bytes(kind);
    let alpha = if channels >= 4 + u16::from(cmyk) {
        input.seek(SeekFrom::Start(directory)).ok()?;
        let transparency = matte::inspect(
            input,
            length,
            big,
            depth,
            legacy && compression == 1,
            &cancelled,
        )
        .unwrap_or_default()
        .alpha;
        input.seek(SeekFrom::Start(composite + 2)).ok()?;
        transparency
    } else {
        matte::Alpha::Opaque
    };
    let size = [width, height];
    let used = usize::from(alpha.channels() + u16::from(cmyk));
    let bytes = usize::from(depth / 8);
    if matches!(compression, 2 | 3) {
        let decoded =
            u64::from(width) * u64::from(height) * u64::from(channels) * u64::from(depth / 8);
        let len = end.checked_sub(input.stream_position().ok()?)?;
        if len > 32 << 20 || decoded > 32 << 20 || cancelled() {
            return None;
        }
        let mut data = vec![0; len as usize];
        input.read_exact(&mut data).ok()?;
        let mut planes =
            miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(&data, decoded as usize)
                .ok()?;
        drop(data);
        if planes.len() as u64 != decoded || cancelled() {
            return None;
        }
        if compression == 3 {
            unpredict(&mut planes, width as usize * bytes, bytes);
        }
        let rows = Rows {
            size,
            bytes,
            cmyk,
            alpha,
            profile,
            count_size: 0,
            counts: Vec::new(),
            from: 0,
            end: decoded,
        };
        return Some((
            rows.sample(&mut std::io::Cursor::new(planes), side, cancelled)?,
            size,
        ));
    }
    let count_size = match compression {
        0 => 0,
        1 if big => 4,
        1 => 2,
        _ => return None,
    };
    let mut counts = vec![0; height as usize * used * count_size];
    let from = input
        .stream_position()
        .ok()?
        .checked_add(u64::from(height) * u64::from(channels) * count_size as u64)?;
    if from >= end || cancelled() {
        return None;
    }
    input.read_exact(&mut counts).ok()?;
    let rows = Rows {
        size,
        bytes,
        cmyk,
        alpha,
        profile,
        count_size,
        counts,
        from,
        end,
    };
    Some((rows.sample(input, side, cancelled)?, size))
}

struct Rows {
    size: [u32; 2],
    bytes: usize,
    cmyk: bool,
    alpha: matte::Alpha,
    profile: super::profile::Profile,
    count_size: usize,
    counts: Vec<u8>,
    from: u64,
    end: u64,
}

impl Rows {
    fn count(&self, index: usize) -> Option<usize> {
        let at = index * self.count_size;
        let field = self.counts.get(at..at + self.count_size)?;
        Some(match self.count_size {
            0 => self.size[0] as usize * self.bytes,
            2 => usize::from(u16::from_be_bytes(field.try_into().ok()?)),
            _ => u32::from_be_bytes(field.try_into().ok()?) as usize,
        })
    }

    fn sample<R: Read + Seek + ?Sized>(
        &self,
        input: &mut R,
        side: u32,
        cancelled: impl Fn() -> bool,
    ) -> Option<RasterTile2D> {
        let [w, h] = self.size;
        let scale = (f64::from(side.min(1024)) / f64::from(w.max(h))).min(1.0);
        let scaled = |n| ((f64::from(n) * scale).round() as usize).max(1);
        let (width, height) = (scaled(w), scaled(h));
        let src = |i: usize, len: u32, out: usize| {
            ((2 * i + 1) as u64 * u64::from(len) / (2 * out) as u64) as usize
        };
        let row_bytes = w as usize * self.bytes;
        let step = 4 + usize::from(self.cmyk);
        let mut rgba = vec![255; width * height * step];
        let mut buf = Vec::new();
        let mut at = self.from;
        let mut position = input.stream_position().ok()?;
        for channel in 0..usize::from(self.alpha.channels()) + step - 4 {
            let mut out_y = 0;
            for y in 0..h as usize {
                let len = self.count(channel * h as usize + y)?;
                let next = at.checked_add(len as u64)?;
                if next > self.end {
                    return None;
                }
                if out_y < height && y == src(out_y, h, height) {
                    if cancelled() || len == 0 || len > row_bytes * 2 + 128 {
                        return None;
                    }
                    if position != at {
                        input.seek(SeekFrom::Start(at)).ok()?;
                    }
                    buf.resize(len, 0);
                    input.read_exact(&mut buf).ok()?;
                    position = next;
                    let unpacked;
                    let row = if self.count_size == 0 {
                        &buf
                    } else {
                        unpacked = unpackbits(&buf, row_bytes).ok()?;
                        &unpacked
                    };
                    for x in 0..width {
                        let i = src(x, w, width) * self.bytes;
                        let sample = if self.bytes == 1 {
                            row[i]
                        } else {
                            let value = u32::from(u16::from_be_bytes([row[i], row[i + 1]]));
                            ((value * 255 + 32_767) / 65_535) as u8
                        };
                        rgba[(out_y * width + x) * step + channel] = sample;
                    }
                    out_y += 1;
                }
                at = next;
            }
        }
        if self.cmyk {
            let merged = (&mut rgba, &mut Vec::new());
            super::inks::open(&self.profile, width as u32, &mut [], merged, self.alpha).ok()?;
        } else {
            self.alpha.restore(&mut rgba, &mut []);
            self.profile
                .convert(std::iter::once((rgba.as_mut_slice(), [].as_mut_slice())))
                .ok()?;
        }
        RasterTile2D::from_bytes(width as u32, height as u32, PixelFormat::Rgba8, rgba).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::psd::{Psd, PsdLayer, encode_psd};
    use std::io::Cursor;

    #[test]
    fn raw_and_deflated_sixteen_bit_previews_round_like_the_document_reader() {
        for kind in [0_u16, 2, 3] {
            let mut bytes = b"8BPS\x00\x01".to_vec();
            bytes.extend([0; 6]);
            bytes.extend(3_u16.to_be_bytes());
            bytes.extend(1_u32.to_be_bytes());
            bytes.extend(2_u32.to_be_bytes());
            bytes.extend(16_u16.to_be_bytes());
            bytes.extend(3_u16.to_be_bytes());
            bytes.extend([0; 12]);
            bytes.extend(kind.to_be_bytes());
            let mut samples = [0_u16, 65535, 32896, 32896, 65535, 0];
            if kind == 3 {
                for row in samples.as_chunks_mut::<2>().0 {
                    row[1] = row[1].wrapping_sub(row[0]);
                }
            }
            let raw: Vec<_> = samples.into_iter().flat_map(u16::to_be_bytes).collect();
            if kind == 0 {
                bytes.extend(raw);
            } else {
                bytes.extend(miniz_oxide::deflate::compress_to_vec_zlib(&raw, 3));
            }
            let (tile, size) = merged_preview(&mut Cursor::new(bytes), 1, || false).unwrap();
            assert_eq!(size, [2, 1]);
            assert_eq!(tile.bytes().unwrap(), &[255, 128, 0, 255]);
        }
    }

    #[test]
    fn reads_only_the_merged_image_and_cancels_between_scanlines() {
        let merged: Vec<_> = (0..128).flat_map(|i| [i, 61, 113, 124]).collect();
        let doc = Psd {
            width: 16,
            height: 8,
            layers: vec![PsdLayer::pixels("Ink", 0, 0, 16, 8, vec![0; 128 * 4])],
            merged,
            ..Psd::default()
        };
        for big in [false, true] {
            let mut bytes = encode_psd(&doc, big).unwrap();
            // Damage a layer but keep the compatibility image intact.
            let info = 34 + if big { 8 } else { 4 };
            bytes[info..info + 4].fill(255);
            let mut input = Cursor::new(&bytes);
            let (tile, size) = merged_preview(&mut input, 4, || false).unwrap();
            assert_eq!(size, [16, 8]);
            assert_eq!([tile.width(), tile.height()], [4, 2]);
            // Eight-bit white matting rounds these RGB values by one.
            assert_eq!(
                &tile.bytes().unwrap()[..8],
                &[35, 62, 113, 124, 37, 62, 113, 124]
            );
            let reads = std::cell::Cell::new(0);
            assert!(
                merged_preview(&mut input, 16, || {
                    reads.set(reads.get() + 1);
                    reads.get() > 3
                })
                .is_none()
            );
            let mut cut = Cursor::new(&bytes[..bytes.len() - 1]);
            assert!(merged_preview(&mut cut, 16, || false).is_none());
        }
    }
}
