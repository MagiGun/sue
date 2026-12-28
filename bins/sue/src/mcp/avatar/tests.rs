//! Exercise the registered tool on an actual layered picture, including
//! undo, publication and a fresh session reading the project.
use super::super::files::Private;
use super::*;

fn call(s: &mut Session, args: &Json) -> Json {
    let depth = s.runtime.engine.history.depth();
    let revision = s.runtime.revision();
    let reply = s
        .execute("sue_avatar", args)
        .unwrap_or_else(|e| panic!("{args} {e}"));
    let saved = args["action"] == "apply";
    assert_eq!(reply["changed"], saved);
    assert_eq!(s.runtime.engine.history.depth(), depth + usize::from(saved));
    if !saved {
        assert_eq!(revision, s.runtime.revision());
    }
    reply
}

fn reject(s: &mut Session, args: &Json) {
    let depth = s.runtime.engine.history.depth();
    let revision = s.runtime.revision();
    assert!(s.execute("sue_avatar", args).is_err(), "{args}");
    assert_eq!(s.runtime.engine.history.depth(), depth);
    assert_eq!(s.runtime.revision(), revision);
}

fn art(s: &mut Session) -> [String; 3] {
    let base = s
        .execute(
            "sue_canvas",
            &json!({"action":"new","transparent":true,"width":96,"height":64}),
        )
        .unwrap()["layer"]
        .clone();
    s.execute(
        "sue_layer",
        &json!({"action":"update","layer":base,"name":"Face"}),
    )
    .unwrap();
    let mut layers = Vec::new();
    for (name, d, fill) in [
        ("Face", "M16 8 L80 8 80 56 16 56 Z", "#305080"),
        ("Eye L", "M24 20 L36 20 36 32 24 32 Z", "#ff0000"),
        ("Blink L", "M24 25 L36 25 36 27 24 27 Z", "#201432"),
    ] {
        let id = if name == "Face" {
            base.clone()
        } else {
            s.execute("sue_canvas", &json!({"action":"layer","name":name}))
                .unwrap()["layer"]
                .clone()
        };
        s.execute(
            "sue_path",
            &json!({"layer":id,"paths":[{"d":d,"fill":fill}]}),
        )
        .unwrap();
        if name == "Blink L" {
            s.execute(
                "sue_layer",
                &json!({"action":"update","layer":id,"visible":false}),
            )
            .unwrap();
        }
        layers.push(id.as_str().unwrap().to_owned());
    }
    layers.try_into().unwrap()
}

fn proposal(base: &str, eye: &str) -> Json {
    json!({
        "action":"preview","layer":eye,"head":[16,8,80,56],
        "bindings":[{"layer":base,"role":"static"},{"layer":eye,"role":"static",
            "clip":base,"pivot":[24,16],"strength":0.75,"grid":8}],
        "forms":[{"layer":eye,"channel":"head_yaw","stop":4,"shift":[12,0],"opacity":0.5,
            "pins":[{"position":[30,26],"shift":[0,2],"radius":8}]}],
        "quick":"neutral","pose":{"head_yaw":30},"save_expression":"Look right"
    })
}

fn history(s: &mut Session, kind: &str) {
    let reply = s.execute("sue_action", &json!({"kind":kind})).unwrap();
    assert_eq!(reply["history_moved"], true);
}

fn near(v: &Json, n: f64) {
    assert!((v.as_f64().unwrap() - n).abs() < 1e-4, "{v} != {n}");
}

#[test]
fn numeric_preview_matches_one_edit_undo_redo_and_reopened_forms() {
    let root = Private::new().unwrap();
    let mut s = Session::boot(&root.0, true).unwrap();
    let catalog = call(&mut s, &json!({"action":"list"}));
    assert_eq!(catalog["controls"][0]["id"], "head_yaw");
    near(&catalog["controls"][0]["axis"][4], 30.);
    let [base, eye, blink] = art(&mut s);
    let suggested = call(&mut s, &json!({"action":"suggest","layer":blink}));
    assert_eq!(suggested["saved"], false);
    assert_eq!(suggested["part"]["role"], "blink_l");
    assert_eq!(suggested["part"]["source_visible"], false);
    assert_eq!(suggested["part"]["empty"], false);

    let mut draft = proposal(&base, &eye);
    let mut test = draft.clone();
    let samples = json!([[30, 26], [42, 26], [0, 0], [42, 26]]);
    test["samples"] = samples.clone();
    test["edge"] = 48.into();
    let shown = call(&mut s, &test);
    assert!(
        s.avatar_cache
            .as_ref()
            .is_some_and(|studio| studio.buffer_bytes() > 0)
    );
    assert_eq!(shown["size"], json!([48, 32]));
    assert_eq!(shown["sample_size"], json!([96, 64]));
    assert_eq!(shown["image_block"]["mimeType"], "image/png");
    assert_eq!(shown["samples"][0]["rgba"], json!([48, 80, 128, 255]));
    assert_ne!(shown["samples"][0]["rgba"], shown["samples"][1]["rgba"]);
    assert_eq!(shown["samples"][1], shown["samples"][3]);
    assert_eq!(shown["samples"][2]["rgba"][3], 0);
    assert_eq!(shown["part"]["clip"], base);
    assert_eq!(shown["part"]["grid"], 8);
    near(&shown["part"]["effective_pivot"][0], 24.);
    near(&shown["part"]["posed_opacity"], 0.5);
    near(&shown["forms"][0]["shift"][0], 12.);
    near(&shown["forms"][0]["pins"][0]["position"][1], 26.);
    near(&shown["forms"][0]["pins"][0]["radius"], 8.);
    assert_eq!(shown["expressions"], json!(["Look right"]));
    let read = json!({"action":"inspect","layer":eye});
    let initial = call(&mut s, &read);
    assert_eq!(initial["part"]["role"], "eye_l");
    assert_eq!(initial["raw_raster"]["size"], json!([96, 64]));
    assert!(initial["raw_raster"]["alpha_bounds"].is_array());
    assert_eq!(initial["forms"], json!([]));
    draft["action"] = "apply".into();
    draft["if_revision"] = shown["revision"].clone();
    let kept = call(&mut s, &draft);
    assert_eq!(kept["part"], shown["part"]);
    assert_eq!(kept["saved"], true);
    reject(&mut s, &draft);
    reject(
        &mut s,
        &json!({"action":"apply","if_revision":shown["revision"],"pose":{"head_yaw":0}}),
    );
    history(&mut s, "undo");
    assert!(s.avatar_cache.is_none());
    assert_eq!(call(&mut s, &read)["saved"], false);
    history(&mut s, "redo");
    assert_eq!(call(&mut s, &read)["forms"], shown["forms"]);
    let fresh = call(&mut s, &json!({"action":"suggest","layer":eye}));
    assert_eq!(fresh["part"]["role"], "eye_l");
    assert_eq!(fresh["forms"], json!([]));
    assert_eq!(call(&mut s, &read)["part"]["role"], "static");
    let reset = call(
        &mut s,
        &json!({"action":"preview","layer":eye,"reset":true}),
    );
    assert_eq!(reset["part"]["role"], "eye_l");
    assert_eq!(reset["forms"], json!([]));
    assert_eq!(reset["expressions"], shown["expressions"]);
    let excluded = call(
        &mut s,
        &json!({"action":"preview","layer":eye,
        "bindings":[{"layer":eye,"role":"ignore","replace":true}]}),
    );
    assert_eq!(excluded["part"]["role"], "ignore");
    assert!(excluded["part"].get("index").is_none());
    assert!(excluded["part"].get("empty").is_none());
    assert_eq!(excluded["raw_raster"], initial["raw_raster"]);

    s.execute("sue_file", &json!({"action":"save","name":"View.sue"}))
        .unwrap();
    drop(s);
    let mut s = Session::boot(&root.0, true).unwrap();
    s.execute("sue_file", &json!({"action":"open","name":"View.sue"}))
        .unwrap();
    let reopened = call(&mut s, &read);
    assert_eq!(reopened["forms"], shown["forms"]);
    assert_eq!(reopened["part"], shown["part"]);
    let played = call(
        &mut s,
        &json!({"action":"preview","recall":"Look right","edge":48,"samples":samples}),
    );
    assert_eq!(played["image_block"], shown["image_block"]);
    assert_eq!(played["samples"], shown["samples"]);
}

#[test]
fn guarded_form_changes_expression_lifecycle_and_performance() {
    let root = Private::new().unwrap();
    let mut s = Session::boot(&root.0, true).unwrap();
    let [base, eye, _] = art(&mut s);
    let mut draft = proposal(&base, &eye);
    draft["action"] = "apply".into();
    call(&mut s, &draft);
    let perform = json!({"action":"preview","quick":"neutral",
        "perform":{"seconds":0,"follow":[96,0],"talk":0.75}});
    let motion = call(&mut s, &perform);
    near(&motion["pose"]["head_yaw"], 24.);
    near(&motion["pose"]["head_pitch"], -18.);
    near(&motion["pose"]["mouth_open"], 0.75);
    assert!(motion.get("image_block").is_none());
    let forms = Channel::ALL
        .iter()
        .take(9)
        .map(|c| {
            json!({
                "layer":eye,"channel":c.id(),"stop":0,"angle":3
            })
        })
        .collect::<Vec<_>>();
    let first = call(
        &mut s,
        &json!({"action":"preview","layer":eye,"forms":forms}),
    );
    assert_eq!(first["part"]["form_count"], 10);
    assert_eq!(first["forms"].as_array().unwrap().len(), 8);
    let tail = call(
        &mut s,
        &json!({"action":"preview","layer":eye,"forms":forms,"offset":first["next_offset"]}),
    );
    assert_eq!(tail["forms"].as_array().unwrap().len(), 2);
    assert!(tail["next_offset"].is_null());
    let mut edit = json!({"action":"apply","layer":eye,"forms":[
        {"layer":eye,"channel":"head_yaw","stop":4,"angle":17,"scale":[1,1.1]}
    ]});
    reject(&mut s, &edit);
    edit["forms"][0]["replace"] = true.into();
    let changed = call(&mut s, &edit);
    near(&changed["forms"][0]["angle"], 17.);
    assert_eq!(changed["forms"][0]["pins"].as_array().unwrap().len(), 1);
    near(&changed["forms"][0]["shift"][0], 12.);
    let hidden = call(
        &mut s,
        &json!({"action":"apply","layer":eye,"bindings":[{"layer":eye,"role":"ignore"}]}),
    );
    assert_eq!(hidden["part"]["role"], "ignore");
    let restored = call(
        &mut s,
        &json!({"action":"apply","layer":eye,"bindings":[{"layer":eye,"role":changed["part"]["role"]}]}),
    );
    assert_eq!(restored["forms"], changed["forms"]);
    let mut expression = json!({"action":"apply","quick":"wink","save_expression":"Look right"});
    reject(&mut s, &expression);
    expression["replace_expression"] = true.into();
    call(&mut s, &expression);
    let recalled = call(&mut s, &json!({"action":"preview","recall":"Look right"}));
    near(&recalled["pose"]["blink_l"], 1.);
    let remove = json!({"action":"apply","layer":eye,"remove_expression":"Look right",
        "forms":[{"layer":eye,"channel":"head_yaw","stop":4,"remove":true}],
        "bindings":[{"layer":eye,"pivot":null,"clip":null}],"head":null});
    let empty = call(&mut s, &remove);
    assert_eq!(empty["forms"], json!([]));
    assert_eq!(empty["expressions"], json!([]));
    assert!(empty["part"]["clip"].is_null());
    assert!(empty["part"]["pivot"].is_null());
    reject(&mut s, &remove);
    reject(&mut s, &json!({"action":"preview","recall":"Look right"}));
    history(&mut s, "undo");
    assert_eq!(
        call(&mut s, &json!({"action":"inspect","layer":eye}))["part"]["form_count"],
        1
    );
}

#[test]
fn all_player_exports_use_workspace_and_keep_rig_untouched() {
    let root = Private::new().unwrap();
    let mut s = Session::boot(&root.0, true).unwrap();
    art(&mut s);
    call(
        &mut s,
        &json!({"action":"apply","quick":"smile","save_expression":"Bright"}),
    );
    for name in [
        "Star.vrm",
        "Star.html",
        "Star.inp",
        "Star.psd",
        "Star.png",
        "Star.veado",
        "Star.save",
        "Star.pngRemix",
        "Star.zip",
    ] {
        let mut a = json!({"action":"export","name":name});
        if name.ends_with(".vrm") {
            a["vrm_author"] = "Han".into();
            a["vrm_user"] = "ExplicitlyLicensedPerson".into();
            a["vrm_commercial"] = true.into();
        }
        if name.ends_with(".veado") {
            a["include_expressions"] = true.into();
            a["edge"] = 48.into();
        }
        let result = call(&mut s, &a);
        let bytes = std::fs::read(root.0.join(name)).unwrap();
        assert_eq!(result["bytes"], bytes.len());
        assert_eq!(result["file"], name);
        match name {
            "Star.vrm" => {
                assert!(bytes.starts_with(b"glTF"));
                let meta = &result["vrm"];
                assert_eq!(meta["author"], "Han");
                assert_eq!(meta["use"], "ExplicitlyLicensedPerson");
                assert_eq!(meta["commercial"], true);
                assert_eq!(meta["redistribution"], false);
                assert_eq!(meta["version"], "0.0");
                assert!(
                    meta["expressions"]
                        .as_array()
                        .unwrap()
                        .contains(&json!("Neutral"))
                );
                assert!(!meta["missing_tracking"].as_array().unwrap().is_empty());
            }
            "Star.html" => {
                assert_eq!(result["expressions"], json!(["Bright"]));
                assert!(std::str::from_utf8(&bytes).unwrap().contains("Bright"));
            }
            "Star.inp" => {
                assert!(bytes.starts_with(b"TRNSRTS\0"));
                let meta = &result["inochi"];
                assert_eq!(
                    meta["clips"],
                    json!(["tracking_lost", "Bright", "Live - Bright"])
                );
                assert_eq!(meta["live_count"], 1);
                assert!(meta["texture_bytes"].as_u64().unwrap() > 0);
                let still = call(
                    &mut s,
                    &json!({"action":"export","name":"Other.inp","inochi_live":false,"inochi_texture":64}),
                );
                assert_eq!(still["inochi"]["clips"], json!(["tracking_lost", "Bright"]));
                assert_eq!(still["inochi"]["live_count"], 0);
                assert!(still["inochi"]["largest_texture"].as_u64().unwrap() <= 64);
                assert_eq!(still["size"], result["size"]);
            }
            "Star.psd" => assert!(bytes.starts_with(b"8BPS")),
            "Star.png" => {
                let png = sue_io::decode_png(&bytes).unwrap().tile;
                assert_eq!([png.width(), png.height()], [96, 64]);
                let shown = call(&mut s, &json!({"action":"preview","image":true}));
                assert_eq!(
                    shown["image_block"]["data"],
                    sue_io::publish::base64(&bytes)
                );
            }
            "Star.veado" => {
                assert!(bytes.starts_with(b"VEADOTUBE"));
                assert_eq!(result["state_count"], 2);
                assert_eq!(result["size"], json!([48, 32]));
            }
            "Star.save" => assert!(serde_json::from_slice::<Json>(&bytes).is_ok()),
            "Star.pngRemix" => assert!(bytes.len() > 40),
            "Star.zip" => assert_eq!(sue_io::zip::read_zip(&bytes).unwrap().len(), 4),
            _ => unreachable!(),
        }
        reject(&mut s, &a);
        assert_eq!(std::fs::read(root.0.join(name)).unwrap(), bytes);
    }
    for name in [
        "../Bad.inp",
        "CON.html",
        "/file.zip",
        "Star.sue",
        "Bad.veadomini",
    ] {
        reject(&mut s, &json!({"action":"export","name":name}));
    }
    reject(
        &mut s,
        &json!({"action":"export","name":"Rig.inp","quick":"wink"}),
    );
    reject(
        &mut s,
        &json!({"action":"export","name":"Rig.png","include_expressions":true}),
    );
    for request in [
        json!({"action":"export","name":"Rig.png","inochi_live":false}),
        json!({"action":"export","name":"Rig.inp","inochi_texture":63}),
        json!({"action":"export","name":"Rig.inp","inochi_texture":8193}),
        json!({"action":"export","name":"Rig.inp","inochi_live":1}),
        json!({"action":"apply","inochi_texture":512}),
        json!({"action":"preview","inochi_live":true}),
        json!({"action":"export","name":"Rig.inp","vrm_author":"Kiko"}),
        json!({"action":"export","name":"Rig.vrm","vrm_commercial":1}),
        json!({"action":"export","name":"Rig.vrm","vrm_author":"x".repeat(81)}),
        json!({"action":"export","name":"Rig.vrm","vrm_author":"x\ny"}),
        json!({"action":"export","name":"Rig.vrm","edge":640}),
        json!({"action":"preview","vrm_commercial":false}),
        json!({"action":"apply","vrm_author":"Alien"}),
        json!({"action":"export","name":"Rig.vrm","vrm_user":"public"}),
        json!({"action":"export","name":"Rig.vrm","vrm_user":false}),
        json!({"action":"export","name":"Rig.png","vrm_user":"Everyone"}),
    ] {
        reject(&mut s, &request);
    }
    assert!(!root.0.join("Rig.vrm").exists());
    assert!(!root.0.join("Rig.inp").exists());
}

#[test]
fn malformed_and_wrong_picture_proposals_never_land_in_history() {
    let root = Private::new().unwrap();
    let mut s = Session::boot(&root.0, true).unwrap();
    let [base, eye, _] = art(&mut s);
    let page = s.picture().unwrap();
    let apply = proposal(&base, &eye);
    for patch in [
        json!({"picture":eye}),
        json!({"layer":page.to_string()}),
        json!({"offset":u64::MAX}),
        json!({"pose":{"gaze_x":2}}),
        json!({"pose":{"head_yaw":"12"}}),
        json!({"pose":{"gaze_y":1e99}}),
        json!({"pose":{"smily":0}}),
        json!({"perform":{"seconds":0,"talk":1.1}}),
        json!({"head":[56,12,32,20]}),
        json!({"bindings":[{"layer":base,"role":"face"},{"layer":eye,"grid":1}]}),
        json!({"bindings":[{"layer":eye,"role":"face"},{"layer":eye,"role":"eye_l"}]}),
        json!({"bindings":[{"layer":base,"clip":eye}]}),
        json!({"bindings":[{"layer":eye,"clip":eye}]}),
        json!({"bindings":[{"layer":eye,"role":"unknown"}]}),
        json!({"bindings":[{"layer":eye,"pivot":[2,3,4]}]}),
        json!({"bindings":[{"layer":eye,"strength":false}]}),
        json!({"bindings":[{"layer":eye,"grid":u64::MAX}]}),
        json!({"forms":[{"layer":eye,"channel":"head_yaw","stop":30,"angle":2}]}),
        json!({"forms":[{"layer":eye,"channel":"head_yaw","stop":1,"angle":4,"replace":true}]}),
        json!({"forms":[{"layer":eye,"channel":"head_yaw","stop":1,"shift":[0,0],"pins":[
            {"position":[1,2],"shift":[3,4],"radius":0}]}]}),
        json!({"forms":[{"layer":eye,"channel":"head_yaw","stop":1,"pins":[],"typo":true}]}),
        json!({"forms":[apply["forms"][0],apply["forms"][0]]}),
        json!({"save_expression":"  "}),
        json!({"quick":"neutral","recall":"Smile"}),
        json!({"edge":50}),
    ] {
        let mut args = apply.clone();
        args["action"] = "apply".into();
        args.as_object_mut()
            .unwrap()
            .extend(patch.as_object().unwrap().clone());
        reject(&mut s, &args);
    }
    for points in [
        json!([[96, 0]]),
        json!([[0, -1]]),
        json!([[0.5, 0]]),
        json!([]),
    ] {
        reject(&mut s, &json!({"action":"preview","samples":points}));
    }
    let batch = json!({"steps":[{"tool":"sue_avatar","arguments":{"action":"preview","edge":32}}]});
    assert!(s.execute("sue_batch", &batch).is_err());
    s.context(|cx| cx.apply(ArenaEdit(doc::set(page, picture::LOCKED, true))))
        .unwrap();
    reject(&mut s, &json!({"action":"apply"}));
    let report = call(&mut s, &json!({"action":"inspect"}));
    assert_eq!(report["picture_locked"], true);
    assert_eq!(report["saved"], false);
}

#[test]
fn create_the_template_on_a_fresh_cpu_session_and_edit_by_stable_ids() {
    let root = Private::new().unwrap();
    let mut s = Session::boot(&root.0, true).unwrap();
    let depth = s.runtime.engine.history.depth();
    for width in [127_u64, 4097, u64::from(u32::MAX) + 200] {
        assert!(
            s.execute("sue_avatar", &json!({"action":"template","width":width}))
                .is_err()
        );
    }
    let scene = s
        .execute(
            "sue_avatar",
            &json!({"action":"template","width":256,"height":288}),
        )
        .unwrap();
    assert_eq!(s.runtime.engine.history.depth(), depth + 1);
    assert_eq!(scene["size"], json!([256, 288]));
    let parts = scene["layers"].as_array().unwrap();
    assert_eq!(parts.len(), 31);
    assert!(
        parts
            .iter()
            .any(|p| p["id"] == scene["layer"] && p["role"] == "face")
    );
    let state = call(&mut s, &json!({"action":"inspect","layer":scene["layer"]}));
    assert_eq!(state["part"]["role"], "face");
    assert_eq!(state["saved"], true);
}

#[test]
fn take_preview_is_disposable_and_one_edit_replays_after_reopen() {
    let root = Private::new().unwrap();
    let mut s = Session::boot(&root.0, true).unwrap();
    let [_, eye, _] = art(&mut s);
    let original = |s: &Session| {
        doc::raster(&s.runtime.engine.world.arena, eye.parse().unwrap())
            .unwrap()
            .bytes()
            .unwrap()
            .to_vec()
    };
    let pixels = original(&s);
    let catalog = call(&mut s, &json!({"action":"list"}));
    assert_eq!(catalog["take"]["frames"], json!([1, 360]));
    assert_eq!(catalog["take"]["default_fps"], 12);
    call(
        &mut s,
        &json!({"action":"apply","quick":"neutral","pose":{"blink_l":1},
        "save_expression":"Closed"}),
    );
    let read = json!({"action":"inspect","layer":eye});
    let before = call(&mut s, &read);
    assert_eq!(before["take"]["key_count"], 0);
    assert_eq!(before["take"]["frames"], 72);
    let take = json!({"fps":8,"frames":10,"keys":[
        {"op":"insert","frame":1,"quick":"neutral","ease":"linear"},
        {"op":"insert","frame":5,"recall":"Closed","pose":{"head_roll":4},"ease":"hold"},
        {"op":"insert","frame":9,"quick":"smile"}
    ]});
    let probes = json!([[30, 22], [29, 26], [0, 0]]);
    let draft = json!({"action":"preview","layer":eye,"take":take,"frame":3.5,
        "samples":probes,"image":true});
    let preview = call(&mut s, &draft);
    let manual = call(
        &mut s,
        &json!({"action":"preview","layer":eye,"quick":"neutral",
        "pose":{"blink_l":0.625,"head_roll":2.5},"samples":probes,"image":true}),
    );
    for k in ["pose", "part", "samples", "image_block"] {
        assert_eq!(preview[k], manual[k], "{k}");
    }
    assert_eq!(call(&mut s, &read), before);
    let edit = json!({"action":"apply","take":take,"if_revision":preview["revision"]});
    let kept = call(&mut s, &edit);
    assert_eq!(kept["pose"], before["pose"]);
    assert_eq!(kept["take"], preview["take"]);
    assert_eq!(kept["take"]["keys"][2]["ease"], "smooth");
    reject(
        &mut s,
        &json!({"action":"apply","take":{"fps":7},"if_revision":preview["revision"]}),
    );
    let held = call(&mut s, &json!({"action":"preview","frame":7}));
    assert_eq!(held["pose"], kept["take"]["keys"][1]["pose"]);
    history(&mut s, "undo");
    assert_eq!(call(&mut s, &read)["take"], before["take"]);
    history(&mut s, "redo");
    for query in [
        read.clone(),
        json!({"action":"suggest","key_offset":0}),
        json!({"action":"preview","reset":true,"key_offset":0}),
    ] {
        assert_eq!(call(&mut s, &query)["take"], kept["take"]);
    }
    s.execute("sue_file", &json!({"action":"save","name":"Loop.sue"}))
        .unwrap();
    drop(s);
    let mut s = Session::boot(&root.0, true).unwrap();
    s.execute("sue_file", &json!({"action":"open","name":"Loop.sue"}))
        .unwrap();
    assert_eq!(call(&mut s, &read)["take"], kept["take"]);
    let wrapped = call(
        &mut s,
        &json!({"action":"preview","frame":13.5,"samples":probes}),
    );
    assert_eq!(wrapped["samples"], preview["samples"]);
    assert_eq!(wrapped["pose"], preview["pose"]);
    assert_eq!(original(&s), pixels);
}

#[test]
fn take_rejections_are_atomic_and_shifts_keep_values_when_shortening() {
    let root = Private::new().unwrap();
    let mut s = Session::boot(&root.0, true).unwrap();
    art(&mut s);
    let mut keys = (1..=8)
        .map(|frame| json!({"op":"insert","frame":frame}))
        .collect::<Vec<_>>();
    keys.push(json!({"op":"insert","frame":93,"ease":"hold","pose":{"head_yaw":12}}));
    call(
        &mut s,
        &json!({"action":"apply","take":{"frames":100,"keys":keys}}),
    );
    let read = json!({"action":"inspect"});
    let first = call(&mut s, &read);
    assert_eq!(first["take"]["keys"].as_array().unwrap().len(), 8);
    assert_eq!(first["take"]["key_count"], 9);
    let more = json!({"action":"inspect","key_offset":first["take"]["next_offset"]});
    let last = call(&mut s, &more);
    assert_eq!(last["take"]["keys"][0]["frame"], 93);
    assert!(last["take"]["next_offset"].is_null());
    for bad in [
        json!({}),
        json!({"keys":[]}),
        json!({"frames":1.5}),
        json!({"frames":361}),
        json!({"frames":92}),
        json!({"fps":0}),
        json!({"fps":61}),
        json!({"fps":u64::MAX}),
        json!({"keys":[{"op":"insert","frame":1}]}),
        json!({"keys":[{"op":"replace","frame":9}]}),
        json!({"keys":[{"op":"shift","frame":1,"to":2}]}),
        json!({"keys":[{"op":"delete","frame":9}]}),
        json!({"keys":[{"op":"insert","frame":0}]}),
        json!({"keys":[{"op":"insert","frame":101}]}),
        json!({"keys":[{"op":"delete","frame":1,"ease":"hold"}]}),
        json!({"keys":[{"op":"replace","frame":1,"quick":false}]}),
        json!({"keys":[{"op":"replace","frame":2,"ease":"slow"}]}),
        json!({"keys":[{"op":"replace","frame":2,"recall":"missing"}]}),
        json!({"keys":[{"op":"delete","frame":1},{"op":"replace","frame":93,"pose":{"blink_l":2}}]}),
    ] {
        reject(&mut s, &json!({"action":"apply","quick":"wink","take":bad}));
    }
    reject(
        &mut s,
        &json!({"action":"apply","take":{"fps":10},"frame":1}),
    );
    reject(&mut s, &json!({"action":"preview","frame":0}));
    reject(
        &mut s,
        &json!({"action":"preview","frame":1,"quick":"wink"}),
    );
    reject(
        &mut s,
        &json!({"action":"apply","take":{"fps":10},"key_offset":10}),
    );
    assert_eq!(call(&mut s, &read), first);
    assert_eq!(call(&mut s, &more), last);
    let after = call(
        &mut s,
        &json!({"action":"apply","take":{"frames":8,"keys":[
            {"op":"replace","frame":93,"pose":{"head_roll":7}},
            {"op":"delete","frame":2},{"op":"shift","frame":93,"to":2},
            {"op":"replace","frame":1,"ease":"linear"}
        ]}}),
    );
    assert_eq!(after["take"]["frames"], 8);
    assert_eq!(after["take"]["keys"][0]["ease"], "linear");
    let moved = &after["take"]["keys"][1];
    assert_eq!(moved["frame"], 2);
    assert_eq!(moved["ease"], "hold");
    near(&moved["pose"]["head_yaw"], 12.);
    near(&moved["pose"]["head_roll"], 7.);
    history(&mut s, "undo");
    assert_eq!(call(&mut s, &more)["take"], last["take"]);
}

#[test]
fn take_item_archive_matches_idle_and_keyed_png_frames() {
    let root = Private::new().unwrap();
    let mut s = Session::boot(&root.0, true).unwrap();
    art(&mut s);
    for (source, take) in [
        ("idle", json!({"fps":9,"frames":3})),
        (
            "take",
            json!({"keys":[
                {"op":"insert","frame":1,"quick":"neutral","ease":"linear"},
                {"op":"insert","frame":3,"quick":"wink"}
            ]}),
        ),
    ] {
        call(&mut s, &json!({"action":"apply","take":take}));
        let read = json!({"action":"inspect"});
        let before = call(&mut s, &read);
        let name = format!("{source}.ITEM.zip");
        let export = json!({"action":"export","name":name,"edge":48});
        let result = call(&mut s, &export);
        assert_eq!(result["format"], "item.zip");
        assert_eq!(result["fps"], 9);
        assert_eq!(result["frame_count"], 3);
        assert_eq!(result["size"], json!([48, 32]));
        assert_eq!(result["source"], source);
        let bytes = std::fs::read(root.0.join(&name)).unwrap();
        let frames = sue_io::zip::read_zip(&bytes).unwrap();
        assert_eq!(frames.len(), 3);
        for (i, (path, data)) in frames.iter().enumerate() {
            let frame = i + 1;
            assert_eq!(path, &format!("Sue Avatar 9 fps/Frame {frame:03}.png"));
            let still = format!("{source}{frame}.png");
            let png = call(
                &mut s,
                &json!({"action":"export","name":still,"frame":frame,"edge":48}),
            );
            let shown = call(&mut s, &json!({"action":"preview","frame":frame,"edge":48}));
            assert_eq!(png["frame"], frame);
            assert_eq!(png["pose"], shown["pose"]);
            let file = std::fs::read(root.0.join(still)).unwrap();
            assert_eq!(shown["image_block"]["data"], sue_io::publish::base64(&file));
            let decoded = sue_io::decode_png(data).unwrap().tile;
            assert_eq!([decoded.width(), decoded.height()], [48, 32]);
            assert_eq!(
                decoded.bytes().unwrap(),
                sue_io::decode_png(&file).unwrap().tile.bytes().unwrap()
            );
        }
        reject(&mut s, &export);
        assert_eq!(call(&mut s, &read), before);
    }
    for args in [
        json!({"action":"export","name":"Wrong.item.zip","quick":"wink"}),
        json!({"action":"export","name":"Wrong.item.zip","frame":1}),
        json!({"action":"export","name":"Wrong.item.zip","take":{"frames":2}}),
        json!({"action":"export","name":"Wrong.zip","frame":1}),
        json!({"action":"export","name":"Wrong.png","frame":1,"pose":{"smile":1}}),
    ] {
        reject(&mut s, &args);
        assert!(!root.0.join(args["name"].as_str().unwrap()).exists());
    }
}
