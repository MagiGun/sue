use super::*;
use crate::doc;
use sue_core::txn::SetExtension;
use sue_core::{ReversibleTransaction, SueFile};

fn scene() -> (Arena, EntityId) {
    let mut arena = Arena::new();
    let (mut create, picture) = doc::create(&doc::NewPicture {
        width: 32,
        height: 16,
        ..Default::default()
    })
    .unwrap();
    create.apply(&mut arena).unwrap();
    setup::create_timeline(&arena, picture, 12, 24, &setup::Settings::named("Close"))
        .apply(&mut arena)
        .unwrap();
    (arena, picture)
}

fn bytes(arena: &Arena) -> Vec<u8> {
    let mut out = sue_core::codec::Writer::new();
    arena.encode(&mut out);
    out.into_bytes()
}

fn undo_redo(arena: &mut Arena, mut edit: Edit) {
    let before = bytes(arena);
    edit.apply(arena).unwrap();
    let after = bytes(arena);
    assert!(before != after);
    edit.revert(arena).unwrap();
    assert!(bytes(arena) == before);
    edit.apply(arena).unwrap();
    assert!(bytes(arena) == after);
}

#[test]
fn first_save_and_jump_retain_both_sources_across_undo_new_timeline_and_reload() {
    let (mut arena, picture) = scene();
    setup::create_timeline(&arena, picture, 24, 12, &setup::Settings::named("Wide"))
        .apply(&mut arena)
        .unwrap();
    let before = bytes(&arena);
    let mut board = Board::open(&arena, picture).unwrap();
    assert_eq!(board.active(), 1);
    assert_eq!(board.add(0, 3, 8, "Approach".into()), Ok(0));
    assert_eq!(board.add(1, 4, 4, "Reaction".into()), Ok(1));
    board.panels[0].notes = "Пауза\nHold".to_owned();
    board.camera = false;
    assert_eq!(board.panels[0].duration, 12);
    assert_eq!(board.panels[1].duration, 24);
    let edit = board.edit(&arena, Some(0)).unwrap().unwrap();
    assert!(before == bytes(&arena));
    undo_redo(&mut arena, edit);
    let saved = Board::open(&arena, picture).unwrap();
    assert_eq!(saved.active(), 0);
    assert_eq!(saved.sources()[saved.active()].name, "Close");
    assert_eq!(saved.panels, board.panels);
    assert_eq!(saved.source(0), Some(0));
    assert_eq!(saved.source(1), Some(1));
    assert_eq!(saved.rate(), Rate::new(24, 1));
    assert!(!saved.camera);
    assert!(saved.edit(&arena, Some(0)).unwrap().is_none());
    let switch = saved.edit(&arena, Some(1)).unwrap().unwrap();
    undo_redo(&mut arena, switch);
    setup::rename_timeline(picture, "Long shot")
        .apply(&mut arena)
        .unwrap();
    let make = setup::create_timeline(&arena, picture, 30, 30, &setup::Settings::named("Third"));
    undo_redo(&mut arena, make);
    assert!(
        arena
            .get_by_id(picture)
            .unwrap()
            .property(SOURCE_ID)
            .is_none()
    );
    let mut file = SueFile::new();
    file.set_arena(&arena);
    let loaded = SueFile::from_bytes(&file.to_bytes())
        .unwrap()
        .arena(&sue_model::registry())
        .unwrap();
    let mut saved = Board::open(&loaded, picture).unwrap();
    assert_eq!(saved.active(), 2);
    assert_eq!(saved.panels, board.panels);
    for (index, expected) in ["Close", "Long shot"].into_iter().enumerate() {
        assert_eq!(saved.sources()[saved.source(index).unwrap()].name, expected);
    }
    saved.panels.clear();
    let mut loaded = loaded;
    let remove = saved.edit(&loaded, None).unwrap().unwrap();
    undo_redo(&mut loaded, remove);
    assert!(loaded.get_by_id(picture).unwrap().property(BOARD).is_none());
}

#[test]
fn timed_reverse_ranges_holds_and_label_boundaries_match_the_board_clock() {
    let (mut arena, picture) = scene();
    for (frame, name) in [(9, "Cut"), (8, "Flash"), (2, "Open")] {
        setup::set_label(&arena, picture, frame, Some(name))
            .unwrap()
            .apply(&mut arena)
            .unwrap();
    }
    let mut board = Board::open(&arena, picture).unwrap();
    assert_eq!(board.add_labels(&arena), Ok(0));
    let ranges: Vec<_> = board
        .panels
        .iter()
        .map(|p| (p.title.as_str(), p.first, p.last, p.duration))
        .collect();
    assert_eq!(
        ranges,
        [("Open", 2, 7, 6), ("Flash", 8, 8, 1), ("Cut", 9, 23, 15)]
    );
    assert_eq!(board.frames(), 22);
    assert_eq!(board.at(5), Some((0, 5)));
    assert_eq!(board.at(6), Some((1, 0)));
    assert_eq!(board.at(7), Some((2, 0)));
    assert_eq!(board.at(22), None);
    let i = board.add(0, 10, 2, "Rewind".into()).unwrap();
    board.panels[i].duration = 5;
    assert_eq!(board.start(i), 22);
    assert_eq!(
        (0..5).map(|t| board.panels[i].frame(t)).collect::<Vec<_>>(),
        [10, 8, 6, 4, 2]
    );
    assert!(board.frame(i, 5).is_none());
    assert_eq!(board.current(5, Some(i)), Some(i));
    assert_eq!(board.current(5, None), Some(0));
    assert_eq!(board.current(0, Some(i)), None);
    let still = board.add(0, 20, 20, String::new()).unwrap();
    assert_eq!(board.panels[still].duration, 12);
    assert_eq!(board.frame(still, 0), board.frame(still, 11));
    assert_eq!(board.at(38), Some((still, 11)));
    assert!(board.add(0, 24, 23, "Off-page".into()).is_err());
}

#[test]
fn shortened_and_missing_sources_need_repair_and_stale_edits_never_overwrite_changes() {
    let (mut arena, picture) = scene();
    let mut board = Board::open(&arena, picture).unwrap();
    board.add(0, 8, 20, "Late".into()).unwrap();
    board
        .edit(&arena, None)
        .unwrap()
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    assert!(board.edit(&arena, None).is_err());
    SetProperty::new(picture, crate::anim::LENGTH, 10_i64)
        .apply(&mut arena)
        .unwrap();
    let mut short = Board::open(&arena, picture).unwrap();
    assert!(short.frame(0, 0).is_none());
    assert!(short.edit(&arena, Some(0)).is_err());
    assert_eq!(short.panels[0].last, 20);
    short.relink(0, 0);
    assert_eq!(short.panels[0].last, 9);
    assert!(short.validate().is_ok());
    SetProperty::remove(picture, SOURCE_ID)
        .apply(&mut arena)
        .unwrap();
    let mut missing = Board::open(&arena, picture).unwrap();
    assert!(missing.source(0).is_none());
    assert!(missing.edit(&arena, None).is_err());
    missing.relink(0, 0);
    let edit = missing.edit(&arena, None).unwrap().unwrap();
    undo_redo(&mut arena, edit);
    assert!(Board::open(&arena, picture).unwrap().validate().is_ok());
    let Value::Map(mut value) = missing.value() else {
        unreachable!()
    };
    value.insert("version".into(), Value::Float(1.5));
    SetProperty::new(picture, BOARD, Value::Map(value))
        .apply(&mut arena)
        .unwrap();
    let before = bytes(&arena);
    assert!(Board::open(&arena, picture).is_err());
    assert!(bytes(&arena) == before);
}

#[test]
fn inactive_timeline_clip_and_off_canvas_crop_have_distinct_pixels_without_a_switch() {
    let (mut arena, picture) = scene();
    let layer = doc::layers(&arena, picture).last().unwrap().id;
    doc::rewrite(&arena, layer, "Ink", |pixels, _, _| {
        for pixel in pixels.as_chunks_mut::<4>().0 {
            pixel.copy_from_slice(&[0, 0, 0, 255]);
        }
    })
    .unwrap()
    .unwrap()
    .apply(&mut arena)
    .unwrap();
    setup::create_timeline(&arena, picture, 12, 24, &setup::Settings::named("Short"))
        .apply(&mut arena)
        .unwrap();
    let mut sequence = timeline(&arena, picture).unwrap().clone();
    let index = setup::track_of_layer(&sequence, layer).unwrap();
    sequence.tracks[index] = setup::layer_track("Short", layer, sequence.rate, 1);
    SetExtension::set(picture, sequence)
        .apply(&mut arena)
        .unwrap();
    let mut crop = setup::OutputFrame::filling([8, 4]);
    crop.overflow = Some(setup::Overflow {
        size: [32, 16],
        anchor: 0,
        offset: [-2, 0],
    });
    crop.apply(picture).apply(&mut arena).unwrap();
    let before = bytes(&arena);
    let mut board = Board::open(&arena, picture).unwrap();
    board.add(0, 1, 1, "Still visible".into()).unwrap();
    board.add(1, 1, 1, "Clipped".into()).unwrap();
    let draw = |i, max| board.frame(i, 0).unwrap().render(&arena, max).unwrap();
    let (ink, size) = draw(0, [64, 64]);
    assert_eq!(size, [8, 4]);
    assert_eq!(&ink[..8], &[255; 8]);
    assert_eq!(&ink[8..12], &[0, 0, 0, 255]);
    assert_eq!(draw(0, [4, 4]).1, [4, 2]);
    assert!(draw(1, [64, 64]).0.into_iter().all(|n| n == 255));
    assert!(before == bytes(&arena));
}
