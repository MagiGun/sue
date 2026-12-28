use super::*;
use sue_core::{ReversibleTransaction, txn::Rename};

struct Scene {
    arena: Arena,
    picture: EntityId,
    tracks: Vec<usize>,
    a: EntityId,
    b: EntityId,
    c: EntityId,
}

fn bytes(arena: &Arena) -> Vec<u8> {
    let mut out = sue_core::codec::Writer::new();
    arena.encode(&mut out);
    out.into_bytes()
}

impl Scene {
    // The first column reads A A x x B B B B B A ... and the second
    // holds C through the whole sheet. All frame indices are zero based.
    fn new() -> Self {
        let mut arena = Arena::new();
        let (mut make, picture) = doc::create(&doc::NewPicture {
            width: 16,
            height: 16,
            ..Default::default()
        })
        .unwrap();
        make.apply(&mut arena).unwrap();
        let (mut add, first, x) = anim::add_folder(&arena, picture, None);
        add.apply(&mut arena).unwrap();
        let (mut add, second, y) = anim::add_folder(&arena, picture, None);
        add.apply(&mut arena).unwrap();
        let mut cel = |folder, frame| {
            let (mut add, id) = anim::new_cel(&arena, picture, folder, frame).unwrap();
            add.apply(&mut arena).unwrap();
            id
        };
        let (a, b, c) = (cel(first, 0), cel(first, 4), cel(second, 0));
        let sequence = timeline(&arena, picture).unwrap();
        let changed = anim::assign(sequence, x, 2, None, picture, 24);
        let changed = anim::assign(&changed, x, 9, Some(a), picture, 24);
        anim::set(picture, changed, "Fixture")
            .apply(&mut arena)
            .unwrap();
        Self {
            arena,
            picture,
            tracks: vec![x, y],
            a,
            b,
            c,
        }
    }

    fn pick(&self, from: u32, to: u32) -> Selection {
        Selection::dragged(vec![self.tracks[0]], from, to)
    }

    // Four different drawings on ones and a held drawing in the next
    // column. Both are under two ordinary folders, beside an unrelated row.
    fn nested(rate: Rate) -> (Self, usize) {
        let mut s = Self::new();
        let picture = s.picture;
        let mut seq = timeline(&s.arena, picture).unwrap().clone();
        let (x, y) = (s.tracks[0], s.tracks[1]);
        let first = anim::track_folder(&seq.tracks[x]).unwrap();
        let second = anim::track_folder(&seq.tracks[y]).unwrap();
        let (mut wrap, inner) = doc::new_folder(&s.arena, picture, Some(first), true);
        wrap.apply(&mut s.arena).unwrap();
        doc::set_folder(&s.arena, second, Some(inner))
            .unwrap()
            .apply(&mut s.arena)
            .unwrap();
        let (mut wrap, outer) = doc::new_folder(&s.arena, picture, Some(inner), true);
        wrap.apply(&mut s.arena).unwrap();
        let (mut add, other) = doc::new_folder(&s.arena, picture, None, false);
        add.apply(&mut s.arena).unwrap();
        seq.rate = rate;
        seq.tracks[x].clips_mut().clear();
        seq = anim::assign(&seq, x, 0, Some(s.a), picture, 4);
        seq = anim::assign(&seq, x, 1, Some(s.b), picture, 4);
        seq = anim::assign(&seq, y, 0, Some(s.c), picture, 4);
        let row = seq.tracks.len();
        for (name, layer) in [("Head", inner), ("Character", outer), ("Set", other)] {
            seq.tracks.push(setup::layer_track(name, layer, rate, 4));
        }
        doc::set(picture, LENGTH, 4_i64)
            .apply(&mut s.arena)
            .unwrap();
        anim::set(picture, seq, "Fixture")
            .apply(&mut s.arena)
            .unwrap();
        for frame in 2..4 {
            let (mut add, _) = anim::new_cel(&s.arena, picture, first, frame).unwrap();
            add.apply(&mut s.arena).unwrap();
        }
        (s, row)
    }

    fn at(&self, col: usize, frame: u32) -> Option<EntityId> {
        let sequence = timeline(&self.arena, self.picture).unwrap();
        anim::cel_at(&sequence.tracks[self.tracks[col]], sequence.rate, frame)
    }

    fn keys(&self, col: usize) -> Vec<(u32, Option<EntityId>)> {
        let sequence = timeline(&self.arena, self.picture).unwrap();
        anim::keys(&sequence.tracks[self.tracks[col]], sequence.rate)
    }

    // One history entry per command, including ripple edits which grow
    // the timeline. Reapply it so the caller can inspect the new keys.
    fn edit(&mut self, pick: Selection, command: Command, clipboard: &Frames) -> Selection {
        let before = bytes(&self.arena);
        let (edit, result) = change(&self.arena, self.picture, &pick, command, clipboard).unwrap();
        let mut edit = edit.unwrap();
        edit.apply(&mut self.arena).unwrap();
        let after = bytes(&self.arena);
        assert_ne!(before, after);
        edit.revert(&mut self.arena).unwrap();
        assert_eq!(bytes(&self.arena), before);
        edit.apply(&mut self.arena).unwrap();
        assert_eq!(bytes(&self.arena), after);
        result
    }
}

#[test]
fn a_shorter_one_frame_hold_ends_exactly_at_the_next_drawing() {
    let mut s = Scene::new();
    let rate = Rate::new(23, 1);
    let seq = anim::retimed(timeline(&s.arena, s.picture).unwrap(), rate, 24);
    let i = s.tracks[0];
    let start = Time::from_frames(3, rate);
    let end = Time::from_frames(4, rate);
    assert!(end - start < Time::from_frames(1, rate));
    let check = |row: &Track| {
        let clip = row.clips().iter().find(|c| c.start == start).unwrap();
        assert_eq!(clip.end(), end);
        assert_eq!(row.at(end).count(), 1);
    };
    let assigned = anim::assign(&seq, i, 3, Some(s.a), s.picture, 24);
    check(&assigned.tracks[i]);
    let mut mouth = seq.tracks[i].clone();
    assert!(anim::editing::replace_cels(
        &mut mouth,
        rate,
        24,
        &[(3, s.a)],
        4,
        s.picture,
    ));
    check(&mouth);
    anim::set(s.picture, seq, "Fixture")
        .apply(&mut s.arena)
        .unwrap();
    s.edit(s.pick(3, 3), Command::Assign(s.a), &Frames::default());
    check(&timeline(&s.arena, s.picture).unwrap().tracks[i]);
}

#[test]
fn repeat_and_copy_agree_on_the_first_frame_after_the_insert() {
    let mut s = Scene::new();
    let rate = Rate::new(13, 1);
    let mut seq = anim::retimed(timeline(&s.arena, s.picture).unwrap(), rate, 24);
    let i = s.tracks[0];
    seq.tracks[i].clips_mut().clear();
    seq = anim::assign(&seq, i, 0, Some(s.a), s.picture, 24);
    seq = anim::assign(&seq, i, 7, Some(s.b), s.picture, 24);
    anim::set(s.picture, seq, "Fixture")
        .apply(&mut s.arena)
        .unwrap();
    s.edit(
        s.pick(0, 6),
        Command::Repeat(Cycle {
            copies: 1,
            ping_pong: false,
        }),
        &Frames::default(),
    );
    // At 13 fps two rounded spans of seven end one flick after frame 14.
    let row = &timeline(&s.arena, s.picture).unwrap().tracks[i];
    assert_eq!(
        row.clips().last().unwrap().start,
        Time::from_frames(14, rate)
    );
    assert_eq!(s.at(0, 14), Some(s.b));
    let clip = copy(&s.arena, s.picture, &s.pick(14, 14)).unwrap();
    s.edit(s.pick(2, 2), Command::Paste, &clip);
    assert_eq!(s.at(0, 2), Some(s.b));
    assert_eq!(s.at(0, 3), Some(s.a));
}

#[test]
fn an_old_shifted_key_is_one_boundary_for_copy_paste_assign_and_unassign() {
    for drift in [-1, 1] {
        let mut s = Scene::new();
        let i = s.tracks[0];
        let mut seq = timeline(&s.arena, s.picture).unwrap().clone();
        let row = &mut seq.tracks[i];
        let key = row
            .clips_mut()
            .iter_mut()
            .find(|c| c.source == s.b)
            .unwrap();
        key.start = key.start + Time(drift);
        anim::update_holds(row, seq.rate, 24);
        // One flick before a boundary belongs to the preceding frame.
        // A later instant stays in the frame that just began.
        let shown = if drift < 0 { 3 } else { 4 };
        assert_eq!(anim::cel_at(&seq.tracks[i], seq.rate, shown), Some(s.b));
        assert_eq!(anim::cel_at(&seq.tracks[i], seq.rate, shown - 1), None);
        let assigned = anim::assign(&seq, i, shown, Some(s.a), s.picture, 24);
        assert_eq!(assigned.tracks[i].clips().len(), 4);
        assert_eq!(
            anim::cel_at(&assigned.tracks[i], seq.rate, shown),
            Some(s.a)
        );
        let removed = anim::unassign(&seq, i, shown, 24);
        assert_eq!(removed.tracks[i].clips().len(), 3);
        anim::set(s.picture, seq, "Fixture")
            .apply(&mut s.arena)
            .unwrap();
        let clip = copy(&s.arena, s.picture, &s.pick(shown, shown)).unwrap();
        s.edit(s.pick(shown - 1, shown - 1), Command::Paste, &clip);
        assert_eq!(s.at(0, shown - 1), Some(s.b));
        assert_eq!(s.at(0, shown), Some(s.b));
        assert_eq!(s.keys(0).iter().filter(|k| k.0 == shown).count(), 1);
    }
}

#[test]
fn filling_or_blanking_a_rectangle_restores_the_old_hold_below_it() {
    let mut s = Scene::new();
    let pick = Selection::dragged(s.tracks.clone(), 5, 1);
    let empty = Frames::default();
    s.edit(pick.clone(), Command::FillDown, &empty);
    assert_eq!(s.keys(0), [(0, Some(s.a)), (6, Some(s.b)), (9, Some(s.a))]);
    assert_eq!(s.keys(1), [(0, Some(s.c))]);
    s.edit(pick, Command::Blank, &empty);
    for col in 0..2 {
        assert!(s.at(col, 0).is_some());
        assert!((1..=5).all(|f| s.at(col, f).is_none()));
    }
    assert_eq!(s.at(0, 6), Some(s.b));
    assert_eq!(s.at(1, 6), Some(s.c));
}

#[test]
fn step_timing_counts_holds_once_and_moves_only_the_selected_columns() {
    for step in 1..=3 {
        let mut s = Scene::new();
        let other = s.keys(1);
        let timed = s.edit(s.pick(1, 5), Command::Step(step), &Frames::default());
        assert_eq!(timed.span(), 3 * step);
        assert_eq!(
            s.keys(0),
            [
                (0, Some(s.a)),
                (1, Some(s.a)),
                (1 + step, None),
                (1 + 2 * step, Some(s.b)),
                (4 + 3 * step, Some(s.a))
            ]
        );
        assert_eq!(s.keys(1), other);
        assert_eq!(
            length(&s.arena, s.picture),
            24 + (3 * step).saturating_sub(5)
        );
        let (again, _) = change(
            &s.arena,
            s.picture,
            &timed,
            Command::Step(step),
            &Frames::default(),
        )
        .unwrap();
        assert!(again.is_none());
    }
}

#[test]
fn twos_extend_shared_folder_clips_once_and_undo_with_the_drawings() {
    for fps in [24, 13] {
        let (mut s, row) = Scene::nested(Rate::new(fps, 1));
        let drawings = [0, 1, 2, 3].map(|frame| s.at(0, frame).unwrap());
        assert_eq!(drawings.into_iter().collect::<BTreeSet<_>>().len(), 4);
        let pick = Selection::dragged(s.tracks.clone(), 0, 3);
        let timed = s.edit(pick, Command::Step(2), &Frames::default());
        assert_eq!(timed.end, 8);
        assert_eq!(length(&s.arena, s.picture), 8);
        let seq = timeline(&s.arena, s.picture).unwrap();
        let end = |i: usize| seq.tracks[i].clips()[0].end();
        assert_eq!(end(row), Time::from_frames(8, seq.rate));
        assert_eq!(end(row + 1), end(row));
        assert_eq!(end(row + 2), Time::from_frames(4, seq.rate));
        for frame in 0..8 {
            let drawing = drawings[frame as usize / 2];
            assert_eq!(s.at(0, frame), Some(drawing));
            assert_eq!(s.at(1, frame), Some(s.c));
            let view = anim::frame_view(&s.arena, s.picture, frame, None, None).unwrap();
            assert!(!view.hidden.contains(&drawing));
            for i in [row, row + 1] {
                assert!(
                    !view
                        .hidden
                        .contains(&setup::track_layer(&seq.tracks[i]).unwrap())
                );
            }
        }
    }
}

#[test]
fn imported_frames_extend_only_full_length_parents_and_respect_trims_and_locks() {
    for mode in ["open", "locked", "trimmed", "locked layer"] {
        let (mut s, row) = Scene::nested(Rate::new(13, 1));
        let mut seq = timeline(&s.arena, s.picture).unwrap().clone();
        let outer = &mut seq.tracks[row + 1];
        match mode {
            "locked" => outer.locked = true,
            "trimmed" => outer.clips_mut()[0].duration = Time::from_frames(3, seq.rate),
            "locked layer" => doc::set(setup::track_layer(outer).unwrap(), picture::LOCKED, true)
                .apply(&mut s.arena)
                .unwrap(),
            _ => {}
        }
        anim::set(s.picture, seq, "Fixture")
            .apply(&mut s.arena)
            .unwrap();
        let before = bytes(&s.arena);
        let frame = doc::raster(&s.arena, s.a).unwrap().clone();
        let count = if mode == "locked layer" { 2 } else { 6 };
        let result = anim::import_frames(
            &s.arena,
            s.picture,
            Some(s.a),
            "Pencil",
            &vec![frame; count],
            13.,
        );
        if mode != "open" {
            assert!(result.is_err(), "{mode}");
            assert_eq!(bytes(&s.arena), before);
            continue;
        }
        let (mut edit, track) = result.unwrap();
        edit.apply(&mut s.arena).unwrap();
        let seq = timeline(&s.arena, s.picture).unwrap();
        assert_eq!(length(&s.arena, s.picture), 6);
        let folder = anim::track_folder(&seq.tracks[track]).unwrap();
        assert_eq!(
            doc::folder_of(&s.arena, folder),
            setup::track_layer(&seq.tracks[row])
        );
        assert_eq!(
            seq.tracks[row + 2].clips()[0].end(),
            Time::from_frames(4, seq.rate)
        );
        let view = anim::frame_view(&s.arena, s.picture, 5, None, None).unwrap();
        for index in [row, row + 1] {
            let parent = setup::track_layer(&seq.tracks[index]).unwrap();
            assert!(!view.hidden.contains(&parent));
            assert_eq!(
                seq.tracks[index].clips()[0].end(),
                Time::from_frames(6, seq.rate)
            );
        }
        edit.revert(&mut s.arena).unwrap();
        assert_eq!(length(&s.arena, s.picture), 4);
        assert!(s.arena.handle_of(folder).is_none());
        assert_eq!(
            timeline(&s.arena, s.picture).unwrap().tracks[row].clips()[0].end(),
            Time::from_frames(4, Rate::new(13, 1))
        );
    }
}

#[test]
fn a_locked_or_trimmed_outer_clip_prevents_partial_growth() {
    for locked in [false, true] {
        let (mut s, row) = Scene::nested(Rate::new(24, 1));
        let mut seq = timeline(&s.arena, s.picture).unwrap().clone();
        let outer = &mut seq.tracks[row + 1];
        if locked {
            outer.locked = true;
        } else {
            outer.clips_mut()[0].duration = Time::from_frames(3, seq.rate);
        }
        anim::set(s.picture, seq, "Fixture")
            .apply(&mut s.arena)
            .unwrap();
        let before = bytes(&s.arena);
        let pick = s.pick(0, 3);
        let result = change(
            &s.arena,
            s.picture,
            &pick,
            Command::Step(2),
            &Frames::default(),
        );
        assert!(result.is_err());
        assert_eq!(bytes(&s.arena), before);
        // No folder clip edit is required to change an exposure in place.
        assert!(
            change(
                &s.arena,
                s.picture,
                &s.pick(0, 0),
                Command::Blank,
                &Frames::default()
            )
            .is_ok()
        );
    }
}

#[test]
fn growing_sheet_paste_and_repeat_keep_the_last_exposure_visible() {
    for command in [
        Command::Paste,
        Command::Repeat(Cycle {
            copies: 1,
            ping_pong: false,
        }),
    ] {
        let (mut s, row) = Scene::nested(Rate::new(24, 1));
        let clip = copy(&s.arena, s.picture, &s.pick(0, 3)).unwrap();
        let timed = s.edit(s.pick(3, 3), command, &clip);
        assert!(timed.end > 4);
        let seq = timeline(&s.arena, s.picture).unwrap();
        assert_eq!(
            seq.tracks[row].clips()[0].end(),
            Time::from_frames(i64::from(timed.end), seq.rate)
        );
    }
}

#[test]
fn sparse_columns_share_a_cut_and_never_gain_a_phantom_exposure_at_the_end() {
    let mut s = Scene::new();
    let all = Selection::dragged(s.tracks.clone(), 0, 23);
    let timed = s.edit(all, Command::Step(2), &Frames::default());
    assert_eq!(timed.end, 8);
    assert_eq!(
        s.keys(0),
        [(0, Some(s.a)), (2, None), (4, Some(s.b)), (6, Some(s.a))]
    );
    assert_eq!(s.keys(1), [(0, Some(s.c))]);
    assert_eq!(length(&s.arena, s.picture), 24);
    for step in [0, u32::MAX] {
        assert!(
            change(
                &s.arena,
                s.picture,
                &timed,
                Command::Step(step),
                &Frames::default()
            )
            .is_err()
        );
    }
}

#[test]
fn typed_names_resolve_within_the_column_and_preserve_reserved_literals() {
    let mut s = Scene::new();
    let empty = Frames::default();
    Rename::new(s.b, "x").apply(&mut s.arena).unwrap();
    s.edit(s.pick(1, 1), Command::Name("'x".into()), &empty);
    assert_eq!(s.at(0, 1), Some(s.b));
    s.edit(s.pick(1, 1), Command::Name("x".into()), &empty);
    assert_eq!(s.at(0, 1), None);
    s.edit(s.pick(1, 1), Command::Name("|".into()), &empty);
    assert_eq!(s.at(0, 1), Some(s.a));
    Rename::new(s.a, "x").apply(&mut s.arena).unwrap();
    assert!(
        change(
            &s.arena,
            s.picture,
            &s.pick(1, 1),
            Command::Name("'x".into()),
            &empty
        )
        .is_err()
    );
    s.edit(s.pick(1, 1), Command::Assign(s.b), &empty);
    assert_eq!(s.at(0, 1), Some(s.b));
}

#[test]
fn paste_and_repeat_keep_linked_drawings_blank_plans_and_the_next_hold() {
    let mut s = Scene::new();
    s.edit(
        s.pick(2, 2),
        Command::Name("  Walk 3  ".into()),
        &Frames::default(),
    );
    let block = Selection::dragged(s.tracks.clone(), 1, 5);
    let clip = copy(&s.arena, s.picture, &block).unwrap();
    assert!(can_paste(&clip));
    let pasted = s.edit(s.pick(10, 10), Command::Paste, &clip);
    assert_eq!(pasted, Selection::dragged(s.tracks.clone(), 10, 14));
    assert_eq!(s.at(0, 15), Some(s.a));
    let repeated = s.edit(
        pasted,
        Command::Repeat(Cycle {
            copies: 1,
            ping_pong: false,
        }),
        &clip,
    );
    assert_eq!(repeated, Selection::dragged(s.tracks.clone(), 15, 19));
    for col in 0..2 {
        for frame in 0..5 {
            assert_eq!(s.at(col, frame + 1), s.at(col, frame + 10));
            assert_eq!(s.at(col, frame + 1), s.at(col, frame + 15));
        }
    }
    let seq = timeline(&s.arena, s.picture).unwrap();
    let plans = crate::anim::editing::wanted_cels(&seq.tracks[s.tracks[0]], seq.rate);
    assert_eq!(
        plans,
        [
            (2, "Walk 3".into()),
            (11, "Walk 3".into()),
            (16, "Walk 3".into())
        ]
    );
}

#[test]
fn a_locked_column_or_drawing_rejects_the_whole_edit_before_mutating_any_row() {
    let mut s = Scene::new();
    let block = Selection::dragged(s.tracks.clone(), 1, 5);
    let clip = copy(&s.arena, s.picture, &s.pick(1, 5)).unwrap();
    let foreign = Selection::dragged(vec![s.tracks[1]], 1, 1);
    assert!(change(&s.arena, s.picture, &foreign, Command::Paste, &clip).is_err());
    assert!(change(&s.arena, s.picture, &foreign, Command::Assign(s.a), &clip).is_err());
    let mut seq = timeline(&s.arena, s.picture).unwrap().clone();
    seq.tracks[s.tracks[1]].locked = true;
    let mut lock = anim::set(s.picture, seq, "Lock");
    lock.apply(&mut s.arena).unwrap();
    let before = bytes(&s.arena);
    assert!(copy(&s.arena, s.picture, &block).is_ok());
    for command in [
        Command::FillDown,
        Command::Blank,
        Command::Step(2),
        Command::Repeat(Cycle {
            copies: 1,
            ping_pong: true,
        }),
    ] {
        assert!(change(&s.arena, s.picture, &block, command, &clip).is_err());
    }
    assert_eq!(bytes(&s.arena), before);
    lock.revert(&mut s.arena).unwrap();
    doc::set(s.b, picture::LOCKED, true)
        .apply(&mut s.arena)
        .unwrap();
    // A lock after a short block matters only if the edit would move it.
    let pick = s.pick(0, 1);
    assert!(change(&s.arena, s.picture, &pick, Command::Blank, &clip).is_ok());
    assert!(change(&s.arena, s.picture, &pick, Command::Step(2), &clip).is_ok());
    assert!(change(&s.arena, s.picture, &pick, Command::Step(3), &clip).is_err());
    assert!(change(&s.arena, s.picture, &s.pick(10, 10), Command::Paste, &clip).is_err());
    assert!(change(&s.arena, s.picture, &s.pick(9, 9), Command::Hold, &clip).is_err());
}

#[test]
fn horizontal_clipboard_keys_do_not_replace_motion_when_pasted_as_exposures() {
    let mut s = Scene::new();
    let seq = timeline(&s.arena, s.picture).unwrap();
    let folder = anim::track_folder(&seq.tracks[s.tracks[0]]).unwrap();
    let time = Time::from_frames(3, seq.rate);
    motion::key(
        &s.arena,
        folder,
        time,
        &[(motion::POSITION_X, 7.)],
        motion::Ease::Hold,
    )
    .apply(&mut s.arena)
    .unwrap();
    let pick = s.pick(1, 5);
    let horizontal = crate::anim::editing::range::copy(&s.arena, s.picture, &pick).unwrap();
    assert_eq!(horizontal.rows[0].keys.len(), 1);
    let sheet = copy(&s.arena, s.picture, &pick).unwrap();
    assert!(sheet.rows[0].keys.is_empty());
    s.edit(s.pick(10, 10), Command::Paste, &horizontal);
    assert_eq!(motion::key_times(&s.arena, folder), [time]);
    s.edit(pick, Command::Step(3), &sheet);
    assert_eq!(motion::key_times(&s.arena, folder), [time]);
    doc::set(folder, picture::LOCKED, true)
        .apply(&mut s.arena)
        .unwrap();
    assert!(change(&s.arena, s.picture, &s.pick(1, 3), Command::Blank, &sheet).is_err());
}
