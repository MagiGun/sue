use super::*;
use crate::doc;
use sue_core::ReversibleTransaction;

fn shot() -> Form {
    let mut arena = Arena::new();
    let (mut create, picture) = doc::create(&doc::NewPicture {
        width: 32,
        height: 24,
        ..Default::default()
    })
    .unwrap();
    create.apply(&mut arena).unwrap();
    anim::setup::create_timeline(
        &arena,
        picture,
        12,
        24,
        &anim::setup::Settings::named("Shot"),
    )
    .apply(&mut arena)
    .unwrap();
    let mut board = Board::open(&arena, picture).unwrap();
    append(&mut board, &arena, [2, 7]).unwrap();
    append(&mut board, &arena, [11, 11]).unwrap();
    Form {
        board,
        range: [0, 0],
        selected: 0,
        local: 0,
        playing: None,
        sound: true,
        has_sound: false,
        timing: false,
        preview: Default::default(),
        cache: Default::default(),
        finish: Finish::Keep,
        error: None,
    }
}

#[test]
fn animatic_uses_elapsed_time_pauses_and_restarts_at_the_last_frame() {
    let mut form = shot();
    assert_eq!(form.board.frames(), 18);
    form.toggle(10.0);
    form.tick(10.25);
    assert_eq!((form.selected, form.local), (0, 3));
    form.tick(10.5);
    assert_eq!((form.selected, form.local), (1, 0));
    form.toggle(10.5);
    form.tick(30.0);
    assert_eq!(form.time(), 6);
    form.toggle(30.0);
    form.tick(30.5);
    assert_eq!(form.time(), 12);
    form.tick(31.5);
    assert_eq!(form.time(), 17);
    assert!(form.playing.is_none());
    form.toggle(40.0);
    assert_eq!(form.time(), 0);
    form.select(1);
    assert!(form.playing.is_none());
    assert_eq!((form.selected, form.local), (1, 0));
}

#[test]
fn reorder_preserves_the_selected_panel_and_an_invalid_draft_cannot_play() {
    let mut form = shot();
    form.seek(3);
    form.duplicate();
    assert_eq!((form.selected, form.local), (1, 0));
    form.board.panels[1].notes = "Wind".to_owned();
    form.move_by(1);
    assert_eq!(form.selected, 2);
    assert_eq!(form.board.panels[2].notes, "Wind");
    assert!(form.board.panels[0].notes.is_empty());
    assert_eq!(form.time(), 18);
    form.board.panels[2].title.clear();
    form.toggle(0.0);
    assert!(form.playing.is_none());
    assert!(form.error.is_some());
    form.select(0);
    form.move_by(-1);
    assert_eq!(form.selected, 0);
}

#[test]
fn transitions_stay_on_cuts_and_sound_offsets_follow_the_shot() {
    use crate::anim::storyboard::Transition;
    let mut form = shot();
    form.select(1);
    let second = &mut form.board.panels[1];
    second.overlap = 3;
    second.transition = Transition::Wipe;
    second.sound_in = -2;
    second.sound_out = 1;
    assert_eq!(form.board.frames(), 15);
    form.seek(3);
    assert_eq!((form.selected, form.local), (1, 0));
    form.move_by(-1);
    assert_eq!(form.selected, 0);
    assert_eq!(form.board.panels[0].overlap, 0);
    assert_eq!(form.board.panels[0].sound_in, -2);
    assert_eq!(form.board.panels[0].sound_out, 1);
    assert_eq!(form.board.panels[1].overlap, 3);
    assert_eq!(form.board.panels[1].transition, Transition::Wipe);
    form.select(1);
    form.duplicate();
    assert_eq!(form.board.panels[2].overlap, 0);
    form.select(0);
    form.remove_selected();
    assert_eq!(form.board.panels[0].overlap, 0);
    form.board.validate().unwrap();
}

#[test]
fn impossible_neighbors_leave_the_same_draft_panel_and_selection() {
    let mut form = shot();
    form.duplicate();
    form.board.panels[0].duration = 2;
    form.board.panels[2].overlap = 4;
    assert_eq!(form.minimum_duration(), 5);
    form.board.panels[1].sound_in = 6;
    assert_eq!(form.minimum_duration(), 6);
    form.board.validate().unwrap();
    let before = form.board.panels.clone();
    form.move_by(-1);
    assert!(form.error.is_some());
    assert_eq!(form.selected, 1);
    assert_eq!(form.board.panels, before);
    form.error = None;
    form.remove_selected();
    assert!(form.error.is_some());
    assert_eq!(form.selected, 1);
    assert_eq!(form.board.panels, before);
}

fn board_draft(paint: &mut SuePaint) -> Box<Form> {
    let Some(Dialog::Anim(dialog)) = paint.dialog.take() else {
        panic!("board dialog")
    };
    let AnimDialog::Board(form) = *dialog else {
        panic!("storyboard draft")
    };
    form
}

#[test]
fn compact_timing_and_full_avi_keep_invalid_drafts_open_before_the_picker() {
    use crate::canvas::with_test_layers;
    use sue_wm::{ShellRequest, ui::Density};
    with_test_layers(vec![], |paint, cx, _| {
        let picture = paint.picture().unwrap();
        let new = anim::new_timeline(&cx.world.arena, picture, 24, 20);
        assert!(SuePaint::apply(cx, new));
        let depth = cx.history.depth();
        paint.storyboard_command(cx, "anim.storyboard");
        let mut form = board_draft(paint);
        append(&mut form.board, &cx.world.arena, [1, 6]).unwrap();
        append(&mut form.board, &cx.world.arena, [7, 11]).unwrap();
        form.select(1);
        form.timing = true;
        form.board.panels[1].overlap = 3;
        form.board.panels[1].sound_in = -1;
        form.board.panels[1].sound_out = 1;
        let before = form.board.panels.clone();
        let ctx = egui::Context::default();
        cx.theme.apply(&ctx, None, None);
        for (width, density) in [(288., Density::Touch), (780., Density::Regular)] {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(width, 1600.),
                )),
                ..Default::default()
            };
            ctx.run_ui(input, |ui| {
                density.scope(ui, |ui| {
                    assert!(!form.ui(ui, cx.theme, &cx.world.arena));
                    assert!(ui.min_rect().width() <= width + 1.);
                });
            })
            .drop_without_applying_deltas();
        }
        assert_eq!(form.board.panels, before);
        form.board.panels[1].title.clear();
        form.finish = Finish::FullMovie;
        paint.storyboard_ok(cx, form);
        let mut form = board_draft(paint);
        assert_eq!(cx.history.depth(), depth);
        assert_eq!(form.selected, 1);
        assert!(form.timing && form.error.is_some());
        assert_eq!(form.finish, Finish::Keep);
        form.board.panels[1].title = before[1].title.clone();
        assert_eq!(form.board.panels, before);
        form.finish = Finish::FullMovie;
        paint.storyboard_ok(cx, form);
        assert_eq!(cx.history.depth(), depth + 1);
        assert!(
            matches!(cx.requests.last(), Some(ShellRequest::PickFile(pick)) if
             pick.purpose == "anim-board-movie" && pick.title == tr!("board-movie-full-size"))
        );
        assert_eq!(
            Board::open(&cx.world.arena, picture).unwrap().panels,
            before
        );
    });
}
