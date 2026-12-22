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
