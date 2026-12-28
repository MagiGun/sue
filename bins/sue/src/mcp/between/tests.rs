//! Exercise the registered tool and native transaction, including Undo.
use super::super::{Session, files::Private};
use super::*;
use sue_paint::brush::Tip;

fn scene(s: &mut Session, extra: usize) -> (EntityId, [EntityId; 2]) {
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
        let keys = [(2, first), (10, last)].map(|(frame, mut lines)| {
            for i in 0..extra {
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
