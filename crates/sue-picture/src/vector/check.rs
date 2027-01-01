//! Tests that an edit of a few lines gives the same as doing all of them
//! anew: the geometry, the pixels and the bytes of the file.

use std::ops::Range;
use std::sync::Arc;

use sue_brush::input::Device;
use sue_brush::math::chance;
use sue_brush::raster::PixelRect;
use sue_core::{Arena, EntityId, ReversibleTransaction as _, SueFile, UndoStack};
use sue_model::Response;
use sue_model::brush::{AntiAlias, PictureRef, TipSource};
use sue_model::{BrushPreset, Geometry};

use super::index::Near;
use super::*;
use crate::brush::engine::line_brush;
use crate::brush::{Finish, SAME, Sample, Tip};

/// Numbers from 0 to 1, the same every run.
struct Dice(u64);

impl Dice {
    fn roll(&mut self) -> f32 {
        self.0 += 1;
        chance(77, self.0, 5)
    }

    fn below(&mut self, count: usize) -> usize {
        ((self.roll() * count as f32) as usize).min(count.saturating_sub(1))
    }
}

/// A wavy line of `count` samples about `long` pixels long, somewhere on
/// a layer of `size`.
fn way(dice: &mut Dice, size: [u32; 2], long: f32, count: usize) -> Vec<Sample> {
    let from = [dice.roll() * size[0] as f32, dice.roll() * size[1] as f32];
    let turn = dice.roll() * std::f32::consts::TAU;
    let wave = dice.roll() * 9.0;
    (0..count)
        .map(|at| {
            let t = at as f32 / count.max(2) as f32;
            let (along, off) = (t * long, (t * 9.0).sin() * wave);
            let lean = [0.3 * t, 0.1];
            Sample {
                at: [
                    from[0] + along * turn.cos() - off * turn.sin(),
                    from[1] + along * turn.sin() + off * turn.cos(),
                ],
                pressure: 0.3 + 0.7 * (t * 3.0).sin().abs(),
                speed: 200.0 * t,
                tilt: (lean[0] * lean[0] + lean[1] * lean[1]).sqrt(),
                lean,
                width: 1.0 + 0.2 * t,
                alpha: 1.0 - 0.3 * t,
            }
        })
        .collect()
}

fn legacy_line(dice: &mut Dice, tip: Tip, samples: Vec<Sample>) -> Line {
    Line {
        samples,
        tip,
        colors: [
            [dice.roll(), dice.roll(), dice.roll()],
            [dice.roll(), dice.roll(), 1.0],
        ],
        finish: Finish {
            correction: (dice.below(3) * 20) as u32,
            flick: (dice.roll() < 0.3).then(|| [dice.roll() * 900.0, 200.0]),
        },
        copies: vec![SAME],
        marks: Vec::new(),
        engine: None,
    }
}

fn engine_line(dice: &mut Dice, brush: &Arc<LineBrush>, samples: Vec<Sample>) -> Line {
    let size = brush.preset.value("size").unwrap_or(8.0);
    let mut line = legacy_line(
        dice,
        Tip {
            size,
            ..Tip::default()
        },
        samples,
    );
    line.finish = Finish::default();
    let pen = line
        .samples
        .iter()
        .enumerate()
        .map(|(at, sample)| PenPart {
            time: at as f32 * 0.006,
            pressure: (at % 7 != 3).then_some(sample.pressure),
            tilt: Some(sample.lean),
            twist: None,
        })
        .collect();
    let engine = EngineLine {
        engine: replay::ENGINE,
        seed: u64::from(dice.roll().to_bits()),
        brush_hash: brush.hash(),
        brush: Some(Arc::clone(brush)),
        device: Device::Pen,
        scale: 1.0,
        curve: Response::LINEAR,
        pen,
    };
    engine.show(&mut line.samples);
    line.engine = Some(engine);
    line
}

/// Every built-in brush as a line keeps it, with its pictures.
fn builtins() -> Vec<Arc<LineBrush>> {
    sue_brush::presets::builtin()
        .iter()
        .map(|preset| {
            let mut tip = Tip::from_text(&sue_brush::presets::legacy_text(preset));
            if let TipSource::Images { pictures, .. } = &preset.tip
                && let Some(PictureRef::Named(name)) = pictures.first()
            {
                tip.shape = crate::decoration::shape(name);
            }
            Arc::new(line_brush(&tip, Some(preset)))
        })
        .collect()
}

fn named(brushes: &[Arc<LineBrush>], test: impl Fn(&BrushPreset) -> bool) -> Vec<Arc<LineBrush>> {
    brushes
        .iter()
        .filter(|brush| test(&brush.preset))
        .cloned()
        .collect()
}

/// A picture with an empty vector layer of `size`.
fn layer(size: [u32; 2], deep: bool) -> (Arena, EntityId) {
    let mut arena = Arena::new();
    let (mut edit, picture) = crate::doc::create(&crate::doc::NewPicture {
        width: size[0],
        height: size[1],
        deep,
        ..crate::doc::NewPicture::default()
    })
    .expect("a picture");
    edit.apply(&mut arena).expect("made");
    let below = crate::doc::layers(&arena, picture)
        .last()
        .map(|info| info.id);
    let (mut spawn, layer) =
        crate::doc::add_vector_layer(&arena, picture, below, "Ink".to_owned()).expect("a layer");
    spawn.apply(&mut arena).expect("added");
    (arena, layer)
}

fn saved(arena: &Arena) -> Vec<u8> {
    let mut file = SueFile::new();
    file.set_arena(arena);
    file.to_bytes()
}

fn opened(bytes: &[u8]) -> Arena {
    SueFile::from_bytes(bytes)
        .expect("the file reads")
        .arena(&sue_model::registry())
        .expect("its arena reads")
}

/// A random change of a list of `count` lines.
fn change(
    dice: &mut Dice,
    count: usize,
    mut make: impl FnMut(&mut Dice) -> Line,
) -> Vec<(Range<usize>, Vec<Line>)> {
    let mut out = Vec::new();
    let mut from = 0;
    for _ in 0..=dice.below(3) {
        if from > count {
            break;
        }
        let start = from + dice.below(count - from + 1);
        let end = (start + dice.below(4)).min(count);
        let put = (0..dice.below(4)).map(|_| make(dice)).collect();
        out.push((start..end, put));
        from = end + 1;
    }
    out
}

fn apply(lines: &mut Vec<Line>, changes: &[(Range<usize>, Vec<Line>)]) {
    for (range, with) in changes.iter().rev() {
        lines.splice(range.clone(), with.iter().cloned());
    }
}

fn encoded(geometry: &Geometry) -> Vec<u8> {
    use sue_core::ComponentType as _;
    let mut out = sue_core::codec::Writer::new();
    geometry.encode(&mut out);
    out.into_bytes()
}

/// `true` when both lines are the same, a number that is none (what a
/// pen did not say) taken as itself.
fn alike(a: &Line, b: &Line) -> bool {
    format!("{a:?}") == format!("{b:?}")
}

#[test]
fn lines_put_in_are_kept_as_lines_written_anew() {
    let brushes = builtins();
    let pictured = named(&brushes, |preset| {
        matches!(preset.tip, sue_model::brush::TipSource::Images { .. })
    });
    let brushes: Vec<_> = pictured
        .into_iter()
        .take(4)
        .chain(brushes.into_iter().take(3))
        .collect();
    let size = [900, 700];
    let dice = &mut Dice(1);
    let mut make = |dice: &mut Dice| {
        let samples = {
            let count = [1, 2, 30][dice.below(3)];
            way(dice, size, 120.0, count)
        };
        let mut line = if dice.roll() < 0.3 {
            legacy_line(dice, Tip::default(), samples)
        } else {
            let brush = &brushes[dice.below(brushes.len())];
            engine_line(dice, &Arc::clone(brush), samples)
        };
        if dice.roll() < 0.3 {
            line.copies = vec![SAME, [-1.0, 0.0, 0.0, 1.0, 900.0, 0.0]];
        }
        line
    };
    let mut lines: Vec<Line> = Vec::new();
    let mut kept = to_geometry(&lines);
    let mut history = Vec::new();
    for step in 0..120 {
        // Now and then only legacy lines are left, or none.
        let changes = if step % 40 == 39 {
            vec![(0..lines.len(), Vec::new())]
        } else {
            change(dice, lines.len(), &mut make)
        };
        history.push(kept.clone());
        apply(&mut lines, &changes);
        kept = changed(&kept, &changes);
        let anew = to_geometry(&lines);
        assert!(encoded(&kept) == encoded(&anew), "step {step}");
        let read = super::lines(&kept);
        assert_eq!(read.len(), lines.len());
        for (at, (read, line)) in read.iter().zip(&lines).enumerate() {
            assert!(alike(read, line), "step {step}, line {at}");
        }
        for (at, line) in some(&kept, &[0, 3, 17]) {
            assert!(alike(&line, &lines[at]));
        }
    }
}

#[test]
fn an_edit_of_lines_undoes_to_the_same_bytes_in_any_order() {
    let brushes = builtins();
    let size = [300, 200];
    let (mut arena, layer) = layer(size, false);
    let dice = &mut Dice(9);
    let mut stack = UndoStack::new();
    let mut states = vec![saved(&arena)];
    for _ in 0..40 {
        let had = geometry(&arena, layer);
        let changes = change(dice, count(&had), |dice| {
            let samples = way(dice, size, 90.0, 12);
            if dice.roll() < 0.4 {
                legacy_line(dice, Tip::default(), samples)
            } else {
                let brush = Arc::clone(&brushes[dice.below(brushes.len())]);
                engine_line(dice, &brush, samples)
            }
        });
        let edit = put(&mut arena, layer, changed(&had, &changes), None, "Edit");
        stack.record(edit);
        states.push(saved(&arena));
    }
    let mut at = states.len() - 1;
    for _ in 0..400 {
        if dice.roll() < 0.55 && at > 0 {
            stack.undo(&mut arena).expect("undone");
            at -= 1;
        } else if at + 1 < states.len() {
            stack.redo(&mut arena).expect("done again");
            at += 1;
        }
        assert!(saved(&arena) == states[at], "state {at}");
        let there = geometry(&arena, layer);
        assert!(super::lines(&there).len() == count(&there));
    }
    // And the file reads back to the same.
    assert!(saved(&opened(&states[40])) == states[40]);
}

/// The pixels of `layer`.
fn pixels(arena: &Arena, layer: EntityId) -> RasterTile2D {
    crate::doc::raster(arena, layer).expect("pixels").clone()
}

/// Changes lines of a layer at random and checks each time that its
/// pixels are those of all its lines painted anew.
fn mends(size: [u32; 2], deep: bool, rounds: usize, mut make: impl FnMut(&mut Dice) -> Line) {
    let (mut arena, layer) = layer(size, deep);
    let dice = &mut Dice(3 + u64::from(deep));
    let mut stack = UndoStack::new();
    let mut lines: Vec<Line> = (0..12).map(|_| make(dice)).collect();
    let first = relined(&mut arena, layer, "Draw", |_| Some(lines.clone())).expect("drawn");
    stack.record(first);
    let check = |arena: &Arena, lines: &[Line], what: &str| {
        let now = pixels(arena, layer);
        let anew = render_like(lines, &now).expect("painted");
        if now != anew {
            let mut wrong = 0;
            let mut at = [u32::MAX, u32::MAX, 0, 0];
            let (a, b) = (now.bytes().unwrap(), anew.bytes().unwrap());
            for (index, (a, b)) in a.iter().zip(b).enumerate() {
                if a != b {
                    wrong += 1;
                    let pixel = (index / 4) as u32;
                    let (x, y) = (pixel % size[0], pixel / size[0]);
                    at = [at[0].min(x), at[1].min(y), at[2].max(x), at[3].max(y)];
                }
            }
            panic!("{what}: {wrong} samples differ, in {at:?}");
        }
    };
    check(&arena, &lines, "drawn");
    for round in 0..rounds {
        let before = (saved(&arena), lines.clone());
        let mut mend = Mend::begin(&arena, layer).expect("a vector layer");
        for step in 0..2 {
            let changes = change(dice, lines.len(), &mut make);
            apply(&mut lines, &changes);
            let to = changed(mend.shown(), &changes);
            let was = pixels(&arena, layer);
            let rects = mend.show(&mut arena, to);
            check(&arena, &lines, &format!("round {round} step {step}"));
            // Whatever changed is in what it says changed.
            let now = pixels(&arena, layer);
            for (index, (a, b)) in now
                .bytes()
                .unwrap()
                .as_chunks::<4>()
                .0
                .iter()
                .zip(was.bytes().unwrap().as_chunks::<4>().0)
                .enumerate()
            {
                let (x, y) = (index as u32 % size[0], index as u32 / size[0]);
                assert!(
                    a == b
                        || rects
                            .iter()
                            .any(|r| { (r[0]..r[2]).contains(&x) && (r[1]..r[3]).contains(&y) })
                );
            }
        }
        if round % 3 == 2 {
            mend.cancel(&mut arena);
            assert!(saved(&arena) == before.0);
            lines = before.1;
            continue;
        }
        let Ok(edit) = mend.keep(&mut arena, "Edit") else {
            continue;
        };
        stack.record(edit);
        let after = saved(&arena);
        stack.undo(&mut arena).expect("undone");
        assert!(saved(&arena) == before.0, "round {round} undone");
        stack.redo(&mut arena).expect("done again");
        assert!(saved(&arena) == after, "round {round} done again");
    }
}

/// A brush of the engine to draw with, by what it is like.
fn brush_of(brushes: &[Arc<LineBrush>], dice: &mut Dice) -> Arc<LineBrush> {
    Arc::clone(&brushes[dice.below(brushes.len())])
}

#[test]
fn a_mended_layer_of_engine_lines_is_the_layer_painted_anew() {
    let brushes = named(&builtins(), |preset| !replay::mixes(preset));
    let size = [500, 330];
    for deep in [false, true] {
        mends(size, deep, 12, |dice| {
            let samples = way(dice, size, 140.0, 24);
            let brush = brush_of(&brushes, dice);
            let mut line = engine_line(dice, &brush, samples);
            if dice.roll() < 0.2 {
                line.copies = vec![SAME, [-1.0, 0.0, 0.0, 1.0, 500.0, 0.0]];
            }
            line
        });
    }
}

#[test]
fn a_mended_layer_with_lines_that_mix_is_the_layer_painted_anew() {
    let all = builtins();
    let mixing = named(&all, replay::mixes);
    assert!(mixing.len() > 3);
    let size = [420, 300];
    for deep in [false, true] {
        mends(size, deep, 8, |dice| {
            let samples = way(dice, size, 90.0, 16);
            let brush = if dice.roll() < 0.4 {
                brush_of(&mixing, dice)
            } else {
                brush_of(&all, dice)
            };
            engine_line(dice, &brush, samples)
        });
    }
}

#[test]
fn a_mended_layer_of_legacy_lines_is_the_layer_painted_anew() {
    let brushes = builtins();
    let size = [500, 330];
    let tips: Vec<Tip> = brushes
        .iter()
        .map(|brush| Tip::from_text(&sue_brush::presets::legacy_text(&brush.preset)))
        .collect();
    for deep in [false, true] {
        mends(size, deep, 14, |dice| {
            let samples = way(dice, size, 150.0, 20);
            let mut line = if dice.roll() < 0.2 {
                let brush = brush_of(&brushes, dice);
                engine_line(dice, &brush, samples)
            } else {
                let tip = tips[dice.below(tips.len())];
                legacy_line(dice, tip, samples)
            };
            if dice.roll() < 0.15 {
                line.copies = vec![SAME, [1.0, 0.0, 0.0, -1.0, 0.0, 330.0]];
            }
            line
        });
    }
}

#[test]
fn the_paint_of_every_brush_lies_within_its_reach() {
    let size = [700_u32, 700];
    let dice = &mut Dice(40);
    for brush in builtins() {
        for round in 0..3 {
            let count = [2, 6, 40][round];
            let mut samples = way(dice, [260, 260], 110.0, count);
            for sample in &mut samples {
                sample.at = sample.at.map(|v| v + 220.0);
                sample.pressure = 1.0;
            }
            let mut line = engine_line(dice, &brush, samples);
            if brush.preset.erase {
                // Something to take away.
                let mut paint = (*brush).clone();
                paint.preset.erase = false;
                let paint = Arc::new(paint);
                let engine = line.engine.as_mut().unwrap();
                engine.brush_hash = paint.hash();
                engine.brush = Some(paint);
            }
            let geometry = to_geometry(std::slice::from_ref(&line));
            let found = Near::new(&geometry).found(0).expect("it paints");
            let Some(raster) = render(&[line.clone()], size[0], size[1]) else {
                panic!("not painted");
            };
            let boxes = super::index::line_boxes(&line, found.reach);
            let inside = |x: i32, y: i32| {
                boxes
                    .iter()
                    .any(|r: &PixelRect| (r.x0..r.x1).contains(&x) && (r.y0..r.y1).contains(&y))
            };
            for (at, pixel) in raster
                .bytes()
                .unwrap()
                .as_chunks::<4>()
                .0
                .iter()
                .enumerate()
            {
                let (x, y) = (at as u32 % size[0], at as u32 / size[0]);
                assert!(
                    pixel[3] == 0 || inside(x as i32, y as i32),
                    "{} paints at {x}, {y}, outside {boxes:?}",
                    brush.preset.name
                );
            }
        }
    }
}

#[test]
fn the_line_near_a_point_is_the_one_found_among_all() {
    let size = [900, 700];
    let dice = &mut Dice(17);
    let brush = Arc::clone(&builtins()[0]);
    let lines: Vec<Line> = (0..300)
        .map(|_| {
            let samples = way(dice, size, 160.0, 20);
            engine_line(dice, &brush, samples)
        })
        .collect();
    let geometry = to_geometry(&lines);
    for _ in 0..500 {
        let at = [dice.roll() * 900.0, dice.roll() * 700.0];
        let reach = dice.roll() * 20.0;
        assert_eq!(
            line_near(&geometry, at, reach),
            crate::correct::line_at(&lines, at, reach)
        );
    }
    assert_eq!(
        bounds_of(&geometry, &[4, 80, 299]),
        bounds(&lines, &[4, 80, 299])
    );
    assert!(replayable(&geometry) && can_replay(&lines));
}

#[test]
fn an_edit_on_a_large_layer_copies_no_canvas() {
    let size = [4000, 4000];
    let (mut arena, layer) = layer(size, false);
    let dice = &mut Dice(5);
    let brush = Arc::clone(&builtins()[0]);
    let lines: Vec<Line> = (0..900)
        .map(|_| {
            let samples = way(dice, size, 160.0, 20);
            engine_line(dice, &brush, samples)
        })
        .collect();
    let edit = relined(&mut arena, layer, "Draw", |_| Some(lines)).expect("drawn");
    drop(edit);
    let mut mend = Mend::begin(&arena, layer).unwrap();
    let mut line = line(mend.start(), 450).unwrap();
    for sample in &mut line.samples {
        sample.at[0] += 30.0;
    }
    let before = pixels(&arena, layer);
    let at = before.bytes().unwrap().as_ptr();
    drop(before);
    let to = changed(mend.start(), &[(450..451, vec![line])]);
    let rects = mend.show(&mut arena, to);
    let area: u32 = rects.iter().map(|r| (r[2] - r[0]) * (r[3] - r[1])).sum();
    assert!(area > 0 && area < 400 * 400, "{area}");
    let edit = mend.keep(&mut arena, "Move").expect("moved");
    drop(edit);
    assert_eq!(pixels(&arena, layer).bytes().unwrap().as_ptr(), at);
}

#[test]
fn a_step_holds_what_it_changed_however_many_lines_there_are() {
    let size = [4000, 4000];
    let dice = &mut Dice(6);
    let brush = Arc::clone(&builtins()[0]);
    let make = |dice: &mut Dice| {
        let samples = way(dice, size, 180.0, 60);
        engine_line(dice, &brush, samples)
    };
    let layer = EntityId::new();
    let mut held = Vec::new();
    for total in [100, 3_000] {
        let lines: Vec<Line> = (0..total).map(|_| make(dice)).collect();
        let all = to_geometry(&lines);
        let more = with_line(&all, make(dice));
        let land = LineEdit::new(layer, &more, all.clone()).held();
        let moved = kept::moved(&all, &[total / 2], [4.0, 3.0]);
        let shift = LineEdit::new(layer, &moved, all).held();
        println!("{total} lines: a stroke that landed holds {land} bytes, a move {shift}");
        held.push([land, shift]);
    }
    assert_eq!(held[0], held[1]);
    assert!(held[1][0] < 200 && held[1][1] < 20_000, "{held:?}");
}

/// Checks that `kept`, a tool's answer on the lines as they are kept, is
/// what it did to the list of all of them, `None` for nothing.
#[track_caller]
fn same(kept: Option<Geometry>, list: Option<&[Line]>, what: &str) {
    match (kept, list) {
        (Some(kept), Some(list)) => {
            assert!(encoded(&kept) == encoded(&to_geometry(list)), "{what}");
        }
        (None, None) => {}
        (kept, _) => panic!("{what}: only one changed, kept {}", kept.is_some()),
    }
}

#[test]
fn tools_on_kept_lines_do_what_they_do_on_all_of_them() {
    use crate::correct::{self, Widen};
    let size = [600, 500];
    let dice = &mut Dice(23);
    let brush = Arc::clone(&builtins()[0]);
    let lines: Vec<Line> = (0..400)
        .map(|at| {
            let samples = way(dice, size, 90.0, 14);
            if at % 3 == 0 {
                legacy_line(dice, Tip::default(), samples)
            } else {
                engine_line(dice, &brush, samples)
            }
        })
        .collect();
    // As they read back, which the tools work on.
    let geometry = to_geometry(&lines);
    let lines = super::lines(&geometry);
    let mut hits = [0; 9];
    for _ in 0..60 {
        let at = [dice.roll() * 600.0, dice.roll() * 500.0];
        let to = [at[0] + dice.roll() * 20.0, at[1] + 9.0];
        let reach = 3.0 + dice.roll() * 14.0;
        for mode in [Erase::Touched, Erase::Intersection, Erase::Whole] {
            let list = erase(&lines, at, reach, mode);
            hits[0] += usize::from(list.is_some());
            same(
                kept::erase(&geometry, at, reach, mode),
                list.as_deref(),
                "erase",
            );
        }
        for short in [false, true] {
            let mut list = lines.clone();
            let mut did = false;
            for at in [at, to] {
                did |= correct::simplify(&mut list, at, reach, 3, short);
            }
            hits[1] += usize::from(did);
            let kept = kept::simplify(&geometry, &[at, to], reach, 3, short);
            same(kept, did.then_some(&list[..]), "simplify");
        }
        let mut list = lines.clone();
        let mut did = false;
        for at in [at, to] {
            did |= correct::connect(&mut list, at, reach);
        }
        hits[2] += usize::from(did);
        let kept = kept::connect(&geometry, &[at, to], reach);
        same(kept, did.then_some(&list[..]), "connect");
        for whole in [false, true] {
            let mut list = lines.clone();
            let (mut a, mut b) = (Vec::new(), Vec::new());
            let mut did = false;
            for at in [at, to] {
                let done = whole.then_some(&mut a);
                did |= correct::adjust_width(&mut list, at, reach, Widen::Thicken, 2.0, done);
            }
            let done = whole.then_some(&mut b);
            let kept = kept::adjust_width(&geometry, &[at, to], reach, Widen::Thicken, 2.0, done);
            hits[3] += usize::from(did);
            same(kept, did.then_some(&list[..]), "adjust width");
            a.sort_unstable();
            assert_eq!(a, b);
        }
        let path = [at, to, [to[0] + 9.0, to[1] + 30.0]];
        let mut list = lines.clone();
        let did = correct::redraw(&mut list, &path, reach, false);
        hits[4] += usize::from(did);
        same(
            kept::redraw(&geometry, &path, reach, false),
            did.then_some(&list[..]),
            "redraw",
        );
        let path = path.map(|at| (at, 0.4));
        let mut list = lines.clone();
        let did = correct::redraw_width(&mut list, &path, reach);
        hits[5] += usize::from(did);
        same(
            kept::redraw_width(&geometry, &path, reach),
            did.then_some(&list[..]),
            "redraw width",
        );
        assert_eq!(
            kept::control_at(&geometry, at, reach),
            correct::control_at(&lines, at, reach)
        );
        if let Some((line, along)) = line_near(&geometry, at, reach) {
            let mut list = lines.clone();
            let did = correct::split(&mut list, line, along);
            hits[6] += usize::from(did);
            same(
                kept::split(&geometry, line, along),
                did.then_some(&list[..]),
                "split",
            );
        }
        let mut drawn = {
            let samples = way(dice, size, 90.0, 14);
            engine_line(dice, &brush, samples)
        };
        let mut other = drawn.clone();
        let did = snap_ends(&mut drawn, &lines, reach);
        hits[7] += usize::from(did);
        assert_eq!(kept::snap_ends(&mut other, &geometry, reach), did);
        assert!(alike(&drawn, &other));
        let pick: Vec<usize> = (0..5).map(|_| dice.below(lines.len())).collect();
        let restyle = Restyle {
            main: Some([0.5, 0.1, 0.9]),
            size: Some(7.0),
            ..Restyle::default()
        };
        same(
            Some(kept::restyled(&geometry, &pick, &restyle)),
            Some(&restyled(&lines, &pick, &restyle)),
            "restyle",
        );
        let restyle = Restyle {
            stabilization: Some(40),
            pressure_curve: Some(Response::new(&[[0.0, 0.2], [1.0, 0.7]])),
            ..Restyle::default()
        };
        same(
            Some(kept::restyled(&geometry, &pick, &restyle)),
            Some(&restyled(&lines, &pick, &restyle)),
            "restyle input",
        );
        let mut distinct = pick.clone();
        distinct.sort_unstable();
        distinct.dedup();
        same(
            Some(kept::moved(&geometry, &pick, [4.0, -3.0])),
            Some(&moved(&lines, &distinct, [4.0, -3.0])),
            "move",
        );
        let round = [at, [at[0] + 80.0, at[1]], [at[0] + 60.0, at[1] + 90.0]];
        let inside = in_loop(&lines, &round);
        hits[8] += usize::from(!inside.is_empty());
        assert_eq!(kept::in_loop(&geometry, &round), inside);
    }
    assert!(hits.iter().all(|hits| *hits > 2), "{hits:?}");
}

/// `large`, `by` times as large as it shows, made as small again: color
/// times paint and paint, 0 to 255.
fn smaller(large: &RasterTile2D, by: usize) -> Vec<[f32; 4]> {
    let (width, height) = (large.width() as usize, large.height() as usize);
    let pixels = large.bytes().unwrap().as_chunks::<4>().0;
    let mut out = vec![[0.0; 4]; (width / by) * (height / by)];
    let share = 1.0 / (by * by) as f32;
    for (at, pixel) in pixels.iter().enumerate() {
        let to = &mut out[at / width / by * (width / by) + at % width / by];
        let paint = f32::from(pixel[3]) / 255.0;
        for (sum, value) in to.iter_mut().zip(pixel).take(3) {
            *sum += f32::from(*value) * paint * share;
        }
        to[3] += f32::from(pixel[3]) * share;
    }
    out
}

#[test]
fn a_part_painted_larger_is_the_layer_when_seen_as_small() {
    let size = [230_u32, 190];
    let rect = [40, 30, 168, 158];
    let dice = &mut Dice(9);
    let brushes = builtins();
    let dark = &brushes[0];
    let line = |dice: &mut Dice, brush: &Arc<LineBrush>, turn: f32| {
        let mut samples = way(dice, [1, 1], 110.0, 30);
        for (at, sample) in samples.iter_mut().enumerate() {
            let along = at as f32 * 4.0;
            let off = (along * 0.05).sin() * 12.0;
            sample.at = [
                50.0 + along * turn.cos() - off * turn.sin(),
                60.0 + along * turn.sin() + off * turn.cos(),
            ];
        }
        engine_line(dice, brush, samples)
    };
    for (preset, brush) in sue_brush::presets::builtin().iter().zip(&brushes) {
        // A pixel tip has its own look at every size.
        if replay::mixes(&brush.preset) || sue_brush::pixel::PixelTip::of(&brush.preset).is_some() {
            continue;
        }
        let id = &preset.id;
        let (mut arena, layer) = layer(size, false);
        let mut lines = vec![line(dice, brush, 0.0), line(dice, brush, 0.9)];
        if brush.preset.erase {
            lines.insert(0, line(dice, dark, 0.4));
        }
        let _ = relined(&mut arena, layer, "Draw", |_| Some(lines)).expect("drawn");
        if brush.preset.antialias == AntiAlias::None {
            assert!(Sharp::of(&arena, layer, rect, 2).is_none(), "{id}");
            continue;
        }
        let shown = smaller(
            &pixels(&arena, layer)
                .cut([40, 30, 128, 128])
                .expect("a part"),
            1,
        );
        let painted = shown.iter().filter(|pixel| pixel[3] > 0.0).count().max(1);
        for by in [2, 8] {
            let sharp = Sharp::of(&arena, layer, rect, by).expect("dry lines");
            let large = sharp.render().expect("the lines are the layer");
            assert_eq!([large.width(), large.height()], [128 * by; 2]);
            let small = smaller(&large, by as usize);
            let off: f32 = small
                .iter()
                .zip(&shown)
                .map(|(a, b)| (0..4).map(|i| (a[i] - b[i]).abs()).sum::<f32>() / 4.0)
                .sum();
            let off = off / painted as f32;
            let sum = |pixels: &[[f32; 4]]| pixels.iter().map(|pixel| pixel[3]).sum::<f32>();
            let more = (sum(&small) - sum(&shown)) / sum(&shown).max(1.0);
            // Grain and pictures finer than a pixel show only when seen
            // larger; a plain pen looks the same.
            let plain = id.starts_with("sue.pen.")
                && brush.preset.texture.is_none()
                && brush.preset.tip == TipSource::Round;
            let (most, much) = if plain { (1.5, 0.01) } else { (16.0, 0.16) };
            assert!(off < most, "{id} x{by}: {off} of 255 off");
            assert!(more.abs() < much, "{id} x{by}: {more} more paint");
        }
    }
}

#[test]
fn lines_stand_in_for_a_layer_only_where_they_are_all_it_shows() {
    fn sent<T: Send + 'static>(_: &T) {}
    let size = [400_u32, 300];
    let dice = &mut Dice(12);
    let brushes = builtins();
    let mixing = named(&brushes, replay::mixes);
    let across = |y: f32, dice: &mut Dice| {
        let mut samples = way(dice, [1, 1], 200.0, 20);
        for (at, sample) in samples.iter_mut().enumerate() {
            sample.at = [30.0 + at as f32 * 12.0, y];
        }
        samples
    };
    for deep in [false, true] {
        let (mut arena, layer) = layer(size, deep);
        let top = across(30.0, dice);
        let middle = across(150.0, dice);
        let bottom = across(270.0, dice);
        let lines = vec![
            engine_line(dice, &brushes[0], top),
            legacy_line(dice, Tip::default(), middle),
            engine_line(dice, &mixing[0], bottom),
        ];
        let _ = relined(&mut arena, layer, "Draw", |_| Some(lines)).expect("drawn");
        let at = |arena: &Arena, rect| Sharp::of(arena, layer, rect, 4);
        let sharp = at(&arena, [20, 5, 148, 60]).expect("only the pen is there");
        sent(&sharp);
        let large = std::thread::spawn(move || sharp.render())
            .join()
            .expect("painted")
            .expect("the lines are the layer");
        assert_eq!([large.width(), large.height()], [512, 220]);
        assert!(large.bytes().unwrap().iter().any(|v| *v > 0));
        assert!(at(&arena, [20, 100, 148, 180]).is_none(), "a legacy line");
        assert!(at(&arena, [20, 200, 148, 300]).is_none(), "a mixing line");
        // Nothing there is a part too, up to the edges of the layer.
        let nothing = at(&arena, [330, 60, 400, 100]).expect("no line");
        let nothing = nothing.render().expect("clear");
        assert!(nothing.bytes().unwrap().iter().all(|v| *v == 0));
        for rect in [[-1, 0, 20, 20], [390, 0, 401, 20], [20, 20, 20, 30]] {
            assert!(at(&arena, rect).is_none(), "{rect:?}");
        }
        assert!(Sharp::of(&arena, layer, [0, 0, 20, 20], 1).is_none());
        assert!(Sharp::of(&arena, layer, [0, 0, 20, 20], 17).is_none());
        // Something painted on the layer that no line made.
        let pixels = crate::doc::raster_mut(&mut arena, layer).expect("pixels");
        for bytes in &mut pixels.bytes_mut().unwrap()[(30 * 400 + 100) * 4..][..40] {
            *bytes = 200;
        }
        let over = at(&arena, [20, 5, 148, 60]).expect("only the pen is there");
        assert!(over.render().is_none(), "painted over");
        let beside = at(&arena, [120, 5, 248, 60]).expect("only the pen is there");
        assert!(beside.render().is_some(), "nothing painted there");
    }
}
