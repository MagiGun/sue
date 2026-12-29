use super::editor::Browse;
use super::*;
use crate::{anim, canvas::with_test_layers};
use egui::{Context, Event, Modifiers, PointerButton, Pos2, RawInput, Rect, pos2, vec2};
use sue_wm::ui::Density;

const LINE: &str = "The next train is ours.\n  Wait for me at platform four.  ";

fn sheet(test: impl FnOnce(&mut SuePaint, &mut AppletContext<'_>, EntityId, Panel)) {
    with_test_layers(vec![], |paint, cx, _| {
        let picture = paint.picture().unwrap();
        let new = anim::new_timeline(cx.arena(), picture, 24, 60);
        assert!(SuePaint::apply(cx, new));
        for (kind, track) in [(Dialogue, 0), (Dialogue, 1), (Camera, 0)] {
            let edit = xdts::set_heading(cx.arena(), picture, kind, track, "Same name")
                .unwrap()
                .unwrap();
            assert!(SuePaint::apply(cx, edit));
        }
        for (kind, track, frame, parts) in [
            (Dialogue, 0, 5, vec!["Mira", LINE]),
            (Dialogue, 0, 6, vec![HOLD]),
            (Dialogue, 0, 7, vec![HOLD]),
            (Dialogue, 0, 8, vec![HOLD]),
            (Dialogue, 0, 14, vec!["Mira", "Again"]),
            (Dialogue, 1, 3, vec!["Ryu", "Which train?"]),
            (Dialogue, 1, 7, vec!["Ryu", "Not yet"]),
            (Camera, 0, 10, vec!["Pan right", " -0 ", "", "0090"]),
            (Camera, 0, 11, vec![HOLD, " 2.0 ", "-0", "", "3.0", "0", ""]),
            (Camera, 0, 12, vec![HOLD]),
            (Camera, 0, 42, vec!["Tilt"]),
        ] {
            let strings: Vec<_> = parts.into_iter().map(str::to_owned).collect();
            let edit = xdts::set_cue(cx.arena(), picture, kind, track, frame, &strings)
                .unwrap()
                .unwrap();
            assert!(SuePaint::apply(cx, edit));
        }
        let mut panel = Panel::default();
        refresh(&mut panel, cx, picture);
        test(paint, cx, picture, panel)
    });
}

fn refresh(panel: &mut Panel, cx: &AppletContext<'_>, picture: EntityId) {
    panel
        .refresh(
            anim::timeline(cx.arena(), picture).unwrap(),
            cx.arena().revision(),
        )
        .unwrap();
}

#[test]
fn previous_and_next_are_strict_per_column_and_skip_hold_runs_and_gaps() {
    sheet(|_, _, _, panel| {
        assert_eq!(panel.neighbors(0, 0), [None, Some(5)]);
        assert_eq!(panel.neighbors(0, 5), [None, Some(14)]);
        assert_eq!(panel.neighbors(0, 7), [Some(5), Some(14)]);
        assert_eq!(panel.neighbors(0, 14), [Some(5), None]);
        assert_eq!(panel.neighbors(0, 59), [Some(14), None]);
        assert_eq!(panel.neighbors(1, 5), [Some(3), Some(7)]);
        assert_eq!(panel.neighbors(2, 12), [Some(10), Some(42)]);
        assert_eq!(panel.origin(0, 7), Some(5));
        assert_eq!(panel.origin(0, 9), None);
        assert_eq!(panel.origin(1, 7), Some(7));
        assert_eq!(panel.origin(2, 12), Some(10));
        assert!(panel.tip(0, 8, "").contains(LINE));
        assert!(panel.tip(2, 12, "").contains("Pan right"));
        let held = panel.summary(2, 11).unwrap();
        assert!(held.contains("Pan right") && held.contains(" 2.0 ") && !held.contains("0090"));
        assert_eq!(panel.neighbors(9, 0), [None, None]);
    });
}

#[test]
fn moving_around_a_hold_never_copies_the_source_into_the_actual_row() {
    sheet(|paint, cx, picture, mut panel| {
        let undo = cx.history.depth();
        let mut editor = Editor::cell(&panel.data, 0, 6);
        assert!(editor.browse(&panel, Browse::Cell(0, 5), 60));
        assert!(matches!(&editor.draft,Draft::Cell{values,hold:false} if values[1]==LINE));
        assert!(editor.browse(&panel, Browse::Cell(2, 11), 60));
        let Draft::Cell { values, hold } = &editor.draft else {
            panic!("camera hold")
        };
        assert_eq!(
            instruction(Camera, values, *hold),
            [HOLD, " 2.0 ", "-0", "", "3.0", "0", ""]
        );
        assert!(editor.browse(&panel, Browse::Cell(2, 12), 60));
        let Draft::Cell { values, hold } = &editor.draft else {
            panic!("plain hold")
        };
        assert_eq!(instruction(Camera, values, *hold), [HOLD]);
        assert_eq!(cx.history.depth(), undo);
        let edit = xdts::set_cue(cx.arena(), picture, Dialogue, 0, 12, &["Stop".into()])
            .unwrap()
            .unwrap();
        assert!(SuePaint::apply(cx, edit));
        refresh(&mut panel, cx, picture);
        assert_eq!(panel.neighbors(0, 7), [Some(5), Some(12)]);
        assert!(cx.undo(false).unwrap());
        refresh(&mut panel, cx, picture);
        assert_eq!(panel.neighbors(0, 7), [Some(5), Some(14)]);
        assert_eq!(paint.picture(), Some(picture));
    });
}

#[test]
fn an_uncommitted_speaker_or_note_blocks_navigation_even_if_continue_was_toggled() {
    sheet(|_, cx, picture, panel| {
        let undo = cx.history.depth();
        let mut editor = Editor::cell(&panel.data, 0, 6);
        assert!(editor.browse(&panel, Browse::Toggle, 60));
        let Draft::Cell { values, .. } = &mut editor.draft else {
            panic!("dialogue")
        };
        values[0] = "New speaker".into();
        for action in [
            Browse::Cell(0, 5),
            Browse::Cell(0, 14),
            Browse::Cell(1, 6),
            Browse::Add,
            Browse::Toggle,
        ] {
            assert!(!editor.browse(&panel, action, 60));
            assert_eq!((editor.track, editor.frame), (0, 6));
            assert!(
                matches!(&editor.draft,Draft::Cell{values,hold:false} if values[0]=="New speaker")
            );
        }
        assert_eq!(cx.history.depth(), undo);
        editor.commit(cx, picture, &panel.data, false).unwrap();
        let changed = Cues::of(anim::timeline(cx.arena(), picture).unwrap()).unwrap();
        assert_eq!(changed.cell(Dialogue, 0, 6).unwrap(), ["New speaker"]);
        assert_eq!(changed.cell(Dialogue, 0, 5).unwrap(), ["Mira", LINE]);
        assert_eq!(cx.history.depth(), undo + 1);
        assert!(cx.undo(false).unwrap());
        assert_eq!(
            Cues::of(anim::timeline(cx.arena(), picture).unwrap()).unwrap(),
            *panel.data
        );
    });
}

#[test]
fn the_flat_reader_prefers_a_current_cue_and_preserves_the_drawing_cursor() {
    sheet(|_, cx, _, mut panel| {
        let depth = cx.history.depth();
        panel.follow(0);
        assert_eq!(panel.reading(), Some((1, 3)));
        panel.follow(11);
        assert_eq!(panel.reading(), Some((2, 11)));
        panel.follow(7);
        assert_eq!(panel.reading(), Some((0, 7)));
        panel.open(0, 7, false);
        panel.editor = None;
        panel.follow(10);
        assert_eq!(panel.reading(), Some((0, 14)));
        panel.reopen(10);
        assert_eq!(panel.editor.as_ref().unwrap().frame, 10);
        assert_eq!(cx.history.depth(), depth);
    });
}

#[test]
fn compact_cue_picker_and_large_add_button_fit_and_are_operable() {
    sheet(|_, cx, picture, mut panel| {
        let depth = cx.history.depth();
        for (width, height) in [(272., 488.), (312., 552.), (762., 306.)] {
            let ctx = Context::default();
            let theme = cx.theme;
            theme.apply(&ctx, None, None);
            panel.open(0, 5, false);
            let pos = pos2(width - 24., 22.);
            let press = |pressed| Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            for events in [
                vec![],
                vec![],
                vec![Event::PointerMoved(pos)],
                vec![press(true)],
                vec![press(false)],
                vec![],
            ] {
                let input = RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, height))),
                    events,
                    ..Default::default()
                };
                ctx.run_ui(input, |ui| {
                    Density::Touch.scope(ui, |ui| {
                        panel.show(ui, theme, cx, picture, 60);
                        assert!(ui.min_rect().width() <= width + 1.);
                        assert!(ui.min_rect().height() <= height + 1.);
                    });
                })
                .drop_without_applying_deltas();
            }
            assert!(
                matches!(panel.editor.as_ref().map(|e| &e.draft), Some(Draft::Add(_))),
                "Add column at {width}"
            );
        }
        assert_eq!(cx.history.depth(), depth);
    });
}

#[test]
fn touch_preview_skips_a_hold_without_erasing_a_pending_cel_name_or_moving_a_drawing() {
    use super::super::{State, grid::Grid};
    sheet(|_, cx, picture, panel| {
        let sequence = anim::timeline(cx.arena(), picture).unwrap();
        let tracks = anim::folders(sequence);
        let grid = Grid {
            arena: cx.arena(),
            picture,
            sequence,
            length: 60,
            now: 7,
            tracks: &tracks,
            paste: false,
        };
        let mut state = State::open(&tracks, 0, 7, 60, None);
        state.cues = panel;
        state.entry = "Pending 07".into();
        let before = (state.anchor, state.cursor, cx.history.depth());
        let ctx = Context::default();
        cx.theme.apply(&ctx, None, None);
        let tap = |x: f32, state: &mut State| {
            // Immediately above the fixed footer, centered in the preview.
            let pos = pos2(x, 530.);
            let press = |pressed| Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            for events in [
                vec![],
                vec![],
                vec![Event::PointerMoved(pos)],
                vec![press(true)],
                vec![press(false)],
            ] {
                let input = RawInput {
                    screen_rect: Some(Rect::from_min_max(Pos2::ZERO, egui::pos2(288., 600.))),
                    events,
                    ..Default::default()
                };
                ctx.run_ui(input, |ui| {
                    Density::Touch.scope(ui, |ui| {
                        let choice = grid.show(ui, cx.theme, state);
                        assert!(!choice.picked && choice.command.is_none());
                        assert!(ui.min_rect().height() <= 601.);
                    });
                })
                .drop_without_applying_deltas();
            }
        };
        tap(264., &mut state);
        assert_eq!(state.cues.reading(), Some((0, 14)));
        tap(22., &mut state);
        assert_eq!(state.cues.reading(), Some((0, 5)));
        tap(140., &mut state);
        assert_eq!(state.cues.editor.as_ref().unwrap().frame, 5);
        assert_eq!(state.entry, "Pending 07");
        assert_eq!(before, (state.anchor, state.cursor, cx.history.depth()));
    });
}
