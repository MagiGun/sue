//! A wash uses the same stored brush for vector replay, the sample
//! sheet and the importable examples.

use std::sync::Arc;
use sue_brush::paint::wet::{MixingSpace, SplitLoad};
use sue_brush::paint::{Behaviours, WatercolorEdge, key};
use sue_core::{PixelFormat, RasterTile2D};
use sue_io::brushes;
use sue_model::BrushPreset;
use sue_model::brush::Mixing;
use sue_picture::brush::Tip;
use sue_picture::vector::{self, Line};

fn preset(line: &Line) -> &BrushPreset {
    &line.engine.as_ref().unwrap().brush.as_ref().unwrap().preset
}

fn wash(path: &[[f32; 2]], name: &str, pooling: f32, split: bool) -> Line {
    let tip = Tip {
        size: 58.0,
        hardness: 0.87,
        opacity: 0.82,
        mix: 0.6,
        spacing: 0.05,
        follow: true,
        ..Tip::default()
    };
    let mut line =
        vector::figure_engine_line(path, tip, [[0.2, 0.46, 0.78], [0.91, 0.23, 0.43]], false);
    let engine = line.engine.as_mut().unwrap();
    let brush = Arc::make_mut(engine.brush.as_mut().unwrap());
    let p = &mut brush.preset;
    p.name = name.to_owned();
    p.build_up = false;
    p.mix = Some(Mixing {
        load: 0.72,
        pull: 0.32,
        ..Mixing::new(0.6)
    });
    MixingSpace::Pigment.write(p);
    if split {
        SplitLoad::write(
            p,
            Some(SplitLoad {
                softness: 0.9,
                angle: 0.0,
            }),
        );
    }
    Behaviours {
        watercolor: Some(WatercolorEdge {
            range: 11.0,
            opacity: 0.32,
            darkness: 0.8,
            blur: 1.0,
            after_stroke: false,
        }),
        pooling,
        ..Behaviours::default()
    }
    .write_to(p);
    engine.brush_hash = brush.hash();
    line
}

#[test]
fn watercolor_pooling_survives_sue_sut_and_vector_replay() {
    let path = [[36.0, 48.0], [170.0, 48.0]];
    let plain = wash(&path, "Wash", 0.0, false);
    let pooled = wash(&path, "Wash", 1.0, false);
    let draw = |line: &Line| vector::render(std::slice::from_ref(line), 208, 96).unwrap();
    let original = draw(&plain);
    let wet = draw(&pooled);
    let alpha = |r: &RasterTile2D| r.bytes().unwrap()[(48 * 208 + 100) * 4 + 3];
    assert!(alpha(&wet) > 0 && alpha(&wet) < alpha(&original) / 2);
    let restored = vector::lines(&vector::to_geometry(std::slice::from_ref(&pooled)));
    assert!(draw(&restored[0]).bytes() == wet.bytes());
    let p = preset(&pooled);
    let file = brushes::sut::export(p, &|_| None).unwrap();
    let imported = brushes::read("Wash.sut", &file)
        .unwrap()
        .remove(0)
        .preset
        .unwrap();
    assert_eq!(Behaviours::from_preset(&imported).pooling, 1.0);
    assert_eq!(
        Behaviours::from_preset(&imported).watercolor,
        Behaviours::from_preset(p).watercolor
    );
    let mut off = p.clone();
    let mut settings = Behaviours::from_preset(p);
    settings.pooling = 0.0;
    settings.write_to(&mut off);
    assert_eq!(off.value(key::WATERCOLOR_POOLING), None);
    assert_eq!(off.to_bytes(), preset(&plain).to_bytes());
}

#[test]
fn vivid_wet_wash_keeps_coverage_and_replays_with_the_brush() {
    let path = [[36.0, 48.0], [170.0, 48.0]];
    let mut line = wash(&path, "Vivid wash", 0.0, false);
    let draw = |line: &Line| vector::render(std::slice::from_ref(line), 208, 96).unwrap();
    let plain = draw(&line);
    let engine = line.engine.as_mut().unwrap();
    let brush = Arc::make_mut(engine.brush.as_mut().unwrap());
    let mut settings = Behaviours::from_preset(&brush.preset);
    settings.vivid = Some(sue_brush::paint::VividEdge {
        strength: 0.95,
        vividness: 0.9,
    });
    settings.write_to(&mut brush.preset);
    engine.brush_hash = brush.hash();
    let bright = draw(&line);
    let mut changed = 0;
    for (a, b) in plain
        .bytes()
        .unwrap()
        .as_chunks::<4>()
        .0
        .iter()
        .zip(bright.bytes().unwrap().as_chunks::<4>().0.iter())
    {
        assert_eq!(a[3], b[3]);
        changed += usize::from(a != b);
    }
    assert!(changed > 100);
    let restored = vector::lines(&vector::to_geometry(std::slice::from_ref(&line)));
    assert!(draw(&restored[0]).bytes() == bright.bytes());
    let file = brushes::sut::export(preset(&line), &|_| None).unwrap();
    let imported = brushes::read("Vivid.sut", &file)
        .unwrap()
        .remove(0)
        .preset
        .unwrap();
    assert_eq!(Behaviours::from_preset(&imported).vivid, settings.vivid);
}

/// Same path on clear paper, top to bottom: unpooled, 55%, full,
/// then full pooling with two colors. Flatten only the comparison PNG.
#[test]
#[ignore = "writes a stroke strip and three original brushes to SUE_WATERCOLOR_DIR"]
fn watercolor_pooling_sheet() {
    let dir = std::path::PathBuf::from(std::env::var_os("SUE_WATERCOLOR_DIR").unwrap());
    std::fs::create_dir_all(&dir).unwrap();
    let mut image = RasterTile2D::new(864, 416, PixelFormat::Rgba8).unwrap();
    for (row, (name, amount, split)) in [
        ("Plain", 0.0, false),
        ("Tidal wash", 0.55, false),
        ("Pooled wash", 1.0, false),
        ("Two-color tide", 1.0, true),
    ]
    .into_iter()
    .enumerate()
    {
        let points: Vec<_> = (0..=128)
            .map(|i| {
                let t = i as f32 / 128.0;
                let wave = sue_brush::math::sin(t * std::f32::consts::TAU * 1.5);
                [52.0 + 760.0 * t, 52.0 + 104.0 * row as f32 + 13.0 * wave]
            })
            .collect();
        let line = wash(&points, name, amount, split);
        line.paint(&mut image);
        if row != 0 {
            let file = brushes::sut::export(preset(&line), &|_| None).unwrap();
            std::fs::write(dir.join(format!("{name}.sut")), file).unwrap();
        }
    }
    for px in image.bytes_mut().unwrap().as_chunks_mut::<4>().0 {
        let a = u32::from(px[3]);
        for c in &mut px[..3] {
            *c = (255 - ((255 - u32::from(*c)) * a + 127) / 255) as u8;
        }
        px[3] = 255;
    }
    let png =
        sue_io::encode_png_rgba(image.width(), image.height(), image.bytes().unwrap()).unwrap();
    std::fs::write(dir.join("watercolor-pooling.png"), png).unwrap();
}

/// Two columns use identical pen packets. Each right-hand brush can
/// also be installed in Sue through Add from downloads.
#[test]
#[ignore = "writes a comparison sheet and six original brushes to SUE_INK_DIR"]
fn ink_response_sheet() {
    use std::f32::consts::TAU;
    use sue_brush::input::{Device, Kind, Sample, Settings, StrokeResponse};
    use sue_brush::math::{cos, sin};
    use sue_brush::paint::{Resources, VividEdge};
    use sue_brush::worker::{Brush, Stroke};
    use sue_model::brush::{Binding, EngineKind, input, param};

    const WIDTH: usize = 800;
    const HEIGHT: usize = 184;
    let dir = std::path::PathBuf::from(std::env::var_os("SUE_INK_DIR").expect("set SUE_INK_DIR"));
    std::fs::create_dir_all(&dir).unwrap();
    let cases = [
        ("Tempo ink", [0.09, 0.16, 0.32], 40.0, 0.52),
        ("Loop pen", [0.06, 0.40, 0.38], 20.0, 0.36),
        ("Soft ends", [0.75, 0.26, 0.16], 68.0, 0.65),
        ("Steady pen", [0.15, 0.18, 0.28], 26.0, 0.49),
        ("Deep wash", [0.52, 0.41, 0.74], 98.0, 0.69),
        ("Two-color bloom", [0.12, 0.58, 0.75], 104.0, 0.78),
    ];
    let mut sheet = vec![255_u8; 2 * WIDTH * HEIGHT * cases.len() * 4];
    for (row, (name, color, size, seconds)) in cases.into_iter().enumerate() {
        let mut preset = BrushPreset::new(name);
        preset.set(param::SIZE, size);
        preset.set(param::HARDNESS, if row >= 4 { 0.85 } else { 1.0 });
        preset
            .dynamics
            .push(Binding::new(param::SIZE, input::PRESSURE).range(0.25, 1.0));
        let mut response = StrokeResponse::default();
        match row {
            1 => {
                // Fast coils. The chord across a turn underestimates speed.
                response.full_speed = 5800.0;
                preset
                    .dynamics
                    .push(Binding::new(param::SIZE, input::SPEED).range(0.08, 1.0));
                preset
                    .dynamics
                    .push(Binding::new(param::OPACITY, input::SPEED).range(0.16, 1.0));
            }
            2 => {
                preset.taper.start = 220.0;
                preset.taper.end = 220.0;
                preset.taper.opacity = true;
            }
            3 => preset.input.stabilization = 100,
            4 | 5 => {
                response.hold_lift = true;
                preset.set(param::OPACITY, 0.84);
                Behaviours {
                    watercolor: Some(WatercolorEdge {
                        range: 16.0,
                        opacity: 0.74,
                        darkness: 0.45,
                        ..WatercolorEdge::default()
                    }),
                    pooling: 0.75,
                    ..Behaviours::default()
                }
                .write_to(&mut preset);
                if row == 5 {
                    preset.engine = EngineKind::Dab;
                    preset.mix = Some(Mixing::new(0.45));
                    MixingSpace::Pigment.write(&mut preset);
                    SplitLoad::write(
                        &mut preset,
                        Some(SplitLoad {
                            softness: 0.85,
                            angle: 0.0,
                        }),
                    );
                }
            }
            _ => {}
        }
        response.write_to(&mut preset);
        let original = preset.clone();
        match row {
            0 => {
                response.full_speed = 2400.0;
                response.correct_velocity = true;
                preset
                    .dynamics
                    .push(Binding::new(param::SIZE, input::SPEED).range(0.15, 1.0));
                preset
                    .dynamics
                    .push(Binding::new(param::OPACITY, input::SPEED).range(0.24, 1.0));
            }
            1 => response.correct_velocity = true,
            2 => {
                response.size_min = 0.55;
                response.opacity_min = 0.8;
                response.density_min = Some(0.7);
            }
            3 => response.stroke_preview = true,
            _ => {
                let mut paint = Behaviours::from_preset(&preset);
                paint.vivid = Some(VividEdge {
                    strength: 0.95,
                    vividness: if row == 4 { 0.18 } else { 0.98 },
                });
                paint.write_to(&mut preset);
            }
        }
        response.write_to(&mut preset);

        let file = brushes::sut::export(&preset, &|_| None).unwrap();
        let imported = brushes::read(&format!("{name}.sut"), &file)
            .unwrap()
            .remove(0)
            .preset
            .unwrap();
        assert_eq!(StrokeResponse::from_preset(&imported), response);
        assert_eq!(
            Behaviours::from_preset(&imported).vivid,
            Behaviours::from_preset(&preset).vivid
        );
        std::fs::write(dir.join(format!("{name}.sut")), file).unwrap();

        let mut samples = Vec::new();
        for i in 0..=120 {
            let t = i as f32 / 120.0;
            let u = if row == 0 { t * t } else { t };
            let x = 75.0 + 650.0 * u;
            let at = match row {
                1 => [
                    x - 41.0 * sin(TAU * 6.0 * t),
                    92.0 + 46.0 * cos(TAU * 6.0 * t),
                ],
                2 => [x, 97.0 - 40.0 * sin(TAU * 1.2 * t - 0.65)],
                3 => [x, 113.0 - 69.0 * sin(TAU * 0.5 * t)],
                _ => [x, 92.0 - 30.0 * sin(TAU * 1.25 * u - 0.8)],
            };
            let pressure = if row >= 4 {
                0.62 + 0.37 * sin(TAU * 0.5 * t)
            } else {
                0.85
            };
            let kind = if i == 0 { Kind::Down } else { Kind::Move };
            samples.push(Sample::new(kind, at, seconds * f64::from(t)).pressing(pressure));
        }
        // Show both columns of the stabilization row while still drawing.
        if row != 3 {
            let last = samples.last().unwrap();
            samples.push(Sample::new(Kind::Up, last.pos, seconds + 0.004));
        }

        for (column, brush) in [original, imported].into_iter().enumerate() {
            let brush = Brush::new(brush, color).with(Resources::default(), [0.92, 0.32, 0.44]);
            let mut stroke = Stroke::new(&brush, Settings::new(Device::Pen), 1);
            stroke
                .update(&mut samples.iter().copied().collect(), None, None)
                .unwrap();
            let mut image =
                RasterTile2D::new(WIDTH as u32, HEIGHT as u32, PixelFormat::Rgba8).unwrap();
            if row == 3 {
                let live = stroke.live();
                for (i, pixel) in image
                    .bytes_mut()
                    .unwrap()
                    .as_chunks_mut::<4>()
                    .0
                    .iter_mut()
                    .enumerate()
                {
                    let rgba = live.over((i % WIDTH) as i64, (i / WIDTH) as i64, [1.0; 4]);
                    *pixel = rgba.map(|v| (255.0 * v).round() as u8);
                }
            } else {
                stroke
                    .commit(&mut image, [0, 0], sue_core::EntityId::new(), name)
                    .unwrap();
            }
            for (i, &[r, g, b, a]) in image.bytes().unwrap().as_chunks::<4>().0.iter().enumerate() {
                let x = column * WIDTH + i % WIDTH;
                let y = row * HEIGHT + i / WIDTH;
                let start = 4 * (y * WIDTH * 2 + x);
                let rgb = [r, g, b]
                    .map(|c| (255 - ((255 - u32::from(c)) * u32::from(a) + 127) / 255) as u8);
                sheet[start..start + 3].copy_from_slice(&rgb);
            }
        }
        if row == 5 {
            // An undersized last dab used to stamp a second cyan band
            // in the middle of the cap. Check both washes on white.
            for x in [724, WIDTH + 724] {
                let green = |y: usize| sheet[4 * ((row * HEIGHT + y) * 2 * WIDTH + x) + 1];
                assert!(green(54).abs_diff(green(62)) < 20);
            }
        }
        let start = 8 * row * WIDTH * HEIGHT;
        assert!(
            sheet[start..start + 8 * WIDTH * HEIGHT]
                .as_chunks::<{ 8 * WIDTH }>()
                .0
                .iter()
                .any(|scan| scan[..4 * WIDTH] != scan[4 * WIDTH..]),
            "{name}"
        );
    }
    let png =
        sue_io::encode_png_rgba((WIDTH * 2) as u32, (HEIGHT * cases.len()) as u32, &sheet).unwrap();
    std::fs::write(dir.join("ink-response.png"), png).unwrap();
}

#[test]
fn variable_wet_paper_and_edge_round_trip_in_vectors_and_sue_sut() {
    for id in [
        "sue.brush.round_watercolor",
        "sue.brush.flat_watercolor",
        "sue.brush.wet_wash",
        "sue.brush.oil_paint",
        "sue.brush.thick_oil_paint",
    ] {
        let mut brush = sue_brush::presets::find(id).unwrap();
        brush.set(sue_model::brush::param::SIZE, 21.);
        let expected = Behaviours::from_preset(&brush);
        let file = brushes::sut::export(&brush, &|_| None).unwrap();
        let back = brushes::read("Paint.sut", &file)
            .unwrap()
            .remove(0)
            .preset
            .unwrap();
        assert_eq!(Behaviours::from_preset(&back), expected, "{id}");
        assert_eq!(
            MixingSpace::of_preset(&back),
            MixingSpace::of_preset(&brush)
        );
        let mut line = wash(&[[20., 39.], [122., 42.], [197., 55.]], "Study", 0., false);
        let engine = line.engine.as_mut().unwrap();
        let stored = Arc::make_mut(engine.brush.as_mut().unwrap());
        stored.preset = brush;
        engine.brush_hash = stored.hash();
        let draw = |lines: &[Line]| vector::render(lines, 218, 91).unwrap();
        let pixels = draw(std::slice::from_ref(&line));
        assert!(pixels.bytes().unwrap().iter().any(|&b| b != 0));
        let restored = vector::lines(&vector::to_geometry(&[line]));
        assert_eq!(Behaviours::from_preset(preset(&restored[0])), expected);
        assert!(draw(&restored).bytes() == pixels.bytes(), "{id}");
    }
}
