//! What the pixel tips promise: whole pixels only, every dab the same
//! shape, a line as Bresenham's rule draws it, no holes and no doubled
//! pixels at any speed, no corners where they are left out, and the same
//! pixels live, laid, replayed and mirrored.

use std::collections::{BTreeSet, VecDeque};

use sue_brush::input::{Device, Kind, Sample, Settings};
use sue_brush::paint::{Colors, Resources};
use sue_brush::pixel::{PixelShape, PixelTip};
use sue_brush::replay::{self, ENGINE, Recorder};
use sue_brush::worker::{Brush, Canvas, Stroke};
use sue_core::{EntityId, PixelFormat, RasterTile2D};
use sue_model::BrushPreset;
use sue_model::brush::param;

const SIDE: u32 = 128;

type Pixels = BTreeSet<(i32, i32)>;

/// The Pixel pen as Sue ships it, `size` wide.
fn pen(shape: PixelShape, size: f32, perfect: bool) -> BrushPreset {
    let mut preset = sue_brush::presets::find("sue.pen.pixel").expect("the Pixel pen");
    preset.set(param::SIZE, size);
    PixelTip::write_to(
        Some(PixelTip {
            shape,
            perfect,
            ..PixelTip::default()
        }),
        &mut preset,
    );
    preset
}

fn samples(path: &[[f32; 2]]) -> Vec<Sample> {
    let mut out: Vec<Sample> = path
        .iter()
        .enumerate()
        .map(|(i, &at)| {
            let kind = if i == 0 { Kind::Down } else { Kind::Move };
            Sample::new(kind, at, i as f64 * 0.005)
        })
        .collect();
    let last = *path.last().expect("a path");
    out.push(Sample::new(Kind::Up, last, path.len() as f64 * 0.005));
    out
}

fn mouse() -> Settings {
    Settings::new(Device::Constant(1.0))
}

fn stroke(preset: &BrushPreset, settings: Settings, canvas: Canvas, path: &[[f32; 2]]) -> Stroke {
    let brush = Brush::new(preset.clone(), [1.0, 0.0, 0.0]);
    let mut stroke = Stroke::on(&brush, settings, 1, canvas);
    let mut queue: VecDeque<Sample> = samples(path).into();
    stroke.update(&mut queue, None, None).expect("laid");
    assert!(stroke.is_done());
    stroke
}

fn clear() -> RasterTile2D {
    let bytes = vec![0; (SIDE * SIDE * 4) as usize];
    RasterTile2D::from_bytes(SIDE, SIDE, PixelFormat::Rgba8, bytes).expect("a raster")
}

fn laid(stroke: &Stroke) -> RasterTile2D {
    let mut raster = clear();
    stroke
        .commit(&mut raster, [0, 0], EntityId::NIL, "Stroke")
        .expect("committed");
    raster
}

/// The painted pixels: each of them full red, every other one clear.
fn painted(raster: &RasterTile2D) -> Pixels {
    let bytes = raster.bytes().expect("bytes");
    let mut out = Pixels::new();
    for (i, pixel) in bytes.as_chunks::<4>().0.iter().enumerate() {
        match pixel[3] {
            0 => {}
            255 => {
                assert_eq!(*pixel, [255, 0, 0, 255], "the color as picked");
                out.insert((i as i32 % SIDE as i32, i as i32 / SIDE as i32));
            }
            soft => panic!("a soft pixel: alpha {soft}"),
        }
    }
    out
}

fn draw(preset: &BrushPreset, path: &[[f32; 2]]) -> Pixels {
    painted(&laid(&stroke(preset, mouse(), Canvas::default(), path)))
}

/// A tip's pixels, drawn with `#`.
fn picture(pixels: &Pixels) -> Vec<String> {
    let x0 = pixels.iter().map(|p| p.0).min().unwrap();
    let x1 = pixels.iter().map(|p| p.0).max().unwrap();
    let y0 = pixels.iter().map(|p| p.1).min().unwrap();
    let y1 = pixels.iter().map(|p| p.1).max().unwrap();
    (y0..=y1)
        .map(|y| {
            (x0..=x1)
                .map(|x| if pixels.contains(&(x, y)) { '#' } else { '.' })
                .collect()
        })
        .collect()
}

/// Bresenham's line; a place between two pixels is the right or lower
/// one's.
fn bresenham(from: [i32; 2], to: [i32; 2]) -> Pixels {
    let (dx, dy) = (to[0] - from[0], to[1] - from[1]);
    let steps = dx.abs().max(dy.abs()).max(1);
    // The nearest pixel to `from + d * i / steps`.
    let near = |d: i32, i: i32| (2 * d * i + steps).div_euclid(2 * steps);
    (0..=steps)
        .map(|i| (from[0] + near(dx, i), from[1] + near(dy, i)))
        .collect()
}

/// A scribble with slow and fast parts, smooth corners and sharp ones.
fn scribble(points: usize) -> Vec<[f32; 2]> {
    (0..points)
        .map(|i| {
            let t = i as f32 / (points - 1) as f32 * 9.0;
            [
                64.0 + 50.0 * (t * 0.7).sin() * (1.0 - t / 20.0),
                64.0 + 45.0 * (t * 1.3).cos(),
            ]
        })
        .collect()
}

fn neighbors(pixels: &Pixels) -> bool {
    // Every pixel can be reached from the first one.
    let mut seen = Pixels::new();
    let mut next = vec![*pixels.first().unwrap()];
    while let Some((x, y)) = next.pop() {
        if !seen.insert((x, y)) {
            continue;
        }
        for dy in -1..=1 {
            for dx in -1..=1 {
                if pixels.contains(&(x + dx, y + dy)) {
                    next.push((x + dx, y + dy));
                }
            }
        }
    }
    seen.len() == pixels.len()
}

#[test]
fn round_tips_are_the_circles_of_pixel_art() {
    let tap = |size| picture(&draw(&pen(PixelShape::Round, size, false), &[[40.3, 50.6]]));
    assert_eq!(tap(1.0), ["#"]);
    assert_eq!(tap(2.0), ["##", "##"]);
    assert_eq!(tap(3.0), [".#.", "###", ".#."]);
    assert_eq!(tap(4.0), [".##.", "####", "####", ".##."]);
    assert_eq!(tap(5.0), [".###.", "#####", "#####", "#####", ".###."]);
    assert_eq!(
        tap(8.0),
        [
            "..####..", ".######.", "########", "########", "########", "########", ".######.",
            "..####..",
        ]
    );
    for size in 1..=40 {
        let rows = tap(size as f32);
        let n = rows.len();
        assert_eq!((n, rows[0].len()), (size, size));
        for (y, row) in rows.iter().enumerate() {
            let back: String = row.chars().rev().collect();
            assert_eq!(*row, back, "{size}: the same left and right");
            assert_eq!(*row, rows[n - 1 - y], "{size}: the same up and down");
            let column: String = rows
                .iter()
                .map(|other| other.as_bytes()[y] as char)
                .collect();
            assert_eq!(*row, column, "{size}: the same turned");
        }
    }
}

#[test]
fn a_dab_has_one_shape_wherever_the_pen_is_between_pixels() {
    for shape in [PixelShape::Square, PixelShape::Round] {
        for size in [1.0, 2.0, 3.0, 4.0, 7.0, 10.0, 70.0] {
            let preset = pen(shape, size, true);
            let whole = picture(&draw(&preset, &[[64.0, 64.0]]));
            if shape == PixelShape::Square {
                let n = size as usize;
                assert_eq!(whole, vec!["#".repeat(n); n]);
            }
            for step in 0..20 {
                let at = [60.0 + step as f32 * 0.19, 61.0 + step as f32 * 0.37];
                let dab = draw(&preset, &[at]);
                assert_eq!(picture(&dab), whole, "{shape:?} {size} at {at:?}");
                // Its middle is as near the pen as whole pixels allow.
                let (x, y) = *dab.iter().min_by_key(|p| p.0).unwrap();
                let top = dab.iter().map(|p| p.1).min().unwrap();
                let _ = y;
                for (first, pen) in [(x, at[0]), (top, at[1])] {
                    let middle = first as f32 + size / 2.0;
                    assert!((middle - pen).abs() <= 0.52, "{size}: {middle} {pen}");
                }
            }
        }
    }
}

#[test]
fn a_straight_line_is_bresenhams() {
    let preset = pen(PixelShape::Square, 1.0, false);
    let perfect = pen(PixelShape::Square, 1.0, true);
    let center = [60, 60];
    for dx in -23..=23 {
        for dy in [-40, -23, -17, -8, -4, -3, -1, 0, 1, 2, 5, 9, 16, 23, 31] {
            let to = [center[0] + dx, center[1] + dy];
            let middle = |p: [i32; 2]| p.map(|v| v as f32 + 0.5);
            let path = [middle(center), middle(to)];
            let want = bresenham(center, to);
            assert_eq!(draw(&preset, &path), want, "to {dx}, {dy}");
            assert_eq!(draw(&perfect, &path), want, "perfect, to {dx}, {dy}");
            let back = [middle(to), middle(center)];
            assert_eq!(draw(&preset, &back), want, "back from {dx}, {dy}");
        }
    }
}

#[test]
fn a_line_has_no_holes_and_no_doubled_pixels_fast_or_slow() {
    let preset = pen(PixelShape::Square, 1.0, true);
    for points in [12, 40, 200, 4000] {
        let pixels = draw(&preset, &scribble(points));
        assert!(neighbors(&pixels), "{points}: a hole");
    }
    // One way across, a column holds one pixel: nothing is doubled.
    for points in [5, 50, 3000] {
        let wave: Vec<[f32; 2]> = (0..points)
            .map(|i| {
                let t = i as f32 / (points - 1) as f32;
                [10.0 + 100.0 * t, 60.0 + 12.0 * (t * 5.0).sin()]
            })
            .collect();
        for perfect in [false, true] {
            let pixels = draw(&pen(PixelShape::Square, 1.0, perfect), &wave);
            assert!(neighbors(&pixels));
            for x in 10..110 {
                let column = pixels.iter().filter(|p| p.0 == x).count();
                assert_eq!(column, 1, "column {x} of {points} samples, {perfect}");
            }
        }
    }
}

/// The corners of Ls in the order `pixels` were drawn cannot be seen in a
/// set, so a line that never crosses itself is looked at: a pixel with a
/// neighbor beside it and one above or below it, and none else.
fn corners(pixels: &Pixels) -> usize {
    pixels
        .iter()
        .filter(|&&(x, y)| {
            let has = |dx, dy| pixels.contains(&(x + dx, y + dy));
            (has(-1, 0) || has(1, 0)) && (has(0, -1) || has(0, 1))
        })
        .count()
}

#[test]
fn pixel_perfect_leaves_out_the_corner_of_every_l() {
    // Steps of two pixels across and two down, along the pixels' middles.
    let mut path = vec![[20.5, 20.5]];
    for step in 1..=10 {
        let at = 20.5 + 3.0 * step as f32;
        path.push([at, at - 3.0]);
        path.push([at, at]);
    }
    let steps: Vec<[f32; 2]> = path
        .windows(2)
        .flat_map(|ends| {
            (0..12).map(|i| {
                let t = i as f32 / 12.0;
                [0, 1].map(|k| ends[0][k] + (ends[1][k] - ends[0][k]) * t)
            })
        })
        .chain(path.last().copied())
        .collect();
    let with = draw(&pen(PixelShape::Square, 1.0, false), &steps);
    let without = draw(&pen(PixelShape::Square, 1.0, true), &steps);
    assert!(corners(&with) >= 19, "{}", corners(&with));
    assert_eq!(corners(&without), 0, "{:#?}", picture(&without));
    assert!(without.is_subset(&with) && neighbors(&without));
    // A circle by hand.
    let circle: Vec<[f32; 2]> = (0..90)
        .map(|i| {
            let turn = i as f32 / 91.0 * std::f32::consts::TAU;
            [60.3 + 23.7 * turn.cos(), 61.1 + 23.7 * turn.sin()]
        })
        .collect();
    assert_eq!(
        corners(&draw(&pen(PixelShape::Round, 1.0, true), &circle)),
        0
    );
}

#[test]
fn a_wide_tip_moved_lays_every_dab_whole() {
    for shape in [PixelShape::Square, PixelShape::Round] {
        for size in [2.0_f32, 3.0, 5.0, 12.0] {
            let path = scribble(60);
            let line = draw(&pen(shape, 1.0, false), &path);
            let odd = size as i32 % 2 != 0;
            if !odd {
                // An even tip counts from another pixel.
                continue;
            }
            let dab = draw(&pen(shape, size, false), &[[64.5, 64.5]]);
            let mut want = Pixels::new();
            for (x, y) in line {
                want.extend(dab.iter().map(|(dx, dy)| (x + dx - 64, y + dy - 64)));
            }
            want.retain(|&(x, y)| x >= 0 && y >= 0 && x < SIDE as i32 && y < SIDE as i32);
            assert_eq!(
                draw(&pen(shape, size, false), &path),
                want,
                "{shape:?} {size}"
            );
        }
    }
}

#[test]
fn the_live_line_is_what_the_lift_leaves() {
    for (size, perfect) in [(1.0, true), (1.0, false), (4.0, false)] {
        let preset = pen(PixelShape::Round, size, perfect);
        let brush = Brush::new(preset, [1.0, 0.0, 0.0]);
        let mut stroke = Stroke::on(&brush, mouse(), 1, Canvas::default());
        let all = samples(&scribble(70));
        for sample in &all[..all.len() - 1] {
            let mut queue = VecDeque::from([*sample]);
            stroke.update(&mut queue, None, None).expect("laid");
        }
        let seen = |stroke: &Stroke| -> Pixels {
            (0..SIDE as i32)
                .flat_map(|y| (0..SIDE as i32).map(move |x| (x, y)))
                .filter(|&(x, y)| {
                    let shown = stroke.live().over(i64::from(x), i64::from(y), [0.0; 4]);
                    assert!(shown[3] == 0.0 || shown[3] == 1.0, "{shown:?}");
                    shown[3] > 0.0
                })
                .collect()
        };
        let live = seen(&stroke);
        let mut queue = VecDeque::from([*all.last().unwrap()]);
        stroke.update(&mut queue, None, None).expect("laid");
        assert_eq!(live, seen(&stroke), "the lift changes nothing");
        assert_eq!(live, painted(&laid(&stroke)));
    }
}

#[test]
fn the_same_pixels_replayed_and_laid_through_the_paint_behaviours() {
    for size in [1.0, 2.0, 9.0] {
        let preset = pen(PixelShape::Round, size, true);
        let path = scribble(50);
        let plain = draw(&preset, &path);
        let canvas = Canvas {
            snapshot: Some(clear()),
            replay: true,
            ..Canvas::default()
        };
        let other = stroke(&preset, mouse(), canvas, &path);
        assert!(other.paints_behaviours());
        assert_eq!(painted(&laid(&other)), plain);
        let colors = Colors {
            main: [1.0, 0.0, 0.0],
            sub: [0.0; 3],
        };
        let mut recorder = Recorder::new(ENGINE, [7; 32], &mouse(), colors, Vec::new());
        for sample in samples(&path) {
            recorder.take(sample);
        }
        let mut raster = clear();
        replay::paint(
            &recorder.finish(),
            &preset,
            Resources::default(),
            &mut raster,
            [0, 0],
            false,
        )
        .expect("replayed");
        assert_eq!(painted(&raster), plain);
    }
}

#[test]
fn a_mirrored_copy_is_the_mirror_image() {
    let across = [-1.0, 0.0, 0.0, 1.0, 128.0, 0.0];
    let quarter = [0.0, -1.0, 1.0, 0.0, 128.0, 0.0];
    for size in [1.0, 2.0, 5.0, 6.0] {
        let preset = pen(PixelShape::Round, size, true);
        let path = scribble(50);
        let plain = draw(&preset, &path);
        let mirrored: Pixels = plain.iter().map(|&(x, y)| (127 - x, y)).collect();
        let turned: Pixels = plain.iter().map(|&(x, y)| (127 - y, x)).collect();
        for (copy, want) in [(across, mirrored), (quarter, turned)] {
            let mut settings = mouse();
            let [a, b, c, d, e, f] = copy;
            settings.to_layer = [[a, b, e], [c, d, f]];
            let by_pen = stroke(&preset, settings, Canvas::default(), &path);
            assert_eq!(painted(&laid(&by_pen)), want, "{size}");
            let canvas = Canvas {
                snapshot: Some(clear()),
                copies: vec![copy],
                ..Canvas::default()
            };
            let by_paint = stroke(&preset, mouse(), canvas, &path);
            assert_eq!(painted(&laid(&by_paint)), want, "{size}, painted");
        }
    }
}

#[test]
fn the_pixel_eraser_takes_whole_pixels_away() {
    let eraser = sue_brush::presets::find("sue.eraser.pixel").expect("the Pixel eraser");
    let stroke = stroke(
        &eraser,
        mouse(),
        Canvas::default(),
        &[[10.2, 10.9], [90.0, 40.0]],
    );
    let bytes = [255, 0, 0, 255].repeat((SIDE * SIDE) as usize);
    let mut raster =
        RasterTile2D::from_bytes(SIDE, SIDE, PixelFormat::Rgba8, bytes).expect("a raster");
    stroke
        .commit(&mut raster, [0, 0], EntityId::NIL, "Erase")
        .expect("committed");
    let gone = raster
        .bytes()
        .unwrap()
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|pixel| {
            assert!(pixel[3] == 0 || pixel[3] == 255);
            pixel[3] == 0
        })
        .count();
    assert_eq!(gone, 81, "a pixel for each column");
}
