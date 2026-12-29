//! Drive the registered tools. A single proof deliberately goes through
//! the same camera renderer before, during and after a proposed change.
use super::super::super::{Session, files::Private};
use super::*;
use motion::graph;

fn call(s: &mut Session, args: Value) -> Value {
    s.execute("sue_world", &args).unwrap()
}

fn reject(s: &mut Session, args: Value) -> String {
    let before = (s.runtime.revision(), s.runtime.engine.history.depth());
    let error = s.execute("sue_world", &args).unwrap_err();
    assert_eq!(
        (s.runtime.revision(), s.runtime.engine.history.depth()),
        before,
        "{args}"
    );
    error
}

fn history(s: &mut Session, kind: &str) {
    let reply = s.execute("sue_action", &json!({"kind":kind})).unwrap();
    assert_eq!(reply["history_moved"], true);
}

fn scene(s: &mut Session, timeline: bool) -> (Value, Value) {
    s.execute(
        "sue_canvas",
        &json!({"action":"new","width":96,"height":72,"transparent":true}),
    )
    .unwrap();
    if timeline {
        s.execute(
            "sue_canvas",
            &json!({"action":"timeline","fps":24,"frames":20}),
        )
        .unwrap();
    }
    let camera = call(s, json!({"action":"new_camera"}))["camera"].clone();
    let model = call(
        s,
        json!({"action":"add_model","camera":camera,"model":"sphere"}),
    )["member"]
        .clone();
    (camera, model)
}

#[test]
fn static_light_proof_returns_native_probes_and_one_reversible_shot_edit() {
    let root = Private::new().unwrap();
    let mut s = Session::boot(&root.0, true).unwrap();
    let (camera, model) = scene(&mut s, false);
    let local = json!({"action":"inspect","layer":model});
    let original = s.execute("sue_light", &local).unwrap();
    assert_eq!(original["shared_lighting"], false);
    let view = json!({"action":"preview_light","camera":camera,"side":48,"points":[[48,36],[0,0]]});
    let depth = s.runtime.engine.history.depth();
    let before = call(&mut s, view.clone());
    assert_eq!(before["lighting"]["enabled"], false);
    assert_eq!(before["static_editable"], true);
    assert_eq!(before["key_editable"], false);
    let mut proposal = view.clone();
    proposal["lighting"] = json!({
        "enabled":true,"angle":160,"elevation":5,"intensity":1.5,"ambient":0.125,
        "follow":0.25,"opacity":0.75,"softness":0.125,"tint":[0.5,0.25,0.125]
    });
    let proof = call(&mut s, proposal);
    assert_eq!(proof["current"], before["lighting"]);
    assert_eq!(proof["changed"], false);
    assert_eq!(proof["revision"], before["revision"]);
    assert_eq!(proof["shadow_strength"], 0.65625);
    assert_eq!(proof["pixels"][0]["at"], json!([48, 36]));
    assert_eq!(proof["pixels"][0]["rgba"].as_array().unwrap().len(), 4);
    assert_eq!(proof["size"], json!([48, 36]));
    assert_eq!(proof["image_block"]["mimeType"], "image/png");
    assert_ne!(proof["image_block"]["data"], before["image_block"]["data"]);
    assert_eq!(s.runtime.engine.history.depth(), depth);
    assert!(
        s.execute(
            "sue_batch",
            &json!({"steps":[{"tool":"sue_world","arguments":view}]})
        )
        .is_err()
    );
    let probes = s
        .execute(
            "sue_batch",
            &json!({"steps":[{"tool":"sue_world",
        "arguments":{"action":"preview_light","points":[[48,36],[0,0]]}}]}),
        )
        .unwrap();
    assert_eq!(probes["results"][0]["pixels"], before["pixels"]);
    assert!(probes["results"][0].get("image_block").is_none());

    let apply = json!({"action":"set_light","camera":camera,"lighting":proof["lighting"],"if_revision":proof["revision"]});
    let changed = call(&mut s, apply.clone());
    assert_eq!(changed["changed"], true);
    assert_eq!(changed["lighting"], proof["lighting"]);
    assert_eq!(s.runtime.engine.history.depth(), depth + 1);
    assert!(reject(&mut s, apply).contains("Stale revision"));
    let committed = call(&mut s, view.clone());
    for key in [
        "pixels",
        "image_block",
        "lighting",
        "azimuth",
        "direction",
        "shadow_strength",
    ] {
        assert_eq!(committed[key], proof[key]);
    }
    let unchanged = call(
        &mut s,
        json!({"action":"set_light","lighting":proof["lighting"]}),
    );
    assert_eq!(unchanged["changed"], false);
    assert_eq!(s.runtime.engine.history.depth(), depth + 1);
    let member = s.execute("sue_light", &local).unwrap();
    assert_eq!(member["values"], original["values"]);
    assert_eq!(member["shared_lighting"], true);
    history(&mut s, "undo");
    assert_eq!(
        call(&mut s, view.clone())["image_block"],
        before["image_block"]
    );
    history(&mut s, "redo");
    assert_eq!(call(&mut s, view)["image_block"], proof["image_block"]);
}

#[test]
fn light_anchors_and_follows_the_camera_without_replacing_lens_or_model_keys() {
    let root = Private::new().unwrap();
    let mut s = Session::boot(&root.0, true).unwrap();
    let (camera, model) = scene(&mut s, true);
    let model_key = s
        .execute(
            "sue_light",
            &json!({"action":"key","layer":model,"frame":10,"fog":0.25}),
        )
        .unwrap();
    for (frame, yaw) in [(0, 0), (10, 40)] {
        call(
            &mut s,
            json!({"action":"key_camera","camera":camera,"frame":frame,"yaw":yaw,"ease":"linear"}),
        );
    }
    let base = call(
        &mut s,
        json!({"action":"set_light","lighting":{
        "enabled":true,"angle":-60,"elevation":20,"intensity":1,"ambient":0.25,
        "opacity":0.5,"follow":0.5,"tint":[0,0,0]}}),
    );
    let first = call(
        &mut s,
        json!({"action":"key_light","frame":10,"ease":"linear","lighting":{
        "angle":20,"elevation":40,"intensity":0.5,"tint":[1,0.5,0]}}),
    );
    assert_eq!(first["key_frames"], json!([0, 10]));
    assert_eq!(first["keyed_fields"].as_array().unwrap().len(), 10);
    assert_eq!(first["static_editable"], false);
    assert_eq!(first["key_editable"], true);
    assert_eq!(
        call(&mut s, json!({"action":"light","frame":0}))["lighting"],
        base["stored"]
    );
    let read = json!({"action":"light","camera":camera,"frame":5});
    let half = call(&mut s, read.clone());
    assert_eq!(half["active"], true);
    assert_eq!(half["at_key"], false);
    assert_eq!(half["lighting"]["angle"], -20.);
    assert_eq!(half["lighting"]["elevation"], 30.);
    assert_eq!(half["lighting"]["tint"], json!([0.5, 0.25, 0.]));
    assert_eq!(half["camera_yaw"], 20.);
    assert_eq!(half["azimuth"], -10.);
    assert_eq!(half["shadow_strength"], 0.28125);
    let list = json!({"action":"list","frame":5});
    let listed = call(&mut s, list.clone());
    assert_eq!(listed["lighting"], half["lighting"]);
    assert_eq!(listed["camera_keys"], json!([0, 10]));
    assert_eq!(listed["light_keyed"], true);
    assert_eq!(listed["light_at_key"], false);
    let shot = json!({"action":"preview_light","frame":5,"side":96});
    let live = call(&mut s, shot.clone());
    let proposed = call(
        &mut s,
        json!({"action":"preview_light","frame":5,"side":96,"lighting":half["lighting"]}),
    );
    assert_eq!(live["image_block"], proposed["image_block"]);
    reject(&mut s, json!({"action":"set_light","lighting":{"angle":1}}));
    reject(
        &mut s,
        json!({"action":"key_light","frame":10,"lighting":{"intensity":1}}),
    );
    let off = call(
        &mut s,
        json!({"action":"set_light","lighting":{"enabled":false}}),
    );
    assert_eq!(off["key_frames"], json!([0, 10]));
    let still = call(&mut s, read.clone());
    assert_eq!(still["lighting"]["angle"], half["lighting"]["angle"]);
    assert_eq!(still["shadow_strength"], 0.);
    assert_eq!(
        s.execute(
            "sue_light",
            &json!({"action":"inspect","layer":model,"frame":10})
        )
        .unwrap()["values"],
        model_key["values"]
    );
    history(&mut s, "undo");
    assert_eq!(call(&mut s, read.clone())["lighting"], half["lighting"]);

    let removed = call(&mut s, json!({"action":"remove_light_key","frame":10}));
    assert_eq!(removed["key_frames"], json!([0]));
    assert_eq!(removed["at_key"], false);
    assert_eq!(removed["lighting"], base["lighting"]);
    assert_eq!(
        call(&mut s, list.clone())["camera_keys"],
        listed["camera_keys"]
    );
    history(&mut s, "undo");
    assert_eq!(call(&mut s, read)["lighting"], half["lighting"]);
    history(&mut s, "redo");
    assert_eq!(call(&mut s, list)["view"], listed["view"]);
}

#[test]
fn replacement_preserves_manual_handles_and_reset_keys_numeric_defaults_only() {
    let root = Private::new().unwrap();
    let mut s = Session::boot(&root.0, true).unwrap();
    let (camera, _) = scene(&mut s, true);
    let id = camera.as_str().unwrap().parse::<EntityId>().unwrap();
    let saved = call(
        &mut s,
        json!({"action":"set_light","lighting":{"enabled":true,"angle":-30,"ambient":0.75}}),
    );
    call(
        &mut s,
        json!({"action":"key_light","frame":12,"lighting":{"angle":60,"intensity":0.5}}),
    );
    s.context(|cx| {
        let handle = graph::Drag::Handle {
            start: Time::ZERO,
            side: graph::Side::Out,
            offset: [0.05, 0.1],
        };
        let edit = graph::edit(cx.arena(), id, sun::CHANNELS[2], handle).unwrap();
        cx.apply(ArenaEdit(edit))
    })
    .unwrap();
    let request =
        json!({"action":"key_light","frame":0,"replace":true,"lighting":{"intensity":1.5}});
    let replaced = call(&mut s, request.clone());
    assert_eq!(replaced["manual_fields"], json!(["intensity"]));
    assert_eq!(replaced["ease"], "smooth");
    let mut wrong = request;
    wrong["ease"] = "linear".into();
    reject(&mut s, wrong);
    let mut adjust = json!({"action":"ease_light","frame":0,"ease":"hold"});
    reject(&mut s, adjust.clone());
    adjust["replace"] = true.into();
    let eased = call(&mut s, adjust);
    assert_eq!(eased["manual_fields"], json!([]));
    assert_eq!(eased["ease"], "hold");
    reject(&mut s, json!({"action":"reset_light","frame":0}));
    let reset = call(
        &mut s,
        json!({"action":"reset_light","frame":0,"replace":true}),
    );
    assert_eq!(
        reset["lighting"],
        values(Light {
            enabled: true,
            ..Light::default()
        })
    );
    assert_eq!(reset["stored"], saved["lighting"]);
    assert_eq!(reset["ease"], "hold");
    let inspect = json!({"action":"light","frame":7});
    assert_eq!(call(&mut s, inspect)["lighting"], reset["lighting"]);
    history(&mut s, "undo");
    assert_eq!(
        call(&mut s, json!({"action":"light"}))["lighting"],
        eased["lighting"]
    );
    history(&mut s, "undo");
    assert_eq!(
        call(&mut s, json!({"action":"light"}))["manual_fields"],
        json!(["intensity"])
    );
    call(&mut s, json!({"action":"remove_light_key","frame":12}));
    let cleared = call(&mut s, json!({"action":"remove_light_key","frame":0}));
    assert_eq!(cleared["keyed"], false);
    assert_eq!(cleared["lighting"], saved["lighting"]);
}

#[test]
fn invalid_targets_settings_frames_and_probes_never_edit_a_camera() {
    let root = Private::new().unwrap();
    let mut s = Session::boot(&root.0, true).unwrap();
    let (camera, model) = scene(&mut s, false);
    reject(&mut s, json!({"action":"key_light","frame":0}));
    let (active, _) = scene(&mut s, true);
    for args in [
        json!({"action":"light","camera":camera}),
        json!({"action":"set_light","camera":camera,"lighting":{"angle":30}}),
        json!({"action":"set_light","camera":model,"lighting":{"enabled":true}}),
        json!({"action":"set_light","camera":active,"frame":0,"lighting":{"angle":30}}),
        json!({"action":"set_light"}),
        json!({"action":"light","lighting":{"enabled":false}}),
        json!({"action":"light","offset":-1}),
        json!({"action":"light","side":64}),
        json!({"action":"key_light"}),
        json!({"action":"key_light","frame":20}),
        json!({"action":"key_light","frame":0.5}),
        json!({"action":"key_light","frame":2,"replace":true}),
        json!({"action":"ease_light","frame":0}),
        json!({"action":"ease_light","frame":0,"ease":"hold"}),
        json!({"action":"reset_light","frame":1,"lighting":{"angle":45}}),
        json!({"action":"remove_light_key","frame":0}),
        json!({"action":"preview_light","side":1025}),
        json!({"action":"preview_light","points":[]}),
        json!({"action":"preview_light","points":[[96,0]]}),
        json!({"action":"preview_light","points":[[0,72]]}),
        json!({"action":"preview_light","points":[[0.5,0.5]]}),
        json!({"action":"preview_light","points":vec![[1,1];65]}),
    ] {
        reject(&mut s, args);
    }
    for bad in [
        json!({}),
        json!({"enabled":1}),
        json!({"angle":180.00000001}),
        json!({"elevation":-90}),
        json!({"intensity":2.1}),
        json!({"ambient":-0.001}),
        json!({"follow":true}),
        json!({"opacity":1.2}),
        json!({"softness":"soft"}),
        json!({"tint":[0,0]}),
        json!({"tint":[0,0,0,0]}),
        json!({"tint":[0,0,1.1]}),
        json!({"angle":0,"azimuth":10}),
    ] {
        reject(&mut s, json!({"action":"preview_light","lighting":bad}));
        reject(
            &mut s,
            json!({"action":"key_light","frame":0,"lighting":bad}),
        );
    }
    let static_edit = json!({"action":"set_light","lighting":{"enabled":true}});
    let key = json!({"action":"key_light","frame":3,"lighting":{"angle":50}});
    call(&mut s, key);
    let id = active.as_str().unwrap().parse::<EntityId>().unwrap();
    let page = s.picture().unwrap();
    for layer in [id, page] {
        s.context(|cx| cx.apply(ArenaEdit(doc::set(layer, picture::LOCKED, true))))
            .unwrap();
        assert_eq!(call(&mut s, json!({"action":"light"}))["editable"], false);
        reject(&mut s, static_edit.clone());
        reject(&mut s, json!({"action":"remove_light_key","frame":3}));
        history(&mut s, "undo");
    }
    s.context(|cx| {
        let mut seq = anim::timeline(cx.arena(), page).unwrap().clone();
        let row = seq
            .tracks
            .iter_mut()
            .find(|row| setup::track_layer(row) == Some(id))
            .unwrap();
        row.locked = true;
        cx.apply(ArenaEdit(anim::set(page, seq, "Lock camera row")))
    })
    .unwrap();
    reject(&mut s, static_edit.clone());
    reject(&mut s, json!({"action":"key_light","frame":4}));
    history(&mut s, "undo");
    s.context(|cx| cx.apply(ArenaEdit(motion::enable_keyframes(id, false))))
        .unwrap();
    let paused = call(&mut s, json!({"action":"light"}));
    assert_eq!(paused["active"], false);
    assert_eq!(paused["paused"], true);
    assert_eq!(paused["keyed"], true);
    assert_eq!(paused["key_editable"], false);
    reject(
        &mut s,
        json!({"action":"set_light","lighting":{"opacity":0}}),
    );
    reject(&mut s, json!({"action":"remove_light_key","frame":3}));
    let switched = call(&mut s, static_edit);
    assert_eq!(switched["lighting"]["enabled"], true);
    assert_eq!(switched["key_frames"], paused["key_frames"]);
}

#[test]
fn cast_opacity_changes_a_projected_wall_pixel_without_painting_the_source() {
    use sue_core::{PixelFormat, RasterTile2D};
    let root = Private::new().unwrap();
    let mut s = Session::boot(&root.0, true).unwrap();
    let (_, sphere) = scene(&mut s, false);
    let picture = s.picture().unwrap();
    let wall = s.context(|cx| {
        let tile =
            RasterTile2D::from_bytes(96, 72, PixelFormat::Rgba8, vec![255; 96 * 72 * 4]).unwrap();
        let (edit, id) =
            doc::add_layer_pixels(cx.arena(), picture, None, "White wall".into(), tile).unwrap();
        cx.apply(ArenaEdit(edit)).unwrap();
        id
    });
    call(&mut s, json!({"action":"attach","member":wall.to_string()}));
    call(
        &mut s,
        json!({"action":"place","member":wall.to_string(),"z":-0.8,"scale":1.5}),
    );
    call(
        &mut s,
        json!({"action":"place","member":sphere,"x":0,"y":0,"z":0,"scale":0.3}),
    );
    let points: Vec<_> = (0..64)
        .map(|i| [25 + 3 * (i % 16), 36 + 3 * (i / 16)])
        .collect();
    let mut request = json!({
        "action":"preview_light","points":points,
        "lighting":{"enabled":true,"angle":40,"elevation":15,"ambient":0.2,"intensity":1,
            "opacity":0,"softness":0,"tint":[0,0,0]}
    });
    let plain = call(&mut s, request.clone());
    request["lighting"]["opacity"] = 1.into();
    let shadow = call(&mut s, request);
    let bright = plain["pixels"].as_array().unwrap();
    let shaded = shadow["pixels"].as_array().unwrap();
    assert_eq!(bright.len(), 64);
    assert!(bright.iter().zip(shaded).any(|(a, b)| {
        a["rgba"] == json!([255, 255, 255, 255])
            && b["rgba"][3] == 255
            && b["rgba"][0].as_u64().is_some_and(|red| red < 200)
    }));
    assert_eq!(plain["revision"], shadow["revision"]);
    call(
        &mut s,
        json!({"action":"set_light","lighting":shadow["lighting"],"if_revision":shadow["revision"]}),
    );
    let actual = call(&mut s, json!({"action":"preview_light","points":points}));
    assert_eq!(actual["pixels"], shadow["pixels"]);
    // The same illuminated sphere remains in the shot. Either switch
    // alone must remove its cast shadow on the drawing.
    for switch in [
        json!({"action":"set_shadows","member":sphere,"casts":false}),
        json!({"action":"set_shadows","member":wall.to_string(),"receives":false}),
    ] {
        let changed = call(&mut s, switch);
        assert_eq!(changed["changed"], true);
        let clear = call(&mut s, json!({"action":"preview_light","points":points}));
        assert_eq!(clear["pixels"], plain["pixels"]);
        history(&mut s, "undo");
        let restored = call(&mut s, json!({"action":"preview_light","points":points}));
        assert_eq!(restored["pixels"], shadow["pixels"]);
    }
    let tile = doc::raster(&s.runtime.engine.world.arena, wall).unwrap();
    assert!(tile.bytes().unwrap().iter().all(|&n| n == 255));
}

#[test]
fn switches_on_a_nested_source_belong_to_its_member_and_undo_together() {
    let root = Private::new().unwrap();
    let mut s = Session::boot(&root.0, true).unwrap();
    let (camera, sphere) = scene(&mut s, false);
    let page = s.picture().unwrap();
    let (folder, child) = s.context(|cx| {
        let (spawn, child) = doc::add_vector_layer(cx.arena(), page, None, "Ink".into()).unwrap();
        cx.apply(ArenaEdit(spawn)).unwrap();
        let (group, folder) = doc::new_folder(cx.arena(), page, Some(child), true);
        cx.apply(ArenaEdit(group)).unwrap();
        (folder, child)
    });
    let ink = child.to_string();
    call(
        &mut s,
        json!({"action":"attach","camera":camera,"member":folder.to_string()}),
    );
    let listing = call(&mut s, json!({"action":"list","camera":camera}));
    let model = listing["members"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["id"] == sphere)
        .unwrap();
    assert_eq!(model["casts"], true);
    assert_eq!(model["receives"], true);
    let read = json!({"action":"light","camera":camera,"member":ink});
    let original = call(&mut s, read.clone());
    assert_eq!(original["lighting"]["enabled"], false);
    assert_eq!(original["shadows_editable"], true);
    assert_eq!(original["casts"], false);
    assert_eq!(original["receives"], true);
    assert_eq!(original["member"], folder.to_string());
    assert_eq!(original["requested_layer"], ink);
    let depth = s.runtime.engine.history.depth();
    let mut set = json!({"action":"set_shadows","camera":camera,"member":ink,
        "casts":true,"receives":false,"if_revision":original["revision"]});
    let changed = call(&mut s, set.clone());
    assert_eq!(changed["member"], folder.to_string());
    assert_eq!(changed["requested_layer"], ink);
    assert_eq!(changed["casts"], true);
    assert_eq!(changed["receives"], false);
    assert_eq!(s.runtime.engine.history.depth(), depth + 1);
    assert!(reject(&mut s, set.clone()).contains("Stale revision"));
    set["if_revision"] = changed["revision"].clone();
    assert_eq!(call(&mut s, set)["changed"], false);
    assert_eq!(s.runtime.engine.history.depth(), depth + 1);
    let direct = call(
        &mut s,
        json!({"action":"light","member":folder.to_string()}),
    );
    assert_eq!(direct["casts"], true);
    assert_eq!(direct["receives"], false);
    history(&mut s, "undo");
    let undo = call(&mut s, read.clone());
    assert_eq!(undo["casts"], false);
    assert_eq!(undo["receives"], true);
    history(&mut s, "redo");
    let restored = call(&mut s, read.clone());
    assert_eq!(restored["casts"], true);
    assert_eq!(restored["receives"], false);
    assert_eq!(restored["lighting"], original["lighting"]);

    let clear = json!({"action":"set_shadows","camera":camera,"member":ink,"casts":false});
    for layer in [
        page,
        camera.as_str().unwrap().parse().unwrap(),
        folder,
        child,
    ] {
        s.context(|cx| cx.apply(ArenaEdit(doc::set(layer, picture::LOCKED, true))))
            .unwrap();
        assert_eq!(call(&mut s, read.clone())["shadows_editable"], false);
        reject(&mut s, clear.clone());
        history(&mut s, "undo");
    }
    let other = call(&mut s, json!({"action":"new_camera"}));
    for bad in [
        json!({"action":"set_shadows","camera":camera,"member":ink}),
        json!({"action":"set_shadows","camera":camera,"member":ink,"casts":"yes"}),
        json!({"action":"set_shadows","camera":camera,"member":ink,"casts":false,"receives":1}),
        json!({"action":"set_shadows","camera":camera,"member":ink,"casts":false,"frame":0}),
        json!({"action":"set_shadows","camera":camera,"member":camera,"receives":true}),
        json!({"action":"set_shadows","camera":other["camera"],"member":ink,"casts":false}),
        json!({"action":"light","camera":other["camera"],"member":ink}),
    ] {
        reject(&mut s, bad);
    }
    assert_eq!(call(&mut s, read)["casts"], true);
}

#[test]
fn an_exposed_cel_addresses_its_plane_across_the_entire_track() {
    let root = Private::new().unwrap();
    let mut s = Session::boot(&root.0, true).unwrap();
    let (camera, _) = scene(&mut s, false);
    let plane = call(&mut s, json!({"action":"new_plane","camera":camera}));
    call(
        &mut s,
        json!({"action":"set_shadows","member":plane["member"],"receives":false}),
    );
    let track = call(
        &mut s,
        json!({"action":"animate_plane","member":plane["member"]}),
    );
    let next = call(
        &mut s,
        json!({"action":"new_cel","member":track["member"],"frame":5}),
    );
    let changed = call(
        &mut s,
        json!({"action":"set_shadows","camera":camera,"member":track["cel"],"casts":true}),
    );
    assert_eq!(changed["member"], track["member"]);
    assert_eq!(changed["requested_layer"], track["cel"]);
    let inspect = json!({"action":"light","camera":camera,"member":next["cel"],"frame":5});
    let later = call(&mut s, inspect.clone());
    assert_eq!(later["casts"], true);
    assert_eq!(later["receives"], false);
    assert_eq!(later["member"], track["member"]);
    history(&mut s, "undo");
    let restored = call(&mut s, inspect);
    assert_eq!(restored["casts"], false);
    assert_eq!(restored["receives"], false);
}
