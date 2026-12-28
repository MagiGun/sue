use super::super::{Session, files::Private};
use super::*;

fn canvas(s: &mut Session) {
    s.execute(
        "sue_canvas",
        &json!({"action":"new","width":64,"height":48,"transparent":true}),
    )
    .unwrap();
}

fn scene(s: &mut Session) -> Json {
    canvas(s);
    s.execute(
        "sue_canvas",
        &json!({"action":"timeline","frames":12,"fps":12}),
    )
    .unwrap();
    cel(s, json!({"action":"folder","name":"A"}))["layer"].clone()
}

fn cel(s: &mut Session, args: Json) -> Json {
    s.execute("sue_cel", &args).unwrap()
}

fn inspect(s: &mut Session, layer: &Json, frame: u32) -> Json {
    cel(s, json!({"action":"inspect","layer":layer,"frame":frame}))
}

fn rejected(s: &mut Session, args: Json) {
    let before = s.runtime.revision();
    let depth = s.runtime.engine.history.depth();
    assert!(s.execute("sue_cel", &args).is_err(), "{args}");
    assert_eq!(s.runtime.revision(), before);
    assert_eq!(s.runtime.engine.history.depth(), depth);
}

fn history(s: &mut Session, kind: &str) {
    let result = s.execute("sue_action", &json!({"kind":kind})).unwrap();
    assert_eq!(result["history_moved"], true);
}

#[test]
fn precise_timing_distinguishes_empty_blank_held_and_reused_drawings() {
    let root = Private::new().unwrap();
    let mut s = Session::boot(&root.0, true).unwrap();
    let layer = scene(&mut s);
    let folders = cel(&mut s, json!({"action":"list"}));
    assert_eq!(folders["folders"][0]["layer"], layer);
    assert_eq!(folders["frames"], 12);
    let first = cel(
        &mut s,
        json!({"action":"new","layer":layer,"frame":2,"name":"A1"}),
    );
    assert_eq!(first["ink"], first["cel"]);
    assert_eq!(first["ink_editable"], true);
    assert_eq!(first["ink_size"], json!([64, 48]));
    assert_eq!(first["last_frame"], 11);
    let before = inspect(&mut s, &layer, 0);
    assert_eq!(before["status"], "empty");
    assert_eq!(before["last_frame"], 1);
    let blank = cel(&mut s, json!({"action":"blank","layer":layer,"frame":5}));
    assert_eq!(blank["status"], "blank");
    assert_eq!(blank["previous"]["cel"], first["cel"]);
    assert!(blank["ink"].is_null());
    let again = cel(
        &mut s,
        json!({"action":"assign","layer":layer,"frame":8,"cel":first["cel"]}),
    );
    assert_eq!(again["exposure_count"], 2);
    assert_eq!(again["exposed_frames"], 7);
    assert_eq!(again["ink"], first["ink"]);
    let held = inspect(&mut s, &layer, 7);
    assert_eq!(held["key"], false);
    assert_eq!(held["held"], true);
    assert_eq!(held["status"], "blank");
    assert_eq!(held["first_frame"], 5);
    assert_eq!(held["last_frame"], 7);
    cel(
        &mut s,
        json!({"action":"rename","layer":layer,"cel":first["cel"],"name":"Look up"}),
    );
    assert_eq!(inspect(&mut s, &layer, 4)["name"], "Look up");
    assert_eq!(inspect(&mut s, &layer, 9)["name"], "Look up");
    let depth = s.runtime.engine.history.depth();
    let joined = cel(
        &mut s,
        json!({"action":"hold","layer":layer,"frame":5,"replace":true}),
    );
    assert_eq!(joined["held"], true);
    assert_eq!(joined["first_frame"], 2);
    assert_eq!(joined["last_frame"], 7);
    assert_eq!(joined["exposed_frames"], 10);
    assert_eq!(s.runtime.engine.history.depth(), depth + 1);
    history(&mut s, "undo");
    assert_eq!(inspect(&mut s, &layer, 5)["status"], "blank");
    history(&mut s, "redo");
    assert_eq!(inspect(&mut s, &layer, 5)["ink"], first["ink"]);

    // Replace both keys without deleting their drawing, then reuse it.
    for frame in [2, 8] {
        let changed = cel(
            &mut s,
            json!({"action":"new","layer":layer,"frame":frame,"replace":true}),
        );
        assert_eq!(changed["frame"], frame);
        assert_eq!(changed["previous"]["cel"], first["cel"]);
        assert_ne!(changed["cel"], first["cel"]);
    }
    let list = cel(&mut s, json!({"action":"list","layer":layer}));
    assert_eq!(list["count"], 3);
    let original = list["cels"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["cel"] == first["cel"])
        .unwrap();
    assert_eq!(original["exposure_count"], 0);
    assert!(original["first_exposure"].is_null());
    cel(
        &mut s,
        json!({"action":"assign","layer":layer,"frame":10,"cel":first["cel"]}),
    );
    let sheet = s
        .execute("sue_canvas", &json!({"action":"exposures","layer":layer}))
        .unwrap();
    assert_eq!(sheet["exposures"][2]["frame"], 10);
    assert_eq!(sheet["exposures"][2]["cel"], first["cel"]);
}

#[test]
fn copy_an_explicit_folder_cel_with_real_ink_and_independent_masked_fills() {
    let root = Private::new().unwrap();
    let mut s = Session::boot(&root.0, true).unwrap();
    let layer = scene(&mut s);
    let first = cel(
        &mut s,
        json!({"action":"new","layer":layer,"frame":0,"name":"A1"}),
    );
    s.execute(
        "sue_path",
        &json!({"layer":first["ink"],"paths":[
            {"fill":"#253142","d":"M4 4 L32 4 32 32 4 32 Z M8 8 L28 8 28 28 8 28 Z"}
        ]}),
    )
    .unwrap();
    let applied = s
        .execute(
            "sue_color_pins",
            &json!({
                "action":"apply","layer":layer,
                "pins":[{"color":"#fea231","marks":[{"frame":0,"x":12,"y":12}]}]
            }),
        )
        .unwrap();
    assert_eq!(applied["summary"]["regions"], 1);
    let source = inspect(&mut s, &layer, 2);
    assert_ne!(source["cel"], source["ink"]);
    assert_eq!(source["ink"], first["ink"]);
    assert_eq!(source["folder_cel"], true);
    cel(&mut s, json!({"action":"blank","layer":layer,"frame":6}));
    let depth = s.runtime.engine.history.depth();
    let copy = cel(
        &mut s,
        json!({
            "action":"duplicate","layer":layer,"frame":6,"replace":true,"cel":source["cel"],"name":"A2"
        }),
    );
    assert_eq!(copy["source_cel"], source["cel"]);
    assert_eq!(copy["previous"]["status"], "blank");
    assert_eq!(copy["name"], "A2");
    assert_ne!(copy["cel"], source["cel"]);
    assert_ne!(copy["ink"], source["ink"]);
    assert_eq!(copy["ink_editable"], true);
    assert_eq!(s.runtime.engine.history.depth(), depth + 1);
    let [a, b] = [&source, &copy].map(|v| uuid(v, "ink").unwrap());
    let arena = &s.runtime.engine.world.arena;
    let [original, duplicate] = [a, b].map(|ink| color_pins::result_for(arena, ink, 1).unwrap());
    assert_ne!(original, duplicate);
    assert_ne!(
        doc::mask_of(arena, original),
        doc::mask_of(arena, duplicate)
    );
    let bytes = |s: &Session, id| {
        doc::raster(&s.runtime.engine.world.arena, id)
            .unwrap()
            .bytes()
            .unwrap()
            .to_vec()
    };
    let old = bytes(&s, a);
    assert_eq!(bytes(&s, b), old);
    let inspected = s
        .execute(
            "sue_inspect",
            &json!({
                "source":"layer","layer":copy["ink"],"samples":[[5,5],[12,12]]
            }),
        )
        .unwrap();
    assert_eq!(inspected["samples"][0]["rgba"], json!([37, 49, 66, 255]));
    assert_eq!(inspected["samples"][1]["rgba"][3], 0);
    s.execute(
        "sue_ink",
        &json!({"layer":copy["ink"],"size":6,"points":[[42,24],[56,24]]}),
    )
    .unwrap();
    assert_ne!(bytes(&s, b), old);
    assert_eq!(bytes(&s, a), old);
    history(&mut s, "undo");
    assert_eq!(bytes(&s, b), old);
    history(&mut s, "undo");
    assert_eq!(inspect(&mut s, &layer, 6)["status"], "blank");
    assert!(s.runtime.engine.world.arena.get_by_id(b).is_err());
    history(&mut s, "redo");
    assert_eq!(inspect(&mut s, &layer, 6)["ink"], copy["ink"]);

    // A fresh cel inherits the folder structure without copying the
    // generated paint from the last drawing.
    let fresh = cel(&mut s, json!({"action":"new","layer":layer,"frame":9}));
    let ink = uuid(&fresh, "ink").unwrap();
    assert_eq!(fresh["folder_cel"], true);
    assert_ne!(ink, b);
    assert!(bytes(&s, ink).iter().all(|&n| n == 0));
    assert!(color_pins::result_for(&s.runtime.engine.world.arena, ink, 1).is_none());
}

#[test]
fn planned_keys_and_explicit_blanks_are_protected_even_at_the_last_frame() {
    let root = Private::new().unwrap();
    let mut s = Session::boot(&root.0, true).unwrap();
    let layer = scene(&mut s);
    let a = cel(
        &mut s,
        json!({"action":"new","layer":layer,"frame":0,"name":"A1"}),
    );
    let page = s.picture().unwrap();
    let folder = uuid(&a, "layer").unwrap();
    s.context(|cx| {
        let seq = anim::timeline(cx.arena(), page).unwrap();
        let index = anim::track_of(seq, folder).unwrap();
        let planned = anim::editing::assign_many(
            seq,
            index,
            (3, 1, 1),
            &[anim::editing::CelPick::Wanted("A2".into())],
            page,
            12,
        );
        cx.apply(ArenaEdit(anim::set(page, planned, "Plan")))
            .unwrap();
    });
    cel(&mut s, json!({"action":"blank","layer":layer,"frame":11}));
    let wanted = inspect(&mut s, &layer, 3);
    assert_eq!(wanted["status"], "planned");
    assert_eq!(wanted["wanted"], "A2");
    assert_eq!(wanted["last_frame"], 10);
    for frame in [0, 3, 11] {
        for action in ["new", "duplicate", "blank", "hold"] {
            rejected(&mut s, json!({"action":action,"layer":layer,"frame":frame}));
        }
        rejected(
            &mut s,
            json!({"action":"assign","layer":layer,"frame":frame,"cel":a["cel"]}),
        );
    }
    rejected(
        &mut s,
        json!({"action":"duplicate","layer":layer,"frame":10}),
    );
    let replacement = cel(
        &mut s,
        json!({"action":"new","layer":layer,"frame":3,"replace":true,"name":"A2"}),
    );
    assert_eq!(replacement["previous"]["wanted"], "A2");
    assert_eq!(replacement["last_frame"], 10);
    let last = cel(
        &mut s,
        json!({"action":"new","layer":layer,"frame":11,"replace":true}),
    );
    assert_eq!(last["frame"], 11);
    assert_eq!(last["last_frame"], 11);
    assert_eq!(last["previous"]["status"], "blank");
    history(&mut s, "undo");
    history(&mut s, "undo");
    assert_eq!(inspect(&mut s, &layer, 3)["wanted"], "A2");
    assert_eq!(inspect(&mut s, &layer, 11)["status"], "blank");
}

#[test]
fn exact_sources_and_lock_checks_prevent_partial_edits() {
    let root = Private::new().unwrap();
    let mut s = Session::boot(&root.0, true).unwrap();
    canvas(&mut s);
    let page = s.picture().unwrap();
    let depth = s.runtime.engine.history.depth();
    let folder = cel(&mut s, json!({"action":"folder","name":"A"}));
    assert_eq!(folder["frames"], 24);
    assert_eq!(folder["fps"], 24.);
    assert_eq!(s.runtime.engine.history.depth(), depth + 1);
    history(&mut s, "undo");
    assert!(anim::timeline(&s.runtime.engine.world.arena, page).is_none());
    history(&mut s, "redo");
    let layer = &folder["layer"];
    let id = uuid(&folder, "layer").unwrap();
    let a = cel(
        &mut s,
        json!({"action":"new","layer":layer,"frame":0,"name":"A1"}),
    );
    s.context(|cx| {
        let mark =
            cels::drawing::mark(cx.arena(), page, 0, 0, Some(cels::drawing::Role::Key)).unwrap();
        cx.apply(ArenaEdit(mark)).unwrap();
    });
    let copy = cel(
        &mut s,
        json!({"action":"duplicate","layer":layer,"frame":2,"name":"A2"}),
    );
    assert_eq!(copy["source_cel"], a["cel"]);
    assert_eq!(copy["previous"]["role"], "key");
    assert!(copy["role"].is_null());
    assert_ne!(copy["ink"], a["ink"]);
    let other = cel(&mut s, json!({"action":"folder","name":"B"}));
    let b = cel(
        &mut s,
        json!({"action":"new","layer":other["layer"],"frame":0}),
    );
    for bad in [
        json!({"action":"folder","name":"A"}),
        json!({"action":"inspect","layer":layer,"frame":24}),
        json!({"action":"new","layer":layer,"frame":1,"name":"A1"}),
        json!({"action":"new","layer":layer,"frame":1,"if_revision":a["revision"]}),
        json!({"action":"new","layer":layer,"frame":1,"cel":b["cel"]}),
        json!({"action":"duplicate","layer":layer,"frame":1,"cel":b["cel"]}),
        json!({"action":"assign","layer":layer,"frame":1,"cel":b["cel"]}),
        json!({"action":"assign","layer":layer,"frame":1,"cel":layer}),
        json!({"action":"rename","layer":layer,"cel":b["cel"],"name":"Wrong"}),
        json!({"action":"rename","layer":layer,"cel":a["cel"],"name":"  "}),
        json!({"action":"hold","layer":layer,"frame":0,"replace":true}),
        json!({"action":"hold","layer":layer,"frame":1,"replace":true}),
    ] {
        rejected(&mut s, bad);
    }
    let drawing = uuid(&a, "cel").unwrap();
    s.context(|cx| cx.apply(ArenaEdit(doc::set(drawing, picture::LOCKED, true))))
        .unwrap();
    let locked = inspect(&mut s, layer, 0);
    assert_eq!(locked["editable"], false);
    assert_eq!(locked["ink_editable"], false);
    rejected(
        &mut s,
        json!({"action":"rename","layer":layer,"cel":a["cel"],"name":"Locked"}),
    );
    rejected(
        &mut s,
        json!({"action":"blank","layer":layer,"frame":0,"replace":true}),
    );
    rejected(
        &mut s,
        json!({"action":"duplicate","layer":layer,"frame":3,"cel":a["cel"]}),
    );
    s.context(|cx| {
        let mut seq = anim::timeline(cx.arena(), page).unwrap().clone();
        let track = anim::track_of(&seq, id).unwrap();
        seq.tracks[track].locked = true;
        cx.apply(ArenaEdit(anim::set(page, seq, "Lock"))).unwrap();
    });
    rejected(&mut s, json!({"action":"new","layer":layer,"frame":4}));
    rejected(
        &mut s,
        json!({"action":"rename","layer":layer,"cel":copy["cel"],"name":"Wrong"}),
    );
    let unrelated = scene(&mut s);
    rejected(
        &mut s,
        json!({"action":"inspect","layer":other["layer"],"frame":0}),
    );
    rejected(
        &mut s,
        json!({"action":"assign","layer":unrelated,"frame":1,"cel":b["cel"]}),
    );
}
