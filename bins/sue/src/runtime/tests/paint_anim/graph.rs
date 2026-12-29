//! Exercise the real Timeline view without a window, GPU or fixed dock
//! coordinates. Find the handles from the labels on the graph axes.

use super::*;
use egui::{Event, Modifiers, PointerButton};
use sue_paint::anim::motion::{self, graph as stored};

fn axes(paint: &PaintDriver) -> (Pos2, Pos2, f32) {
    let header = timeline_header(&paint.texts);
    for (_, unit) in paint
        .texts
        .iter()
        .filter(|(text, rect)| text == "px" && rect.top() > header.bottom())
    {
        let mut ticks: Vec<(u32, Pos2)> = paint
            .texts
            .iter()
            .filter_map(|(text, rect)| {
                if (rect.center().y - unit.center().y).abs() > 1.5 || rect.left() < unit.right() {
                    return None;
                }
                Some((text.parse().ok()?, rect.center()))
            })
            .collect();
        ticks.sort_by_key(|(frame, _)| *frame);
        let Some(&(_, first)) = ticks.iter().find(|(frame, _)| *frame == 1) else {
            continue;
        };
        let Some(&(index, next)) = ticks.iter().find(|(frame, _)| *frame > 1) else {
            continue;
        };
        let Some((_, zero)) = paint.texts.iter().find(|(text, rect)| {
            text == "0" && (rect.right() - unit.right()).abs() < 2.0 && rect.top() > unit.bottom()
        }) else {
            continue;
        };
        let dx = (next.x - first.x) / (index - 1) as f32;
        return (Pos2::new(first.x, zero.center().y), first, dx);
    }
    panic!("the graph shows its time and value axes: {:?}", paint.texts);
}

fn edge(pos: Pos2, pressed: bool) -> Event {
    Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    }
}

#[test]
fn sue_paint_graph_edits_a_handle_with_escape_one_undo_and_locked_layer_protection() {
    let mut paint = PaintDriver::new("paint-graph-handles");
    paint.new_timeline();
    paint.command("anim.key.layer");
    for _ in 0..12 {
        paint.command("anim.next");
    }
    paint.command("anim.key.layer");
    paint.command("anim.first");
    let layer = paint
        .runtime
        .engine
        .world
        .arena
        .iter()
        .find_map(|(_, entity)| motion::keyframes_on(entity).then_some(entity.id()))
        .expect("a keyed layer");
    let before = arena_bytes(&paint);
    let depth = paint.runtime.engine.history.depth();
    paint.command("anim.graph");
    paint.settle(5);
    let (first, _, dx) = axes(&paint);
    // The outgoing arm is one third of the way to the second key.
    let handle = first + vec2(dx * 4.0, 0.0);
    let to = handle + vec2(-10.0, -14.0);
    paint.step(vec![Event::PointerMoved(handle)]);
    paint.step(vec![edge(handle, true)]);
    paint.step(vec![Event::PointerMoved(to)]);
    assert!(
        arena_bytes(&paint) == before,
        "the preview leaves the arena untouched"
    );
    press(&mut paint, egui::Key::Escape);
    paint.step(vec![edge(to, false)]);
    paint.settle(3);
    assert_eq!(paint.runtime.engine.history.depth(), depth);
    assert!(arena_bytes(&paint) == before);
    paint.drag(handle, to, PointerButton::Primary);
    assert_eq!(paint.runtime.engine.history.depth(), depth + 1);
    let entity = paint.runtime.engine.world.arena.get_by_id(layer).unwrap();
    assert!(stored::manual(
        entity,
        motion::POSITION_X,
        sue_core::Time::ZERO
    ));
    let animation = entity.ext::<sue_model::Animation>().unwrap();
    let x = animation.channel(motion::POSITION_X).unwrap();
    assert!(
        x.sample(sue_core::Time::from_frames(4, timeline_of(&paint).rate))
            .unwrap()
            > 0.0
    );
    let after = arena_bytes(&paint);
    paint.command("edit.undo");
    paint.settle(3);
    assert!(
        arena_bytes(&paint) == before,
        "one undo restores the automatic segment"
    );
    paint.command("edit.redo");
    paint.settle(3);
    assert!(arena_bytes(&paint) == after);
    paint.command("layer.toggle.lock");
    paint.settle(3);
    assert!(sue_model::picture::is_locked(
        paint.runtime.engine.world.arena.get_by_id(layer).unwrap()
    ));
    let locked = arena_bytes(&paint);
    paint.drag(first, first + vec2(dx * 2.0, -10.0), PointerButton::Primary);
    assert!(arena_bytes(&paint) == locked);
}

#[test]
fn sue_paint_graph_scrubs_and_moves_one_key_without_moving_other_channels() {
    let mut paint = PaintDriver::new("paint-graph-keys");
    paint.new_timeline();
    paint.command("anim.key.layer");
    paint.command("anim.graph");
    paint.settle(5);
    let (first, ruler, dx) = axes(&paint);
    let layer = paint
        .runtime
        .engine
        .world
        .arena
        .iter()
        .find_map(|(_, entity)| motion::keyframes_on(entity).then_some(entity.id()))
        .unwrap();
    let rate = timeline_of(&paint).rate;
    let time = |frame| sue_core::Time::from_frames(frame, rate);
    let depth = paint.runtime.engine.history.depth();
    paint.drag(ruler, ruler + vec2(dx * 8.0, 0.0), PointerButton::Primary);
    assert_eq!(paint.runtime.engine.history.depth(), depth);
    paint.command("anim.key.layer");
    paint.settle(3);
    assert_eq!(
        motion::key_times(&paint.runtime.engine.world.arena, layer),
        [time(0), time(8)]
    );
    let before = arena_bytes(&paint);
    paint.drag(first, first + vec2(dx * 2.0, -9.0), PointerButton::Primary);
    let animation = paint
        .runtime
        .engine
        .world
        .arena
        .get_by_id(layer)
        .unwrap()
        .ext::<sue_model::Animation>()
        .unwrap();
    let x = animation.channel(motion::POSITION_X).unwrap();
    assert_eq!(x.keys()[0].time, time(2));
    assert!(x.keys()[0].value > 0.0);
    assert_eq!(
        animation.channel(motion::POSITION_Y).unwrap().keys()[0].time,
        time(0)
    );
    paint.command("edit.undo");
    paint.settle(3);
    assert!(arena_bytes(&paint) == before);
    paint.command("anim.graph");
    let texts = paint.settle(3);
    assert!(
        texts
            .iter()
            .any(|(text, rect)| text.starts_with("Layer 1") && rect.top() > ruler.y - 35.0)
    );
}

/// Where a frame, counted from zero, and a value lie in the graph.
fn plot(paint: &PaintDriver) -> impl Fn(f32, f32) -> Pos2 + use<> {
    let (origin, _, dx) = axes(paint);
    let header = timeline_header(&paint.texts);
    let (value, y) = paint
        .texts
        .iter()
        .filter(|(_, rect)| rect.top() > header.bottom() && rect.right() < origin.x)
        .filter_map(|(text, rect)| Some((text.parse::<f32>().ok()?, rect.center().y)))
        .filter(|(value, _)| *value != 0.0)
        .max_by(|a, b| a.0.abs().total_cmp(&b.0.abs()))
        .expect("a second value on the axis");
    let dy = (y - origin.y) / value;
    move |frame, value| origin + vec2(frame * dx, value * dy)
}

/// Drag with `held` keys down, ending on Escape or on a release.
fn drag_with(paint: &mut PaintDriver, held: Modifiers, from: Pos2, to: Pos2, cancel: bool) {
    let button = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: held,
    };
    paint.step(vec![Event::ModifiersChanged(held)]);
    paint.step(vec![Event::PointerMoved(from)]);
    paint.step(vec![button(from, true)]);
    for step in 1..=8 {
        paint.step(vec![Event::PointerMoved(from.lerp(to, step as f32 / 8.0))]);
    }
    if cancel {
        press(paint, egui::Key::Escape);
    }
    paint.step(vec![button(to, false)]);
    paint.step(vec![Event::ModifiersChanged(Modifiers::NONE)]);
    paint.settle(3);
}

#[test]
fn sue_paint_graph_chooses_several_keys_and_drags_them_by_a_key_or_a_side() {
    use sue_core::ReversibleTransaction as _;
    let mut paint = PaintDriver::new("paint-graph-group");
    paint.new_timeline();
    paint.command("anim.key.layer");
    let arena = &mut paint.runtime.engine.world.arena;
    let layer = arena
        .iter()
        .find_map(|(_, entity)| motion::keyframes_on(entity).then_some(entity.id()))
        .unwrap();
    let rate = timeline_of(&paint).rate;
    let time = move |frame| sue_core::Time::from_frames(frame, rate);
    let arena = &mut paint.runtime.engine.world.arena;
    for (frame, value) in [(0, 0.0), (4, 40.0), (8, 10.0), (12, 60.0)] {
        let ease = motion::Ease::Linear;
        motion::key(
            arena,
            layer,
            time(frame),
            &[(motion::POSITION_X, value)],
            ease,
        )
        .apply(arena)
        .unwrap();
    }
    paint.command("anim.graph");
    paint.settle(5);
    let at = plot(&paint);
    let keys = |paint: &PaintDriver| -> Vec<(i64, f64)> {
        let arena = &paint.runtime.engine.world.arena;
        let animation = arena
            .get_by_id(layer)
            .unwrap()
            .ext::<sue_model::Animation>()
            .unwrap();
        let curve = animation.channel(motion::POSITION_X).unwrap();
        let place = |key: &sue_model::Key| {
            (
                sue_paint::anim::frame_index(key.time, rate),
                key.value.round(),
            )
        };
        curve.keys().iter().map(place).collect()
    };
    let start = [(0, 0.0), (4, 40.0), (8, 10.0), (12, 60.0)];
    let before = arena_bytes(&paint);
    let depth = paint.runtime.engine.history.depth();
    let shows = |paint: &PaintDriver, text: &str| paint.texts.iter().any(|(t, _)| t == text);
    // Shift and a drag draws a box, as on the tracks. It edits nothing.
    drag_with(
        &mut paint,
        Modifiers::SHIFT,
        at(3.0, 50.0),
        at(9.0, 5.0),
        false,
    );
    assert!(shows(&paint, "2 keys selected"), "{:?}", paint.texts);
    assert!(arena_bytes(&paint) == before);
    // Escape in the middle of a drag leaves everything as it was.
    drag_with(
        &mut paint,
        Modifiers::NONE,
        at(4.0, 40.0),
        at(6.0, 50.0),
        true,
    );
    assert!(arena_bytes(&paint) == before);
    assert!(shows(&paint, "2 keys selected"));
    // Any chosen key moves them all, up to the key that stays on 12.
    drag_with(
        &mut paint,
        Modifiers::NONE,
        at(4.0, 40.0),
        at(9.0, 50.0),
        false,
    );
    assert_eq!(keys(&paint), [(0, 0.0), (7, 50.0), (11, 20.0), (12, 60.0)]);
    assert_eq!(paint.runtime.engine.history.depth(), depth + 1);
    paint.command("edit.undo");
    paint.settle(3);
    assert!(arena_bytes(&paint) == before);
    // The undo took the chosen keys away, so choose them again, one by one.
    let click = |paint: &mut PaintDriver, held, pos| drag_with(paint, held, pos, pos, false);
    click(&mut paint, Modifiers::NONE, at(4.0, 40.0));
    click(&mut paint, Modifiers::COMMAND, at(8.0, 10.0));
    click(&mut paint, Modifiers::COMMAND, at(12.0, 60.0));
    assert!(shows(&paint, "3 keys selected"));
    click(&mut paint, Modifiers::SHIFT, at(12.0, 60.0));
    assert!(shows(&paint, "2 keys selected"));
    // A drag on empty space still scrubs and keeps them.
    drag_with(
        &mut paint,
        Modifiers::NONE,
        at(1.0, 60.0),
        at(2.0, 60.0),
        false,
    );
    assert!(shows(&paint, "2 keys selected"));
    // The sides lie a little outside the keys.
    let right = at(8.0, 25.0) + vec2(12.0, 0.0);
    let two = at(2.0, 0.0) - at(0.0, 0.0);
    drag_with(&mut paint, Modifiers::NONE, right, right + two, false);
    assert_eq!(keys(&paint), [(0, 0.0), (4, 40.0), (10, 10.0), (12, 60.0)]);
    let top = at(7.0, 40.0) - vec2(0.0, 12.0);
    let up = at(0.0, 15.0) - at(0.0, 0.0);
    drag_with(&mut paint, Modifiers::NONE, top, top + up, false);
    assert_eq!(keys(&paint), [(0, 0.0), (4, 55.0), (10, 10.0), (12, 60.0)]);
    assert_eq!(paint.runtime.engine.history.depth(), depth + 2);
    // Delete takes both, and leaves the others.
    press(&mut paint, egui::Key::Delete);
    paint.settle(3);
    assert_eq!(keys(&paint), [(0, 0.0), (12, 60.0)]);
    for _ in 0..3 {
        paint.command("edit.undo");
        paint.settle(3);
    }
    assert_eq!(keys(&paint), start);
    assert!(arena_bytes(&paint) == before);
}
