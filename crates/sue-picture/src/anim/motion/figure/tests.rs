use super::*;
use crate::anim::motion;
use crate::composite::FrameView;
use crate::three::world;
use crate::{doc, model3d};
use sue_core::{Rate, ReversibleTransaction, SueFile, UndoStack};

fn rate() -> Rate {
    Rate::new(12, 1)
}

fn at(frame: i64) -> Time {
    Time::from_frames(frame, rate())
}

fn scene() -> (Arena, EntityId) {
    let mut arena = Arena::new();
    let (mut create, picture) = doc::create(&doc::NewPicture {
        width: 16,
        height: 16,
        paper: None,
        ..Default::default()
    })
    .unwrap();
    create.apply(&mut arena).unwrap();
    (arena, picture)
}

fn actor_layer(arena: &mut Arena, picture: EntityId, model: Entity) -> EntityId {
    let (mut edit, layer) = three::new_layer(arena, picture, None, "Actor", model).unwrap();
    edit.apply(arena).unwrap();
    layer
}

fn pose(value: &Sample, angle: f32, x: f32) -> Sample {
    let mut out = value.clone();
    out.pose.0[0][2] = angle;
    out.place.turn[1] = -angle;
    out.place.position[0] = x;
    out
}

#[test]
fn a_whole_motion_takes_the_place_of_the_keys_it_covers_in_one_step() {
    let (mut arena, picture) = scene();
    let layer = actor_layer(&mut arena, picture, model::new_model("Body"));
    let base = current(&arena, layer, at(0)).unwrap();
    for (frame, angle) in [(0, 5.), (4, 90.), (12, 40.)] {
        key(
            &arena,
            layer,
            at(frame),
            &pose(&base, angle, 0.),
            Ease::Smooth,
        )
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    }
    let before = arena.get_by_id(layer).unwrap().clone();
    let motion: Vec<_> = (2..=8)
        .map(|frame| (at(frame), pose(&base, frame as f32 * 60., 1.)))
        .collect();
    let mut history = UndoStack::new();
    let edit = key_all(&arena, layer, &motion).unwrap();
    history.apply(&mut arena, edit).unwrap();
    for (frame, angle) in [
        (0, 5.),
        (2, 120.),
        (3, 180.),
        (4, -120.),
        (8, 120.),
        (12, 40.),
    ] {
        let now = sample(&arena, layer, at(frame)).unwrap();
        let off = (now.pose.0[0][2] - angle).rem_euclid(360.);
        assert!(off.min(360. - off) < 1e-3, "{frame}: {:?}", now.pose.0[0]);
    }
    // What stands still has a key at either end only.
    let animation = arena.get_by_id(layer).unwrap().ext::<Animation>().unwrap();
    let keys = |tail: &str| {
        let (_, curve) = animation
            .channels()
            .find(|(name, _)| name.ends_with(tail))
            .unwrap();
        curve.keys().len()
    };
    assert_eq!((keys("body.position.x"), keys("body.joint.0.z")), (4, 9));
    history.undo(&mut arena).unwrap();
    assert_eq!(*arena.get_by_id(layer).unwrap(), before);
    // Times have to go up, and a pose has to fit.
    assert!(key_all(&arena, layer, &[]).is_none());
    assert!(key_all(&arena, layer, &[motion[1].clone(), motion[0].clone()]).is_none());
    let mut short = motion;
    short[1].1.pose.0.pop();
    assert!(key_all(&arena, layer, &short).is_none());
}

/// The first of the files in `SUE_FBX_SAMPLE`, put on a figure whole.
#[test]
#[ignore = "needs a motion file"]
fn a_real_motion_goes_on_the_timeline_in_moments() {
    let files = std::env::var("SUE_FBX_SAMPLE").unwrap();
    let bytes = std::fs::read(files.split(';').next().unwrap()).unwrap();
    let start = sue_core::clock::Instant::now();
    let clip = model::bvh::open(&bytes).unwrap();
    let read = start.elapsed();
    let (mut arena, picture) = scene();
    let layer = actor_layer(&mut arena, picture, model::new_model("Body"));
    let base = current(&arena, layer, at(0)).unwrap();
    let body = model::Body::default();
    let motion: Vec<_> = (0..clip.frame_count())
        .map(|frame| {
            let mut now = base.clone();
            now.pose = clip.sample(frame, &base.pose, &body, false).unwrap();
            (at(frame as i64), now)
        })
        .collect();
    let posed = start.elapsed();
    let mut edit = key_all(&arena, layer, &motion).unwrap();
    edit.apply(&mut arena).unwrap();
    let put = start.elapsed();
    for frame in (0..motion.len()).step_by(7) {
        sample(&arena, layer, at(frame as i64)).unwrap();
    }
    println!(
        "{} frames, {} of its joints: read {read:?}, posed {:?}, put {:?}, {} looked at {:?}",
        motion.len(),
        clip.mapped_joints(),
        posed - read,
        put - posed,
        motion.len().div_ceil(7),
        start.elapsed() - put
    );
}

#[test]
fn figure_keys_unwrap_both_turns_out_of_order_and_preserve_other_motion() {
    let (mut arena, picture) = scene();
    let layer = actor_layer(&mut arena, picture, model::new_model("Body"));
    let base = current(&arena, layer, at(0)).unwrap();
    assert_eq!(base.pose.0.len(), model::JOINTS.len());
    let model = actor(&arena, layer).unwrap().clone();
    motion::key(
        &arena,
        layer,
        at(3),
        &[(motion::OPACITY, 0.25)],
        Ease::Linear,
    )
    .apply(&mut arena)
    .unwrap();
    assert!(!keyed(&arena, layer));
    let before = arena.get_by_id(layer).unwrap().clone();
    let mut history = UndoStack::new();
    let a = pose(&base, 179.0, 1.0);
    let mut b = pose(&base, -179.0, 5.0);
    b.place.scale = 3.0;
    let c = pose(&base, -145.0, 9.0);
    for (index, value, ease) in [
        (12, &c, Ease::Smooth),
        (0, &a, Ease::Linear),
        (8, &b, Ease::Hold),
    ] {
        let edit = key(&arena, layer, at(index), value, ease).unwrap();
        history.apply(&mut arena, edit).unwrap();
    }
    let saved = arena.get_by_id(layer).unwrap().clone();
    assert!(keyed(&arena, layer));
    assert_eq!(sample(&arena, layer, at(0)), Some(a.clone()));
    let middle = sample(&arena, layer, at(4)).unwrap();
    assert_eq!(middle.pose.0[0][2].abs(), 180.0);
    assert_eq!(middle.place.turn[1].abs(), 180.0);
    assert_eq!(middle.place.position[0], 3.0);
    assert_eq!(middle.place.scale, 2.0);
    assert_eq!(sample(&arena, layer, at(11)), Some(b.clone()));
    assert_eq!(sample(&arena, layer, at(20)), Some(c));
    assert_eq!(actor(&arena, layer), Some(&model));
    let opacity = |entity: &Entity| {
        entity
            .ext::<Animation>()
            .unwrap()
            .channel(motion::OPACITY)
            .cloned()
    };
    assert_eq!(opacity(&before), opacity(&saved));
    for _ in 0..3 {
        history.undo(&mut arena).unwrap();
    }
    assert_eq!(arena.get_by_id(layer).unwrap(), &before);
    for _ in 0..3 {
        history.redo(&mut arena).unwrap();
    }
    assert_eq!(arena.get_by_id(layer).unwrap(), &saved);
    let mut file = SueFile::new();
    file.set_arena(&arena);
    let loaded = SueFile::from_bytes(&file.to_bytes())
        .unwrap()
        .arena(&sue_model::registry())
        .unwrap();
    assert_eq!(sample(&loaded, layer, at(4)), Some(middle));
    motion::enable_keyframes(layer, false)
        .apply(&mut arena)
        .unwrap();
    assert!(!keyed(&arena, layer));
    assert_eq!(current(&arena, layer, at(4)), Some(base));
}

#[test]
fn figure_keys_retime_copy_and_remove_with_ordinary_animation_edits() {
    let (mut arena, picture) = scene();
    let layer = actor_layer(&mut arena, picture, model::new_of("Hand", Kind::Hand));
    let target = actor_layer(&mut arena, picture, model::new_of("Right", Kind::Hand));
    let head = actor_layer(&mut arena, picture, model::new_of("Head", Kind::Head));
    let base = current(&arena, layer, at(0)).unwrap();
    let a = pose(&base, -179.0, 0.0);
    let b = pose(&base, 179.0, 8.0);
    for (frame, value) in [(0, &a), (8, &b)] {
        key(&arena, layer, at(frame), value, Ease::Smooth)
            .unwrap()
            .apply(&mut arena)
            .unwrap();
    }
    let keys = motion::copy_keys(&arena, layer, rate(), 0, 9);
    assert_eq!(keys.len(), 2 * (model::HAND.len() * 3 + 7));
    assert!(motion::paste_keys(&arena, head, rate(), 2, &keys).is_none());
    assert!(motion::paste_keys(&arena, picture, rate(), 2, &keys).is_none());
    motion::paste_keys(&arena, target, rate(), 2, &keys)
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    let middle = sample(&arena, target, at(6)).unwrap();
    assert!((middle.place.position[0] - 4.0).abs() < 0.001);
    assert!((middle.pose.0[0][2].abs() - 180.0).abs() < 0.001);
    motion::move_key(&arena, target, at(10), at(14))
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    assert_eq!(motion::key_times(&arena, target), [at(2), at(14)]);
    motion::set_ease(&arena, target, &[at(2)], Ease::Hold)
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    assert_eq!(sample(&arena, target, at(13)), Some(a));
    motion::delete_key(&arena, target, at(2), None)
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    assert_eq!(sample(&arena, target, at(2)), Some(b.clone()));
    model::set_model(
        &arena,
        target,
        Kind::Hand,
        model::Build::Male,
        model::Side::Right,
        "Mirror",
    )
    .unwrap()
    .apply(&mut arena)
    .unwrap();
    assert_eq!(current(&arena, target, at(2)), Some(b.clone()));
    let mut change = model::set_model(
        &arena,
        target,
        Kind::Head,
        model::Build::Male,
        model::Side::Right,
        "Head",
    )
    .unwrap();
    change.apply(&mut arena).unwrap();
    assert!(!keyed(&arena, target));
    assert!(motion::copy_keys(&arena, target, rate(), 0, 15).is_empty());
    assert_eq!(
        current(&arena, target, at(2)).unwrap().pose.0.len(),
        model::HEAD_JOINTS.len()
    );
    change.revert(&mut arena).unwrap();
    assert_eq!(sample(&arena, target, at(2)), Some(b));
    motion::delete_all_keys(&arena, target)
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    assert!(!keyed(&arena, target));
}

#[test]
fn figure_keys_keep_hidden_actors_separate_from_world_placement_and_preview() {
    let (mut arena, picture) = scene();
    let layer = actor_layer(&mut arena, picture, model::new_of("Head", Kind::Head));
    let (mut add, camera) = world::create(&arena, picture, None).unwrap();
    add.apply(&mut arena).unwrap();
    world::attach(&arena, picture, camera, layer)
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    let base = current(&arena, layer, at(0)).unwrap();
    assert_eq!(base.pose.0.len(), model::HEAD_JOINTS.len());
    let body = pose(&base, 34.0, 1.25);
    let member = Placement {
        position: [2.0, 0., 0.],
        ..Default::default()
    };
    motion::key_placement(&arena, layer, at(0), &member, Ease::Hold)
        .apply(&mut arena)
        .unwrap();
    // Keying just the member should never start a pose track. The
    // general Add Keyframe command deliberately records both (below).
    motion::key_placement(&arena, layer, at(4), &member, Ease::Linear)
        .apply(&mut arena)
        .unwrap();
    assert!(!keyed(&arena, layer));
    key(&arena, layer, at(3), &body, Ease::Hold)
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    let mut frame = FrameView::default().hiding([layer]);
    let _ = motion::collect_poses(
        &arena,
        crate::anim::index::layers(&arena, picture),
        at(3),
        [16, 16],
        Some(&mut frame),
        Default::default(),
    );
    assert_eq!(frame.figures.len(), 1);
    assert_eq!(frame.figure(layer), Some(&body));
    assert_eq!(frame.figure(camera), None);
    assert_eq!(motion::placement_at(&arena, layer, at(3)), Some(member));
    frame.figures.push((layer, base.clone()));
    assert_eq!(frame.figure(layer), Some(&base));
    assert_eq!(current(&arena, layer, at(3)), Some(body));
}

#[test]
fn figure_keys_match_imported_skeletons_across_look_changes_and_reject_invalid_values() {
    let (mut arena, picture) = scene();
    let rig = |name: &str| {
        let text = String::from_utf8(model3d::sample::many_bones_gltf(3)).unwrap();
        model3d::import(
            text.replace("Bone 3", name).into_bytes(),
            "Actor",
            "gltf",
            &|_| None,
        )
        .unwrap()
    };
    let layer = actor_layer(&mut arena, picture, rig("Wrist"));
    let other = actor_layer(&mut arena, picture, rig("Knee"));
    let mut value = current(&arena, layer, at(0)).unwrap();
    assert_eq!(value.pose.0.len(), 3);
    value.pose.0[2][0] = 25.0;
    key(&arena, layer, at(3), &value, Ease::Linear)
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    let id = model::of_layer(&arena, layer).unwrap();
    doc::set(id, model3d::COLORS, false)
        .apply(&mut arena)
        .unwrap();
    assert_eq!(sample(&arena, layer, at(3)), Some(value.clone()));
    let keys = motion::copy_keys(&arena, layer, rate(), 3, 4);
    assert!(motion::paste_keys(&arena, other, rate(), 0, &keys).is_none());
    let mut bad = value.clone();
    bad.place.scale = 0.0;
    assert!(key(&arena, layer, at(0), &bad, Ease::Hold).is_none());
    bad = value.clone();
    bad.pose.0[0][2] = f32::NAN;
    assert!(key(&arena, layer, at(0), &bad, Ease::Hold).is_none());
    bad.pose.0.clear();
    assert!(key(&arena, layer, at(0), &bad, Ease::Hold).is_none());
    assert_eq!(motion::key_times(&arena, layer), [at(3)]);
}

#[test]
fn keyed_figure_motion_joins_world_placement_in_one_layer_key() {
    let (mut arena, picture) = scene();
    let layer = actor_layer(&mut arena, picture, model::new_model("Lead"));
    let (mut add, camera) = world::create(&arena, picture, None).unwrap();
    add.apply(&mut arena).unwrap();
    world::attach(&arena, picture, camera, layer)
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    let base = current(&arena, layer, at(0)).unwrap();
    let first = pose(&base, 20., -0.2);
    let last = pose(&base, 75., 0.6);
    for (frame, v) in [(0, &first), (12, &last)] {
        key(&arena, layer, at(frame), v, Ease::Linear)
            .unwrap()
            .apply(&mut arena)
            .unwrap();
    }
    let mid = sample(&arena, layer, at(6)).unwrap();
    let before = arena.get_by_id(layer).unwrap().clone();
    let mut history = UndoStack::new();
    let edit = motion::key_pose(
        &arena,
        layer,
        at(6),
        &motion::Pose::still([16, 16]),
        Ease::Hold,
    );
    history.apply(&mut arena, edit).unwrap();
    assert_eq!(motion::key_times(&arena, layer), [at(0), at(6), at(12)]);
    assert_eq!(sample(&arena, layer, at(8)), Some(mid.clone()));
    assert!(motion::placement_at(&arena, layer, at(6)).is_some());
    assert!(motion::camera_at(&arena, layer, at(6)).is_none());
    assert_eq!(sample(&arena, layer, at(12)), Some(last));
    history.undo(&mut arena).unwrap();
    assert_eq!(arena.get_by_id(layer).unwrap(), &before);
    history.redo(&mut arena).unwrap();
    let adjusted = pose(&mid, 40., 0.1);
    key(&arena, layer, at(6), &adjusted, Ease::Smooth)
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    assert_eq!(
        sample(&arena, layer, at(10)),
        Some(adjusted),
        "a new joint angle must keep the held exposure"
    );
}

#[test]
fn keyed_figure_motion_range_copies_poses_and_rejects_a_different_skeleton() {
    use crate::anim::motion::range;
    let (mut arena, picture) = scene();
    let src = actor_layer(&mut arena, picture, model::new_model("Source"));
    let dst = actor_layer(&mut arena, picture, model::new_model("Copy"));
    let hand = actor_layer(&mut arena, picture, model::new_of("Hand", Kind::Hand));
    let start = current(&arena, src, at(0)).unwrap();
    let to = pose(&start, -55., 1.25);
    for (i, actor) in [(2, &start), (6, &to)] {
        key(&arena, src, at(i), actor, Ease::Linear)
            .unwrap()
            .apply(&mut arena)
            .unwrap();
    }
    let keys = range::copy(&arena, src, rate(), 2..7);
    assert_eq!(keys.len(), channels(&arena, src).len() * 2);
    assert!(motion::accepts(&arena, dst, &keys));
    assert!(!motion::accepts(&arena, hand, &keys));
    let edit = range::replace(
        &arena,
        dst,
        rate(),
        None,
        Some(range::Paste {
            rate: rate(),
            at: 11,
            keys: &keys,
        }),
        "Move drawing",
    )
    .unwrap();
    let mut history = UndoStack::new();
    history.apply(&mut arena, edit).unwrap();
    for frame in 2..=6 {
        assert_eq!(
            sample(&arena, src, at(frame)),
            sample(&arena, dst, at(frame + 9))
        );
    }
    history.undo(&mut arena).unwrap();
    assert!(!keyed(&arena, dst));
    assert_eq!(sample(&arena, src, at(6)), Some(to));
}

#[test]
fn keyed_figure_motion_uses_pose_only_stops_and_locks() {
    let (mut arena, picture) = scene();
    let id = actor_layer(&mut arena, picture, model::new_model("Figure"));
    let pose = current(&arena, id, at(0)).unwrap();
    let mut history = UndoStack::new();
    for i in [0, 8, 16] {
        let add = key(&arena, id, at(i), &pose, Ease::Linear).unwrap();
        history.apply(&mut arena, add).unwrap();
    }
    motion::key(&arena, id, at(3), &[(motion::OPACITY, 0.5)], Ease::Smooth)
        .apply(&mut arena)
        .unwrap();
    let mid = timing(&arena, id, at(3)).unwrap();
    assert!(mid.here.is_none());
    assert_eq!(mid.previous, Some(at(0)));
    assert_eq!(mid.next, Some(at(8)));
    let ease = set_ease(&arena, id, at(8), Ease::Hold).unwrap();
    history.apply(&mut arena, ease).unwrap();
    assert_eq!(timing(&arena, id, at(8)).unwrap().here, Some(Ease::Hold));
    let drop_pose = remove(&arena, id, at(8)).unwrap();
    history.apply(&mut arena, drop_pose).unwrap();
    assert_eq!(motion::key_times(&arena, id), [at(0), at(3), at(16)]);
    assert_eq!(timing(&arena, id, at(6)).unwrap().next, Some(at(16)));
    history.undo(&mut arena).unwrap();
    assert_eq!(timing(&arena, id, at(8)).unwrap().here, Some(Ease::Hold));
    arena
        .get_by_id_mut(id)
        .unwrap()
        .properties_mut()
        .set(picture::LOCKED, true);
    assert!(!editable(&arena, id));
    assert!(remove(&arena, id, at(8)).is_none());
    assert!(set_ease(&arena, id, at(0), Ease::Hold).is_none());
    assert_eq!(timing(&arena, id, at(0)).unwrap().next, Some(at(8)));
}

#[test]
fn figure_keys_keep_a_sparse_graph_adjustment_after_deleting_its_surrounding_pose() {
    let (mut arena, picture) = scene();
    let id = actor_layer(&mut arena, picture, model::new_model("Lead"));
    let other = actor_layer(&mut arena, picture, model::new_model("Extra"));
    let resting = current(&arena, id, at(0)).unwrap();
    let initial = pose(&resting, 22., 0.3);
    key(&arena, id, at(0), &initial, Ease::Linear)
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    let names = channels(&arena, id);
    motion::key(&arena, id, at(6), &[(&names[0], 35.)], Ease::Linear)
        .apply(&mut arena)
        .unwrap();
    let adjusted = sample(&arena, id, at(6)).unwrap();
    assert_eq!(adjusted.pose.0[0][0], 35.);
    assert_eq!(adjusted.pose.0[0][2], 22.);
    let keys = motion::copy_keys(&arena, id, rate(), 6, 7);
    assert_eq!(keys.len(), 1);
    motion::paste_keys(&arena, other, rate(), 2, &keys)
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    let mut expected = resting;
    expected.pose.0[0][0] = 35.;
    assert_eq!(sample(&arena, other, at(2)), Some(expected));
    motion::delete_key(&arena, id, at(0), None)
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    assert_eq!(motion::key_times(&arena, id), [at(6)]);
    assert_eq!(sample(&arena, id, at(6)), Some(adjusted));
    motion::delete_key(&arena, id, at(6), None)
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    assert!(!keyed(&arena, id));
}

#[test]
fn keyed_figure_motion_retimes_curves_and_manual_handles_in_the_timeline_undo() {
    use crate::anim::{self, setup};
    use crate::three::View3D;
    let (mut arena, picture) = scene();
    let layer = actor_layer(&mut arena, picture, model::new_model("Dancer"));
    let (mut add, camera) = world::create(&arena, picture, None).unwrap();
    add.apply(&mut arena).unwrap();
    world::attach(&arena, picture, camera, layer)
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    setup::create_timeline(
        &arena,
        picture,
        24,
        24,
        &setup::Settings::named("Change rate"),
    )
    .apply(&mut arena)
    .unwrap();
    let when = |i, fps| Time::from_frames(i, Rate::new(fps, 1));
    let base = current(&arena, layer, Time::ZERO).unwrap();
    let channel = channels(&arena, layer)[2].clone();
    for i in [0, 1, 7, 14] {
        let t = when(i, 24);
        let s = pose(&base, i as f32 * 5., 0.);
        key(&arena, layer, t, &s, Ease::Smooth)
            .unwrap()
            .apply(&mut arena)
            .unwrap();
        let camera_key = View3D {
            yaw: i as f32 * 2.,
            ..Default::default()
        };
        motion::key_camera(&arena, camera, t, &camera_key, Ease::Linear)
            .apply(&mut arena)
            .unwrap();
        let position = Placement {
            position: [i as f32, 0., 0.],
            ..Default::default()
        };
        motion::key_placement(&arena, layer, t, &position, Ease::Hold)
            .apply(&mut arena)
            .unwrap();
    }
    graph::edit(
        &arena,
        layer,
        &channel,
        graph::Drag::Handle {
            start: when(1, 24),
            side: graph::Side::Out,
            offset: [0.08, 33.],
        },
    )
    .unwrap()
    .apply(&mut arena)
    .unwrap();
    let value =
        |arena: &Arena, frame, fps| sample(arena, layer, when(frame, fps)).unwrap().pose.0[0][2];
    let ref_value = value(&arena, 4, 24);
    let original = arena.get_by_id(layer).unwrap().clone();
    let lens = arena.get_by_id(camera).unwrap().clone();
    let mut history = UndoStack::new();
    for fps in [12, 13, 23] {
        let edit = anim::edit_timeline(&arena, picture, fps, 12).unwrap();
        history.apply(&mut arena, edit).unwrap();
        let expected = [0, 1, 7].map(|i| when(i, fps));
        assert_eq!(motion::key_times(&arena, layer), expected);
        assert_eq!(motion::key_times(&arena, camera), expected);
        assert!(graph::manual(
            arena.get_by_id(layer).unwrap(),
            &channel,
            expected[1]
        ));
        // Trimming the final key can change automatic slopes, not manual handles.
        assert!((value(&arena, 4, fps) - ref_value).abs() < 1e-4);
        assert_eq!(value(&arena, 1, fps), 5.);
        assert_eq!(
            motion::camera_at(&arena, camera, expected[2]).unwrap().yaw,
            14.
        );
        assert_eq!(
            motion::placement_at(&arena, layer, expected[1])
                .unwrap()
                .position[0],
            1.
        );
        assert_eq!(
            timing(&arena, layer, expected[0]).unwrap().next,
            Some(expected[1])
        );
        assert_eq!(
            motion::range::copy(&arena, layer, Rate::new(fps, 1), 1..2).len(),
            channels(&arena, layer).len() + 7
        );
        history.undo(&mut arena).unwrap();
        assert_eq!(arena.get_by_id(layer).unwrap(), &original);
        assert_eq!(arena.get_by_id(camera).unwrap(), &lens);
        assert_eq!(anim::length(&arena, picture), 24);
    }
}
