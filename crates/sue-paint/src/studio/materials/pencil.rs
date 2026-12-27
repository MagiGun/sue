//! Mouse comparisons through Paint's sub tool, tip library and stroke
//! replay. The PNG sheets are opt-in so normal tests never write files.

use crate::{
    canvas::engine::{behaviours_of, brush_of},
    tools::{SubTool, Tool},
    vector::LineBrush,
};
use sue_brush::{
    input::{Device, Kind, Sample, Settings},
    paint::Colors,
    replay::{self, ENGINE, Recorder},
    texture::{TextureMode, TextureSettings},
};
use sue_core::{PixelFormat, RasterTile2D};

fn matched(mut sub: SubTool) -> LineBrush {
    sub.tip.size = 22.5;
    sub.tip.opacity = 1.0;
    brush_of(&sub, false, false).unwrap()
}

fn pencil(previous: bool) -> LineBrush {
    let mut sub = SubTool::builtin(Tool::Pencil, "Pencil").unwrap();
    if previous {
        // Reproduce the factory Pencil at fa1d7a17. Both versions use
        // full tool opacity, overriding the old 90% starting value.
        sub.tip.shape = 0;
        sub.tip.turn_jitter = 0.0;
        sub.tip.grain = 0.8;
        sub.tip.spacing = 0.06;
        let mut paint = behaviours_of(&sub);
        paint.texture.as_mut().unwrap().settings = TextureSettings {
            mode: TextureMode::Subtract,
            strength: sub.tip.grain,
            ..TextureSettings::default()
        };
        sub.behaviours = Some(paint);
    }
    matched(sub)
}

fn paint(brush: &LineBrush, raster: &mut RasterTile2D, stroke: &[[f32; 2]], seed: u64) {
    paint_with_pressure(brush, raster, stroke, seed, None);
}

fn paint_with_pressure(
    brush: &LineBrush,
    raster: &mut RasterTile2D,
    stroke: &[[f32; 2]],
    seed: u64,
    pressure: Option<f32>,
) {
    paint_samples(brush, raster, stroke, seed, |_| pressure);
}

fn paint_samples(
    brush: &LineBrush,
    raster: &mut RasterTile2D,
    stroke: &[[f32; 2]],
    seed: u64,
    pressure: impl Fn(usize) -> Option<f32>,
) {
    let mut settings = Settings::new(if pressure(0).is_some() {
        Device::Pen
    } else {
        Device::MOUSE
    });
    settings.seed = seed;
    let colors = Colors {
        main: [0.0; 3],
        sub: [1.0; 3],
    };
    let mut packets = Recorder::new(ENGINE, brush.hash(), &settings, colors, Vec::new());
    for (i, &at) in stroke.iter().enumerate() {
        let kind = if i == 0 { Kind::Down } else { Kind::Move };
        packets.take(Sample {
            pressure: pressure(i),
            ..Sample::new(kind, at, i as f64 * 0.008)
        });
    }
    packets.take(Sample::new(
        Kind::Up,
        *stroke.last().unwrap(),
        stroke.len() as f64 * 0.008,
    ));
    replay::paint(
        &packets.finish(),
        &brush.preset,
        brush.resources(),
        raster,
        [0, 0],
        false,
    )
    .unwrap();
}

fn alpha(raster: &RasterTile2D, x: u32, y: u32) -> u8 {
    raster.bytes().unwrap()[((y * raster.width() + x) * 4 + 3) as usize]
}

#[test]
fn pencil_shows_paper_through_the_center_and_tracks_pen_pressure() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let lead = pencil(false);
    // The sheet's first long stroke, including the same paper coordinates
    // and seed. Sample well inside both edges, away from the end caps.
    let stroke: Vec<_> = (0..=216).map(|i| [80.0 + 4.0 * i as f32, 166.0]).collect();
    let body = |pressure| {
        let mut tile = RasterTile2D::new(1024, 192, PixelFormat::Rgba8).unwrap();
        paint_with_pressure(&lead, &mut tile, &stroke, 1243, pressure);
        let mut sum = 0_u32;
        let mut open = 0;
        let mut dark = 0;
        let mut count = 0;
        for y in 161..171 {
            for x in 120..905 {
                let a = alpha(&tile, x, y);
                sum += u32::from(a);
                open += i32::from(a < 64);
                dark += i32::from(a > 224);
                count += 1;
            }
        }
        let mean = sum as f32 / count as f32;
        eprintln!(
            "{pressure:?}: center alpha {mean:.1} / 255, {open} open, {dark} dark of {count}"
        );
        if pressure.is_none() {
            // Both the paper and the lead must show. A flat gray stripe
            // could meet the mean alone.
            assert!((165.0..205.0).contains(&mean));
            // Graphite should give us midtones, not a stencil of black
            // islands surrounded by white. Keep texture and the dark core.
            assert!(open * 40 < count);
            assert!(dark * 16 > count && dark * 2 < count);
            assert!((count - open - dark) * 2 > count);
        }
        mean
    };
    let mouse = body(None);
    let light = body(Some(0.2));
    let medium = body(Some(0.55));
    let firm = body(Some(1.0));
    assert!(light > 5.0 && light + 20.0 < medium && medium + 40.0 < firm);
    assert!((mouse - firm).abs() < 5.0);
}

#[test]
fn pencil_edges_break_up_and_crossings_gain_less_density() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let stroke: Vec<_> = (0..=56).map(|x| [16.0 + x as f32 * 4.0, 128.0]).collect();
    let cross: Vec<_> = stroke.iter().map(|p| [p[1], p[0]]).collect();
    let blank = || RasterTile2D::new(256, 256, PixelFormat::Rgba8).unwrap();
    let center = |tile: &RasterTile2D| {
        let mut total = 0;
        for y in 122..134 {
            for x in 122..134 {
                total += u32::from(alpha(tile, x, y));
            }
        }
        total as f32 / 144.0
    };
    let gain = |brush: &LineBrush, mut tile: RasterTile2D| {
        let before = center(&tile);
        paint(brush, &mut tile, &cross, 29);
        let increase = center(&tile) - before;
        eprintln!("center alpha {before:.1}, crossing adds {increase:.1} / 255");
        assert!(before > 70.0);
        increase
    };
    let old = pencil(true);
    let lead = pencil(false);
    assert!(old.resources().pictures.is_empty());
    assert_eq!(lead.resources().pictures.len(), 1);
    assert!(!lead.preset.build_up);
    let (mut a, mut b, mut repeat) = (blank(), blank(), blank());
    paint(&old, &mut a, &stroke, 11);
    paint(&lead, &mut b, &stroke, 11);
    paint(&lead, &mut repeat, &stroke, 11);
    assert_eq!(b.bytes().unwrap(), repeat.bytes().unwrap());
    let edge: Vec<_> = (40..216).map(|x| alpha(&b, x, 137)).collect();
    assert!(edge.iter().any(|&a| a < 30));
    assert!(edge.iter().any(|&a| a > 80));
    // With variation disabled we should still see precisely the old
    // fixed-paper behavior, even with a different stroke seed.
    let mut fixed = SubTool::builtin(Tool::Pencil, "Pencil").unwrap();
    let mut behaviour = behaviours_of(&fixed);
    behaviour.texture.as_mut().unwrap().settings.vary_stroke = false;
    fixed.behaviours = Some(behaviour);
    let fixed = matched(fixed);
    let mut paper = blank();
    paint(&fixed, &mut paper, &stroke, 11);
    let extra = gain(&fixed, paper);
    assert!(extra < 15.0 && extra < gain(&old, a));

    // Fresh graphite should fill some of the remaining gaps on a second
    // pass without covering the whole paper. Compare multiple crossings,
    // since a single 12 px patch may land on a light or a dark cluster.
    let crossings = |brush: &LineBrush| {
        let mut increase = 0.0;
        for i in 0..12 {
            let x = 40 + 16 * i;
            let mut tile = blank();
            paint(brush, &mut tile, &stroke, 11 + u64::from(i));
            let sum = |tile: &RasterTile2D| {
                (122..134)
                    .flat_map(|y| (x - 6..x + 6).map(move |x| f32::from(alpha(tile, x, y))))
                    .sum::<f32>()
            };
            let before = sum(&tile);
            let cross: Vec<_> = stroke.iter().map(|p| [x as f32, p[0]]).collect();
            paint(brush, &mut tile, &cross, 29 + u64::from(i));
            increase += sum(&tile) - before;
        }
        increase / (12.0 * 144.0)
    };
    let stable = crossings(&fixed);
    let fresh = crossings(&lead);
    let original = crossings(&old);
    eprintln!("mean crossing gain fixed {stable:.1}, varying {fresh:.1}, original {original:.1}");
    assert!(stable + 5.0 < fresh && fresh < original && fresh < 43.0);

    // A small lead still makes a readable mark after mip filtering.
    let mut small = SubTool::builtin(Tool::Pencil, "Pencil").unwrap();
    small.tip.size = 3.0;
    let mut tile = blank();
    paint(
        &brush_of(&small, false, false).unwrap(),
        &mut tile,
        &stroke,
        11,
    );
    let visible = (40..216)
        .filter(|&x| alpha(&tile, x, 127).max(alpha(&tile, x, 128)) > 20)
        .count();
    assert!(visible > 130, "{visible} visible columns");
}

#[test]
fn short_cleanup_marks_stop_at_the_mouse_and_saved_controls_win() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let mut pen = SubTool::builtin(Tool::Pen, "G-pen").unwrap();
    pen.tip.size = 2.0;
    pen.tip.aa = crate::brush::AntiAlias::None;
    let line = brush_of(&pen, false, false).unwrap();
    let mut tile = RasterTile2D::new(64, 32, PixelFormat::Rgba8).unwrap();
    let path = [[12.0, 16.0], [19.0, 16.0], [26.0, 16.0], [33.0, 16.0]];
    paint(&line, &mut tile, &path, 7);
    assert!(alpha(&tile, 22, 16) > 0);
    assert!((35..64).all(|x| (0..32).all(|y| alpha(&tile, x, y) == 0)));

    pen.stabilization = 19;
    pen.smart_shape = true;
    pen.adjust_by_speed = true;
    pen.flick = true;
    let saved = crate::brush_rows::to_preset(&pen).unwrap();
    let restored = crate::brush_rows::from_preset(Tool::Pen, &saved);
    assert_eq!(restored.stabilization, 19);
    assert!(restored.smart_shape && restored.adjust_by_speed && restored.flick);
}

fn sheet(brush: &LineBrush, name: &str) {
    let mut tile = RasterTile2D::new(1024, 1024, PixelFormat::Rgba8).unwrap();
    let mut strokes = Vec::new();
    for x in 0..9 {
        strokes.push(vec![[96.0 + x as f32 * 104.0, 80.0]]);
    }
    for row in 0..3 {
        strokes.push(
            (0..=216)
                .map(|i| {
                    let x = 80.0 + 4.0 * i as f32;
                    let wave = (x * 0.015).sin() * (row as f32 * 32.0);
                    [x, 166.0 + 120.0 * row as f32 + wave]
                })
                .collect(),
        );
    }
    for i in 0..6 {
        for sign in [-1.0, 1.0] {
            strokes.push(
                (0..=88)
                    .map(|j| {
                        let t = j as f32 / 88.0;
                        [
                            220.0 + i as f32 * 116.0 + sign * 140.0 * (2.0 * t - 1.0),
                            540.0 + 244.0 * t,
                        ]
                    })
                    .collect(),
            );
        }
    }
    strokes.push(
        (0..=440)
            .map(|i| {
                let t = i as f32 * std::f32::consts::TAU / 440.0;
                [512.0 + 430.0 * t.sin(), 900.0 + 68.0 * (4.0 * t).sin()]
            })
            .collect(),
    );
    for (i, stroke) in strokes.iter().enumerate() {
        paint(brush, &mut tile, stroke, 1234 + i as u64);
    }
    assert!(
        tile.bytes()
            .unwrap()
            .as_chunks::<4>()
            .0
            .iter()
            .any(|p| p[3] != 0)
    );
    let png = sue_io::encode_png_rgba(1024, 1024, tile.bytes().unwrap()).unwrap();
    let directory = std::path::PathBuf::from(std::env::var_os("SUE_PENCIL_SHEETS").unwrap());
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::write(directory.join(name), png).unwrap();
}

#[test]
#[ignore = "set SUE_PENCIL_SHEETS to an output directory for visual comparison"]
fn pencil_mouse_sheets() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    sheet(&pencil(false), "A.png");
    sheet(&pencil(true), "B.png");
}

#[test]
#[ignore = "set SUE_PENCIL_SUT to the tutorial pencil and SUE_PENCIL_SHEETS to an output directory"]
fn pencil_imported_mouse_sheet() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let file = std::fs::read(std::env::var_os("SUE_PENCIL_SUT").unwrap()).unwrap();
    let source = sue_io::brushes::read("pencil.sut", &file)
        .unwrap()
        .remove(0);
    eprintln!("Imported tip and paper status {:?}", source.status);
    assert!(!source.status.missing);
    let (sub, _) = super::downloaded_sub_tool(Tool::Decoration, &source, None).unwrap();
    let shape = crate::brush::shape(sub.tip.shape).unwrap();
    assert!(shape.cover.contains(&0.0));
    assert!(shape.cover.iter().any(|&a| a > 0.5));
    let mut custom = sub.clone();
    let line = matched(sub);
    assert_eq!(line.resources().pictures.len(), 1);
    assert!(line.resources().paper.is_some());
    sheet(&line, "imported.png");

    // The imported picture keeps its original placement until the
    // artist opts in. The selection survives a native preset save.
    let texture = custom
        .behaviours
        .as_mut()
        .unwrap()
        .texture
        .as_mut()
        .unwrap();
    assert!(!texture.settings.follow_size && !texture.settings.vary_stroke);
    texture.settings.follow_size = true;
    texture.settings.vary_stroke = true;
    let native = crate::brush_rows::to_preset(&custom).unwrap();
    let restored = crate::brush_rows::from_preset(Tool::Decoration, &native);
    let line = matched(restored);
    assert_eq!(line.resources().pictures.len(), 1);
    assert!(line.resources().paper.is_some());
    let settings = sue_brush::paint::Behaviours::from_preset(&line.preset)
        .texture
        .unwrap()
        .settings;
    assert!(settings.follow_size && settings.vary_stroke);
    assert!(settings.scale_at(6.0) < settings.scale_at(60.0));
    sheet(&line, "imported-varied.png");
}

mod grain;
mod media;

mod dynamics;
