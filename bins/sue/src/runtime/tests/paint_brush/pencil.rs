//! A new pencil stroke has its own grain. History and vector replay keep it.

use super::{Paint, button, key, packet};
use egui::{Event, Key, Modifiers, vec2};
use sue_core::RasterTile2D;
use sue_paint::{doc, vector};
use sue_platform::stylus::{self, PenKind};

fn wide_pencil(tag: &str) -> Paint {
    let mut paint = Paint::new(tag);
    paint.command("view.actual");
    paint.command("subtool.pencil.Pencil");
    // Nine size steps take the factory 10 px lead to just over 51 px.
    for _ in 0..9 {
        paint.step(vec![key(Key::CloseBracket, Modifiers::NONE)]);
    }
    paint
}

fn pixels(paint: &Paint) -> &RasterTile2D {
    doc::raster(&paint.runtime.engine.world.arena, paint.top()).unwrap()
}

fn lines(paint: &Paint) -> Vec<vector::Line> {
    vector::lines(&vector::geometry(
        &paint.runtime.engine.world.arena,
        paint.top(),
    ))
}

/// Compare the same patch in layer pixels on two fresh passes. Keep well
/// inside the full-pressure body so moving the edge or caps cannot pass.
fn compare(first: &RasterTile2D, second: &RasterTile2D) {
    let width = first.width() as usize;
    let (x, y) = (width / 2, first.height() as usize / 2);
    let (a, b) = (first.bytes().unwrap(), second.bytes().unwrap());
    let (mut lighter, mut darker) = (0_usize, 0_usize);
    let mut count = 0_usize;
    for row in y - 8..y + 8 {
        for col in x - 80..x + 80 {
            let alpha = (row * width + col) * 4 + 3;
            lighter += usize::from(a[alpha].saturating_sub(b[alpha]) >= 24);
            darker += usize::from(b[alpha].saturating_sub(a[alpha]) >= 24);
            count += 1;
        }
    }
    // Both directions matter. A change of opacity alone could shift
    // every pixel while keeping exactly the same pattern.
    assert!(
        (lighter + darker) * 10 >= count && lighter.min(darker) * 50 >= count,
        "{lighter} lighter and {darker} darker by at least 24/255 among {count} interior pixels"
    );
}

fn check_history(paint: &mut Paint, blank: &RasterTile2D) -> RasterTile2D {
    let seen = sue_paint::last_stroke().expect("the brush engine took the stroke");
    assert_eq!(seen.sub, "Pencil");
    assert!(seen.behaviours);
    let drawn = pixels(paint).clone();
    assert!(&drawn != blank, "the pencil laid ink");
    paint.command("edit.undo");
    assert!(pixels(paint) == blank, "one undo clears the whole stroke");
    paint.command("edit.redo");
    assert!(pixels(paint) == &drawn, "redo changed the pencil grain");
    drawn
}

#[test]
fn redrawing_a_mouse_stroke_changes_the_pencil_grain() {
    let mut paint = wide_pencil("paint-pencil-mouse-grain");
    let blank = pixels(&paint).clone();
    let start = paint.middle() - vec2(150.0, 0.0);
    let end = start + vec2(300.0, 0.0);
    let draw = |paint: &mut Paint| {
        paint.drag(start, end, end, Modifiers::NONE);
        check_history(paint, &blank)
    };
    let first = draw(&mut paint);
    paint.command("edit.undo");
    let second = draw(&mut paint);
    compare(&first, &second);
}

#[test]
fn two_pencil_taps_in_one_frame_get_distinct_seeds() {
    let mut paint = wide_pencil("paint-pencil-taps");
    paint.command("layer.new.vector");
    let at = paint.middle();
    paint.step(vec![Event::PointerMoved(at)]);
    // The window can deliver both taps without advancing its clock or
    // moving the pointer. The two presses still start separate strokes.
    let tap = |down| button(at, down, Modifiers::NONE);
    paint.step(vec![tap(true), tap(false), tap(true), tap(false)]);
    paint.settle(3);
    let lines = lines(&paint);
    assert_eq!(lines.len(), 2);
    let seed = |line: &vector::Line| line.engine.as_ref().unwrap().seed;
    assert_ne!(seed(&lines[0]), seed(&lines[1]));
}

#[test]
fn redrawing_a_tablet_stroke_changes_the_pencil_grain_but_vector_replay_keeps_it() {
    let mut paint = wide_pencil("paint-pencil-vector-grain");
    paint.command("layer.new.vector");
    let blank = pixels(&paint).clone();
    let start = paint.middle() - vec2(150.0, 0.0);
    let end = start + vec2(300.0, 0.0);
    let draw = |paint: &mut Paint, time: f64| {
        // Four tablet packets per window move, pressing evenly throughout.
        stylus::push_for_test(packet(PenKind::Down, start, time, Some(1.0)));
        paint.step(vec![
            Event::PointerMoved(start),
            button(start, true, Modifiers::NONE),
        ]);
        for i in 1..=60 {
            let at = start + vec2(5.0 * i as f32, 0.0);
            let t = time + f64::from(i) * 0.004;
            stylus::push_for_test(packet(PenKind::Move, at, t, Some(1.0)));
            if i % 4 == 0 {
                paint.step(vec![Event::PointerMoved(at)]);
            }
        }
        stylus::push_for_test(packet(PenKind::Up, end, time + 0.244, None));
        paint.step(vec![button(end, false, Modifiers::NONE)]);
        paint.settle(3);
        let drawn = check_history(paint, &blank);
        let lines = lines(paint);
        assert_eq!(lines.len(), 1);
        assert!(lines[0].tip.size > 48.0);
        let engine = lines[0].engine.as_ref().unwrap();
        assert_eq!(engine.pen.len(), 62, "down, 60 tablet moves, up");
        let replay = vector::render(&lines, drawn.width(), drawn.height()).unwrap();
        assert!(replay == drawn, "the stored line changed the pencil grain");
        (drawn, engine.seed)
    };
    let (first, seed) = draw(&mut paint, 5.0);
    paint.command("edit.undo");
    let (second, next_seed) = draw(&mut paint, 6.0);
    assert_ne!(seed, next_seed);
    compare(&first, &second);
}
