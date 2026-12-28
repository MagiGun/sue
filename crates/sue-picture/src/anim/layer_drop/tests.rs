use super::*;
use crate::anim;
use sue_core::{ReversibleTransaction, SueFile, Time, UndoStack};
use sue_model::{Clip, Marker, Sequence, Track, Transition};

struct Shot {
    arena: Arena,
    page: EntityId,
    aside: EntityId,
    from: EntityId,
    to: EntityId,
    a: EntityId,
    b: EntityId,
    keep: EntityId,
}

fn shot() -> Shot {
    let mut arena = Arena::new();
    let (mut make, page) = doc::create(&doc::NewPicture {
        width: 8,
        height: 8,
        paper: None,
        ..Default::default()
    })
    .unwrap();
    make.apply(&mut arena).unwrap();
    anim::new_timeline(&arena, page, 13, 12)
        .apply(&mut arena)
        .unwrap();
    let from = anim::track_folder(&anim::timeline(&arena, page).unwrap().tracks[0]).unwrap();
    let [a, keep, b] = [0, 3, 6].map(|frame| {
        let (mut draw, id) = anim::cels::new_cel_at(&arena, page, from, frame).unwrap();
        draw.apply(&mut arena).unwrap();
        id
    });
    let (mut add, to, _) = anim::add_folder(&arena, page, None);
    add.apply(&mut arena).unwrap();
    for (last, length) in [(8, 12), (10, 17)] {
        if length == 17 {
            setup::create_timeline(&arena, page, 24, length, &setup::Settings::named("Second"))
                .apply(&mut arena)
                .unwrap();
        }
        let mut seq = anim::timeline(&arena, page).unwrap().clone();
        let rate = seq.rate;
        let at = |n| Time::from_frames(n, rate);
        let index = anim::track_of(&seq, from).unwrap();
        let mut row = anim::exposure_track(
            "Eyes",
            from,
            rate,
            length,
            vec![
                (0, Some(a)),
                (3, Some(keep)),
                (4, None),
                (6, Some(b)),
                (last, Some(a)),
            ],
        );
        row.properties.set("test.sheet", "Pass");
        let clips = row.clips_mut();
        clips[0].source_in = at(2);
        clips[0].link = 5;
        clips[0].properties.set("test.note", "Open");
        // A planned blank can use the same placeholder as the departing cel.
        clips[2].source = a;
        clips[2].properties.set(anim::editing::WANTED_CEL, "Close");
        seq.tracks[index] = row;
        // Neither a loose legacy row nor a foreign media clip is invalidated
        // by changing the drawing's membership in the linked folder.
        for kind in [anim::CELS, "video"] {
            let mut row = Track::new("Other", kind);
            row.locked = kind == "video";
            row.insert(Clip::new(a, at(2), at(4)));
            seq.tracks.push(row);
        }
        seq.markers.push(Marker::new(at(3), "Blink"));
        seq.ensure_ids();
        let row = &mut seq.tracks[index];
        let id = row.clips()[0].id;
        row.transitions
            .push(Transition::new("dip", at(0), at(1), 0, id));
        anim::set(page, seq, "Exposures").apply(&mut arena).unwrap();
    }
    let aside = setup::timelines(&arena, page)
        .into_iter()
        .find_map(|entry| entry.aside)
        .unwrap();
    Shot {
        arena,
        page,
        aside,
        from,
        to,
        a,
        b,
        keep,
    }
}

fn takes(shot: &Shot) -> [Sequence; 2] {
    [shot.page, shot.aside].map(|owner| anim::timeline(&shot.arena, owner).unwrap().clone())
}

fn blanked(shot: &Shot, slots: &[usize]) -> [Sequence; 2] {
    let mut expected = takes(shot);
    for seq in &mut expected {
        let row = anim::track_of(seq, shot.from).unwrap();
        for &slot in slots {
            let clip = &mut seq.tracks[row].clips_mut()[slot];
            clip.source = shot.page;
            clip.properties.set(anim::BLANK, true);
        }
    }
    expected
}

#[test]
fn leaving_a_folder_blanks_reuses_in_all_takes_and_preserves_the_original_holds() {
    let mut s = shot();
    let before = takes(&s);
    let expected = blanked(&s, &[0, 4]);
    let movement = anim::set_folder(&s.arena, s.a, None).unwrap();
    let mut history = UndoStack::new();
    history.apply(&mut s.arena, movement).unwrap();
    assert_eq!(doc::folder_of(&s.arena, s.a), None);
    assert_eq!(takes(&s), expected);
    let mut file = SueFile::new();
    file.set_arena(&s.arena);
    let mut opened = SueFile::from_bytes(&file.to_bytes())
        .unwrap()
        .arena(&sue_model::registry())
        .unwrap();
    setup::switch_timeline(&opened, s.page, s.aside)
        .unwrap()
        .apply(&mut opened)
        .unwrap();
    assert_eq!(anim::timeline(&opened, s.page), Some(&expected[1]));
    assert_eq!(anim::timeline(&opened, s.aside), Some(&expected[0]));
    assert!(history.undo(&mut s.arena).unwrap());
    assert_eq!(doc::folder_of(&s.arena, s.a), Some(s.from));
    assert_eq!(takes(&s), before);
    assert!(history.redo(&mut s.arena).unwrap());
    assert_eq!(takes(&s), expected);
}

#[test]
fn dropping_two_cels_together_keeps_both_changes_and_their_stacking_order() {
    let mut s = shot();
    let before = takes(&s);
    let original = picture::layers(&s.arena, s.page);
    let moving: Vec<_> = original
        .iter()
        .copied()
        .filter(|&id| id == s.a || id == s.b)
        .collect();
    let expected = blanked(&s, &[0, 3, 4]);
    let mut edit = drop_layers_at(&s.arena, s.page, &[s.b, s.a], s.to, DropPlace::Into).unwrap();
    edit.apply(&mut s.arena).unwrap();
    assert_eq!(anim::cels(&s.arena, s.page, s.to), moving);
    assert_eq!(anim::cels(&s.arena, s.page, s.from), [s.keep]);
    assert_eq!(takes(&s), expected);
    assert!(drop_layers_at(&s.arena, s.page, &moving, s.to, DropPlace::Into).is_none());
    edit.revert(&mut s.arena).unwrap();
    assert_eq!(takes(&s), before);
    assert_eq!(picture::layers(&s.arena, s.page), original);
    assert_eq!(doc::folder_of(&s.arena, s.a), Some(s.from));
    assert_eq!(doc::folder_of(&s.arena, s.b), Some(s.from));
}

#[test]
fn a_source_or_destination_lock_in_either_take_refuses_the_whole_drop() {
    let mut s = shot();
    for owner in [s.page, s.aside] {
        for folder in [s.from, s.to] {
            let mut seq = anim::timeline(&s.arena, owner).unwrap().clone();
            let index = anim::track_of(&seq, folder).unwrap();
            seq.tracks[index].locked = true;
            let mut lock = anim::set(owner, seq, "Protect");
            lock.apply(&mut s.arena).unwrap();
            assert!(anim::set_folder(&s.arena, s.a, Some(s.to)).is_none());
            assert!(drop_layer_at(&s.arena, s.page, s.a, s.to, DropPlace::Into).is_none());
            assert!(drop_layers_at(&s.arena, s.page, &[s.a, s.b], s.to, DropPlace::Into).is_none());
            lock.revert(&mut s.arena).unwrap();
        }
    }
    doc::set(s.b, picture::LOCKED, true)
        .apply(&mut s.arena)
        .unwrap();
    assert!(drop_layer_at(&s.arena, s.page, s.a, s.to, DropPlace::Into).is_some());
    assert!(drop_layers_at(&s.arena, s.page, &[s.a, s.b], s.to, DropPlace::Into).is_none());
}

#[test]
fn the_only_source_row_can_be_in_a_different_take() {
    let mut s = shot();
    let mut expected = blanked(&s, &[0, 4]);
    let row = anim::track_of(&expected[0], s.from).unwrap();
    expected[0].tracks.remove(row);
    anim::set(s.page, expected[0].clone(), "Remove active row")
        .apply(&mut s.arena)
        .unwrap();
    let original = takes(&s);
    let mut movement = drop_layer_at(&s.arena, s.page, s.a, s.to, DropPlace::Into).unwrap();
    movement.apply(&mut s.arena).unwrap();
    assert_eq!(takes(&s), expected);
    movement.revert(&mut s.arena).unwrap();
    assert_eq!(takes(&s), original);
    let mut protected = original[1].clone();
    let row = anim::track_of(&protected, s.from).unwrap();
    protected.tracks[row].locked = true;
    anim::set(s.aside, protected, "Protect")
        .apply(&mut s.arena)
        .unwrap();
    assert!(anim::set_folder(&s.arena, s.a, None).is_none());
}

#[test]
fn moving_a_whole_folder_preserves_its_keys_and_checks_locked_children() {
    let mut s = shot();
    let (mut make, group) = doc::new_folder(&s.arena, s.page, None, false);
    make.apply(&mut s.arena).unwrap();
    let original = takes(&s);
    let mut movement =
        drop_layers_at(&s.arena, s.page, &[s.from, s.a], group, DropPlace::Into).unwrap();
    movement.apply(&mut s.arena).unwrap();
    assert_eq!(doc::folder_of(&s.arena, s.a), Some(s.from));
    assert_eq!(doc::folder_of(&s.arena, s.from), Some(group));
    assert_eq!(takes(&s), original);
    movement.revert(&mut s.arena).unwrap();
    doc::set(s.a, picture::LOCKED, true)
        .apply(&mut s.arena)
        .unwrap();
    assert!(drop_layer_at(&s.arena, s.page, s.from, group, DropPlace::Into).is_none());
}
