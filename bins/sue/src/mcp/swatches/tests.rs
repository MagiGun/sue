use super::super::files::Private;
use super::*;
use sue_core::{CHILD, txn::SetExtension};
use sue_model::{Animation, Interpolation, Key};
use sue_wm::ArenaEdit;

fn canvas(s: &mut Session) {
    s.execute(
        "sue_canvas",
        &json!({"action":"new","width":64,"height":40,"transparent":true}),
    )
    .unwrap();
}

fn timeline(s: &mut Session, fps: u32) {
    s.execute(
        "sue_canvas",
        &json!({"action":"timeline","frames":48,"fps":fps}),
    )
    .unwrap();
}

fn call(s: &mut Session, args: Json) -> Json {
    let result = s.execute("sue_swatches", &args).unwrap();
    let edit = !matches!(args["action"].as_str(), Some("inspect" | "list" | "looks"));
    assert_eq!(result["changed"], edit, "{args}");
    result
}

fn reject(s: &mut Session, args: Json) {
    let before = s.runtime.revision();
    let depth = s.runtime.engine.history.depth();
    assert!(s.execute("sue_swatches", &args).is_err(), "{args}");
    assert_eq!(s.runtime.revision(), before);
    assert_eq!(s.runtime.engine.history.depth(), depth);
}

fn swatch(s: &mut Session) -> Json {
    call(
        s,
        json!({"action":"add","colors":[{"name":"Coat","color":"#ff0000"}]}),
    )["swatches"][0]["swatch"]
        .clone()
}

fn palette_step(s: &mut Session, kind: &str) {
    let id = format!("color.project.{kind}");
    let result = s
        .execute("sue_action", &json!({"kind":"command","id":id}))
        .unwrap();
    assert_eq!(result["dispatched"], id);
    assert_eq!(result["changed"], true);
}

fn picture_step(s: &mut Session, kind: &str) {
    let result = s.execute("sue_action", &json!({"kind":kind})).unwrap();
    assert_eq!(result["history_moved"], true);
}

#[test]
fn swatches_batch_uses_native_project_history_and_keeps_identity() {
    let root = Private::new().unwrap();
    let mut s = Session::boot(&root.0, true).unwrap();
    canvas(&mut s);
    let before = s.runtime.engine.history.depth();
    let added = call(
        &mut s,
        json!({"action":"add","colors":[
            {"name":"Coat","color":"#F0632A80"},{"name":"Ribbon","color":"#F0632A80"}
        ]}),
    );
    assert_eq!(s.runtime.engine.history.depth(), before);
    let id = &added["swatches"][0]["swatch"];
    assert_ne!(*id, added["swatches"][1]["swatch"]);
    assert_eq!(added["swatches"][0]["rgba"], json!([240, 99, 42, 128]));
    assert!(added["rate"].is_null());
    palette_step(&mut s, "undo");
    assert_eq!(call(&mut s, json!({"action":"list"}))["count"], 0);
    palette_step(&mut s, "redo");
    let list = call(&mut s, json!({"action":"list"}));
    assert_eq!(list["swatches"], added["swatches"]);
    let rename = call(
        &mut s,
        json!({"action":"rename","swatch":id,"name":"  Trim  "}),
    );
    assert_eq!(rename["name"], "Trim");
    assert_eq!(rename["previous"]["name"], "Coat");
    let changed = call(
        &mut s,
        json!({"action":"recolor","swatch":id,"color":"#663300"}),
    );
    assert_eq!(changed["base_color"], "#66330080");
    assert_eq!(changed["swatch"], *id);
    assert_eq!(changed["previous"]["color"], "#f0632a80");
    palette_step(&mut s, "undo");
    assert_eq!(
        call(&mut s, json!({"action":"inspect","swatch":id}))["base_color"],
        "#f0632a80"
    );
    palette_step(&mut s, "redo");
    assert_eq!(
        call(&mut s, json!({"action":"list"}))["swatches"][1]["base_color"],
        "#f0632a80"
    );
    reject(
        &mut s,
        json!({"action":"key","swatch":id,"frame":0,"color":"#123456"}),
    );
    reject(&mut s, json!({"action":"inspect","swatch":id,"frame":1}));
}

#[test]
fn swatches_keys_sample_straight_rgba_and_protect_exact_edits() {
    let root = Private::new().unwrap();
    let mut s = Session::boot(&root.0, true).unwrap();
    canvas(&mut s);
    timeline(&mut s, 12);
    let id = swatch(&mut s);
    call(
        &mut s,
        json!({"action":"key","swatch":id,"frame":6,"color":"#0000ff00"}),
    );
    call(
        &mut s,
        json!({"action":"key","swatch":id,"frame":2,"color":"#00ff00ff","transition":"linear"}),
    );
    let reply = call(
        &mut s,
        json!({"action":"inspect","swatch":id,"frame":4,"sample_frames":[6,1,2,4,8]}),
    );
    assert_eq!(reply["key_count"], 2);
    assert_eq!(reply["keys"][0]["frame"], 2);
    assert_eq!(reply["keys"][1]["frame"], 6);
    assert_eq!(reply["key"], false);
    assert_eq!(reply["rgba"], json!([0, 128, 128, 128]));
    assert_eq!(reply["samples"][0]["rgba"], json!([0, 0, 255, 0]));
    assert_eq!(reply["samples"][1]["color"], "#ff0000ff");
    assert_eq!(reply["samples"][2]["transition"], "linear");
    assert_eq!(reply["samples"][3]["rgba"], reply["rgba"]);
    assert_eq!(reply["samples"][4]["color"], "#0000ff00");
    s.execute("sue_canvas", &json!({"action":"seek","frame":4}))
        .unwrap();
    assert_eq!(
        call(&mut s, json!({"action":"list"}))["swatches"][0]["rgba"],
        reply["rgba"]
    );
    reject(
        &mut s,
        json!({"action":"key","swatch":id,"frame":2,"color":"#443322"}),
    );
    reject(
        &mut s,
        json!({"action":"key","swatch":id,"frame":3,"color":"#443322","replace":true}),
    );
    reject(&mut s, json!({"action":"unkey","swatch":id,"frame":4}));
    let replaced = call(
        &mut s,
        json!({"action":"key","swatch":id,"frame":2,"color":"#334455","replace":true}),
    );
    assert_eq!(replaced["previous"]["color"], "#00ff00ff");
    assert_eq!(replaced["transition"], "linear");
    reject(
        &mut s,
        json!({"action":"move_key","swatch":id,"frame":2,"to_frame":6}),
    );
    let copy = call(
        &mut s,
        json!({"action":"copy_key","swatch":id,"frame":2,"to_frame":9}),
    );
    assert_eq!(copy["frame"], 9);
    assert_eq!(copy["key_count"], 3);
    let moved = call(
        &mut s,
        json!({"action":"move_key","swatch":id,"frame":9,"to_frame":10}),
    );
    assert_eq!(moved["keys"][2]["frame"], 10);
    assert_eq!(moved["previous"]["frame"], 9);
    let removed = call(&mut s, json!({"action":"unkey","swatch":id,"frame":2}));
    assert_eq!(removed["color"], "#ff0000ff");
    assert_eq!(removed["previous"]["color"], "#334455ff");
    palette_step(&mut s, "undo");
    assert_eq!(
        call(&mut s, json!({"action":"inspect","swatch":id,"frame":2}))["color"],
        "#334455ff"
    );
    palette_step(&mut s, "redo");
    assert_eq!(
        call(&mut s, json!({"action":"inspect","swatch":id,"frame":2}))["color"],
        "#ff0000ff"
    );
}

#[test]
fn swatches_use_shared_elapsed_time_without_snapping_foreign_keys() {
    let root = Private::new().unwrap();
    let mut s = Session::boot(&root.0, true).unwrap();
    canvas(&mut s);
    timeline(&mut s, 24);
    let id = swatch(&mut s);
    let key = call(
        &mut s,
        json!({"action":"key","swatch":id,"frame":3,"color":"#123456"}),
    );
    canvas(&mut s);
    let still = call(&mut s, json!({"action":"inspect","swatch":id}));
    assert_eq!(still["color"], "#ff0000ff");
    assert!(still["keys"][0]["frame"].is_null());
    timeline(&mut s, 12);
    let other = call(
        &mut s,
        json!({"action":"inspect","swatch":id,"frame":2,"sample_frames":[1,2]}),
    );
    assert_eq!(other["samples"][0]["color"], "#ff0000ff");
    assert_eq!(other["samples"][1]["color"], "#123456ff");
    assert_eq!(other["key"], false);
    assert_eq!(other["keys"][0]["flicks"], key["flicks"]);
    assert!(other["keys"][0]["frame"].is_null());
    assert_eq!(other["keys"][0]["first_visible_frame"], 2);
    reject(&mut s, json!({"action":"unkey","swatch":id,"frame":2}));
}

fn pixels(s: &mut Session, frame: u32) -> Json {
    let view = s
        .execute(
            "sue_inspect",
            &json!({"source":"canvas","frame":frame,"paper":false,"samples":[[12,12],[1,1]]}),
        )
        .unwrap();
    assert_eq!(view["samples"][1]["rgba"], json!([0, 0, 0, 0]));
    view["samples"][0]["rgba"].clone()
}

#[test]
fn swatches_follow_auto_paint_masks_without_repainting_or_stealing_canvas_undo() {
    let root = Private::new().unwrap();
    let mut s = Session::boot(&root.0, true).unwrap();
    canvas(&mut s);
    timeline(&mut s, 12);
    let id = swatch(&mut s);
    let folder = s
        .execute("sue_cel", &json!({"action":"folder","name":"A"}))
        .unwrap()["layer"]
        .clone();
    let cel = s
        .execute("sue_cel", &json!({"action":"new","layer":folder,"frame":0}))
        .unwrap();
    let ink = cel["ink"].as_str().unwrap().parse::<EntityId>().unwrap();
    s.context(|cx| {
        let lines = doc::rewrite(cx.arena(), ink, "Ink", |rgba, w, _| {
            for x in 4..=29 {
                for y in 4..=29 {
                    if x == 4 || x == 29 || y == 4 || y == 29 {
                        rgba[((y * w + x) * 4 + 3) as usize] = 255;
                    }
                }
            }
        })
        .unwrap()
        .unwrap();
        cx.apply(ArenaEdit(lines)).unwrap();
    });
    let mut paint = json!({"action":"preview","layer":folder,"pins":[{"swatch":id,"marks":[{"frame":0,"x":12,"y":12}]}]});
    let preview = s.execute("sue_color_pins", &paint).unwrap();
    paint["action"] = "apply".into();
    paint["if_revision"] = preview["revision"].clone();
    s.execute("sue_color_pins", &paint).unwrap();
    let inspect = json!({"action":"inspect","swatch":id,"frame":4});
    let info = call(&mut s, inspect.clone());
    assert_eq!(info["pin_count"], 1);
    assert_eq!(info["pins"][0]["layer"], folder);
    assert_eq!(info["uses"], 1);
    assert_eq!(info["usages"][0]["folder"], folder);
    let owner = |field: &str| {
        info["usages"][0][field]
            .as_str()
            .unwrap()
            .parse::<EntityId>()
            .unwrap()
    };
    let (fill, mask) = (owner("layer"), owner("mask"));
    let stamp = |s: &Session, id| {
        s.runtime
            .engine
            .world
            .arena
            .get_by_id(id)
            .unwrap()
            .revision()
    };
    let saved = (stamp(&s, fill), stamp(&s, mask));
    let key = json!({"action":"key","swatch":id,"frame":4,"color":"#00ff00"});
    call(&mut s, key);
    assert_eq!((stamp(&s, fill), stamp(&s, mask)), saved);
    assert_eq!(pixels(&mut s, 3), json!([255, 0, 0, 255]));
    assert_eq!(pixels(&mut s, 4), json!([0, 255, 0, 255]));
    picture_step(&mut s, "undo");
    assert_eq!(call(&mut s, inspect.clone())["uses"], 0);
    assert_eq!(pixels(&mut s, 4), json!([0, 0, 0, 0]));
    picture_step(&mut s, "redo");
    assert_eq!(pixels(&mut s, 4), json!([0, 255, 0, 255]));
    palette_step(&mut s, "undo");
    assert_eq!(pixels(&mut s, 4), json!([255, 0, 0, 255]));
    palette_step(&mut s, "redo");
    assert_eq!(pixels(&mut s, 4), json!([0, 255, 0, 255]));
    s.execute("sue_canvas", &json!({"action":"seek","frame":4}))
        .unwrap();
    for layer in [fill, folder.as_str().unwrap().parse().unwrap()] {
        s.context(|cx| cx.apply(ArenaEdit(doc::set(layer, picture::LOCKED, true))))
            .unwrap();
        let locked = call(&mut s, inspect.clone());
        assert_eq!(locked["usages"][0]["locked"], true);
        assert_eq!(locked["color_editable"], false);
        reject(
            &mut s,
            json!({"action":"recolor","swatch":id,"color":"#123456"}),
        );
        reject(&mut s, json!({"action":"unkey","swatch":id,"frame":4}));
        // Commands and palette history must honor the same lock as
        // direct MCP edits, including an Auto Paint wrapper's ancestors.
        for command in ["color.project.unkey", "color.project.undo"] {
            let before = s.runtime.revision();
            assert!(
                s.execute("sue_action", &json!({"kind":"command","id":command}))
                    .is_err()
            );
            assert_eq!(s.runtime.revision(), before);
            assert_eq!(pixels(&mut s, 4), json!([0, 255, 0, 255]));
        }
        picture_step(&mut s, "undo");
    }
    // The native palette undo guard prevents removing a live swatch.
    palette_step(&mut s, "undo");
    let before = s.runtime.revision();
    assert!(
        s.execute(
            "sue_action",
            &json!({"kind":"command","id":"color.project.undo"})
        )
        .is_err()
    );
    assert_eq!(s.runtime.revision(), before);
    assert_eq!(call(&mut s, inspect)["uses"], 1);
    // A look's users include linked layers and saved pins independently.
    call(&mut s, json!({"action":"save_look","name":"Day"}));
    s.context(|cx| cx.apply(ArenaEdit(doc::set(fill, picture::LOCKED, true))))
        .unwrap();
    let usage = call(&mut s, json!({"action":"looks","name":"Day","frame":4}));
    for field in ["uses", "locked_uses", "pin_count", "picture_count"] {
        assert_eq!(usage[field], 1, "{field}");
    }
    reject(
        &mut s,
        json!({"action":"apply_look","name":"Day","frame":4}),
    );
    assert_eq!(pixels(&mut s, 4), json!([255, 0, 0, 255]));
}

#[test]
fn swatches_invalid_batches_stale_edits_and_partial_keys_leave_history_alone() {
    let root = Private::new().unwrap();
    let mut s = Session::boot(&root.0, true).unwrap();
    canvas(&mut s);
    timeline(&mut s, 12);
    let revision = s.runtime.revision();
    let id = swatch(&mut s);
    let page = s.picture().unwrap().to_string();
    let good = json!({"name":"Blue","color":"#0000ff"});
    for bad in [
        json!({"action":"add","colors":[]}),
        json!({"action":"add","colors":vec![&good;33]}),
        json!({"action":"add","colors":[good,{"name":"Missing"}]}),
        json!({"action":"add","colors":[good,{"name":"Bad","color":"#ffeé1"}]}),
        json!({"action":"add","colors":[{"name":" ","color":"#111111"}]}),
        json!({"action":"add","colors":[{"name":"Bad","color":"#112233","frame":3}]}),
        json!({"action":"inspect","swatch":page}),
        json!({"action":"inspect","swatch":"Coat"}),
        json!({"action":"inspect","swatch":id,"key_offset":-1}),
        json!({"action":"inspect","swatch":id,"sample_frames":[0,1.2]}),
        json!({"action":"inspect","swatch":id,"sample_frames":vec![0;65]}),
        json!({"action":"key","swatch":id,"color":"#123456"}),
        json!({"action":"key","swatch":id,"frame":48,"color":"#123456"}),
        json!({"action":"key","swatch":id,"frame":-1,"color":"#123456"}),
        json!({"action":"key","swatch":id,"frame":2,"transition":"ease","color":"#123456"}),
        json!({"action":"key","swatch":id,"frame":2,"color":"#123456","if_revision":revision}),
        json!({"action":"recolor","swatch":id,"frame":3,"color":"#112233"}),
        json!({"action":"rename","swatch":id,"name":"\t"}),
    ] {
        reject(&mut s, bad);
    }
    assert_eq!(call(&mut s, json!({"action":"list"}))["count"], 1);
    let target = id.as_str().unwrap().parse::<EntityId>().unwrap();
    let mut tracks = Animation::default();
    let time = Time::from_frames(3, Rate::new(12, 1));
    tracks.channel_mut("swatch.color.alpha").insert(Key {
        time,
        value: 0.3,
        interpolation: Interpolation::Constant,
    });
    let partial = doc::Edit::new("Imported").then(SetExtension::set(target, tracks));
    s.context(|cx| cx.apply(ArenaEdit(partial))).unwrap();
    let unsupported = call(&mut s, json!({"action":"inspect","swatch":id,"frame":3}));
    assert_eq!(unsupported["unsupported_key"], true);
    for replace in [false, true] {
        reject(
            &mut s,
            json!({"action":"key","swatch":id,"frame":3,"color":"#123456","replace":replace}),
        );
    }
    s.execute("sue_canvas", &json!({"action":"seek","frame":3}))
        .unwrap();
    let before = s.runtime.revision();
    let error = s
        .execute(
            "sue_action",
            &json!({"kind":"command","id":"color.project.key"}),
        )
        .unwrap_err();
    assert!(error.contains("Coat"), "{error}");
    // Unkey is disabled without a complete key, so dispatch is a no-op.
    let disabled = s
        .execute(
            "sue_action",
            &json!({"kind":"command","id":"color.project.unkey"}),
        )
        .unwrap();
    assert_eq!(disabled["changed"], false);
    assert_eq!(s.runtime.revision(), before);
    assert_eq!(
        call(&mut s, json!({"action":"inspect","swatch":id,"frame":3}))["unsupported_key"],
        true
    );
    let palette = s
        .runtime
        .engine
        .world
        .arena
        .relations()
        .sources(target, CHILD)[0];
    s.context(|cx| cx.apply(ArenaEdit(doc::set(palette, picture::LOCKED, true))))
        .unwrap();
    reject(&mut s, json!({"action":"add","colors":[good]}));
    reject(
        &mut s,
        json!({"action":"rename","swatch":id,"name":"Other"}),
    );
}

#[test]
fn swatches_list_and_keys_page_independently() {
    let root = Private::new().unwrap();
    let mut s = Session::boot(&root.0, true).unwrap();
    canvas(&mut s);
    timeline(&mut s, 12);
    let entries: Vec<_> = (0..PAGE)
        .map(|i| json!({"name":format!("Shade {i}"),"color":"#171022"}))
        .collect();
    call(&mut s, json!({"action":"add","colors":entries}));
    let id = swatch(&mut s);
    let page = call(&mut s, json!({"action":"list"}));
    assert_eq!(page["next_offset"], PAGE);
    let more = call(
        &mut s,
        json!({"action":"list","offset":page["next_offset"]}),
    );
    assert_eq!(more["swatches"][0]["swatch"], id);
    assert!(more["next_offset"].is_null());
    for frame in 0..=PAGE {
        call(
            &mut s,
            json!({"action":"key","swatch":id,"frame":frame,"color":"#092030"}),
        );
    }
    let keys = call(&mut s, json!({"action":"inspect","swatch":id}));
    assert_eq!(keys["next_key_offset"], PAGE);
    let tail = call(
        &mut s,
        json!({"action":"inspect","swatch":id,"key_offset":keys["next_key_offset"]}),
    );
    assert_eq!(tail["keys"][0]["frame"], PAGE);
    assert!(tail["next_key_offset"].is_null());
}

#[test]
fn swatches_looks_capture_the_playhead_key_a_subset_and_reset_without_changing_bases() {
    let root = Private::new().unwrap();
    let mut s = Session::boot(&root.0, true).unwrap();
    canvas(&mut s);
    let a = swatch(&mut s);
    let b = swatch(&mut s);
    let c = swatch(&mut s);
    reject(&mut s, json!({"action":"save_look","name":"Day"}));
    timeline(&mut s, 12);
    let depth = s.runtime.engine.history.depth();
    call(
        &mut s,
        json!({"action":"key","swatch":a,"frame":0,"color":"#00ff00","transition":"linear"}),
    );
    call(
        &mut s,
        json!({"action":"key","swatch":a,"frame":8,"color":"#0000ff00"}),
    );
    s.execute("sue_canvas", &json!({"action":"seek","frame":4}))
        .unwrap();
    let save = json!({"action":"save_look","name":" Dusk ","swatches":[c,a]});
    let saved = call(&mut s, save.clone());
    assert_eq!(saved["name"], "Dusk");
    assert_eq!(saved["count"], 2);
    reject(&mut s, save);
    let inspect = json!({"action":"looks","name":"Dusk","frame":8});
    let before = call(&mut s, inspect.clone());
    assert_eq!(before["swatches"][0]["swatch"], a);
    assert_eq!(
        before["swatches"][0]["saved_rgba"],
        json!([0, 128, 128, 128])
    );
    assert_eq!(before["swatches"][1]["swatch"], c);
    assert_eq!(before["existing_keys"], 1);
    assert_eq!(before["requires_replace"], true);
    reject(
        &mut s,
        json!({"action":"apply_look","name":"Dusk","frame":8}),
    );
    reject(
        &mut s,
        json!({"action":"apply_look","name":"Dusk","frame":7,"replace":true}),
    );
    let apply = json!({"action":"apply_look","name":"Dusk","frame":8,"replace":true,
        "transition":"linear","if_revision":before["revision"]});
    call(&mut s, apply.clone());
    reject(&mut s, apply);
    let after = call(&mut s, inspect.clone());
    assert_eq!(after["existing_keys"], 2);
    assert_eq!(after["swatches"][0]["color"], "#00808080");
    assert_eq!(after["swatches"][1]["transition"], "linear");
    assert_eq!(
        call(&mut s, json!({"action":"inspect","swatch":b}))["key_count"],
        0
    );
    palette_step(&mut s, "undo");
    let undone = call(&mut s, inspect);
    assert_eq!(undone["swatches"], before["swatches"]);
    palette_step(&mut s, "redo");
    call(
        &mut s,
        json!({"action":"apply_look","name":"Dusk","base":true,"frame":12}),
    );
    let reset = call(&mut s, json!({"action":"inspect","swatch":a,"frame":12}));
    assert_eq!(reset["key"], true);
    assert_eq!(reset["color"], "#ff0000ff");
    assert_eq!(reset["base_color"], "#ff0000ff");
    assert_eq!(s.runtime.engine.history.depth(), depth);
}

#[test]
fn swatches_look_replacement_changes_members_in_one_step_and_forget_keeps_keys() {
    let root = Private::new().unwrap();
    let mut s = Session::boot(&root.0, true).unwrap();
    canvas(&mut s);
    timeline(&mut s, 12);
    let a = swatch(&mut s);
    let b = swatch(&mut s);
    for bad in [
        json!({"action":"save_look","name":"Night","swatches":[]}),
        json!({"action":"save_look","name":"Night","swatches":[a,a]}),
        json!({"action":"save_look","name":"Night","swatches":[b, "wrong"]}),
        json!({"action":"save_look","name":"Night","replace":true}),
        json!({"action":"save_look","name":"X".repeat(81)}),
        json!({"action":"forget_look","name":"Night"}),
        json!({"action":"looks","name":"Night"}),
    ] {
        reject(&mut s, bad);
    }
    call(
        &mut s,
        json!({"action":"save_look","name":"Night","swatches":[a]}),
    );
    let replace = json!({"action":"save_look","name":"Night","swatches":[b],"replace":true});
    let id = uuid(&a).unwrap();
    s.context(|cx| cx.apply(ArenaEdit(doc::set(id, picture::LOCKED, true))))
        .unwrap();
    reject(&mut s, replace.clone());
    picture_step(&mut s, "undo");
    let get = json!({"action":"looks","name":"Night"});
    call(&mut s, replace.clone());
    reject(&mut s, replace);
    let current = call(&mut s, get.clone());
    assert_eq!(current["count"], 1);
    assert_eq!(current["swatches"][0]["swatch"], b);
    palette_step(&mut s, "undo");
    assert_eq!(call(&mut s, get.clone())["swatches"][0]["swatch"], a);
    palette_step(&mut s, "redo");
    reject(&mut s, json!({"action":"apply_look","name":"Night"}));
    call(
        &mut s,
        json!({"action":"apply_look","name":"Night","frame":3}),
    );
    call(&mut s, json!({"action":"forget_look","name":"Night"}));
    assert_eq!(call(&mut s, json!({"action":"looks"}))["count"], 0);
    assert_eq!(
        call(&mut s, json!({"action":"inspect","swatch":b,"frame":3}))["key"],
        true
    );
    palette_step(&mut s, "undo");
    assert_eq!(call(&mut s, get)["count"], 1);
}

#[test]
fn swatches_looks_preflight_and_protect_members_outside_the_requested_page() {
    let root = Private::new().unwrap();
    let mut s = Session::boot(&root.0, true).unwrap();
    canvas(&mut s);
    timeline(&mut s, 12);
    let entries = vec![json!({"name":"Shade","color":"#aabbcc"}); PAGE];
    let page = call(&mut s, json!({"action":"add","colors":entries}));
    let first = &page["swatches"][0]["swatch"];
    let last = swatch(&mut s);
    call(&mut s, json!({"action":"save_look","name":"All"}));
    for i in 0..PAGE {
        call(
            &mut s,
            json!({"action":"save_look","name":format!("Variant {i:02}"),"swatches":[first]}),
        );
    }
    let list = call(&mut s, json!({"action":"looks"}));
    assert_eq!(list["looks"].as_array().unwrap().len(), PAGE);
    let tail = call(
        &mut s,
        json!({"action":"looks","offset":list["next_offset"]}),
    );
    assert_eq!(tail["looks"].as_array().unwrap().len(), 1);
    assert!(tail["next_offset"].is_null());
    let last_id = uuid(&last).unwrap();
    s.context(|cx| cx.apply(ArenaEdit(doc::set(last_id, picture::LOCKED, true))))
        .unwrap();
    let blocked = call(&mut s, json!({"action":"looks","name":"All","frame":0}));
    assert_eq!(blocked["locked_swatches"], 1);
    reject(
        &mut s,
        json!({"action":"apply_look","name":"All","frame":0}),
    );
    picture_step(&mut s, "undo");
    let mut tracks = Animation::new();
    tracks.channel_mut("swatch.color.alpha").insert(Key {
        time: Time::ZERO,
        value: 0.25,
        interpolation: Interpolation::Constant,
    });
    let partial = doc::Edit::new("Imported").then(SetExtension::set(last_id, tracks));
    s.context(|cx| cx.apply(ArenaEdit(partial))).unwrap();
    let detail = call(&mut s, json!({"action":"looks","name":"All","frame":0}));
    assert_eq!(detail["count"], PAGE + 1);
    assert_eq!(detail["unsupported_keys"], 1);
    let tail = call(
        &mut s,
        json!({"action":"looks","name":"All","frame":0,"offset":detail["next_offset"]}),
    );
    assert_eq!(tail["swatches"][0]["swatch"], last);
    assert_eq!(tail["swatches"][0]["unsupported_key"], true);
    for base in [true, false] {
        reject(
            &mut s,
            json!({"action":"apply_look","name":"All","base":base,"frame":0}),
        );
        reject(
            &mut s,
            json!({"action":"apply_look","name":"All","base":base,"replace":true,"frame":0}),
        );
    }
    assert_eq!(
        call(&mut s, json!({"action":"inspect","swatch":first}))["key_count"],
        0
    );
}
