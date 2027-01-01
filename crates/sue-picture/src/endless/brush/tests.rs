//! Lines of every brush Sue ships, on an endless canvas.

use std::collections::HashSet;

use sue_brush::input::{Device, Kind as Phase, Pipeline, Sample, Settings};
use sue_model::BrushPreset;

use super::super::cover::{Cover, ROW, SIDE};
use super::super::line::Kind;
use super::super::live::Live;
use super::super::tests::{Page, line};
use super::super::{fitted_pens, print, tile};
use super::*;
use crate::brush::engine;
use crate::tools::{Tool, Toolbox};

const INK: [f32; 3] = [0.1, 0.25, 0.6];
const SUB: [f32; 3] = [0.9, 0.5, 0.1];

/// The brushes of the sub tools Sue ships that are more than an even
/// round tip, with their names.
fn brushes() -> Vec<(String, LineBrush)> {
    let only = std::env::var("SUE_BRUSH").unwrap_or_default();
    let toolbox = Toolbox::default();
    let mut out = Vec::new();
    for (tool, key) in [
        (Tool::Pen, "pen"),
        (Tool::Pencil, "pencil"),
        (Tool::Brush, "brush"),
        (Tool::Airbrush, "airbrush"),
        (Tool::Decoration, "decoration"),
        (Tool::Eraser, "eraser"),
    ] {
        for sub in toolbox.subs(tool) {
            let base = engine::builtin(key, &sub.name);
            let brush = engine::line_brush(&sub.tip, base.as_ref());
            let name = format!("{key}.{}", sub.name);
            if !engine::is_plain(&brush.preset) && name.contains(&only) {
                out.push((name, brush));
            }
        }
    }
    out
}

/// What the pen makes of a wave drawn with `preset` within about 400 by
/// 200 pixels: its points and the names of their extra numbers.
fn wave(preset: &BrushPreset) -> (Vec<StrokePoint>, Vec<String>) {
    let mut settings = Settings::new(Device::Pen);
    let size = preset.value(param::SIZE).unwrap_or(10.0);
    settings.step = Some((size * 0.05).clamp(0.5, 4.0));
    settings.seed = 77;
    let mut pipeline = Pipeline::new(preset, &sue_brush::paint::registry(), settings);
    for at in 0..=90_u8 {
        let t = f32::from(at) / 90.0;
        let kind = match at {
            0 => Phase::Down,
            90 => Phase::Up,
            _ => Phase::Move,
        };
        let place = [60.0 + 380.0 * t, 250.0 + 90.0 * (t * 9.0).sin()];
        let mut sample = Sample::new(kind, place, f64::from(at) * 0.008);
        sample.pressure = Some(0.25 + 0.75 * (t * 3.1).sin());
        sample.tilt = Some([0.3, 0.1]);
        pipeline.push(sample);
    }
    let keys = pipeline.extra_keys().to_vec();
    (pipeline.take_committed(), keys)
}

/// The wave as spots in units of a cell, and the line without them.
fn way(brush: LineBrush) -> (Line, Vec<Spot>) {
    let erases = brush.preset.erase;
    let brush = Brush::of(brush);
    let (points, keys) = wave(&brush.for_pen().expect("it was read"));
    let reading = Reading::new(&brush, &keys, 0.0).expect("it was read");
    let still = Turned::of([[1.0, 0.0], [0.0, 1.0]]);
    let spots: Vec<Spot> = points
        .iter()
        .map(|point| {
            let mut knot = Knot::new(point.pos.map(f64::from), f64::from(point.size) * 0.5);
            knot.strength = reading.strength(point);
            (knot, reading.pen(point, &still))
        })
        .collect();
    let brushed = Brushed::new(brush, 77, SUB, &Cell::new(0, 0, 0), 1.0);
    let paint = Line {
        kind: if erases { Kind::Erase } else { Kind::Ink },
        opacity: reading.opacity(),
        brushed: Some(Arc::new(brushed)),
        ..line(INK, Vec::new())
    };
    (paint, spots)
}

/// The line as it is kept.
fn kept(paint: &Line, spots: &[Spot]) -> Line {
    let (knots, pens) = fitted_pens(spots);
    let brushed = paint.brushed.as_ref().expect("a brush");
    Line {
        brushed: Some(Arc::new(brushed.along(&knots, &pens))),
        knots,
        ..paint.clone()
    }
}

fn amount(cover: &Cover) -> f64 {
    cover.px.iter().map(|v| f64::from(*v)).sum()
}

/// What `line` covers on `tile`.
fn covered(line: &Line, tile: &Cell) -> Cover {
    let mut cover = Cover::default();
    let map = Cell::new(0, 0, 0).map(tile).expect("near");
    tile::draw(line, &map, &mut cover, &mut tile::Hurry::default());
    cover
}

/// Every brush looks the same while it is drawn and once it is kept, is
/// as strong from near by and from far off, and has no seam where two
/// tiles meet.
#[test]
fn every_brush_looks_the_same_at_every_zoom() {
    let here = Cell::new(0, 0, 0);
    let mut told = String::new();
    for (name, brush) in brushes() {
        let (paint, spots) = way(brush);
        let line = kept(&paint, &spots);
        assert!(line.is_whole(), "{name}");
        assert!(
            line.knots.len() < spots.len(),
            "{name}: {}",
            line.knots.len()
        );
        let home = covered(&line, &here);
        let all = amount(&home);
        assert!(all > 50.0, "{name} laid {all}");

        // While it is drawn, a few points at a time.
        let on = HashSet::from([here.clone()]);
        let mut live = Live::new(sue_core::EntityId::NIL, paint.clone(), here.clone(), 0);
        let mut running = Running::new(&paint, &here, 0).expect("a brush");
        for (at, more) in spots.chunks(9).enumerate() {
            let rest = &spots[(at * 9 + more.len()).min(spots.len())..];
            running.go_on(more, &rest[..rest.len().min(4)]);
            live.paste(running.changed(), &on);
        }
        running.go_on(&[], &[]);
        running.finish();
        live.paste(running.changed(), &on);
        let shown = live.so_far(&here).expect("it is there");
        let off: f64 = (shown.px.iter().zip(&home.px))
            .map(|(a, b)| f64::from((a - b).abs()))
            .sum();
        let drawn = amount(&shown) / all - 1.0;
        assert!(drawn.abs() < 0.05, "{name} lays {drawn} more when kept");
        assert!(off < all * 0.18, "{name} is another when kept: {off} {all}");

        // Nearer and further.
        let mut sizes = Vec::new();
        for level in [-4_i64, -3, -2, -1, 1, 2, 3] {
            let share = 4.0_f64.powi(level as i32);
            let first = here.at_level(level);
            let count = if level > 0 { 1 << level } else { 1 };
            // Near by only the tiles in the middle, held against the same
            // part of the line at its own size.
            let (mut sum, mut same) = (0.0, all);
            if count <= 2 {
                for y in 0..count {
                    for x in 0..count {
                        sum += amount(&covered(&line, &first.beside([x, y])));
                    }
                }
            } else {
                let middle = count / 2;
                sum = amount(&covered(&line, &first.beside([middle, middle])));
                let wide = SIDE / count as usize;
                same = 0.0;
                for row in 0..wide {
                    let at = (1 + middle as usize * wide + row) * ROW + 1 + middle as usize * wide;
                    same += home.px[at..at + wide]
                        .iter()
                        .map(|v| f64::from(*v))
                        .sum::<f64>();
                }
            }
            let more = sum / share / same.max(1e-9) - 1.0;
            assert!(
                same < 20.0 || more.abs() < 0.25,
                "{name} lays {more} more at level {level}"
            );
            sizes.push((level, more, same));
        }
        told.push_str(&format!(
            "{name:34} knots {:4} live {:+5.1}% off {:5.1}%  ",
            line.knots.len(),
            drawn * 100.0,
            off / all * 100.0,
        ));
        for (level, by, same) in &sizes {
            if *same > 20.0 {
                told.push_str(&format!("{level:+}:{:+5.1}% ", by * 100.0));
            }
        }
        told.push('\n');
    }
    println!("{told}");
}

/// Pictures of every brush at some zooms, when `SUE_SHOT_DIR` is set.
#[test]
fn pictures_of_every_brush() {
    let Some(dir) = std::env::var_os("SUE_SHOT_DIR") else {
        return;
    };
    let dir = std::path::Path::new(&dir);
    for (name, brush) in brushes() {
        let (paint, spots) = way(brush);
        let mut page = Page::new();
        let here = Cell::new(0, 0, 0);
        if paint.kind.erases() {
            let under = super::super::tests::straight([60.0, 250.0], [440.0, 250.0], 120.0);
            page.put(&here, line(INK, under));
        }
        page.put(&here, kept(&paint, &spots));
        // Its own size, half of it, and the middle of it four times and
        // sixteen times as large.
        let inner = |level: u32| here.below(level).beside([(1 << level) / 2; 2]);
        let cells = [here.clone(), here.above(1), inner(2), inner(4)];
        let side = SIDE;
        let mut out = vec![255_u8; side * cells.len() * side * 4];
        for (at, cell) in cells.iter().enumerate() {
            let pixels = tile::paint(&page.world, cell, None).pixels(tile::WHOLE);
            for row in 0..side {
                let to = (row * side * cells.len() + at * side) * 4;
                out[to..to + side * 4].copy_from_slice(&pixels[row * side * 4..][..side * 4]);
            }
        }
        let png = sue_io::encode_png_rgba((side * cells.len()) as u32, side as u32, &out).unwrap();
        std::fs::write(dir.join(format!("{}.png", name.replace(' ', "-"))), png).unwrap();
    }
}

/// What one line of every brush costs at some zooms.
#[test]
#[ignore = "a benchmark: prints what the lines of every brush cost"]
fn what_every_brush_costs() {
    let here = Cell::new(0, 0, 0);
    println!(
        "{:34} milliseconds started, far off, and at 1/8, 1/4, 1/2, 1, 2 and 4",
        ""
    );
    for (name, brush) in brushes() {
        let (paint, spots) = way(brush);
        let line = kept(&paint, &spots);
        let time = |work: &dyn Fn()| {
            let least = (0..4).map(|_| {
                let began = sue_core::clock::Instant::now();
                work();
                began.elapsed().as_secs_f64() * 1e3
            });
            least.fold(f64::MAX, f64::min)
        };
        let nowhere = sue_brush::buffer::TileSet::new(Vec::new());
        let mut told = format!(
            "{name:34} {:6.2} {:6.2}",
            time(&|| drop(started(&line, 1.0, Some(&nowhere)))),
            time(&|| assert!(print::measured(&line).is_some())),
        );
        for level in [-3_i64, -2, -1, 0, 1, 2] {
            let at = here.at_level(level).beside([(1 << level.max(0)) / 2; 2]);
            let map = here.map(&at).expect("near");
            told.push_str(&format!(
                " {:6.2}",
                time(&|| drop(print::on_tile(&line, &map)))
            ));
        }
        println!("{told}");
    }
}

/// From far off a line is an even one that lays as much as its brush does,
/// which is found out once for all lines drawn much the same way.
#[test]
fn a_line_seen_from_far_lays_as_much_as_its_brush() {
    let mut told = String::new();
    for (name, brush) in brushes() {
        let (paint, spots) = way(brush);
        let line = kept(&paint, &spots);
        let (even, color) = print::even(&line);
        let much = |line: &Line| -> f64 {
            let on_way = line.knots.iter().step_by(2);
            on_way
                .map(|knot| knot.radius * f64::from(knot.strength))
                .sum()
        };
        let share = much(&even) / much(&line);
        let (exact, _) = print::measured(&line).expect("it lays something");
        let off = (share / exact.share() - 1.0) * 100.0;
        let apart = (0..3)
            .map(|at| (color[at] - exact.color()[at]).abs())
            .fold(0.0, f32::max);
        told.push_str(&format!(
            "{name:34} {:5.2} {share:5.2} {off:+6.1}% color {apart:.3}\n",
            exact.share()
        ));
        assert!(off.abs() < 30.0 || exact.share() < 0.08, "{told}");
        assert!(apart < 0.1, "{told}");
    }
    println!("{told}");
}

/// A tile nobody waits for any more is left where it is, in the middle of
/// a stroke too. Nothing of it shows on the next one.
#[test]
fn a_tile_that_was_left_shows_on_no_other() {
    let here = Cell::new(0, 0, 0);
    let (_, brush) = brushes().swap_remove(0);
    let (paint, spots) = way(brush);
    let mut page = Page::new();
    for part in 1..=3 {
        let line = kept(&paint, &spots);
        page.put(&here, Line { part, ..line });
    }
    // One of its own, smaller than the wave.
    let next = here.beside([2, 2]);
    let knots = [100.0, 110.0, 120.0].map(|at| Knot::new([at, 30.0], 4.0));
    page.put(&next, line(INK, knots.into()));
    let clean = page.pixels(&next);
    for left in 0..6 {
        let asked = std::cell::Cell::new(0);
        let stop = || asked.replace(asked.get() + 1) == left;
        let shown = tile::Shown::of(&page.world, &here);
        let tile = shown.paint(Some(page.layer), None, &stop);
        assert_eq!(tile.is_none(), left < asked.get(), "left at {left}");
        assert!(page.pixels(&next) == clean, "left at {left}");
    }
}

/// What a line lays on a tile is made of what it lays on the four tiles
/// one level further in, when those are there, and looks the same.
#[test]
fn a_tile_further_out_is_made_of_the_nearer_ones() {
    let here = Cell::new(0, 0, 0);
    let mut told = String::new();
    for (name, brush) in brushes() {
        let (paint, spots) = way(brush);
        for out in [1, 3] {
            let line = kept(&paint, &spots);
            let far = here.above(out);
            let map = here.map(&far).expect("near");
            assert!(print::nearer(&line, &map).is_none(), "{name}: of nothing");
            let painted = print::on_tile(&line, &map).expect("it is there");
            let mut alone = Cover::default();
            alone.print(&print::Print::of(&painted), INK, false);
            for y in 0..2 {
                for x in 0..2 {
                    let map = here.map(&far.below(1).beside([x, y])).expect("near");
                    print::print(&line, &map);
                }
            }
            let mut made = Cover::default();
            made.print(
                &print::ready(&line, &map).expect("all are there"),
                INK,
                false,
            );
            let all = amount(&alone);
            let off: f64 = (made.px.iter().zip(&alone.px))
                .map(|(a, b)| f64::from((a - b).abs()))
                .sum();
            let (more, off) = ((amount(&made) / all - 1.0) * 100.0, off / all * 100.0);
            told.push_str(&format!(
                "{name:34} {out} more {more:+5.1}% off {off:5.1}%\n"
            ));
            assert!(more.abs() < 25.0, "{told}");
            // What both are made of is the same thing there.
            assert!(out > 1 || off < 1.0, "{told}");
        }
    }
    println!("{told}");
}
