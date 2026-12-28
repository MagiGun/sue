//! Object-tool drags at 60 fps with a local 12 fps movement range.

use crate::anim::{
    self, cadence,
    motion::{self, Ease},
    setup,
};
use crate::canvas::fill::tests::{SIZE, picture, with_layers};
use crate::studio::{Gesture, SuePaint};
use crate::tools::Tool;
use crate::transform_ui::FrameGrip;
use egui::{Modifiers, Pos2, Rect, pos2, vec2};
use sue_core::{Arena, EntityId, Rate, ReversibleTransaction, Time};
use sue_wm::AppletContext;

fn time(frame: i64) -> Time {
    Time::from_frames(frame, Rate::FPS_60)
}

fn prepare(paint: &mut SuePaint, arena: &mut Arena, layer: EntityId, start: u32) {
    let page = paint.picture().unwrap();
    setup::create_timeline(arena, page, 60, 16, &setup::Settings::named("Run"))
        .apply(arena)
        .unwrap();
    let row = setup::track_of_layer(anim::timeline(arena, page).unwrap(), layer).unwrap();
    let req = cadence::Request {
        tracks: vec![row],
        frames: start..10,
        drawings: None,
        motion: Some(12),
        respace: false,
    };
    cadence::plan(arena, page, &req)
        .unwrap()
        .edit
        .unwrap()
        .apply(arena)
        .unwrap();
    for (frame, x, alpha) in [(0, 0., 0.25), (10, 100., 0.75)] {
        motion::key(
            arena,
            layer,
            time(frame),
            &[(motion::POSITION_X, x), (motion::OPACITY, alpha)],
            Ease::Linear,
        )
        .apply(arena)
        .unwrap();
    }
    paint.toolbox.pick(Tool::Operation);
    paint.toolbox.current_mut().mode = 0;
    paint.timeline_on = true;
    paint.doc_mut().unwrap().frame = 4;
}

fn viewport() -> Rect {
    Rect::from_min_size(Pos2::ZERO, vec2(SIZE[0] as f32, SIZE[1] as f32))
}

fn begin(paint: &mut SuePaint, cx: &mut AppletContext<'_>, x: f32) {
    paint.press(pos2(x, 20.), Modifiers::NONE, false, viewport(), SIZE, cx);
    assert!(matches!(
        paint.gesture,
        Some(Gesture::Keyed {
            grip: FrameGrip::Inside,
            ..
        })
    ));
    paint.drag(pos2(x + 5., 20.), viewport(), SIZE, cx);
}

fn shown(paint: &SuePaint, arena: &Arena) -> f32 {
    let (_, pose, _, _) = paint.keyed_box(arena).unwrap();
    assert!((pose.opacity.unwrap() - 0.45).abs() < 1e-5);
    pose.position[0]
}

#[test]
fn object_drag_previews_and_commits_the_displayed_tick_preserving_hidden_keys() {
    with_layers(vec![(picture(|_, _| true), false)], |paint, cx, ids| {
        let layer = ids[0];
        prepare(paint, &mut cx.world.arena, layer, 0);
        // A raw graph key between the displayed ticks has its own easing.
        motion::key(
            &cx.world.arena,
            layer,
            time(4),
            &[(motion::POSITION_X, 40.)],
            Ease::Hold,
        )
        .apply(&mut cx.world.arena)
        .unwrap();
        let all = |arena: &Arena| motion::copy_keys(arena, layer, Rate::FPS_60, 0, 16);
        let untouched = |arena: &Arena| {
            all(arena)
                .into_iter()
                .filter(|k| k.offset != 0 || k.channel == motion::OPACITY)
                .collect::<Vec<_>>()
        };
        let before = all(&cx.world.arena);
        let rest = untouched(&cx.world.arena);
        let cursor = cx.history.cursor();
        assert!(shown(paint, &cx.world.arena).abs() < 1e-5);
        begin(paint, cx, 40.);
        assert!((shown(paint, &cx.world.arena) - 5.).abs() < 1e-5);
        paint.drag(pos2(52., 20.), viewport(), SIZE, cx);
        assert!((shown(paint, &cx.world.arena) - 12.).abs() < 1e-5);
        assert_eq!(cx.history.cursor(), cursor);
        paint.release(viewport(), SIZE, cx);
        assert_eq!(paint.doc().unwrap().frame, 4);
        assert!((shown(paint, &cx.world.arena) - 12.).abs() < 1e-5);
        assert_eq!(untouched(&cx.world.arena), rest);
        let after = all(&cx.world.arena);
        let x0 = |keys: &[motion::CopiedKey]| {
            keys.iter()
                .find(|k| k.channel == motion::POSITION_X && k.offset == 0)
                .unwrap()
                .interpolation
        };
        assert_eq!(x0(&after), x0(&before));
        assert!(cx.undo(false).unwrap());
        assert_eq!(cx.history.cursor(), cursor);
        assert_eq!(all(&cx.world.arena), before);
        assert!(cx.undo(true).unwrap());
        assert_eq!(all(&cx.world.arena), after);
    });
}

#[test]
fn object_drag_on_an_offset_hold_inserts_at_its_start_and_cancels_cleanly() {
    with_layers(vec![(picture(|_, _| true), false)], |paint, cx, ids| {
        let layer = ids[0];
        prepare(paint, &mut cx.world.arena, layer, 2);
        let before = motion::copy_keys(&cx.world.arena, layer, Rate::FPS_60, 0, 16);
        let cursor = cx.history.cursor();
        assert!((shown(paint, &cx.world.arena) - 20.).abs() < 1e-5);
        begin(paint, cx, 60.);
        assert!((shown(paint, &cx.world.arena) - 25.).abs() < 1e-5);
        assert_eq!(
            motion::key_times(&cx.world.arena, layer),
            [time(0), time(2), time(10)]
        );
        paint.abandon_touch(cx);
        assert_eq!(cx.history.cursor(), cursor);
        assert_eq!(
            motion::copy_keys(&cx.world.arena, layer, Rate::FPS_60, 0, 16),
            before
        );
    });
}

#[test]
fn object_drag_before_a_movement_range_still_keys_the_playhead() {
    with_layers(vec![(picture(|_, _| true), false)], |paint, cx, ids| {
        let layer = ids[0];
        prepare(paint, &mut cx.world.arena, layer, 5);
        assert!((shown(paint, &cx.world.arena) - 40.).abs() < 1e-5);
        begin(paint, cx, 60.);
        paint.release(viewport(), SIZE, cx);
        assert!((shown(paint, &cx.world.arena) - 45.).abs() < 1e-5);
        assert_eq!(
            motion::key_times(&cx.world.arena, layer),
            [time(0), time(4), time(10)]
        );
    });
}
