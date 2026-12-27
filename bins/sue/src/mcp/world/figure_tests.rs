use super::tests::{call, scene};
use super::*;
use sue_core::{ReversibleTransaction, UndoStack, txn::SetProperty};

fn actor(arena: &mut Arena, pic: EntityId) -> Value {
    call(arena, pic, json!({"action":"add_model","model":"figure"}))
}

fn timeline(arena: &mut Arena, pic: EntityId) {
    setup::create_timeline(arena, pic, 23, 24, &setup::Settings::named("Action"))
        .apply(arena)
        .unwrap();
}

fn bytes(arena: &Arena) -> Vec<u8> {
    let mut out = sue_core::codec::Writer::new();
    arena.encode(&mut out);
    out.into_bytes()
}

#[test]
fn world_tool_figure_keys_capture_the_static_pose_and_keep_camera_and_placement_separate() {
    let mut arena = Arena::new();
    let pic = scene(&mut arena);
    let actor = actor(&mut arena, pic);
    let member = &actor["member"];
    let layer = id(&actor, "member").unwrap();
    let camera = id(&actor, "camera").unwrap();
    let model = figure::of_layer(&arena, layer).unwrap();
    let initial = call(
        &mut arena,
        pic,
        json!({"action":"pose","member":member,"joint":5,"bend":10}),
    );
    assert_eq!(initial["figure_keyed"], false);
    timeline(&mut arena, pic);
    call(
        &mut arena,
        pic,
        json!({"action":"key_camera","frame":2,"yaw":33}),
    );
    call(
        &mut arena,
        pic,
        json!({"action":"key_placement","member":member,"frame":3,"x":2}),
    );
    let rate = anim::timeline(&arena, pic).unwrap().rate;
    let at = |f| Time::from_frames(f, rate);
    motion::key(
        &arena,
        layer,
        at(4),
        &[(motion::OPACITY, 0.75)],
        motion::Ease::Hold,
    )
    .apply(&mut arena)
    .unwrap();
    let current = |arena: &mut Arena, frame| {
        call(
            arena,
            pic,
            json!({"action":"rig","member":member,"frame":frame}),
        )
    };
    assert_eq!(current(&mut arena, 3)["figure_keys"], json!([]));
    let model_before = arena.get_by_id(model).unwrap().clone();
    let camera_before = arena.get_by_id(camera).unwrap().clone();
    let before = bytes(&arena);
    let mut history = UndoStack::new();
    for args in [
        json!({"action":"key_figure","member":member,"frame":0,"ease":"linear"}),
        json!({"action":"pose","member":member,"frame":10,"joint":5,"bend":50,"ease":"hold"}),
        json!({"action":"key_figure","member":member,"frame":15,"preset":"Arms up"}),
    ] {
        let (edit, reply) = plan(&arena, pic, &args).unwrap();
        assert_eq!(reply["figure_keyed"], true);
        history.apply(&mut arena, edit.unwrap()).unwrap();
    }
    let start = current(&mut arena, 0);
    assert_eq!(start["joints"][5]["angles"], initial["angles"]);
    let middle = current(&mut arena, 5);
    assert_eq!(middle["figure_keys"], json!([0, 10, 15]));
    assert!(
        middle["presets"]
            .as_array()
            .unwrap()
            .contains(&json!("Arms up"))
    );
    assert!((middle["joints"][5]["angles"][0].as_f64().unwrap() - 30.).abs() < 0.001);
    assert_eq!(current(&mut arena, 14)["joints"][5]["angles"][0], 50.);
    assert_eq!(arena.get_by_id(camera).unwrap(), &camera_before);
    assert_eq!(arena.get_by_id(model).unwrap(), &model_before);
    assert_eq!(
        motion::placement_at(&arena, layer, at(3)).unwrap().position[0],
        2.
    );
    assert_eq!(
        motion::pose(&arena, layer, at(4), [64, 48])
            .unwrap()
            .opacity,
        Some(0.75)
    );
    let after = bytes(&arena);
    for _ in 0..3 {
        history.undo(&mut arena).unwrap();
    }
    assert_eq!(bytes(&arena), before);
    for _ in 0..3 {
        history.redo(&mut arena).unwrap();
    }
    assert_eq!(bytes(&arena), after);
}

#[test]
fn world_tool_figure_socket_and_parent_follow_the_requested_frame() {
    let mut arena = Arena::new();
    let pic = scene(&mut arena);
    let actor = actor(&mut arena, pic);
    let prop = call(
        &mut arena,
        pic,
        json!({"action":"add_model","model":"sphere"}),
    );
    timeline(&mut arena, pic);
    for (frame, preset) in [(0, "Stand"), (12, "Arms up")] {
        call(
            &mut arena,
            pic,
            json!({"action":"key_figure","member":actor["member"],"frame":frame,"preset":preset}),
        );
    }
    let inspect = |arena: &mut Arena, frame| {
        let list = call(arena, pic, json!({"action":"list","frame":frame}));
        list["members"]
            .as_array()
            .unwrap()
            .iter()
            .find(|entry| entry["id"] == prop["member"])
            .unwrap()
            .clone()
    };
    call(
        &mut arena,
        pic,
        json!({"action":"bind","member":prop["member"],"parent":actor["member"],"joint":7,"snap":true,"frame":12}),
    );
    let high = inspect(&mut arena, 12);
    let low = inspect(&mut arena, 0);
    assert_ne!(low["world_placement"]["y"], high["world_placement"]["y"]);
    assert_eq!(low["placement"], high["placement"]);
    for (frame, entry) in [(0, low), (12, high.clone())] {
        let rig = call(
            &mut arena,
            pic,
            json!({"action":"rig","member":actor["member"],"joint":7,"frame":frame}),
        );
        assert_eq!(rig["socket"], entry["parent_socket"]);
        for axis in ["x", "y", "z"] {
            let socket = rig["socket"][axis].as_f64().unwrap();
            let origin = entry["world_placement"][axis].as_f64().unwrap();
            assert!((socket - origin).abs() < 0.001);
        }
    }
    let args = json!({"action":"release","member":prop["member"],"frame":12});
    let mut release = plan(&arena, pic, &args).unwrap().0.unwrap();
    release.apply(&mut arena).unwrap();
    let freed = inspect(&mut arena, 0);
    assert!(freed["parent"].is_null());
    assert_eq!(freed["world_placement"]["y"], high["world_placement"]["y"]);
    release.revert(&mut arena).unwrap();
    assert_eq!(inspect(&mut arena, 12), high);
}

#[test]
fn world_tool_figure_rejects_unintended_or_invalid_edits_atomically() {
    let mut arena = Arena::new();
    let pic = scene(&mut arena);
    let actor = actor(&mut arena, pic);
    let member = &actor["member"];
    let layer = id(&actor, "member").unwrap();
    let key = json!({"action":"key_figure","member":member,"frame":0});
    assert!(plan(&arena, pic, &key).is_err());
    timeline(&mut arena, pic);
    let edit = json!({"action":"pose","member":member,"frame":4,"joint":5,"bend":30});
    assert!(plan(&arena, pic, &edit).is_err());
    call(&mut arena, pic, key.clone());
    let before = bytes(&arena);
    for invalid in [
        json!({"action":"pose","member":member,"joint":5,"bend":30}),
        json!({"action":"pose","member":member,"frame":4}),
        json!({"action":"key_figure","member":member}),
        json!({"action":"key_figure","member":member,"frame":24}),
        json!({"action":"key_figure","member":member,"frame":2,"ease":"bad"}),
        json!({"action":"key_figure","member":member,"frame":2,"twist":1}),
        json!({"action":"key_figure","member":member,"frame":2,"joint":999,"swing":10}),
        json!({"action":"key_figure","member":member,"frame":2,"preset":"unknown"}),
        json!({"action":"key_figure","member":member,"frame":2,"x":2}),
        json!({"action":"rig","member":member,"joint":999}),
    ] {
        assert!(plan(&arena, pic, &invalid).is_err(), "{invalid}");
    }
    let mut disabled = motion::enable_keyframes(layer, false);
    disabled.apply(&mut arena).unwrap();
    let rig = call(&mut arena, pic, json!({"action":"rig","member":member}));
    assert_eq!(rig["figure_keyed"], false);
    assert_eq!(rig["figure_keys"], json!([0]));
    assert!(plan(&arena, pic, &edit).is_err());
    assert!(
        plan(
            &arena,
            pic,
            &json!({"action":"pose","member":member,"preset":"Wave"})
        )
        .is_err()
    );
    disabled.revert(&mut arena).unwrap();
    for id in [
        layer,
        figure::of_layer(&arena, layer).unwrap(),
        id(&actor, "camera").unwrap(),
        pic,
    ] {
        let mut lock = SetProperty::new(id, picture::LOCKED, true);
        lock.apply(&mut arena).unwrap();
        assert!(plan(&arena, pic, &key).is_err());
        lock.revert(&mut arena).unwrap();
    }
    let mut seq = anim::timeline(&arena, pic).unwrap().clone();
    let row = setup::track_of_layer(&seq, layer).unwrap();
    seq.tracks[row].locked = true;
    let mut lock = anim::set(pic, seq, "Lock");
    lock.apply(&mut arena).unwrap();
    assert!(plan(&arena, pic, &edit).is_err());
    lock.revert(&mut arena).unwrap();
    assert_eq!(bytes(&arena), before);
}

#[test]
fn world_tool_figure_presets_animate_hands_and_time_without_moving_the_root() {
    let mut arena = Arena::new();
    let pic = scene(&mut arena);
    let actor = actor(&mut arena, pic);
    let member = &actor["member"];
    let layer = id(&actor, "member").unwrap();
    let inspect = |arena: &mut Arena, frame| {
        call(
            arena,
            pic,
            json!({"action":"rig","member":member,"frame":frame}),
        )
    };
    let args = json!({"action":"pose","member":member,"preset":"Stand","left_hand":"Pinch","right_hand":"Relaxed"});
    let answer = call(&mut arena, pic, args);
    assert_eq!(answer["right_hand"], "Relaxed");
    let (body, original) = rig(&arena, layer, None).unwrap();
    let hand = |p: &figure::Pose, side| figure::hand_from_body(&body, p, side);
    timeline(&mut arena, pic);
    call(
        &mut arena,
        pic,
        json!({"action":"key_placement","member":member,"frame":10,"x":1.5}),
    );
    call(
        &mut arena,
        pic,
        json!({"action":"key_figure","member":member,"frame":0,"ease":"hold"}),
    );
    call(
        &mut arena,
        pic,
        json!({"action":"pose","member":member,"frame":10,"right_hand":"holding"}),
    );
    let revised = call(
        &mut arena,
        pic,
        json!({"action":"pose","member":member,"frame":0,"joint":5,"bend":24}),
    );
    assert_eq!(revised["ease"], "hold");
    let held = inspect(&mut arena, 0);
    assert!(
        held["hand_presets"]
            .as_array()
            .unwrap()
            .contains(&json!("Holding"))
    );
    assert_eq!(held["figure_ease"], "hold");
    assert_eq!(held["joints"], inspect(&mut arena, 9)["joints"]);
    let t = Time::from_frames(10, anim::timeline(&arena, pic).unwrap().rate);
    let (_, end) = rig(&arena, layer, Some(t)).unwrap();
    assert_eq!(
        hand(&end.pose, figure::Side::Left),
        hand(&original.pose, figure::Side::Left)
    );
    assert_ne!(
        hand(&end.pose, figure::Side::Right),
        hand(&original.pose, figure::Side::Right)
    );
    let before = bytes(&arena);
    for request in [
        json!({"action":"key_figure","member":member,"frame":10,"preset":"Wave","left_hand":"Peace sign","right_hand":"Ouch"}),
        json!({"action":"pose","member":member,"frame":10,"left_hand":0}),
        json!({"action":"ease_figure","member":member,"frame":0}),
        json!({"action":"ease_figure","member":member,"frame":5,"ease":"linear"}),
        json!({"action":"remove_figure_key","member":member}),
        json!({"action":"remove_figure_key","member":member,"frame":2}),
    ] {
        assert!(plan(&arena, pic, &request).is_err(), "{request}");
    }
    assert!(before == bytes(&arena));
    call(
        &mut arena,
        pic,
        json!({"action":"ease_figure","member":member,"frame":0,"ease":"linear"}),
    );
    assert_eq!(inspect(&mut arena, 0)["figure_ease"], "linear");
    let tween = inspect(&mut arena, 5);
    assert!(tween["figure_ease"].is_null());
    assert_ne!(held["joints"], tween["joints"]);
    let remove = |arena: &mut Arena, frame| {
        call(
            arena,
            pic,
            json!({"action":"remove_figure_key","member":member,"frame":frame}),
        )
    };
    remove(&mut arena, 10);
    assert_eq!(held["joints"], inspect(&mut arena, 10)["joints"]);
    remove(&mut arena, 0);
    assert_eq!(inspect(&mut arena, 0)["figure_keyed"], false);
    assert_eq!(rig(&arena, layer, Some(t)).unwrap().1, original);
    assert_eq!(
        motion::placement_at(&arena, layer, t).unwrap().position[0],
        1.5
    );
}
