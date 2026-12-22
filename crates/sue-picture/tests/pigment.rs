//! Real engine strokes through the vector and brush-file paths.

use std::sync::Arc;
use sue_brush::paint::field;
use sue_brush::paint::wet::{MixingSpace, SplitLoad};
use sue_core::{PixelFormat, RasterTile2D};
use sue_io::brushes;
use sue_model::BrushPreset;
use sue_model::brush::Mixing;
use sue_picture::brush::Tip;
use sue_picture::vector::{self, Line, Restyle};

const YELLOW: [f32; 3] = [1.0, 1.0, 0.0];
const BLUE: [f32; 3] = [0.0, 0.0, 1.0];

fn edit(line: &mut Line, change: impl FnOnce(&mut BrushPreset)) {
    let engine = line.engine.as_mut().unwrap();
    let brush = Arc::make_mut(engine.brush.as_mut().unwrap());
    change(&mut brush.preset);
    engine.brush_hash = brush.hash();
}

fn preset(line: &Line) -> &BrushPreset {
    &line.engine.as_ref().unwrap().brush.as_ref().unwrap().preset
}

fn stroke(
    path: &[[f32; 2]],
    colors: [[f32; 3]; 2],
    space: MixingSpace,
    split: bool,
    size: f32,
) -> Line {
    let tip = Tip {
        size,
        mix: 0.85,
        spacing: 0.06,
        hardness: 0.83,
        follow: true,
        ..Tip::default()
    };
    let mut line = vector::figure_engine_line(path, tip, colors, false);
    edit(&mut line, |preset| {
        preset.mix = Some(Mixing {
            load: if split { 1.0 } else { 0.48 },
            pull: if split { 0.0 } else { 0.55 },
            ..Mixing::new(0.85)
        });
        SplitLoad::write(
            preset,
            split.then_some(SplitLoad {
                softness: 0.74,
                angle: 0.0,
            }),
        );
        space.write(preset);
    });
    line
}

fn draw(line: &Line) -> RasterTile2D {
    vector::render(std::slice::from_ref(line), 160, 80).unwrap()
}

fn center(tile: &RasterTile2D) -> [u8; 4] {
    let i = (40 * 160 + 80) * 4;
    tile.bytes().unwrap()[i..i + 4].try_into().unwrap()
}

fn yellow_blue() -> Line {
    stroke(
        &[[28.0, 40.5], [132.0, 40.5]],
        [YELLOW, BLUE],
        MixingSpace::Classic,
        true,
        48.0,
    )
}

#[test]
fn pigment_vector_render_replays_and_recolors_without_changing_classic_brushes() {
    let mut line = yellow_blue();
    let old_bytes = preset(&line).to_bytes();
    let old_hash = line.engine.as_ref().unwrap().brush_hash;
    let rgb = draw(&line);
    let [r, g, b, _] = center(&rgb);
    assert_eq!(r, g);
    assert!(r.abs_diff(b) < 18);
    edit(&mut line, |p| MixingSpace::Pigment.write(p));
    assert_ne!(line.engine.as_ref().unwrap().brush_hash, old_hash);
    let green = draw(&line);
    let [r, g, b, a] = center(&green);
    assert!(g > 145 && r < 28 && b < 28 && a > 245, "{r} {g} {b} {a}");
    let back = vector::lines(&vector::to_geometry(std::slice::from_ref(&line)));
    assert!(draw(&back[0]).bytes() == green.bytes());
    let red = Restyle {
        sub: Some([1.0, 0.0, 0.0]),
        ..Restyle::default()
    };
    let recolored = vector::restyled(&back, &[0], &red);
    let again = vector::lines(&vector::to_geometry(&recolored));
    let [r, g, b, _] = center(&draw(&again[0]));
    assert!(r > 230 && (100..158).contains(&g) && b < 8, "{r} {g} {b}");
    edit(&mut line, |p| MixingSpace::Classic.write(p));
    assert_eq!(old_bytes, preset(&line).to_bytes());
    assert_eq!(line.engine.as_ref().unwrap().brush_hash, old_hash);
    assert!(draw(&line).bytes() == rgb.bytes());
}

#[test]
fn pigment_is_explicit_in_sue_sut_files_and_unknown_choices_stay_inert() {
    let mut line = yellow_blue();
    let rgb = draw(&line);
    edit(&mut line, |p| {
        p.extra
            .push((field::MIXING_SPACE.to_owned(), b"ryb?".to_vec()))
    });
    let unknown = preset(&line).to_bytes();
    assert_eq!(MixingSpace::of_preset(preset(&line)), MixingSpace::Classic);
    assert!(draw(&line).bytes() == rgb.bytes());
    edit(&mut line, |p| MixingSpace::Classic.write(p));
    assert_eq!(unknown, preset(&line).to_bytes());
    edit(&mut line, |p| {
        MixingSpace::Pigment.write(p);
        MixingSpace::Pigment.write(p);
        assert_eq!(
            p.extra
                .iter()
                .filter(|(key, _)| key == field::MIXING_SPACE)
                .count(),
            1
        );
    });
    let bytes = brushes::sut::export(preset(&line), &|_| None).unwrap();
    let read = brushes::read("Twin.sut", &bytes)
        .unwrap()
        .remove(0)
        .preset
        .unwrap();
    assert_eq!(MixingSpace::of_preset(&read), MixingSpace::Pigment);
    assert_eq!(
        SplitLoad::of_preset(&read),
        SplitLoad::of_preset(preset(&line))
    );
    let mut restored = line.clone();
    edit(&mut restored, |p| *p = read);
    assert!(draw(&line).bytes() == draw(&restored).bytes());
}

const WIDTH: usize = 448;
const HEIGHT: usize = 556;

/// Both columns use the same canvas coordinates, input path and colors.
fn panel(space: MixingSpace, directory: &std::path::Path) -> RasterTile2D {
    let mut tile = RasterTile2D::new(WIDTH as u32, HEIGHT as u32, PixelFormat::Rgba8).unwrap();
    let yellow = [1.0, 0.87, 0.1];
    let blue = [0.08, 0.21, 0.76];
    let red = [0.9, 0.1, 0.06];
    for (row, colors) in [
        [yellow, blue],
        [red, yellow],
        [blue, red],
        [[0.08; 3], [0.96; 3]],
        [yellow, blue],
    ]
    .into_iter()
    .enumerate()
    {
        let y = 98.0 + row as f32 * 99.0;
        let split = row < 4;
        if !split {
            // A real dabbed stripe of underpaint. The loaded yellow
            // crosses blue on the layer and carries it onto clear paper.
            let base = Tip {
                size: 50.0,
                spacing: 0.06,
                ..Tip::default()
            };
            let path = [[118.0, y + 21.0], [150.0, y - 21.0]];
            vector::figure_engine_line(&path, base, [blue; 2], false).paint(&mut tile);
        }
        let path: Vec<_> = (0..=80)
            .map(|n| {
                let t = n as f32 / 80.0;
                let wave = sue_brush::math::sin(t * std::f32::consts::TAU);
                [52.0 + t * (WIDTH - 104) as f32, y + 10.0 * wave]
            })
            .collect();
        let line = stroke(&path, colors, space, split, if split { 68.0 } else { 54.0 });
        if space == MixingSpace::Pigment && (row == 0 || !split) {
            let mut brush = preset(&line).clone();
            let name = if split {
                "Pigment twin wash"
            } else {
                "Pigment wet carry"
            };
            brush.name = name.to_owned();
            let bytes = brushes::sut::export(&brush, &|_| None).unwrap();
            std::fs::write(directory.join(format!("{name}.sut")), bytes).unwrap();
        }
        line.paint(&mut tile);
    }
    tile
}

/// Tiny fixed headings keep the example independent of installed fonts.
fn caption(pixels: &mut [u8], text: &str, middle: usize) {
    for (index, c) in text.chars().enumerate() {
        let rows = match c {
            'R' => [30, 17, 17, 30, 20, 18, 17],
            'G' => [14, 17, 16, 23, 17, 17, 14],
            'B' => [30, 17, 17, 30, 17, 17, 30],
            'P' => [30, 17, 17, 30, 16, 16, 16],
            'I' => [14, 4, 4, 4, 4, 4, 14],
            'M' => [17, 27, 21, 21, 17, 17, 17],
            'E' => [31, 16, 16, 30, 16, 16, 31],
            'N' => [17, 25, 25, 21, 19, 19, 17],
            'T' => [31, 4, 4, 4, 4, 4, 4],
            _ => unreachable!(),
        };
        for y in 0..14 {
            for x in 0..10 {
                if rows[y / 2] & (16 >> (x / 2)) != 0 {
                    let left = middle - 7 * text.len() + 14 * index + 2;
                    let i = ((y + 24) * WIDTH * 2 + left + x) * 4;
                    pixels[i..i + 4].copy_from_slice(&[50, 60, 71, 255]);
                }
            }
        }
    }
}

/// Set SUE_PIGMENT_DIR to a temporary folder. Writes two reusable Sue
/// brushes plus real wet strokes with classic RGB and pigment side by side.
#[test]
#[ignore = "generate a real-stroke comparison and sample brushes in SUE_PIGMENT_DIR"]
fn pigment_sheet() {
    let directory =
        std::path::PathBuf::from(std::env::var_os("SUE_PIGMENT_DIR").expect("set SUE_PIGMENT_DIR"));
    std::fs::create_dir_all(&directory).unwrap();
    let mut pixels = vec![255; WIDTH * 2 * HEIGHT * 4];
    for (column, space) in [MixingSpace::Classic, MixingSpace::Pigment]
        .into_iter()
        .enumerate()
    {
        let tile = panel(space, &directory);
        for (i, src) in tile.bytes().unwrap().as_chunks::<4>().0.iter().enumerate() {
            let x = i % WIDTH + column * WIDTH;
            let at = (i / WIDTH * WIDTH * 2 + x) * 4;
            for c in 0..3 {
                let a = u32::from(src[3]);
                pixels[at + c] = (255 - ((255 - u32::from(src[c])) * a + 127) / 255) as u8;
            }
        }
    }
    caption(&mut pixels, "RGB", WIDTH / 2);
    caption(&mut pixels, "PIGMENT", WIDTH + WIDTH / 2);
    let png = sue_io::encode_png_rgba((WIDTH * 2) as u32, HEIGHT as u32, &pixels).unwrap();
    std::fs::write(directory.join("pigment.png"), png).unwrap();
}
