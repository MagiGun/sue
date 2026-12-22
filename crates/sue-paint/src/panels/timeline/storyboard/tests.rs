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
