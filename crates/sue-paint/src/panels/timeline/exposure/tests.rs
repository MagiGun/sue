use super::*;
use crate::anim::editing::Selection;
use crate::canvas::with_test_layers;
use egui::{Event, Key, Modifiers, Pos2, RawInput, Rect, pos2, vec2};
use sue_wm::ui::Density;

fn key(key: Key, modifiers: Modifiers) -> Event {
    Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    }
}

fn frame(
    ctx: &egui::Context,
    paint: &mut SuePaint,
    cx: &mut AppletContext<'_>,
    density: Density,
    events: Vec<Event>,
) {
    let width = if density == Density::Touch {
        288.
    } else {
        688.
    };
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, 500.))),
        events,
        ..RawInput::default()
    };
    let theme = cx.theme;
    ctx.run_ui(input, |ui| {
        density.scope(ui, |ui| {
            let _ = paint.exposure_ui(ui, cx, theme);
            assert!(ui.min_rect().width() <= width);
        });
    })
    .drop_without_applying_deltas();
}

#[test]
fn a_narrow_sheet_shares_the_horizontal_selection_and_makes_one_edit_per_block() {
    with_test_layers(vec![], |paint, cx, _| {
        let picture = paint.picture().unwrap();
        let (add, folder, track) = anim::add_folder(&cx.world.arena, picture, None);
        assert!(SuePaint::apply(cx, add));
        let (add, cel) = anim::new_cel(&cx.world.arena, picture, folder, 0).unwrap();
        assert!(SuePaint::apply(cx, add));
        paint.pick_timing(&cx.world.arena, track, 2, false);
        let depth = cx.history.depth();
        let ctx = egui::Context::default();
        cx.theme.apply(&ctx, None, None);
        let mut frame = |events| frame(&ctx, paint, cx, Density::Touch, events);
        frame(vec![]);
        frame(vec![
            Event::ModifiersChanged(Modifiers::SHIFT),
            key(Key::ArrowDown, Modifiers::SHIFT),
        ]);
        frame(vec![Event::ModifiersChanged(Modifiers::NONE), Event::Copy]);
        frame(vec![key(Key::Delete, Modifiers::NONE)]);
        assert_eq!(
            paint.anim_ui.selection,
            Some(Selection::dragged(vec![track], 2, 3))
        );
        assert_eq!(paint.anim_ui.selection_picture, Some(picture));
        assert!(sheet::can_paste(&paint.anim_ui.clipboard));
        assert_eq!(cx.history.depth(), depth + 1);
        let sequence = anim::timeline(&cx.world.arena, picture).unwrap();
        let at = |frame| anim::cel_at(&sequence.tracks[track], sequence.rate, frame);
        assert_eq!(at(1), Some(cel));
        assert_eq!(at(2), None);
        assert_eq!(at(3), None);
        assert_eq!(at(4), Some(cel));
    });
}

#[test]
fn single_delete_continues_the_previous_cel_but_an_explicit_x_makes_a_blank() {
    with_test_layers(vec![], |paint, cx, _| {
        let picture = paint.picture().unwrap();
        let (add, folder, track) = anim::add_folder(&cx.world.arena, picture, None);
        assert!(SuePaint::apply(cx, add));
        let mut cel = |row| {
            let (add, id) = anim::new_cel(&cx.world.arena, picture, folder, row).unwrap();
            assert!(SuePaint::apply(cx, add));
            id
        };
        let first = cel(0);
        let removed = cel(2);
        let last = cel(4);
        paint.pick_timing(&cx.world.arena, track, 2, false);
        let ctx = egui::Context::default();
        cx.theme.apply(&ctx, None, None);
        let depth = cx.history.depth();
        frame(&ctx, paint, cx, Density::Regular, vec![]);
        frame(
            &ctx,
            paint,
            cx,
            Density::Regular,
            vec![key(Key::Delete, Modifiers::NONE)],
        );
        let seq = anim::timeline(&cx.world.arena, picture).unwrap();
        assert_eq!(
            anim::keys(&seq.tracks[track], seq.rate),
            [(0, Some(first)), (4, Some(last))]
        );
        assert!(cx.world.arena.get_by_id(removed).is_ok());
        assert_eq!(cx.history.depth(), depth + 1);
        for events in [
            vec![key(Key::F2, Modifiers::NONE)],
            vec![],
            vec![Event::Text("x".into()), key(Key::Enter, Modifiers::NONE)],
        ] {
            frame(&ctx, paint, cx, Density::Regular, events);
        }
        let seq = anim::timeline(&cx.world.arena, picture).unwrap();
        assert_eq!(
            anim::keys(&seq.tracks[track], seq.rate),
            [(0, Some(first)), (2, None), (4, Some(last))]
        );
        assert_eq!(cx.history.depth(), depth + 2);
    });
}

#[test]
fn dragging_and_two_tap_extension_move_the_same_selection_without_editing() {
    with_test_layers(vec![], |paint, cx, _| {
        let picture = paint.picture().unwrap();
        let (add, _, first) = anim::add_folder(&cx.world.arena, picture, None);
        assert!(SuePaint::apply(cx, add));
        let (add, _, second) = anim::add_folder(&cx.world.arena, picture, None);
        assert!(SuePaint::apply(cx, add));
        paint.pick_timing(&cx.world.arena, first, 0, false);
        let depth = cx.history.depth();
        let ctx = egui::Context::default();
        cx.theme.apply(&ctx, None, None);
        let press = |pos, pressed| Event::PointerButton {
            pos,
            pressed,
            button: egui::PointerButton::Primary,
            modifiers: Modifiers::NONE,
        };
        // From row 2 of the first column to row 5 of the second.
        let start = pos2(182., 111.);
        let end = pos2(454., 202.);
        for events in [
            vec![],
            vec![Event::PointerMoved(start)],
            vec![press(start, true)],
            vec![Event::PointerMoved(end)],
            vec![press(end, false)],
        ] {
            frame(&ctx, paint, cx, Density::Regular, events);
        }
        assert_eq!(
            paint.anim_ui.selection,
            Some(Selection::dragged(vec![first, second], 1, 4))
        );

        // Tap Extend, then row 6 back in the first column. The opposite
        // corner stays anchored while the touch layout narrows the sheet.
        frame(&ctx, paint, cx, Density::Touch, vec![]);
        for pos in [pos2(30., 22.), pos2(130., 332.)] {
            for event in [
                Event::PointerMoved(pos),
                press(pos, true),
                press(pos, false),
            ] {
                frame(&ctx, paint, cx, Density::Touch, vec![event]);
            }
        }
        assert_eq!(
            paint.anim_ui.selection,
            Some(Selection::dragged(vec![first], 1, 5))
        );
        assert_eq!(cx.history.depth(), depth);
    });
}

#[test]
fn typing_an_exposure_advances_and_keeps_the_field_ready_for_the_next_name() {
    with_test_layers(vec![], |paint, cx, _| {
        let picture = paint.picture().unwrap();
        let (add, _, track) = anim::add_folder(&cx.world.arena, picture, None);
        assert!(SuePaint::apply(cx, add));
        paint.pick_timing(&cx.world.arena, track, 2, false);
        let ctx = egui::Context::default();
        cx.theme.apply(&ctx, None, None);
        for events in [
            vec![],
            vec![key(Key::F2, Modifiers::NONE)],
            vec![],
            vec![
                Event::Text("Walk 2".into()),
                key(Key::Enter, Modifiers::NONE),
            ],
            vec![],
            vec![
                Event::Text("Walk 3".into()),
                key(Key::Enter, Modifiers::NONE),
            ],
        ] {
            frame(&ctx, paint, cx, Density::Touch, events);
        }
        let sequence = anim::timeline(&cx.world.arena, picture).unwrap();
        let plans = anim::editing::wanted_cels(&sequence.tracks[track], sequence.rate);
        assert_eq!(plans, [(2, "Walk 2".into()), (3, "Walk 3".into())]);
        assert_eq!(paint.doc().unwrap().frame, 4);
    });
}

#[test]
fn touch_cues_and_cancel_leave_drawing_shortcuts_outside_the_editor() {
    with_test_layers(vec![], |paint, cx, _| {
        let picture = paint.picture().unwrap();
        let (add, folder, track) = anim::add_folder(&cx.world.arena, picture, None);
        assert!(SuePaint::apply(cx, add));
        let (add, _) = anim::new_cel(&cx.world.arena, picture, folder, 0).unwrap();
        assert!(SuePaint::apply(cx, add));
        paint.pick_timing(&cx.world.arena, track, 0, false);
        let depth = cx.history.depth();
        let ctx = egui::Context::default();
        cx.theme.apply(&ctx, None, None);
        let id = egui::Id::unique(("sheet-pick", picture));
        let active = || ctx.data(|data| data.get_temp::<State>(id).unwrap().cues.active());
        frame(&ctx, paint, cx, Density::Touch, vec![]);
        for (x, editing) in [(178., true), (36., false)] {
            let pos = pos2(x, 477.);
            let press = |pressed| Event::PointerButton {
                pos,
                pressed,
                button: egui::PointerButton::Primary,
                modifiers: Modifiers::NONE,
            };
            for event in [Event::PointerMoved(pos), press(true), press(false)] {
                frame(&ctx, paint, cx, Density::Touch, vec![event]);
            }
            frame(&ctx, paint, cx, Density::Touch, vec![]);
            assert_eq!(active(), editing);
            if editing {
                frame(
                    &ctx,
                    paint,
                    cx,
                    Density::Touch,
                    vec![key(Key::Delete, Modifiers::NONE)],
                );
            }
        }
        assert_eq!(cx.history.depth(), depth);
        assert_eq!(SuePaint::csv_cue_count(&cx.world.arena, picture), Ok(0));
    });
}
