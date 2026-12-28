use super::*;
use crate::anim::editing::{self, CelPick, Selection};
use crate::canvas::with_test_layers;
use crate::doc;
use sue_model::picture;

/// Two drawings on frames 0 and 4, a blank on 7 and a plan on 9.
fn setup(paint: &mut SuePaint, cx: &mut AppletContext<'_>) -> [EntityId; 4] {
    let pic = paint.picture().unwrap();
    let make = anim::new_timeline(&cx.world.arena, pic, 12, 12);
    assert!(SuePaint::apply(cx, make));
    let row = &anim::timeline(&cx.world.arena, pic).unwrap().tracks[0];
    let folder = anim::track_folder(row).unwrap();
    let mut add = |frame| {
        let (edit, id) = anim::new_cel(&cx.world.arena, pic, folder, frame).unwrap();
        assert!(SuePaint::apply(cx, edit));
        id
    };
    let (a, b) = (add(0), add(4));
    let seq = anim::timeline(&cx.world.arena, pic).unwrap();
    let blank = anim::assign(seq, 0, 7, None, pic, 12);
    let planned = editing::assign_many(
        &blank,
        0,
        (9, 1, 1),
        &[CelPick::Wanted("C".into())],
        pic,
        12,
    );
    assert!(SuePaint::apply(cx, anim::set(pic, planned, "Plan")));
    paint.timeline_on = true;
    [pic, folder, a, b]
}

fn enabled(paint: &SuePaint, cx: &AppletContext<'_>, command: &str) -> bool {
    assert!(crate::commands::registry().has(command), "{command}");
    paint.state(command, &Facts::of(cx)).enabled
}

fn rejected(paint: &mut SuePaint, cx: &mut AppletContext<'_>, command: &str) {
    assert!(!enabled(paint, cx, command), "{command}");
    let mark = cx.history.cursor();
    let pic = paint.picture().unwrap();
    let before = anim::timeline(&cx.world.arena, pic).unwrap().clone();
    // Scripts and the timeline dispatch before consulting registry state.
    assert!(paint.anim_command(command, cx), "{command}");
    assert_eq!(mark, cx.history.cursor(), "{command}");
    assert_eq!(
        anim::timeline(&cx.world.arena, pic),
        Some(&before),
        "{command}"
    );
}

#[test]
fn delete_requires_an_actual_key_and_checks_the_hold_it_would_extend() {
    with_test_layers(vec![], |paint, cx, _| {
        let [pic, _, a, b] = setup(paint, cx);
        let delete = "anim.key.delete";
        for frame in 0..12 {
            paint.pick_timing(&cx.world.arena, 0, frame, false);
            if ![0, 4, 7, 9].contains(&frame) {
                rejected(paint, cx, delete);
                continue;
            }
            assert!(enabled(paint, cx, delete));
            paint.run(delete, cx);
            let seq = anim::timeline(&cx.world.arena, pic).unwrap();
            let keys = anim::keys(&seq.tracks[0], seq.rate);
            assert_eq!(keys.len(), 3);
            assert!(keys.iter().all(|(key, _)| *key != frame));
            assert!(cx.undo(false).unwrap());
        }
        paint.pick_timing(&cx.world.arena, 0, 4, false);
        for layer in [a, b] {
            assert!(SuePaint::apply(cx, doc::set(layer, picture::LOCKED, true)));
            rejected(paint, cx, delete);
            assert!(cx.undo(false).unwrap());
        }
        assert!(SuePaint::apply(cx, doc::set(b, picture::LOCKED, true)));
        paint.pick_timing(&cx.world.arena, 0, 7, false);
        rejected(paint, cx, delete);
        paint.pick_timing(&cx.world.arena, 0, 9, false);
        assert!(enabled(paint, cx, delete));
    });
}

#[test]
fn assignment_families_distinguish_showing_a_cel_from_moving_an_outside_layer() {
    with_test_layers(vec![(vec![0; 80 * 40 * 4], false)], |paint, cx, layers| {
        let [pic, folder, a, b] = setup(paint, cx);
        let outside = layers[0];
        let show = format!("anim.cel.show.{b}");
        let place = format!("anim.cel.place.{outside}");
        let blank = "anim.cel.show.blank";
        paint.pick_timing(&cx.world.arena, 0, 1, false);
        paint.doc_mut().unwrap().layer = Some(b);
        for bad in [
            format!("anim.cel.show.{outside}"),
            format!("anim.cel.place.{folder}"),
            format!("anim.cel.show.{}", EntityId::new()),
            "anim.cel.place.invalid".into(),
        ] {
            rejected(paint, cx, &bad);
        }
        let assign = ["anim.cel.assign", "anim.key.add", show.as_str()];
        for command in assign.into_iter().chain([blank, place.as_str()]) {
            assert!(enabled(paint, cx, command), "{command}");
        }
        let mut locked = anim::timeline(&cx.world.arena, pic).unwrap().clone();
        locked.tracks[0].locked = true;
        for lock in [
            anim::set(pic, locked, "Lock"),
            doc::set(a, picture::LOCKED, true),
        ] {
            assert!(SuePaint::apply(cx, lock));
            for command in assign.into_iter().chain([blank, place.as_str()]) {
                rejected(paint, cx, command);
            }
            assert_eq!(doc::folder_of(&cx.world.arena, outside), None);
            assert!(cx.undo(false).unwrap());
        }
        assert!(SuePaint::apply(cx, doc::set(b, picture::LOCKED, true)));
        for command in assign {
            rejected(paint, cx, command);
        }
        assert!(enabled(paint, cx, blank));
        assert!(cx.undo(false).unwrap());
        paint.pick_timing(&cx.world.arena, 0, 9, false);
        for command in assign.into_iter().chain([blank]) {
            paint.doc_mut().unwrap().layer = Some(b);
            assert!(enabled(paint, cx, command));
            paint.run(command, cx);
            let seq = anim::timeline(&cx.world.arena, pic).unwrap();
            assert!(editing::wanted_cels(&seq.tracks[0], seq.rate).is_empty());
            assert_eq!(
                anim::cel_at(&seq.tracks[0], seq.rate, 9),
                (command != blank).then_some(b)
            );
            assert!(cx.undo(false).unwrap());
        }
        assert!(SuePaint::apply(
            cx,
            doc::set(outside, picture::LOCKED, true)
        ));
        rejected(paint, cx, &place);
        assert!(cx.undo(false).unwrap());
        assert!(enabled(paint, cx, &place));
        paint.run(&place, cx);
        assert_eq!(doc::folder_of(&cx.world.arena, outside), Some(folder));
        let seq = anim::timeline(&cx.world.arena, pic).unwrap();
        assert_eq!(anim::cel_at(&seq.tracks[0], seq.rate, 9), Some(outside));
        assert!(cx.undo(false).unwrap());
        assert_eq!(doc::folder_of(&cx.world.arena, outside), None);
    });
}

#[test]
fn layer_clips_have_their_own_boundaries_and_reject_cel_commands() {
    with_test_layers(vec![(vec![0; 80 * 40 * 4], false)], |paint, cx, layers| {
        let [pic, _, a, _] = setup(paint, cx);
        let mut seq = anim::timeline(&cx.world.arena, pic).unwrap().clone();
        seq.tracks
            .push(anim::setup::layer_track("Bg", layers[0], seq.rate, 12));
        let seq = editing::split_clip(&seq, 1, 4, 12).unwrap();
        assert!(SuePaint::apply(cx, anim::set(pic, seq, "Split")));
        paint.pick_timing(&cx.world.arena, 1, 3, false);
        paint.anim_ui.selection_picture = Some(pic);
        paint.anim_ui.selection = Some(Selection::dragged(vec![1], 3, 4));
        for command in [
            "anim.cel.assign",
            "anim.key.add",
            "anim.key.delete",
            "anim.cel.show.blank",
        ] {
            rejected(paint, cx, command);
        }
        rejected(paint, cx, &format!("anim.cel.place.{a}"));
        assert!(enabled(paint, cx, "anim.clip.merge"));
        assert!(enabled(paint, cx, "anim.clip.first"));
        assert!(!enabled(paint, cx, "anim.clip.last"));
        paint.pick_timing(&cx.world.arena, 1, 4, false);
        assert!(!enabled(paint, cx, "anim.clip.split"));
        assert!(!enabled(paint, cx, "anim.clip.first"));
        assert!(enabled(paint, cx, "anim.clip.last"));
        assert!(SuePaint::apply(
            cx,
            doc::set(layers[0], picture::LOCKED, true)
        ));
        rejected(paint, cx, "anim.clip.last");
        rejected(paint, cx, "anim.clip.merge");
    });
}

#[test]
fn clip_states_follow_the_actual_exposure_boundaries_and_merge_selection() {
    with_test_layers(vec![], |paint, cx, _| {
        let [pic, _, a, b] = setup(paint, cx);
        let commands = [
            "anim.clip.split",
            "anim.clip.first",
            "anim.clip.last",
            "anim.clip.merge",
        ];
        for frame in 0..12 {
            paint.pick_timing(&cx.world.arena, 0, frame, false);
            let held = ![0, 4, 7, 9].contains(&frame);
            let expected = [
                held,
                held && frame < 7,
                frame < 7 && frame != 3 && frame != 6,
                false,
            ];
            assert_eq!(
                commands.map(|c| enabled(paint, cx, c)),
                expected,
                "frame {frame}"
            );
        }
        paint.pick_timing(&cx.world.arena, 0, 1, false);
        paint.anim_ui.selection_picture = Some(pic);
        paint.anim_ui.selection = Some(Selection::dragged(vec![0], 1, 5));
        assert!(commands.into_iter().all(|c| enabled(paint, cx, c)));
        assert!(SuePaint::apply(cx, doc::set(b, picture::LOCKED, true)));
        rejected(paint, cx, "anim.clip.merge");
        assert!(enabled(paint, cx, "anim.clip.split"));
        assert!(SuePaint::apply(cx, doc::set(a, picture::LOCKED, true)));
        for command in commands {
            rejected(paint, cx, command);
        }
        assert!(cx.undo(false).unwrap());
        assert!(cx.undo(false).unwrap());
        // A palette can still have the playhead it showed before a trim.
        paint.doc_mut().unwrap().frame = 12;
        for command in commands
            .into_iter()
            .chain(["anim.key.delete", "anim.cel.show.blank"])
        {
            rejected(paint, cx, command);
        }
    });
}
