use super::*;
use crate::{
    anim::{
        editing::{Selection, range},
        motion, setup,
    },
    doc,
};
use sue_core::{Rate, ReversibleTransaction, SueFile};

fn at(frame: i64) -> Time {
    Time::from_frames(frame, Rate::new(60, 1))
}

fn scene() -> (Arena, EntityId, EntityId, EntityId) {
    let mut arena = Arena::new();
    let (mut add, page) = doc::create(&doc::NewPicture {
        width: 40,
        height: 32,
        ..Default::default()
    })
    .unwrap();
    add.apply(&mut arena).unwrap();
    let flat = doc::layers(&arena, page).last().unwrap().id;
    let cube = Entity::empty("Cube", sue_model::class::MODEL).with_ext(three::shape(0));
    let (mut add, layer) = three::new_layer(&arena, page, None, "Cube", cube).unwrap();
    add.apply(&mut arena).unwrap();
    setup::create_timeline(&arena, page, 60, 24, &setup::Settings::named("Lighting"))
        .apply(&mut arena)
        .unwrap();
    (arena, page, layer, flat)
}

#[test]
fn lighting_does_not_move_a_camera_or_replace_the_still_and_round_trips() {
    let (mut arena, page, id, _) = scene();
    let still = View3D::of(arena.get_by_id(id).unwrap());
    let pixels = doc::raster(&arena, id).unwrap().clone();
    assert_eq!(view_at(&arena, id, at(2)), Some(still));
    assert!(animated_view(&arena, id, at(2)).is_none());
    let target = View3D {
        yaw: 88.,
        pitch: -80.,
        shadows: !still.shadows,
        follow_light: !still.follow_light,
        light: 125.,
        light_height: -44.,
        intensity: 0.25,
        ambient: 0.75,
        fog: 0.75,
        fog_height: 0.25,
        ..still
    };
    let mut gesture = key(&arena, id, at(8), &target, Ease::Linear).unwrap();
    gesture.apply(&mut arena).unwrap();
    assert!(active(arena.get_by_id(id).unwrap()));
    assert_eq!(motion::key_times(&arena, id), [at(0), at(8)]);
    assert_eq!(view_at(&arena, id, at(0)), Some(still));
    assert_eq!(motion::camera_at(&arena, id, at(4)), None);
    let mid = view_at(&arena, id, at(4)).unwrap();
    assert!((mid.intensity - (still.intensity + 0.25) / 2.).abs() < 0.0001);
    assert_eq!(mid.fog, 0.375);
    assert_eq!(view_at(&arena, id, at(8)), Some(apply(target, still)));
    assert_eq!(View3D::of(arena.get_by_id(id).unwrap()), still);
    assert!(doc::raster(&arena, id).unwrap().bytes() == pixels.bytes());
    assert_eq!(
        anim::frame_view(&arena, page, 4, None, Some(false))
            .unwrap()
            .view_3d(id),
        Some(mid)
    );

    let mut file = SueFile::new();
    file.set_arena(&arena);
    let loaded = SueFile::from_bytes(&file.to_bytes())
        .unwrap()
        .arena(&sue_model::registry())
        .unwrap();
    assert_eq!(view_at(&loaded, id, at(4)), Some(mid));
    gesture.revert(&mut arena).unwrap();
    assert!(animated_view(&arena, id, at(4)).is_none());
    gesture.apply(&mut arena).unwrap();
    let mut off = motion::enable_keyframes(id, false);
    off.apply(&mut arena).unwrap();
    assert!(!active(arena.get_by_id(id).unwrap()));
    assert!(keyed(arena.get_by_id(id).unwrap()));
    assert_eq!(view_at(&arena, id, at(4)), Some(still));
    off.revert(&mut arena).unwrap();
    assert_eq!(view_at(&arena, id, at(4)), Some(mid));
}

#[test]
fn the_first_light_key_cannot_resume_a_paused_lens() {
    let (mut arena, _, id, _) = scene();
    let still = View3D::of(arena.get_by_id(id).unwrap());
    let lens = View3D { yaw: 75., ..still };
    motion::key_camera(&arena, id, at(8), &lens, Ease::Linear)
        .apply(&mut arena)
        .unwrap();
    let mut off = motion::enable_keyframes(id, false);
    off.apply(&mut arena).unwrap();
    let revision = arena.revision();
    assert!(!keyed(arena.get_by_id(id).unwrap()));
    assert!(key(&arena, id, at(4), &still, Ease::Linear).is_err());
    assert!(key_with_camera(&arena, id, at(4), &still, Ease::Linear, Some(Ease::Smooth)).is_err());
    assert_eq!(arena.revision(), revision);
    assert_eq!(view_at(&arena, id, at(8)), Some(still));
    off.revert(&mut arena).unwrap();
    key(&arena, id, at(4), &still, Ease::Linear)
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    assert_eq!(view_at(&arena, id, at(8)), Some(lens));
}

#[test]
fn a_held_copy_and_layered_poster_use_the_same_interpolated_light() {
    let (mut arena, page, layer, _) = scene();
    let still = View3D::of(arena.get_by_id(layer).unwrap());
    let night = View3D {
        light: -40.,
        intensity: 0.05,
        ambient: 0.,
        fog: 0.25,
        ..still
    };
    key(&arena, layer, at(8), &night, Ease::Linear)
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    let sample = view_at(&arena, layer, at(4)).unwrap();
    let expected = three::buffers_at(&arena, layer, &sample, [40, 32], None)
        .and_then(|buffers| three::draw(&buffers, &sample))
        .unwrap();
    let mut pixels = vec![0; 40 * 32 * 4];
    anim::frame_view(&arena, page, 4, None, Some(false))
        .unwrap()
        .poster_planes(&arena, page, layer, &mut pixels, None)
        .unwrap();
    assert!(expected.bytes().unwrap() == pixels);
    let mut copy = arena.get_by_id(layer).unwrap().clone();
    motion::cel::freeze(&arena, layer, at(4), at(12))(&mut copy).unwrap();
    assert_eq!(View3D::of(&copy), sample);
    assert!(!keyed(&copy));
    assert!(keyed(arena.get_by_id(layer).unwrap()));
    assert_eq!(View3D::of(arena.get_by_id(layer).unwrap()), still);
}

#[test]
fn reset_remove_and_outgoing_mode_are_independent_of_a_coincident_lens() {
    let (mut arena, _, id, _) = scene();
    let still = View3D::of(arena.get_by_id(id).unwrap());
    let first = View3D {
        light: 170.,
        intensity: 0.5,
        ..still
    };
    let last = View3D {
        light: -170.,
        intensity: 1.75,
        yaw: 75.,
        ..still
    };
    key(&arena, id, at(0), &first, Ease::Linear)
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    key_with_camera(&arena, id, at(8), &last, Ease::Smooth, Some(Ease::Linear))
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    let lens = motion::camera_at(&arena, id, at(4)).unwrap();
    let mid = view_at(&arena, id, at(4)).unwrap();
    assert_eq!(mid.light.abs(), 180.);
    assert_eq!(mid.yaw, lens.yaw);
    assert_eq!(mid.intensity, 1.125);
    set_ease(&arena, id, at(0), Ease::Hold)
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    key(&arena, id, at(0), &first, Ease::Smooth)
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    assert_eq!(view_at(&arena, id, at(4)), Some(apply(first, lens)));
    assert_eq!(
        ease_at(arena.get_by_id(id).unwrap(), at(0)),
        Some(Ease::Hold)
    );
    let mut restore = reset(&arena, id, at(8), Ease::Linear).unwrap();
    restore.apply(&mut arena).unwrap();
    assert_eq!(
        view_at(&arena, id, at(8)),
        Some(View3D { yaw: 75., ..still })
    );
    assert_eq!(
        ease_at(arena.get_by_id(id).unwrap(), at(8)),
        Some(Ease::Smooth)
    );
    restore.revert(&mut arena).unwrap();
    assert_eq!(view_at(&arena, id, at(8)), Some(last));
    let mut remove_last = remove(&arena, id, at(8)).unwrap();
    remove_last.apply(&mut arena).unwrap();
    assert!(remove(&arena, id, at(8)).is_err());
    assert_eq!(motion::camera_at(&arena, id, at(4)), Some(lens));
    assert_eq!(view_at(&arena, id, at(8)).unwrap().light, 170.);
    let mut remove_first = remove(&arena, id, at(0)).unwrap();
    remove_first.apply(&mut arena).unwrap();
    assert!(!active(arena.get_by_id(id).unwrap()));
    assert_eq!(view_at(&arena, id, at(4)), Some(lens));
    remove_first.revert(&mut arena).unwrap();
    remove_last.revert(&mut arena).unwrap();
    assert_eq!(view_at(&arena, id, at(8)), Some(last));
}

#[test]
fn guarded_values_tracks_selection_and_graph_overshoot() {
    let (mut arena, page, id, raster) = scene();
    let target = View3D {
        fog: 0.45,
        ..View3D::default()
    };
    let put = |arena: &Arena, id, time| key(arena, id, time, &target, Ease::Linear);
    for bad in [at(-1), at(24), Time::from_frames(1, Rate::new(120, 1))] {
        assert!(put(&arena, id, bad).is_err());
    }
    assert!(put(&arena, raster, at(0)).is_err());
    for bad in [f32::NAN, -0.01, 1.5] {
        assert!(
            key(
                &arena,
                id,
                at(0),
                &View3D {
                    ambient: bad,
                    ..target
                },
                Ease::Smooth
            )
            .is_err()
        );
    }
    for lock in [page, id, three::model_of(&arena, id).unwrap()] {
        let mut edit = doc::set(lock, picture::LOCKED, true);
        edit.apply(&mut arena).unwrap();
        assert!(put(&arena, id, at(0)).is_err());
        edit.revert(&mut arena).unwrap();
    }
    let seq = anim::timeline(&arena, page).unwrap();
    let row = setup::track_of_layer(seq, id).unwrap();
    let flat = setup::track_of_layer(seq, raster).unwrap();
    let mut locked = seq.clone();
    locked.tracks[row].locked = true;
    let mut lock = anim::set(page, locked, "Lock");
    lock.apply(&mut arena).unwrap();
    assert!(put(&arena, id, at(0)).is_err());
    lock.revert(&mut arena).unwrap();

    put(&arena, id, at(6)).unwrap().apply(&mut arena).unwrap();
    let selection = Selection::dragged(vec![row], 0, 6);
    let wrong = Selection::dragged(vec![flat], 0, 6);
    let copied = range::copy(&arena, page, &selection).unwrap();
    assert!(!copied.is_empty());
    assert!(range::change(&arena, page, &wrong, range::Operation::Paste(0, &copied)).is_err());
    range::change(&arena, page, &selection, range::Operation::Move(10))
        .unwrap()
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    assert_eq!(motion::key_times(&arena, id), [at(10), at(16)]);
    assert_eq!(view_at(&arena, id, at(16)).unwrap().fog, 0.45);
    motion::key(
        &arena,
        id,
        at(16),
        &[
            (three::AMBIENT, -12.),
            (three::INTENSITY, 45.),
            (three::FOG_HEIGHT, 2.),
        ],
        Ease::Linear,
    )
    .apply(&mut arena)
    .unwrap();
    let shown = view_at(&arena, id, at(16)).unwrap();
    assert_eq!(
        (shown.ambient, shown.intensity, shown.fog_height),
        (0., 2., 1.)
    );
}
