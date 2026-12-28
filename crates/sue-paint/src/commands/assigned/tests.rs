use super::*;
use crate::panels::auto_action::AutoAction;
use sue_core::EntityId;

fn shot(paint: &mut SuePaint, cx: &mut AppletContext<'_>) -> (usize, EntityId, EntityId, EntityId) {
    let pic = paint.picture().unwrap();
    let (add, folder, track) = anim::add_folder(&cx.world.arena, pic, None);
    assert!(SuePaint::apply(cx, add));
    let (add, a) = anim::new_cel(&cx.world.arena, pic, folder, 0).unwrap();
    assert!(SuePaint::apply(cx, add));
    let (add, b) = anim::new_cel(&cx.world.arena, pic, folder, 8).unwrap();
    assert!(SuePaint::apply(cx, add));
    let mut seq = anim::timeline(&cx.world.arena, pic).unwrap().clone();
    for (frame, cel) in [
        (2, None),
        (3, None),
        (4, Some(a)),
        (6, Some(EntityId::default())),
    ] {
        seq = anim::assign(&seq, track, frame, cel, pic, 24);
    }
    let rate = seq.rate;
    let planned = seq.tracks[track]
        .clips_mut()
        .iter_mut()
        .find(|clip| anim::frame_index(clip.start, rate) == 3)
        .unwrap();
    planned.properties.set(anim::editing::WANTED_CEL, "A2");
    assert!(SuePaint::apply(cx, anim::set(pic, seq, "Timing")));
    paint.timeline_on = true;
    paint.pick_timing(&cx.world.arena, track, 0, false);
    paint.auto.loaded = true;
    (track, folder, a, b)
}

#[test]
fn record_drawing_steps_while_ordinary_cel_navigation_still_visits_blanks() {
    crate::canvas::with_test_layers(vec![], |paint, cx, _| {
        let (track, folder, a, b) = shot(paint, cx);
        let before = cx.history.cursor();
        paint.run("anim.cel.next", cx);
        assert_eq!(paint.doc().unwrap().frame, 2);
        assert_eq!(paint.layer(), Some(folder));
        paint.run(PREVIOUS, cx);
        assert_eq!(paint.layer(), Some(a));
        paint.run("anim.cel.lock", cx);
        assert_eq!(paint.locked_cel(&cx.world.arena), Some(a));
        paint.auto.sets = vec![AutoAction::new("Walk drawings", &[])];
        paint.auto.recording = Some(0);
        paint.run(NEXT, cx);
        assert_eq!(paint.doc().unwrap().frame, 8);
        assert_eq!(paint.layer(), Some(b));
        assert!(paint.locked_cel(&cx.world.arena).is_none());
        assert!(!paint.state(NEXT, &Facts::of(cx)).enabled);
        paint.pick_timing(&cx.world.arena, track, 10, false);
        paint.run(PREVIOUS, cx);
        assert_eq!(paint.doc().unwrap().frame, 4);
        assert_eq!(paint.layer(), Some(a));
        assert_eq!(paint.auto.sets[0].steps, [NEXT, PREVIOUS]);
        paint.auto.recording = None;
        paint.pick_timing(&cx.world.arena, track, 0, false);
        paint.play_auto(0, cx);
        assert_eq!(paint.doc().unwrap().frame, 4);
        assert_eq!(paint.layer(), Some(a));
        assert_eq!(cx.history.cursor(), before);
    });
}

#[test]
fn cleanup_rekeys_a_folder_drawing_then_advances_only_after_a_successful_merge() {
    crate::canvas::with_test_layers(vec![], |paint, cx, _| {
        let (track, folder, a, b) = shot(paint, cx);
        let pic = paint.picture().unwrap();
        paint.run("layer.folder_insert", cx);
        let cel = paint.layer().unwrap();
        assert_eq!(anim::cel_folder(&cx.world.arena, cel), Some(folder));
        paint.pick_timing(&cx.world.arena, track, 0, false);
        assert_eq!(paint.layer(), Some(a));
        paint.auto.sets = vec![AutoAction::new("Cleanup", &["layer.merge_selected", NEXT])];
        let mut seq = anim::timeline(&cx.world.arena, pic).unwrap().clone();
        seq.tracks[track].locked = true;
        assert!(SuePaint::apply(cx, anim::set(pic, seq.clone(), "Lock")));
        let before = cx.history.cursor();
        paint.play_auto(0, cx);
        assert_eq!(cx.history.cursor(), before);
        assert_eq!(paint.layer(), Some(a));
        seq.tracks[track].locked = false;
        assert!(SuePaint::apply(cx, anim::set(pic, seq, "Unlock")));
        paint.play_auto(0, cx);
        assert_eq!(paint.doc().unwrap().frame, 8);
        assert_eq!(paint.layer(), Some(b));
        let seq = anim::timeline(&cx.world.arena, pic).unwrap();
        let merged = anim::cel_at(&seq.tracks[track], seq.rate, 0).unwrap();
        assert_ne!(merged, cel);
        assert_eq!(anim::cel_folder(&cx.world.arena, merged), Some(folder));
        assert_eq!(anim::cel_at(&seq.tracks[track], seq.rate, 4), Some(merged));
    });
}

#[test]
fn a_failed_walk_or_merge_cancels_the_remaining_edits() {
    crate::canvas::with_test_layers(vec![], |paint, cx, _| {
        let (track, folder, _, b) = shot(paint, cx);
        for (frame, step, target) in [
            (2, "layer.merge_selected", folder),
            (3, "layer.merge_down", folder),
            (8, NEXT, b),
        ] {
            paint.pick_timing(&cx.world.arena, track, frame, false);
            assert!(!paint.state(step, &Facts::of(cx)).enabled);
            let before = cx.history.cursor();
            paint.auto.sets = vec![AutoAction::new("Clean up", &[step, "layer.new"])];
            paint.play_auto(0, cx);
            assert_eq!(cx.history.cursor(), before);
            assert_eq!(paint.layer(), Some(target));
            assert!(anim::is_animation_folder(&cx.world.arena, folder));
            assert!(paint.auto.queue.is_empty());
        }
    });
}
