use super::*;
use crate::anim::editing::{self, Selection, range};
use crate::anim::{self, motion, setup, timeline};
use crate::doc;
use sue_core::{Rate, ReversibleTransaction, SueFile, UndoStack};

fn at(frame: i64) -> Time {
    Time::from_frames(frame, Rate::new(12, 1))
}

fn scene() -> (Arena, EntityId, EntityId, EntityId, EntityId) {
    let mut arena = Arena::new();
    let (mut create, picture) = doc::create(&doc::NewPicture {
        width: 32,
        height: 32,
        ..Default::default()
    })
    .unwrap();
    create.apply(&mut arena).unwrap();
    let flat = doc::layers(&arena, picture).last().unwrap().id;
    let (mut create, camera) = world::create(&arena, picture, None).unwrap();
    create.apply(&mut arena).unwrap();
    let (mut create, plane) = world::add_plane(&arena, picture, camera).unwrap();
    create.apply(&mut arena).unwrap();
    setup::create_timeline(&arena, picture, 12, 24, &setup::Settings::named("Scene"))
        .apply(&mut arena)
        .unwrap();
    (arena, picture, camera, plane, flat)
}

#[test]
fn a_gesture_anchors_the_saved_placement_and_round_trips_unwrapped_angles() {
    let (mut arena, picture, camera, plane, _) = scene();
    let base = Placement {
        position: [-1., 2., 3.],
        turn: [179., -179., 0.],
        scale: 2.,
    };
    world::place(&arena, camera, plane, &base)
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    let end = Placement {
        position: [3., -4., 1.],
        turn: [181., 179., -720.],
        scale: 0.5,
    };
    let middle = Placement {
        position: [1., -1., 2.],
        turn: [180., 0., -360.],
        scale: 1.25,
    };
    let before = arena.get_by_id(plane).unwrap().clone();
    let mut history = UndoStack::new();
    let gesture = key_placement(&arena, plane, at(8), &end, Ease::Linear);
    history.apply(&mut arena, gesture).unwrap();
    assert_eq!(motion::key_times(&arena, plane), [at(0), at(8)]);
    assert_eq!(placement_at(&arena, plane, at(0)), Some(base));
    assert_eq!(placement_at(&arena, plane, at(4)), Some(middle));
    assert_eq!(placement_at(&arena, plane, at(10)), Some(end));
    assert_eq!(Placement::of(arena.get_by_id(plane).unwrap()), base);
    assert_eq!(
        motion::copy_keys(&arena, plane, Rate::new(12, 1), 0, 9).len(),
        14
    );
    let view =
        |arena: &Arena, frame| anim::frame_view(arena, picture, frame, None, Some(false)).unwrap();
    let mut preview = view(&arena, 4);
    assert_ne!(preview, view(&arena, 5));
    assert_eq!(preview.world_placements, [(plane, middle)]);
    assert!(preview.views_3d.is_empty() && preview.moves.is_empty());
    preview.world_place = Some((plane, end));
    assert_eq!(preview.world_placement(plane), Some(end));
    assert_eq!(preview.world_placement(camera), None);
    assert_eq!(view(&arena, 4).world_placement(plane), Some(middle));
    history.undo(&mut arena).unwrap();
    assert_eq!(arena.get_by_id(plane).unwrap(), &before);
    history.redo(&mut arena).unwrap();
    let mut file = SueFile::new();
    file.set_arena(&arena);
    let loaded = SueFile::from_bytes(&file.to_bytes())
        .unwrap()
        .arena(&sue_model::registry())
        .unwrap();
    assert_eq!(view(&loaded, 4), view(&arena, 4));
    assert_eq!(placement_at(&loaded, plane, at(4)), Some(middle));
}

#[test]
fn add_key_on_a_model_records_only_placement_and_preserves_holds() {
    let (mut arena, picture, camera, _, _) = scene();
    let (mut add, layer) = world::add_object(&arena, picture, camera, 0).unwrap();
    add.apply(&mut arena).unwrap();
    let model = three::model_of(&arena, layer).unwrap();
    let original = arena.get_by_id(model).unwrap().clone();
    let mut pose = motion::Pose::still([32, 32]);
    pose.position = [8., -9.];
    motion::key_pose(&arena, layer, at(0), &pose, Ease::Linear)
        .apply(&mut arena)
        .unwrap();
    assert_eq!(
        motion::copy_keys(&arena, layer, Rate::new(12, 1), 0, 1).len(),
        7
    );
    let base = Placement::of(arena.get_by_id(layer).unwrap());
    let end = Placement {
        position: [2., 3., 4.],
        ..base
    };
    key_placement(&arena, layer, at(8), &end, Ease::Smooth)
        .apply(&mut arena)
        .unwrap();
    let seen = placement_at(&arena, layer, at(4)).unwrap();
    assert_ne!(seen, base);
    assert_ne!(seen, end);
    motion::key_pose(&arena, layer, at(4), &pose, Ease::Hold)
        .apply(&mut arena)
        .unwrap();
    assert_eq!(placement_at(&arena, layer, at(7)), Some(seen));
    let changed = Placement { scale: 1.5, ..seen };
    key_placement(&arena, layer, at(4), &changed, Ease::Smooth)
        .apply(&mut arena)
        .unwrap();
    assert_eq!(placement_at(&arena, layer, at(7)), Some(changed));
    assert_eq!(motion::camera_at(&arena, layer, at(4)), None);
    assert_eq!(arena.get_by_id(model).unwrap(), &original);
    motion::key_transform(&arena, layer, at(3), &pose, Ease::Linear)
        .apply(&mut arena)
        .unwrap();
    let view = three::View3D {
        travel: 2.,
        ..world::home()
    };
    motion::key_camera(&arena, camera, at(8), &view, Ease::Linear)
        .apply(&mut arena)
        .unwrap();
    assert_eq!(motion::camera_at(&arena, camera, at(8)), Some(view));
    assert_eq!(placement_at(&arena, camera, at(8)), None);
    assert_eq!(motion::pose(&arena, layer, at(3), [32, 32]), Some(pose));
    assert_eq!(placement_at(&arena, layer, at(7)), Some(changed));
    assert!(!placement_keyed(&arena, camera));
}

#[test]
fn placement_keys_follow_range_moves_and_inserted_frames_and_reject_wrong_rows() {
    use range::Operation;
    let (mut arena, picture, camera, plane, flat) = scene();
    let end = Placement {
        position: [1., 2., 3.],
        ..Placement::default()
    };
    key_placement(&arena, plane, at(6), &end, Ease::Linear)
        .apply(&mut arena)
        .unwrap();
    let sequence = timeline(&arena, picture).unwrap();
    let row = setup::track_of_layer(sequence, plane).unwrap();
    let selected = Selection::dragged(vec![row], 0, 6);
    let frames = range::copy(&arena, picture, &selected).unwrap();
    assert!(!frames.is_empty());
    for invalid in [camera, flat] {
        let wrong = setup::track_of_layer(sequence, invalid).unwrap();
        let wrong = Selection::dragged(vec![wrong], 0, 6);
        assert!(range::change(&arena, picture, &wrong, Operation::Paste(0, &frames)).is_err());
        assert!(key_placement(&arena, invalid, at(0), &end, Ease::Smooth).is_empty());
    }
    range::change(&arena, picture, &selected, Operation::Move(8))
        .unwrap()
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    assert_eq!(motion::key_times(&arena, plane), [at(8), at(14)]);
    editing::insert_frames(&arena, picture, 9, 2, Some(&[row]))
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    assert_eq!(motion::key_times(&arena, plane), [at(8), at(16)]);
    assert_eq!(placement_at(&arena, plane, at(16)), Some(end));
    let mut detached = world::detach(&arena, camera, plane).unwrap();
    detached.apply(&mut arena).unwrap();
    assert!(!placement_keyed(&arena, plane));
    assert_eq!(placement_at(&arena, plane, at(16)), None);
    detached.revert(&mut arena).unwrap();
    let mut off = motion::enable_keyframes(plane, false);
    off.apply(&mut arena).unwrap();
    assert!(placement_keyed(&arena, plane));
    assert_eq!(placement_at(&arena, plane, at(16)), None);
    off.revert(&mut arena).unwrap();
    assert_eq!(placement_at(&arena, plane, at(16)), Some(end));
}

#[test]
fn adding_a_member_and_its_track_is_one_undo_step_and_a_cel_obeys_its_folder() {
    let (mut arena, picture, camera, _, _) = scene();
    let before = timeline(&arena, picture).unwrap().clone();
    let mut history = UndoStack::new();
    let (add, plane) = world::add_plane(&arena, picture, camera).unwrap();
    let edit = setup::with_layer_track(&arena, picture, plane, add);
    history.apply(&mut arena, edit).unwrap();
    let after = timeline(&arena, picture).unwrap().clone();
    let row = setup::track_of_layer(&after, plane).unwrap();
    assert_eq!(
        after.tracks[row].name,
        arena.get_by_id(plane).unwrap().name()
    );
    assert_eq!(after.tracks[row].clips()[0].duration, at(24));
    history.undo(&mut arena).unwrap();
    assert_eq!(timeline(&arena, picture), Some(&before));
    assert!(arena.get_by_id(plane).is_err());
    history.redo(&mut arena).unwrap();
    assert_eq!(timeline(&arena, picture), Some(&after));
    key_placement(&arena, plane, at(0), &Placement::default(), Ease::Hold)
        .apply(&mut arena)
        .unwrap();
    let (mut add, folder, row) = anim::add_folder(&arena, picture, None);
    add.apply(&mut arena).unwrap();
    anim::set_folder(&arena, plane, Some(folder))
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    let assigned = anim::assign(
        timeline(&arena, picture).unwrap(),
        row,
        3,
        Some(plane),
        picture,
        24,
    );
    anim::set(picture, assigned, "Expose")
        .apply(&mut arena)
        .unwrap();
    let before = anim::frame_view(&arena, picture, 2, None, None).unwrap();
    assert!(before.hidden.contains(&plane));
    assert_eq!(before.world_placement(plane), None);
    let current = anim::frame_view(&arena, picture, 3, None, None).unwrap();
    assert!(!current.hidden.contains(&plane));
    assert_eq!(current.world_placement(plane), Some(Placement::default()));
}

#[test]
fn converting_to_a_cel_folder_transfers_only_placement_and_its_manual_handles() {
    for other in [false, true] {
        let (mut arena, picture, _, plane, _) = scene();
        let end = Placement {
            position: [2., 3., 4.],
            ..Placement::default()
        };
        key_placement(&arena, plane, at(8), &end, Ease::Smooth)
            .apply(&mut arena)
            .unwrap();
        if other {
            motion::key(
                &arena,
                plane,
                at(3),
                &[(motion::OPACITY, 0.5)],
                Ease::Linear,
            )
            .apply(&mut arena)
            .unwrap();
        }
        graph::edit(
            &arena,
            plane,
            three::OBJECT_X,
            graph::Drag::Handle {
                start: at(0),
                side: graph::Side::Out,
                offset: [0.1, 1.],
            },
        )
        .unwrap()
        .apply(&mut arena)
        .unwrap();
        let changed = Placement {
            position: [1., 0., 0.],
            ..Placement::default()
        };
        key_placement(&arena, plane, at(0), &changed, Ease::Linear)
            .apply(&mut arena)
            .unwrap();
        motion::enable_keyframes(plane, false)
            .apply(&mut arena)
            .unwrap();
        let before = arena.get_by_id(plane).unwrap().clone();
        assert!(graph::manual(&before, three::OBJECT_X, at(0)));
        let (add, folder, _) = anim::add_folder(&arena, picture, None);
        let mut edit = add.then(move_placement_keys(&arena, plane, folder));
        edit.apply(&mut arena).unwrap();
        let source = arena.get_by_id(plane).unwrap();
        let target = arena.get_by_id(folder).unwrap();
        assert!(!graph::manual(source, three::OBJECT_X, at(0)));
        assert!(graph::manual(target, three::OBJECT_X, at(0)));
        assert_eq!(target.property(KEYFRAMES), before.property(KEYFRAMES));
        assert_eq!(source.property(KEYFRAMES).is_some(), other);
        let original = before.ext::<Animation>().unwrap();
        let cels = target.ext::<Animation>().unwrap();
        let art = source.ext::<Animation>().unwrap();
        assert_eq!(
            art.channel(motion::OPACITY),
            original.channel(motion::OPACITY)
        );
        assert_eq!(cels.channel(motion::OPACITY), None);
        for name in PLACEMENT_VALUES {
            assert_eq!(cels.channel(name), original.channel(name));
            assert_eq!(art.channel(name), None);
        }
        edit.revert(&mut arena).unwrap();
        assert_eq!(arena.get_by_id(plane).unwrap(), &before);
    }
}

#[test]
fn missing_fields_keep_their_base_and_a_bad_sample_cannot_invalidate_the_placement() {
    let (mut arena, _, camera, plane, _) = scene();
    let base = Placement {
        turn: [13., 15., 17.],
        ..Placement::default()
    };
    world::place(&arena, camera, plane, &base)
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    for invalid in [
        Placement { scale: 0., ..base },
        Placement {
            turn: [f32::NAN; 3],
            ..base
        },
    ] {
        assert!(key_placement(&arena, plane, at(2), &invalid, Ease::Linear).is_empty());
    }
    motion::key(
        &arena,
        plane,
        at(0),
        &[
            (three::OBJECT_X, 4.),
            (three::OBJECT_YAW, f64::MAX),
            (three::OBJECT_SCALE, -3.),
        ],
        Ease::Smooth,
    )
    .apply(&mut arena)
    .unwrap();
    assert_eq!(
        placement_at(&arena, plane, at(3)),
        Some(Placement {
            position: [4., 0., 0.],
            scale: *Placement::SCALES.start(),
            ..base
        })
    );
}
