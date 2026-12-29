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
    let (size, mut render) = board.full_renderer(&arena).unwrap();
    assert_eq!(size, [8, 4]);
    for index in [1, 0, 1] {
        let tile = render(board.frame(index, 0).unwrap()).unwrap();
        assert_eq!(tile.bytes().unwrap(), draw(index, [64, 64]).0);
    }
    assert!(before == bytes(&arena));
}

#[test]
fn shared_frames_have_one_position_and_timing_round_trips_without_touching_old_panels() {
    let (mut arena, picture) = scene();
    let mut board = Board::open(&arena, picture).unwrap();
    for start in [0, 5, 10] {
        board.add(0, start, start + 4, "Cut".into()).unwrap();
    }
    let Value::Map(old) = board.value() else {
        unreachable!()
    };
    assert_eq!(old["version"], Value::Int(1));
    let Value::List(panels) = &old["panels"] else {
        unreachable!()
    };
    let Value::Map(panel) = &panels[0] else {
        unreachable!()
    };
    assert_eq!(panel.len(), 6);
    board
        .edit(&arena, None)
        .unwrap()
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    let mut board = Board::open(&arena, picture).unwrap();
    assert!(board.edit(&arena, None).unwrap().is_none());
    board.panels[1].overlap = 2;
    board.panels[1].sound_in = -2;
    board.panels[1].sound_out = 1;
    board.panels[2].transition = Transition::Wipe;
    board.panels[2].overlap = 1;
    assert_eq!(
        (
            board.max_overlap(0),
            board.max_overlap(1),
            board.max_overlap(2)
        ),
        (0, 3, 2)
    );
    assert_eq!((board.start(1), board.start(2), board.frames()), (3, 7, 12));
    for frame in 0..board.frames() {
        let (panel, local) = board.at(frame).unwrap();
        assert_eq!(board.start(panel) + local, frame);
    }
    assert_eq!(board.at(12), None);
    assert_eq!(board.frame(0, 3), board.frame(1, 0));
    assert_eq!(board.frame(0, 4), board.frame(1, 1));
    let edit = board.edit(&arena, None).unwrap().unwrap();
    undo_redo(&mut arena, edit);
    let mut file = SueFile::new();
    file.set_arena(&arena);
    let loaded = SueFile::from_bytes(&file.to_bytes())
        .unwrap()
        .arena(&sue_model::registry())
        .unwrap();
    let saved = Board::open(&loaded, picture).unwrap();
    assert_eq!(saved.panels, board.panels);
    assert!(saved.edit(&loaded, None).unwrap().is_none());
    for (index, overlap, sound_in, sound_out) in [
        (0, 1, 0, 0),
        (1, 4, 0, 0),
        (1, 0, 5, -1),
        (1, 0, i32::MIN, 0),
        (2, u32::MAX, 0, 0),
    ] {
        let mut bad = saved.clone();
        let panel = &mut bad.panels[index];
        panel.overlap = overlap;
        panel.sound_in = sound_in;
        panel.sound_out = sound_out;
        assert!(bad.validate().is_err());
        assert!(bad.edit(&loaded, None).is_err());
    }
    let Value::Map(valid) = saved.value() else {
        unreachable!()
    };
    assert_eq!(valid["version"], Value::Int(2));
    let mut newer = valid.clone();
    newer.insert("future".into(), Value::Bool(true));
    SetProperty::new(picture, BOARD, Value::Map(newer))
        .apply(&mut arena)
        .unwrap();
    assert!(Board::open(&arena, picture).is_err());
    for (key, value) in [
        ("future", Value::Int(1)),
        ("transition", Value::Text("future".into())),
        ("sound_in", Value::Int(i64::MAX)),
        ("overlap", Value::Int(-1)),
    ] {
        let mut data = valid.clone();
        let Some(Value::List(panels)) = data.get_mut("panels") else {
            unreachable!()
        };
        let Value::Map(panel) = &mut panels[1] else {
            unreachable!()
        };
        panel.insert(key.into(), value);
        SetProperty::new(picture, BOARD, Value::Map(data))
            .apply(&mut arena)
            .unwrap();
        assert!(Board::open(&arena, picture).is_err());
    }
}

#[test]
fn a_tiny_crop_cannot_bypass_the_working_canvas_limit() {
    let (mut arena, picture) = scene();
    for key in [sue_model::picture::WIDTH, sue_model::picture::HEIGHT] {
        SetProperty::new(picture, key, 8192_i64)
            .apply(&mut arena)
            .unwrap();
    }
    let mut crop = setup::OutputFrame::filling([8, 4]);
    crop.overflow = Some(setup::Overflow {
        size: [8192, 8192],
        anchor: 0,
        offset: [0, 0],
    });
    crop.apply(picture).apply(&mut arena).unwrap();
    let board = Board::open(&arena, picture).unwrap();
    assert!(board.full_renderer(&arena).is_none());
}

#[test]
fn full_render_keeps_mask_coordinates_across_a_strip_boundary() {
    let mut arena = Arena::new();
    let (mut create, picture) = doc::create(&doc::NewPicture {
        width: 1024,
        height: 1027,
        ..Default::default()
    })
    .unwrap();
    create.apply(&mut arena).unwrap();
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
    // A 4 MiB strip ends just before row 1024. This mask changes both
    // above and below the boundary, and differs from the first rows.
    let (mut mask, _) = doc::new_mask(&arena, layer, |x, y| {
        if y == 1023 || (y == 1024 && x > 0) || y == 1026 {
            1.0
        } else {
            0.0
        }
    })
    .unwrap();
    mask.apply(&mut arena).unwrap();
    setup::create_timeline(&arena, picture, 12, 24, &setup::Settings::named("Shot"))
        .apply(&mut arena)
        .unwrap();
    let mut board = Board::open(&arena, picture).unwrap();
    board.add(0, 0, 0, "Masked".into()).unwrap();
    let (_, mut render) = board.full_renderer(&arena).unwrap();
    let tile = render(board.frame(0, 0).unwrap()).unwrap();
    let pixels = tile.bytes().unwrap();
    let row = |y: usize| (pixels[y * 4096], pixels[y * 4096 + 4]);
    assert_eq!(row(1022), (255, 255));
    assert_eq!(row(1023), (0, 0));
    assert_eq!(row(1024), (255, 0));
    assert_eq!(row(1025), (255, 255));
    assert_eq!(row(1026), (0, 0));
}

#[test]
fn preview_and_full_render_the_same_dissolve_and_wipe_on_seek() {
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
    let mut sequence = timeline(&arena, picture).unwrap().clone();
    let index = setup::track_of_layer(&sequence, layer).unwrap();
    sequence.tracks[index] = setup::layer_track("Ink", layer, sequence.rate, 1);
    SetExtension::set(picture, sequence)
        .apply(&mut arena)
        .unwrap();
    let mut board = Board::open(&arena, picture).unwrap();
    board.add(0, 0, 0, "Black".into()).unwrap();
    board.add(0, 1, 1, "White".into()).unwrap();
    board.panels[1].overlap = 1;
    for (transition, left, right) in [(Transition::Dissolve, 128, 128), (Transition::Wipe, 255, 0)]
    {
        board.panels[1].transition = transition;
        let (_, mut render) = board.full_renderer(&arena).unwrap();
        for (panel, local) in [(1, 0), (1, 1), (0, 0), (0, 11)] {
            let frame = board.frame(panel, local).unwrap();
            let tile = render(frame).unwrap();
            let pixels = tile.bytes().unwrap();
            assert_eq!(pixels, frame.render(&arena, [32, 16]).unwrap().0);
            if frame.blend.is_some() {
                assert_eq!((pixels[0], pixels[31 * 4]), (left, right));
            }
        }
    }
}
