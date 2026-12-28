//! Lossless static bitmaps for <https://veado.tube/docs/tech/file/images/>.

/// Reuse one working buffer for all poses. A VeadoDelta sample takes at
/// most 12 bits per channel, plus four length words and word padding.
pub(super) fn pack(
    width: usize,
    rgba: &[u8],
    out: &mut Vec<u8>,
) -> Result<&'static [u8; 4], String> {
    out.clear();
    out.try_reserve_exact(6 * (rgba.len() / 4) + 32)
        .map_err(|_| tr!("avatar-mini-memory"))?;
    if rgba.len() > 16 && delta(width, rgba, out) {
        return Ok(b"VDD.");
    }
    out.clear();
    for row in rgba.rchunks_exact(width * 4) {
        out.extend_from_slice(row);
    }
    Ok(b"RAW.")
}

fn delta(width: usize, rgba: &[u8], out: &mut Vec<u8>) -> bool {
    let pixels = rgba.as_chunks::<4>().0;
    out.resize(16, 0);
    for (index, channel) in [3, 0, 1, 2].into_iter().enumerate() {
        let start = out.len();
        let mut bits = Bits {
            out,
            word: 0,
            used: 0,
        };
        let mut previous = if channel == 3 { 255 } else { 0 };
        let mut repeats = 0;
        let mut constant = true;
        for pixel in pixels.rchunks_exact(width).flatten() {
            let value = pixel[channel];
            constant &= value == rgba[channel];
            if channel != 3 && pixel[3] == 0 {
                // VDD skips hidden RGB. Use raw if this would lose color.
                if value != 0 {
                    return false;
                }
                continue;
            }
            if value == previous {
                repeats += 1;
            } else {
                bits.repeat(repeats);
                repeats = 0;
                bits.change(value.wrapping_sub(previous) as i8);
                previous = value;
            }
        }
        let length = if constant {
            out.truncate(start);
            0xffff_ff00 | u32::from(rgba[channel])
        } else {
            bits.repeat(repeats);
            bits.finish();
            if out.len() >= rgba.len() {
                return false;
            }
            ((out.len() - start) / 4) as u32
        };
        out[index * 4..index * 4 + 4].copy_from_slice(&length.to_le_bytes());
    }
    true
}

/// Low bits first, crossing little-endian word boundaries without gaps.
struct Bits<'a> {
    out: &'a mut Vec<u8>,
    word: u64,
    used: u32,
}

impl Bits<'_> {
    fn push(&mut self, code: u32, width: u32) {
        self.word |= u64::from(code) << self.used;
        self.used += width;
        if self.used >= 32 {
            self.out.extend((self.word as u32).to_le_bytes());
            self.word >>= 32;
            self.used -= 32;
        }
    }

    fn repeat(&mut self, mut count: u32) {
        while count >= 7 {
            let n = count.min(262);
            self.push((n - 7) << 4, 12);
            count -= n;
        }
        for _ in 0..count {
            self.push(1, 2);
        }
    }

    fn change(&mut self, delta: i8) {
        let magnitude = u32::from(delta.unsigned_abs());
        let (base, prefix, width, extra) = match magnitude {
            1..=2 => (1, 0b11, 2, 1),
            3..=4 => (3, 0b010, 3, 1),
            5..=8 => (5, 0b110, 3, 2),
            9..=16 => (9, 0b0100, 4, 3),
            17..=32 => (17, 0b1100, 4, 4),
            33..=64 => (33, 0b01000, 5, 5),
            _ => (65, 0b11000, 5, 6),
        };
        let sign = u32::from(delta > 0) << (width + extra);
        self.push(
            prefix | ((magnitude - base) << width) | sign,
            width + extra + 1,
        );
    }

    fn finish(self) {
        if self.used != 0 {
            self.out.extend((self.word as u32).to_le_bytes());
        }
    }
}
