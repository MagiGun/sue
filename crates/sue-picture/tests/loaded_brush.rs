//! A two-color stroke keeps both colors with the line and the loading
//! settings with its brush. No local materials are required to replay it.

use std::sync::Arc;
use sue_brush::paint::wet::SplitLoad;
use sue_core::{PixelFormat, RasterTile2D};
use sue_io::brushes;
use sue_model::brush::{Mixing, param};
use sue_picture::brush::Tip;
use sue_picture::vector::{self, Line, Restyle};

const RED: [f32; 3] = [1.0, 0.0, 0.0];
const BLUE: [f32; 3] = [0.0, 0.0, 1.0];
const GREEN: [f32; 3] = [0.0, 1.0, 0.0];

fn stroke(
    points: &[[f32; 2]],
    colors: [[f32; 3]; 2],
    load: Option<SplitLoad>,
    amount: f32,
) -> Line {
    let tip = Tip {
        size: 44.0,
        mix: 0.85,
        spacing: 0.05,
        follow: true,
        ..Tip::default()
    };
    let mut line = vector::figure_engine_line(points, tip, colors, false);
    let engine = line.engine.as_mut().unwrap();
    let brush = Arc::make_mut(engine.brush.as_mut().unwrap());
    brush.preset.mix = Some(Mixing {
        load: amount,
        ..Mixing::new(0.85)
    });
    SplitLoad::write(&mut brush.preset, load);
    engine.brush_hash = brush.hash();
    line
}

fn sample(paint: &RasterTile2D, x: usize, y: usize) -> [u8; 4] {
    let i = (y * paint.width() as usize + x) * 4;
    paint.bytes().unwrap()[i..i + 4].try_into().unwrap()
}

#[test]
fn split_load_vector_replay_and_recolor_keep_the_two_sides_independent() {
    let split = SplitLoad {
        softness: 0.0,
        angle: 0.0,
    };
    let line = stroke(
        &[[30.0, 40.0], [164.0, 40.0]],
        [RED, BLUE],
        Some(split),
        1.0,
    );
    let draw = |lines: &[Line]| vector::render(lines, 192, 80).unwrap();
    let before = draw(std::slice::from_ref(&line));
    let saved = vector::to_geometry(&[line]);
    let back = vector::lines(&saved);
    assert!(draw(&back).bytes() == before.bytes());
    assert_eq!(sample(&before, 90, 30), [255, 0, 0, 255]);
    assert_eq!(sample(&before, 90, 50), [0, 0, 255, 255]);
    for main in [true, false] {
        let change = Restyle {
            main: main.then_some(GREEN),
            sub: (!main).then_some(GREEN),
            ..Restyle::default()
        };
        let recolored = vector::restyled(&back, &[0], &change);
        let image = draw(&vector::lines(&vector::to_geometry(&recolored)));
        let (changed, same) = if main { (30, 50) } else { (50, 30) };
        assert_eq!(sample(&image, 90, changed), [0, 255, 0, 255]);
        assert_eq!(sample(&image, 90, same), sample(&before, 90, same));
    }
}

#[test]
fn split_load_is_absent_on_old_strokes_and_survives_a_sue_sut_round_trip() {
    let path = [[30.0, 40.0], [164.0, 40.0]];
    let original = stroke(&path, [RED, BLUE], None, 0.6);
    let mut changed = original.clone();
    changed.colors[1] = GREEN;
    let draw = |line| vector::render(&[line], 192, 80).unwrap();
    assert!(draw(original.clone()).bytes() == draw(changed).bytes());
    let brush = original.engine.unwrap().brush.unwrap();
    let mut preset = brush.preset.clone();
    let old = preset.to_bytes();
    assert!(SplitLoad::of_preset(&preset).is_none());
    let load = SplitLoad {
        softness: 0.41,
        angle: -38.0,
    };
    SplitLoad::write(&mut preset, Some(load));
    let bytes = brushes::sut::export(&preset, &|_| None).unwrap();
    let imported = brushes::read("Wet.sut", &bytes)
        .unwrap()
        .remove(0)
        .preset
        .unwrap();
    assert_eq!(SplitLoad::of_preset(&imported), Some(load));
    SplitLoad::write(&mut preset, None);
    assert_eq!(preset.to_bytes(), old);
}

/// Set SUE_LOAD_DIR to a temporary output folder. Top to bottom are the
/// original brush, a hard split, a feathered split, an angled flat tip
/// and a brush picking up green on only its upper side.
#[test]
#[ignore = "writes an example stroke sheet and .sut files to SUE_LOAD_DIR"]
fn split_load_sheet() {
    let dir = std::path::PathBuf::from(std::env::var_os("SUE_LOAD_DIR").expect("set SUE_LOAD_DIR"));
    std::fs::create_dir_all(&dir).unwrap();
    let mut image = RasterTile2D::new(800, 480, PixelFormat::Rgba8).unwrap();
    let colors = [[0.08, 0.21, 0.56], [0.99, 0.37, 0.16]];
    for (i, (name, softness, angle, amount)) in [
        ("Plain", 0.0, 0.0, 1.0),
        ("Two-tone round", 0.0, 0.0, 1.0),
        ("Blended stripe", 0.8, 0.0, 1.0),
        ("Slanted marker", 0.3, -32.0, 1.0),
        ("Wet double load", 0.0, 0.0, 0.28),
    ]
    .into_iter()
    .enumerate()
    {
        let center = 48.0 + 96.0 * i as f32;
        let points: Vec<_> = (0..=96)
            .map(|index| {
                let t = index as f32 / 96.0;
                let wave = if i == 4 {
                    0.0
                } else {
                    12.0 * sue_brush::math::sin(t * std::f32::consts::TAU)
                };
                [44.0 + t * 712.0, center + wave]
            })
            .collect();
        if i == 4 {
            let top = center as usize;
            let pixels = image.bytes_mut().unwrap();
            for y in top - 38..top {
                for x in 240..370 {
                    let at = (y * 800 + x) * 4;
                    pixels[at..at + 4].copy_from_slice(&[30, 164, 98, 255]);
                }
            }
        }
        let load = (i != 0).then_some(SplitLoad { softness, angle });
        let mut line = stroke(&points, colors, load, amount);
        let engine = line.engine.as_mut().unwrap();
        let brush = Arc::make_mut(engine.brush.as_mut().unwrap());
        brush.preset.name = name.to_owned();
        if i == 3 {
            brush.preset.set(param::ASPECT, 0.65);
        }
        engine.brush_hash = brush.hash();
        if i != 0 {
            let bytes = brushes::sut::export(&brush.preset, &|_| None).unwrap();
            std::fs::write(dir.join(format!("{name}.sut")), bytes).unwrap();
        }
        line.paint(&mut image);
    }
    // Show the transparent paper over white after all pickup is finished.
    for pixel in image.bytes_mut().unwrap().as_chunks_mut::<4>().0 {
        let alpha = u32::from(pixel[3]);
        for c in &mut pixel[..3] {
            *c = (255 - ((255 - u32::from(*c)) * alpha + 127) / 255) as u8;
        }
        pixel[3] = 255;
    }
    let png =
        sue_io::encode_png_rgba(image.width(), image.height(), image.bytes().unwrap()).unwrap();
    std::fs::write(dir.join("loaded-brush.png"), png).unwrap();
}
