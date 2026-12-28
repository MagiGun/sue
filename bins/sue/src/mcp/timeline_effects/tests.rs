//! Drive the public MCP entry point, including its revision guard and Undo.
use super::super::{Session, files::Private};
use super::*;

fn setup(s: &mut Session) -> String {
    let canvas = s
        .execute(
            "sue_canvas",
            &json!({
                "action":"new","width":48,"height":32,"transparent":true
            }),
        )
        .unwrap();
    s.execute(
        "sue_canvas",
        &json!({"action":"timeline","fps":13,"frames":80}),
    )
    .unwrap();
    canvas["layer"].as_str().unwrap().to_owned()
}

fn call(s: &mut Session, args: Json) -> Json {
    s.execute("sue_timeline_effects", &args).unwrap()
}

fn reject(s: &mut Session, args: Json) {
    let before = s.runtime.revision();
    let depth = s.runtime.engine.history.depth();
    assert!(s.execute("sue_timeline_effects", &args).is_err(), "{args}");
    assert_eq!(s.runtime.revision(), before);
    assert_eq!(s.runtime.engine.history.depth(), depth);
}

fn history(s: &mut Session, kind: &str) {
    assert_eq!(
        s.execute("sue_action", &json!({"kind":kind})).unwrap()["history_moved"],
        true
    );
}

#[test]
fn proposed_frame_matches_one_undoable_edit_without_baking_the_art() {
    let root = Private::new().unwrap();
    let mut s = Session::boot(&root.0, true).unwrap();
    let layer = setup(&mut s);
    let id = layer.parse().unwrap();
    s.execute(
        "sue_path",
        &json!({"layer":layer,"paths":[
            {"d":"M8 8 L16 8 16 16 8 16 Z","fill":"#e85342"}
        ]}),
    )
    .unwrap();
    s.context(|cx| {
        let edit = motion::key(
            cx.arena(),
            id,
            Time::ZERO,
            &[(motion::POSITION_X, 2.)],
            Ease::Hold,
        );
        cx.apply(ArenaEdit(edit))
    })
    .unwrap();
    let art = |s: &Session| {
        doc::raster(&s.runtime.engine.world.arena, id)
            .unwrap()
            .bytes()
            .unwrap()
            .to_vec()
    };
    let pixels = art(&s);
    let depth = s.runtime.engine.history.depth();
    let view = json!({"action":"preview","layer":layer,"frame":4,"size":[48,32]});
    let original = call(&mut s, view.clone());
    assert!(
        s.execute(
            "sue_batch",
            &json!({"steps":[
                {"tool":"sue_timeline_effects","arguments":view}
            ]})
        )
        .is_err()
    );
    let edits = json!([
        {"op":"key","stage":"shadow","frame":0,"values":{"opacity":0,"blur":0},"ease":"linear"},
        {"op":"key","stage":"shadow","frame":8,"values":{"opacity":100}},
        {"op":"key","stage":"blur","values":{"radius":12}},
        {"op":"enable","stage":"blur","enabled":false},
        {"op":"order","stages":["blur","shadow"]}
    ]);
    let mut review = view.clone();
    review["edits"] = edits.clone();
    let proof = call(&mut s, review);
    assert_eq!(proof["changed"], false);
    assert_eq!(proof["would_change"], true);
    assert_eq!(proof["revision"], original["revision"]);
    assert_eq!(proof["hidden"], false);
    assert_ne!(
        proof["image_block"]["data"],
        original["image_block"]["data"]
    );
    assert_eq!(proof["stages"][0]["stage"], "blur");
    assert_eq!(proof["stages"][0]["enabled"], false);
    assert_eq!(proof["stages"][0]["keyed_channels"], json!(["radius"]));
    let shadow = &proof["stages"][1];
    assert_eq!(shadow["keyed"], false);
    assert!((shadow["values"]["opacity"].as_f64().unwrap() - 50.).abs() < 0.001);
    assert_eq!(s.runtime.engine.history.depth(), depth);
    let done = call(
        &mut s,
        json!({"action":"apply","layer":layer,"frame":4,
        "edits":edits,"if_revision":proof["revision"]}),
    );
    assert_eq!(done["changed"], true);
    assert_eq!(s.runtime.engine.history.depth(), depth + 1);
    let committed = call(&mut s, view.clone());
    for field in ["image_block", "stages", "keys"] {
        assert_eq!(proof[field], committed[field]);
    }
    assert_eq!(art(&s), pixels);
    let entity = s.runtime.engine.world.arena.get_by_id(id).unwrap();
    assert_eq!(
        entity
            .ext::<Animation>()
            .unwrap()
            .channel(motion::POSITION_X)
            .unwrap()
            .sample(Time::ZERO),
        Some(2.)
    );
    // Valid edit with a stale revision must fail before dispatch.
    reject(
        &mut s,
        json!({"action":"apply","layer":layer,"frame":4,
        "edits":[{"op":"remove","stage":"blur"}],"if_revision":proof["revision"]}),
    );
    history(&mut s, "undo");
    assert_eq!(
        call(&mut s, view.clone())["image_block"],
        original["image_block"]
    );
    history(&mut s, "redo");
    assert_eq!(call(&mut s, view)["image_block"], proof["image_block"]);
}

#[test]
fn replace_is_explicit_and_bad_batches_never_partially_apply() {
    let root = Private::new().unwrap();
    let mut s = Session::boot(&root.0, true).unwrap();
    let layer = setup(&mut s);
    let apply = |edits: Json| json!({"action":"apply","layer":layer,"frame":3,"edits":edits});
    let initial = json!({"op":"key","stage":"glow","values":{"radius":8}});
    call(&mut s, apply(json!([initial])));
    for bad in [
        json!({"op":"other","stage":"glow"}),
        json!({"op":"key","stage":"wrong"}),
        json!({"op":"key","stage":"glow","values":{"radius":2}}),
        json!({"op":"key","stage":"glow","values":{"radius":8},"replace":true}),
        json!({"op":"key","stage":"glow","frame":4,"replace":true}),
        json!({"op":"key","stage":"glow","frame":4,"replace":"true"}),
        json!({"op":"key","stage":"glow","frame":4,"values":{"radius":0}}),
        json!({"op":"key","stage":"glow","frame":4,"values":{"red":256}}),
        json!({"op":"key","stage":"glow","frame":4,"values":{"red":"1"}}),
        json!({"op":"key","stage":"glow","frame":4,"values":{"hue":1}}),
        json!({"op":"key","stage":"glow","frame":4,"ease":"wrong"}),
        json!({"op":"key","stage":"glow","frame":4.5}),
        json!({"op":"key","stage":"glow","frame":80}),
        json!({"op":"delete_key","stage":"glow","frame":2}),
        json!({"op":"remove","stage":"glow","frame":3}),
        json!({"op":"enable","stage":"glow","enabled":true}),
        json!({"op":"order","stages":["glow","glow"]}),
    ] {
        reject(&mut s, apply(json!([{"op":"key","stage":"color"},bad])));
    }
    reject(&mut s, apply(json!([])));
    let too_many: Vec<_> = (0..=EDITS)
        .map(|f| json!({"op":"key","stage":"blur","frame":f}))
        .collect();
    reject(&mut s, apply(json!(too_many)));
    reject(
        &mut s,
        apply(json!([{"op":"key","stage":"color"},{"op":"remove","stage":"color"}])),
    );
    reject(&mut s, json!({"action":"inspect","frame":80,"layer":layer}));
    reject(
        &mut s,
        json!({"action":"preview","frame":0,"layer":layer,"size":[1,1025]}),
    );
    let changed = call(
        &mut s,
        apply(json!([
            {"op":"key","stage":"glow","values":{"strength":127},"ease":"hold","replace":true}
        ])),
    );
    assert_eq!(changed["key_count"], 1);
    assert_eq!(changed["keys"][0]["ease"], "hold");
    assert_eq!(changed["keys"][0]["values"]["radius"], 8.);
    assert_eq!(changed["keys"][0]["values"]["strength"], 127.);
    let removed = call(&mut s, apply(json!([{"op":"delete_key","stage":"glow"}])));
    assert_eq!(removed["stages"], json!([]));
    assert_eq!(removed["active"], false);
}

#[test]
fn inspect_preserves_sparse_graph_keys_and_respects_pause_and_locks() {
    let root = Private::new().unwrap();
    let mut s = Session::boot(&root.0, true).unwrap();
    let layer = setup(&mut s);
    let id = layer.parse().unwrap();
    let page = s.picture().unwrap();
    let inspect = json!({"action":"inspect","layer":layer,"frame":0});
    reject(
        &mut s,
        json!({"action":"inspect","layer":page.to_string(),"frame":0}),
    );
    s.context(|cx| {
        let edit = motion::key(
            cx.arena(),
            id,
            Time(1),
            &[("fx.glow.green", 22.)],
            Ease::Hold,
        );
        cx.apply(ArenaEdit(edit))
    })
    .unwrap();
    let info = call(&mut s, inspect.clone());
    assert_eq!(info["keys"][0]["keyed_channels"], json!(["green"]));
    assert_eq!(info["keys"][0]["frame"], 0);
    assert_eq!(info["keys"][0]["on_frame"], false);
    for edit in [
        json!({"op":"key","stage":"glow"}),
        json!({"op":"key","stage":"glow","replace":true}),
        json!({"op":"delete_key","stage":"glow"}),
    ] {
        reject(
            &mut s,
            json!({"action":"apply","layer":layer,"frame":0,"edits":[edit]}),
        );
    }
    let mut seq = anim::timeline(&s.runtime.engine.world.arena, page)
        .unwrap()
        .clone();
    let row = anim::setup::track_of_layer(&seq, id).unwrap();
    seq.tracks[row].locked = true;
    for lock in [
        doc::set(id, picture::LOCKED, true),
        doc::set(page, picture::LOCKED, true),
        anim::set(page, seq, "Lock row"),
        motion::enable_keyframes(id, false),
    ] {
        s.context(|cx| cx.apply(ArenaEdit(lock))).unwrap();
        assert_eq!(call(&mut s, inspect.clone())["editable"], false);
        for action in ["preview", "apply"] {
            reject(
                &mut s,
                json!({"action":action,"layer":layer,"frame":1,
                "edits":[{"op":"key","stage":"blur"}]}),
            );
        }
        history(&mut s, "undo");
    }
}

#[test]
fn key_pages_cover_the_full_stack_with_native_parameter_metadata() {
    let root = Private::new().unwrap();
    let mut s = Session::boot(&root.0, true).unwrap();
    let layer = setup(&mut s);
    let edits: Vec<_> = (0..51)
        .map(|f| json!({"op":"key","frame":f,"stage":"blur"}))
        .collect();
    let first = call(
        &mut s,
        json!({"action":"apply","layer":layer,"frame":50,"edits":edits}),
    );
    assert_eq!(first["key_count"], 51);
    assert_eq!(first["next_offset"], 48);
    let next = call(
        &mut s,
        json!({"action":"inspect","layer":layer,"frame":50,"offset":48}),
    );
    assert_eq!(next["keys"][2]["frame"], 50);
    assert!(next["next_offset"].is_null());
    for (i, kind) in Kind::ALL.into_iter().enumerate() {
        for (j, p) in kind.params().iter().enumerate() {
            let item = &next["available"][i]["params"][j];
            assert_eq!(item["channel"], p.name);
            assert_eq!(item["min"], p.low);
            assert_eq!(item["max"], p.high);
        }
    }
}
