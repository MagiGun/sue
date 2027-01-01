//! The tile fill against the plain one: a fill as it is written down,
//! pixel by pixel over the whole picture.

use super::*;
use crate::brush::AntiAlias;
use crate::fill::AreaSettings;

mod plain {
    use crate::fill::{AreaSettings, antialias, dilate, gap_radius, nearby_centers, scale_area};

    /// The area a click at `seed` takes in `reference` (straight RGBA8 rows of
    /// `size`), as one coverage byte a pixel.
    pub(super) fn area(
        reference: &[u8],
        size: [u32; 2],
        seed: [u32; 2],
        settings: &AreaSettings,
    ) -> Vec<u8> {
        let [width, height] = size;
        let count = width as usize * height as usize;
        if seed[0] >= width || seed[1] >= height || reference.len() < count * 4 {
            return vec![0; count];
        }
        let hard = if settings.connected_only {
            flood_closing(
                reference,
                size,
                seed,
                settings.tolerance,
                gap_radius(settings.gap),
                settings.spread,
            )
        } else {
            let like = like_pixels(reference, size, seed, settings.tolerance);
            scale_area(&like, width, height, settings.spread)
                .into_iter()
                .map(|inside| if inside { 255 } else { 0 })
                .collect()
        };
        antialias(&hard, width, height, settings.antialias)
    }

    /// Every pixel of `reference` like the one at `seed`, joined to it or not.
    fn like_pixels(reference: &[u8], size: [u32; 2], seed: [u32; 2], tolerance: f32) -> Vec<bool> {
        let premultiplied = |index: usize| {
            let p = &reference[index * 4..index * 4 + 4];
            let alpha = u32::from(p[3]);
            [
                u32::from(p[0]) * alpha / 255,
                u32::from(p[1]) * alpha / 255,
                u32::from(p[2]) * alpha / 255,
                alpha,
            ]
        };
        let target = premultiplied((seed[1] * size[0] + seed[0]) as usize);
        let limit = (tolerance.clamp(0.0, 1.0) * 255.0).round() as u32;
        (0..size[0] as usize * size[1] as usize)
            .map(|index| {
                premultiplied(index)
                    .iter()
                    .zip(target)
                    .all(|(a, b)| a.abs_diff(b) <= limit)
            })
            .collect()
    }

    /// The area a flood fill from `seed` reaches in `reference` (straight RGBA8
    /// rows of `size`): one coverage byte per pixel. Pixels count as the same
    /// when no premultiplied channel differs by more than `tolerance` (0 to 1).
    /// The area grows by one pixel so it tucks under anti-aliased edges.
    pub(super) fn flood(
        reference: &[u8],
        size: [u32; 2],
        seed: [u32; 2],
        tolerance: f32,
    ) -> Vec<u8> {
        let [width, height] = size;
        let mask = flood_joined(reference, size, seed, tolerance);
        if mask.len() < width as usize * height as usize || width == 0 || height == 0 {
            return mask;
        }
        grow(&mask, width, height)
    }

    /// The pixels joined to `seed` that are like it, one byte a pixel, not
    /// yet grown under the edge.
    fn flood_joined(reference: &[u8], size: [u32; 2], seed: [u32; 2], tolerance: f32) -> Vec<u8> {
        joined(reference, size, seed, tolerance)
            .unwrap_or_else(|| vec![0; size[0] as usize * size[1] as usize])
    }

    /// `None` when there is nothing to look at.
    fn joined(reference: &[u8], size: [u32; 2], seed: [u32; 2], tolerance: f32) -> Option<Vec<u8>> {
        let [width, height] = size;
        let count = width as usize * height as usize;
        if seed[0] >= width || seed[1] >= height || reference.len() < count * 4 {
            return None;
        }
        let mut mask = vec![0_u8; count];
        let premultiplied = |index: usize| {
            let p = &reference[index * 4..index * 4 + 4];
            let alpha = u32::from(p[3]);
            [
                u32::from(p[0]) * alpha / 255,
                u32::from(p[1]) * alpha / 255,
                u32::from(p[2]) * alpha / 255,
                alpha,
            ]
        };
        let target = premultiplied((seed[1] * width + seed[0]) as usize);
        let limit = (tolerance.clamp(0.0, 1.0) * 255.0).round() as u32;
        let same = |index: usize| {
            premultiplied(index)
                .iter()
                .zip(target)
                .all(|(a, b)| a.abs_diff(b) <= limit)
        };
        let mut stack = vec![(seed[0], seed[1])];
        while let Some((x, y)) = stack.pop() {
            let row = (y * width) as usize;
            if mask[row + x as usize] != 0 || !same(row + x as usize) {
                continue;
            }
            let mut left = x;
            while left > 0 && mask[row + left as usize - 1] == 0 && same(row + left as usize - 1) {
                left -= 1;
            }
            let mut right = x;
            while right + 1 < width
                && mask[row + right as usize + 1] == 0
                && same(row + right as usize + 1)
            {
                right += 1;
            }
            for fill in left..=right {
                mask[row + fill as usize] = 255;
                for ny in [y.wrapping_sub(1), y + 1] {
                    if ny < height {
                        let below = (ny * width + fill) as usize;
                        if mask[below] == 0 && same(below) {
                            stack.push((fill, ny));
                        }
                    }
                }
            }
        }
        Some(mask)
    }

    /// A flood fill that closes gaps in lines (Clip Studio Paint's Close gap)
    /// and spreads under them (Area scaling): the lines (pixels that are not
    /// like the seed) count as `gap` pixels thicker while flooding, so small
    /// breaks hold the fill in; the area then grows back up to the lines it
    /// was kept from, and `spread` pixels further, under them.
    /// An ambiguous click between sealed regions leaves the mask empty.
    pub(super) fn flood_closing(
        reference: &[u8],
        size: [u32; 2],
        seed: [u32; 2],
        tolerance: f32,
        gap: u32,
        spread: i32,
    ) -> Vec<u8> {
        if gap == 0 && spread == 0 {
            return flood(reference, size, seed, tolerance);
        }
        let [width, height] = size;
        // Compare once against the actual click, including when the nearest
        // surviving pixel is a slightly different color within tolerance.
        let joined = flood_joined(reference, size, seed, tolerance);
        if seed[0] >= width || seed[1] >= height || reference.len() < joined.len() * 4 {
            return joined;
        }
        let mut region = if gap == 0 {
            joined.into_iter().map(|v| v != 0).collect()
        } else {
            close_from_seed(joined, size, seed, gap)
        };
        // Under the lines: one pixel always (as the plain fill), more by a
        // spread above nothing; a spread below nothing pulls the area back
        // from the lines.
        region = scale_area(&region, width, height, spread);
        region
            .into_iter()
            .map(|inside| if inside { 255 } else { 0 })
            .collect()
    }

    /// Take one connected center, then undo the same square thickening.
    /// No flood through the original open break is allowed on an edge click.
    fn close_from_seed(joined: Vec<u8>, size: [u32; 2], seed: [u32; 2], gap: u32) -> Vec<bool> {
        let [width, height] = size;
        let (w, h) = (width as usize, height as usize);
        let walls: Vec<bool> = joined.into_iter().map(|v| v == 0).collect();
        let blocked = dilate(&walls, width, height, gap);
        let (centers, allow_exterior) = nearby_centers(&walls, &blocked, size, seed, gap);
        let Some(&start) = centers.first() else {
            // The original connected component can be restored whole only
            // when it is enclosed and completely erased by thickening. A
            // small pocket open to the background must not flood the canvas.
            let enclosed = blocked.iter().all(|&v| v)
                && walls[..w].iter().all(|&v| v)
                && walls[w * (h - 1)..].iter().all(|&v| v)
                && walls.chunks_exact(w).all(|row| row[0] && row[w - 1]);
            return walls.into_iter().map(|wall| enclosed && !wall).collect();
        };
        let mut region = vec![false; walls.len()];
        let mut queue = std::collections::VecDeque::from([start]);
        region[start] = true;
        while let Some(i) = queue.pop_front() {
            let (x, y) = (i % w, i / w);
            // At a break a small pocket may have vanished under the lines.
            // Do not take the lone background center across its opening.
            if !allow_exterior && (x == 0 || y == 0 || x + 1 == w || y + 1 == h) {
                region.fill(false);
                return region;
            }
            let mut visit = |next: usize| {
                if !blocked[next] && !region[next] {
                    region[next] = true;
                    queue.push_back(next);
                }
            };
            if x > 0 {
                visit(i - 1);
            }
            if x + 1 < w {
                visit(i + 1);
            }
            if y > 0 {
                visit(i - w);
            }
            if y + 1 < h {
                visit(i + w);
            }
        }
        // Ties within one region are harmless. Across different regions a
        // choice based on traversal order would change on reflecting the art.
        if centers.iter().any(|&i| !region[i]) {
            region.fill(false);
            return region;
        }
        drop(blocked);
        let restored = dilate(&region, width, height, gap);
        for (i, inside) in region.iter_mut().enumerate() {
            let (x, y) = (i % w, i / w);
            *inside = restored[i]
                || !walls[i]
                    && (x > 0 && restored[i - 1]
                        || x + 1 < w && restored[i + 1]
                        || y > 0 && restored[i - w]
                        || y + 1 < h && restored[i + w]);
        }
        region
    }

    /// The mask grown by one pixel in every direction.
    fn grow(mask: &[u8], width: u32, height: u32) -> Vec<u8> {
        let mut out = mask.to_vec();
        for y in 0..height {
            for x in 0..width {
                if mask[(y * width + x) as usize] != 0 {
                    continue;
                }
                let touches = (y.saturating_sub(1)..=(y + 1).min(height - 1)).any(|ny| {
                    (x.saturating_sub(1)..=(x + 1).min(width - 1))
                        .any(|nx| mask[(ny * width + nx) as usize] != 0)
                });
                if touches {
                    out[(y * width + x) as usize] = 255;
                }
            }
        }
        out
    }
}

/// A sequence of numbers that look random and are the same every time.
struct Numbers(u64);

impl Numbers {
    fn below(&mut self, most: u32) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 20) as u32 % most.max(1)
    }
}

/// A sheet of two colors nearly the same with lines across it that have
/// breaks, some of them soft.
fn drawing(numbers: &mut Numbers, [width, height]: [u32; 2]) -> Vec<u8> {
    let mut out: Vec<u8> = (0..width * height)
        .flat_map(|index| {
            if index % width / 40 % 2 == 0 {
                [200, 210, 220, 255]
            } else {
                [203, 210, 219, 255]
            }
        })
        .collect();
    let mut dot = |x: u32, y: u32, value: [u8; 4]| {
        if x < width && y < height {
            let at = ((y * width + x) * 4) as usize;
            out[at..at + 4].copy_from_slice(&value);
        }
    };
    for _ in 0..9 {
        let level = numbers.below(2) == 0;
        let (length, across) = if level {
            (width, height)
        } else {
            (height, width)
        };
        let (at, thick) = (numbers.below(across), 1 + numbers.below(3));
        let (hole, wide) = (numbers.below(length), numbers.below(12));
        let bent = numbers.below(3);
        for along in 0..length {
            if (hole..hole + wide).contains(&along) {
                continue;
            }
            for step in 0..thick {
                let side = at + step + along * bent / 5;
                let value = if step == 0 {
                    [20, 20, 30, 120]
                } else {
                    [20, 20, 30, 255]
                };
                if level {
                    dot(along, side, value);
                } else {
                    dot(side, along, value);
                }
            }
        }
    }
    for _ in 0..40 {
        let (x, y) = (numbers.below(width), numbers.below(height));
        dot(x, y, [0, 0, 0, 0]);
    }
    out
}

fn alike(pixels: &[u8], size: [u32; 2], seed: [u32; 2], settings: &AreaSettings) {
    let look = Look::pixels(pixels.to_vec(), size).unwrap();
    let found = area(&look, seed, settings, &|| false).unwrap();
    let wanted = plain::area(pixels, size, seed, settings);
    let found = found.mask();
    let first = found.iter().zip(&wanted).position(|(a, b)| a != b);
    let place = first.map(|at| [at as u32 % size[0], at as u32 / size[0]]);
    assert_eq!(place, None, "{size:?} from {seed:?} with {settings:?}");
}

#[test]
fn an_area_found_by_tiles_is_the_one_found_pixel_by_pixel() {
    let mut numbers = Numbers(0x2545_f491_4f6c_dd1d);
    for size in [
        [1, 1],
        [64, 64],
        [65, 130],
        [150, 133],
        [200, 64],
        [30, 190],
    ] {
        for round in 0..6 {
            let pixels = drawing(&mut numbers, size);
            for gap in 0..5 {
                let settings = AreaSettings {
                    tolerance: [0.0, 0.02, 0.3][numbers.below(3) as usize],
                    gap,
                    spread: [0, 0, 3, -2, 70, -9][numbers.below(6) as usize],
                    connected_only: gap > 0 || round % 3 > 0,
                    antialias: [
                        AntiAlias::None,
                        AntiAlias::Weak,
                        AntiAlias::Medium,
                        AntiAlias::Strong,
                    ][numbers.below(4) as usize],
                    exact: false,
                };
                let seed = [numbers.below(size[0]), numbers.below(size[1])];
                alike(&pixels, size, seed, &settings);
            }
        }
    }
}

#[test]
fn an_exact_area_is_the_pixels_clicked_and_no_other() {
    // A line one pixel wide with a dot of its color beside it.
    let size = [12_u32, 9];
    let line = |x: u32, y: u32| x == 5 || (x, y) == (8, 4);
    let mut pixels = vec![0_u8; (size[0] * size[1] * 4) as usize];
    for (at, pixel) in pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        if line(at as u32 % size[0], at as u32 / size[0]) {
            pixel.copy_from_slice(&[9, 8, 7, 255]);
        }
    }
    let look = Look::pixels(pixels, size).unwrap();
    let take = |seed, spread, connected_only| {
        let settings = AreaSettings {
            exact: true,
            spread,
            connected_only,
            ..AreaSettings::default()
        };
        let area = super::area(&look, seed, &settings, &|| false).unwrap();
        move |x, y| area.value(x, y)
    };
    let each = |check: &dyn Fn(u32, u32)| {
        (0..size[1]).for_each(|y| (0..size[0]).for_each(|x| check(x, y)));
    };
    let right = take([10, 1], 0, true);
    each(&|x, y| assert_eq!(right(x, y) == 255, x > 5 && !line(x, y), "{x}, {y}"));
    let both = take([10, 1], 0, false);
    each(&|x, y| assert_eq!(both(x, y) == 255, !line(x, y), "{x}, {y}"));
    // Area scaling counts from there.
    let wider = take([0, 0], 1, true);
    each(&|x, y| assert_eq!(wider(x, y) == 255, x <= 5, "{x}, {y}"));
    let narrower = take([0, 0], -1, true);
    each(&|x, y| assert_eq!(narrower(x, y) == 255, x < 4, "{x}, {y}"));
}

#[test]
fn a_winding_path_is_followed_to_its_end() {
    // Walls that leave one way through, turning round at each edge, so
    // the area comes into every tile many times.
    let size = [131, 140];
    let mut pixels = vec![255_u8; (size[0] * size[1] * 4) as usize];
    for y in (2..size[1]).step_by(4) {
        for x in 0..size[0] {
            let open = if y % 8 == 2 { x + 2 >= size[0] } else { x < 2 };
            if !open {
                let at = ((y * size[0] + x) * 4) as usize;
                pixels[at..at + 4].copy_from_slice(&[0, 0, 0, 255]);
            }
        }
    }
    alike(&pixels, size, [5, 0], &AreaSettings::default());
    let look = Look::pixels(pixels, size).unwrap();
    let whole = area(&look, [5, 0], &AreaSettings::default(), &|| false).unwrap();
    assert!(whole.value(70, 139) == 255, "the end of the path");
}

#[test]
fn a_brush_is_held_to_what_lines_close_off() {
    // A ring of lines from 10 to 29 in x and 5 to 24 in y, two pixels
    // thick, on a picture of several tiles.
    let size = [140, 130];
    let mut pixels = vec![0; 140 * 130 * 4];
    for y in 5..25 {
        for x in 10..30 {
            if !(12..=27).contains(&x) || !(7..=22).contains(&y) {
                pixels[(y * 140 + x) * 4 + 3] = 255;
            }
        }
    }
    let look = Look::pixels(pixels, size).unwrap();
    let inside = |area: &Selection| area.mask().iter().filter(|value| **value == 255).count();
    let area = enclosed_by(&look, [20, 15], 0.5, 0);
    // Into the lines by a pixel, but not at the corners.
    assert_eq!(inside(&area), 16 * 16 + 4 * 16);
    assert_eq!((area.value(11, 15), area.value(10, 15)), (255, 0));
    assert_eq!(area.value(11, 6), 0);
    let grown = enclosed_by(&look, [20, 15], 0.5, 2);
    assert_eq!((grown.value(9, 15), grown.value(8, 15)), (255, 0));
    let back = enclosed_by(&look, [20, 15], 0.5, -3);
    assert_eq!((back.value(14, 15), back.value(13, 15)), (255, 0));
    // From outside the ring the picture's edge holds nothing back.
    let outside = enclosed_by(&look, [1, 1], 0.5, -3);
    assert_eq!((outside.value(0, 0), outside.value(139, 129)), (255, 255));
    assert_eq!((outside.value(8, 15), outside.value(20, 15)), (0, 0));
    assert!(enclosed_by(&look, [10, 15], 0.5, 0).is_empty(), "on a line");
}

#[test]
fn a_fill_that_is_stopped_gives_nothing() {
    let look = Look::pixels(vec![255; 700 * 700 * 4], [700, 700]).unwrap();
    assert!(area(&look, [0, 0], &AreaSettings::default(), &|| true).is_none());
}

#[test]
fn a_closed_area_is_told_from_an_open_one() {
    let size = [180, 170];
    let mut pixels = vec![0_u8; (size[0] * size[1] * 4) as usize];
    let mut line = |x: u32, y: u32| {
        let at = ((y * size[0] + x) * 4) as usize;
        pixels[at..at + 4].copy_from_slice(&[0, 0, 0, 255]);
    };
    for at in 20..=150 {
        line(at, 20);
        line(at, 150);
        line(20, at);
        line(150, at);
    }
    let look = Look::pixels(pixels, size).unwrap();
    let inside = closed_area(&look, [70, 70], 0.1).unwrap();
    assert_eq!(inside.bounds(), Some([21, 21, 150, 150]));
    assert!(closed_area(&look, [5, 5], 0.1).is_none());
    assert!(closed_area(&look, [500, 5], 0.1).is_none());
}
