//! Reduced playback strips. Work on the settled screen one strip at a
//! time so neither capture nor playback allocates an intermediate image.

use super::{STRIP, Strip};

type Pixel = [u8; 4];

/// Right and bottom edges have fewer samples. Accumulate premultiplied
/// colors for straight RGBA, ignoring hidden RGB at zero coverage.
fn average(lines: &[&[Pixel]], x: usize, width: usize) -> Pixel {
    let mut sum = [0_u32; 3];
    let mut alpha = 0;
    for line in lines {
        for pixel in &line[x..x + width] {
            let a = u32::from(pixel[3]);
            alpha += a;
            for i in 0..3 {
                sum[i] += u32::from(pixel[i]) * a;
            }
        }
    }
    let n = (width * lines.len()) as u32;
    let a = ((alpha + n / 2) / n) as u8;
    if a == 0 {
        return [0; 4];
    }
    let [r, g, b] = sum.map(|v| ((v + alpha / 2) / alpha) as u8);
    [r, g, b, a]
}

/// A band of up to STEP display rows, starting at byte `left` in each
/// row. Each complete box on Sue's opaque display takes only fixed-size
/// integer sums and shifts. Even a 4 by 4 sum fits in 12 bits.
pub(super) fn reduce<'a, const STEP: usize>(
    band: &[u8],
    row: usize,
    left: usize,
    out: &'a mut [u8; STRIP],
) -> &'a [u8] {
    let end = (left + STRIP * STEP).min(row);
    let width = (end - left) / 4;
    let mut rows = band.chunks_exact(row);
    let height = rows.len();
    let lines: [&[Pixel]; STEP] = std::array::from_fn(|_| {
        rows.next()
            .map_or(&[][..], |line| line[left..end].as_chunks::<4>().0)
    });
    let reduced = &mut out[..width.div_ceil(STEP) * 4];
    let pixels = reduced.as_chunks_mut::<4>().0;
    let complete = if height == STEP { width / STEP } else { 0 };
    let blocks = lines.map(|line| line.as_chunks::<STEP>().0);
    let n = (STEP * STEP) as u16;
    for (i, pixel) in pixels[..complete].iter_mut().enumerate() {
        let mut sum = [0_u16; 4];
        for line in &blocks {
            for rgba in &line[i] {
                for j in 0..4 {
                    sum[j] += u16::from(rgba[j]);
                }
            }
        }
        *pixel = if sum[3] == n * 255 {
            sum.map(|v| ((v + n / 2) / n) as u8)
        } else {
            average(&lines, i * STEP, STEP)
        };
    }
    for (i, pixel) in pixels.iter_mut().enumerate().skip(complete) {
        let x = i * STEP;
        *pixel = average(&lines[..height], x, (width - x).min(STEP));
    }
    reduced
}

/// Expand each strip once into the first row of a band. A contiguous
/// row copy fills the remaining rows, including the short bottom band.
pub(super) fn expand<const STEP: usize>(display: &mut [u8], row: usize, strips: &[Strip]) {
    let mut strips = strips.iter();
    let mut scratch = [0; STRIP];
    let mut base = [0; STRIP];
    for band in display.chunks_mut(row.saturating_mul(STEP)) {
        let (first, rest) = band.split_at_mut(row);
        for part in first.chunks_mut(STRIP * STEP) {
            let (blocks, tail) = part.as_chunks_mut::<4>().0.as_chunks_mut::<STEP>();
            let len = 4 * (blocks.len() + usize::from(!tail.is_empty()));
            let raw = strips.next().unwrap().unpack(len, &mut scratch, &mut base);
            let pixels = raw.as_chunks::<4>().0;
            for (block, pixel) in blocks.iter_mut().zip(pixels) {
                *block = [*pixel; STEP];
            }
            if !tail.is_empty() {
                tail.fill(pixels[blocks.len()]);
            }
        }
        for line in rest.chunks_exact_mut(row) {
            line.copy_from_slice(first);
        }
    }
    debug_assert!(strips.next().is_none());
}
