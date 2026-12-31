//! Every built-in brush painted by the brush engine, for a change that
//! must leave the others alone: [`ledger`] writes a hash of what each one
//! lays, so the lists of two builds can be compared line by line, and
//! [`decoration_sheet`] draws decorations at several sizes along curves,
//! to look at by eye.

use std::collections::VecDeque;
use sue_core::clock::Instant;

use sue_brush::input::{Device, Kind, Sample, Settings};
use sue_brush::worker::{Brush, Canvas, Stroke};
use sue_core::{EntityId, PixelFormat, RasterTile2D};
use sue_picture::brush::engine::{builtin, line_brush};
use sue_picture::tools::{SubTool, Tool};

/// The tools that paint with a brush, and the keys of their presets.
const TOOLS: [(Tool, &str); 7] = [
    (Tool::Pen, "pen"),
    (Tool::Pencil, "pencil"),
    (Tool::Brush, "brush"),
    (Tool::Airbrush, "airbrush"),
    (Tool::Decoration, "decoration"),
    (Tool::Eraser, "eraser"),
    (Tool::Blend, "blend"),
];

/// `sub`'s brush at `scale` times its size, in a dark ink.
fn brush(key: &str, sub: &SubTool, scale: f32) -> Option<Brush> {
    let base = builtin(key, &sub.name)?;
    let tip = sue_picture::brush::Tip {
        size: sub.tip.size * scale,
        ..sub.tip
    };
    let line = line_brush(&tip, Some(&base));
    let resources = line.resources();
    Some(Brush::new(line.preset, [0.1, 0.1, 0.16]).with(resources, [0.9, 0.6, 0.1]))
}

/// Paints `path` (a place and a pressure, a 240th of a second apart).
fn paint(brush: &Brush, path: &[([f32; 2], f32)], raster: &mut RasterTile2D) {
    let mut settings = Settings::new(Device::Pen);
    settings.seed = 0x5EED_0085;
    let canvas = Canvas {
        snapshot: Some(raster.clone()),
        ..Canvas::default()
    };
    let mut stroke = Stroke::on(brush, settings, 1, canvas);
    let mut queue = VecDeque::new();
    let time = |at: usize| 5.0 + at as f64 / 240.0;
    for (at, (place, pressure)) in path.iter().enumerate() {
        let kind = if at == 0 { Kind::Down } else { Kind::Move };
        queue.push_back(Sample::new(kind, *place, time(at)).pressing(*pressure));
        if at % 4 == 3 {
            stroke.update(&mut queue, None, None).expect("laid");
        }
    }
    let last = path[path.len() - 1].0;
    queue.push_back(Sample::new(Kind::Up, last, time(path.len())));
    stroke.update(&mut queue, None, None).expect("laid");
    stroke.let_go_of_layer();
    stroke
        .commit(raster, [0, 0], EntityId::from_u128(85), "Stroke")
        .expect("merged");
}

/// A wave to the right that swells and fades.
fn wave(from: [f32; 2], long: f32, high: f32) -> Vec<([f32; 2], f32)> {
    (0..=160)
        .map(|step| {
            let t = step as f32 / 160.0;
            let turn = t * std::f32::consts::TAU;
            (
                [from[0] + long * t, from[1] + high * turn.sin()],
                0.2 + 0.8 * (t * std::f32::consts::PI).sin(),
            )
        })
        .collect()
}

/// A loop that crosses itself.
fn turn_back(middle: [f32; 2], radius: f32) -> Vec<([f32; 2], f32)> {
    (0..=200)
        .map(|step| {
            let turn = step as f32 / 200.0 * 7.5;
            let reach = radius * (1.0 - step as f32 / 600.0);
            (
                [
                    middle[0] - reach * turn.cos() * 1.5,
                    middle[1] - reach * turn.sin(),
                ],
                0.7,
            )
        })
        .collect()
}

/// Bands of color, and a clear one, so a mixing brush has paint to move.
fn ground(width: u32, height: u32) -> RasterTile2D {
    let bytes = (0..width * height)
        .flat_map(|at| {
            let (x, y) = (at % width, at / width);
            let [r, g, b] = [[200, 60, 40], [40, 160, 90], [230, 210, 60]][(x / 64 % 3) as usize];
            if y / 90 % 3 == 2 {
                [0; 4]
            } else {
                [r, g, b, 255]
            }
        })
        .collect();
    RasterTile2D::from_bytes(width, height, PixelFormat::Rgba8, bytes).unwrap()
}

/// FNV-1a over `bytes`.
fn fnv(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, &byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

/// Writes one line per built-in brush and size to the file
/// `SUE_BRUSH_LEDGER` names: the hash of what it paints. The fastest of
/// five runs goes to a file beside it, ending in `.times`.
/// `SUE_BRUSH_LEDGER_ONLY` keeps the brushes whose tool and name hold
/// one of its texts, with commas between them.
#[test]
#[ignore = "writes a list to compare two builds with"]
fn ledger() {
    let path = std::env::var("SUE_BRUSH_LEDGER").expect("set SUE_BRUSH_LEDGER");
    let only = std::env::var("SUE_BRUSH_LEDGER_ONLY").unwrap_or_default();
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let base = ground(700, 540);
    let (mut hashes, mut times) = (String::new(), String::new());
    for (tool, key) in TOOLS {
        for sub in tool.sub_tools() {
            let name = format!("{key}/{}", sub.name);
            if !only.split(',').any(|text| name.contains(text)) {
                continue;
            }
            for scale in [0.4_f32, 1.0, 2.2] {
                let Some(brush) = brush(key, &sub, scale) else {
                    continue;
                };
                let mut fastest = f64::INFINITY;
                let mut hash = 0;
                for _ in 0..5 {
                    let mut raster = base.clone();
                    let start = Instant::now();
                    paint(&brush, &wave([40.0, 120.0], 610.0, 50.0), &mut raster);
                    paint(&brush, &turn_back([350.0, 340.0], 130.0), &mut raster);
                    fastest = fastest.min(start.elapsed().as_secs_f64());
                    hash = fnv(raster.bytes().unwrap());
                }
                assert_ne!(hash, 0);
                hashes += &format!("{name} {scale} {hash:016x}\n");
                times += &format!("{name} {scale} {:.2} ms\n", fastest * 1e3);
            }
        }
    }
    std::fs::write(&path, hashes).unwrap();
    std::fs::write(format!("{path}.times"), times).unwrap();
}

/// A building's band goes on after its repeat as it began, with no join
/// to see, and ends cleanly.
#[test]
fn a_band_repeats_without_a_join() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let subs = Tool::Decoration.sub_tools();
    for (name, long) in [
        ("Brick wall", 2),
        ("Cobbles", 2),
        ("Roof tiles", 2),
        ("Windows", 2),
        ("Wooden fence", 2),
        ("Chain-link fence", 2),
        ("Railing", 2),
        ("Power lines", 3),
        ("Bark", 3),
        ("Cloth", 2),
    ] {
        let sub = subs.iter().find(|sub| sub.name == name).unwrap();
        let size = 64.0;
        let brush = brush("decoration", sub, size / sub.tip.size).unwrap();
        let (width, height) = (560_u32, 100_u32);
        let mut raster = RasterTile2D::new(width, height, PixelFormat::Rgba8).unwrap();
        // The pen bends a little as it lands and as it lifts.
        let line: Vec<_> = [[20.0, 48.6], [19.4, 50.6]]
            .into_iter()
            .chain((0..=125).map(|step| [20.0 + step as f32 * 4.0, 50.0]))
            .chain([[520.8, 51.6], [519.6, 52.8]])
            .map(|at| (at, 0.8))
            .collect();
        paint(&brush, &line, &mut raster);
        let bytes = raster.bytes().unwrap();
        let alpha = |x: u32, y: u32| i32::from(bytes[((y * width + x) * 4 + 3) as usize]);
        let tile = size as u32 * long;
        let mut inked = 0;
        for y in 0..height {
            for x in 48..500 - tile {
                let (a, b) = (alpha(x, y), alpha(x + tile, y));
                assert!((a - b).abs() <= 6, "{name} at {x}, {y}: {a} and {b}");
                inked += u32::from(a > 127);
            }
            // Nothing past the ends of the stroke, which the hand may
            // have turned by a hair.
            for x in (0..14).chain(526..width) {
                assert_eq!(alpha(x, y), 0, "{name} at {x}, {y}");
            }
        }
        assert!(inked > 500, "{name}: {inked}");
    }
}

/// Draws the Decoration sub tools `SUE_DECORATIONS` names (separated by
/// commas) into the PNG `SUE_DECORATION_SHEET` names: each along a gentle
/// wave at its own size, then small, then large round a loop that crosses
/// itself, then to the left.
#[test]
#[ignore = "draws a sheet to look at"]
fn decoration_sheet() {
    let path = std::env::var("SUE_DECORATION_SHEET").expect("set SUE_DECORATION_SHEET");
    let names = std::env::var("SUE_DECORATIONS").expect("set SUE_DECORATIONS");
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let subs = Tool::Decoration.sub_tools();
    let picked: Vec<&SubTool> = names
        .split(',')
        .map(|name| {
            subs.iter()
                .find(|sub| sub.name == name.trim())
                .unwrap_or_else(|| panic!("no decoration named {name}"))
        })
        .collect();
    let (width, row) = (1600_u32, 640_u32);
    let height = row * picked.len() as u32;
    let mut raster = RasterTile2D::new(width, height, PixelFormat::Rgba8).unwrap();
    for (at, sub) in picked.iter().enumerate() {
        let top = (row * at as u32) as f32;
        let sized = |size: f32| brush("decoration", sub, size / sub.tip.size).unwrap();
        let own = brush("decoration", sub, 1.0).unwrap();
        paint(&own, &wave([30.0, top + 120.0], 900.0, 26.0), &mut raster);
        let small = sized(sub.tip.size * 0.4);
        paint(&small, &wave([30.0, top + 280.0], 900.0, 14.0), &mut raster);
        let tiny = sized(sub.tip.size * 0.18);
        paint(&tiny, &wave([30.0, top + 350.0], 900.0, 8.0), &mut raster);
        let back: Vec<_> = wave([30.0, top + 430.0], 900.0, 14.0)
            .into_iter()
            .rev()
            .collect();
        paint(&small, &back, &mut raster);
        let round = sized(sub.tip.size * 0.7);
        paint(
            &round,
            &turn_back([1280.0, top + 320.0], 190.0),
            &mut raster,
        );
        let line = |a: [f32; 2], b: [f32; 2]| -> Vec<([f32; 2], f32)> {
            (0..=60)
                .map(|k| {
                    let t = k as f32 / 60.0;
                    ([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t], 0.6)
                })
                .collect()
        };
        paint(
            &small,
            &line([60.0, top + 600.0], [600.0, top + 500.0]),
            &mut raster,
        );
        paint(
            &small,
            &line([300.0, top + 480.0], [380.0, top + 630.0]),
            &mut raster,
        );
    }
    let mut white = raster.bytes().unwrap().to_vec();
    for pixel in white.chunks_mut(4) {
        let a = u16::from(pixel[3]);
        for channel in &mut pixel[..3] {
            *channel = (255 - a + u16::from(*channel) * a / 255) as u8;
        }
        pixel[3] = 255;
    }
    let png = sue_io::encode_png_rgba(width, height, &white).unwrap();
    std::fs::write(path, png).unwrap();
}
