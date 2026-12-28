use super::super::files::Private;
use super::*;

fn canvas(s: &mut Session) -> Json {
    let state = s
        .execute(
            "sue_canvas",
            &json!({
                "action":"new", "width":32, "height":24, "transparent":true
            }),
        )
        .unwrap();
    state["layers"][0]["id"].clone()
}

fn layer(s: &mut Session, a: Json) -> Json {
    s.execute("sue_layer", &a).unwrap()
}

fn history(s: &mut Session, kind: &str) {
    let result = s.execute("sue_action", &json!({"kind":kind})).unwrap();
    assert_eq!(result["history_moved"], true);
}

fn rejected(s: &mut Session, cases: &[Json]) {
    let before = s.state(&json!({})).unwrap();
    let rev = s.runtime.revision();
    for args in cases {
        assert!(s.execute("sue_layer", args).is_err(), "{args}");
        assert_eq!(s.runtime.revision(), rev);
    }
    assert_eq!(s.state(&json!({})).unwrap(), before);
}

#[test]
fn changes_share_an_undo_step_and_selection_is_real_even_when_hidden() {
    let workspace = Private::new().unwrap();
    let mut s = Session::boot(&workspace.0, true).unwrap();
    let flats = canvas(&mut s);
    let ink = s
        .execute("sue_canvas", &json!({"action":"layer","name":"Ink"}))
        .unwrap()["layer"]
        .clone();
    let list = layer(&mut s, json!({"action":"list"}));
    assert_eq!(list["order"], "bottom_first");
    assert_eq!(list["layers"][0]["id"], flats);
    assert_eq!(list["layers"][1]["id"], ink);
    assert_eq!(
        list["blend_modes"],
        json!(BlendMode::ALL.map(BlendMode::name))
    );
    let inspect = json!({"action":"inspect","layer":ink});
    let depth = s.runtime.engine.history.depth();
    let update = json!({"action":"update","layer":ink,"name":"影","opacity":0.5,
        "blend":"multiply","visible":false,"alpha_locked":true,"clip":true});
    let result = layer(&mut s, update.clone());
    let changed = &result["item"];
    assert_eq!(changed["name"], "影");
    assert_eq!(changed["opacity"], 0.5);
    assert_eq!(changed["blend"], "multiply");
    assert_eq!(changed["clip_base"], flats);
    assert_eq!(changed["alpha_locked"], true);
    assert_eq!(changed["visible"], false);
    assert_eq!(s.runtime.engine.history.depth(), depth + 1);
    assert_eq!(layer(&mut s, update)["changed"], false);
    history(&mut s, "undo");
    let old = layer(&mut s, inspect.clone());
    assert_eq!(old["item"]["name"], "Ink");
    assert_eq!(old["item"]["clip"], false);
    assert_eq!(old["item"]["alpha_locked"], false);
    assert_eq!(old["item"]["visible"], true);
    history(&mut s, "redo");
    assert_eq!(layer(&mut s, inspect)["item"], *changed);

    layer(&mut s, json!({"action":"select","layer":flats}));
    let picked = layer(&mut s, json!({"action":"select","layer":ink}));
    assert_eq!(picked["item"]["active"], true);
    assert_eq!(picked["item"]["effective_visible"], false);
    assert_eq!(picked["changed"], false);
    assert_eq!(s.state(&json!({})).unwrap()["active_layer"], ink);
    assert_eq!(s.runtime.engine.history.depth(), depth + 1);
    let visible = layer(
        &mut s,
        json!({"action":"update","layer":ink,"visible":true}),
    );
    assert_eq!(visible["item"]["effective_visible"], true);
    rejected(
        &mut s,
        &[
            json!({"action":"update","layer":ink,"name":"Wrong","blend":"through"}),
            json!({"action":"update","layer":ink,"name":"Wrong","opacity":1.01}),
            json!({"action":"update","layer":ink,"name":"   "}),
            json!({"action":"update","layer":ink}),
            json!({"action":"select","layer":ink,"visible":true}),
            json!({"action":"update","layer":ink,"visible":false,"if_revision":list["revision"]}),
        ],
    );
}

#[test]
fn nested_folds_only_hide_rows_and_report_the_nearest_closed_folder() {
    let workspace = Private::new().unwrap();
    let mut s = Session::boot(&workspace.0, true).unwrap();
    let ink = canvas(&mut s);
    let outer = layer(&mut s, json!({"action":"folder","name":"Character"}))["layer"].clone();
    let inner = layer(
        &mut s,
        json!({"action":"folder","folder":outer,"name":"Face"}),
    )["layer"]
        .clone();
    layer(&mut s, json!({"action":"move","layer":ink,"folder":inner}));
    let inspect = |s: &mut Session, id: &Json| {
        layer(s, json!({"action":"inspect","layer":id}))["item"].clone()
    };
    assert_eq!(inspect(&mut s, &inner)["expanded"], true);
    assert!(inspect(&mut s, &ink).get("expanded").is_none());
    let depth = s.runtime.engine.history.depth();
    let close = json!({"action":"update","layer":outer,"name":"Hero","expanded":false});
    let folded = layer(&mut s, close.clone());
    assert_eq!(folded["item"]["expanded"], false);
    assert_eq!(folded["item"]["row_hidden"], false);
    assert_eq!(folded["item"]["collapsed_ancestor"], Json::Null);
    assert_eq!(layer(&mut s, close)["changed"], false);
    assert_eq!(s.runtime.engine.history.depth(), depth + 1);
    let nested = layer(
        &mut s,
        json!({"action":"update","layer":inner,"expanded":false}),
    );
    assert_eq!(nested["item"]["row_hidden"], true);
    assert_eq!(nested["item"]["collapsed_ancestor"], outer);
    let hidden = inspect(&mut s, &ink);
    assert_eq!(hidden["row_hidden"], true);
    assert_eq!(hidden["collapsed_ancestor"], inner);
    assert_eq!(hidden["effective_visible"], true);
    let list = layer(&mut s, json!({"action":"list"}));
    assert_eq!(
        list["layers"][hidden["index"].as_u64().unwrap() as usize],
        hidden
    );
    history(&mut s, "undo");
    assert_eq!(inspect(&mut s, &ink)["collapsed_ancestor"], outer);
    history(&mut s, "undo");
    assert_eq!(inspect(&mut s, &outer)["name"], "Character");
    assert_eq!(inspect(&mut s, &ink)["row_hidden"], false);
    history(&mut s, "redo");
    assert_eq!(inspect(&mut s, &outer)["name"], "Hero");
    assert_eq!(inspect(&mut s, &ink)["collapsed_ancestor"], outer);

    layer(
        &mut s,
        json!({"action":"update","layer":outer,"expanded":true,"visible":false}),
    );
    let shown = inspect(&mut s, &ink);
    assert_eq!(shown["row_hidden"], false);
    assert_eq!(shown["collapsed_ancestor"], Json::Null);
    assert_eq!(shown["effective_visible"], false);
    rejected(
        &mut s,
        &[
            json!({"action":"update","layer":ink,"name":"Wrong","expanded":false}),
            json!({"action":"update","layer":outer,"expanded":"false","visible":true}),
            json!({"action":"update","layer":outer,"expanded":false,"alpha_locked":true}),
        ],
    );
    assert_eq!(inspect(&mut s, &outer)["expanded"], true);
}

#[test]
fn collapsing_an_animation_folder_preserves_marks_and_exposures() {
    let workspace = Private::new().unwrap();
    let mut s = Session::boot(&workspace.0, true).unwrap();
    canvas(&mut s);
    s.execute(
        "sue_canvas",
        &json!({"action":"timeline","frames":4,"fps":12}),
    )
    .unwrap();
    let folder = s
        .execute("sue_cel", &json!({"action":"folder","name":"Arm"}))
        .unwrap()["layer"]
        .clone();
    let drawing = s
        .execute("sue_cel", &json!({"action":"new","layer":folder,"frame":0}))
        .unwrap();
    let marks = json!({"action":"list","layer":folder});
    s.execute(
        "sue_color_pins",
        &json!({
            "action":"save_marks","layer":folder,
            "pins":[{"color":"#86efa1","marks":[{"x":10,"y":8,"frame":0}]}]
        }),
    )
    .unwrap();
    let before = s.execute("sue_color_pins", &marks).unwrap();
    assert_eq!(before["marks"][0]["ink"], drawing["ink"]);
    let collapsed = layer(
        &mut s,
        json!({"action":"update","layer":folder,"expanded":false}),
    );
    assert_eq!(collapsed["item"]["kind"], "AnimationFolder");
    assert_eq!(collapsed["item"]["expanded"], false);
    let cel = layer(&mut s, json!({"action":"inspect","layer":drawing["cel"]}));
    assert_eq!(cel["item"]["collapsed_ancestor"], folder);
    assert_eq!(cel["item"]["timeline_hidden"], false);
    let held = s
        .execute(
            "sue_cel",
            &json!({"action":"inspect","layer":folder,"frame":3}),
        )
        .unwrap();
    assert_eq!(held["cel"], drawing["cel"]);
    assert_eq!(
        s.execute("sue_color_pins", &marks).unwrap()["marks"],
        before["marks"]
    );
    history(&mut s, "undo");
    let restored = layer(&mut s, json!({"action":"inspect","layer":drawing["cel"]}));
    assert_eq!(restored["item"]["row_hidden"], false);
    assert_eq!(
        s.execute("sue_color_pins", &marks).unwrap()["marks"],
        before["marks"]
    );
}

#[test]
fn moves_keep_subtrees_together_and_respect_picture_and_lock_boundaries() {
    let workspace = Private::new().unwrap();
    let mut s = Session::boot(&workspace.0, true).unwrap();
    let first = canvas(&mut s);
    let back = s
        .execute("sue_canvas", &json!({"action":"layer","name":"Sky"}))
        .unwrap()["layer"]
        .clone();
    let outer = layer(&mut s, json!({"action":"folder","name":"Character"}))["layer"].clone();
    let nested = layer(
        &mut s,
        json!({"action":"folder","name":"Jacket","folder":outer}),
    );
    let inner = &nested["layer"];
    assert_eq!(nested["item"]["folder"], outer);
    assert_eq!(nested["item"]["blend"], "through");
    let moved = layer(
        &mut s,
        json!({"action":"move","layer":first,"folder":inner}),
    );
    assert_eq!(moved["item"]["depth"], 2);
    assert_eq!(moved["item"]["index"], 1);
    assert_eq!(moved["item"]["folder"], *inner);
    let list = json!({"action":"list"});
    let grouped = layer(&mut s, list.clone());
    history(&mut s, "undo");
    assert_eq!(layer(&mut s, list.clone())["layers"][0]["id"], first);
    history(&mut s, "redo");
    assert_eq!(layer(&mut s, list.clone())["layers"], grouped["layers"]);
    rejected(
        &mut s,
        &[
            json!({"action":"move","layer":outer,"folder":inner}),
            json!({"action":"move","layer":outer,"above":first}),
            json!({"action":"move","layer":inner,"folder":inner}),
            json!({"action":"move","layer":first,"folder":outer,"above":back}),
            json!({"action":"folder","folder":first}),
            json!({"action":"update","layer":inner,"name":"Wrong","alpha_locked":true}),
        ],
    );
    layer(&mut s, json!({"action":"move","layer":back,"above":outer}));
    layer(
        &mut s,
        json!({"action":"move","layer":inner,"folder":"root"}),
    );
    let page = layer(&mut s, json!({"action":"list","offset":2}));
    assert_eq!(page["layers"][0]["id"], first);
    assert_eq!(page["layers"][0]["folder"], *inner);
    assert_eq!(page["layers"][1]["id"], *inner);
    assert_eq!(page["layers"][1]["folder"], Json::Null);
    layer(&mut s, json!({"action":"select","layer":inner}));
    s.execute(
        "sue_action",
        &json!({"kind":"command","id":"layer.toggle.lock"}),
    )
    .unwrap();
    let locked = layer(&mut s, json!({"action":"inspect","layer":first}));
    assert_eq!(locked["item"]["locked"], false);
    assert_eq!(locked["item"]["effective_locked"], true);
    rejected(
        &mut s,
        &[
            json!({"action":"update","layer":first,"visible":false,"name":"Wrong"}),
            json!({"action":"update","layer":inner,"opacity":0.3}),
            json!({"action":"update","layer":inner,"expanded":false}),
            json!({"action":"move","layer":first,"folder":"root"}),
            json!({"action":"move","layer":back,"folder":inner}),
            json!({"action":"folder","folder":inner}),
        ],
    );
    let other = canvas(&mut s);
    rejected(
        &mut s,
        &[
            json!({"action":"select","layer":back}),
            json!({"action":"inspect","layer":back}),
            json!({"action":"update","layer":back,"name":"Wrong"}),
            json!({"action":"move","layer":other,"above":back}),
            json!({"action":"folder","folder":outer}),
        ],
    );
}

#[test]
fn creating_a_folder_adds_one_track_and_moving_cels_never_drops_exposures() {
    let workspace = Private::new().unwrap();
    let mut s = Session::boot(&workspace.0, true).unwrap();
    let drawing = canvas(&mut s);
    let picture = s.picture().unwrap();
    let (add, track, _) = anim::add_folder(&s.runtime.engine.world.arena, picture, None);
    s.context(|cx| cx.apply(ArenaEdit(add))).unwrap();
    let (assign, cel) =
        anim::cels::new_cel(&s.runtime.engine.world.arena, picture, track, 0).unwrap();
    s.context(|cx| cx.apply(ArenaEdit(assign))).unwrap();
    let folder = track.to_string();
    let cel = cel.to_string();
    let exposures = json!({"action":"exposures","layer":folder});
    let before = s.execute("sue_canvas", &exposures).unwrap();
    let row = layer(&mut s, json!({"action":"inspect","layer":cel}));
    assert_eq!(row["item"]["animation_folder"], folder);
    rejected(
        &mut s,
        &[
            json!({"action":"move","layer":cel,"folder":"root"}),
            json!({"action":"move","layer":drawing,"folder":folder}),
            json!({"action":"move","layer":drawing,"above":cel}),
            json!({"action":"folder","folder":folder}),
        ],
    );
    assert_eq!(
        s.execute("sue_canvas", &exposures).unwrap()["exposures"],
        before["exposures"]
    );
    let count = |s: &Session| {
        anim::timeline(&s.runtime.engine.world.arena, picture)
            .unwrap()
            .tracks
            .len()
    };
    let tracks = count(&s);
    let made = layer(&mut s, json!({"action":"folder","name":"Effects"}));
    assert_eq!(count(&s), tracks + 1);
    history(&mut s, "undo");
    assert_eq!(count(&s), tracks);
    history(&mut s, "redo");
    assert_eq!(count(&s), tracks + 1);
    let inspect = layer(&mut s, json!({"action":"inspect","layer":made["layer"]}));
    assert_eq!(inspect["item"]["name"], "Effects");

    let mut sequence = anim::timeline(&s.runtime.engine.world.arena, picture)
        .unwrap()
        .clone();
    let index = anim::track_of(&sequence, track).unwrap();
    sequence.tracks[index].locked = true;
    s.context(|cx| {
        cx.apply(ArenaEdit(sue_core::txn::SetExtension::set(
            picture, sequence,
        )))
    })
    .unwrap();
    rejected(
        &mut s,
        &[json!({"action":"update","layer":cel,"opacity":0.4})],
    );
}
