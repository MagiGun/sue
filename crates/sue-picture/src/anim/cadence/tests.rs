use super::{
    Change,
    Lane::{Drawings, Motion},
    Request, fps, next, owner, plan, sample, spans,
};
use crate::{
    anim::{self, cels, editing, setup, timeline},
    camera, doc,
};
use sue_core::{Arena, EntityId, Rate, ReversibleTransaction, SueFile, Time, UndoStack};
use sue_model::picture;

fn actor(arena: &mut Arena, picture: EntityId) -> (EntityId, usize) {
    let (mut make, folder, row) = anim::add_folder(arena, picture, None);
    make.apply(arena).unwrap();
    (folder, row)
}

fn shot() -> (Arena, EntityId, EntityId, usize) {
    let mut arena = Arena::new();
    let (mut create, picture) = doc::create(&doc::NewPicture {
        width: 16,
        height: 9,
        paper: None,
        ..Default::default()
    })
    .unwrap();
    create.apply(&mut arena).unwrap();
    setup::create_timeline(&arena, picture, 60, 30, &setup::Settings::named("Run"))
        .apply(&mut arena)
        .unwrap();
    let (folder, row) = actor(&mut arena, picture);
    (arena, picture, folder, row)
}

fn draw(arena: &mut Arena, picture: EntityId, folder: EntityId, frame: u32) -> EntityId {
    let (mut edit, id) = cels::new_cel_at(arena, picture, folder, frame).unwrap();
    edit.apply(arena).unwrap();
    id
}

fn request(row: usize) -> Request {
    Request {
        tracks: vec![row],
        frames: 0..30,
        drawings: Some(12),
        motion: None,
        respace: true,
    }
}

fn apply(arena: &mut Arena, picture: EntityId, req: &Request) {
    plan(arena, picture, req)
        .unwrap()
        .edit
        .unwrap()
        .apply(arena)
        .unwrap();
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
fn reused_drawings_keep_clip_identity_blanks_and_lengths_across_save() {
    let (mut arena, picture, folder, row) = shot();
    let a = draw(&mut arena, picture, folder, 0);
    let b = draw(&mut arena, picture, folder, 3);
    let mut before = timeline(&arena, picture).unwrap().clone();
    for (at, cel) in [
        (1, None),
        (4, Some(a)),
        (6, Some(b)),
        (12, None),
        (17, Some(a)),
        (18, Some(b)),
        (23, None),
        (26, Some(a)),
    ] {
        before = anim::assign(&before, row, at, cel, picture, 30);
    }
    before.ensure_ids();
    let clips = before.tracks[row].clips_mut();
    clips[1].properties.set(editing::WANTED_CEL, "A2");
    clips[3].properties.set("artist.note", "passing pose");
    anim::set(picture, before.clone(), "Expose")
        .apply(&mut arena)
        .unwrap();

    // The first drawing after each blank stays off-grid. Later drawings
    // align to beats shared across actors, even when reusing the same cel.
    let req = Request {
        frames: 0..23,
        motion: Some(24),
        ..request(row)
    };
    let preview = plan(&arena, picture, &req).unwrap();
    assert_eq!(timeline(&arena, picture), Some(&before));
    assert_eq!((preview.drawings, preview.shifted), (6, 3));
    assert_eq!(
        preview.changes,
        [
            Change {
                row,
                from: 4,
                to: 5,
                layer: a
            },
            Change {
                row,
                from: 6,
                to: 10,
                layer: b
            },
            Change {
                row,
                from: 18,
                to: 20,
                layer: b
            },
        ]
    );
    preview.edit.unwrap().apply(&mut arena).unwrap();
    let loaded = reopen(&arena);
    assert_eq!(timeline(&loaded, picture), timeline(&arena, picture));
    let seq = timeline(&loaded, picture).unwrap();
    assert_eq!(seq.rate, Rate::FPS_60);
    let track = &seq.tracks[row];
    let edges = [0, 1, 3, 5, 10, 12, 17, 20, 23, 26, 30];
    assert_eq!(track.clips().len(), edges.len() - 1);
    for (i, w) in edges.windows(2).enumerate() {
        let mut expected = before.tracks[row].clips()[i].clone();
        expected.start = Time::from_frames(w[0], seq.rate);
        expected.duration = Time::from_frames(w[1] - w[0], seq.rate);
        assert_eq!(track.clips()[i], expected);
    }
    assert_eq!(
        editing::wanted_cels(track, seq.rate),
        [(1, "A2".to_owned())]
    );
    for (at, cel) in [
        (1, None),
        (3, Some(b)),
        (9, Some(a)),
        (10, Some(b)),
        (16, None),
        (17, Some(a)),
        (23, None),
        (26, Some(a)),
    ] {
        let view = anim::frame_view(&loaded, picture, at, None, None).unwrap();
        for id in [a, b] {
            assert_eq!(view.hidden.contains(&id), Some(id) != cel, "frame {at}");
        }
    }
    assert_eq!(sample(track, Motion, seq.rate, 9), 8);
    assert_eq!(next(track, Drawings, seq.rate, 17), 20);
    assert_eq!(fps(track, Drawings, 23), None);
    let repeat = plan(&loaded, picture, &req).unwrap();
    assert!(repeat.edit.is_none() && repeat.changes.is_empty());
}

#[test]
fn full_rate_action_respaces_only_the_selected_beats() {
    let (mut arena, picture, folder, row) = shot();
    let a = draw(&mut arena, picture, folder, 0);
    let b = draw(&mut arena, picture, folder, 1);
    let c = draw(&mut arena, picture, folder, 2);
    let d = draw(&mut arena, picture, folder, 13);
    let mut req = Request {
        motion: Some(24),
        respace: false,
        ..request(row)
    };
    let original = timeline(&arena, picture).unwrap().tracks[row]
        .clips()
        .to_vec();
    apply(&mut arena, picture, &req);
    assert_eq!(
        timeline(&arena, picture).unwrap().tracks[row].clips(),
        original
    );
    req.respace = true;
    apply(&mut arena, picture, &req);
    let seq = timeline(&arena, picture).unwrap();
    let track = &seq.tracks[row];
    assert_eq!(
        anim::keys(track, seq.rate),
        [(0, Some(a)), (5, Some(b)), (10, Some(c)), (15, Some(d))]
    );
    assert_eq!(track.clips()[3].end(), Time::from_frames(30, seq.rate));
    req.frames = 5..15;
    req.drawings = Some(60);
    req.motion = None;
    apply(&mut arena, picture, &req);
    let seq = timeline(&arena, picture).unwrap();
    let track = &seq.tracks[row];
    assert_eq!(
        anim::keys(track, seq.rate),
        [(0, Some(a)), (5, Some(b)), (6, Some(c)), (15, Some(d))]
    );
    assert_eq!(track.clips()[2].duration, Time::from_frames(9, seq.rate));
    assert_eq!(spans(track, Drawings).unwrap().len(), 2);
    assert_eq!(fps(track, Drawings, 4), Some(12));
    assert_eq!(fps(track, Drawings, 14), None);
    assert_eq!(fps(track, Drawings, 15), Some(12));
    assert_eq!(fps(track, Motion, 6), Some(24));
}

#[test]
fn a_hold_from_the_left_counts_once_and_cannot_push_past_a_blank_or_end() {
    let (mut arena, picture, folder, row) = shot();
    let a = draw(&mut arena, picture, folder, 0);
    let b = draw(&mut arena, picture, folder, 4);
    let seq = timeline(&arena, picture).unwrap();
    let seq = anim::assign(seq, row, 5, Some(a), picture, 30);
    let before = anim::assign(&seq, row, 14, None, picture, 30);
    anim::set(picture, before.clone(), "Hold")
        .apply(&mut arena)
        .unwrap();
    let mut req = Request {
        frames: 3..13,
        ..request(row)
    };
    assert!(plan(&arena, picture, &req).is_err()); // 13 is outside the selection
    req.frames = 3..20;
    req.drawings = Some(10);
    assert!(plan(&arena, picture, &req).is_err()); // 15 would cross the blank
    assert_eq!(timeline(&arena, picture), Some(&before));
    req.drawings = Some(12);
    let ok = plan(&arena, picture, &req).unwrap();
    assert_eq!((ok.drawings, ok.shifted), (3, 2));
    ok.edit.unwrap().apply(&mut arena).unwrap();
    let seq = timeline(&arena, picture).unwrap();
    assert_eq!(
        anim::keys(&seq.tracks[row], seq.rate),
        [(0, Some(a)), (8, Some(b)), (13, Some(a)), (14, None)]
    );
}

#[test]
fn mixed_rows_are_one_undo_step_and_any_lock_blocks_the_group() {
    let (mut arena, picture, first, row) = shot();
    let (second, other) = actor(&mut arena, picture);
    for folder in [first, second] {
        draw(&mut arena, picture, folder, 0);
        draw(&mut arena, picture, folder, 1);
    }
    let before = timeline(&arena, picture).unwrap().clone();
    let last = anim::cel_at(&before.tracks[other], before.rate, 1).unwrap();
    let req = Request {
        tracks: vec![row, other],
        motion: Some(30),
        ..request(row)
    };
    let mut locked = before.clone();
    locked.tracks[other].locked = true;
    anim::set(picture, locked.clone(), "Lock")
        .apply(&mut arena)
        .unwrap();
    assert_eq!(owner(&arena, picture, &locked.tracks[other]), Some(second));
    assert!(plan(&arena, picture, &req).is_err());
    assert_eq!(timeline(&arena, picture), Some(&locked));
    anim::set(picture, before.clone(), "Unlock")
        .apply(&mut arena)
        .unwrap();
    for id in [last, second, picture] {
        doc::set(id, picture::LOCKED, true)
            .apply(&mut arena)
            .unwrap();
        assert!(plan(&arena, picture, &req).is_err());
        doc::set(id, picture::LOCKED, false)
            .apply(&mut arena)
            .unwrap();
    }
    let mut history = UndoStack::new();
    let edit = plan(&arena, picture, &req).unwrap();
    assert_eq!((edit.drawings, edit.shifted), (4, 2));
    history.apply(&mut arena, edit.edit.unwrap()).unwrap();
    assert_eq!(history.depth(), 1);
    let after = timeline(&arena, picture).unwrap().clone();
    for i in [row, other] {
        assert_eq!(anim::keys(&after.tracks[i], after.rate)[1].0, 5);
        assert_eq!(fps(&after.tracks[i], Motion, 1), Some(30));
    }
    assert!(history.undo(&mut arena).unwrap());
    assert_eq!(timeline(&arena, picture), Some(&before));
    assert!(history.redo(&mut arena).unwrap());
    assert_eq!(timeline(&arena, picture), Some(&after));
}

#[test]
fn ordinary_layer_accepts_motion_only_and_cameras_stay_on_the_project_clock() {
    let (mut arena, picture, _, row) = shot();
    let (mut create, cam) = camera::new_camera(&arena, picture, None);
    create.apply(&mut arena).unwrap();
    let seq = timeline(&arena, picture).unwrap();
    let camera = setup::track_of_layer(seq, cam).unwrap();
    let layer = seq
        .tracks
        .iter()
        .position(|t| t.kind == setup::LAYER)
        .unwrap();
    assert!(owner(&arena, picture, &seq.tracks[camera]).is_none());
    let mut req = Request {
        drawings: None,
        motion: Some(12),
        respace: false,
        ..request(row)
    };
    for tracks in [
        vec![camera],
        vec![row, camera],
        vec![row, row],
        vec![seq.tracks.len()],
    ] {
        req.tracks = tracks;
        assert!(plan(&arena, picture, &req).is_err());
    }
    req.tracks = vec![layer];
    req.drawings = Some(12);
    assert!(plan(&arena, picture, &req).is_err());
    req.drawings = None;
    req.motion = Some(61);
    assert!(plan(&arena, picture, &req).is_err());
    req.motion = Some(12);
    let before_camera = seq.tracks[camera].clone();
    apply(&mut arena, picture, &req);
    let seq = timeline(&arena, picture).unwrap();
    assert_eq!(fps(&seq.tracks[layer], Motion, 0), Some(12));
    assert_eq!(seq.tracks[camera], before_camera);
}

#[test]
fn next_cel_steps_five_frames_then_one_on_the_action_section() {
    let (mut arena, picture, folder, row) = shot();
    let a = draw(&mut arena, picture, folder, 0);
    let mut req = Request {
        respace: false,
        motion: Some(12),
        ..request(row)
    };
    apply(&mut arena, picture, &req);
    let (mut add, b, at) = cels::new_cel_with_frame(&arena, picture, folder, 0).unwrap();
    assert_eq!(at, 5);
    add.apply(&mut arena).unwrap();

    req.frames = 5..14;
    req.drawings = Some(60);
    req.motion = None;
    apply(&mut arena, picture, &req);
    let (mut add, c, at) = cels::new_cel_with_frame(&arena, picture, folder, 5).unwrap();
    assert_eq!(at, 6);
    add.apply(&mut arena).unwrap();
    let seq = timeline(&arena, picture).unwrap();
    let track = &seq.tracks[row];
    assert_eq!(
        anim::keys(track, seq.rate),
        [(0, Some(a)), (5, Some(b)), (6, Some(c))]
    );
    assert_eq!(fps(track, Drawings, 4), Some(12));
    assert_eq!(fps(track, Drawings, 5), None);
    assert_eq!(fps(track, Motion, 6), Some(12));
    assert_eq!(next(track, Drawings, seq.rate, 14), 15); // original grid resumes
    req.drawings = Some(0);
    assert!(plan(&arena, picture, &req).unwrap().edit.is_none());
}

#[test]
fn composite_holds_only_actor_motion_and_obeys_action_cuts() {
    use crate::anim::motion::{self, Ease};
    let (mut arena, picture, folder, row) = shot();
    let hero = draw(&mut arena, picture, folder, 0);
    let background = timeline(&arena, picture)
        .unwrap()
        .tracks
        .iter()
        .find_map(setup::track_layer)
        .unwrap();
    let rate = Rate::new(60, 1);
    let at = |frame| Time::from_frames(i64::from(frame), rate);
    for id in [hero, background, folder] {
        for frame in [0, 25] {
            motion::key(
                &arena,
                id,
                at(frame),
                &[
                    (motion::POSITION_X, f64::from(frame)),
                    (motion::OPACITY, f64::from(frame) / 25.),
                ],
                Ease::Linear,
            )
            .apply(&mut arena)
            .unwrap();
        }
    }
    let mut req = request(row);
    req.motion = Some(12);
    req.respace = false;
    apply(&mut arena, picture, &req);
    req.frames = 10..18;
    req.motion = Some(0);
    req.drawings = Some(60);
    apply(&mut arena, picture, &req);
    let arena = reopen(&arena);
    for (frame, expected) in [
        (1, 0),
        (3, 0),
        (5, 5),
        (9, 5),
        (10, 10),
        (11, 11),
        (17, 17),
        (18, 18),
        (19, 18),
        (20, 20),
        (24, 20),
    ] {
        let view = anim::frame_view(&arena, picture, frame, None, None).unwrap();
        for (id, x) in [(hero, expected), (folder, expected), (background, frame)] {
            let pose = motion::pose(&arena, id, at(frame), [16, 9]).unwrap();
            assert!(
                (pose.position[0] - x as f32).abs() < 1e-4,
                "{frame} {x} {pose:?}"
            );
            let got = view
                .moves
                .iter()
                .find(|a| a.0 == id)
                .map_or(0., |p| -p.1[4]);
            assert!((got - x as f32).abs() < 1e-4);
            assert!((view.opacity_of(id).unwrap() - frame as f32 / 25.).abs() < 1e-4);
        }
    }
}

#[test]
fn add_key_at_a_held_pose_preserves_raw_transform_keys_and_master_opacity() {
    use crate::anim::motion::{self, Ease};
    let (mut arena, picture, folder, row) = shot();
    let at = |i| Time::from_frames(i, Rate::FPS_60);
    for (frame, x, alpha) in [(0, 0., 0.1), (4, 43., 0.3), (10, 100., 0.9)] {
        motion::key(
            &arena,
            folder,
            at(frame),
            &[(motion::POSITION_X, x), (motion::OPACITY, alpha)],
            Ease::Linear,
        )
        .apply(&mut arena)
        .unwrap();
    }
    let mut req = request(row);
    req.respace = false;
    req.motion = Some(12);
    apply(&mut arena, picture, &req);
    let mut pose = motion::pose(&arena, folder, at(4), [16, 9]).unwrap();
    assert!(pose.position[0].abs() < 1e-4);
    pose.position[0] = 21.;
    pose.opacity = Some(0.6);
    let mut edit = motion::key_pose(&arena, folder, at(4), &pose, Ease::Linear);
    edit.apply(&mut arena).unwrap();
    let keys = arena
        .get_by_id(folder)
        .unwrap()
        .ext::<sue_model::Animation>()
        .unwrap();
    let find = |curve, frame| {
        keys.channel(curve)
            .unwrap()
            .keys()
            .iter()
            .find(|k| k.time == at(frame))
            .unwrap()
            .value
    };
    assert!((find(motion::POSITION_X, 0) - 21.).abs() < 1e-4);
    assert!((find(motion::POSITION_X, 4) - 43.).abs() < 1e-4);
    assert!((find(motion::OPACITY, 0) - 0.1).abs() < 1e-4);
    assert!((find(motion::OPACITY, 4) - 0.6).abs() < 1e-4);
    let seen = motion::pose(&arena, folder, at(4), [16, 9]).unwrap();
    assert!((seen.position[0] - 21.).abs() < 1e-4);
    assert!((seen.opacity.unwrap() - 0.6).abs() < 1e-4);
}
