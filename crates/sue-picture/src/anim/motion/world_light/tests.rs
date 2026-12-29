use super::*;
use crate::anim::{
    editing::{Selection, range},
    motion, setup,
};
use crate::{doc, three::View3D};
use sue_core::{Rate, ReversibleTransaction, SueFile};

fn time(frame: i64) -> Time {
    Time::from_frames(frame, Rate::new(12, 1))
}

fn scene() -> (Arena, EntityId, EntityId, EntityId) {
    let mut arena = Arena::new();
    let (mut make, page) = doc::create(&doc::NewPicture {
        width: 40,
        height: 32,
        ..Default::default()
    })
    .unwrap();
    make.apply(&mut arena).unwrap();
    let (mut make, camera) = world::create(&arena, page, None).unwrap();
    make.apply(&mut arena).unwrap();
    let (mut make, plane) = world::add_plane(&arena, page, camera).unwrap();
    make.apply(&mut arena).unwrap();
    setup::create_timeline(&arena, page, 12, 24, &setup::Settings::named("Shot"))
        .apply(&mut arena)
        .unwrap();
    (arena, page, camera, plane)
}

#[test]
fn keying_preserves_lens_and_unwraps_azimuth_with_undo_and_round_trip() {
    let (mut arena, page, camera, plane) = scene();
    let base = Light {
        enabled: true,
        angle: 170.,
        opacity: 0.25,
        follow: 0.,
        ..Default::default()
    };
    let end = Light {
        angle: -170.,
        intensity: 1.5,
        opacity: 0.75,
        softness: 0.5,
        tint: [0.5, 0.75, 1.],
        follow: 1.,
        ..base
    };
    lighting::set(&arena, camera, &base)
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    lighting::set_casts(&arena, plane, true)
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    lighting::set_receives(&arena, plane, false)
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    let lens = View3D {
        yaw: 50.,
        ..world::home()
    };
    motion::key_camera(&arena, camera, time(8), &lens, Ease::Linear)
        .apply(&mut arena)
        .unwrap();
    let saved = motion::camera_at(&arena, camera, time(4));
    let mut gesture = key(&arena, camera, time(8), &end, Ease::Linear).unwrap();
    gesture.apply(&mut arena).unwrap();
    assert_eq!(motion::camera_at(&arena, camera, time(4)), saved);
    assert_eq!(at(&arena, camera, time(0)), Some(base));
    assert_eq!(at(&arena, camera, time(8)), Some(end));
    let middle = at(&arena, camera, time(4)).unwrap();
    assert_eq!(middle.angle.abs(), 180.);
    assert_eq!(middle.opacity, 0.5);
    assert_eq!(middle.follow, 0.5);
    assert_eq!(middle.tint, [0.25, 0.375, 0.5]);
    assert_eq!(middle.azimuth(50.), -155.);
    assert_eq!(middle.strength(), 0.375);
    let frame = anim::frame_view(&arena, page, 4, None, Some(false)).unwrap();
    assert_eq!(frame.world_light(camera), Some(middle));
    assert_eq!(frame.view_3d(camera), saved);
    assert_eq!(Light::of(arena.get_by_id(camera).unwrap()), base);
    assert!(lighting::set(&arena, camera, &end).is_err());
    let mut file = SueFile::new();
    file.set_arena(&arena);
    let reopened = SueFile::from_bytes(&file.to_bytes())
        .unwrap()
        .arena(&sue_model::registry())
        .unwrap();
    assert_eq!(at(&reopened, camera, time(4)), Some(middle));
    assert!(lighting::casts(&reopened, plane));
    assert!(!lighting::receives(&reopened, plane));
    gesture.revert(&mut arena).unwrap();
    assert!(!keyed(arena.get_by_id(camera).unwrap()));
    assert_eq!(at(&arena, camera, time(4)), Some(base));
    gesture.apply(&mut arena).unwrap();
    assert_eq!(at(&arena, camera, time(4)), Some(middle));
    assert_eq!(
        ease_at(arena.get_by_id(camera).unwrap(), time(0)),
        Some(Ease::Linear)
    );
    set_ease(&arena, camera, time(0), Ease::Smooth)
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    assert_eq!(
        ease_at(arena.get_by_id(camera).unwrap(), time(0)),
        Some(Ease::Smooth)
    );
    remove(&arena, camera, time(8))
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    remove(&arena, camera, time(0))
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    assert!(!keyed(arena.get_by_id(camera).unwrap()));
    assert_eq!(at(&arena, camera, time(4)), Some(base));
    assert_eq!(motion::camera_at(&arena, camera, time(4)), saved);
}

#[test]
fn disabled_and_paused_keys_leave_static_lighting_and_other_tracks_alone() {
    let (mut arena, page, camera, _) = scene();
    let end = Light {
        enabled: true,
        angle: -45.,
        ..Default::default()
    };
    key(&arena, camera, time(8), &end, Ease::Linear)
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    let mut off = lighting::set_enabled(&arena, camera, false).unwrap();
    off.apply(&mut arena).unwrap();
    let middle = at(&arena, camera, time(4)).unwrap();
    assert!(!middle.enabled);
    assert_eq!(middle.angle, 0.);
    assert_eq!(middle.strength(), 0.);
    assert_eq!(
        anim::frame_view(&arena, page, 4, None, Some(false))
            .unwrap()
            .world_light(camera),
        None
    );
    off.revert(&mut arena).unwrap();
    let mut pause = motion::enable_keyframes(camera, false);
    pause.apply(&mut arena).unwrap();
    assert!(keyed(arena.get_by_id(camera).unwrap()));
    assert!(!active(arena.get_by_id(camera).unwrap()));
    assert_eq!(at(&arena, camera, time(4)).unwrap().angle, 45.);
    assert!(key(&arena, camera, time(4), &end, Ease::Linear).is_err());
    assert!(lighting::set(&arena, camera, &end).is_err());
    pause.revert(&mut arena).unwrap();
    reset(&arena, camera, time(8), Ease::Smooth)
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    assert_eq!(
        at(&arena, camera, time(8)),
        Some(Light {
            enabled: true,
            ..Default::default()
        })
    );
}

#[test]
fn camera_only_ranges_reject_wrong_layers_invalid_controls_and_locked_edits() {
    let (mut arena, page, camera, plane) = scene();
    let valid = Light {
        enabled: true,
        ..Default::default()
    };
    let put = |arena: &Arena, target, t| key(arena, target, t, &valid, Ease::Linear);
    assert!(put(&arena, plane, time(0)).is_err());
    assert!(lighting::set(&arena, plane, &valid).is_err());
    assert!(lighting::set_casts(&arena, camera, true).is_err());
    for t in [time(-1), time(24), Time::from_frames(1, Rate::new(24, 1))] {
        assert!(put(&arena, camera, t).is_err());
    }
    for bad in [
        Light {
            tint: [0., f32::NAN, 1.],
            ..valid
        },
        Light {
            angle: f32::INFINITY,
            ..valid
        },
        Light {
            elevation: 90.,
            ..valid
        },
        Light {
            intensity: 2.1,
            ..valid
        },
        Light {
            follow: -0.1,
            ..valid
        },
        Light {
            opacity: 1.5,
            ..valid
        },
    ] {
        assert!(!bad.valid());
        assert!(lighting::set(&arena, camera, &bad).is_err());
        assert!(key(&arena, camera, time(2), &bad, Ease::Linear).is_err());
    }
    for target in [camera, page, plane] {
        let mut lock = doc::set(target, picture::LOCKED, true);
        lock.apply(&mut arena).unwrap();
        assert!(!lighting::member_editable(&arena, plane));
        assert!(lighting::set_receives(&arena, plane, false).is_err());
        if target != plane {
            assert!(put(&arena, camera, time(0)).is_err());
            assert!(lighting::set_enabled(&arena, camera, true).is_err());
        }
        lock.revert(&mut arena).unwrap();
    }
    put(&arena, camera, time(6))
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    let sequence = anim::timeline(&arena, page).unwrap();
    let row = setup::track_of_layer(sequence, camera).unwrap();
    let wrong = setup::track_of_layer(sequence, plane).unwrap();
    let mut locked = sequence.clone();
    locked.tracks[row].locked = true;
    let mut lock = anim::set(page, locked, "Lock");
    lock.apply(&mut arena).unwrap();
    assert!(put(&arena, camera, time(0)).is_err());
    lock.revert(&mut arena).unwrap();
    let selection = Selection::dragged(vec![row], 0, 6);
    let copied = range::copy(&arena, page, &selection).unwrap();
    assert!(!copied.is_empty());
    let wrong = Selection::dragged(vec![wrong], 0, 6);
    assert!(range::change(&arena, page, &wrong, range::Operation::Paste(0, &copied)).is_err());
    range::change(&arena, page, &selection, range::Operation::Move(10))
        .unwrap()
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    assert_eq!(motion::key_times(&arena, camera), [time(10), time(16)]);
}
