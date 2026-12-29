use super::*;
use crate::{anim, canvas::with_test_layers};
use sue_wm::ui::Density;

fn snapshot(cx: &AppletContext<'_>, picture: EntityId) -> Cues {
    Cues::of(anim::timeline(&cx.world.arena, picture).unwrap()).unwrap()
}

#[test]
fn camera_continuation_keeps_exact_values_through_edit_clear_and_undo() {
    with_test_layers(vec![], |paint, cx, _| {
        let picture = paint.picture().unwrap();
        let add = anim::new_timeline(&cx.world.arena, picture, 24, 12);
        assert!(SuePaint::apply(cx, add));
        let depth = cx.history.depth();
        let mut editor = Editor::add(Camera, 2);
        editor.draft = Draft::Add("Pan".into());
        assert_eq!(
            editor.commit(cx, picture, &Cues::default(), false),
            Some((0, 2))
        );
        for (row, hold) in [(2, false), (3, true)] {
            let data = snapshot(cx, picture);
            let mut editor = Editor::cell(&data, 0, row);
            editor.draft = Draft::Cell {
                values: ["Pan", " 0.00 ", "", "0100", "-0", "5", ""]
                    .map(String::from)
                    .to_vec(),
                hold,
            };
            assert_eq!(editor.commit(cx, picture, &data, false), Some((0, row)));
        }
        let data = snapshot(cx, picture);
        let mut edit = Editor::cell(&data, 0, 3);
        let Draft::Cell { values, hold } = &mut edit.draft else {
            panic!("cell")
        };
        assert!(*hold);
        values[5] = "5.5".into();
        edit.commit(cx, picture, &data, false).unwrap();
        let changed = snapshot(cx, picture);
        assert_eq!(
            changed.cell(Camera, 0, 3).unwrap(),
            [HOLD, " 0.00 ", "", "0100", "-0", "5.5", ""]
        );
        assert_eq!(cx.history.depth(), depth + 4);
        edit.commit(cx, picture, &changed, true).unwrap();
        assert_eq!(snapshot(cx, picture).cell(Camera, 0, 3), None);
        assert!(cx.undo(false).unwrap());
        assert_eq!(snapshot(cx, picture), changed);
        assert!(cx.undo(false).unwrap());
        assert_eq!(snapshot(cx, picture), data);
        assert!(cx.undo(true).unwrap());
        assert_eq!(snapshot(cx, picture), changed);
    });
}

#[test]
fn duplicate_dialogue_headings_keep_their_column_and_the_drawing_selection() {
    with_test_layers(vec![], |paint, cx, _| {
        let picture = paint.picture().unwrap();
        let (add, _, track) = anim::add_folder(&cx.world.arena, picture, None);
        assert!(SuePaint::apply(cx, add));
        paint.pick_timing(&cx.world.arena, track, 1, false);
        let selected = paint.anim_ui.selection.clone();
        for kind in [Camera, Dialogue, Dialogue] {
            let data = snapshot(cx, picture);
            let mut add = Editor::add(kind, 1);
            add.draft = Draft::Add("Voice".into());
            add.commit(cx, picture, &data, false).unwrap();
        }
        let data = snapshot(cx, picture);
        assert_ne!(title(&data, 0), title(&data, 1));
        assert_eq!(column(&data, 2), (Camera, 0));
        let mut edit = Editor::cell(&data, 1, 1);
        edit.draft = Draft::Cell {
            values: vec!["B".into(), "Line 1\n  Line 2 ".into()],
            hold: false,
        };
        edit.commit(cx, picture, &data, false).unwrap();
        let mut panel = Panel::default();
        panel
            .refresh(
                anim::timeline(&cx.world.arena, picture).unwrap(),
                cx.world.arena.revision(),
            )
            .unwrap();
        assert_eq!(
            panel.preview(1, 1).as_deref(),
            Some("B / Line 1\n  Line 2 ")
        );
        assert_eq!(panel.preview(0, 1), None);
        panel.open(1, 1, true);
        let mut rename = panel.editor.take().unwrap();
        rename.draft = Draft::Rename("Second".into());
        rename.commit(cx, picture, &panel.data, false).unwrap();
        let next = snapshot(cx, picture);
        assert_eq!(next.names(Dialogue), ["Voice", "Second"]);
        assert_eq!(next.cell(Dialogue, 1, 1), panel.data.cell(Dialogue, 1, 1));
        assert_eq!(paint.anim_ui.selection, selected);
        assert!(cx.undo(false).unwrap());
        assert_eq!(snapshot(cx, picture), *panel.data);
    });
}

#[test]
fn cue_forms_fit_a_compact_touch_sheet_and_do_not_apply_on_open() {
    with_test_layers(vec![], |paint, cx, _| {
        let picture = paint.picture().unwrap();
        let add = anim::new_timeline(&cx.world.arena, picture, 24, 12);
        assert!(SuePaint::apply(cx, add));
        let add = xdts::set_heading(&cx.world.arena, picture, Camera, 0, &"Long ".repeat(48))
            .unwrap()
            .unwrap();
        assert!(SuePaint::apply(cx, add));
        let depth = cx.history.depth();
        let ctx = egui::Context::default();
        cx.theme.apply(&ctx, None, None);
        let theme = cx.theme;
        let mut panel = Panel::default();
        panel
            .refresh(
                anim::timeline(&cx.world.arena, picture).unwrap(),
                cx.world.arena.revision(),
            )
            .unwrap();
        for view in [0, 1, 2] {
            panel.open(0, 1, view == 1);
            if view == 2 {
                panel.editor = Some(Editor::add(Dialogue, 1));
            }
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(288., 330.),
                )),
                ..Default::default()
            };
            ctx.run_ui(input, |ui| {
                Density::Touch.scope(ui, |ui| {
                    panel.show(ui, theme, cx, picture, 12);
                    assert!(panel.active());
                    assert!(ui.min_rect().width() <= 288.);
                    assert!(ui.min_rect().height() <= 330.);
                });
            })
            .drop_without_applying_deltas();
        }
        assert_eq!(cx.history.depth(), depth);
    });
}
