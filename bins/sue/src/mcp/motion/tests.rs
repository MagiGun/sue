//! Exercise the registered tool and compare the proposal with live playback.
use super::super::{Session, files::Private};
use super::*;
use sue_model::Animation;

fn shot(s: &mut Session) -> Json {
    let layer = s
        .execute(
            "sue_canvas",
            &json!({"action":"new","width":48,"height":32,"transparent":true}),
        )
        .unwrap()["layer"]
        .clone();
    s.execute(
        "sue_canvas",
        &json!({"action":"timeline","fps":60,"frames":180}),
    )
    .unwrap();
    layer
}

fn call(s: &mut Session, a: Json) -> Json {
    s.execute("sue_motion", &a).unwrap()
}

fn rejected(s: &mut Session, a: Json) {
    let before = (s.runtime.revision(), s.runtime.engine.history.depth());
    assert!(s.execute("sue_motion", &a).is_err(), "{a}");
    assert_eq!(
        (s.runtime.revision(), s.runtime.engine.history.depth()),
        before
    );
}

fn history(s: &mut Session, kind: &str) {
    assert_eq!(
        s.execute("sue_action", &json!({"kind":kind})).unwrap()["history_moved"],
        true
    );
}

#[test]
fn standalone_preview_matches_pixels_undo_redo_and_revision_guard() {
    let root = Private::new().unwrap();
    let mut s = Session::boot(&root.0, true).unwrap();
    let layer = shot(&mut s);
    s.execute(
        "sue_path",
        &json!({"layer":layer,"paths":[{"d":"M2 4 L10 4 10 12 2 12 Z","fill":"#e85342"}]}),
    )
    .unwrap();
    let inspect = |s: &mut Session| {
        s.execute("sue_inspect",&json!({"source":"canvas","frame":59,"paper":false,"samples_only":true,"samples":[[6,8],[24,12]]})).unwrap()["samples"].clone()
    };
    let list = json!({"action":"list","layer":layer,"frame":59});
    let before = call(&mut s, list.clone());
    let art = inspect(&mut s);
    assert_eq!(art[0]["rgba"], json!([232, 83, 66, 255]));
    assert_eq!(art[1]["rgba"][3], 0);
    let depth = s.runtime.engine.history.depth();
    let mut args = json!({"action":"preview","layer":layer,"frame":59,"keys":[
        {"frame":0,"x":0,"y":0,"opacity":0.5,"ease":"linear"},
        {"frame":59,"x":18,"y":4,"opacity":1,"ease":"linear"}
    ]});
    let proposal = call(&mut s, args.clone());
    assert_eq!(proposal["changed"], false);
    assert_eq!(proposal["inserted"], 6);
    assert_eq!(proposal["pose"]["x"], 18.0);
    assert_eq!(proposal["pose"]["center_x"], 24.0);
    assert_eq!(proposal["pose"]["center_y"], 16.0);
    assert_eq!(s.runtime.engine.history.depth(), depth);
    assert_eq!(inspect(&mut s), art);
    args["action"] = "apply".into();
    args["if_revision"] = proposal["revision"].clone();
    let committed = call(&mut s, args.clone());
    assert_eq!(committed["applied"], true);
    assert_eq!(s.runtime.engine.history.depth(), depth + 1);
    args["replace"] = true.into();
    args["keys"][0]["x"] = 9.into();
    rejected(&mut s, args);
    let current = call(&mut s, list.clone());
    assert_eq!(current["pose"], proposal["pose"]);
    assert_eq!(current["keys"], proposal["keys"]);
    let shifted = inspect(&mut s);
    assert_eq!(shifted[0]["rgba"][3], 0);
    assert_eq!(shifted[1]["rgba"], art[0]["rgba"]);
    history(&mut s, "undo");
    assert_eq!(inspect(&mut s), art);
    let restored = call(&mut s, list.clone());
    assert_eq!(restored["keys"], before["keys"]);
    assert_eq!(restored["keyframes_enabled"], before["keyframes_enabled"]);
    history(&mut s, "redo");
    assert_eq!(inspect(&mut s), shifted);
    assert_eq!(call(&mut s, list)["keys"], current["keys"]);
}

#[test]
fn hero_folder_samples_movement_at_twelve_and_fades_at_sixty() {
    let root = Private::new().unwrap();
    let mut s = Session::boot(&root.0, true).unwrap();
    shot(&mut s);
    let layer = s
        .execute("sue_cel", &json!({"action":"folder","name":"Hero"}))
        .unwrap()["layer"]
        .clone();
    s.execute("sue_cel", &json!({"action":"new","layer":layer,"frame":0}))
        .unwrap();
    let actors = s.execute("sue_timing", &json!({"action":"list"})).unwrap();
    let row = actors["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["owner"] == layer)
        .unwrap();
    s.execute(
        "sue_timing",
        &json!({"action":"apply","rows":[row["index"]],"start":0,"end":10,"motion":12}),
    )
    .unwrap();
    let mut args = json!({"action":"preview","layer":layer,"frame":9,"keys":[
        {"frame":0,"x":0,"rotation":0,"scale":1,"center_x":12,"center_y":8,"opacity":0,"ease":"linear"},
        {"frame":10,"x":10,"rotation":90,"scale":2,"opacity":1,"ease":"hold"}
    ]});
    let proposed = call(&mut s, args.clone());
    assert_eq!(proposed["motion_frame"], 5);
    assert_eq!(proposed["opacity_frame"], 9);
    let pose = &proposed["pose"];
    assert_eq!(pose["x"], 5.0);
    assert_eq!(pose["scale"], 1.5);
    assert_eq!(pose["rotation"], 45.0);
    assert_eq!(pose["center_x"], 12.0);
    assert_eq!(pose["center_y"], 8.0);
    assert!((pose["opacity"].as_f64().unwrap() - 0.9).abs() < 1e-6);
    args["action"] = "apply".into();
    call(&mut s, args);
    let displayed = call(&mut s, json!({"action":"list","layer":layer,"frame":9}));
    assert_eq!(displayed["pose"], *pose);
    assert_eq!(displayed["keys"][1]["frame"], 10);
    let action = call(&mut s, json!({"action":"list","layer":layer,"frame":11}));
    assert_eq!(action["motion_frame"], 11);
    assert_eq!(action["pose"]["x"], 10.0);
}

#[test]
fn long_unsorted_batch_pages_and_clears_only_named_keys_inside_the_span() {
    let root = Private::new().unwrap();
    let mut s = Session::boot(&root.0, true).unwrap();
    let layer = shot(&mut s);
    let keys: Vec<_> = (0..180)
        .rev()
        .map(|f| json!({"frame":f,"x":f,"ease":"hold"}))
        .collect();
    let depth = s.runtime.engine.history.depth();
    let done = call(&mut s, json!({"action":"apply","layer":layer,"keys":keys}));
    assert_eq!(s.runtime.engine.history.depth(), depth + 1);
    assert_eq!(done["key_count"], 180);
    assert_eq!(done["keys"].as_array().unwrap().len(), PAGE);
    assert_eq!(done["truncated"], true);
    let tail = call(
        &mut s,
        json!({"action":"list","layer":layer,"offset":done["next_offset"]}),
    );
    assert_eq!(tail["keys"][0]["frame"], PAGE);
    assert_eq!(
        tail["keys"].as_array().unwrap().last().unwrap()["frame"],
        179
    );
    assert!(tail["next_offset"].is_null());
    call(
        &mut s,
        json!({"action":"apply","layer":layer,"keys":[{"frame":6,"y":23}]}),
    );
    let mut args = json!({"action":"preview","layer":layer,"frame":6,"clear":{"start":5,"end":175,"channels":["x"]}});
    let proof = call(&mut s, args.clone());
    assert_eq!(proof["removed"], 170);
    assert_eq!(proof["key_count"], 11);
    assert_eq!(proof["pose"]["x"], 4.0);
    assert_eq!(proof["pose"]["y"], 23.0);
    assert_eq!(proof["keys"][5]["frame"], 175);
    args["action"] = "apply".into();
    let depth = s.runtime.engine.history.depth();
    assert_eq!(call(&mut s, args.clone())["keys"], proof["keys"]);
    let noop = call(&mut s, args);
    assert_eq!(noop["applied"], false);
    assert_eq!(s.runtime.engine.history.depth(), depth + 1);
    history(&mut s, "undo");
    let back = call(&mut s, json!({"action":"list","layer":layer,"frame":6}));
    assert_eq!(back["key_count"], 181);
    assert_eq!(back["pose"]["x"], 6.0);
}

#[test]
fn overwrite_is_explicit_and_preserves_manual_handles_and_unrelated_animation() {
    use motion::graph::{self, Drag, Side};
    let root = Private::new().unwrap();
    let mut s = Session::boot(&root.0, true).unwrap();
    let layer = shot(&mut s);
    let id = layer.as_str().unwrap().parse().unwrap();
    call(
        &mut s,
        json!({"action":"apply","layer":layer,"keys":[
        {"frame":0,"x":0,"ease":"smooth"},{"frame":60,"x":50,"ease":"smooth"}]}),
    );
    s.context(|cx| {
        let drag = Drag::Handle {
            start: Time::ZERO,
            side: Side::Out,
            offset: [0.1, 8.],
        };
        let change = graph::edit(cx.arena(), id, motion::POSITION_X, drag).unwrap();
        cx.apply(ArenaEdit(change))
    })
    .unwrap();
    s.context(|cx| {
        let other = motion::key(
            cx.arena(),
            id,
            Time::ZERO,
            &[("other.value", 7.)],
            Ease::Hold,
        );
        cx.apply(ArenaEdit(other))
    })
    .unwrap();
    let list = json!({"action":"list","layer":layer,"frame":15});
    let before = call(&mut s, list.clone());
    assert_eq!(before["keys"][0]["manual"], true);
    let mut patch =
        json!({"action":"apply","layer":layer,"keys":[{"frame":4,"y":30},{"frame":0,"x":10}]});
    rejected(&mut s, patch.clone());
    assert_eq!(call(&mut s, list.clone())["keys"], before["keys"]);
    patch["replace"] = true.into();
    let changed = call(&mut s, patch.clone());
    assert_eq!(changed["replaced"], 1);
    assert_eq!(changed["inserted"], 1);
    assert_eq!(changed["keys"][0]["manual"], true);
    assert_eq!(changed["keys"][0]["out"], before["keys"][0]["out"]);
    assert_eq!(
        changed["keys"][0]["incoming"],
        before["keys"][0]["incoming"]
    );
    patch["keys"] = json!([{"frame":0,"x":10,"ease":"linear"}]);
    let reset = call(&mut s, patch);
    assert_eq!(reset["keys"][0]["manual"], false);
    assert_eq!(reset["keys"][0]["ease"], "linear");
    history(&mut s, "undo");
    assert_eq!(call(&mut s, list.clone())["keys"], changed["keys"]);
    call(
        &mut s,
        json!({"action":"apply","layer":layer,"clear":{"start":0,"end":180,"channels":["x","y"]}}),
    );
    let remaining = call(&mut s, list);
    assert_eq!(remaining["key_count"], 0);
    let entity = s.runtime.engine.world.arena.get_by_id(id).unwrap();
    let anim = entity.ext::<Animation>().unwrap();
    assert_eq!(
        anim.channel("other.value").unwrap().sample(Time::ZERO),
        Some(7.0)
    );
    assert!(anim.channel(motion::POSITION_X).is_none());
    assert!(!graph::manual(entity, motion::POSITION_X, Time::ZERO));
}

#[test]
fn input_and_layer_guards_reject_the_entire_request() {
    let root = Private::new().unwrap();
    let mut s = Session::boot(&root.0, true).unwrap();
    let layer = shot(&mut s);
    let camera = s
        .execute("sue_camera2d", &json!({"action":"new_camera"}))
        .unwrap()["camera"]
        .clone();
    let add = json!({"action":"apply","layer":layer,"keys":[{"frame":1,"x":10}]});
    for (field, value) in [
        ("layer", camera),
        ("layer", json!("bad")),
        ("frame", json!(180)),
        ("offset", json!(0)),
        ("replace", json!(true)),
        ("replace", json!(0)),
        ("keys", json!([])),
        ("keys", json!(vec![json!({"frame":1,"y":5}); MAX_KEYS + 1])),
        ("clear", json!({"start":0,"end":5,"channels":["x"]})),
    ] {
        let mut invalid = add.clone();
        invalid[field] = value;
        rejected(&mut s, invalid);
    }
    for last in [
        json!({"frame":1,"y":9}),
        json!({"frame":180,"x":4}),
        json!({"frame":2.5,"x":3}),
        json!({"x":1}),
        json!({"frame":2,"ease":"hold"}),
        json!({"frame":2,"ease":"fast","x":2}),
        json!({"frame":2,"x":1e120}),
        json!({"frame":2,"y":"NaN"}),
        json!({"frame":2,"x":null}),
        json!({"frame":2,"opacity":1.1}),
        json!({"frame":2,"scale":0}),
        json!({"frame":2,"rotation":-36001}),
        json!({"frame":2,"center_y":1000001}),
        json!({"frame":2,"x":1,"replace":true}),
    ] {
        rejected(
            &mut s,
            json!({"action":"apply","layer":layer,"keys":[{"frame":1,"x":10},last]}),
        );
    }
    for clear in [
        json!({"start":4,"end":4,"channels":["x"]}),
        json!({"start":0,"end":181,"channels":["x"]}),
        json!({"start":0,"end":5,"channels":[]}),
        json!({"start":0,"end":5,"channels":["x","x"]}),
        json!({"start":0,"end":5,"channels":["x","zoom"]}),
        json!({"start":0,"end":5,"channels":["x"],"all":true}),
    ] {
        rejected(
            &mut s,
            json!({"action":"apply","layer":layer,"clear":clear}),
        );
    }
    rejected(
        &mut s,
        json!({"action":"preview","layer":layer,"clear":{"start":0,"end":2,"channels":["x"]},"replace":false}),
    );
    rejected(
        &mut s,
        json!({"action":"list","layer":layer,"replace":false}),
    );
    s.execute("sue_layer", &json!({"action":"select","layer":layer}))
        .unwrap();
    s.execute(
        "sue_action",
        &json!({"kind":"command","id":"layer.toggle.lock"}),
    )
    .unwrap();
    let locked = call(&mut s, json!({"action":"list","layer":layer}));
    assert_eq!(locked["key_count"], 0);
    assert_eq!(locked["editable"], false);
    rejected(&mut s, add.clone());
    shot(&mut s);
    rejected(&mut s, add);
}

#[test]
fn fractional_keys_and_paused_animation_are_protected_but_inspectable() {
    let root = Private::new().unwrap();
    let mut s = Session::boot(&root.0, true).unwrap();
    let layer = shot(&mut s);
    let id = layer.as_str().unwrap().parse().unwrap();
    s.context(|cx| {
        let edit = motion::key(
            cx.arena(),
            id,
            Time(1),
            &[(motion::POSITION_X, 12.)],
            Ease::Linear,
        );
        cx.apply(ArenaEdit(edit))
    })
    .unwrap();
    let list = json!({"action":"list","layer":layer});
    let raw = call(&mut s, list.clone());
    assert_eq!(raw["keys"][0]["on_frame"], false);
    assert_eq!(raw["keys"][0]["time_flicks"], 1);
    assert_eq!(raw["pose"]["x"], 12.0);
    let clear =
        json!({"action":"apply","layer":layer,"clear":{"start":0,"end":1,"channels":["x"]}});
    rejected(&mut s, clear.clone());
    rejected(
        &mut s,
        json!({"action":"apply","layer":layer,"keys":[{"frame":0,"x":20}],"replace":true}),
    );
    s.context(|cx| cx.apply(ArenaEdit(motion::enable_keyframes(id, false))))
        .unwrap();
    let paused = call(&mut s, list);
    assert_eq!(paused["keyframes_enabled"], false);
    assert_eq!(paused["keys"], raw["keys"]);
    assert_eq!(paused["pose"]["x"], 0.0);
    assert_eq!(paused["editable"], false);
    rejected(
        &mut s,
        json!({"action":"apply","layer":layer,"keys":[{"frame":2,"y":20}]}),
    );
    rejected(&mut s, clear);
    assert!(!motion::keyframes_on(
        s.runtime.engine.world.arena.get_by_id(id).unwrap()
    ));
}

#[test]
fn a_group_of_keys_moves_on_two_channels_as_one_step_or_not_at_all() {
    let root = Private::new().unwrap();
    let mut s = Session::boot(&root.0, true).unwrap();
    let layer = shot(&mut s);
    call(
        &mut s,
        json!({"action":"apply","layer":layer,"keys":[
            {"frame":0,"x":0,"y":0},{"frame":10,"x":5,"y":1,"opacity":0.5},
            {"frame":20,"x":9,"y":3},{"frame":40,"y":4}
        ]}),
    );
    let depth = s.runtime.engine.history.depth();
    let edit = |change: Json| {
        let mut body = json!({"start":10,"end":21,"channels":["x","y"]});
        body.as_object_mut()
            .unwrap()
            .extend(change.as_object().unwrap().clone());
        json!({"action":"apply","layer":layer,"move":body})
    };
    // y has a key on 40, so the pair cannot reach it on either channel.
    rejected(&mut s, edit(json!({"frames":20})));
    rejected(&mut s, edit(json!({"frames":-10})));
    rejected(&mut s, edit(json!({"first":10,"last":10})));
    rejected(&mut s, edit(json!({"frames":1,"scale":2})));
    rejected(&mut s, edit(json!({"frames":0})));
    let moved = call(&mut s, edit(json!({"first":12,"last":32})));
    assert_eq!(
        (&moved["moved"], &moved["applied"]),
        (&json!(4), &json!(true))
    );
    call(
        &mut s,
        json!({"action":"apply","layer":layer,"move":{"start":0,"end":180,"channels":["x"],"scale":2,"pivot":5}}),
    );
    assert_eq!(s.runtime.engine.history.depth(), depth + 2);
    let list = call(&mut s, json!({"action":"list","layer":layer}));
    let keys: Vec<_> = list["keys"]
        .as_array()
        .unwrap()
        .iter()
        .map(|k| {
            (
                k["channel"].as_str().unwrap(),
                k["frame"].as_i64(),
                k["value"].as_f64(),
            )
        })
        .collect();
    let key = |name, frame, value| (name, Some(frame), Some(value));
    assert_eq!(
        keys,
        [
            key("x", 0, -5.0),
            key("x", 12, 5.0),
            key("x", 32, 13.0),
            key("y", 0, 0.0),
            key("y", 12, 1.0),
            key("y", 32, 3.0),
            key("y", 40, 4.0),
            key("opacity", 10, 0.5),
        ]
    );
}
