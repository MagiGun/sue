use super::*;
use crate::{
    anim::{cadence, motion, setup},
    panels::tool_property::world::Action,
};
use sue_core::Rate;

fn at(frame: i64) -> Time {
    Time::from_frames(frame, Rate::FPS_60)
}

fn timeline(paint: &mut SuePaint, cx: &mut AppletContext<'_>, layer: EntityId) -> cadence::Request {
    let picture = paint.picture().unwrap();
    let make = setup::create_timeline(
        &cx.world.arena,
        picture,
        60,
        20,
        &setup::Settings::named("Action"),
    );
    assert!(SuePaint::apply(cx, make));
    let seq = anim::timeline(&cx.world.arena, picture).unwrap();
    let row = setup::track_of_layer(seq, layer).unwrap();
    let request = cadence::Request {
        tracks: vec![row],
        frames: 0..10,
        drawings: None,
        motion: Some(12),
        respace: false,
    };
    let change = cadence::plan(&cx.world.arena, picture, &request)
        .unwrap()
        .edit
        .unwrap();
    assert!(SuePaint::apply(cx, change));
    paint.timeline_on = true;
    paint.doc_mut().unwrap().frame = 7;
    assert_eq!(paint.timeline_time_3d(&cx.world.arena), Some(at(7)));
    request
}

#[test]
fn pose_gesture_edits_the_displayed_tick_and_protects_the_raw_pose() {
    crate::scan::tests::with_actor(false, |paint, cx, target| {
        let id = target.layer;
        timeline(paint, cx, id);
        paint.key_figure(cx);
        assert_eq!(motion::key_times(&cx.world.arena, id), [at(5)]);
        let original = paint.figure_now(&cx.world.arena, id).unwrap();
        let mut raw = original.clone();
        raw.pose.0[6][0] = -47.;
        raw.place.position[0] += 0.5;
        let key = actor::key(&cx.world.arena, id, at(7), &raw, motion::Ease::Linear).unwrap();
        assert!(SuePaint::apply(cx, key));
        let mut shown = original.clone();
        shown.pose.0[6][0] = -76.;
        let depth = cx.history.depth();
        paint.preview_pose(cx, id, &shown.pose, None);
        // The unmodified placement must come from the displayed tick too.
        assert_eq!(
            paint.preview_figure(&cx.world.arena),
            Some((id, shown.clone()))
        );
        paint.finish_pose(cx, id, &original.pose, Vec::new(), None);
        assert_eq!(cx.history.depth(), depth + 1);
        assert_eq!(paint.figure_now(&cx.world.arena, id), Some(shown.clone()));
        assert_eq!(actor::sample(&cx.world.arena, id, at(5)), Some(shown));
        assert_eq!(actor::sample(&cx.world.arena, id, at(7)), Some(raw));
        assert_eq!(paint.doc().unwrap().frame, 7);
        assert!(cx.undo(false).unwrap());
        assert_eq!(paint.figure_now(&cx.world.arena, id), Some(original));
    });
}

#[test]
fn seeking_within_a_hold_or_retiming_mid_drag_cancels_the_draft() {
    crate::scan::tests::with_actor(false, |paint, cx, target| {
        let id = target.layer;
        let mut request = timeline(paint, cx, id);
        paint.key_figure(cx);
        let base = paint.figure_now(&cx.world.arena, id).unwrap();
        let mut pose = base.pose.clone();
        pose.0[6][0] = -31.;
        for scrub in [true, false] {
            paint.preview_pose(cx, id, &pose, None);
            assert!(paint.preview_figure(&cx.world.arena).is_some());
            if scrub {
                paint.doc_mut().unwrap().frame = 8;
            } else {
                request.motion = Some(0);
                let change = cadence::plan(&cx.world.arena, paint.picture().unwrap(), &request)
                    .unwrap()
                    .edit
                    .unwrap();
                assert!(SuePaint::apply(cx, change));
            }
            let depth = cx.history.depth();
            assert!(paint.preview_figure(&cx.world.arena).is_none());
            paint.finish_pose(cx, id, &base.pose, Vec::new(), None);
            assert_eq!(cx.history.depth(), depth);
            assert_eq!(paint.figure_now(&cx.world.arena, id), Some(base.clone()));
        }
        // Full-rate posing immediately resumes on the exact frame.
        paint.preview_pose(cx, id, &pose, None);
        paint.finish_pose(cx, id, &base.pose, Vec::new(), None);
        assert_eq!(motion::key_times(&cx.world.arena, id), [at(5), at(8)]);
    });
}

#[test]
fn paused_pose_keys_allow_static_light_edits_but_keep_key_lighting_off() {
    crate::scan::tests::with_actor(false, |paint, cx, target| {
        let id = target.layer;
        timeline(paint, cx, id);
        paint.key_figure(cx);
        assert!(SuePaint::apply(cx, motion::enable_keyframes(id, false)));
        let command = "figure.light.key";
        let depth = cx.history.depth();
        assert!(!paint.state(command, &sue_wm::Facts::of(cx)).enabled);
        paint.run(command, cx);
        assert_eq!(cx.history.depth(), depth);
        assert!(motion::light::editable(&cx.world.arena, id));
        let still = paint.view3d_now(&cx.world.arena, id).unwrap();
        let next = three::View3D { fog: 0.5, ..still };
        paint.preview_view3d(cx, id, &next);
        paint.finish_view3d(cx, id, still, Vec::new());
        assert_eq!(cx.history.depth(), depth + 1);
        let entity = cx.world.arena.get_by_id(id).unwrap();
        assert_eq!(three::View3D::of(entity).fog, next.fog);
        assert!(motion::keyframes_paused(entity));
        assert!(!motion::light::keyed(entity));
        assert_eq!(motion::key_times(&cx.world.arena, id), [at(5)]);
        assert!(SuePaint::apply(cx, motion::enable_keyframes(id, true)));
        assert!(paint.state(command, &sue_wm::Facts::of(cx)).enabled);
    });
}

#[test]
fn light_commands_mark_a_saved_model_dirty_even_when_this_frame_looks_the_same() {
    crate::scan::tests::with_actor(false, |paint, cx, target| {
        let id = target.layer;
        timeline(paint, cx, id);
        let picture = paint.picture().unwrap();
        let still = paint.view3d_now(&cx.world.arena, id).unwrap();
        paint.bring_screen(paint.active, None, cx);
        for command in [
            "figure.light.key",
            "figure.light.hold",
            "figure.light.remove",
        ] {
            paint.saved_now(cx, picture);
            assert!(!paint.modified(paint.active));
            let depth = cx.history.depth();
            paint.run(command, cx);
            assert_eq!(cx.history.depth(), depth + 1);
            assert_eq!(paint.view3d_now(&cx.world.arena, id), Some(still));
            assert!(paint.modified(paint.active), "{command}");
        }
        paint.saved_now(cx, picture);
        paint.run("figure.light.remove", cx);
        assert!(!paint.modified(paint.active));
    });
}

#[test]
fn light_gestures_key_project_time_and_reset_or_cancel_without_baking_the_still() {
    crate::scan::tests::with_actor(false, |paint, cx, target| {
        let id = target.layer;
        timeline(paint, cx, id);
        paint.key_figure(cx);
        let still = three::View3D::of(cx.world.arena.get_by_id(id).unwrap());
        let pose = paint.figure_now(&cx.world.arena, id).unwrap();
        paint.run("figure.light.key", cx);
        let keyed = |arena: &Arena, n| motion::light::has_key(arena.get_by_id(id).unwrap(), at(n));
        assert!(keyed(&cx.world.arena, 7));
        assert!(!keyed(&cx.world.arena, 5));
        let shown = three::View3D {
            fog: 0.65,
            ambient: 0.8,
            ..still
        };
        let depth = cx.history.depth();
        paint.preview_view3d(cx, id, &shown);
        assert_eq!(paint.view3d_now(&cx.world.arena, id), Some(shown));
        assert_eq!(
            three::View3D::of(cx.world.arena.get_by_id(id).unwrap()),
            still
        );
        paint.finish_view3d(cx, id, still, Vec::new());
        assert_eq!(cx.history.depth(), depth + 1);
        assert_eq!(
            motion::light::view_at(&cx.world.arena, id, at(7)),
            Some(shown)
        );
        assert_eq!(motion::camera_at(&cx.world.arena, id, at(7)), None);
        paint.run("figure.light.hold", cx);
        assert_eq!(
            motion::light::ease_at(cx.world.arena.get_by_id(id).unwrap(), at(7)),
            Some(motion::Ease::Hold)
        );
        paint.run("figure.light.reset", cx);
        assert_eq!(paint.view3d_now(&cx.world.arena, id), Some(still));
        assert!(cx.undo(false).unwrap());
        assert_eq!(paint.view3d_now(&cx.world.arena, id), Some(shown));
        paint.preview_view3d(cx, id, &still);
        paint.doc_mut().unwrap().frame = 8;
        assert!(paint.preview_camera_3d(&cx.world.arena).is_none());
        let before = cx.history.depth();
        paint.finish_view3d(cx, id, shown, Vec::new());
        assert_eq!(cx.history.depth(), before);
        assert_eq!(paint.view3d_now(&cx.world.arena, id), Some(shown));
        paint.doc_mut().unwrap().frame = 7;
        paint.run("figure.light.remove", cx);
        assert!(!keyed(&cx.world.arena, 7));
        assert_eq!(paint.figure_now(&cx.world.arena, id), Some(pose));
    });
}

#[test]
fn selected_world_model_accepts_a_light_key_without_moving_the_camera() {
    crate::canvas::with_test_layers(Vec::new(), |paint, cx, _| {
        paint.new_world(cx);
        let world = paint.layer().unwrap();
        let picture = paint.picture().unwrap();
        let (add, model) = three::world::add_object(&cx.world.arena, picture, world, 0).unwrap();
        assert!(SuePaint::apply(cx, add));
        paint.focus_world(&cx.world.arena, world, Some(model));
        timeline(paint, cx, model);
        paint.run("figure.light.key", cx);
        assert_eq!(motion::key_times(&cx.world.arena, model), [at(0), at(7)]);
        let base = paint.view3d_now(&cx.world.arena, model).unwrap();
        let moved = three::View3D {
            intensity: 1.6,
            ..base
        };
        paint.preview_view3d(cx, model, &moved);
        paint.finish_view3d(cx, model, base, Vec::new());
        assert_eq!(paint.view3d_now(&cx.world.arena, model), Some(moved));
        assert_eq!(paint.layer(), Some(world));
        assert!(motion::key_times(&cx.world.arena, world).is_empty());
        assert!(cx.undo(false).unwrap());
        assert_eq!(paint.view3d_now(&cx.world.arena, model), Some(base));
    });
}

#[test]
fn moving_a_world_plane_uses_its_tick_but_keying_the_camera_uses_the_playhead() {
    crate::canvas::with_test_layers(Vec::new(), |paint, cx, _| {
        paint.new_world(cx);
        let world = paint.layer().unwrap();
        let picture = paint.picture().unwrap();
        let (add, plane) = three::world::add_plane(&cx.world.arena, picture, world).unwrap();
        assert!(SuePaint::apply(cx, add));
        paint.focus_world(&cx.world.arena, world, Some(plane));
        timeline(paint, cx, plane);
        paint.world_action(cx, Action::KeyMember(plane));
        assert_eq!(motion::key_times(&cx.world.arena, plane), [at(0), at(5)]);
        let before = motion::placement_at(&cx.world.arena, plane, at(7)).unwrap();
        let mut moved = before;
        moved.position[0] += 0.25;
        let depth = cx.history.depth();
        paint.world_action(cx, Action::Place(plane, moved));
        assert_eq!(cx.history.depth(), depth + 1);
        assert_eq!(
            motion::placement_at(&cx.world.arena, plane, at(7)),
            Some(moved)
        );
        assert_eq!(
            motion::placement_at(&cx.world.arena, plane, at(0)),
            Some(before)
        );
        assert_eq!(motion::key_times(&cx.world.arena, plane), [at(0), at(5)]);
        assert!(cx.undo(false).unwrap());
        assert_eq!(
            motion::placement_at(&cx.world.arena, plane, at(7)),
            Some(before)
        );
        paint.world_action(cx, Action::Key);
        assert_eq!(motion::key_times(&cx.world.arena, world), [at(0), at(7)]);
    });
}
