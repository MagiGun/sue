//! ProRes pictures, written from the public description of the format:
//! SMPTE RDD 36:2022, "Apple ProRes Bitstream Syntax and Decoding
//! Process" (section numbers below are that document's).
//!
//! A picture is cut into macroblocks of 16 by 16 pixels, and rows of up
//! to eight macroblocks make a slice, which stands on its own: its
//! coefficients are gathered by frequency over all its blocks and written
//! with adaptive Golomb codes. So rows are encoded on every core at once.
//!
//! Colours stay floating point until the coefficients are rounded, so a
//! 16-bit or float picture keeps what the format can hold. Every slice of
//! a picture shares one scale factor, the finest one whose picture still
//! fits the data rate of its profile: flat drawings come out all but
//! exact, and grain never makes a file nobody can play.

use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use sue_core::{PixelStorage, RasterTile2D};

use super::MovieError;

#[cfg(test)]
pub(super) mod tests;

/// The two kinds of ProRes Sue writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProResProfile {
    /// ProRes 422 HQ: opaque, half as much colour across as brightness.
    Hq422,
    /// ProRes 4444: full colour and a lossless 16-bit alpha channel.
    P4444,
}

impl ProResProfile {
    /// The four letters that name it in a movie file.
    pub(super) fn code(self) -> [u8; 4] {
        match self {
            Self::Hq422 => *b"apch",
            Self::P4444 => *b"ap4h",
        }
    }

    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Hq422 => "ProRes 422 HQ",
            Self::P4444 => "ProRes 4444",
        }
    }

    pub(super) fn has_alpha(self) -> bool {
        self == Self::P4444
    }

    /// The most bytes of colour a picture of `blocks` macroblocks may
    /// take: the published rates (220 Mbit/s for 422 HQ and 330 Mbit/s
    /// for 4444 at 1920 by 1080, 29.97 a second), a little more for each
    /// macroblock of a smaller picture, as the published tables have it.
    fn most_bytes(self, blocks: usize) -> usize {
        let share = (8160.0 / blocks as f64).powf(0.25).clamp(1.0, 1.7);
        let bits = match self {
            Self::Hq422 => 900.0,
            Self::P4444 => 1350.0,
        };
        (bits * share * blocks as f64 / 8.0) as usize
    }
}

/// The pixels of a frame: straight RGBA, row by row, as they are shown
/// (gamma encoded, not linear light).
#[derive(Clone, Copy, Debug)]
pub enum FramePixels<'a> {
    /// 0 to 255.
    U8(&'a [u8]),
    /// 0 to 65535.
    U16(&'a [u16]),
    /// 0 to 1.
    F32(&'a [f32]),
}

impl FramePixels<'_> {
    pub(super) fn len(&self) -> usize {
        match self {
            Self::U8(data) => data.len(),
            Self::U16(data) => data.len(),
            Self::F32(data) => data.len(),
        }
    }

    /// Reads row `y`, repeating its last pixel up to the planes' length.
    fn row(&self, y: usize, width: usize, planes: &mut [Vec<f32>; 4]) {
        let range = y * width * 4..(y + 1) * width * 4;
        match self {
            Self::U8(data) => split(&data[range], planes, |v| f32::from(v) / 255.0),
            Self::U16(data) => split(&data[range], planes, |v| f32::from(v) / 65535.0),
            // A NaN clamps to NaN and would spread over its whole block.
            Self::F32(data) => split(&data[range], planes, |v| {
                if v.is_nan() { 0.0 } else { v.clamp(0.0, 1.0) }
            }),
        }
        for plane in planes {
            let last = plane[width - 1];
            plane[width..].fill(last);
        }
    }
}

fn split<T: Copy>(row: &[T], planes: &mut [Vec<f32>; 4], value: impl Fn(T) -> f32) {
    let [r, g, b, a] = planes;
    let pixels = row.as_chunks::<4>().0;
    for ((((pixel, r), g), b), a) in pixels.iter().zip(r).zip(g).zip(b).zip(a) {
        *r = value(pixel[0]);
        *g = value(pixel[1]);
        *b = value(pixel[2]);
        *a = value(pixel[3]);
    }
}

/// A code of section 7.1.1.1: numbers below `(last + 1) << rice` as a
/// Golomb-Rice code, larger ones as an exponential-Golomb code after
/// `last + 1` zeros.
#[derive(Clone, Copy)]
struct Code {
    last: u8,
    rice: u8,
    exp: u8,
}

const fn combined(last: u8, rice: u8, exp: u8) -> Code {
    Code { last, rice, exp }
}

/// A plain exponential-Golomb code, which is the same as this mixture.
const fn golomb(order: u8) -> Code {
    combined(0, order, order + 1)
}

/// Table 9, by the size of the difference before.
const DC: [Code; 4] = [golomb(0), golomb(1), combined(1, 2, 3), golomb(3)];
const FIRST_DC: Code = golomb(5);
/// Table 10, by the run before.
const RUN: [Code; 16] = [
    combined(2, 0, 1),
    combined(2, 0, 1),
    combined(1, 0, 1),
    combined(1, 0, 1),
    golomb(0),
    combined(1, 1, 2),
    combined(1, 1, 2),
    combined(1, 1, 2),
    combined(1, 1, 2),
    golomb(1),
    golomb(1),
    golomb(1),
    golomb(1),
    golomb(1),
    golomb(1),
    golomb(2),
];
/// Table 11, by the level before.
const LEVEL: [Code; 9] = [
    combined(2, 0, 2),
    combined(1, 0, 1),
    combined(2, 0, 1),
    golomb(0),
    golomb(1),
    golomb(1),
    golomb(1),
    golomb(1),
    golomb(2),
];

/// Figure 4: the place of each coefficient in the order they are written.
const SCAN: [[u8; 8]; 8] = [
    [0, 1, 4, 5, 16, 17, 21, 22],
    [2, 3, 6, 7, 18, 20, 23, 28],
    [8, 9, 12, 13, 19, 24, 27, 29],
    [10, 11, 14, 15, 25, 26, 30, 31],
    [32, 33, 37, 38, 45, 46, 53, 54],
    [34, 36, 39, 44, 47, 52, 55, 60],
    [35, 40, 43, 48, 51, 56, 59, 61],
    [41, 42, 49, 50, 57, 58, 62, 63],
];

/// Bits, the highest first.
#[derive(Default)]
struct Bits {
    out: Vec<u8>,
    held: u64,
    count: u32,
}

impl Bits {
    /// Adds the low `count` bits of `value`, at most 32 of them.
    #[inline]
    fn put(&mut self, value: u32, count: u32) {
        self.held = self.held << count | u64::from(value);
        self.count += count;
        if self.count >= 32 {
            self.count -= 32;
            let whole = (self.held >> self.count) as u32;
            self.out.extend_from_slice(&whole.to_be_bytes());
        }
    }

    #[inline]
    fn code(&mut self, code: Code, value: u32) {
        let edge = (u32::from(code.last) + 1) << code.rice;
        if value < edge {
            let zeros = value >> code.rice;
            let rest = value & ((1 << code.rice) - 1);
            self.put(1 << code.rice | rest, zeros + 1 + u32::from(code.rice));
        } else {
            let value = value - edge + (1 << code.exp);
            let long = 32 - value.leading_zeros();
            self.put(0, u32::from(code.last) + long - u32::from(code.exp));
            self.put(value, long);
        }
    }

    /// Fills the last byte with zeros.
    fn align(&mut self) {
        let left = self.count.div_ceil(8) * 8 - self.count;
        self.put(0, left);
        while self.count > 0 {
            self.count -= 8;
            self.out.push((self.held >> self.count) as u8);
        }
    }
}

/// Section 7.1.1.2: positive numbers are even, negative ones odd.
fn signed(value: i32) -> u32 {
    (value.unsigned_abs() << 1) - u32::from(value < 0)
}

/// One component of a slice (section 5.3.2). Returns how many of its
/// coefficients other than the averages are not zero.
fn write_coefficients(bits: &mut Bits, levels: &[i32], blocks: usize) -> usize {
    let (averages, rest) = levels.split_at(blocks);
    bits.code(FIRST_DC, signed(averages[0]));
    let mut before = 3_i32;
    for pair in averages.windows(2) {
        let step = pair[1] - pair[0];
        let coded = if before < 0 { -step } else { step };
        let code = DC[before.unsigned_abs().min(3) as usize];
        bits.code(code, signed(coded));
        before = step;
    }
    let (mut run, mut last_run, mut last_level) = (0_u32, 4_u32, 1_u32);
    let mut count = 0;
    for group in rest.chunks(8) {
        if group.iter().fold(0, |any, level| any | level) == 0 {
            run += group.len() as u32;
            continue;
        }
        for &level in group {
            if level == 0 {
                run += 1;
                continue;
            }
            bits.code(RUN[last_run.min(15) as usize], run);
            let size = level.unsigned_abs() - 1;
            bits.code(LEVEL[last_level.min(8) as usize], size);
            bits.put(u32::from(level < 0), 1);
            (last_run, last_level, run) = (run, size, 0);
            count += 1;
        }
    }
    bits.align();
    count
}

/// The alpha of a slice, exactly (sections 5.3.3 and 7.1.2).
fn write_alpha(bits: &mut Bits, values: impl Iterator<Item = u16>) {
    let mut run_of = |value: u16, before: i32, run: u32| {
        let step = i32::from(value) - before;
        if (1..=64).contains(&step.abs()) {
            let sign = u32::from(step < 0);
            bits.put((step.unsigned_abs() - 1) << 1 | sign, 8);
        } else {
            bits.put(1 << 16 | step as u32 & 0xFFFF, 17);
        }
        match run {
            1 => bits.put(1, 1),
            2..=16 => bits.put(run - 1, 5),
            _ => bits.put(run - 1, 16),
        }
    };
    let (mut before, mut now, mut run) = (-1, None, 0);
    for value in values {
        if now == Some(value) && run < 2048 {
            run += 1;
            continue;
        }
        if let Some(value) = now {
            run_of(value, before, run);
            before = i32::from(value);
        }
        (now, run) = (Some(value), 1);
    }
    if let Some(value) = now {
        run_of(value, before, run);
    }
    bits.align();
}

/// The cosine transform of a block down its columns, all eight at once.
fn transform(block: &mut [[f32; 8]; 8]) {
    // cos(k * pi / 16) / 2 for k from 1 to 7.
    const C: [f32; 8] = [
        0.353_553_4,
        0.490_392_64,
        0.461_939_77,
        0.415_734_8,
        0.353_553_4,
        0.277_785_12,
        0.191_341_72,
        0.097_545_16,
    ];
    let x = *block;
    for i in 0..8 {
        let sum = [
            x[0][i] + x[7][i],
            x[1][i] + x[6][i],
            x[2][i] + x[5][i],
            x[3][i] + x[4][i],
        ];
        let gap = [
            x[0][i] - x[7][i],
            x[1][i] - x[6][i],
            x[2][i] - x[5][i],
            x[3][i] - x[4][i],
        ];
        let (outer, inner) = (sum[0] + sum[3], sum[1] + sum[2]);
        let (wide, thin) = (sum[0] - sum[3], sum[1] - sum[2]);
        block[0][i] = C[4] * (outer + inner);
        block[4][i] = C[4] * (outer - inner);
        block[2][i] = C[2] * wide + C[6] * thin;
        block[6][i] = C[6] * wide - C[2] * thin;
        block[1][i] = C[1] * gap[0] + C[3] * gap[1] + C[5] * gap[2] + C[7] * gap[3];
        block[3][i] = C[3] * gap[0] - C[7] * gap[1] - C[1] * gap[2] - C[5] * gap[3];
        block[5][i] = C[5] * gap[0] - C[1] * gap[1] + C[7] * gap[2] + C[3] * gap[3];
        block[7][i] = C[7] * gap[0] - C[5] * gap[1] + C[3] * gap[2] - C[1] * gap[3];
    }
}

fn turned(block: &[[f32; 8]; 8]) -> [[f32; 8]; 8] {
    std::array::from_fn(|y| std::array::from_fn(|x| block[x][y]))
}

/// The work on one row of macroblocks, kept for the next frame.
#[derive(Default)]
struct Row {
    /// Coefficients, slice after slice, in the order they are written.
    coefficients: Vec<f32>,
    /// The finished alpha of all slices, and where each ends.
    alpha: Vec<u8>,
    alpha_ends: Vec<usize>,
    /// The finished slices and the size of each.
    slices: Vec<u8>,
    sizes: Vec<usize>,
    /// Coefficients other than zero.
    count: usize,
    /// The bytes of colour alone.
    colour: usize,
}

/// Encodes the frames of one movie.
pub struct ProRes {
    profile: ProResProfile,
    width: usize,
    height: usize,
    rate: (u32, u32),
    rows: Vec<Row>,
    threads: usize,
}

impl std::fmt::Debug for ProRes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProRes")
            .field("profile", &self.profile)
            .field("size", &(self.width, self.height))
            .finish_non_exhaustive()
    }
}

impl ProRes {
    /// An encoder for pictures of `width` by `height`, each 1 to 65535,
    /// shown `rate.0 / rate.1` times a second.
    #[must_use]
    pub fn new(profile: ProResProfile, width: u32, height: u32, rate: (u32, u32)) -> Self {
        let rows = (height as usize).div_ceil(16);
        Self {
            profile,
            width: width as usize,
            height: height as usize,
            rate,
            rows: std::iter::repeat_with(Row::default).take(rows).collect(),
            threads: std::thread::available_parallelism()
                .map_or(1, usize::from)
                .min(rows),
        }
    }

    fn across(&self) -> usize {
        self.width.div_ceil(16)
    }

    /// The sizes of the slices of every row, in macroblocks: as many of
    /// eight as fit, then four, two and one.
    fn slices(&self) -> impl Iterator<Item = usize> + use<> {
        let across = self.across();
        let rest = [4, 2, 1].into_iter().filter(move |size| across & size != 0);
        std::iter::repeat_n(8, across / 8).chain(rest)
    }

    /// The blocks of each colour difference in a macroblock.
    fn chroma_blocks(&self) -> usize {
        match self.profile {
            ProResProfile::Hq422 => 2,
            ProResProfile::P4444 => 4,
        }
    }

    /// Encodes a picture of 8-bit, 16-bit or float RGBA.
    ///
    /// # Errors
    /// A picture of another size or kind.
    pub fn encode_tile(&mut self, frame: &RasterTile2D) -> Result<Vec<u8>, MovieError> {
        if (frame.width() as usize, frame.height() as usize) != (self.width, self.height) {
            return Err(MovieError::WrongSize);
        }
        if frame.format().channels() != 4 {
            return Err(MovieError::NoPixels);
        }
        let deep = frame.fine().and_then(|_| frame.samples16());
        let pixels = match (&deep, frame.pixels()) {
            (Some(samples), _) => FramePixels::U16(samples),
            (None, PixelStorage::U8(bytes)) => FramePixels::U8(bytes),
            (None, PixelStorage::F32(samples)) => FramePixels::F32(samples),
        };
        self.encode(pixels).ok_or(MovieError::WrongSize)
    }

    /// Encodes one frame, or `None` when `pixels` has another size.
    #[must_use]
    pub fn encode(&mut self, pixels: FramePixels<'_>) -> Option<Vec<u8>> {
        if pixels.len() != self.width * self.height * 4 {
            return None;
        }
        self.each_row(|encoder, y, row| encoder.prepare(pixels, y, row));
        let most = self.profile.most_bytes(self.across() * self.rows.len());
        // The finest scale that fits: 1 for a drawing, found by halving
        // the way between one that does and one that does not otherwise.
        let mut scale = 1;
        let (mut too_fine, mut fits) = (0, None);
        let mut written = 0;
        loop {
            if written != scale {
                self.write_at(scale);
                written = scale;
            }
            let colour: usize = self.rows.iter().map(|row| row.colour).sum();
            let largest = self.rows.iter().flat_map(|row| &row.sizes).max();
            let over = colour as f64 / most as f64;
            if over > 1.0 || largest > Some(&usize::from(u16::MAX)) {
                too_fine = scale;
            } else {
                fits = Some(scale);
            }
            scale = match fits {
                // Close enough: another step would gain under 0.6 dB.
                Some(fits) if fits - too_fine <= 1 + fits / 16 => break,
                Some(fits) => (fits + too_fine).div_ceil(2),
                None if too_fine >= 224 => break,
                None => {
                    // Doubling the scale saves about a bit of every
                    // coefficient that is not zero.
                    let count: usize = self.rows.iter().map(|row| row.count).sum();
                    let extra = (colour.saturating_sub(most) * 8) as f64;
                    let guess = f64::from(scale) * (extra / count.max(1) as f64).exp2();
                    (guess.ceil() as u32).clamp(scale + 1, 224)
                }
            };
        }
        let scale = fits.unwrap_or(224);
        if written != scale {
            self.write_at(scale);
        }
        Some(self.assemble())
    }

    fn write_at(&mut self, scale: u32) {
        self.each_row(|encoder, _, row| encoder.write_row(scale, row));
    }

    /// Runs `work` for every row, on as many threads as there are cores.
    fn each_row(&mut self, work: impl Fn(&Self, usize, &mut Row) + Sync) {
        let mut rows = std::mem::take(&mut self.rows);
        let encoder = &*self;
        if encoder.threads <= 1 {
            for (y, row) in rows.iter_mut().enumerate() {
                work(encoder, y, row);
            }
        } else {
            let places: Vec<Mutex<&mut Row>> = rows.iter_mut().map(Mutex::new).collect();
            let next = AtomicUsize::new(0);
            std::thread::scope(|scope| {
                for _ in 0..encoder.threads {
                    scope.spawn(|| {
                        while let Some((y, row)) = {
                            let y = next.fetch_add(1, Ordering::Relaxed);
                            places.get(y).map(|row| (y, row))
                        } {
                            if let Ok(mut row) = row.lock() {
                                work(encoder, y, &mut row);
                            }
                        }
                    });
                }
            });
        }
        self.rows = rows;
    }

    /// Turns a row of macroblocks into coefficients, and writes its alpha.
    fn prepare(&self, pixels: FramePixels<'_>, y: usize, row: &mut Row) {
        let wide = self.across() * 16;
        let alpha = self.profile.has_alpha();
        let mut line = [(); 4].map(|()| vec![0.0_f32; wide]);
        let mut planes = [(); 3].map(|()| vec![0.0_f32; wide * 16]);
        let mut opacity: Vec<u16> = Vec::new();
        for inside in 0..16 {
            let at = (y * 16 + inside).min(self.height - 1);
            pixels.row(at, self.width, &mut line);
            let [r, g, b, a] = &mut line;
            if alpha {
                // Rows below the picture have no alpha.
                if y * 16 + inside < self.height {
                    opacity.extend(a.iter().map(|a| (a * 65535.0).round() as u16));
                }
            } else {
                for (((r, g), b), a) in r.iter_mut().zip(&mut *g).zip(&mut *b).zip(&*a) {
                    let white = 1.0 - a;
                    *r = *r * a + white;
                    *g = *g * a + white;
                    *b = *b * a + white;
                }
            }
            // BT.709, in video range, on a scale of 512 steps around 0
            // (section 7.5.1).
            const KR: f32 = 0.2126;
            const KB: f32 = 0.0722;
            const KG: f32 = 1.0 - KR - KB;
            let row = inside * wide..(inside + 1) * wide;
            let [luma, blue, red] = &mut planes;
            let out = luma[row.clone()]
                .iter_mut()
                .zip(&mut blue[row.clone()])
                .zip(&mut red[row]);
            for ((((luma, blue), red), r), (g, b)) in out.zip(&*r).zip(g.iter().zip(&*b)) {
                let light = KR * r + KG * g + KB * b;
                *luma = 438.0 * light - 224.0;
                *blue = (b - light) * (448.0 / (2.0 * (1.0 - KB)));
                *red = (r - light) * (448.0 / (2.0 * (1.0 - KR)));
            }
        }
        let halved = self.profile == ProResProfile::Hq422;
        if halved {
            for plane in &mut planes[1..] {
                *plane = halve(plane, wide);
            }
        }
        row.coefficients
            .resize(wide * 16 * if halved { 2 } else { 3 }, 0.0);
        row.alpha.clear();
        row.alpha_ends.clear();
        let mut left = 0;
        let mut out = &mut row.coefficients[..];
        let mut bits = Bits {
            out: std::mem::take(&mut row.alpha),
            ..Bits::default()
        };
        for size in self.slices() {
            for (component, plane) in planes.iter().enumerate() {
                let chroma = component > 0;
                let blocks = if chroma { self.chroma_blocks() } else { 4 };
                let part;
                (part, out) = out.split_at_mut(size * blocks * 64);
                let half = usize::from(chroma && halved);
                for block in 0..size * blocks {
                    // Figures 6, 7 and 8: brightness goes across first,
                    // colour down first.
                    let (macroblock, inside) = (block / blocks, block % blocks);
                    let (x, down) = match (chroma, halved) {
                        (false, _) => (inside % 2, inside / 2),
                        (true, true) => (0, inside),
                        (true, false) => (inside / 2, inside % 2),
                    };
                    let x = (left + macroblock) * (16 >> half) + x * 8;
                    let stride = wide >> half;
                    let mut pixels = [[0.0; 8]; 8];
                    for (line, into) in pixels.iter_mut().enumerate() {
                        let from = (down * 8 + line) * stride + x;
                        into.copy_from_slice(&plane[from..from + 8]);
                    }
                    transform(&mut pixels);
                    let mut turned = turned(&pixels);
                    transform(&mut turned);
                    // Still turned: the outer index goes across.
                    for (across, column) in turned.iter().enumerate() {
                        for (down, value) in column.iter().enumerate() {
                            let place = usize::from(SCAN[down][across]);
                            part[place * size * blocks + block] = *value;
                        }
                    }
                }
            }
            if alpha {
                let rows = opacity.chunks_exact(wide);
                let slice = left * 16..(left + size) * 16;
                write_alpha(
                    &mut bits,
                    rows.flat_map(|row| row[slice.clone()].iter().copied()),
                );
                row.alpha_ends.push(bits.out.len());
            }
            left += size;
        }
        row.alpha = bits.out;
    }

    /// Writes the slices of a row at a scale factor of 1 to 224 (section
    /// 5.3). The weights of the coefficients are the format's own, all 4.
    fn write_row(&self, scale: u32, row: &mut Row) {
        let alpha = self.profile.has_alpha();
        // Table 15; a level is then worth half the factor.
        let factor = if scale > 128 { scale * 4 - 384 } else { scale };
        let steps = 2.0 / factor as f32;
        let mut bits = Bits {
            out: std::mem::take(&mut row.slices),
            ..Bits::default()
        };
        bits.out.clear();
        row.sizes.clear();
        (row.count, row.colour) = (0, 0);
        let mut levels: Vec<i32> = Vec::with_capacity(8 * 4 * 64);
        let mut coefficients = &row.coefficients[..];
        for (at, size) in self.slices().enumerate() {
            let start = bits.out.len();
            let head: u8 = if alpha { 8 } else { 6 };
            bits.out.extend_from_slice(&[head << 3, scale as u8]);
            bits.out.resize(start + usize::from(head), 0);
            let mut from = bits.out.len();
            for component in 0..3 {
                let blocks = size
                    * if component == 0 {
                        4
                    } else {
                        self.chroma_blocks()
                    };
                let part;
                (part, coefficients) = coefficients.split_at(blocks * 64);
                levels.clear();
                levels.extend(part.iter().map(|value| {
                    let value = value * steps;
                    (value + 0.5_f32.copysign(value)) as i32
                }));
                row.count += write_coefficients(&mut bits, &levels, blocks);
                let long = bits.out.len() - from;
                // The last one is what is left where there is no alpha.
                if component < 2 || alpha {
                    let field = start + 2 + component * 2;
                    bits.out[field..field + 2].copy_from_slice(&(long as u16).to_be_bytes());
                }
                row.colour += long;
                from = bits.out.len();
            }
            if alpha {
                let begin = if at == 0 { 0 } else { row.alpha_ends[at - 1] };
                bits.out
                    .extend_from_slice(&row.alpha[begin..row.alpha_ends[at]]);
            }
            row.sizes.push(bits.out.len() - start);
        }
        row.slices = bits.out;
    }

    /// The whole frame: its header, the sizes of the slices and the
    /// slices (sections 5.1 and 5.2).
    fn assemble(&self) -> Vec<u8> {
        let count: usize = self.rows.iter().map(|row| row.sizes.len()).sum();
        let data: usize = self.rows.iter().map(|row| row.slices.len()).sum();
        let picture = 8 + count * 2 + data;
        let whole = 8 + 20 + picture;
        let alpha = self.profile.has_alpha();
        let mut out = Vec::with_capacity(whole);
        out.extend_from_slice(&(whole as u32).to_be_bytes());
        out.extend_from_slice(b"icpf");
        out.extend_from_slice(&20_u16.to_be_bytes());
        // Version 1 of the bitstream is needed for full colour and alpha.
        out.extend_from_slice(&[0, u8::from(alpha)]);
        out.extend_from_slice(b"sue0");
        out.extend_from_slice(&(self.width as u16).to_be_bytes());
        out.extend_from_slice(&(self.height as u16).to_be_bytes());
        // 4:2:2 or 4:4:4 and progressive; square pixels and the rate;
        // BT.709 colours, curve and matrix; 16-bit alpha or none; no
        // weights of our own.
        let format = if alpha { 0xC0 } else { 0x80 };
        let rate = 1 << 4 | self.rate_code();
        out.extend_from_slice(&[format, rate, 1, 1, 1, u8::from(alpha) << 1, 0, 0]);
        out.push(8 << 3);
        out.extend_from_slice(&(picture as u32).to_be_bytes());
        let counted = u16::try_from(count).unwrap_or(0);
        out.extend_from_slice(&counted.to_be_bytes());
        // Slices of up to 2^3 macroblocks.
        out.push(3 << 4);
        for row in &self.rows {
            for size in &row.sizes {
                out.extend_from_slice(&(*size as u16).to_be_bytes());
            }
        }
        for row in &self.rows {
            out.extend_from_slice(&row.slices);
        }
        debug_assert_eq!(out.len(), whole);
        out
    }

    /// Table 4: the rates that have a number of their own.
    fn rate_code(&self) -> u8 {
        let (over, under) = (u64::from(self.rate.0), u64::from(self.rate.1));
        let same = |n: u64, d: u64| over * d == n * under;
        [
            (24_000, 1001),
            (24, 1),
            (25, 1),
            (30_000, 1001),
            (30, 1),
            (50, 1),
            (60_000, 1001),
            (60, 1),
            (100, 1),
            (120_000, 1001),
            (120, 1),
        ]
        .into_iter()
        .position(|(n, d)| same(n, d))
        .map_or(0, |at| at as u8 + 1)
    }
}

/// Half as many samples across, each where the even ones were.
fn halve(plane: &[f32], wide: usize) -> Vec<f32> {
    let mut out = Vec::with_capacity(plane.len() / 2);
    for row in plane.chunks_exact(wide) {
        out.extend((0..wide / 2).map(|x| {
            let at = x * 2;
            (row[at.saturating_sub(1)] + 2.0 * row[at] + row[at + 1]) / 4.0
        }));
    }
    out
}
