//! Timeline clipboard and repeat dialog in the running applet.

use super::*;
use sue_paint::anim;

#[test]
fn sue_paint_repeat_selection_cancels_or_inserts_a_single_undoable_ping_pong_pass() {
    let mut paint = PaintDriver::new("paint-repeat-selection");
    paint.command("anim.layer.folder");
    paint.command("anim.cel.new");
    for _ in 0..2 {
        paint.command("anim.next");
        paint.command("anim.next");
        paint.command("anim.cel.new");
    }
    paint.command("anim.first");
    let texts = paint.settle(10);
    let header = timeline_header(&texts);
    let number = |label: &str| {
        texts
            .iter()
            .filter(|(text, rect)| {
                text == label && rect.top() > header.bottom() && rect.left() < 1150.0
            })
            .map(|(_, rect)| *rect)
            .min_by(|a, b| a.top().total_cmp(&b.top()))
            .unwrap_or_else(|| panic!("frame {label} on the ruler: {texts:?}"))
    };
    let row = texts
        .iter()
        .find(|(text, rect)| {
            text.starts_with("Folder")
                && text.contains(':')
                && rect.top() > header.bottom()
                && rect.left() < 1100.0
        })
        .map(|(_, rect)| *rect)
        .expect("cel track");
    let step = (number("7").left() - number("1").left()) / 6.0;
    let first = Pos2::new(number("1").left() + step / 2.0, row.center().y + 4.0);
    paint.drag(
        first + vec2(3.0 * step, 0.0),
        first,
        egui::PointerButton::Primary,
    );
    let before = arena_bytes(&paint);
    let picture = open_picture(&paint);
    let length = anim::length(&paint.runtime.engine.world.arena, picture);
    let depth = paint.runtime.engine.history.depth();
    let original = timeline_of(&paint);
    let cel = |frame| anim::cel_at(&original.tracks[0], original.rate, frame);
    let (a, b, c) = (cel(0), cel(2), cel(4));
    assert!(a.is_some() && b.is_some() && c.is_some() && a != b && b != c);
    paint.command("anim.edit.repeat");
    paint.settle(3);
    assert!(paint.rect_of("Repeat Selection").is_some());
    assert!(paint.rect_of("Additional passes").is_some());
    press(&mut paint, egui::Key::Escape);
    assert_eq!(paint.runtime.engine.history.depth(), depth);
    assert!(arena_bytes(&paint) == before);

    paint.command("anim.edit.repeat");
    paint.settle(3);
    paint.click_text("Ping-pong");
    paint.click_text("OK");
    paint.settle(4);
    assert_eq!(paint.runtime.engine.history.depth(), depth + 1);
    let result = timeline_of(&paint);
    let frames: Vec<_> = (0..8)
        .map(|frame| anim::cel_at(&result.tracks[0], result.rate, frame))
        .collect();
    assert_eq!(frames, [a, a, b, b, b, a, a, c]);
    assert_eq!(
        anim::length(&paint.runtime.engine.world.arena, picture),
        length + 3
    );
    let after = arena_bytes(&paint);
    paint.command("edit.undo");
    paint.settle(2);
    assert!(arena_bytes(&paint) == before);
    paint.command("edit.redo");
    paint.settle(2);
    assert!(arena_bytes(&paint) == after);
}

#[test]
fn sue_paint_timeline_clipboard_cuts_and_pastes_without_any_cel_track() {
    let mut paint = PaintDriver::new("paint-motion-clipboard");
    paint.new_timeline();
    paint.command("anim.key.layer");
    paint.settle(3);
    let layer = paint
        .runtime
        .engine
        .world
        .arena
        .iter()
        .find_map(|(_, entity)| anim::motion::keyframes_on(entity).then_some(entity.id()))
        .expect("a keyed layer");
    let rate = timeline_of(&paint).rate;
    let times =
        |paint: &PaintDriver| anim::motion::key_times(&paint.runtime.engine.world.arena, layer);
    assert_eq!(times(&paint), [sue_core::Time::ZERO]);
    let before = arena_bytes(&paint);
    paint.command("anim.edit.cut");
    paint.settle(3);
    assert!(times(&paint).is_empty());
    for _ in 0..6 {
        paint.command("anim.next");
    }
    paint.command("anim.edit.paste");
    paint.settle(3);
    assert_eq!(times(&paint), [sue_core::Time::from_frames(6, rate)]);
    paint.command("edit.undo");
    paint.command("edit.undo");
    paint.settle(2);
    assert!(arena_bytes(&paint) == before);
}
