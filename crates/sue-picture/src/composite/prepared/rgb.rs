//! Reversible left-pixel prediction for an opaque preview strip, including
//! gradients, lighting and antialiased edges. A new row starts with an RGB
//! literal, so scrubbing never depends on a previous frame or another row.
//! Disregard the result on non-opaque rows. Keep the original alpha bytes.

const RUN: u8 = 64;
const RGB: u8 = 189;
const GREEN: u8 = 192;

// Only deltas of actual adjacent RGBs can occur. Packed addition gives
// the exact original channels, even when one change borrows across a byte.
const fn delta(r: i32, g: i32, b: i32) -> u32 {
    (r + g * 256 + b * 65536) as u32
}
const SMALL: [u32; 125] = {
    let mut table = [0; 125];
    let mut i = 0;
    while i < 125 {
        let n = i as i32;
        table[i] = delta(n / 25 - 2, (n / 5) % 5 - 2, n % 5 - 2);
        i += 1;
    }
    table
};
const CHROMA: [u32; 256] = {
    let mut table = [0; 256];
    let mut i = 0;
    while i < 256 {
        table[i] = delta(i as i32 / 16 - 8, 0, i as i32 % 16 - 8);
        i += 1;
    }
    table
};

/// A leading zero distinguishes RGB from the positive block run count.
/// The cache never serializes these buffers or accepts them from a file.
pub(super) fn encode(raw: &[u8], dst: &mut [u8]) -> Option<usize> {
    let (pixels, tail) = raw.as_chunks::<4>();
    let (&first, rest) = pixels.split_first()?;
    if raw.len() < 12 || !tail.is_empty() || first[3] != 255 {
        return None;
    }
    let mut prev = first;
    dst[..4].copy_from_slice(&[0, prev[0], prev[1], prev[2]]);
    let mut k = 4;
    let mut i = 0;
    while i < rest.len() {
        let next = rest[i];
        i += 1;
        if next[3] != 255 {
            return None;
        }
        if next == prev {
            let start = i - 1;
            while i < rest.len() && i - start < usize::from(RUN) && rest[i] == prev {
                i += 1;
            }
            dst[k] = (i - start - 1) as u8;
            k += 1;
            continue;
        }
        let r = i32::from(next[0]) - i32::from(prev[0]);
        let g = i32::from(next[1]) - i32::from(prev[1]);
        let b = i32::from(next[2]) - i32::from(prev[2]);
        if ((r + 2) as u32) < 5 && ((g + 2) as u32) < 5 && ((b + 2) as u32) < 5 {
            dst[k] = RUN + ((r + 2) * 25 + (g + 2) * 5 + b + 2) as u8;
            k += 1;
        } else if ((g + 32) as u32) < 64 && ((r - g + 8) as u32) < 16 && ((b - g + 8) as u32) < 16 {
            dst[k] = GREEN + (g + 32) as u8;
            dst[k + 1] = ((r - g + 8) * 16 + b - g + 8) as u8;
            k += 2;
        } else {
            dst[k..k + 4].copy_from_slice(&[RGB, next[0], next[1], next[2]]);
            k += 4;
        }
        prev = next;
    }
    (k < raw.len()).then_some(k)
}

pub(super) fn decode(data: &[u8], out: &mut [u8]) {
    let pixels = out.as_chunks_mut::<4>().0;
    let mut last = u32::from_le_bytes([data[1], data[2], data[3], 255]);
    pixels[0] = last.to_le_bytes();
    let mut i = 1;
    let mut j = 4;
    while j < data.len() {
        let code = data[j];
        j += 1;
        if code < RUN {
            let n = usize::from(code) + 1;
            pixels[i..i + n].fill(last.to_le_bytes());
            i += n;
            continue;
        }
        if code < RGB {
            last = last.wrapping_add(SMALL[usize::from(code - RUN)]);
        } else if code >= GREEN {
            let d = i32::from(code - GREEN) - 32;
            let dc = CHROMA[usize::from(data[j])];
            last = last.wrapping_add(delta(d, d, d)).wrapping_add(dc);
            j += 1;
        } else {
            last = u32::from_le_bytes([data[j], data[j + 1], data[j + 2], 255]);
            j += 3;
        }
        pixels[i] = last.to_le_bytes();
        i += 1;
    }
    debug_assert_eq!(i, pixels.len());
}

pub(super) fn opaque(bytes: &[u8]) -> bool {
    bytes.as_chunks::<4>().0.iter().all(|p| p[3] == 255)
}
