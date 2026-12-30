//! A plain decoder written from the same document, and what comes back
//! through it.

use super::*;

/// Bits, the highest first.
struct Reader<'a> {
    data: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn bit(&mut self) -> u32 {
        let bit = self.data[self.at / 8] >> (7 - self.at % 8) & 1;
        self.at += 1;
        u32::from(bit)
    }

    fn take(&mut self, count: u32) -> u32 {
        (0..count).fold(0, |value, _| value << 1 | self.bit())
    }

    fn code(&mut self, code: Code) -> u32 {
        let mut zeros = 0;
        while self.bit() == 0 {
            zeros += 1;
        }
        let last = u32::from(code.last);
        if zeros <= last {
            zeros << code.rice | self.take(u32::from(code.rice))
        } else {
            let long = zeros - last - 1 + u32::from(code.exp);
            let value = 1 << long | self.take(long);
            value - (1 << code.exp) + ((last + 1) << code.rice)
        }
    }

    /// `endOfData` of section 5.
    fn done(&self) -> bool {
        let left = self.data.len() * 8 - self.at;
        left < 32 && (self.at..self.at + left).all(|at| self.data[at / 8] >> (7 - at % 8) & 1 == 0)
    }
}

fn unsigned(symbol: u32) -> i32 {
    let half = (symbol / 2) as i32;
    if symbol.is_multiple_of(2) {
        half
    } else {
        -half - 1
    }
}

fn read_coefficients(data: &[u8], blocks: usize) -> Vec<i32> {
    let mut bits = Reader { data, at: 0 };
    let mut out = vec![unsigned(bits.code(FIRST_DC))];
    let mut before = 3_i32;
    while out.len() < blocks {
        let step = unsigned(bits.code(DC[before.unsigned_abs().min(3) as usize]));
        before = if before < 0 { -step } else { step };
        out.push(out[out.len() - 1] + before);
    }
    let (mut run, mut level) = (4, 1);
    while !bits.done() {
        run = bits.code(RUN[run.min(15) as usize]);
        out.extend(std::iter::repeat_n(0, run as usize));
        level = bits.code(LEVEL[level.min(8) as usize]);
        let size = level as i32 + 1;
        out.push(if bits.bit() == 1 { -size } else { size });
    }
    assert!(out.len() <= blocks * 64);
    out.resize(blocks * 64, 0);
    out
}

fn read_alpha(data: &[u8], count: usize) -> Vec<u16> {
    let mut bits = Reader { data, at: 0 };
    let mut out = Vec::new();
    let mut value = -1_i32;
    while out.len() < count {
        value = if bits.bit() == 1 {
            value.wrapping_add(bits.take(16) as i32) & 0xFFFF
        } else {
            let size = bits.take(6) as i32 + 1;
            value + if bits.bit() == 1 { -size } else { size }
        };
        let run = if bits.bit() == 1 {
            1
        } else {
            match bits.take(4) {
                0 => bits.take(11) + 1,
                short => short + 1,
            }
        };
        out.extend(std::iter::repeat_n(value as u16, run as usize));
    }
    assert_eq!(out.len(), count);
    out
}

fn inverse(block: &[[f64; 8]; 8]) -> [[f64; 8]; 8] {
    use std::f64::consts::PI;
    let wave: [[f64; 8]; 8] = std::array::from_fn(|k| {
        let scale = if k == 0 { 0.5_f64.sqrt() } else { 1.0 };
        std::array::from_fn(|x| scale / 2.0 * ((2 * x + 1) as f64 * k as f64 * PI / 16.0).cos())
    });
    let down: [[f64; 8]; 8] = std::array::from_fn(|y| {
        std::array::from_fn(|u| (0..8).map(|v| wave[v][y] * block[v][u]).sum())
    });
    std::array::from_fn(|y| std::array::from_fn(|x| (0..8).map(|u| wave[u][x] * down[y][u]).sum()))
}

/// A decoded picture: Y, Cb and Cr in 0 to 255 with the fraction kept,
/// and the alpha.
pub(in crate::video) struct Decoded {
    pub planes: [Vec<f64>; 3],
    /// The width of each plane.
    pub wide: [usize; 3],
    pub alpha: Vec<u16>,
    pub scale: u8,
}

fn be(data: &[u8], at: usize) -> usize {
    usize::from(u16::from_be_bytes([data[at], data[at + 1]]))
}

pub(in crate::video) fn decode(frame: &[u8]) -> Decoded {
    let size = u32::from_be_bytes(frame[..4].try_into().unwrap()) as usize;
    assert_eq!(size, frame.len());
    assert_eq!(&frame[4..8], b"icpf");
    let head = &frame[8..];
    let (width, height) = (be(head, 8), be(head, 10));
    let full = head[12] >> 6 == 3;
    let alpha = head[17] & 15 == 2;
    assert_eq!(head[3], u8::from(full), "bitstream version");
    let picture = &head[be(head, 0)..];
    assert_eq!(
        u32::from_be_bytes(picture[1..5].try_into().unwrap()) as usize,
        picture.len()
    );
    let slice_size = 1 << (picture[7] >> 4 & 3);
    let (across, down) = (width.div_ceil(16), height.div_ceil(16));
    let mut sizes = Vec::new();
    let mut left = across;
    let mut wide = slice_size;
    while left > 0 {
        while left >= wide {
            sizes.push(wide);
            left -= wide;
        }
        wide /= 2;
    }
    assert_eq!(be(picture, 5), sizes.len() * down);
    let table = &picture[usize::from(picture[0] >> 3)..];
    let mut at = sizes.len() * down * 2;
    let half = if full { 1 } else { 2 };
    let stride = [across * 16, across * 16 / half, across * 16 / half];
    let mut planes = stride.map(|stride| vec![0.0; stride * down * 16]);
    let mut opacity = vec![0; width * height];
    let mut scale = 0;
    for row in 0..down {
        let mut left = 0;
        for (index, &size) in sizes.iter().enumerate() {
            let long = be(table, (row * sizes.len() + index) * 2);
            let slice = &table[at..at + long];
            at += long;
            let head = usize::from(slice[0] >> 3);
            assert_eq!(head, if alpha { 8 } else { 6 });
            scale = slice[1];
            let factor = match i32::from(scale) {
                low @ 1..=128 => low,
                high => 128 + 4 * (high - 128),
            };
            let (y, cb) = (be(slice, 2), be(slice, 4));
            let cr = if alpha {
                be(slice, 6)
            } else {
                long - head - y - cb
            };
            let mut from = head;
            for (component, bytes) in [y, cb, cr].into_iter().enumerate() {
                let each = if component == 0 || full { 4 } else { 2 };
                let blocks = each * size;
                let levels = read_coefficients(&slice[from..from + bytes], blocks);
                from += bytes;
                for block in 0..blocks {
                    let values = std::array::from_fn(|v| {
                        std::array::from_fn(|u| {
                            let level = levels[usize::from(SCAN[v][u]) * blocks + block];
                            f64::from(level * 4 * factor) / 8.0
                        })
                    });
                    let pixels = inverse(&values);
                    let (x, y) = match (component, full, block % each) {
                        (0, _, b) => (b % 2, b / 2),
                        (_, false, b) => (0, b),
                        (_, true, b) => (b / 2, b % 2),
                    };
                    let mb = if component == 0 { 16 } else { 16 / half };
                    let x = (left + block / each) * mb + x * 8;
                    let y = row * 16 + y * 8;
                    for (j, line) in pixels.iter().enumerate() {
                        for (i, value) in line.iter().enumerate() {
                            planes[component][(y + j) * stride[component] + x + i] =
                                (value + 256.0) / 2.0;
                        }
                    }
                }
            }
            if alpha {
                let lines = (height - row * 16).min(16);
                let values = read_alpha(&slice[from..], size * 16 * lines);
                for (at, value) in values.into_iter().enumerate() {
                    let x = left * 16 + at % (size * 16);
                    let y = row * 16 + at / (size * 16);
                    if x < width {
                        opacity[y * width + x] = value;
                    }
                }
            }
            left += size;
        }
    }
    assert_eq!(at, table.len());
    Decoded {
        planes,
        wide: stride,
        alpha: opacity,
        scale,
    }
}

/// Y, Cb and Cr of an opaque pixel, in 0 to 255 with the fraction kept.
pub(in crate::video) fn wanted(rgb: [f64; 3]) -> [f64; 3] {
    let [r, g, b] = rgb;
    let light = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    [
        16.0 + 219.0 * light,
        128.0 + 224.0 * (b - light) / 1.8556,
        128.0 + 224.0 * (r - light) / 1.5748,
    ]
}

/// The peak signal to noise ratio of the decoded colours, in decibels,
/// where `value` tells the picture's pixels.
fn quality(decoded: &Decoded, size: [usize; 2], value: impl Fn(usize, usize) -> [f64; 3]) -> f64 {
    let mut sum = 0.0;
    let mut count = 0;
    let half = decoded.wide[0] / decoded.wide[1];
    for y in 0..size[1] {
        for x in 0..size[0] {
            let want = wanted(value(x, y));
            sum += (decoded.planes[0][y * decoded.wide[0] + x] - want[0]).powi(2);
            count += 1;
            if half == 1 {
                for (plane, want) in want.iter().enumerate().skip(1) {
                    let got = decoded.planes[plane][y * decoded.wide[plane] + x];
                    sum += (got - want).powi(2);
                    count += 1;
                }
            }
        }
    }
    10.0 * (255.0_f64.powi(2) / (sum / f64::from(count)).max(1e-12)).log10()
}

/// The test pictures, 8 bits deep.
pub(in crate::video) fn sample(kind: &str, x: usize, y: usize) -> [u8; 4] {
    let mut hash = (x as u32).wrapping_mul(0x9E37_79B1) ^ (y as u32).wrapping_mul(0x85EB_CA77);
    hash = (hash ^ hash >> 15).wrapping_mul(0xC2B2_AE3D);
    hash ^= hash >> 13;
    let [a, b, c, _] = hash.to_le_bytes();
    let ring = (x as f32 % 160.0 - 80.0).hypot(y as f32 % 120.0 - 60.0);
    let line = (ring - 45.0).abs() < 1.5 || (x + 2 * y) % 150 < 4;
    match kind {
        "flat" => [[230, 120, 60, 255], [20, 40, 200, 255]][(x / 40 + y / 40) % 2],
        "gradient" => [
            (x * 255 / 200).min(255) as u8,
            (y * 255 / 120).min(255) as u8,
            128,
            255,
        ],
        "lines" if line => [12, 12, 16, 255],
        "lines" => [250, 248, 240, 255],
        // A soft painting with film grain, and grain alone.
        "grain" => {
            let grain = i32::from(a % 23) - 11;
            let soft = [90 + x as i32 / 12, 60 + y as i32 / 6, 150 - x as i32 / 16];
            let [r, g, b] = soft.map(|value| (value + grain).clamp(0, 255) as u8);
            [r, g, b, 255]
        }
        "noise" => [a, b, c, 255],
        _ => unreachable!("{kind}"),
    }
}

fn frame(kind: &str, size: [usize; 2]) -> Vec<u8> {
    (0..size[1])
        .flat_map(|y| (0..size[0]).flat_map(move |x| sample(kind, x, y)))
        .collect()
}

#[test]
fn colours_come_back_through_a_decoder_of_the_document() {
    // Odd and tiny sizes, and widths with slices of every size.
    for size in [[200, 120], [203, 77], [1, 1], [17, 16], [240, 33]] {
        for profile in [ProResProfile::Hq422, ProResProfile::P4444] {
            for (kind, least) in [
                ("flat", 63.0),
                ("gradient", 63.0),
                ("lines", 60.0),
                ("grain", 41.0),
                ("noise", 29.0),
            ] {
                let mut encoder = ProRes::new(profile, size[0] as u32, size[1] as u32, (24, 1));
                let data = encoder.encode(FramePixels::U8(&frame(kind, size))).unwrap();
                let decoded = decode(&data);
                let value = |x, y| {
                    let [r, g, b, _] = sample(kind, x, y);
                    [r, g, b].map(|channel| f64::from(channel) / 255.0)
                };
                let quality = quality(&decoded, size, value);
                println!(
                    "{kind} {size:?} {profile:?}: {quality:.1} dB, {} bytes, scale {}",
                    data.len(),
                    decoded.scale
                );
                assert!(
                    quality > least,
                    "{kind} {size:?} {profile:?}: {quality:.1} dB"
                );
                let blocks = size[0].div_ceil(16) * size[1].div_ceil(16);
                let most = profile.most_bytes(blocks) + blocks * 40 + 200;
                assert!(data.len() < most, "{kind}: {} of {most}", data.len());
                if !["grain", "noise"].contains(&kind) {
                    assert_eq!(decoded.scale, 1, "{kind}: as fine as it gets");
                }
            }
        }
    }
}

#[test]
fn alpha_is_exact_and_deeper_pictures_keep_their_depth() {
    let (w, h) = (90_usize, 35_usize);
    let mut pixels = Vec::new();
    for y in 0..h {
        for x in 0..w {
            // A slow ramp only 16 bits can hold, over every kind of alpha:
            // long runs, small steps and jumps.
            let value = (20_000 + x * 11 + y * 17) as u16;
            let alpha = match y {
                0..12 => 0,
                12..20 => u16::MAX,
                20..28 => (x * 29) as u16,
                _ => ((x * 7919 + y * 104_729) % 65_536) as u16,
            };
            pixels.extend([value, value + 900, value / 2, alpha]);
        }
    }
    let mut encoder = ProRes::new(ProResProfile::P4444, w as u32, h as u32, (24, 1));
    let whole = decode(&encoder.encode(FramePixels::U16(&pixels)).unwrap());
    let want: Vec<u16> = pixels.iter().skip(3).step_by(4).copied().collect();
    assert!(whole.alpha == want, "the alpha is lossless");
    let value = |x: usize, y: usize| {
        let at = (y * w + x) * 4;
        [pixels[at], pixels[at + 1], pixels[at + 2]].map(|value| f64::from(value) / 65_535.0)
    };
    let deep = quality(&whole, [w, h], value);
    assert!(deep > 63.0, "{deep:.1} dB");
    // Floats of the same picture give the same file.
    let floats: Vec<f32> = pixels
        .iter()
        .map(|value| (f64::from(*value) / 65_535.0) as f32)
        .collect();
    let float = decode(&encoder.encode(FramePixels::F32(&floats)).unwrap());
    assert!(float.alpha == want);
    assert!((quality(&float, [w, h], value) - deep).abs() < 0.1);
    // A wrong length is refused.
    assert!(encoder.encode(FramePixels::U16(&pixels[4..])).is_none());
}

#[test]
fn an_opaque_movie_lays_see_through_pixels_over_white() {
    let mut encoder = ProRes::new(ProResProfile::Hq422, 16, 16, (24, 1));
    let pixels = [200_u8, 0, 0, 0].repeat(256);
    let clear = decode(&encoder.encode(FramePixels::U8(&pixels)).unwrap());
    assert!((clear.planes[0][0] - 235.0).abs() < 0.1);
    assert!((clear.planes[1][0] - 128.0).abs() < 0.1);
}

#[test]
fn a_float_that_is_no_number_spoils_nothing_else() {
    let mut encoder = ProRes::new(ProResProfile::P4444, 32, 16, (24, 1));
    let mut pixels = [0.5_f32, 0.5, 0.5, 1.0].repeat(32 * 16);
    pixels[0] = f32::NAN;
    pixels[4] = f32::INFINITY;
    pixels[8] = -3.0;
    let out = decode(&encoder.encode(FramePixels::F32(&pixels)).unwrap());
    assert!((out.planes[0][31] - 125.5).abs() < 0.2);
}

#[test]
fn every_codeword_reads_back() {
    let codes = DC.iter().chain(&RUN).chain(&LEVEL).chain([&FIRST_DC]);
    for code in codes {
        let mut bits = Bits::default();
        let values = || (0..300).chain([1023, 4096, 8191, 16_383, 65_535]);
        for value in values() {
            bits.code(*code, value);
        }
        bits.align();
        let mut reader = Reader {
            data: &bits.out,
            at: 0,
        };
        for value in values() {
            assert_eq!(reader.code(*code), value);
        }
        assert!(reader.done());
    }
    for value in -40..40 {
        assert_eq!(unsigned(signed(value)), value);
    }
}

/// How long a frame takes: `cargo test --release -p sue-io --lib
/// prores_speed -- --ignored --nocapture`.
#[test]
#[ignore = "a measurement"]
fn prores_speed() {
    let size = [1920, 1080];
    for profile in [ProResProfile::Hq422, ProResProfile::P4444] {
        for kind in ["flat", "gradient", "lines", "grain", "noise"] {
            let pixels = frame(kind, size);
            let mut encoder = ProRes::new(profile, 1920, 1080, (24, 1));
            for threads in [1, encoder.threads] {
                encoder.threads = threads;
                let begin = sue_core::clock::Instant::now();
                let mut bytes = 0;
                for _ in 0..12 {
                    bytes = encoder.encode(FramePixels::U8(&pixels)).unwrap().len();
                }
                let each = begin.elapsed().as_secs_f64() / 12.0 * 1000.0;
                println!("{profile:?} {kind} {threads} threads: {each:.1} ms, {bytes} bytes");
            }
        }
    }
}

#[test]
fn a_picture_of_16_bits_is_encoded_from_all_of_them() {
    let samples: Vec<u16> = (0..64 * 32)
        .flat_map(|i: u16| {
            [
                20_000 + i,
                21_000 + i % 64 * 9,
                30_000 - i,
                u16::MAX - i % 200,
            ]
        })
        .collect();
    let tile =
        RasterTile2D::from_samples16(64, 32, sue_core::PixelFormat::Rgba8, &samples).unwrap();
    let mut encoder = ProRes::new(ProResProfile::P4444, 64, 32, (24, 1));
    // One value in 257 is kept a step lower.
    let samples = tile.samples16().unwrap();
    let whole = encoder.encode(FramePixels::U16(&samples)).unwrap();
    assert!(encoder.encode_tile(&tile).unwrap() == whole);
    let rounded = FramePixels::U8(tile.bytes().unwrap());
    assert!(encoder.encode(rounded).unwrap() != whole);
}
