//! The faster filters against the plain loops they replaced, byte for
//! byte: the directional blurs, the distortions, Lens Blur, the box
//! blurs, Smart Smoothing and the per-pixel filters, alone and with a
//! selection, on layers large enough to be spread over the cores.

use super::*;
use crate::select::{Op, Selection};

/// A layer with smooth color, speckles, clear and half clear parts.
fn layer([w, h]: [u32; 2], seed: u32) -> Vec<u8> {
    let mut out = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let mut hash = x.wrapping_mul(0x9E37_79B9) ^ y.wrapping_mul(0x85EB_CA6B) ^ seed;
            hash ^= hash >> 13;
            hash = hash.wrapping_mul(0x5BD1_E995);
            hash ^= hash >> 15;
            let mut rgba = [
                (x * 255 / w) as u8,
                (y * 255 / h) as u8,
                (hash & 0xFF) as u8,
                255,
            ];
            if (x / 23 + y / 17) % 5 == 0 {
                rgba[3] = 0;
            } else if x % 31 < 6 {
                rgba[3] = (hash >> 8) as u8;
            }
            out.extend_from_slice(&rgba);
        }
    }
    out
}

/// The directional blurs as they were: every sample through
/// `warp::sample`, one pixel after another.
fn old_along(
    pixels: &mut [u8],
    width: u32,
    height: u32,
    steps: i32,
    at: impl Fn(f32, f32, f32) -> (f32, f32),
) {
    let source = pixels.to_vec();
    let steps = steps.max(1);
    for y in 0..height {
        for x in 0..width {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let mut sum = [0.0_f32; 4];
            for step in -steps..=steps {
                let (sx, sy) = at(px, py, step as f32 / steps as f32);
                let sample = crate::warp::sample(&source, width, height, sx, sy);
                let alpha = f32::from(sample[3]) / 255.0;
                for channel in 0..3 {
                    sum[channel] += f32::from(sample[channel]) * alpha;
                }
                sum[3] += alpha;
            }
            let count = (steps * 2 + 1) as f32;
            let index = ((y * width + x) * 4) as usize;
            if sum[3] > 0.0 {
                for channel in 0..3 {
                    pixels[index + channel] =
                        (sum[channel] / sum[3]).round().clamp(0.0, 255.0) as u8;
                }
            }
            pixels[index + 3] = (sum[3] / count * 255.0).round().clamp(0.0, 255.0) as u8;
        }
    }
}

fn old_remap(pixels: &mut [u8], width: u32, height: u32, from: impl Fn(f32, f32) -> (f32, f32)) {
    let source = pixels.to_vec();
    for y in 0..height {
        for x in 0..width {
            let (sx, sy) = from(x as f32 + 0.5, y as f32 + 0.5);
            let at = ((y * width + x) * 4) as usize;
            let inside = sx >= 0.0 && sy >= 0.0 && sx <= width as f32 && sy <= height as f32;
            let value = if inside {
                crate::warp::sample(&source, width, height, sx, sy)
            } else {
                [0; 4]
            };
            pixels[at..at + 4].copy_from_slice(&value);
        }
    }
}

fn old_lens_blur(pixels: &mut [u8], width: u32, height: u32, radius: u32) {
    let (w, h, r) = (width as i64, height as i64, i64::from(radius));
    let source = pixels.to_vec();
    let spans: Vec<i64> = (-r..=r)
        .map(|dy| (((r * r - dy * dy) as f64).sqrt()).floor() as i64)
        .collect();
    let stride = (w + 1) as usize;
    let mut sums = vec![[0_u64; 4]; stride * h as usize];
    for y in 0..h as usize {
        for x in 0..w as usize {
            let at = (y * w as usize + x) * 4;
            let mut next = sums[y * stride + x];
            for channel in 0..4 {
                next[channel] += u64::from(source[at + channel]);
            }
            sums[y * stride + x + 1] = next;
        }
    }
    for y in 0..h {
        for x in 0..w {
            let mut total = [0_u64; 4];
            let mut count = 0_u64;
            for (index, dy) in (-r..=r).enumerate() {
                let row = y + dy;
                if row < 0 || row >= h {
                    continue;
                }
                let span = spans[index];
                let (from, to) = ((x - span).max(0), (x + span + 1).min(w));
                let base = row as usize * stride;
                let (a, b) = (sums[base + from as usize], sums[base + to as usize]);
                for channel in 0..4 {
                    total[channel] += b[channel] - a[channel];
                }
                count += (to - from) as u64;
            }
            let at = ((y * w + x) * 4) as usize;
            for channel in 0..4 {
                pixels[at + channel] = (total[channel] / count.max(1)) as u8;
            }
        }
    }
}

fn old_box_pass(
    source: &[[f32; 4]],
    target: &mut [[f32; 4]],
    width: usize,
    height: usize,
    radius: usize,
    horizontal: bool,
) {
    let (lines, length) = if horizontal {
        (height, width)
    } else {
        (width, height)
    };
    let index = |line: usize, at: usize| {
        if horizontal {
            line * width + at
        } else {
            at * width + line
        }
    };
    let span = (radius * 2 + 1) as f32;
    for line in 0..lines {
        let mut sum = [0.0_f32; 4];
        for offset in 0..=radius * 2 {
            let at = offset.saturating_sub(radius).min(length - 1);
            for channel in 0..4 {
                sum[channel] += source[index(line, at)][channel];
            }
        }
        for at in 0..length {
            target[index(line, at)] = sum.map(|value| value / span);
            let leaving = at.saturating_sub(radius);
            let entering = (at + radius + 1).min(length - 1);
            for channel in 0..4 {
                sum[channel] +=
                    source[index(line, entering)][channel] - source[index(line, leaving)][channel];
            }
        }
    }
}

fn old_blur(pixels: &mut [u8], width: u32, height: u32, radius: f32) {
    let (w, h) = (width as usize, height as usize);
    let mut data: Vec<[f32; 4]> = pixels
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p| {
            let alpha = f32::from(p[3]) / 255.0;
            [
                f32::from(p[0]) * alpha,
                f32::from(p[1]) * alpha,
                f32::from(p[2]) * alpha,
                f32::from(p[3]),
            ]
        })
        .collect();
    let box_radius = ((radius * radius * 4.0 / 3.0 + 1.0).sqrt() / 2.0)
        .round()
        .max(1.0) as usize;
    let mut scratch = vec![[0.0_f32; 4]; data.len()];
    for _ in 0..3 {
        old_box_pass(&data, &mut scratch, w, h, box_radius, true);
        old_box_pass(&scratch, &mut data, w, h, box_radius, false);
    }
    for (pixel, value) in pixels.as_chunks_mut::<4>().0.iter_mut().zip(&data) {
        let alpha = value[3] / 255.0;
        let color = |channel: f32| {
            if alpha > 0.0 {
                (channel / alpha).round().clamp(0.0, 255.0) as u8
            } else {
                0
            }
        };
        *pixel = [
            color(value[0]),
            color(value[1]),
            color(value[2]),
            value[3].round().clamp(0.0, 255.0) as u8,
        ];
    }
}

/// `apply` as it was for the filters made faster.
fn old_apply(
    filter: &Filter,
    pixels: &mut [u8],
    width: u32,
    height: u32,
    selection: Option<&Selection>,
    offset: [i64; 2],
) {
    let original = selection.map(|_| pixels.to_vec());
    let (cx, cy, r) = (
        width as f32 / 2.0,
        height as f32 / 2.0,
        width.min(height) as f32 / 2.0,
    );
    match *filter {
        Filter::GaussianBlur { radius } => old_blur(pixels, width, height, radius),
        Filter::Sharpen { amount } => {
            let mut soft = pixels.to_vec();
            old_blur(&mut soft, width, height, 1.0);
            for (pixel, soft) in pixels.iter_mut().zip(&soft) {
                let value = f32::from(*pixel) + (f32::from(*pixel) - f32::from(*soft)) * amount;
                *pixel = value.round().clamp(0.0, 255.0) as u8;
            }
        }
        Filter::MotionBlur { angle, distance } => {
            let (sin, cos) = angle.to_radians().sin_cos();
            let steps = distance.round().max(1.0) as i32;
            old_along(pixels, width, height, steps, |x, y, t| {
                (x + cos * t * distance / 2.0, y + sin * t * distance / 2.0)
            });
        }
        Filter::RadialBlur { angle, center } => {
            let (cx, cy) = (width as f32 * center[0], height as f32 * center[1]);
            let steps = (angle * 2.0).round().clamp(2.0, 64.0) as i32;
            old_along(pixels, width, height, steps, |x, y, t| {
                let (sin, cos) = (angle.to_radians() / 2.0 * t).sin_cos();
                let (dx, dy) = (x - cx, y - cy);
                (cx + dx * cos - dy * sin, cy + dx * sin + dy * cos)
            });
        }
        Filter::ZoomBlur { amount, center } => {
            let (cx, cy) = (width as f32 * center[0], height as f32 * center[1]);
            old_along(pixels, width, height, 24, |x, y, t| {
                let scale = 1.0 - amount.clamp(0.0, 1.0) * 0.5 * (t + 1.0) / 2.0;
                (cx + (x - cx) * scale, cy + (y - cy) * scale)
            });
        }
        Filter::LensBlur { radius } => old_lens_blur(pixels, width, height, radius.clamp(1, 64)),
        Filter::Twirl { angle } => old_remap(pixels, width, height, |x, y| {
            let (dx, dy) = (x - cx, y - cy);
            let d = dx.hypot(dy) / r.max(1.0);
            if d >= 1.0 {
                return (x, y);
            }
            let (sin, cos) = (angle.to_radians() * (1.0 - d) * (1.0 - d)).sin_cos();
            (cx + dx * cos - dy * sin, cy + dx * sin + dy * cos)
        }),
        Filter::Ripple {
            amplitude,
            wavelength,
        } => {
            let k = std::f32::consts::TAU / wavelength.max(1.0);
            old_remap(pixels, width, height, |x, y| {
                let (dx, dy) = (x - cx, y - cy);
                let d = dx.hypot(dy).max(1e-4);
                let push = (d * k).sin() * amplitude;
                (x + dx / d * push, y + dy / d * push)
            });
        }
        Filter::Aberration { shift } => {
            let source = pixels.to_vec();
            let reach = cx.hypot(cy).max(1.0);
            for y in 0..height {
                for x in 0..width {
                    let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                    let (dx, dy) = ((px - cx) / reach, (py - cy) / reach);
                    let at = ((y * width + x) * 4) as usize;
                    let red = crate::warp::sample(
                        &source,
                        width,
                        height,
                        px + dx * shift,
                        py + dy * shift,
                    );
                    let blue = crate::warp::sample(
                        &source,
                        width,
                        height,
                        px - dx * shift,
                        py - dy * shift,
                    );
                    pixels[at] = red[0];
                    pixels[at + 2] = blue[2];
                }
            }
        }
        Filter::JpegNoise { strength } => {
            let strength = strength.clamp(0.0, 1.0);
            let source = pixels.to_vec();
            let limit = 8.0 + 40.0 * strength;
            let (w, h) = (i64::from(width), i64::from(height));
            for y in 0..h {
                for x in 0..w {
                    let at = ((y * w + x) * 4) as usize;
                    let mut total = [0.0_f32; 3];
                    let mut weight = 0.0;
                    for dy in -1..=1 {
                        for dx in -1..=1 {
                            let (nx, ny) = (x + dx, y + dy);
                            if nx < 0 || ny < 0 || nx >= w || ny >= h {
                                continue;
                            }
                            let near = ((ny * w + nx) * 4) as usize;
                            let distance = (0..3)
                                .map(|channel| {
                                    (f32::from(source[near + channel])
                                        - f32::from(source[at + channel]))
                                    .abs()
                                })
                                .fold(0.0, f32::max);
                            if distance <= limit {
                                let k = 1.0 - distance / (limit + 1.0);
                                for channel in 0..3 {
                                    total[channel] += f32::from(source[near + channel]) * k;
                                }
                                weight += k;
                            }
                        }
                    }
                    for channel in 0..3 {
                        let smooth = total[channel] / weight.max(1e-3);
                        let was = f32::from(source[at + channel]);
                        pixels[at + channel] = (was + (smooth - was) * strength).round() as u8;
                    }
                }
            }
        }
        Filter::Crystallize { size } => {
            let size = size.max(2);
            let (columns, rows) = (width.div_ceil(size), height.div_ceil(size));
            let hash = |x: u32, y: u32, salt: u32| {
                let mut h = x.wrapping_mul(0x9e37_79b9) ^ y.wrapping_mul(0x85eb_ca6b) ^ salt;
                h ^= h >> 15;
                h = h.wrapping_mul(0x2c1b_3c6d);
                h ^= h >> 12;
                (h % 1000) as f32 / 1000.0
            };
            let point = |column: u32, row: u32| {
                (
                    ((column as f32 + hash(column, row, 1)) * size as f32).min(width as f32 - 1.0),
                    ((row as f32 + hash(column, row, 2)) * size as f32).min(height as f32 - 1.0),
                )
            };
            let source = pixels.to_vec();
            for y in 0..height {
                for x in 0..width {
                    let (column, row) = (x / size, y / size);
                    let mut best = (f32::MAX, (x as f32, y as f32));
                    for nr in row.saturating_sub(1)..(row + 2).min(rows) {
                        for nc in column.saturating_sub(1)..(column + 2).min(columns) {
                            let (px, py) = point(nc, nr);
                            let d = (px - x as f32).powi(2) + (py - y as f32).powi(2);
                            if d < best.0 {
                                best = (d, (px, py));
                            }
                        }
                    }
                    let (px, py) = (best.1.0 as u32, best.1.1 as u32);
                    let from = ((py * width + px) * 4) as usize;
                    let to = ((y * width + x) * 4) as usize;
                    pixels[to..to + 4].copy_from_slice(&source[from..from + 4]);
                }
            }
        }
        _ => {
            for (index, pixel) in pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                *pixel = filter.point(*pixel, index as u32 % width, index as u32 / width);
            }
        }
    }
    if let (Some(selection), Some(original)) = (selection, original) {
        for y in 0..height {
            for x in 0..width {
                let (px, py) = (i64::from(x) + offset[0], i64::from(y) + offset[1]);
                let cover = if px < 0 || py < 0 {
                    0.0
                } else {
                    selection.at(px as u32, py as u32)
                };
                if cover >= 1.0 {
                    continue;
                }
                let at = ((y * width + x) * 4) as usize;
                for channel in at..at + 4 {
                    let (old, new) = (f32::from(original[channel]), f32::from(pixels[channel]));
                    pixels[channel] = (old + (new - old) * cover).round() as u8;
                }
            }
        }
    }
}

#[test]
fn the_faster_filters_give_the_very_same_bytes() {
    let size = [333, 251];
    let mut selection = Selection::new(400, 300);
    selection.ellipse([40.0, 30.0, 300.0, 220.0], Op::Replace);
    // A soft part, so the layer is mixed in by every share.
    selection.dab([280.0, 200.0], 70.0, 0.2, 1.0, true);
    let filters = [
        Filter::MotionBlur {
            angle: 33.0,
            distance: 17.0,
        },
        Filter::RadialBlur {
            angle: 12.0,
            center: [0.4, 0.6],
        },
        Filter::ZoomBlur {
            amount: 0.4,
            center: [0.55, 0.45],
        },
        Filter::LensBlur { radius: 5 },
        Filter::Twirl { angle: 220.0 },
        Filter::Ripple {
            amplitude: 9.0,
            wavelength: 23.0,
        },
        Filter::GaussianBlur { radius: 6.0 },
        Filter::Sharpen { amount: 1.5 },
        Filter::Noise { amount: 0.4 },
        Filter::Aberration { shift: 7.0 },
        Filter::JpegNoise { strength: 0.6 },
        Filter::Crystallize { size: 13 },
        Filter::HueSaturation {
            hue: 30.0,
            saturation: 0.2,
            luminosity: 0.1,
        },
    ];
    for (seed, filter) in filters.iter().enumerate() {
        let before = layer(size, seed as u32);
        for selection in [None, Some(&selection)] {
            let mut new = before.clone();
            filter.apply(&mut new, size[0], size[1], selection, [7, -5]);
            let mut old = before.clone();
            old_apply(filter, &mut old, size[0], size[1], selection, [7, -5]);
            if matches!(
                filter,
                Filter::MotionBlur { .. } | Filter::RadialBlur { .. } | Filter::ZoomBlur { .. }
            ) {
                // Their samples are added up unrounded now.
                let shown = |pixel: &[u8; 4]| {
                    let alpha = f32::from(pixel[3]) / 255.0;
                    pixel.map(f32::from).map(|value| value * alpha)
                };
                let off = new.as_chunks().0.iter().zip(old.as_chunks().0);
                let most = off
                    .flat_map(|(new, old)| {
                        let (new, old) = (shown(new), shown(old));
                        [0, 1, 2].map(|channel| (new[channel] - old[channel]).abs())
                    })
                    .fold(0.0, f32::max);
                assert!(most <= 2.0, "{filter:?}: {most}");
                continue;
            }
            assert!(new == old, "{filter:?}, selection {}", selection.is_some());
        }
    }
}

#[test]
fn lens_blur_over_many_rows_gives_the_very_same_bytes() {
    // Large enough that the running sums are made on every core too.
    let size = [530, 500];
    let before = layer(size, 3);
    let mut new = before.clone();
    lens_blur(&mut new, size[0], size[1], 3);
    let mut old = before;
    old_lens_blur(&mut old, size[0], size[1], 3);
    assert!(new == old);
}

#[test]
fn rounding_by_a_whole_number_cut_is_what_round_gives() {
    let round = |level: f32| f32::from(<u8 as Depth>::round(level));
    let whole = |level: f32| level.round().clamp(0.0, 255.0);
    let mut value = 0.0_f32;
    while value < 600.0 {
        for v in [value, value.next_up(), value.next_down().max(0.0)] {
            assert_eq!(round(v), whole(v), "{v}");
        }
        value += 0.125;
    }
    for v in [
        -3.5_f32,
        -0.5,
        1e10,
        f32::MAX,
        0.499_999_97,
        2.5,
        8_388_607.5,
    ] {
        assert_eq!(round(v), whole(v), "{v}");
    }
    assert_eq!(round(f32::NAN), 0.0);
}

/// Smart Smoothing's gray blurred as it was: four alike channels.
fn old_blurred_values(values: &[f32], width: u32, height: u32, radius: f32) -> Vec<f32> {
    let mut gray: Vec<u8> = values
        .iter()
        .flat_map(|value| {
            let byte = (value.clamp(0.0, 1.0) * 255.0).round() as u8;
            [byte, byte, byte, 255]
        })
        .collect();
    old_blur(&mut gray, width, height, radius);
    gray.chunks(4).map(|p| f32::from(p[0]) / 255.0).collect()
}

/// Smart Smoothing as it was: one place after another.
fn old_smart_smooth(pixels: &mut [u8], width: u32, height: u32, strength: f32) {
    let sigma = 0.8 + 2.2 * strength.clamp(0.0, 1.0);
    let reach = (sigma * 2.0).ceil() as usize;
    let (w, h) = (width as usize, height as usize);
    // The largest value within `reach` of each place, rows then columns.
    let nearby_peak = |field: &[f32]| -> Vec<f32> {
        let mut rows = vec![0.0_f32; field.len()];
        for y in 0..h {
            for x in 0..w {
                let (from, to) = (x.saturating_sub(reach), (x + reach + 1).min(w));
                rows[y * w + x] = field[y * w + from..y * w + to]
                    .iter()
                    .copied()
                    .fold(0.0, f32::max);
            }
        }
        let mut peak = vec![0.0_f32; field.len()];
        for x in 0..w {
            for y in 0..h {
                let (from, to) = (y.saturating_sub(reach), (y + reach + 1).min(h));
                peak[y * w + x] = (from..to).map(|row| rows[row * w + x]).fold(0.0, f32::max);
            }
        }
        peak
    };
    // A value field smoothed: blurred, then cut again where the original
    // edge was. How thin the line is (its blurred peak against its own)
    // sets that level, so thin lines keep their width and every line its
    // darkness.
    let smooth_field = |field: &[f32]| -> Vec<f32> {
        let soft = old_blurred_values(field, width, height, sigma);
        let (soft_peak, own_peak) = (nearby_peak(&soft), nearby_peak(field));
        soft.iter()
            .zip(soft_peak.iter().zip(&own_peak))
            .map(|(value, (top, own))| {
                if *top <= 1e-3 || *own <= 1e-3 {
                    return 0.0;
                }
                let thin = (top / own).clamp(0.0, 1.0);
                let level = (-0.785 * thin * thin).exp();
                // A softer edge where there is room for one.
                let band = 0.3 * (1.0 - level) + 0.03;
                let t = ((value / top - level) / band + 0.5).clamp(0.0, 1.0);
                own * t * t * (3.0 - 2.0 * t)
            })
            .collect()
    };
    let see_through = pixels.as_chunks::<4>().0.iter().any(|pixel| pixel[3] < 250);
    if see_through {
        let alpha: Vec<f32> = pixels
            .as_chunks::<4>()
            .0
            .iter()
            .map(|pixel| f32::from(pixel[3]) / 255.0)
            .collect();
        let smoothed = smooth_field(&alpha);
        let mut colors = pixels.to_vec();
        old_blur(&mut colors, width, height, sigma);
        for (index, pixel) in pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            if pixel[3] == 0 {
                pixel[..3].copy_from_slice(&colors[index * 4..index * 4 + 3]);
            }
            pixel[3] = (smoothed[index] * 255.0).round() as u8;
        }
    } else {
        for channel in 0..3 {
            let dark: Vec<f32> = pixels
                .as_chunks::<4>()
                .0
                .iter()
                .map(|pixel| 1.0 - f32::from(pixel[channel]) / 255.0)
                .collect();
            let smoothed = smooth_field(&dark);
            for (pixel, value) in pixels.as_chunks_mut::<4>().0.iter_mut().zip(smoothed) {
                pixel[channel] = ((1.0 - value) * 255.0).round() as u8;
            }
        }
    }
}

#[test]
fn smart_smoothing_gives_the_very_same_bytes() {
    // Large enough that every part is spread over the cores.
    let size = [560, 490];
    for (seed, strength) in [0.0, 0.5, 1.0].into_iter().enumerate() {
        let see_through = layer(size, seed as u32);
        let mut opaque = see_through.clone();
        for pixel in opaque.as_chunks_mut::<4>().0 {
            pixel[3] = 255;
        }
        for before in [see_through, opaque] {
            let mut new = before.clone();
            smart_smooth(&mut new, size[0], size[1], strength);
            let mut old = before;
            old_smart_smooth(&mut old, size[0], size[1], strength);
            assert!(new == old, "strength {strength}");
        }
    }
}
