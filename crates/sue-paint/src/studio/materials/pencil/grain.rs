//! Compare fresh passes at identical layer coordinates, away from the tip edge.
use super::*;

const WIDTH: u32 = 576;
const HEIGHT: u32 = 150;
const SKETCH: [&str; 6] = [
    "Pencil",
    "Mechanical pencil",
    "Charcoal",
    "Crayon",
    "Pastel",
    "Chalk",
];
const SIZES: [f32; 7] = [3.0, 6.0, 12.0, 22.5, 48.0, 96.0, 128.0];

fn pass(sub: &SubTool, size: f32, seed: u64) -> RasterTile2D {
    let mut sub = sub.clone();
    sub.tip.size = size;
    let brush = brush_of(&sub, false, false).unwrap();
    let mut tile = RasterTile2D::new(WIDTH, HEIGHT, PixelFormat::Rgba8).unwrap();
    let line: Vec<_> = (0..=126)
        .map(|i| [36.0 + 4.0 * i as f32, (HEIGHT / 2) as f32])
        .collect();
    paint(&brush, &mut tile, &line, seed);
    tile
}

fn measure(a: &RasterTile2D, b: &RasterTile2D, size: f32) -> (f32, f32, f32) {
    let radius = (size * 0.2).max(1.0) as u32;
    let mut changed = 0;
    let mut n = 0;
    let (mut total, mut squares, mut steps) = (0.0_f64, 0.0, 0.0);
    for y in HEIGHT / 2 - radius..HEIGHT / 2 + radius {
        for x in 88..WIDTH - 88 {
            let value = alpha(a, x, y);
            changed += i32::from(value.abs_diff(alpha(b, x, y)) >= 24);
            let p = f64::from(value);
            total += p;
            squares += p * p;
            let dx = p - f64::from(alpha(a, x + 1, y));
            steps += dx * dx;
            n += 1;
        }
    }
    let mean = total / f64::from(n);
    // Adjacent-pixel correlation rises with grain size. Normalize by
    // variance so changing opacity alone can't pass a size comparison.
    let corr = 1.0 - steps / (2.0 * (squares - total * mean)).max(1.0);
    let fraction = changed as f32 / n as f32;
    eprintln!("{size:>5}px, mean {mean:.1}, neighbor correlation {corr:.3}, changed {fraction:.3}");
    (mean as f32, corr as f32, fraction)
}

#[test]
fn pencil_interior_changes_scale_and_varies_only_between_strokes() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let sub = SubTool::builtin(Tool::Pencil, "Pencil").unwrap();
    let rows = SIZES.map(|size| {
        let a = pass(&sub, size, 1201);
        let b = pass(&sub, size, 5923);
        let replay = pass(&sub, size, 1201);
        assert!(a.bytes().unwrap() == replay.bytes().unwrap());
        if size <= 6.0 {
            // Grain can lighten a contour, but mustn't punch holes
            // through both pixels straddling its center line.
            let solid = (88..WIDTH - 88)
                .filter(|&x| alpha(&a, x, HEIGHT / 2).max(alpha(&a, x, HEIGHT / 2 - 1)) >= 48)
                .count();
            eprintln!("{size}px readable center columns {solid} / 400");
            assert!(solid >= 396, "skipping contour at {size}px");
        }
        measure(&a, &b, size)
    });
    for (size, (mean, _, changed)) in SIZES.into_iter().zip(rows) {
        assert!(changed > 0.20, "repeated interior at {size}px");
        assert!(
            (105.0..235.0).contains(&mean),
            "lost graphite or paper at {size}px"
        );
    }
    assert!(rows[6].1 > rows[3].1 + 0.18 && rows[3].1 > rows[1].1 + 0.05);
}

#[test]
#[ignore = "set SUE_PENCIL_SHEETS to a directory for side by side comparisons"]
fn pencil_scale_and_repeat_sheets() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let sub = SubTool::builtin(Tool::Pencil, "Pencil").unwrap();
    let w = WIDTH * 2;
    let mut out = Vec::new();
    for size in SIZES {
        let a = pass(&sub, size, 1201);
        let b = pass(&sub, size, 5923);
        let radius = size.ceil() as u32 / 2 + 10;
        for y in HEIGHT / 2 - radius..HEIGHT / 2 + radius {
            for tile in [&a, &b] {
                for x in 0..WIDTH {
                    let v = 255 - alpha(tile, x, y);
                    out.extend_from_slice(&[v, v, v, 255]);
                }
            }
        }
    }
    write_sheet("sizes.png", w, &out);
    out.clear();
    for name in SKETCH {
        let mut sub = SubTool::builtin(Tool::Pencil, name).unwrap();
        sub.tip.size = 48.0;
        let brush = brush_of(&sub, false, false).unwrap();
        let line: Vec<_> = (0..=126).map(|i| [36.0 + 4.0 * i as f32, 40.0]).collect();
        let mut ramp = RasterTile2D::new(WIDTH, 80, PixelFormat::Rgba8).unwrap();
        paint_samples(&brush, &mut ramp, &line, 1201, |i| {
            Some(0.10 + 0.90 * i as f32 / 126.0)
        });
        let mouse = pass(&sub, 48.0, 1201);
        for y in 0..80 {
            for (tile, row) in [(&ramp, y), (&mouse, y + HEIGHT / 2 - 40)] {
                for x in 0..WIDTH {
                    let v = 255 - alpha(tile, x, row);
                    out.extend_from_slice(&[v, v, v, 255]);
                }
            }
        }
    }
    write_sheet("sketch.png", w, &out);
}

fn write_sheet(name: &str, w: u32, out: &[u8]) {
    let png = sue_io::encode_png_rgba(w, out.len() as u32 / (4 * w), out).unwrap();
    let dir = std::path::PathBuf::from(std::env::var_os("SUE_PENCIL_SHEETS").unwrap());
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(name), png).unwrap();
}

#[test]
fn sketch_presets_and_independent_texture_switches_survive_save() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    for name in SKETCH {
        let mut sub = SubTool::builtin(Tool::Pencil, name).unwrap();
        let mut b = behaviours_of(&sub);
        let settings = b.texture.as_ref().unwrap().settings;
        assert!(settings.follow_size && settings.vary_stroke, "{name}");
        let a = pass(&sub, 48.0, 1201);
        let alt = pass(&sub, 48.0, 5923);
        eprint!("{name} factory ");
        let (_, _, changed) = measure(&a, &alt, 48.0);
        assert!(changed > 0.04, "no visible variation for {name}");
        let restored = |sub: &SubTool| {
            let saved = crate::brush_rows::to_preset(sub).unwrap();
            let read = sue_model::BrushPreset::from_bytes(&saved.to_bytes()).unwrap();
            crate::brush_rows::from_preset(Tool::Pencil, &read)
        };
        for (follow_size, vary_stroke) in
            [(true, true), (false, true), (true, false), (false, false)]
        {
            let expected = TextureSettings {
                follow_size,
                vary_stroke,
                scale: 0.72,
                ..settings
            };
            b.texture.as_mut().unwrap().settings = expected;
            sub.behaviours = Some(b.clone());
            let reloaded = restored(&sub);
            let actual = behaviours_of(&reloaded).texture.unwrap().settings;
            assert_eq!(actual, expected, "{name}");
            if !follow_size {
                assert_eq!(actual.scale_at(3.0), actual.scale_at(96.0));
            }
            if vary_stroke && follow_size {
                let a = pass(&reloaded, 48.0, 1201);
                let b = pass(&reloaded, 48.0, 5923);
                eprint!("{name} ");
                let (_, _, changed) = measure(&a, &b, 48.0);
                assert!(changed > 0.04, "no visible variation for {name}");
            }
        }
    }
}
