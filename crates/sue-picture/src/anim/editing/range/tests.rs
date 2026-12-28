use super::*;
use crate::camera;
use motion::graph::{self, Drag, Side};
use motion::{Ease, POSITION_X};
use sue_core::{ReversibleTransaction, SueFile};
use sue_model::{Animation, Curve};

fn time(frame: u32) -> Time {
    Time::from_frames(i64::from(frame), Rate::new(12, 1))
}

fn bytes(arena: &Arena) -> Vec<u8> {
    let mut out = sue_core::codec::Writer::new();
    arena.encode(&mut out);
    out.into_bytes()
}

fn check_undo(arena: &mut Arena, mut edit: Edit) {
    let before = bytes(arena);
    edit.apply(arena).unwrap();
    let after = bytes(arena);
    assert!(after != before);
    edit.revert(arena).unwrap();
    assert!(bytes(arena) == before);
    edit.apply(arena).unwrap();
    assert!(bytes(arena) == after);
}

fn scene() -> (Arena, EntityId, EntityId) {
    let mut arena = Arena::new();
    let (mut made, picture) = doc::create(&doc::NewPicture {
        width: 16,
        height: 16,
        ..doc::NewPicture::default()
    })
    .unwrap();
    made.apply(&mut arena).unwrap();
    let layer = doc::layers(&arena, picture).last().unwrap().id;
    setup::create_timeline(&arena, picture, 12, 16, &setup::Settings::named("Main"))
        .apply(&mut arena)
        .unwrap();
    (arena, picture, layer)
}

fn shape(arena: &mut Arena, layer: EntityId) {
    for (frame, value) in [(0, -6.0), (14, 25.0)] {
        motion::key(
            arena,
            layer,
            time(frame),
            &[(POSITION_X, value)],
            Ease::Smooth,
        )
        .apply(arena)
        .unwrap();
    }
    for (side, offset) in [(Side::Out, [0.16, 39.0]), (Side::In, [-0.24, -29.0])] {
        graph::edit(
            arena,
            layer,
            POSITION_X,
            Drag::Handle {
                start: time(0),
                side,
                offset,
            },
        )
        .unwrap()
        .apply(arena)
        .unwrap();
    }
}

fn curve<'a>(arena: &'a Arena, layer: EntityId, name: &str) -> &'a Curve {
    arena
        .get_by_id(layer)
        .unwrap()
        .ext::<Animation>()
        .unwrap()
        .channel(name)
        .unwrap()
}

fn check_values(old: &Curve, new: &Curve, expected: &[u32]) {
    for (frame, &source) in expected.iter().enumerate() {
        let before = old.sample(time(source)).unwrap();
        let after = new.sample(time(frame as u32)).unwrap();
        assert!(
            (before - after).abs() < 1e-6,
            "frame {frame} should match {source}, saw {after} instead of {before}"
        );
    }
}

#[test]
fn repeating_the_middle_of_a_custom_tween_stays_sparse_and_round_trips() {
    for (ping_pong, copies, passes) in [
        (false, 1, vec![3, 4, 5, 6, 7, 8, 9, 10]),
        (true, 1, vec![9, 8, 7, 6, 5, 4, 3]),
        (true, 2, vec![9, 8, 7, 6, 5, 4, 3, 4, 5, 6, 7, 8, 9, 10]),
    ] {
        let (mut arena, picture, layer) = scene();
        shape(&mut arena, layer);
        let source = curve(&arena, layer, POSITION_X).clone();
        let index = setup::track_of_layer(timeline(&arena, picture).unwrap(), layer).unwrap();
        let selection = Selection::dragged(vec![index], 3, 10);
        let cycle = Cycle { copies, ping_pong };
        let edit = change(&arena, picture, &selection, Operation::Repeat(cycle))
            .unwrap()
            .unwrap();
        check_undo(&mut arena, edit);
        let expected: Vec<_> = (0..=10).chain(passes).chain(11..16).collect();
        assert_eq!(length(&arena, picture) as usize, expected.len());
        let result = curve(&arena, layer, POSITION_X);
        assert!(
            result.keys().len() < 12,
            "a few cubic fragments, not baked frames"
        );
        check_values(&source, result, &expected);
        assert!(graph::manual(
            arena.get_by_id(layer).unwrap(),
            POSITION_X,
            time(3)
        ));
        let mut file = SueFile::new();
        file.set_arena(&arena);
        let loaded = SueFile::from_bytes(&file.to_bytes())
            .unwrap()
            .arena(&sue_model::registry())
            .unwrap();
        assert_eq!(curve(&loaded, layer, POSITION_X), result);
        assert!(graph::manual(
            loaded.get_by_id(layer).unwrap(),
            POSITION_X,
            time(3)
        ));
    }
}

#[test]
fn pasting_at_twice_the_rate_preserves_custom_handles_in_frames() {
    let (mut arena, picture, layer) = scene();
    shape(&mut arena, layer);
    let index = setup::track_of_layer(timeline(&arena, picture).unwrap(), layer).unwrap();
    let source = Selection::dragged(vec![index], 0, 14);
    let clipboard = copy(&arena, picture, &source).unwrap();
    let (mut made, other) = doc::create(&doc::NewPicture {
        width: 16,
        height: 16,
        ..doc::NewPicture::default()
    })
    .unwrap();
    made.apply(&mut arena).unwrap();
    let destination = doc::layers(&arena, other).last().unwrap().id;
    setup::create_timeline(&arena, other, 24, 16, &setup::Settings::named("Faster"))
        .apply(&mut arena)
        .unwrap();
    let timeline = timeline(&arena, other).unwrap();
    let index = setup::track_of_layer(timeline, destination).unwrap();
    let rate = timeline.rate;
    let at = Selection::dragged(vec![index], 1, 1);
    let edit = change(&arena, other, &at, Operation::Paste(1, &clipboard))
        .unwrap()
        .unwrap();
    check_undo(&mut arena, edit);
    let old = curve(&arena, layer, POSITION_X);
    let new = curve(&arena, destination, POSITION_X);
    for frame in 0..=14 {
        let before = old.sample(time(frame)).unwrap();
        let after = new
            .sample(Time::from_frames(i64::from(frame + 1), rate))
            .unwrap();
        assert!((before - after).abs() < 1e-6);
    }
    assert!(motion::keyframes_on(arena.get_by_id(destination).unwrap()));
}

struct Mixed {
    arena: Arena,
    picture: EntityId,
    layer: EntityId,
    camera: EntityId,
    folder: EntityId,
    a: EntityId,
    b: EntityId,
    tracks: Vec<usize>,
}

impl Mixed {
    fn new() -> Self {
        let (mut arena, picture, layer) = scene();
        let (mut made, camera) = camera::new_camera(&arena, picture, None);
        made.apply(&mut arena).unwrap();
        let (mut made, folder, _) = anim::add_folder(&arena, picture, None);
        made.apply(&mut arena).unwrap();
        let (mut made, a) = anim::new_cel(&arena, picture, folder, 1).unwrap();
        made.apply(&mut arena).unwrap();
        let (mut made, b) = anim::new_cel(&arena, picture, folder, 4).unwrap();
        made.apply(&mut arena).unwrap();
        let sequence = timeline(&arena, picture).unwrap();
        let tracks = vec![
            setup::track_of_layer(sequence, layer).unwrap(),
            setup::track_of_layer(sequence, camera).unwrap(),
            anim::track_of(sequence, folder).unwrap(),
        ];
        let mut changed = anim::assign(sequence, tracks[2], 3, None, picture, 16);
        let mut sound = Track::new("Voice", anim::AUDIO);
        sound.insert(Clip::new(EntityId::new(), time(6), time(3)));
        changed.tracks.push(sound);
        anim::set(picture, changed, "Fixture")
            .apply(&mut arena)
            .unwrap();
        for (frame, value) in [(1, 3.0), (4, 8.0), (13, 15.0)] {
            motion::key(
                &arena,
                layer,
                time(frame),
                &[(POSITION_X, value)],
                Ease::Hold,
            )
            .apply(&mut arena)
            .unwrap();
            camera::key_value(&arena, camera, camera::X, time(frame), value, Ease::Smooth)
                .apply(&mut arena)
                .unwrap();
        }
        graph::edit(
            &arena,
            camera,
            camera::X,
            Drag::Handle {
                start: time(1),
                side: Side::Out,
                offset: [0.08, 7.5],
            },
        )
        .unwrap()
        .apply(&mut arena)
        .unwrap();
        Self {
            arena,
            picture,
            layer,
            camera,
            folder,
            a,
            b,
            tracks,
        }
    }

    fn shown(&self, frame: u32) -> Option<EntityId> {
        let sequence = timeline(&self.arena, self.picture).unwrap();
        anim::cel_at(&sequence.tracks[self.tracks[2]], sequence.rate, frame)
    }

    fn apply(&mut self, selection: &Selection, operation: Operation<'_>) {
        let edit = change(&self.arena, self.picture, selection, operation)
            .unwrap()
            .unwrap();
        check_undo(&mut self.arena, edit);
    }
}

#[test]
fn dragging_sparse_diamonds_preserves_skipped_rows_other_channels_and_handles() {
    let mut scene = Mixed::new();
    let (layer, camera) = (scene.layer, scene.camera);
    // The folder exposes drawings and moves independently at these times.
    shape(&mut scene.arena, scene.folder);
    let folder_curve = curve(&scene.arena, scene.folder, POSITION_X).clone();
    let before = timeline(&scene.arena, scene.picture).unwrap().clone();
    camera::key_value(&scene.arena, camera, camera::Y, time(7), 31.0, Ease::Linear)
        .apply(&mut scene.arena)
        .unwrap();
    let other = curve(&scene.arena, camera, camera::Y).clone();
    let keys = Keyframes::from([(layer, 1), (camera, 1), (camera, 4)]);
    let edit = drag_keyframes(&scene.arena, scene.picture, &keys, 6, true)
        .unwrap()
        .unwrap();
    check_undo(&mut scene.arena, edit);
    assert_eq!(
        motion::key_times(&scene.arena, layer),
        [time(1), time(4), time(7), time(13)]
    );
    let channel = curve(&scene.arena, camera, camera::X);
    assert_eq!(channel.sample(time(7)), Some(3.0));
    assert_eq!(channel.sample(time(10)), Some(8.0));
    assert_eq!(curve(&scene.arena, camera, camera::Y), &other);
    assert!(graph::manual(
        scene.arena.get_by_id(camera).unwrap(),
        camera::X,
        time(7)
    ));

    // Move into the other selected key on the same channel. Both values
    // must survive their former positions being overwritten.
    let edit = drag_keyframes(&scene.arena, scene.picture, &keys, 3, false)
        .unwrap()
        .unwrap();
    check_undo(&mut scene.arena, edit);
    let channel = curve(&scene.arena, camera, camera::X);
    assert_eq!(channel.sample(time(4)), Some(3.0));
    assert_eq!(channel.sample(time(7)), Some(8.0));
    assert_eq!(
        motion::key_times(&scene.arena, layer),
        [time(4), time(7), time(13)]
    );
    assert_eq!(curve(&scene.arena, camera, camera::Y), &other);
    assert_eq!(curve(&scene.arena, scene.folder, POSITION_X), &folder_curve);
    assert_eq!(timeline(&scene.arena, scene.picture), Some(&before));
}

#[test]
fn invalid_or_locked_diamonds_never_move_part_of_a_group() {
    let mut scene = Mixed::new();
    let keys = Keyframes::from([(scene.layer, 1), (scene.camera, 1), (scene.camera, 4)]);
    let before = bytes(&scene.arena);
    for offset in [-2, 12, i64::MAX] {
        assert!(drag_keyframes(&scene.arena, scene.picture, &keys, offset, false).is_err());
    }
    assert!(drag_keyframes(&scene.arena, scene.picture, &keys, 3, true).is_err());
    let stale = Keyframes::from([(scene.layer, 1), (scene.camera, 2)]);
    assert!(drag_keyframes(&scene.arena, scene.picture, &stale, 5, true).is_err());
    assert!(bytes(&scene.arena) == before);
    SetProperty::new(scene.camera, picture::LOCKED, true)
        .apply(&mut scene.arena)
        .unwrap();
    let before = bytes(&scene.arena);
    for duplicate in [false, true] {
        assert!(drag_keyframes(&scene.arena, scene.picture, &keys, 6, duplicate).is_err());
    }
    assert!(bytes(&scene.arena) == before);
}

#[test]
fn copying_an_assignment_reuses_the_drawing_until_the_next_key() {
    let mut scene = Mixed::new();
    let row = scene.tracks[2];
    let source = Selection::dragged(vec![row], 1, 1);
    let count = doc::layers(&scene.arena, scene.picture).len();
    scene.apply(&source, Operation::CopyCels(8));
    assert_eq!(scene.shown(1), Some(scene.a));
    assert_eq!(scene.shown(7), Some(scene.b));
    assert_eq!(scene.shown(8), Some(scene.a));
    assert_eq!(scene.shown(15), Some(scene.a));

    // Replacing an occupied assignment must leave later assignments intact.
    let second = Selection::dragged(vec![row], 4, 4);
    scene.apply(&second, Operation::CopyCels(1));
    assert_eq!(scene.shown(1), Some(scene.b));
    assert_eq!(scene.shown(2), Some(scene.b));
    assert_eq!(scene.shown(3), None);
    assert_eq!(scene.shown(4), Some(scene.b));
    assert_eq!(scene.shown(8), Some(scene.a));
    assert_eq!(doc::layers(&scene.arena, scene.picture).len(), count);
}

#[test]
fn copying_cel_rows_keeps_holds_gaps_and_the_folders_own_motion() {
    let mut scene = Mixed::new();
    let (mut made, other, second) = anim::add_folder(&scene.arena, scene.picture, None);
    made.apply(&mut scene.arena).unwrap();
    for frame in [0, 3, 6] {
        let (mut made, _) = anim::new_cel(&scene.arena, scene.picture, other, frame).unwrap();
        made.apply(&mut scene.arena).unwrap();
    }
    shape(&mut scene.arena, scene.folder);
    let motion = curve(&scene.arena, scene.folder, POSITION_X).clone();
    let first = scene.tracks[2];
    let selection = Selection::dragged(vec![first, second], 0, 3);
    let before = timeline(&scene.arena, scene.picture).unwrap().clone();
    scene.apply(&selection, Operation::CopyCels(8));
    let after = timeline(&scene.arena, scene.picture).unwrap();
    assert_eq!(length(&scene.arena, scene.picture), 16);
    assert_eq!(curve(&scene.arena, scene.folder, POSITION_X), &motion);
    for index in [first, second] {
        for frame in 0..16 {
            let source = if (8..12).contains(&frame) {
                frame - 8
            } else {
                frame
            };
            assert_eq!(
                anim::cel_at(&after.tracks[index], after.rate, frame),
                anim::cel_at(&before.tracks[index], before.rate, source),
                "row {index}, frame {frame}"
            );
        }
    }
}

#[test]
fn copying_cels_rejects_invalid_drops_and_locked_rows_as_one_edit() {
    let mut scene = Mixed::new();
    let (mut made, other, second) = anim::add_folder(&scene.arena, scene.picture, None);
    made.apply(&mut scene.arena).unwrap();
    let (mut made, _) = anim::new_cel(&scene.arena, scene.picture, other, 1).unwrap();
    made.apply(&mut scene.arena).unwrap();
    let row = scene.tracks[2];
    let source = Selection::dragged(vec![row, second], 1, 4);
    let copy = |scene: &Mixed, selection: &Selection, to| {
        change(
            &scene.arena,
            scene.picture,
            selection,
            Operation::CopyCels(to),
        )
    };
    let before = bytes(&scene.arena);
    assert!(copy(&scene, &source, 1).unwrap().is_none());
    for to in [0, 2, 4, 13, u32::MAX] {
        assert!(copy(&scene, &source, to).is_err());
    }
    for invalid in [
        Selection::dragged(vec![row], 3, 3),
        Selection::dragged(vec![row], 15, 16),
        Selection::dragged(vec![row, row], 1, 4),
        Selection::dragged(vec![row, scene.tracks[0]], 1, 4),
        Selection::dragged(vec![usize::MAX], 1, 4),
    ] {
        assert!(copy(&scene, &invalid, 8).is_err());
    }
    assert!(copy(&scene, &source, 12).unwrap().is_some());
    assert!(bytes(&scene.arena) == before);

    let first = Selection::dragged(vec![row], 1, 1);
    for layer in [other, scene.a, scene.b] {
        let mut lock = SetProperty::new(layer, picture::LOCKED, true);
        lock.apply(&mut scene.arena).unwrap();
        assert!(copy(&scene, &source, 8).is_err());
        if layer != other {
            assert!(copy(&scene, &first, 8).is_err());
        }
        lock.revert(&mut scene.arena).unwrap();
    }
    let mut sequence = timeline(&scene.arena, scene.picture).unwrap().clone();
    sequence.tracks[second].locked = true;
    anim::set(scene.picture, sequence, "Lock track")
        .apply(&mut scene.arena)
        .unwrap();
    let before = bytes(&scene.arena);
    assert!(copy(&scene, &source, 8).is_err());
    assert!(bytes(&scene.arena) == before);
}

#[test]
fn exposure_only_api_pastes_the_leading_blank_onto_the_matching_row() {
    let scene = Mixed::new();
    let sequence = timeline(&scene.arena, scene.picture).unwrap();
    let selection = Selection::dragged(scene.tracks.clone(), 0, 2);
    let clipboard = anim::editing::copy(sequence, &selection);
    let (out, _) = anim::editing::paste(
        sequence,
        &clipboard,
        &scene.tracks,
        7,
        16,
        scene.picture,
        |_, _| true,
    );
    let frames: Vec<_> = (6..11)
        .map(|frame| anim::cel_at(&out.tracks[scene.tracks[2]], out.rate, frame))
        .collect();
    assert_eq!(
        frames,
        [
            Some(scene.b),
            None,
            Some(scene.a),
            Some(scene.a),
            Some(scene.b)
        ]
    );
    for &index in &scene.tracks[..2] {
        assert_eq!(out.tracks[index], sequence.tracks[index]);
    }
}

#[test]
fn cut_and_paste_keep_layer_camera_and_exposures_on_the_right_rows() {
    let mut scene = Mixed::new();
    let selection = Selection::dragged(scene.tracks.clone(), 1, 4);
    let clipboard = copy(&scene.arena, scene.picture, &selection).unwrap();
    scene.apply(&selection, Operation::Cut);
    assert_eq!(scene.shown(2), None);
    assert_eq!(scene.shown(5), Some(scene.b));
    for layer in [scene.camera, scene.layer] {
        assert_eq!(motion::key_times(&scene.arena, layer), [time(13)]);
    }
    let first = Selection::dragged(vec![scene.tracks[0]], 7, 7);
    scene.apply(&first, Operation::Paste(7, &clipboard));
    let frames: Vec<_> = (7..11).map(|frame| scene.shown(frame)).collect();
    assert_eq!(frames, [Some(scene.a), Some(scene.a), None, Some(scene.b)]);
    for layer in [scene.camera, scene.layer] {
        assert_eq!(
            motion::key_times(&scene.arena, layer),
            [time(7), time(10), time(13)]
        );
    }
    assert!(graph::manual(
        scene.arena.get_by_id(scene.camera).unwrap(),
        camera::X,
        time(7)
    ));
    assert!(!motion::keyframes_on(
        scene.arena.get_by_id(scene.camera).unwrap()
    ));
}

#[test]
fn overlapping_moves_remove_the_old_keys_and_grow_the_showing_layer_clip() {
    let mut scene = Mixed::new();
    let selection = Selection::dragged(scene.tracks.clone(), 1, 4);
    scene.apply(&selection, Operation::Move(2));
    let frames: Vec<_> = (1..6).map(|frame| scene.shown(frame)).collect();
    assert_eq!(
        frames,
        [None, Some(scene.a), Some(scene.a), None, Some(scene.b)]
    );
    assert_eq!(
        motion::key_times(&scene.arena, scene.layer),
        [time(2), time(5), time(13)]
    );
    let selection = Selection::dragged(scene.tracks.clone(), 2, 5);
    scene.apply(&selection, Operation::Move(15));
    assert_eq!(length(&scene.arena, scene.picture), 19);
    assert_eq!(scene.shown(18), Some(scene.b));
    assert!(
        !anim::frame_view(&scene.arena, scene.picture, 18, None, None)
            .unwrap()
            .hidden
            .contains(&scene.layer)
    );
    assert!(graph::manual(
        scene.arena.get_by_id(scene.camera).unwrap(),
        camera::X,
        time(15)
    ));
    let selection = Selection::dragged(scene.tracks.clone(), 15, 18);
    scene.apply(&selection, Operation::Delete);
    assert_eq!(motion::key_times(&scene.arena, scene.camera), [time(13)]);
    assert_eq!(scene.shown(18), None);
}

#[test]
fn ping_pong_reverses_irregular_holds_and_blanks_without_copying_art_or_moving_audio() {
    let mut scene = Mixed::new();
    let old_layer = curve(&scene.arena, scene.layer, POSITION_X).clone();
    let old_camera = curve(&scene.arena, scene.camera, camera::X).clone();
    let old_sequence = timeline(&scene.arena, scene.picture).unwrap().clone();
    let original: Vec<_> = (0..16).map(|frame| scene.shown(frame)).collect();
    let count = scene.arena.iter().count();
    let selection = Selection::dragged(scene.tracks.clone(), 1, 6);
    scene.apply(
        &selection,
        Operation::Repeat(Cycle {
            copies: 2,
            ping_pong: true,
        }),
    );
    let expected: Vec<_> = (0..=6)
        .chain([5, 4, 3, 2, 1, 2, 3, 4, 5, 6])
        .chain(7..16)
        .collect();
    assert_eq!(length(&scene.arena, scene.picture), 26);
    assert_eq!(scene.arena.iter().count(), count);
    for (frame, &source) in expected.iter().enumerate() {
        assert_eq!(scene.shown(frame as u32), original[source as usize]);
    }
    check_values(
        &old_layer,
        curve(&scene.arena, scene.layer, POSITION_X),
        &expected,
    );
    check_values(
        &old_camera,
        curve(&scene.arena, scene.camera, camera::X),
        &expected,
    );
    let new_sequence = timeline(&scene.arena, scene.picture).unwrap();
    assert_eq!(old_sequence.tracks.last(), new_sequence.tracks.last());
}

#[test]
fn a_locked_or_incompatible_row_rejects_the_entire_operation() {
    let mut scene = Mixed::new();
    let selection = Selection::dragged(scene.tracks.clone(), 1, 4);
    let clipboard = copy(&scene.arena, scene.picture, &selection).unwrap();
    let mut wrong = selection.clone();
    wrong.tracks.swap(0, 1);
    assert!(
        change(
            &scene.arena,
            scene.picture,
            &wrong,
            Operation::Paste(8, &clipboard)
        )
        .is_err()
    );
    assert!(
        change(
            &scene.arena,
            scene.picture,
            &selection,
            Operation::Repeat(Cycle {
                copies: u32::MAX,
                ping_pong: true
            })
        )
        .is_err()
    );
    SetProperty::new(scene.folder, picture::LOCKED, true)
        .apply(&mut scene.arena)
        .unwrap();
    assert!(
        !copy(&scene.arena, scene.picture, &selection)
            .unwrap()
            .is_empty()
    );
    for operation in [
        Operation::Cut,
        Operation::Delete,
        Operation::Move(5),
        Operation::Paste(9, &clipboard),
        Operation::Repeat(Cycle {
            copies: 1,
            ping_pong: false,
        }),
    ] {
        assert!(change(&scene.arena, scene.picture, &selection, operation).is_err());
    }
}
