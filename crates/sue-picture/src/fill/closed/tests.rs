use super::*;
use crate::brush::AntiAlias;
use crate::fill::{ScalingMode, plain};

/// [`enclosed_area`] of ready pixels, one coverage byte a pixel.
fn enclosed_with(pixels: &[u8], size: [u32; 2], lasso: &[u8], settings: &AreaSettings) -> Vec<u8> {
    let look = Look::pixels(pixels.to_vec(), size).unwrap();
    let lasso = Selection::from_mask(size[0], size[1], lasso).unwrap();
    enclosed_area(&look, &lasso, settings, &|| false)
        .unwrap()
        .mask()
}

/// [`unpainted_area`] of ready pixels under a pen swept along `points`.
fn unpainted(
    pixels: &[u8],
    size: [u32; 2],
    points: &[[f32; 2]],
    diameter: f32,
    settings: &AreaSettings,
) -> Vec<u8> {
    let look = Look::pixels(pixels.to_vec(), size).unwrap();
    unpainted_area(&look, &swept(size, points, diameter), settings, &|| false)
        .unwrap()
        .mask()
}

#[test]
fn close_and_fill_fills_only_what_lines_close_off() {
    // Two rings drawn on 40 x 20: a closed one at the left, one with a
    // gap at the right; the lasso takes in the whole picture but its
    // border row.
    let size = [40u32, 20u32];
    let mut reference = vec![0u8; 40 * 20 * 4];
    let mut ink = |x: u32, y: u32| reference[((y * 40 + x) * 4 + 3) as usize] = 255;
    for i in 3..15 {
        ink(3, i);
        ink(14, i);
        ink(i, 3);
        ink(i, 14);
        ink(23, i);
        ink(36, i);
        ink(i + 20, 3);
        if i != 8 {
            ink(i + 20, 14);
        }
    }
    let lasso: Vec<u8> = (0..40 * 20)
        .map(|index| {
            let (x, y) = (index % 40, index / 40);
            if x > 0 && y > 0 && x < 39 && y < 19 {
                255
            } else {
                0
            }
        })
        .collect();
    let filled = enclosed_with(
        &reference,
        size,
        &lasso,
        &AreaSettings {
            tolerance: 0.5,
            ..Default::default()
        },
    );
    let at = |x: usize, y: usize| filled[y * 40 + x];
    assert_eq!(at(8, 8), 255, "inside the closed ring");
    assert_eq!(at(3, 8), 255, "a pixel under its line");
    assert_eq!(at(1, 1), 0, "outside every ring");
    assert_eq!(at(30, 8), 0, "the ring with a gap stays open");
}

#[test]
fn close_and_fill_respects_gap_level_and_keeps_tiny_closed_details() {
    let size = [48, 32];
    let mut reference = vec![0; 48 * 32 * 4];
    let mut ink = |x: usize, y: usize| reference[(y * 48 + x) * 4 + 3] = 255;
    for i in 5..=25 {
        ink(5, i);
        ink(25, i);
        ink(i, 25);
        if !(13..=17).contains(&i) {
            ink(i, 5);
        }
    }
    for i in 0..3 {
        ink(36 + i, 14);
        ink(36 + i, 16);
        ink(36, i + 14);
        ink(38, i + 14);
    }
    for gap in [0, 1, 2] {
        let settings = AreaSettings {
            gap,
            ..Default::default()
        };
        let mask = enclosed_with(&reference, size, &[255; 48 * 32], &settings);
        assert_eq!(mask[15 * 48 + 15] != 0, gap == 2);
        assert_eq!(mask[15 * 48 + 37], 255, "the one-pixel island survives");
        assert_eq!(mask[15 * 48 + 29], 0, "no spill beyond the ring");
    }
}

#[test]
fn close_and_fill_tolerance_scaling_and_soft_edges_stay_in_the_loop() {
    let size = [32, 32];
    let mut reference = vec![0; 32 * 32 * 4];
    for i in 8..=24 {
        for (x, y) in [(8, i), (24, i), (i, 8), (i, 24)] {
            reference[(y * 32 + x) * 4 + 3] = 80;
        }
    }
    let mut lasso = [255; 32 * 32];
    for row in lasso.as_chunks_mut::<32>().0 {
        row[..4].fill(0);
        row[4] = 96;
    }
    let paint =
        |s: &AreaSettings| enclosed_with(&reference, size, &lasso, s)[16 * 32..17 * 32].to_vec();
    let mut s = AreaSettings {
        tolerance: 0.5,
        ..Default::default()
    };
    assert_eq!(paint(&s)[16], 0, "ignore the faint boundary");
    s.tolerance = 0.1;
    assert_eq!(&paint(&s)[7..10], &[0, 255, 255]);
    s.spread = -2;
    assert_eq!(&paint(&s)[9..11], &[0, 255]);
    s.spread = 2;
    assert_eq!(&paint(&s)[5..7], &[0, 255]);
    s.antialias = AntiAlias::Weak;
    let soft = paint(&s);
    assert!(soft[5] > 0 && soft[6] < 255 && soft[16] == 255);
    s.spread = 8;
    assert_eq!(&paint(&s)[3..6], &[0, 96, 255]);
    s.connected_only = false;
    assert_eq!(paint(&s)[8], 0, "open fill preserves reference ink");
}

#[test]
fn the_pen_follows_the_open_path_and_scales_with_the_tip() {
    let size = [80, 48];
    let at = |x: usize, y: usize| y * 80 + x;
    let mut reference = vec![0; 80 * 48 * 4];
    for (x, y) in [(12, 10), (32, 10), (32, 14), (58, 24), (39, 18)] {
        for row in y - 1..=y + 1 {
            for column in x - 1..=x + 1 {
                if (column, row) != (x, y) {
                    reference[at(column, row) * 4 + 3] = 255;
                }
            }
        }
    }
    let settings = AreaSettings::default();
    let tap = unpainted(&reference, size, &[[12.0, 10.0]], 1.0, &settings);
    assert_eq!(tap[at(12, 10)], 255);
    assert_eq!(tap.iter().filter(|&&v| v > 0).count(), 1);
    let path = [[12.5, 10.5], [58.5, 10.5], [58.5, 31.5]];
    let thin = unpainted(&reference, size, &path, 3.0, &settings);
    assert_eq!(thin[at(32, 10)], 255, "between events");
    assert_eq!(thin[at(58, 24)], 255, "after the bend");
    assert_eq!(thin[at(32, 14)], 0, "outside the tip");
    let wide = unpainted(&reference, size, &path, 10.0, &settings);
    assert_eq!(wide[at(32, 14)], 255);
    assert_eq!(wide[at(39, 18)], 0, "no closing line or polygon interior");
    assert_eq!(wide[at(24, 10)], 0, "open space stays clear");
    let open = AreaSettings {
        connected_only: false,
        ..settings
    };
    let wide = unpainted(&reference, size, &path, 10.0, &open);
    assert_eq!(wide[at(24, 10)], 255);
    assert_eq!(wide[at(39, 18)], 0);
    assert_eq!(wide[at(31, 10)], 0, "never replace the line");
}

#[test]
fn the_pen_checks_the_whole_spot_and_never_spreads_through_a_line() {
    let size = [96, 64];
    let at = |x: usize, y: usize| y * 96 + x;
    let mut reference = vec![0; 96 * 64 * 4];
    for i in 24..=40 {
        for (x, y) in [(i, 24), (i, 40), (24, i), (40, i)] {
            reference[at(x, y) * 4 + 3] = 120;
        }
    }
    let tap = [[32.5, 32.5]];
    let settings = AreaSettings::default();
    let small = unpainted(&reference, size, &tap, 8.0, &settings);
    assert!(small.iter().all(|&v| v == 0), "spot larger than pen");
    let faint = AreaSettings {
        tolerance: 0.6,
        ..settings
    };
    let mask = unpainted(&reference, size, &tap, 32.0, &faint);
    assert!(mask.iter().all(|&v| v == 0));
    reference[at(32, 24) * 4 + 3] = 0;
    let open = unpainted(&reference, size, &tap, 32.0, &settings);
    assert!(open.iter().all(|&v| v == 0), "there is a break");
    let close = AreaSettings {
        gap: 1,
        spread: 3,
        antialias: AntiAlias::Weak,
        ..settings
    };
    let held = unpainted(&reference, size, &tap, 32.0, &close);
    assert_eq!(held[at(32, 32)], 255);
    assert_eq!(held[at(23, 32)], 0, "the outside stays clear");
    let darkest = AreaSettings {
        scaling: ScalingMode::ToDarkest,
        ..close
    };
    let mask = unpainted(&reference, size, &tap, 32.0, &darkest);
    assert_eq!(&mask[at(23, 32)..=at(25, 32)], &[0, 170, 255]);
    assert_eq!(mask[at(32, 24)], 0, "the flat break is not ink");
    let bad = unpainted(&reference, size, &[[f32::NAN, 24.5]], 10.0, &close);
    assert!(bad.iter().all(|&v| v == 0));
    let off = unpainted(&reference, size, &[[-1000.0, -1000.0]], 10.0, &close);
    assert!(off.iter().all(|&v| v == 0));
}

/// Numbers that look random and are the same every time.
fn numbers(mut state: u32) -> impl FnMut(u32) -> u32 {
    move |most| {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (state >> 8) % most.max(1)
    }
}

/// Soft lines and rings with breaks in them, on nothing.
fn drawing(below: &mut impl FnMut(u32) -> u32, [width, height]: [u32; 2]) -> Vec<u8> {
    let mut out = vec![0_u8; (width * height * 4) as usize];
    let mut dot = |x: u32, y: u32, alpha: u8| {
        if x < width && y < height {
            out[((y * width + x) * 4 + 3) as usize] = alpha;
        }
    };
    for _ in 0..14 {
        let (x, y) = (below(width), below(height));
        let (w, h) = (3 + below(70), 3 + below(60));
        let (from, hole) = (below(w + h), below(7));
        for along in (0..w + h).filter(|along| !(from..from + hole).contains(along)) {
            for (step, alpha) in [(0, 90), (1, 255), (2, 160)] {
                let (x1, y1) = (x + w, y + h);
                if along < w {
                    dot(x + along, y + step, alpha);
                    dot(x + along, y1 - step, alpha);
                } else {
                    dot(x + step, y + along - w, alpha);
                    dot(x1 - step, y + along - w, alpha);
                }
            }
        }
    }
    out
}

#[test]
fn what_is_closed_off_by_tiles_is_what_is_pixel_by_pixel() {
    let mut below = numbers(0x51ab);
    for size in [[1, 1], [64, 64], [65, 130], [150, 133], [30, 190]] {
        for round in 0..24 {
            let pixels = drawing(&mut below, size);
            let pen = round % 2 == 0;
            let mut at = |i: usize| (below(size[i] + 20) as f32 - 10.0) + 0.3;
            let points: Vec<[f32; 2]> = (0..4).map(|_| [at(0), at(1)]).collect();
            let shape = if pen {
                swept(size, &points, [1.0, 9.0, 60.0][round / 2 % 3])
            } else {
                let mut shape = Selection::new(size[0], size[1]);
                shape.polygon(&points, Op::Replace);
                shape.softened(AntiAlias::Medium)
            };
            let settings = AreaSettings {
                tolerance: [0.1, 0.5][below(2) as usize],
                gap: below(5),
                fill_narrow: below(2) == 0,
                spread: [0, 0, 3, -2, 12][below(5) as usize],
                scaling: ScalingMode::ALL[below(3) as usize],
                spares_crest: below(2) == 0,
                connected_only: below(4) > 0,
                antialias: [AntiAlias::None, AntiAlias::Weak, AntiAlias::Strong][below(3) as usize],
                exact: false,
            };
            let look = Look::pixels(pixels.clone(), size).unwrap();
            let found = closed_off(&look, &shape, &settings, pen, &|| false).unwrap();
            let wanted = plain::closed_off(&pixels, size, &shape.mask(), &settings, pen);
            let first = (found.mask().iter().zip(&wanted)).position(|(a, b)| a != b);
            let place = first.map(|at| [at as u32 % size[0], at as u32 / size[0]]);
            assert_eq!(place, None, "{size:?}, pen {pen}, {points:?}, {settings:?}");
        }
    }
}

#[test]
fn a_pen_looks_at_no_more_of_a_huge_picture_than_it_goes_over() {
    // A ring of 30 pixels in a picture of 400 million.
    let size = [20_000, 20_000];
    let mut pixels = [0, 0, 0, 255].repeat(40 * 40);
    for y in 5..35 {
        for x in 5..35 {
            pixels[(y * 40 + x) * 4 + 3] = 0;
        }
    }
    let ring =
        sue_core::RasterTile2D::from_bytes(40, 40, sue_core::PixelFormat::Rgba8, pixels).unwrap();
    let look = Look::layer(&ring, [12_000, 9_000], size).unwrap();
    let stroke = swept(size, &[[11_990.0, 9_020.0], [12_060.0, 9_020.0]], 60.0);
    let settings = AreaSettings {
        gap: 2,
        fill_narrow: true,
        ..AreaSettings::default()
    };
    let area = unpainted_area(&look, &stroke, &settings, &|| false).unwrap();
    assert_eq!(area.bounds(), Some([12_004, 9_004, 12_036, 9_036]));
    assert!(area.kept_bytes() < 3_000_000, "{}", area.kept_bytes());
    let stopped = unpainted_area(&look, &stroke, &settings, &|| true);
    assert!(stopped.is_none());
}
