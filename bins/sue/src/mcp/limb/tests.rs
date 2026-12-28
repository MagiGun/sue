//! Registered-tool checks against the real draft, frame view and undo stack.
use super::super::{Session, files::Private};
use super::*;

fn scene(s: &mut Session) -> [String; 3] {
    [
        json!({"action":"new","width":128,"height":96,"transparent":true}),
        json!({"action":"layer","name":"Forearm"}),
        json!({"action":"layer","name":"Glove"}),
    ]
    .map(|args| {
        s.execute("sue_canvas", &args).unwrap()["layer"]
            .as_str()
            .unwrap()
            .to_owned()
    })
}

fn request(s: &mut Session, a: &Json) -> Json {
    let depth = s.runtime.engine.history.depth();
    let reply = s.execute("sue_limb", a).unwrap();
    let edit = a["action"] == "apply";
    assert_eq!(reply["changed"], edit);
    assert_eq!(s.runtime.engine.history.depth(), depth + usize::from(edit));
    reply
}

fn reject(s: &mut Session, a: &Json) {
    let before = s.runtime.revision();
    let depth = s.runtime.engine.history.depth();
    assert!(s.execute("sue_limb", a).is_err(), "{a}");
    assert_eq!(s.runtime.revision(), before);
    assert_eq!(s.runtime.engine.history.depth(), depth);
}

fn history(s: &mut Session, kind: &str) {
    let reply = s.execute("sue_action", &json!({"kind":kind})).unwrap();
    assert_eq!(reply["history_moved"], true);
}

fn near(actual: &Json, expected: [f64; 2]) {
    for (i, n) in expected.into_iter().enumerate() {
        assert!((actual[i].as_f64().unwrap() - n).abs() < 1e-5, "{actual}");
    }
}

#[test]
fn limb_preview_matches_pixels_after_one_edit_undo_redo_and_reopen() {
    let root = Private::new().unwrap();
    let mut s = Session::boot(&root.0, true).unwrap();
    let [upper, lower, hand] = scene(&mut s);
    s.execute(
        "sue_path",
        &json!({"layer":hand,"paths":[
            {"d":"M85 21 L91 21 91 27 85 27 Z","fill":"#ff0000"}
        ]}),
    )
    .unwrap();
    let page = s.picture().unwrap();
    let discover = json!({"action":"inspect","layer":upper});
    let choices = request(&mut s, &discover);
    assert_eq!(choices["saved"], false);
    assert_eq!(choices["choice_count"], 2);
    assert!(choices.get("joints").is_none());
    let mut proposal = json!({
        "action":"preview","layer":upper,"lower":lower,"end":hand,
        "rest":[[16,24],[48,24],[80,24]],"follow":false,"frame":8,"side":64,
        "keys":[{"frame":8,"goal":[48,56],"twist":90,"ease":"linear"},
            {"frame":12,"flip":true}]
    });
    let proof = request(&mut s, &proposal);
    assert_eq!(proof["revision"], choices["revision"]);
    assert_eq!(proof["key_frames"], json!([0, 8, 12]));
    assert_eq!(proof["size"], json!([64, 48]));
    assert_eq!(proof["reached"], true);
    near(&proof["joints"][1], [16., 56.]);
    near(&proof["joints"][2], [48., 56.]);
    assert!(anim::timeline(&s.runtime.engine.world.arena, page).is_none());
    proposal.as_object_mut().unwrap().remove("side");
    proposal["action"] = "apply".into();
    proposal["if_revision"] = proof["revision"].clone();
    let made = request(&mut s, &proposal);
    assert_eq!(made["joints"], proof["joints"]);
    let live = s
        .execute(
            "sue_preview",
            &json!({"source":"canvas","side":64,"frame":8}),
        )
        .unwrap();
    assert_eq!(live["image_block"], proof["image_block"]);
    let samples = json!({"source":"canvas","paper":false,"frame":8,"samples":[[48,64],[88,24]]});
    let pixels = s.execute("sue_inspect", &samples).unwrap();
    assert_eq!(pixels["samples"][0]["rgba"], json!([255, 0, 0, 255]));
    assert_eq!(pixels["samples"][1]["rgba"][3], 0);
    history(&mut s, "undo");
    assert!(anim::timeline(&s.runtime.engine.world.arena, page).is_none());
    assert_eq!(request(&mut s, &discover)["saved"], false);
    history(&mut s, "redo");
    let read = json!({"action":"inspect","layer":hand,"frame":4});
    let mid = request(&mut s, &read);
    assert_eq!(mid["upper"], upper);
    near(&mid["goal"], [64., 40.]);
    assert_eq!(mid["twist"], 45.0);
    assert_eq!(mid["flip"], false);
    let flipped = request(
        &mut s,
        &json!({"action":"inspect","layer":lower,"frame":12}),
    );
    near(&flipped["joints"][1], [48., 24.]);
    assert_eq!(flipped["flip"], true);
    s.execute("sue_file", &json!({"action":"save","name":"Reach.sue"}))
        .unwrap();
    drop(s);
    let mut s = Session::boot(&root.0, true).unwrap();
    s.execute("sue_file", &json!({"action":"open","name":"Reach.sue"}))
        .unwrap();
    let again = request(&mut s, &read);
    assert_eq!(again["key_frames"], mid["key_frames"]);
    assert_eq!(again["joints"], mid["joints"]);
    assert_eq!(
        s.execute("sue_inspect", &samples).unwrap()["samples"],
        pixels["samples"]
    );
}

#[test]
fn limb_report_keeps_raw_key_addresses_and_previews_the_visible_tick() {
    let root = Private::new().unwrap();
    let mut s = Session::boot(&root.0, true).unwrap();
    let [upper, lower, hand] = scene(&mut s);
    s.execute(
        "sue_path",
        &json!({"layer":hand,"paths":[
            {"d":"M85 21 L91 21 91 27 85 27 Z","fill":"#ff0000"}
        ]}),
    )
    .unwrap();
    s.execute(
        "sue_canvas",
        &json!({"action":"timeline","fps":60,"frames":20}),
    )
    .unwrap();
    let rows = s.execute("sue_timing", &json!({"action":"list"})).unwrap();
    let row = rows["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["owner"] == upper)
        .unwrap();
    s.execute(
        "sue_timing",
        &json!({"action":"apply","rows":[row["index"]],
        "start":0,"end":10,"motion":12}),
    )
    .unwrap();
    let made = request(
        &mut s,
        &json!({"action":"apply","layer":upper,"lower":lower,"end":hand,
        "rest":[[16,24],[48,24],[80,24]],"follow":false,"frame":7,
        "keys":[{"frame":5,"goal":[48,56],"twist":90,"ease":"hold"},
                {"frame":7,"goal":[80,24],"twist":0,"ease":"linear"}]}),
    );
    assert_eq!(made["frame"], 7);
    assert_eq!(made["at_key"], true);
    assert_eq!(made["ease"], "linear");
    assert_eq!(made["sampled_frame"], 5);
    assert_eq!(made["sampled_at_key"], true);
    assert_eq!(made["sampled_ease"], "hold");
    near(&made["goal"], [48., 56.]);
    let proof = request(
        &mut s,
        &json!({"action":"preview","layer":hand,"frame":7,"side":64}),
    );
    assert_eq!(proof["joints"], made["joints"]);
    let live = s
        .execute(
            "sue_preview",
            &json!({"source":"canvas","side":64,"frame":7}),
        )
        .unwrap();
    assert_eq!(proof["image_block"], live["image_block"]);
    let after = request(
        &mut s,
        &json!({"action":"inspect","layer":upper,"frame":10}),
    );
    assert_eq!(after["sampled_frame"], 10);
    near(&after["goal"], [80., 24.]);
}

#[test]
fn limb_key_edits_preserve_holds_and_refuse_collisions_or_stale_replacement() {
    let root = Private::new().unwrap();
    let mut s = Session::boot(&root.0, true).unwrap();
    let [upper, lower, _] = scene(&mut s);
    s.execute(
        "sue_canvas",
        &json!({"action":"timeline","fps":13,"frames":16}),
    )
    .unwrap();
    s.execute("sue_canvas", &json!({"action":"seek","frame":3}))
        .unwrap();
    let made = request(
        &mut s,
        &json!({"action":"apply","layer":upper,"lower":lower,
        "rest":[[16,24],[48,24],[80,24]],"frame":6,
        "keys":[{"frame":0,"ease":"hold"},{"frame":6,"goal":[116,24],"flip":true}]}),
    );
    assert_eq!(made["reached"], false);
    near(&made["goal"], [116., 24.]);
    near(&made["joints"][2], [80., 24.]);
    let read = json!({"action":"inspect","layer":upper,"frame":5});
    let held = request(&mut s, &read);
    near(&held["goal"], [80., 24.]);
    assert_eq!(held["flip"], false);
    let replace = json!({"action":"apply","layer":lower,"frame":6,
        "if_revision":made["revision"],"keys":[{"frame":6,"goal":[48,56],"replace":true}]});
    let changed = request(&mut s, &replace);
    assert_eq!(changed["reached"], true);
    assert_eq!(changed["flip"], true);
    let mut stale = replace;
    stale["keys"][0]["goal"] = json!([57, 43]);
    reject(&mut s, &stale);
    for invalid in [
        json!({"keys":[{"frame":3,"goal":[55,30]},{"frame":6,"goal":[43,61]}]}),
        json!({"keys":[{"frame":4,"replace":true,"goal":[44,60]}]}),
        json!({"move_key":{"from":6,"to":0}}),
        json!({"move_key":{"from":7,"to":8}}),
        json!({"delete_key":2}),
        json!({"delete_key":6,"keys":[{"frame":8}]}),
        json!({"rest":[[10,10],[40,10],[70,10]]}),
        json!({"keys":[{"frame":1,"twist":45}]}),
    ] {
        let mut a = invalid;
        a["layer"] = upper.clone().into();
        a["action"] = "apply".into();
        reject(&mut s, &a);
    }
    let moved = request(
        &mut s,
        &json!({"action":"apply","layer":upper,"move_key":{"from":6,"to":10}}),
    );
    assert_eq!(moved["key_frames"], json!([0, 10]));
    let linear = request(
        &mut s,
        &json!({"action":"apply","layer":upper,"frame":5,
        "keys":[{"frame":0,"replace":true,"ease":"linear"}]}),
    );
    near(&linear["goal"], [64., 40.]);
    assert_eq!(linear["flip"], false);
    let removed = request(
        &mut s,
        &json!({"action":"apply","layer":upper,"delete_key":10}),
    );
    assert_eq!(removed["key_frames"], json!([0]));
    history(&mut s, "undo");
    assert_eq!(request(&mut s, &read)["joints"], linear["joints"]);
    assert_eq!(s.state(&json!({})).unwrap()["timeline"]["frame"], 3);
}

#[test]
fn limb_rejects_bad_proposals_ambiguous_tracks_and_inactive_take_locks() {
    let root = Private::new().unwrap();
    let mut s = Session::boot(&root.0, true).unwrap();
    let [upper, lower, hand] = scene(&mut s);
    s.execute(
        "sue_canvas",
        &json!({"action":"timeline","fps":12,"frames":16}),
    )
    .unwrap();
    let good = json!({"action":"apply","layer":upper,"lower":lower,"end":hand,
        "rest":[[16,24],[48,24],[80,24]],"keys":[{"frame":8,"goal":[48,56]}]});
    for patch in [
        json!({"action":"inspect"}),
        json!({"frame":16}),
        json!({"layer":"bad uuid"}),
        json!({"lower":upper}),
        json!({"end":lower}),
        json!({"side":300}),
        json!({"rest":[[16,24],[16.1,24],[80,24]]}),
        json!({"rest":[[0,0],[4,5]]}),
        json!({"keys":[{"frame":3},{"frame":3,"replace":true}]}),
        json!({"keys":[{"frame":3},{"frame":2}]}),
        json!({"keys":[{"frame":16}]}),
        json!({"keys":[{"frame":2,"goal":[12,15,8]}]}),
        json!({"keys":[{"frame":3,"ease":"bad"}]}),
        json!({"keys":[{"frame":1,"root":[1e20,20]}]}),
        json!({"keys":[{"frame":1,"flip":1}]}),
        json!({"keys":[{"frame":2,"twist":3601}]}),
        json!({"keys":[{"frame":2,"angle":5}]}),
        json!({"keys":vec![json!({"frame":1});MAX_KEYS+1]}),
    ] {
        let mut bad = good.clone();
        bad.as_object_mut()
            .unwrap()
            .extend(patch.as_object().unwrap().clone());
        reject(&mut s, &bad);
    }
    let page = s.picture().unwrap();
    let target = edit::uuid(&good, "end").unwrap();
    for id in [page, target] {
        s.context(|cx| cx.apply(ArenaEdit(doc::set(id, picture::LOCKED, true))))
            .unwrap();
        reject(&mut s, &good);
        history(&mut s, "undo");
    }
    let mut seq = anim::timeline(&s.runtime.engine.world.arena, page)
        .unwrap()
        .clone();
    let row = setup::track_of_layer(&seq, target).unwrap();
    let mut duplicate = seq.clone();
    duplicate.tracks.push(seq.tracks[row].clone());
    s.context(|cx| cx.apply(ArenaEdit(anim::set(page, duplicate, "Duplicate row"))))
        .unwrap();
    reject(&mut s, &good);
    history(&mut s, "undo");
    request(&mut s, &good);
    let change = json!({"action":"apply","layer":upper,"keys":[{"frame":14,"goal":[48,32]}]});
    seq.tracks[row].locked = true;
    s.context(|cx| {
        cx.apply(ArenaEdit(anim::set(page, seq, "Lock hand")))
            .unwrap();
        let other = setup::create_timeline(
            cx.arena(),
            page,
            12,
            16,
            &setup::Settings::named("Another take"),
        );
        cx.apply(ArenaEdit(other)).unwrap();
    });
    reject(&mut s, &change);
    history(&mut s, "undo");
    reject(&mut s, &change);
    history(&mut s, "undo");
    assert_eq!(request(&mut s, &change)["key_frames"], json!([0, 8, 14]));
}

#[test]
fn limb_folder_binds_stay_at_rest_until_keyed_and_subframes_are_never_rounded() {
    let root = Private::new().unwrap();
    let mut s = Session::boot(&root.0, true).unwrap();
    let [child, lower, _] = scene(&mut s);
    let folder = s
        .execute("sue_layer", &json!({"action":"folder","name":"Sleeve"}))
        .unwrap()["layer"]
        .clone();
    s.execute(
        "sue_layer",
        &json!({"action":"move","layer":child,"folder":folder}),
    )
    .unwrap();
    let rest = json!([[16, 24], [48, 24], [48, 56]]);
    reject(
        &mut s,
        &json!({"action":"apply","layer":child,"lower":lower,"rest":rest}),
    );
    let bound = request(
        &mut s,
        &json!({"action":"apply","layer":folder,"lower":lower,
        "rest":rest,"max_bend":30}),
    );
    assert_eq!(bound["key_count"], 0);
    near(&bound["joints"][2], [48., 56.]);
    assert_eq!(bound["reached"], true);
    reject(
        &mut s,
        &json!({"action":"apply","layer":child,"keys":[{"frame":8}]}),
    );
    let keyed = request(
        &mut s,
        &json!({"action":"apply","layer":folder,"frame":8,
        "keys":[{"frame":8,"goal":[48,56]}]}),
    );
    assert_eq!(keyed["reached"], false);
    assert!((keyed["bend"].as_f64().unwrap().abs() - 30.).abs() < 1e-5);
    let rebound = request(
        &mut s,
        &json!({"action":"preview","layer":folder,
        "rest":[[20,24],[52,24],[52,56]],"rebind":true,"frame":8}),
    );
    near(&rebound["goal"], [52., 56.]);
    let page = s.picture().unwrap();
    s.context(|cx| {
        let take = setup::create_timeline(
            cx.arena(),
            page,
            13,
            16,
            &setup::Settings::named("Different rate"),
        );
        cx.apply(ArenaEdit(take)).unwrap();
    });
    let read = request(
        &mut s,
        &json!({"action":"inspect","layer":folder,"frame":4}),
    );
    assert_eq!(read["key_count"], 2);
    assert_eq!(read["key_frames"], json!([0]));
    assert_eq!(read["off_grid_key_count"], 1);
    reject(
        &mut s,
        &json!({"action":"apply","layer":folder,"keys":[{"frame":4}]}),
    );
}
