//! Exercise the registered tool and native transaction, including Undo.
use super::super::{Session, files::Private};
use super::*;
use sue_paint::brush::Tip;

fn scene(s: &mut Session, extra: usize) -> (EntityId, [EntityId; 2]) {
    scene_with_extras(s, [extra; 2])
}

fn scene_with_extras(s: &mut Session, extras: [usize; 2]) -> (EntityId, [EntityId; 2]) {
    scene_with_end(s, extras, 10)
}

fn scene_with_end(s: &mut Session, extras: [usize; 2], end: u32) -> (EntityId, [EntityId; 2]) {
    s.execute(
        "sue_canvas",
        &json!({"action":"new","width":96,"height":64,"transparent":true}),
    )
    .unwrap();
    let page = s.picture().unwrap();
    s.context(|cx| {
        let timeline = anim::new_timeline(cx.arena(), page, 13, 16);
        cx.apply(ArenaEdit(timeline)).unwrap();
        let mut seq = anim::timeline(cx.arena(), page).unwrap().clone();
        let folder = anim::track_folder(&seq.tracks[0]).unwrap();
        let line = |points: &[[f32; 2]]| {
            vector::figure_line(
                points,
                Tip {
                    size: 3.,
                    ..Tip::default()
                },
                [[0.; 3], [1.; 3]],
                false,
            )
        };
        // The last cel was drawn in a different order and the top stroke
        // runs in the opposite direction, with one extra pen packet.
        let first = vec![
            line(&[[5., 5.], [25., 5.]]),
            line(&[[12., 15.], [12., 48.]]),
        ];
        let last = vec![
            line(&[[32., 25.], [32., 58.]]),
            line(&[[45., 15.], [38., 15.], [25., 15.]]),
        ];
        let keys = [(2, first), (end, last)].map(|(frame, mut lines)| {
            for i in 0..extras[usize::from(frame == end)] {
                let y = 2. + i as f32 * 3.;
                lines.push(line(&[[62., y], [77., y]]));
            }
            let (spawn, cel) = doc::add_vector_lines(
                cx.arena(),
                page,
                Some(folder),
                format!("Key {frame}"),
                &lines,
            )
            .unwrap();
            cx.apply(ArenaEdit(spawn)).unwrap();
            seq = anim::assign(&seq, 0, frame, Some(cel), page, 16);
            cel
        });
        cx.apply(ArenaEdit(anim::set(page, seq, "Expose keys")))
            .unwrap();
        (folder, keys)
    })
}

fn call(s: &mut Session, args: &Json) -> Json {
    s.execute("sue_between", args).unwrap()
}

fn rejected(s: &mut Session, mut args: Json) {
    let before = s.runtime.revision();
    let depth = s.runtime.engine.history.depth();
    if args["action"] == "apply" && args.get("if_revision").is_none() {
        args["if_revision"] = before.into();
    }
    assert!(s.execute("sue_between", &args).is_err(), "{args}");
    assert_eq!(s.runtime.revision(), before);
    assert_eq!(s.runtime.engine.history.depth(), depth);
}

fn history(s: &mut Session, kind: &str) {
    let reply = s.execute("sue_action", &json!({"kind":kind})).unwrap();
    assert_eq!(reply["history_moved"], true);
}

#[test]
fn corrected_pairs_bend_the_reviewed_cels_in_one_reversible_edit() {
    let root = Private::new().unwrap();
    let mut s = Session::boot(&root.0, true).unwrap();
    let (folder, [a, b]) = scene(&mut s, 0);
    let layer = folder.to_string();
    let page = s.picture().unwrap();
    let depth = s.runtime.engine.history.depth();
    let before = anim::timeline(&s.runtime.engine.world.arena, page)
        .unwrap()
        .clone();
    let auto = call(&mut s, &json!({"action":"plan","layer":layer,"frame":5}));
    assert_eq!(auto["changed"], false);
    assert_eq!(auto["first"], a.to_string());
    assert_eq!(auto["last"], b.to_string());
    assert_eq!(auto["start_frame"], 2);
    assert_eq!(auto["end_frame"], 10);
    assert_eq!(auto["frames"], json!([3, 4, 5, 6, 7, 8, 9]));
    assert_eq!(auto["pairs"][0]["to"], 1);
    assert_eq!(auto["pairs"][0]["reverse"], true);
    assert_eq!(auto["strokes"][0]["last_points"][0], json!([25., 15.]));
    let proof = call(
        &mut s,
        &json!({
            "action":"preview","layer":layer,"frame":5,"preview_frame":7,
            "frames":[4,6,9],"timing":"smooth","size":[160,80],
            "pairs":[{"from":0,"to":0,"reverse":false,
                "anchors":[{"from":0.5,"to":0.5,"offset":[1,-6]}]}]
        }),
    );
    assert_eq!(proof["changed"], false);
    assert_eq!(proof["revision"], auto["revision"]);
    assert_eq!(proof["pairs"][1]["to"], 1);
    assert_eq!(proof["held_frame"], 6);
    assert_eq!(proof["weight"], 0.5);
    assert_eq!(proof["strokes"][0]["points"][4], json!([24.5, 17.25]));
    assert_eq!(proof["size"], json!([160, 80]));
    assert!(
        proof["image_block"]["data"]
            .as_str()
            .unwrap()
            .starts_with("iVBOR")
    );
    assert_eq!(s.runtime.engine.history.depth(), depth);
    let request = json!({
        "action":"apply","layer":layer,"frame":5,"if_revision":proof["revision"],
        "frames":proof["frames"],"timing":proof["timing"],"pairs":proof["pairs"]
    });
    let applied = call(&mut s, &request);
    assert_eq!(applied["changed"], true);
    assert_eq!(s.runtime.engine.history.depth(), depth + 1);
    assert_eq!(applied["inserted"].as_array().unwrap().len(), 3);
    let arena = &s.runtime.engine.world.arena;
    let after = anim::timeline(arena, page).unwrap().clone();
    let row = &after.tracks[0];
    assert_eq!(row.clips().len(), 5);
    assert_eq!(anim::cel_at(row, after.rate, 3), Some(a));
    assert_eq!(anim::cel_at(row, after.rate, 10), Some(b));
    for (i, frame) in [4, 6, 9].into_iter().enumerate() {
        let id = anim::cel_at(row, after.rate, frame).unwrap();
        assert_eq!(applied["inserted"][i]["frame"], frame);
        assert_eq!(applied["inserted"][i]["cel"], id.to_string());
        assert!(vector::is_vector(arena, id));
        assert_eq!(doc::folder_of(arena, id), Some(folder));
    }
    let cel = anim::cel_at(row, after.rate, 7).unwrap();
    let lines = vector::layer_lines(arena, cel);
    let points: Vec<_> = lines[0].samples.iter().map(|p| p.at).collect();
    assert_eq!(json!(points), proof["strokes"][0]["points"]);
    rejected(&mut s, request);
    history(&mut s, "undo");
    assert_eq!(
        anim::timeline(&s.runtime.engine.world.arena, page),
        Some(&before)
    );
    assert!(s.runtime.engine.world.arena.handle_of(cel).is_none());
    history(&mut s, "redo");
    assert_eq!(
        anim::timeline(&s.runtime.engine.world.arena, page),
        Some(&after)
    );
    assert_eq!(
        vector::layer_lines(&s.runtime.engine.world.arena, cel),
        lines
    );
}

#[test]
fn numeric_samples_use_actual_held_frames_and_preserve_last_key_order() {
    let root = Private::new().unwrap();
    let mut s = Session::boot(&root.0, true).unwrap();
    let (folder, _) = scene(&mut s, 0);
    for (frame, held, weight) in [(3, 2, 0.), (5, 4, 0.0625), (7, 6, 0.25), (10, 10, 1.)] {
        let proof = call(
            &mut s,
            &json!({
                "action":"preview","layer":folder.to_string(),"frame":2,
                "frames":[4,6],"timing":"ease_in","preview_frame":frame
            }),
        );
        assert_eq!(proof["held_frame"], held);
        assert_eq!(proof["weight"], weight);
        assert!(proof.get("image_block").is_none());
        if frame == 10 {
            assert_eq!(proof["strokes"][0]["points"][0], json!([45., 15.]));
            assert_eq!(proof["strokes"][0]["last_points"][0], json!([25., 15.]));
        }
    }
    let (folder, _) = scene(&mut s, 16);
    let mut args = json!({"action":"plan","layer":folder.to_string(),"frame":2});
    let result = call(&mut s, &args);
    assert_eq!(result["pair_count"], 18);
    assert_eq!(result["next_offset"], 16);
    args["offset"] = result["next_offset"].clone();
    let next = call(&mut s, &args);
    assert_eq!(next["pairs"][0]["from"], 16);
    assert_eq!(next["strokes"].as_array().unwrap().len(), 2);
    assert!(next["next_offset"].is_null());
}

#[test]
fn held_preview_uses_the_exact_eased_frame_for_one_sided_ink() {
    let root = Private::new().unwrap();
    let mut s = Session::boot(&root.0, true).unwrap();
    let (folder, _) = scene_with_end(&mut s, [0, 1], 12);
    for (timing, held, switch_at) in [("ease_out", 4, 0.36), ("ease_in", 9, 0.49)] {
        let proof = call(
            &mut s,
            &json!({
                "action":"preview", "layer":folder.to_string(), "frame":2,
                "frames":[4,9], "preview_frame":held + 1,
                "timing":timing, "switch_at":switch_at
            }),
        );
        assert_eq!(proof["held_frame"], held);
        assert_eq!(proof["weight"], proof["switch_at"]);
        assert_eq!(proof["last_order"], true);
        assert_eq!(proof["strokes"][2]["visible"], true);
    }
}

#[test]
fn unequal_keys_page_real_strokes_and_replay_a_sparse_manual_match() {
    let root = Private::new().unwrap();
    let mut s = Session::boot(&root.0, true).unwrap();
    let (folder, _) = scene_with_extras(&mut s, [17, 0]);
    let layer = folder.to_string();
    let page = s.picture().unwrap();
    let request = json!({"action":"plan", "layer":layer, "frame":3});
    let auto = call(&mut s, &request);
    assert_eq!(auto["stroke_counts"], json!([19, 2]));
    assert_eq!(auto["pair_count"], 2);
    assert_eq!(auto["first_only"].as_array().unwrap().len(), 17);
    assert_eq!(auto["last_only"], json!([]));
    assert_eq!(auto["strokes"].as_array().unwrap().len(), 16);
    let mut tail = request.clone();
    tail["offset"] = auto["next_offset"].clone();
    let tail = call(&mut s, &tail);
    assert!(tail["next_offset"].is_null());
    assert_eq!(tail["strokes"].as_array().unwrap().len(), 3);
    assert!(tail["strokes"][0]["to"].is_null());
    let from = auto["first_only"][16].as_u64().unwrap();
    let proof = call(
        &mut s,
        &json!({
            "action":"preview", "layer":layer, "frame":3, "preview_frame":6,
            "switch_at":0.75, "follow":false,
            "pairs":[{"from":from,"to":1,"anchors":[{"from":0.5,"to":0.5,"offset":[1.,-2.]}]}]
        }),
    );
    let paired = proof["pairs"]
        .as_array()
        .unwrap()
        .iter()
        .position(|p| p["from"] == from)
        .unwrap();
    assert_eq!(proof["strokes"][paired]["index"], from);
    assert_eq!(proof["strokes"][2]["visible"], true);
    assert_eq!(proof["last_order"], false);
    let apply = json!({
        "action":"apply","layer":layer,"frame":3,"frames":[6,8],"if_revision":proof["revision"],
        "pairs":proof["pairs"],"switch_at":proof["switch_at"],"follow":proof["follow"]
    });
    for bad in [
        json!({"switch_at":1.01}),
        json!({"switch_at":-0.01}),
        json!({"follow":0}),
        json!({"pairs":[{"from":from,"reverse":true}]}),
        json!({"pairs":[{"from":0,"to":2}]}),
    ] {
        let mut attempt = apply.clone();
        attempt
            .as_object_mut()
            .unwrap()
            .extend(bad.as_object().unwrap().clone());
        rejected(&mut s, attempt);
    }
    let result = call(&mut s, &apply);
    assert_eq!(result["first_only"], proof["first_only"]);
    let arena = &s.runtime.engine.world.arena;
    let seq = anim::timeline(arena, page).unwrap();
    let at = |frame| {
        vector::layer_lines(
            arena,
            anim::cel_at(&seq.tracks[0], seq.rate, frame).unwrap(),
        )
    };
    assert_eq!(at(6).len(), 19);
    assert_eq!(at(8).len(), 2);
    assert_eq!(
        json!(at(6)[from as usize].samples[0].at),
        proof["strokes"][paired]["points"][0]
    );
}

#[test]
fn either_unmatched_list_replays_a_split_with_native_indices_and_undo() {
    let root = Private::new().unwrap();
    let mut s = Session::boot(&root.0, true).unwrap();
    let (folder, keys) = scene(&mut s, 0);
    let layer = folder.to_string();
    let page = s.picture().unwrap();
    let source = keys.map(|id| vector::layer_lines(&s.runtime.engine.world.arena, id));
    let base = json!({
        "action":"preview", "layer":layer, "frame":2, "frames":[4,6,8],
        "follow":false, "switch_at":0.75,
        "pairs":[{"from":1,"to":0,"anchors":[{"from":0.5,"to":0.5,"offset":[2.,3.]}]}]
    });
    let mut first = base.clone();
    first["first_only"] = json!([0]);
    first["preview_frame"] = 6.into();
    let early = call(&mut s, &first);
    assert_eq!(early["pair_count"], 1);
    assert_eq!(early["last_only"], json!([1]));
    assert_eq!(early["strokes"][0]["index"], 1);
    assert_eq!(early["strokes"][1]["visible"], true);
    assert_eq!(early["strokes"][1]["index"], 0);
    assert_eq!(early["strokes"][1]["points"][0], json!([5., 5.]));
    assert_eq!(early["strokes"][2]["visible"], false);
    assert!(early["strokes"][2].get("index").is_none());
    let mut last = base;
    last["last_only"] = early["last_only"].clone();
    last["preview_frame"] = 8.into();
    let late = call(&mut s, &last);
    assert_eq!(late["pairs"], early["pairs"]);
    assert_eq!(late["first_only"], json!([0]));
    assert_eq!(late["strokes"][0]["index"], 0);
    assert_eq!(late["strokes"][1]["visible"], false);
    assert_eq!(late["strokes"][2]["visible"], true);
    assert_eq!(late["strokes"][2]["index"], 1);
    assert_eq!(late["strokes"][2]["points"][0], json!([45., 15.]));
    let applied = call(
        &mut s,
        &json!({
            "action":"apply","layer":layer,"frame":2,"if_revision":late["revision"],
            "frames":late["frames"],"pairs":late["pairs"],"switch_at":late["switch_at"],
            "follow":late["follow"],"first_only":late["first_only"],"last_only":late["last_only"]
        }),
    );
    assert_eq!(applied["pair_count"], 1);
    let arena = &s.runtime.engine.world.arena;
    let timeline = anim::timeline(arena, page).unwrap();
    let drawing = |frame| {
        let id = anim::cel_at(&timeline.tracks[0], timeline.rate, frame).unwrap();
        vector::layer_lines(arena, id)
    };
    assert_eq!(drawing(6)[0], source[0][0]);
    assert_eq!(drawing(8)[1], source[1][1]);
    assert_eq!(keys.map(|id| vector::layer_lines(arena, id)), source);
    history(&mut s, "undo");
    assert_eq!(
        anim::cels(&s.runtime.engine.world.arena, page, folder),
        keys
    );
    history(&mut s, "redo");
    assert_eq!(
        anim::cels(&s.runtime.engine.world.arena, page, folder).len(),
        5
    );
}

#[test]
fn cross_joined_pairs_replay_in_any_order_and_conflicting_lists_never_apply() {
    let root = Private::new().unwrap();
    let mut s = Session::boot(&root.0, true).unwrap();
    let (folder, _) = scene(&mut s, 1);
    let layer = folder.to_string();
    let split = call(
        &mut s,
        &json!({
            "action":"plan","layer":layer,"frame":2,"first_only":[0,1]
        }),
    );
    assert_eq!(split["pair_count"], 1);
    assert_eq!(split["last_only"], json!([0, 1]));
    let mut join = json!({
        "action":"preview","layer":layer,"frame":2,"first_only":[1],"last_only":[1],
        "pairs":[split["pairs"][0],{"from":0,"to":0,"reverse":true,
            "anchors":[{"from":0.5,"to":0.5,"offset":[1.,-3.]}]}]
    });
    let proof = call(&mut s, &join);
    assert_eq!(proof["pair_count"], 2);
    assert_eq!(proof["pairs"][0]["to"], 0);
    assert_eq!(proof["pairs"][0]["reverse"], true);
    assert_eq!(proof["pairs"][0]["anchors"][0]["offset"], json!([1., -3.]));
    assert_eq!(proof["pairs"][1]["from"], 2);
    join["pairs"] = proof["pairs"].clone();
    let replay = call(&mut s, &join);
    assert_eq!(replay["strokes"], proof["strokes"]);
    join["pairs"]
        .as_array_mut()
        .unwrap()
        .push(json!({"from":1,"to":1}));
    join["first_only"] = json!([]);
    join["last_only"] = json!([]);
    assert_eq!(call(&mut s, &join)["pair_count"], 3);

    for bad in [
        json!({"first_only":null}),
        json!({"last_only":"0"}),
        json!({"first_only":[-1]}),
        json!({"last_only":[3]}),
        json!({"first_only":[1.5]}),
        json!({"first_only":[0,0]}),
        json!({"last_only":[1,1]}),
        json!({"first_only":[0,1,2]}),
        json!({"first_only":[0],"last_only":[0]}),
        json!({"first_only":[],"last_only":[1]}),
        json!({"first_only":[0],"pairs":[{"from":0,"reverse":true}]}),
        json!({"last_only":[0],"pairs":[{"from":1,"to":0}]}),
        json!({"first_only":[0],"pairs":[{"from":0,"anchors":[]}]}),
    ] {
        let mut attempt = json!({"action":"apply","layer":layer,"frame":2,"frames":[6]});
        attempt
            .as_object_mut()
            .unwrap()
            .extend(bad.as_object().unwrap().clone());
        rejected(&mut s, attempt);
    }
}

#[test]
fn a_split_across_pages_keeps_all_the_native_indices_on_replay() {
    let root = Private::new().unwrap();
    let mut s = Session::boot(&root.0, true).unwrap();
    let (folder, _) = scene(&mut s, 16);
    let mut request = json!({
        "action":"preview","layer":folder.to_string(),"frame":2,"first_only":[0]
    });
    let first = call(&mut s, &request);
    assert_eq!(first["pair_count"], 17);
    assert_eq!(first["next_offset"], 16);
    request["offset"] = first["next_offset"].clone();
    let tail = call(&mut s, &request);
    assert!(tail["next_offset"].is_null());
    assert_eq!(tail["pairs"].as_array().unwrap().len(), 1);
    assert_eq!(tail["strokes"][1]["from"], 0);
    assert_eq!(tail["strokes"][2]["to"], 1);
    let mut all = first["pairs"].as_array().unwrap().clone();
    all.extend_from_slice(tail["pairs"].as_array().unwrap());
    request["pairs"] = all.into();
    request["last_only"] = tail["last_only"].clone();
    assert_eq!(call(&mut s, &request)["strokes"], tail["strokes"]);
}

#[test]
fn missing_frames_invalid_corrections_and_unsafe_settings_are_rejected() {
    let root = Private::new().unwrap();
    let mut s = Session::boot(&root.0, true).unwrap();
    let (folder, [first, _]) = scene(&mut s, 0);
    let layer = folder.to_string();
    let apply = json!({"action":"apply","layer":layer,"frame":2,"frames":[6]});
    rejected(&mut s, json!({"action":"apply","layer":layer,"frame":2}));
    for bad in [
        json!({"layer":first.to_string()}),
        json!({"layer":"wrong"}),
        json!({"frame":16}),
        json!({"frame":10}),
        json!({"frame":0}),
        json!({"frames":[]}),
        json!({"frames":[4,4]}),
        json!({"frames":[7,6]}),
        json!({"frames":[2]}),
        json!({"frames":[3,10]}),
        json!({"frames":[4.5]}),
        json!({"frames":[4294967296_u64]}),
        json!({"frames":[3,4,5,6,7,8,9,10]}),
        json!({"timing":"guess"}),
        json!({"offset":0}),
        json!({"preview_frame":6}),
        json!({"size":[80,40]}),
        json!({"replace":true}),
        json!({"pairs":[]}),
        json!({"pairs":[{"from":0}]}),
        json!({"pairs":[{"from":0,"to":1,"unknown":true}]}),
        json!({"pairs":[{"from":0,"reverse":1}]}),
        json!({"pairs":[{"from":0,"to":0},{"from":1,"to":0}]}),
        json!({"pairs":[{"from":1,"to":0},{"from":1,"to":1}]}),
        json!({"pairs":[{"from":2,"to":1}]}),
        json!({"pairs":[{"from":0,"to":2}]}),
        json!({"pairs":[{"from":0,"anchors":[{"from":0.5,"to":0.5,"z":1}]}]}),
        json!({"pairs":[{"from":0,"anchors":[{"from":0,"to":0.5}]}]}),
        json!({"pairs":[{"from":0,"anchors":[{"from":0.5,"to":0.5,"offset":[1]}]}]}),
        json!({"pairs":[{"from":0,"anchors":[{"from":0.5,"to":0.5,"offset":[0,30000]}]}]}),
        json!({"pairs":[{"from":0,"anchors":[{"from":0.3,"to":0.6},{"from":0.6,"to":0.4}]}]}),
    ] {
        let mut request = apply.clone();
        request
            .as_object_mut()
            .unwrap()
            .extend(bad.as_object().unwrap().clone());
        rejected(&mut s, request);
    }
    for size in [
        json!([16]),
        json!([0, 1]),
        json!([2, 2049]),
        json!([12.5, 48]),
        json!([16, 16, 16]),
    ] {
        rejected(
            &mut s,
            json!({"action":"preview","layer":layer,"frame":2,"size":size}),
        );
    }
    for frame in [1, 11] {
        rejected(
            &mut s,
            json!({"action":"preview","layer":layer,"frame":2,"preview_frame":frame}),
        );
    }
    rejected(
        &mut s,
        json!({"action":"plan","layer":layer,"frame":2,"offset":2}),
    );
}

#[test]
fn locks_planned_keys_wrong_rows_and_stale_revisions_never_replace_art() {
    let root = Private::new().unwrap();
    let mut s = Session::boot(&root.0, true).unwrap();
    let (folder, [first, last]) = scene(&mut s, 0);
    let page = s.picture().unwrap();
    let apply = json!({"action":"apply","layer":folder.to_string(),"frame":2,"frames":[4,6]});
    let mut stale = apply.clone();
    stale["if_revision"] = s.runtime.revision().into();
    for id in [first, last, folder, page] {
        s.context(|cx| cx.apply(ArenaEdit(doc::set(id, picture::LOCKED, true))))
            .unwrap();
        rejected(&mut s, apply.clone());
        history(&mut s, "undo");
    }
    rejected(&mut s, stale);
    let before = anim::timeline(&s.runtime.engine.world.arena, page)
        .unwrap()
        .clone();
    let mut planned = anim::assign(&before, 0, 6, None, page, 16);
    planned.tracks[0].clips_mut()[1]
        .properties
        .set(anim::editing::WANTED_CEL, "Next drawing");
    let mut locked = before.clone();
    locked.tracks[0].locked = true;
    let mut duplicate = before.clone();
    duplicate.tracks.push(before.tracks[0].clone());
    for replacement in [planned, locked, duplicate] {
        s.context(|cx| cx.apply(ArenaEdit(anim::set(page, replacement, "Invalid row"))))
            .unwrap();
        rejected(&mut s, apply.clone());
        history(&mut s, "undo");
    }
    assert_eq!(
        anim::timeline(&s.runtime.engine.world.arena, page),
        Some(&before)
    );
    let _other = scene(&mut s, 0);
    rejected(&mut s, apply);
}
