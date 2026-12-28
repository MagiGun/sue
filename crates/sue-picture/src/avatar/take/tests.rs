use super::*;
use sue_core::{
    ComponentRegistry, ReversibleTransaction, UndoStack,
    codec::{Reader, Writer},
};

fn yaw(value: f32) -> Pose {
    Pose::default().with(Channel::HeadYaw, value)
}

fn page() -> (Arena, EntityId) {
    let mut arena = Arena::new();
    let (mut edit, id) = doc::create(&doc::NewPicture {
        width: 3,
        height: 2,
        paper: None,
        ..Default::default()
    })
    .unwrap();
    edit.apply(&mut arena).unwrap();
    (arena, id)
}

fn snapshot(arena: &Arena) -> Vec<u8> {
    let mut writer = Writer::new();
    arena.encode(&mut writer);
    writer.into_bytes()
}

fn animation(arena: &Arena, id: EntityId) -> &Animation {
    arena.get_by_id(id).unwrap().ext::<Animation>().unwrap()
}

fn save(arena: &mut Arena, id: EntityId, take: &Take) {
    let mut edit = take.edit(arena, id).unwrap().unwrap();
    edit.apply(arena).unwrap();
    assert_eq!(&Take::load(arena, id).unwrap(), take);
}

fn performance() -> Take {
    let mut take = Take::default();
    take.configure(13, 72).unwrap();
    take.put(2, yaw(-5.), Ease::Smooth).unwrap();
    take.put(13, yaw(12.).with(Channel::BlinkR, 0.77), Ease::Hold)
        .unwrap();
    take.put(72, yaw(8.).with(Channel::Accessory, -0.6), Ease::Linear)
        .unwrap();
    take
}

#[test]
fn ordered_edits_replace_one_pose_and_reject_destructive_moves_or_trims() {
    let mut take = Take::default();
    assert_eq!((take.fps(), take.frames()), (12, 72));
    assert!(take.is_empty());
    assert_eq!(take.sample(3.5), Pose::default());
    take.put(72, yaw(5.), Ease::Smooth).unwrap();
    take.put(3, yaw(-1.), Ease::Linear).unwrap();
    take.put(3, yaw(-7.), Ease::Hold).unwrap();
    assert_eq!(
        take.keys(),
        [(3, yaw(-7.), Ease::Hold), (72, yaw(5.), Ease::Smooth)]
    );
    let before = take.clone();
    for (fps, length) in [(0, 72), (61, 72), (1, 0), (1, 361), (24, 71)] {
        assert!(take.configure(fps, length).is_err());
    }
    for (from, to) in [(1, 2), (3, 72), (72, 72), (3, 0), (72, u32::MAX)] {
        assert!(take.shift(from, to).is_err());
    }
    assert!(take.put(0, yaw(1.), Ease::Hold).is_err());
    assert!(take.put(73, yaw(1.), Ease::Hold).is_err());
    assert!(!take.remove(0));
    assert_eq!(take, before);
    take.shift(72, 1).unwrap();
    take.configure(60, 3).unwrap();
    assert_eq!(take.key(1), Some((yaw(5.), Ease::Smooth)));
    assert_eq!(take.key(3), Some((yaw(-7.), Ease::Hold)));
    assert!(take.remove(3));
    assert!(!take.remove(3));
    take.configure(1, 1).unwrap();
    assert_eq!(take.sample(-5.25), yaw(5.));
}

#[test]
fn sparse_segments_wrap_in_both_directions_and_keep_exact_endpoints() {
    let mut take = Take::default();
    take.configure(12, 12).unwrap();
    take.put(3, yaw(0.), Ease::Linear).unwrap();
    take.put(7, yaw(16.), Ease::Hold).unwrap();
    take.put(9, yaw(-8.), Ease::Smooth).unwrap();
    for (frame, expected) in [
        (3., 0.),
        (3.5, 2.),
        (7., 16.),
        (8.999, 16.),
        (9., -8.),
        (10.5, -6.75),
        (12., -4.),
        (1.5, -1.25),
        (15., 0.),
        (-1.5, -6.75),
        (0., -4.),
    ] {
        assert_eq!(take.sample(frame), yaw(expected), "frame {frame}");
    }
    for invalid in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert_eq!(take.sample(invalid), take.sample(1.));
    }
    for huge in [f64::MAX, f64::MIN] {
        let pose = take.sample(huge);
        assert!(Channel::ALL.into_iter().all(|c| pose.get(c).is_finite()));
    }
    take.put(9, yaw(-8.), Ease::Hold).unwrap();
    assert_eq!(take.sample(2.99), yaw(-8.));
    assert_eq!(take.sample(3.), yaw(0.));
}

#[test]
fn canonical_beziers_match_fractional_sampling_and_track_the_virtual_end() {
    let (mut arena, id) = page();
    let mut take = Take::default();
    take.configure(12, 12).unwrap();
    take.put(1, yaw(0.), Ease::Smooth).unwrap();
    take.put(7, yaw(16.), Ease::Smooth).unwrap();
    save(&mut arena, id, &take);
    let curve = animation(&arena, id)
        .channel("paint.avatar.take.head_yaw")
        .unwrap();
    assert_eq!(curve.keys().len(), 2);
    assert_eq!(curve.keys()[0].time, Time::ZERO);
    let sampled = curve.sample(Time::from_seconds(0.125)).unwrap();
    assert!((sampled - 2.5).abs() < 1e-10);
    assert_eq!(sampled as f32, take.sample(2.5).get(Channel::HeadYaw));
    assert_eq!(
        curve.keys()[1].interpolation,
        Interpolation::Bezier {
            out: [1. / 6., 0.],
            incoming: [-1. / 6., 0.]
        }
    );
    take.configure(12, 18).unwrap();
    save(&mut arena, id, &take);
    let curve = animation(&arena, id)
        .channel("paint.avatar.take.head_yaw")
        .unwrap();
    assert_eq!(
        curve.keys()[1].interpolation,
        Interpolation::Bezier {
            out: [1. / 3., 0.],
            incoming: [-1. / 3., 0.]
        }
    );
}

#[test]
fn one_undo_step_round_trips_sparse_curves_and_preserves_unrelated_picture_animation() {
    let (mut arena, id) = page();
    let mut other = Animation::new();
    other.channel_mut("paint.avatar.takeoff").insert(Key {
        time: Time::SECOND,
        value: 19.25,
        interpolation: Interpolation::Bezier {
            out: [0.1, 3.],
            incoming: [-0.25, 4.],
        },
    });
    other.channel_mut("unrelated.empty");
    SetExtension::set(id, other.clone())
        .apply(&mut arena)
        .unwrap();
    let original = performance();
    let mut history = UndoStack::new();
    let change = original.edit(&arena, id).unwrap().unwrap();
    history.apply(&mut arena, change).unwrap();
    assert_eq!(history.depth(), 1);
    assert_eq!(Take::load(&arena, id).unwrap(), original);
    assert!(original.edit(&arena, id).unwrap().is_none());
    let tracks = animation(&arena, id);
    assert_eq!(tracks.channels().count(), Channel::ALL.len() + 2);
    for c in Channel::ALL {
        let curve = tracks.channel(&format!("{PREFIX}{}", c.id())).unwrap();
        assert_eq!(curve.keys().len(), 3);
        assert_eq!(curve.keys()[0].time, Time::from_frames(1, Rate::new(13, 1)));
    }
    let bytes = snapshot(&arena);
    let mut registry = ComponentRegistry::new();
    sue_model::register(&mut registry);
    let mut reopened = Arena::decode(&mut Reader::new(&bytes), &registry).unwrap();
    assert_eq!(Take::load(&reopened, id).unwrap(), original);
    let mut faster = original.clone();
    faster.configure(59, Take::MAX_FRAMES).unwrap();
    save(&mut reopened, id, &faster);
    let yaw = animation(&reopened, id)
        .channel("paint.avatar.take.head_yaw")
        .unwrap();
    assert_eq!(yaw.keys()[2].time, Time::from_frames(71, Rate::new(59, 1)));
    save(&mut reopened, id, &Take::default());
    assert_eq!(animation(&reopened, id), &other);
    assert!(reopened.get_by_id(id).unwrap().property(PROPERTY).is_none());

    history.undo(&mut arena).unwrap();
    assert_eq!(animation(&arena, id), &other);
    assert_eq!(Take::load(&arena, id).unwrap(), Take::default());
    history.redo(&mut arena).unwrap();
    assert_eq!(Take::load(&arena, id).unwrap(), original);
}

#[test]
fn empty_custom_timing_survives_the_last_key_and_picture_locks_are_respected() {
    let (mut arena, id) = page();
    let mut take = Take::default();
    assert!(take.edit(&arena, id).unwrap().is_none());
    take.configure(Take::MAX_FPS, Take::MAX_FRAMES).unwrap();
    save(&mut arena, id, &take);
    assert!(
        arena
            .get_by_id(id)
            .unwrap()
            .ext_named(Animation::NAME)
            .is_none()
    );
    take.put(360, yaw(30.), Ease::Hold).unwrap();
    save(&mut arena, id, &take);
    assert!(take.remove(360));
    save(&mut arena, id, &take);
    assert!(
        arena
            .get_by_id(id)
            .unwrap()
            .ext_named(Animation::NAME)
            .is_none()
    );
    doc::set(id, picture::LOCKED, true)
        .apply(&mut arena)
        .unwrap();
    assert!(Take::default().edit(&arena, id).is_err());
    assert_eq!(Take::load(&arena, id).unwrap(), take);
    let layer = doc::layers(&arena, id)[0].id;
    assert!(Take::load(&arena, layer).is_err());
}

fn refuses(arena: &Arena, id: EntityId) {
    let before = snapshot(arena);
    assert!(Take::load(arena, id).is_err());
    assert!(Take::default().edit(arena, id).is_err());
    assert_eq!(snapshot(arena), before);
}

#[test]
fn damaged_unknown_or_off_grid_data_cannot_be_rewritten() {
    let (mut arena, id) = page();
    save(&mut arena, id, &performance());
    let opaque = Arena::decode(
        &mut Reader::new(&snapshot(&arena)),
        &ComponentRegistry::new(),
    )
    .unwrap();
    refuses(&opaque, id);
    let original = animation(&arena, id).clone();
    let mut rejects = |damaged: Animation| {
        SetExtension::set(id, damaged).apply(&mut arena).unwrap();
        refuses(&arena, id);
    };
    let name = "paint.avatar.take.head_yaw";
    let first = original.channel(name).unwrap().keys()[0];
    let mut missing = original.clone();
    missing.remove_channel(name);
    rejects(missing);
    let mut future = original.clone();
    future.channel_mut("paint.avatar.take.future").insert(first);
    rejects(future);
    let mut partial = original.clone();
    partial.channel_mut(name).remove(first.time);
    rejects(partial);
    for key in [
        Key {
            value: f64::NAN,
            ..first
        },
        Key {
            value: 31.,
            ..first
        },
        Key {
            value: 0.1,
            ..first
        }, // Not exactly representable by Pose.
        Key {
            interpolation: Interpolation::Constant,
            ..first
        },
        Key {
            time: first.time + Time(1),
            ..first
        },
    ] {
        let mut damaged = original.clone();
        let curve = damaged.channel_mut(name);
        curve.remove(first.time);
        curve.insert(key);
        rejects(damaged);
    }
    // Even a synchronized change must be representable by the editor.
    let custom = Interpolation::Bezier {
        out: [0.01, 1.],
        incoming: [-0.1, 2.],
    };
    for (time, interpolation) in [
        (first.time, custom),
        (first.time + Time(1), first.interpolation),
        (Time(-1), first.interpolation),
        (Time(i64::MAX), first.interpolation),
    ] {
        let mut damaged = original.clone();
        for c in Channel::ALL {
            let curve = damaged.channel_mut(&format!("{PREFIX}{}", c.id()));
            let key = curve.remove(first.time).unwrap();
            curve.insert(Key {
                time,
                interpolation,
                ..key
            });
        }
        rejects(damaged);
    }
    SetExtension::set(id, original).apply(&mut arena).unwrap();
    SetProperty::remove(id, PROPERTY).apply(&mut arena).unwrap();
    refuses(&arena, id);
    for fields in [
        vec![2, 13, 72],
        vec![1, 0, 72],
        vec![1, 61, 72],
        vec![1, 13, 71],
        vec![1, 13, 72, 15],
    ] {
        let data = Value::List(fields.into_iter().map(Value::Int).collect());
        SetProperty::new(id, PROPERTY, data)
            .apply(&mut arena)
            .unwrap();
        refuses(&arena, id);
    }
}
