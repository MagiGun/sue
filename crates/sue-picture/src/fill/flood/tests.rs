//! The tile fill against the plain one: a fill as it is written down,
//! pixel by pixel over the whole picture.

use super::*;
use crate::brush::AntiAlias;
use crate::fill::{AreaSettings, ScalingMode, plain};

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
                    fill_narrow: numbers.below(2) == 0,
                    spread: [0, 0, 3, -2, 70, -9][numbers.below(6) as usize],
                    scaling: ScalingMode::ALL[numbers.below(3) as usize],
                    spares_crest: numbers.below(2) == 0,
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

#[test]
#[ignore = "a measurement"]
fn time_on_a_huge_canvas() {
    // 400 million pixels: a hand drawn sheet of lines in the middle.
    let size = [20_000, 20_000];
    let side = 6000_u32;
    let mut numbers = Numbers(0x77);
    let mut pixels = vec![0_u8; (side * side * 4) as usize];
    for _ in 0..260 {
        let (x, y) = (numbers.below(side - 900), numbers.below(side - 900));
        let (dx, dy) = (numbers.below(900) as f32, numbers.below(900) as f32);
        for step in 0..1800 {
            let t = step as f32 / 1800.0;
            let (x, y) = (x + (dx * t) as u32, y + (dy * t) as u32);
            for (ox, oy) in [(0, 0), (1, 0), (0, 1), (1, 1), (2, 1), (1, 2)] {
                let at = ((y + oy) * side + x + ox) as usize * 4 + 3;
                pixels[at] = if ox + oy > 2 { 120 } else { 255 };
            }
        }
    }
    let sheet =
        sue_core::RasterTile2D::from_bytes(side, side, sue_core::PixelFormat::Rgba8, pixels)
            .unwrap();
    let look = Look::layer(&sheet, [7000, 7000], size).unwrap();
    let plain = AreaSettings::default();
    let gap = AreaSettings { gap: 2, ..plain };
    let narrow = AreaSettings {
        fill_narrow: true,
        ..gap
    };
    let wide = |scaling| AreaSettings {
        spread: 12,
        scaling,
        ..plain
    };
    for (name, settings) in [
        ("plain", plain),
        ("gap", gap),
        ("narrow", narrow),
        ("rectangle", wide(ScalingMode::Rectangle)),
        ("round", wide(ScalingMode::Round)),
        ("darkest", wide(ScalingMode::ToDarkest)),
    ] {
        let now = sue_core::clock::Instant::now();
        let found = area(&look, [100, 100], &settings, &|| false).unwrap();
        println!("{name}: {:?}, {:?}", now.elapsed(), found.bounds());
    }
    let points: Vec<[f32; 2]> = (0..3000)
        .map(|i| i as f32 * 0.01)
        .map(|t| {
            [
                10_000.0 + 2500.0 * (t * 1.7).cos(),
                10_000.0 + 2500.0 * (t * 2.3).sin(),
            ]
        })
        .collect();
    for diameter in [20.0, 400.0, 2000.0] {
        let now = sue_core::clock::Instant::now();
        let stroke = crate::fill::swept(size, &points, diameter);
        let swept = now.elapsed();
        let now = sue_core::clock::Instant::now();
        let found = crate::fill::unpainted_area(&look, &stroke, &narrow, &|| false).unwrap();
        println!(
            "pen {diameter}: swept {swept:?}, found {:?} {:?}",
            now.elapsed(),
            found.bounds()
        );
    }
}
