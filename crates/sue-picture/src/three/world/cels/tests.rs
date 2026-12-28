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

fn take(arena: &mut Arena, picture: EntityId, name: &str, fps: u32, length: u32) {
    setup::create_timeline(arena, picture, fps, length, &setup::Settings::named(name))
        .apply(arena)
        .unwrap();
}

fn aside(arena: &Arena, picture: EntityId, name: &str) -> EntityId {
    setup::timelines(arena, picture)
        .into_iter()
        .find(|entry| entry.name == name)
        .unwrap()
        .aside
        .unwrap()
}

#[test]
fn inactive_take_keeps_each_trim_its_row_and_the_shared_pose_across_undo_and_reopen() {
    use crate::anim::editing;

    let (mut arena, page, camera, plane) = scene();
    take(&mut arena, page, "Trimmed", 13, 17);
    let before = anim::timeline(&arena, page).unwrap();
    let row = setup::track_of_layer(before, plane).unwrap();
    let rate = before.rate;
    let at = |frame| Time::from_frames(frame, rate);
    let mut trimmed = editing::with_track_note(before, row, 3, Some(("Pass", 4)));
    trimmed = editing::with_track_label(&trimmed, row, 11, Some(editing::TrackLabel::ReverseSheet));
    let track = &mut trimmed.tracks[row];
    track.name = "Ink".into();
    track.clips_mut().clear();
    let mut first = Clip::new(plane, at(2), at(5) - at(2));
    first.properties.set("test.note", "Keep this drawing");
    first.link = 19;
    first.source_in = at(1);
    track.insert(first);
    // These two boundaries fall one flick after a frame starts. Preserve
    // the actual frames shown by a layer track, including frame 12.
    track.insert(Clip::new(plane, at(8) + Time(1), at(12) - at(8)));
    trimmed.ensure_ids();
    anim::set(page, trimmed.clone(), "Trim")
        .apply(&mut arena)
        .unwrap();
    let target = Placement {
        position: [0.25, 1., -2.],
        ..Default::default()
    };
    motion::key_placement(&arena, plane, at(4), &target, motion::Ease::Linear)
        .apply(&mut arena)
        .unwrap();
    // Only the inactive take has a row for this plane.
    take(&mut arena, page, "Current", 24, 6);
    let other = aside(&arena, page, "Trimmed");
    let current = anim::timeline(&arena, page).unwrap();
    let active = anim::without_track(current, setup::track_of_layer(current, plane).unwrap());
    anim::set(page, active.clone(), "Remove")
        .apply(&mut arena)
        .unwrap();

    let (edit, folder, index) = convert(&arena, page, camera, plane).unwrap();
    let mut history = UndoStack::new();
    history.apply(&mut arena, edit).unwrap();
    assert_eq!(
        anim::track_of(anim::timeline(&arena, page).unwrap(), folder),
        Some(index)
    );
    assert_eq!(held(&arena, page, folder, 5), Some(plane));
    let converted = anim::timeline(&arena, other).unwrap().clone();
    assert_eq!(anim::track_of(&converted, folder), Some(row));
    assert_eq!(setup::track_of_layer(&converted, plane), None);
    assert_eq!(converted.tracks.len(), trimmed.tracks.len());
    for (i, track) in trimmed.tracks.iter().enumerate() {
        if i != row {
            assert_eq!(&converted.tracks[i], track);
        }
    }
    assert!(history.undo(&mut arena).unwrap());
    assert_eq!(anim::timeline(&arena, page), Some(&active));
    assert_eq!(anim::timeline(&arena, other), Some(&trimmed));
    assert_eq!(world::member(&arena, plane), plane);
    assert_eq!(motion::placement_at(&arena, plane, at(4)), Some(target));
    assert!(history.redo(&mut arena).unwrap());
    assert_eq!(anim::timeline(&arena, other), Some(&converted));

    let (mut add, second, _) = new_cel(&arena, page, camera, folder, 3).unwrap();
    add.apply(&mut arena).unwrap();
    let mut saved = reopen(&arena);
    assert_eq!(held(&saved, page, folder, 4), Some(second));
    setup::switch_timeline(&saved, page, other)
        .unwrap()
        .apply(&mut saved)
        .unwrap();
    assert_eq!(anim::length(&saved, page), 17);
    let seq = anim::timeline(&saved, page).unwrap();
    let exposed = &seq.tracks[row];
    assert_eq!(seq.rate, rate);
    assert_eq!(exposed.name, "Ink");
    assert_eq!(
        editing::track_notes(exposed),
        editing::track_notes(&trimmed.tracks[row])
    );
    assert_eq!(
        editing::track_labels(exposed),
        editing::track_labels(&trimmed.tracks[row])
    );
    assert_eq!(exposed.clips()[1], trimmed.tracks[row].clips()[0]);
    assert_eq!(
        anim::keys(exposed, rate),
        [
            (0, None),
            (2, Some(plane)),
            (5, None),
            (9, Some(plane)),
            (13, None),
        ]
    );
    assert_eq!(world::member(&saved, plane), folder);
    assert_eq!(world::owner(&saved, plane), Some(camera));
    assert!(saved.relations().targets(plane, CAMERA).is_empty());
    assert_eq!(motion::placement_at(&saved, folder, at(4)), Some(target));
    for frame in 0..17 {
        let visible = !setup::off_clip(&trimmed, frame).contains(&plane);
        assert_eq!(held(&saved, page, folder, frame), visible.then_some(plane));
        let view = anim::frame_view(&saved, page, frame, None, None).unwrap();
        assert_eq!(view.hidden.contains(&plane), !visible);
        assert!(view.hidden.contains(&second));
    }
}

#[test]
fn missing_empty_and_planned_rows_remain_distinct_in_separate_takes() {
    let (mut arena, page, camera, plane) = scene();
    take(&mut arena, page, "No row", 12, 9);
    let seq = anim::timeline(&arena, page).unwrap();
    let index = setup::track_of_layer(seq, plane).unwrap();
    anim::set(page, anim::without_track(seq, index), "Remove")
        .apply(&mut arena)
        .unwrap();

    take(&mut arena, page, "Hidden", 20, 7);
    let mut hidden = anim::timeline(&arena, page).unwrap().clone();
    let index = setup::track_of_layer(&hidden, plane).unwrap();
    hidden.tracks[index].clips_mut().clear();
    anim::set(page, hidden, "Hide all")
        .apply(&mut arena)
        .unwrap();

    take(&mut arena, page, "Planned", 24, 12);
    let mut planned = anim::timeline(&arena, page).unwrap().clone();
    let index = setup::track_of_layer(&planned, plane).unwrap();
    let at = Time::from_frames(5, planned.rate);
    let end = Time::from_frames(12, planned.rate);
    let mut request = Clip::new(page, at, end - at);
    request.properties.set(anim::BLANK, true);
    request.properties.set(anim::editing::WANTED_CEL, "A2");
    planned.tracks[index].clips_mut()[0].duration = at;
    planned.tracks[index].insert(request);
    anim::set(page, planned, "Blank").apply(&mut arena).unwrap();
    let before = anim::timeline(&arena, page).unwrap();
    for frame in [4, 5, 11] {
        let view = anim::frame_view(&arena, page, frame, None, None).unwrap();
        assert_eq!(setup::off_clip(before, frame).contains(&plane), frame >= 5);
        assert_eq!(view.hidden.contains(&plane), frame >= 5);
    }
    take(&mut arena, page, "Current", 30, 4);
    let (mut edit, folder, _) = convert(&arena, page, camera, plane).unwrap();
    edit.apply(&mut arena).unwrap();
    let mut saved = reopen(&arena);
    for (name, length, frames) in [("Hidden", 7, 0), ("No row", 9, 9), ("Planned", 12, 5)] {
        let other = aside(&saved, page, name);
        setup::switch_timeline(&saved, page, other)
            .unwrap()
            .apply(&mut saved)
            .unwrap();
        let (track, rate) = row(&saved, page, folder).unwrap();
        assert_eq!(
            track.clips().last().unwrap().end(),
            Time::from_frames(i64::from(length), rate)
        );
        if name == "Planned" {
            assert_eq!(
                anim::editing::wanted_cels(track, rate),
                [(5, "A2".to_owned())]
            );
        }
        for frame in 0..length {
            assert_eq!(
                held(&saved, page, folder, frame),
                (frame < frames).then_some(plane),
                "{name} frame {frame}"
            );
            let view = anim::frame_view(&saved, page, frame, None, None).unwrap();
            assert_eq!(view.hidden.contains(&plane), frame >= frames);
        }
    }
}

#[test]
fn protected_or_ambiguous_saved_rows_reject_the_whole_conversion() {
    let (mut arena, page, camera, plane) = scene();
    let (mut wrap, parent) = doc::new_folder(&arena, page, Some(plane), true);
    wrap.apply(&mut arena).unwrap();
    take(&mut arena, page, "Earlier", 12, 9);
    take(&mut arena, page, "Current", 24, 18);
    let other = aside(&arena, page, "Earlier");
    let active = anim::timeline(&arena, page).unwrap().clone();
    let original = anim::timeline(&arena, other).unwrap().clone();
    let index = setup::track_of_layer(&original, plane).unwrap();
    let mut reject = |bad: Sequence, message: String| {
        let mut changed = anim::set(other, bad.clone(), "Saved row");
        changed.apply(&mut arena).unwrap();
        let revision = arena.revision();
        assert!(!can_convert(&arena, page, camera, plane));
        assert_eq!(convert(&arena, page, camera, plane).err(), Some(message));
        assert_eq!(arena.revision(), revision);
        assert_eq!(anim::timeline(&arena, page), Some(&active));
        assert_eq!(anim::timeline(&arena, other), Some(&bad));
        assert_eq!(doc::folder_of(&arena, plane), Some(parent));
        assert_eq!(arena.relations().targets(plane, CAMERA), [camera]);
        changed.revert(&mut arena).unwrap();
    };
    for id in [plane, parent] {
        let mut locked = original.clone();
        locked.tracks[setup::track_of_layer(&original, id).unwrap()].locked = true;
        reject(locked, tr!("timeline-locked-rows"));
    }
    let mut duplicate = original.clone();
    duplicate.tracks.push(original.tracks[index].clone());
    reject(duplicate, ambiguous());
    let mut overlap = original.clone();
    overlap.tracks[index].insert(Clip::new(
        plane,
        Time::ZERO,
        Time::from_frames(1, original.rate),
    ));
    reject(overlap, ambiguous());
    let mut outside = original.clone();
    outside.tracks[index].clips_mut()[0].start = Time::from_frames(9, original.rate);
    reject(outside, ambiguous());
    let mut unsampled = original.clone();
    let clip = &mut unsampled.tracks[index].clips_mut()[0];
    clip.start = Time(1);
    clip.duration = Time(1);
    reject(unsampled, ambiguous());
    let mut wrong = original.clone();
    wrong.tracks[index].clips_mut()[0].source = camera;
    reject(wrong, ambiguous());
    let mut unbound = original.clone();
    unbound.tracks[index].properties.remove(setup::TRACK_LAYER);
    reject(unbound, ambiguous());
    let mut legacy = original.clone();
    let mut extra = Track::new("Loose cels", anim::CELS);
    extra.insert(Clip::new(
        plane,
        Time::ZERO,
        Time::from_frames(1, original.rate),
    ));
    legacy.tracks.push(extra);
    reject(legacy.clone(), ambiguous());
    legacy.tracks.last_mut().unwrap().locked = true;
    reject(legacy, tr!("timeline-locked-rows"));
    let mut collision = original;
    collision
        .tracks
        .push(setup::camera_track("Wrong", plane, Rate::FPS_24, 9));
    reject(collision, ambiguous());
    assert!(can_convert(&arena, page, camera, plane));
}
