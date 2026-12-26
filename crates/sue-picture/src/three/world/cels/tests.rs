use super::*;
use crate::three::{self, Placement, world};
use sue_core::{ReversibleTransaction, SueFile, UndoStack};
use sue_model::Animation;

fn scene() -> (Arena, EntityId, EntityId, EntityId) {
    let mut arena = Arena::new();
    let (mut edit, picture) = doc::create(&doc::NewPicture {
        width: 32,
        height: 24,
        paper: None,
        ..Default::default()
    })
    .unwrap();
    edit.apply(&mut arena).unwrap();
    let (mut edit, world) = world::create(&arena, picture, None).unwrap();
    edit.apply(&mut arena).unwrap();
    let (mut edit, plane) = world::add_plane(&arena, picture, world).unwrap();
    edit.apply(&mut arena).unwrap();
    (arena, picture, world, plane)
}

fn reopen(arena: &Arena) -> Arena {
    let mut file = SueFile::new();
    file.set_arena(arena);
    SueFile::from_bytes(&file.to_bytes())
        .unwrap()
        .arena(&sue_model::registry())
        .unwrap()
}

#[test]
fn conversion_keeps_the_actual_drawing_and_moves_its_placement_in_one_undo_step() {
    let (mut arena, picture, world, plane) = scene();
    let (mut wrap, outer) = doc::new_folder(&arena, picture, Some(plane), true);
    wrap.apply(&mut arena).unwrap();
    let ink = [170, 41, 13, 255];
    doc::rewrite(&arena, plane, "Ink", |bytes, _, _| {
        bytes[..4].copy_from_slice(&ink)
    })
    .unwrap()
    .unwrap()
    .apply(&mut arena)
    .unwrap();
    let at = Placement {
        position: [1., 2., -3.],
        turn: [45., 90., 15.],
        scale: 1.75,
    };
    world::place(&arena, world, plane, &at)
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    world::set_facing(&arena, world, true)
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    world::set_plane_facing(&arena, world, plane, Some(false))
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    let name = arena.get_by_id(plane).unwrap().name().to_owned();
    let count = arena.len();
    let original = arena.handle_of(plane);
    let (edit, folder, index) = convert(&arena, picture, world, plane).unwrap();
    let mut history = UndoStack::new();
    history.apply(&mut arena, edit).unwrap();
    assert_eq!(arena.len(), count + 1);
    assert_eq!(arena.handle_of(plane), original);
    let added = arena.handle_of(folder);
    assert!(added.is_some());
    let saved = reopen(&arena);
    for arena in [&arena, &saved] {
        assert_eq!(arena.relations().targets(folder, CAMERA), [world]);
        assert!(arena.relations().targets(plane, CAMERA).is_empty());
        assert_eq!(doc::folders_around(arena, plane), [folder, outer]);
        assert_eq!(anim::cels(arena, picture, folder), [plane]);
        assert_eq!(arena.get_by_id(folder).unwrap().name(), name);
        assert_eq!(arena.get_by_id(plane).unwrap().name(), "1");
        assert_eq!(Placement::of(arena.get_by_id(folder).unwrap()), at);
        assert!(Placement::of(arena.get_by_id(plane).unwrap()).is_identity());
        assert_eq!(world::plane_facing(arena, folder), Some(false));
        assert!(
            arena
                .get_by_id(plane)
                .unwrap()
                .property(PLANE_FACING)
                .is_none()
        );
        assert_eq!(
            &doc::raster(arena, plane).unwrap().bytes().unwrap()[..4],
            &ink
        );
        let sequence = anim::timeline(arena, picture).unwrap();
        assert_eq!(sequence.rate, Rate::new(24, 1));
        assert_eq!(anim::length(arena, picture), 24);
        assert_eq!(anim::track_of(sequence, folder), Some(index));
        assert!(setup::track_of_layer(sequence, world).is_some());
        assert_eq!(setup::track_of_layer(sequence, plane), None);
        assert_eq!(held(arena, picture, folder, 23), Some(plane));
        assert_eq!(held(arena, picture, folder, 24), None);
    }
    history.undo(&mut arena).unwrap();
    assert_eq!(arena.len(), count);
    assert!(anim::timeline(&arena, picture).is_none());
    assert_eq!(doc::folder_of(&arena, plane), Some(outer));
    assert_eq!(world::owner(&arena, plane), Some(world));
    assert_eq!(world::plane_facing(&arena, plane), Some(false));
    assert_eq!(arena.get_by_id(plane).unwrap().name(), name);
    assert_eq!(Placement::of(arena.get_by_id(plane).unwrap()), at);
    history.redo(&mut arena).unwrap();
    assert_eq!(arena.handle_of(folder), added);
    assert_eq!(arena.handle_of(plane), original);
    assert_eq!(held(&arena, picture, folder, 0), Some(plane));
}

#[test]
fn new_exposures_split_holds_and_skip_occupied_keys_blanks_and_stale_targets() {
    let (mut arena, picture, world, plane) = scene();
    let (mut edit, folder, track) = convert(&arena, picture, world, plane).unwrap();
    edit.apply(&mut arena).unwrap();
    let (mut edit, second, at) = new_cel(&arena, picture, world, folder, 0).unwrap();
    assert_eq!(at, 1);
    edit.apply(&mut arena).unwrap();
    let (mut edit, third, at) = new_cel(&arena, picture, world, folder, 8).unwrap();
    assert_eq!(at, 8);
    edit.apply(&mut arena).unwrap();
    let seq = anim::timeline(&arena, picture).unwrap();
    let gap = anim::assign(seq, track, 5, None, picture, 24);
    anim::set(picture, gap, "Blank").apply(&mut arena).unwrap();
    let saved = reopen(&arena);
    for (frame, cel) in [
        (0, Some(plane)),
        (4, Some(second)),
        (5, None),
        (7, None),
        (8, Some(third)),
    ] {
        assert_eq!(held(&saved, picture, folder, frame), cel);
        let view = anim::frame_view(&saved, picture, frame, None, None).unwrap();
        for id in [plane, second, third] {
            assert_eq!(view.hidden.contains(&id), Some(id) != cel);
        }
    }
    assert_eq!(step(&arena, picture, folder, 0, false), None);
    assert_eq!(step(&arena, picture, folder, 0, true), Some((second, 1)));
    assert_eq!(step(&arena, picture, folder, 4, true), Some((third, 8)));
    assert_eq!(step(&arena, picture, folder, 8, false), Some((second, 1)));
    assert_eq!(step(&arena, picture, folder, 8, true), None);
    let (mut edit, fill, at) = new_cel(&arena, picture, world, folder, 5).unwrap();
    assert_eq!(at, 5);
    edit.apply(&mut arena).unwrap();
    assert_eq!(held(&arena, picture, folder, 6), Some(fill));
    edit.revert(&mut arena).unwrap();
    assert_eq!(held(&arena, picture, folder, 6), None);
    // Even if a malformed file leaves a dangling assignment, do not
    // paint a layer outside the selected animation folder.
    doc::set_folder(&arena, second, None)
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    assert_eq!(held(&arena, picture, folder, 2), None);
    assert_eq!(step(&arena, picture, folder, 0, true), Some((third, 8)));
}

#[test]
fn existing_timing_and_other_curves_survive_moving_placement_to_the_folder() {
    let (mut arena, picture, world, plane) = scene();
    setup::create_timeline(&arena, picture, 12, 18, &setup::Settings::named("Walk"))
        .apply(&mut arena)
        .unwrap();
    let old = anim::timeline(&arena, picture).unwrap();
    let index = setup::track_of_layer(old, plane).unwrap();
    let trimmed = anim::editing::set_first_displayed(old, index, 3, 18, picture).unwrap();
    let trimmed = anim::editing::set_last_displayed(&trimmed, index, 12, 18, picture).unwrap();
    anim::set(picture, trimmed.clone(), "Trim")
        .apply(&mut arena)
        .unwrap();
    let time = Time::from_frames(9, trimmed.rate);
    let end = Placement {
        position: [2., -1., 4.],
        ..Default::default()
    };
    motion::key_placement(&arena, plane, time, &end, motion::Ease::Smooth)
        .apply(&mut arena)
        .unwrap();
    motion::key(
        &arena,
        plane,
        time,
        &[(motion::OPACITY, 0.5)],
        motion::Ease::Linear,
    )
    .apply(&mut arena)
    .unwrap();
    let mid = Time::from_frames(5, trimmed.rate);
    let before = motion::placement_at(&arena, plane, mid).unwrap();
    let (mut edit, folder, row) = convert(&arena, picture, world, plane).unwrap();
    assert_eq!(index, row);
    edit.apply(&mut arena).unwrap();
    let saved = reopen(&arena);
    let sequence = anim::timeline(&saved, picture).unwrap();
    assert_eq!(sequence.rate, trimmed.rate);
    assert_eq!(sequence.tracks.len(), trimmed.tracks.len());
    assert_eq!(anim::length(&saved, picture), 18);
    for frame in 0..18 {
        assert_eq!(
            held(&saved, picture, folder, frame),
            (3..=12).contains(&frame).then_some(plane)
        );
    }
    assert_eq!(motion::placement_at(&saved, folder, mid), Some(before));
    assert_eq!(motion::placement_at(&saved, folder, time), Some(end));
    let original = saved.get_by_id(plane).unwrap().ext::<Animation>().unwrap();
    assert!(original.channel(three::OBJECT_Z).is_none());
    assert_eq!(
        original.channel(motion::OPACITY).unwrap().sample(time),
        Some(0.5)
    );
    edit.revert(&mut arena).unwrap();
    assert_eq!(anim::timeline(&arena, picture), Some(&trimmed));
    assert_eq!(motion::placement_at(&arena, plane, mid), Some(before));
}

#[test]
fn protected_missing_and_full_tracks_never_fall_back_to_another_folder() {
    let (mut arena, picture, world, plane) = scene();
    let (mut add, object) = world::add_object(&arena, picture, world, 0).unwrap();
    add.apply(&mut arena).unwrap();
    assert!(!can_convert(&arena, picture, world, object));
    assert!(convert(&arena, EntityId::new(), world, plane).is_err());
    let mut lock = doc::set(plane, picture::LOCKED, true);
    lock.apply(&mut arena).unwrap();
    assert!(convert(&arena, picture, world, plane).is_err());
    lock.revert(&mut arena).unwrap();
    let (mut edit, folder, index) = convert(&arena, picture, world, plane).unwrap();
    edit.apply(&mut arena).unwrap();
    assert!(!can_convert(&arena, picture, world, plane));
    assert!(!can_convert(&arena, picture, world, folder));
    assert!(new_cel(&arena, picture, world, plane, 0).is_err());
    let seq = anim::timeline(&arena, picture).unwrap();
    let mut locked = seq.clone();
    locked.tracks[index].locked = true;
    let mut lock = anim::set(picture, locked, "Lock");
    lock.apply(&mut arena).unwrap();
    assert!(new_cel(&arena, picture, world, folder, 1).is_err());
    lock.revert(&mut arena).unwrap();
    let (mut edit, _, _) = new_cel(&arena, picture, world, folder, 23).unwrap();
    edit.apply(&mut arena).unwrap();
    assert!(new_cel(&arena, picture, world, folder, 23).is_err());
    let seq = anim::timeline(&arena, picture).unwrap();
    anim::set(picture, anim::without_track(seq, index), "Remove")
        .apply(&mut arena)
        .unwrap();
    assert_eq!(held(&arena, picture, folder, 0), None);
    assert!(new_cel(&arena, picture, world, folder, 0).is_err());
}
