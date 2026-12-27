use super::*;
use crate::anim::motion::{self, Ease, camera_at, graph};
use crate::doc;
use crate::three::{self, world};
use sue_core::{Rate, ReversibleTransaction, SueFile, Time};
use sue_model::Animation;

fn scene() -> (Arena, EntityId, EntityId, EntityId) {
    let mut arena = Arena::new();
    let (mut create, picture) = doc::create(&doc::NewPicture {
        width: 32,
        height: 24,
        ..Default::default()
    })
    .unwrap();
    create.apply(&mut arena).unwrap();
    let layer = doc::layers(&arena, picture).last().unwrap().id;
    let (mut add, camera) = world::create(&arena, picture, Some(layer)).unwrap();
    add.apply(&mut arena).unwrap();
    setup::create_timeline(&arena, picture, 24, 48, &setup::Settings::named("Cut"))
        .apply(&mut arena)
        .unwrap();
    (arena, picture, camera, layer)
}

fn at(frame: i64) -> Time {
    Time::from_frames(frame, Rate::FPS_24)
}

fn view() -> View3D {
    View3D {
        yaw: 426.,
        pitch: -31.,
        pan: [2., -3.],
        distance: 6.,
        fov: 72.,
        manga: 0.45,
        travel: -8.,
        ..world::home()
    }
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
fn named_views_survive_reopen_and_undo_without_capturing_the_look() {
    let (mut arena, _, camera, _) = scene();
    let source = View3D {
        fast: true,
        shrink: 3,
        light: 15.,
        shadows: true,
        ..view()
    };
    remember(&arena, camera, "  港  ", &source)
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    remember(&arena, camera, "End", &world::home())
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    let mut arena = reopen(&arena);
    let saved = list(&arena, camera).unwrap();
    assert_eq!(saved[0].name, "港");
    let base = View3D {
        style: 1,
        fog: 0.7,
        ..world::home()
    };
    assert_eq!(
        saved[0].view(base),
        View3D {
            style: 1,
            fog: 0.7,
            ..view()
        }
    );
    assert!(rename(&arena, camera, 1, "港").is_err());
    let mut rename_edit = rename(&arena, camera, 0, "Start").unwrap();
    rename_edit.apply(&mut arena).unwrap();
    let mut replace_edit = replace(&arena, camera, 0, &world::home()).unwrap();
    replace_edit.apply(&mut arena).unwrap();
    let renamed = list(&arena, camera).unwrap();
    assert_eq!(renamed[0].name, "Start");
    assert_eq!(renamed[0].view(base), base);
    let mut remove = delete(&arena, camera, 0).unwrap();
    remove.apply(&mut arena).unwrap();
    assert_eq!(list(&arena, camera).unwrap(), saved[1..]);
    remove.revert(&mut arena).unwrap();
    replace_edit.revert(&mut arena).unwrap();
    rename_edit.revert(&mut arena).unwrap();
    assert_eq!(list(&arena, camera).unwrap(), saved);
    assert_eq!(View3D::of(arena.get_by_id(camera).unwrap()), world::home());
    assert!(motion::key_times(&arena, camera).is_empty());
}

#[test]
fn invalid_and_unknown_view_data_cannot_overwrite_saved_views() {
    let (mut arena, _, camera, layer) = scene();
    assert!(remember(&arena, layer, "First", &view()).is_err());
    for name in ["  ", "Two\nlines", &"x".repeat(MAX_NAME + 1)] {
        assert!(remember(&arena, camera, name, &view()).is_err());
    }
    for bad in [
        View3D {
            travel: 501.,
            ..view()
        },
        View3D {
            yaw: f32::NAN,
            ..view()
        },
    ] {
        assert!(remember(&arena, camera, "First", &bad).is_err());
        assert!(cut(&arena, camera, at(2), &bad).is_err());
    }
    let full: Vec<_> = (0..MAX_SHOTS)
        .map(|i| {
            Shot {
                name: i.to_string(),
                fields: capture(&view()).unwrap(),
            }
            .encode()
        })
        .collect();
    SetProperty::new(camera, SHOTS, Value::List(full.clone()))
        .apply(&mut arena)
        .unwrap();
    assert_eq!(list(&arena, camera).unwrap().len(), MAX_SHOTS);
    assert!(remember(&arena, camera, "Extra", &view()).is_err());
    assert!(delete(&arena, camera, MAX_SHOTS).is_err());
    let mut damaged = full;
    let Value::Map(map) = &mut damaged[1] else {
        unreachable!()
    };
    map.insert(three::TRAVEL.into(), Value::Float(f64::INFINITY));
    SetProperty::new(camera, SHOTS, Value::List(damaged))
        .apply(&mut arena)
        .unwrap();
    assert!(list(&arena, camera).is_err());
    assert!(delete(&arena, camera, 0).is_err());
    assert!(replace(&arena, camera, 0, &view()).is_err());
}

#[test]
fn cuts_preserve_camera_motion_before_and_other_channels_throughout() {
    let (mut arena, _, camera, other) = scene();
    for id in [camera, other] {
        for (frame, x) in [(1, 2.), (18, 60.)] {
            motion::key(
                &arena,
                id,
                at(frame),
                &[(motion::POSITION_X, x), (motion::OPACITY, 0.8)],
                Ease::Smooth,
            )
            .apply(&mut arena)
            .unwrap();
        }
    }
    for (frame, yaw, ease) in [
        (0, 3., Ease::Linear),
        (4, 19., Ease::Smooth),
        (16, 80., Ease::Smooth),
        (24, 30., Ease::Linear),
    ] {
        let camera_view = View3D {
            yaw,
            travel: yaw / 4.,
            ..world::home()
        };
        motion::key_camera(&arena, camera, at(frame), &camera_view, ease)
            .apply(&mut arena)
            .unwrap();
    }
    let drag = graph::Drag::Handle {
        start: at(4),
        side: graph::Side::Out,
        offset: [0.09, 32.],
    };
    graph::edit(&arena, camera, three::YAW, drag)
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    let animation = |a: &Arena, id| a.get_by_id(id).unwrap().ext::<Animation>().unwrap().clone();
    let old = animation(&arena, camera);
    let other_before = animation(&arena, other);
    let before: Vec<_> = (0..25)
        .map(|i| camera_at(&arena, camera, at(i)).unwrap())
        .collect();
    let mut edit = cut(&arena, camera, at(10), &view()).unwrap();
    edit.apply(&mut arena).unwrap();
    assert_eq!(key_times(&arena, camera), [0, 4, 9, 10, 16, 24].map(at));
    for i in 0..25 {
        let expected = if (10..16).contains(&i) {
            view()
        } else {
            before[i as usize]
        };
        assert_eq!(
            camera_at(&arena, camera, at(i)),
            Some(expected),
            "frame {i}"
        );
    }
    let after = animation(&arena, camera);
    for name in [motion::POSITION_X, motion::OPACITY] {
        assert_eq!(after.channel(name), old.channel(name));
    }
    assert_eq!(animation(&arena, other), other_before);
    let mut reopened = reopen(&arena);
    assert_eq!(camera_at(&reopened, camera, at(9)), Some(before[9]));
    assert!(graph::manual(
        reopened.get_by_id(camera).unwrap(),
        three::YAW,
        at(4)
    ));
    // A later camera edit must keep the cut's hold and the split handles.
    motion::key_camera(&reopened, camera, at(10), &world::home(), Ease::Smooth)
        .apply(&mut reopened)
        .unwrap();
    assert_eq!(camera_at(&reopened, camera, at(8)), Some(before[8]));
    assert_eq!(camera_at(&reopened, camera, at(11)), Some(world::home()));
    edit.revert(&mut arena).unwrap();
    assert_eq!(animation(&arena, camera), old);
    edit.apply(&mut arena).unwrap();
    assert_eq!(animation(&arena, camera), after);
}

#[test]
fn first_repeated_and_adjacent_cuts_hold_without_duplicate_keys() {
    let (mut arena, _, camera, _) = scene();
    for (frame, yaw) in [(8, 42.), (8, 43.), (9, 55.)] {
        let shot = View3D { yaw, ..view() };
        cut(&arena, camera, at(frame), &shot)
            .unwrap()
            .apply(&mut arena)
            .unwrap();
    }
    assert_eq!(key_times(&arena, camera), [0, 8, 9].map(at));
    assert_eq!(camera_at(&arena, camera, at(7)), Some(world::home()));
    assert_eq!(camera_at(&arena, camera, at(8)).unwrap().yaw, 43.);
    assert_eq!(camera_at(&arena, camera, at(10)).unwrap().yaw, 55.);
    cut(&arena, camera, at(0), &view())
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    assert_eq!(camera_at(&arena, camera, at(0)), Some(view()));
    let animation = arena.get_by_id(camera).unwrap().ext::<Animation>().unwrap();
    for name in CAMERA_CHANNELS {
        assert_eq!(animation.channel(name).unwrap().keys().len(), 3);
    }
}

#[test]
fn a_cut_replacing_one_axis_preserves_a_linear_move_and_sparse_keys() {
    let (mut arena, _, camera, _) = scene();
    for (frame, name, value) in [
        (0, three::YAW, 10.),
        (10, three::YAW, 50.),
        (12, three::TRAVEL, -6.),
    ] {
        motion::key(&arena, camera, at(frame), &[(name, value)], Ease::Linear)
            .apply(&mut arena)
            .unwrap();
    }
    cut(&arena, camera, at(10), &view())
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    assert_eq!(key_times(&arena, camera), [0, 9, 10, 12].map(at));
    for i in 0..10 {
        let before = camera_at(&arena, camera, at(i)).unwrap();
        assert_eq!(before.yaw, 10. + 4. * i as f32);
        assert_eq!(before.travel, -6.);
    }
    assert_eq!(camera_at(&arena, camera, at(10)), Some(view()));
    assert_eq!(camera_at(&arena, camera, at(11)), Some(view()));
    assert_eq!(camera_at(&arena, camera, at(12)).unwrap().travel, -6.);
}

#[test]
fn locks_invalid_times_and_disabled_motion_are_respected() {
    let (mut arena, picture, camera, _) = scene();
    for time in [at(-1), at(48), Time::from_seconds(0.001)] {
        assert!(cut(&arena, camera, time, &view()).is_err());
    }
    let mut lock = SetProperty::new(camera, picture::LOCKED, true);
    lock.apply(&mut arena).unwrap();
    assert!(remember(&arena, camera, "A", &view()).is_err());
    assert!(cut(&arena, camera, at(1), &view()).is_err());
    lock.revert(&mut arena).unwrap();
    let mut sequence = anim::timeline(&arena, picture).unwrap().clone();
    let row = setup::track_of_layer(&sequence, camera).unwrap();
    sequence.tracks[row].locked = true;
    let mut lock = anim::set(picture, sequence, "Lock row");
    lock.apply(&mut arena).unwrap();
    assert!(remember(&arena, camera, "A", &view()).is_err());
    assert!(cut(&arena, camera, at(1), &view()).is_err());
    lock.revert(&mut arena).unwrap();
    motion::key(
        &arena,
        camera,
        at(1),
        &[(motion::POSITION_X, 1.)],
        Ease::Linear,
    )
    .apply(&mut arena)
    .unwrap();
    motion::enable_keyframes(camera, false)
        .apply(&mut arena)
        .unwrap();
    assert!(cut(&arena, camera, at(1), &view()).is_err());
    assert!(key_times(&arena, camera).is_empty());
}
