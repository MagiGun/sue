use super::*;
use crate::doc;
use graph::{Drag, Side};
use sue_core::{PresetLibrary, ReversibleTransaction};

fn picture(
    arena: &mut Arena,
    size: [u32; 2],
    fps: u32,
    length: u32,
) -> (EntityId, EntityId, usize) {
    let (mut create, picture) = doc::create(&doc::NewPicture {
        width: size[0],
        height: size[1],
        ..Default::default()
    })
    .unwrap();
    create.apply(arena).unwrap();
    let layer = doc::layers(arena, picture).last().unwrap().id;
    setup::create_timeline(arena, picture, fps, length, &setup::Settings::named("Main"))
        .apply(arena)
        .unwrap();
    let index = setup::track_of_layer(anim::timeline(arena, picture).unwrap(), layer).unwrap();
    (picture, layer, index)
}

fn bytes(arena: &Arena) -> Vec<u8> {
    let mut out = sue_core::codec::Writer::new();
    arena.encode(&mut out);
    out.into_bytes()
}

fn apply_undo_redo(arena: &mut Arena, mut edit: Edit) {
    let before = bytes(arena);
    edit.apply(arena).unwrap();
    let after = bytes(arena);
    assert!(before != after);
    edit.revert(arena).unwrap();
    assert!(before == bytes(arena));
    edit.apply(arena).unwrap();
    assert!(after == bytes(arena));
}

fn value(arena: &Arena, layer: EntityId, name: &str, time: Time) -> f64 {
    arena
        .get_by_id(layer)
        .unwrap()
        .ext::<Animation>()
        .unwrap()
        .channel(name)
        .unwrap()
        .sample(time)
        .unwrap()
}

fn close(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-6, "{a} should be {b}");
}

fn recorded() -> Motion {
    let mut arena = Arena::new();
    let (page, layer, row) = picture(&mut arena, [100, 50], 12, 16);
    let rate = Rate::new(12, 1);
    for (frame, pose) in [
        (0, [3.0, 4.0, 1.5, 20.0, 50.0, 25.0, 0.8]),
        (8, [13.0, 9.0, 3.0, 65.0, 55.0, 28.0, 0.3]),
    ] {
        let values: Vec<_> = VALUES.into_iter().zip(pose).collect();
        key(&arena, layer, when(frame, rate), &values, Ease::Smooth)
            .apply(&mut arena)
            .unwrap();
    }
    graph::edit(
        &arena,
        layer,
        POSITION_X,
        Drag::Handle {
            start: Time::ZERO,
            side: Side::Out,
            offset: [0.08, 18.0],
        },
    )
    .unwrap()
    .apply(&mut arena)
    .unwrap();
    Motion::capture(&arena, page, &Selection::dragged(vec![row], 0, 0)).unwrap()
}

#[test]
fn portable_motion_round_trips_and_invalid_inputs_are_rejected() {
    let motion = recorded();
    let preset = motion.preset("Arc 走").unwrap();
    let file = encode(&preset).unwrap();
    assert_eq!(decode(&file).unwrap(), preset);
    assert_eq!(Motion::from_preset(&preset).unwrap(), motion);
    for size in 0..file.len() {
        assert!(decode(&file[..size]).is_err());
    }
    let mut trailing = file;
    trailing.push(0);
    assert!(decode(&trailing).is_err());
    assert!(motion.preset("   ").is_err());
    let mut library = PresetLibrary::new();
    library.add(preset);
    library.add(motion.preset("Bounce").unwrap());
    let file = library_bytes(&library).unwrap();
    assert_eq!(read_library(&file).unwrap(), library);
    assert!(read_library(&file[..file.len() - 1]).is_err());
    let mut bad = motion.clone();
    bad.channels[0][0].value = f64::NAN;
    assert!(bad.preset("Bad").is_err());
    bad.channels[0][0].value = 0.0;
    bad.channels[0][1].frame = 0;
    assert!(bad.preset("Bad").is_err());
    bad = motion;
    bad.channels[0][0].interpolation = Interpolation::Bezier {
        out: [1.0, 0.0],
        incoming: [-0.5, 0.0],
    };
    assert!(bad.preset("Bad").is_err());
}

#[test]
fn relative_motion_scales_position_pivot_zoom_and_handles_and_extends_the_track() {
    let mut arena = Arena::new();
    let motion = recorded();
    let (page, layer, row) = picture(&mut arena, [300, 100], 24, 12);
    let pose = [100.0, 5.0, 3.0, -20.0, 80.0, 40.0, 0.7];
    let values: Vec<_> = VALUES.into_iter().zip(pose).collect();
    key(&arena, layer, Time::ZERO, &values, Ease::Hold)
        .apply(&mut arena)
        .unwrap();
    let destination = Destination::new(&arena, page, row, 4).unwrap();
    assert_eq!(motion.same_duration(&destination), 17);
    let projected = motion
        .project(
            &destination,
            Placement {
                frames: 17,
                relative: true,
                resize: true,
            },
        )
        .unwrap();
    let rate = projected.rate();
    let edit = destination.apply(&arena, &projected).unwrap();
    apply_undo_redo(&mut arena, edit);
    assert_eq!(anim::length(&arena, page), 21);
    let sequence = anim::timeline(&arena, page).unwrap();
    assert_eq!(sequence.tracks[row].clips()[0].end(), when(21, rate));
    let last = [130.0, 15.0, 6.0, 25.0, 95.0, 46.0, 0.2];
    for (i, name) in VALUES.into_iter().enumerate() {
        close(value(&arena, layer, name, when(3, rate)), pose[i]);
        close(value(&arena, layer, name, when(4, rate)), pose[i]);
        close(value(&arena, layer, name, when(20, rate)), last[i]);
    }
    let old = motion.curve(0).unwrap();
    for offset in 0..=8 {
        let x = old.sample(when(offset, motion.rate())).unwrap();
        close(
            value(&arena, layer, POSITION_X, when(4 + offset * 2, rate)),
            100.0 + (x - 3.0) * 3.0,
        );
    }
    assert!(graph::manual(
        arena.get_by_id(layer).unwrap(),
        POSITION_X,
        when(4, rate)
    ));
}

#[test]
fn a_partial_tween_replaces_only_its_channels_and_keeps_the_surrounding_motion() {
    let mut arena = Arena::new();
    let (page, layer, row) = picture(&mut arena, [120, 80], 24, 24);
    let rate = Rate::FPS_24;
    for (frame, x) in [(0, 10.0), (23, 240.0)] {
        key(
            &arena,
            layer,
            when(frame, rate),
            &[(POSITION_X, x)],
            Ease::Smooth,
        )
        .apply(&mut arena)
        .unwrap();
    }
    let motion = Motion::capture(&arena, page, &Selection::dragged(vec![row], 3, 8)).unwrap();
    assert_eq!(motion.frames(), 6);
    assert_eq!(motion.curve(0).unwrap().keys().len(), 2);
    key(
        &arena,
        layer,
        when(13, rate),
        &[(ROTATION, 35.0)],
        Ease::Linear,
    )
    .apply(&mut arena)
    .unwrap();
    let before: Vec<_> = (0..24)
        .map(|i| value(&arena, layer, POSITION_X, when(i, rate)))
        .collect();
    let destination = Destination::new(&arena, page, row, 12).unwrap();
    let motion = motion
        .project(
            &destination,
            Placement {
                frames: 6,
                relative: false,
                resize: false,
            },
        )
        .unwrap();
    let edit = destination.apply(&arena, &motion).unwrap();
    apply_undo_redo(&mut arena, edit);
    for frame in 0..24 {
        let source = if (12..18).contains(&frame) {
            frame - 9
        } else {
            frame
        };
        close(
            value(&arena, layer, POSITION_X, when(frame, rate)),
            before[source as usize],
        );
    }
    let rotation = arena
        .get_by_id(layer)
        .unwrap()
        .ext::<Animation>()
        .unwrap()
        .channel(ROTATION)
        .unwrap();
    assert_eq!(rotation.keys().len(), 1);
    close(rotation.keys()[0].value, 35.0);
}

#[test]
fn camera_angles_stay_in_radians_and_pivots_scale_as_coordinates() {
    let mut arena = Arena::new();
    let (page, _, _) = picture(&mut arena, [100, 80], 24, 24);
    let (mut make, camera) = camera::new_camera(&arena, page, None);
    make.apply(&mut arena).unwrap();
    let index = setup::track_of_layer(anim::timeline(&arena, page).unwrap(), camera).unwrap();
    let angle = std::f64::consts::FRAC_PI_2;
    for (frame, a) in [(0, 0.0), (10, angle)] {
        for (name, value) in [
            (camera::ANGLE, a),
            (camera::PIVOT_X, 20.0),
            (camera::PIVOT_Y, 32.0),
        ] {
            camera::key_value(
                &arena,
                camera,
                name,
                when(frame, Rate::FPS_24),
                value,
                Ease::Linear,
            )
            .apply(&mut arena)
            .unwrap();
        }
    }
    let motion = Motion::capture(&arena, page, &Selection::dragged(vec![index], 0, 10)).unwrap();
    let (page, _, layer_row) = picture(&mut arena, [200, 40], 24, 24);
    let placement = Placement {
        frames: 21,
        relative: false,
        resize: true,
    };
    assert!(
        motion
            .project(
                &Destination::new(&arena, page, layer_row, 0).unwrap(),
                placement
            )
            .is_err()
    );
    let (mut make, camera) = camera::new_camera(&arena, page, None);
    make.apply(&mut arena).unwrap();
    let index = setup::track_of_layer(anim::timeline(&arena, page).unwrap(), camera).unwrap();
    let target = Destination::new(&arena, page, index, 0).unwrap();
    let projected = motion.project(&target, placement).unwrap();
    let edit = target.apply(&arena, &projected).unwrap();
    apply_undo_redo(&mut arena, edit);
    let middle = when(10, Rate::FPS_24);
    close(value(&arena, camera, camera::ANGLE, middle), angle / 2.0);
    close(value(&arena, camera, camera::PIVOT_X, middle), 40.0);
    close(value(&arena, camera, camera::PIVOT_Y, middle), 16.0);
    assert!(!keyframes_on(arena.get_by_id(camera).unwrap()));
}

#[test]
fn uncommon_rates_keep_the_first_and_last_frame_and_a_single_pose_can_be_held() {
    let mut arena = Arena::new();
    let (page, layer, row) = picture(&mut arena, [100, 80], 13, 30);
    let rate = Rate::new(13, 1);
    for frame in 0..30 {
        assert_eq!(frame_at(when(frame, rate), rate), frame);
    }
    key(
        &arena,
        layer,
        when(11, rate),
        &[(ROTATION, 75.0)],
        Ease::Smooth,
    )
    .apply(&mut arena)
    .unwrap();
    let pose = Motion::capture(&arena, page, &Selection::dragged(vec![row], 11, 11)).unwrap();
    assert_eq!(pose.frames(), 1);
    let destination = Destination::new(&arena, page, row, 18).unwrap();
    let projected = pose
        .project(
            &destination,
            Placement {
                frames: 6,
                relative: false,
                resize: false,
            },
        )
        .unwrap();
    let curve = projected.curve(3).unwrap();
    assert_eq!(curve.keys().len(), 2);
    close(curve.sample(when(5, rate)).unwrap(), 75.0);
}

#[test]
fn retiming_never_drops_a_pose_and_stale_or_locked_targets_are_rejected() {
    let mut arena = Arena::new();
    let (page, layer, row) = picture(&mut arena, [100, 80], 24, 24);
    for frame in [0, 1, 2, 20] {
        key(
            &arena,
            layer,
            when(frame, Rate::FPS_24),
            &[(POSITION_X, f64::from(frame))],
            Ease::Hold,
        )
        .apply(&mut arena)
        .unwrap();
    }
    let source = Motion::capture(&arena, page, &Selection::dragged(vec![row], 0, 20)).unwrap();
    let target = Destination::new(&arena, page, row, 3).unwrap();
    let placement = Placement {
        frames: 4,
        relative: false,
        resize: false,
    };
    assert!(
        source
            .project(
                &target,
                Placement {
                    frames: 3,
                    ..placement
                }
            )
            .is_err()
    );
    assert!(
        source
            .project(
                &target,
                Placement {
                    frames: 100_000,
                    ..placement
                }
            )
            .is_err()
    );
    let result = source.project(&target, placement).unwrap();
    assert_eq!(
        result.channels[0]
            .iter()
            .map(|p| p.frame)
            .collect::<Vec<_>>(),
        [0, 1, 2, 3]
    );
    SetProperty::new(layer, picture::LOCKED, true)
        .apply(&mut arena)
        .unwrap();
    assert!(target.apply(&arena, &result).is_err());
    let locked = Destination::new(&arena, page, row, 3).unwrap();
    assert!(locked.locked());
    assert!(locked.apply(&arena, &result).is_err());
}
