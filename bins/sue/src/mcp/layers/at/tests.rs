use super::super::super::files::Private;
use super::*;

fn canvas(s: &mut Session) -> Json {
    s.execute(
        "sue_canvas",
        &json!({"action":"new","width":32,"height":24,"transparent":true}),
    )
    .unwrap()["layer"]
        .clone()
}

fn layer(s: &mut Session, args: Json) -> Json {
    s.execute("sue_layer", &args).unwrap()
}

fn paint(s: &mut Session, layer: &Json, path: &str) {
    s.execute(
        "sue_path",
        &json!({"layer":layer,"paths":[{"d":path,"fill":"#c88038"}]}),
    )
    .unwrap();
}

#[test]
fn layers_at_show_covered_paint_but_respect_clipping_masks_and_hidden_ancestors() {
    let root = Private::new().unwrap();
    let mut s = Session::boot(&root.0, true).unwrap();
    let low = canvas(&mut s);
    paint(&mut s, &low, "M2 3 L18 3 18 20 2 20 Z");
    let high = s
        .execute("sue_canvas", &json!({"action":"layer","name":"Collar"}))
        .unwrap()["layer"]
        .clone();
    paint(&mut s, &high, "M4 2 L24 2 24 22 4 22 Z");
    let folder = layer(&mut s, json!({"action":"folder","name":"Costume"}));
    let parent = &folder["layer"];
    for id in [&low, &high] {
        layer(&mut s, json!({"action":"move","layer":id,"folder":parent}));
    }
    layer(&mut s, json!({"action":"update","layer":high,"clip":true}));
    let at = |s: &mut Session, x: u32, y: u32| layer(s, json!({"action":"at","point":[x,y]}));
    assert_eq!(at(&mut s, 21, 8)["count"], 0);
    layer(
        &mut s,
        json!({"action":"update","layer":parent,"visible":false}),
    );
    assert_eq!(at(&mut s, 7, 8)["count"], 0);
    layer(
        &mut s,
        json!({"action":"update","layer":parent,"visible":true,"expanded":false}),
    );
    layer(&mut s, json!({"action":"select","layer":low}));
    let group = uuid(&folder, "layer").unwrap();
    let collar = high.as_str().unwrap().parse::<EntityId>().unwrap();
    s.context(|cx| {
        let (mask, _) =
            doc::new_mask(cx.arena(), collar, |x, _| if x < 10 { 1. } else { 0. }).unwrap();
        let (outer, _) =
            doc::new_mask(cx.arena(), group, |_, y| if y >= 6 { 1. } else { 0. }).unwrap();
        cx.apply(ArenaEdit(mask.then(outer).then(doc::set(
            group,
            picture::LOCKED,
            true,
        ))))
        .unwrap();
    });
    let before = s.state(&json!({})).unwrap();
    let found = at(&mut s, 7, 8);
    assert_eq!(found["changed"], false);
    assert_eq!(found["order"], "top_first");
    assert_eq!(found["top_layer"], high);
    assert_eq!(found["active_layer"], low);
    assert_eq!(found["count"], 2);
    let top = &found["layers"][0];
    assert_eq!(top["id"], high);
    assert_eq!(top["clip_base"], low);
    assert_eq!(top["row_hidden"], true);
    assert_eq!(top["collapsed_ancestor"], *parent);
    assert_eq!(top["locked"], false);
    assert_eq!(top["effective_locked"], true);
    assert_eq!(top["mask_enabled"], true);
    assert_eq!(top["ancestors"][0]["name"], "Costume");
    assert_eq!(top["ancestors"][0]["mask_enabled"], true);
    assert_eq!(found["layers"][1]["id"], low);
    assert_eq!(at(&mut s, 11, 8)["top_layer"], low);
    assert_eq!(at(&mut s, 7, 4)["top_layer"], Json::Null);
    assert_eq!(s.state(&json!({})).unwrap(), before);
}

#[test]
fn layers_at_reject_bad_pixels_and_frames_and_page_the_actual_hits() {
    let root = Private::new().unwrap();
    let mut s = Session::boot(&root.0, true).unwrap();
    canvas(&mut s);
    let before = s.state(&json!({})).unwrap();
    for bad in [
        json!({"action":"at"}),
        json!({"action":"at","point":[1]}),
        json!({"action":"at","point":[-1,0]}),
        json!({"action":"at","point":[1,1,2]}),
        json!({"action":"at","point":[2,2.5]}),
        json!({"action":"at","point":[32,0]}),
        json!({"action":"at","point":[31,24]}),
        json!({"action":"at","point":[0,u64::MAX]}),
        json!({"action":"at","point":[1,1],"frame":1}),
        json!({"action":"at","point":[1,1],"visible":true}),
        json!({"action":"list","point":[1,1]}),
    ] {
        assert!(s.execute("sue_layer", &bad).is_err(), "{bad}");
    }
    assert_eq!(s.state(&json!({})).unwrap(), before);
    let page = s.picture().unwrap();
    let mut expected = Vec::new();
    s.context(|cx| {
        for i in 0..=HITS {
            let (edit, id) = doc::new_fill_layer(
                cx.arena(),
                page,
                None,
                &format!("Fill {i}"),
                sue_core::Color::srgb8(1, 2, 3),
            );
            cx.apply(ArenaEdit(edit)).unwrap();
            expected.push(id.to_string());
        }
    });
    let first = layer(&mut s, json!({"action":"at","point":[31,23]}));
    assert_eq!(first["count"], HITS + 1);
    assert_eq!(first["layers"].as_array().unwrap().len(), HITS);
    assert_eq!(first["top_layer"], expected[HITS]);
    assert_eq!(first["next_offset"], HITS);
    let last = layer(
        &mut s,
        json!({"action":"at","point":[31,23],"offset":first["next_offset"]}),
    );
    assert_eq!(last["layers"][0]["id"], expected[0]);
    assert_eq!(last["top_layer"], first["top_layer"]);
    assert!(last["next_offset"].is_null());
    let empty = layer(&mut s, json!({"action":"at","point":[31,23],"offset":999}));
    assert_eq!(empty["layers"], json!([]));
}

#[test]
fn layers_at_report_the_current_marked_hold_and_ignore_blank_and_onion_frames() {
    use anim::cels::drawing::{self, Role};
    let root = Private::new().unwrap();
    let mut s = Session::boot(&root.0, true).unwrap();
    canvas(&mut s);
    s.execute(
        "sue_canvas",
        &json!({"action":"timeline","frames":8,"fps":12}),
    )
    .unwrap();
    let cel = |s: &mut Session, a: Json| s.execute("sue_cel", &a).unwrap();
    let row = cel(&mut s, json!({"action":"folder","name":"A"}));
    let folder = &row["layer"];
    let art = cel(&mut s, json!({"action":"new","layer":folder,"frame":0}));
    paint(
        &mut s,
        &art["ink"],
        "M3 3 L29 3 29 21 3 21 Z M6 6 L26 6 26 18 6 18 Z",
    );
    let mut task = json!({"action":"preview","layer":folder,
        "pins":[{"color":"#4099ec","marks":[{"frame":0,"x":12,"y":12}]}]});
    let preview = s.execute("sue_color_pins", &task).unwrap();
    task["action"] = "apply".into();
    task["if_revision"] = preview["revision"].clone();
    s.execute("sue_color_pins", &task).unwrap();
    let wrapper = cel(&mut s, json!({"action":"inspect","layer":folder,"frame":0}));
    assert_eq!(wrapper["folder_cel"], true);
    cel(&mut s, json!({"action":"blank","layer":folder,"frame":3}));
    cel(
        &mut s,
        json!({"action":"assign","layer":folder,"frame":5,"cel":wrapper["cel"]}),
    );
    let picture = s.picture().unwrap();
    let id = uuid(&row, "layer").unwrap();
    s.context(|cx| {
        let mut sequence = anim::timeline(cx.arena(), picture).unwrap().clone();
        let track = anim::track_of(&sequence, id).unwrap();
        let mark = drawing::mark(cx.arena(), picture, track, 0, Some(Role::Breakdown)).unwrap();
        sequence.tracks[track].locked = true;
        cx.apply(ArenaEdit(
            mark.then(sue_core::txn::SetExtension::set(picture, sequence)),
        ))
        .unwrap();
    });
    s.execute("sue_canvas", &json!({"action":"seek","frame":4}))
        .unwrap();
    let before = s.state(&json!({})).unwrap();
    let marks = json!({"action":"list","layer":folder});
    let saved = s.execute("sue_color_pins", &marks).unwrap();
    let blank = layer(&mut s, json!({"action":"at","point":[12,12]}));
    assert_eq!(blank["frame"], 4);
    assert_eq!(blank["count"], 0);
    for (frame, first, last) in [(1, 0, 2), (5, 5, 7), (7, 5, 7)] {
        let result = layer(&mut s, json!({"action":"at","frame":frame,"point":[12,12]}));
        let item = &result["layers"][0];
        assert_eq!(item["kind"], "Fill");
        assert_eq!(item["mask_enabled"], true);
        assert_eq!(item["animation_folder"], *folder);
        assert_eq!(item["cel"], wrapper["cel"]);
        assert_eq!(item["cel_role"], "breakdown");
        assert_eq!(item["first_frame"], first);
        assert_eq!(item["last_frame"], last);
        assert_eq!(item["held"], frame != first);
        assert_eq!(item["key"], frame == first);
        assert_eq!(item["timeline_hidden"], false);
        assert_eq!(item["effective_locked"], true);
        assert_eq!(result["changed"], false);
    }
    let line = layer(&mut s, json!({"action":"at","point":[4,4],"frame":1}));
    assert_eq!(line["top_layer"], art["ink"]);
    assert_eq!(line["layers"][0]["cel"], wrapper["cel"]);
    assert!(
        s.execute("sue_layer", &json!({"action":"at","point":[4,4],"frame":8}))
            .is_err()
    );
    assert_eq!(
        s.execute("sue_color_pins", &marks).unwrap()["marks"],
        saved["marks"]
    );
    assert_eq!(s.state(&json!({})).unwrap(), before);
}

#[test]
fn layers_at_follows_rendered_camera_coordinates_without_moving_the_playhead() {
    let root = Private::new().unwrap();
    let mut s = Session::boot(&root.0, true).unwrap();
    let art = canvas(&mut s);
    paint(&mut s, &art, "M16 12 L20 12 20 16 16 16 Z");
    s.execute(
        "sue_canvas",
        &json!({"action":"timeline","frames":5,"fps":12}),
    )
    .unwrap();
    let camera = s
        .execute(
            "sue_camera2d",
            &json!({"action":"new_camera","width":16,"height":12}),
        )
        .unwrap()["camera"]
        .clone();
    layer(&mut s, json!({"action":"move","layer":art,"folder":camera}));
    for (frame, x) in [(0, 16), (4, 20)] {
        s.execute(
            "sue_camera2d",
            &json!({"action":"key_camera","camera":camera,"frame":frame,"x":x}),
        )
        .unwrap();
    }
    s.execute("sue_canvas", &json!({"action":"seek","frame":2}))
        .unwrap();
    let before = s.state(&json!({})).unwrap();
    let at = layer(&mut s, json!({"action":"at","point":[13,13],"frame":4}));
    assert_eq!(at["top_layer"], art);
    assert_eq!(at["layers"][0]["ancestors"][0]["id"], camera);
    let start = layer(&mut s, json!({"action":"at","point":[13,13],"frame":0}));
    assert_eq!(start["count"], 0);
    let edit = layer(
        &mut s,
        json!({"action":"at","point":[13,13],"camera":false,"frame":4}),
    );
    assert_eq!(edit["count"], 0);
    let sample = s
        .execute(
            "sue_inspect",
            &json!({"frame":4,"crop":[13,13,14,14],"samples":[[13,13]]}),
        )
        .unwrap();
    assert_eq!(sample["samples"][0]["rgba"][3], 255);
    assert_eq!(s.state(&json!({})).unwrap(), before);
}

#[test]
fn layers_at_controls_paper_drafts_and_bounds_full_surface_work() {
    let root = Private::new().unwrap();
    let mut s = Session::boot(&root.0, true).unwrap();
    let art = s
        .execute(
            "sue_canvas",
            &json!({"action":"new","width":32,"height":24}),
        )
        .unwrap();
    paint(&mut s, &art["layer"], "M1 1 L28 1 28 20 1 20 Z");
    let id = uuid(&art, "layer").unwrap();
    s.context(|cx| cx.apply(ArenaEdit(doc::set(id, picture::DRAFT, true))))
        .unwrap();
    let paper = layer(&mut s, json!({"action":"at","point":[8,8]}));
    assert_eq!(paper["layers"][0]["kind"], "Paper");
    let transparent = layer(&mut s, json!({"action":"at","point":[8,8],"paper":false}));
    assert_eq!(transparent["count"], 0);
    let draft = layer(
        &mut s,
        json!({"action":"at","point":[8,8],"paper":false,"drafts":true}),
    );
    assert_eq!(draft["count"], 1);
    assert_eq!(draft["top_layer"], art["layer"]);
    let stack = Stack::read(&s.runtime.engine.world.arena, s.picture().unwrap());
    assert!(budget(&stack, [8192, 8192], None).is_ok());
    let mut view = FrameView::default();
    view.fx.push((id, Default::default()));
    assert!(budget(&stack, [4096, 4096], Some(&view)).is_ok());
    assert!(budget(&stack, [4096, 4097], Some(&view)).is_err());
    view.fx.extend([(id, Default::default()); 2]);
    assert!(budget(&stack, [4096, 4096], Some(&view)).is_err());
}
