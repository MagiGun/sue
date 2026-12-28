use super::super::{Session, files::Private};
use super::*;

fn call(s: &mut Session, a: Json) -> Json {
    s.execute("sue_color_pins", &a).unwrap()
}

fn scene(s: &mut Session) -> (EntityId, [EntityId; 2]) {
    s.execute(
        "sue_canvas",
        &json!({"action":"new","width":64,"height":40,"transparent":true}),
    )
    .unwrap();
    let page = s.picture().unwrap();
    s.context(|cx| {
        let timeline = anim::new_timeline(cx.arena(), page, 12, 6);
        cx.apply(ArenaEdit(timeline)).unwrap();
        let seq = anim::timeline(cx.arena(), page).unwrap();
        let folder = anim::track_folder(&seq.tracks[0]).unwrap();
        let inks = [0, 3].map(|frame| {
            let (edit, ink) = anim::new_cel(cx.arena(), page, folder, frame).unwrap();
            cx.apply(ArenaEdit(edit)).unwrap();
            let lines = doc::rewrite(cx.arena(), ink, "Ink", |pixels, w, _| {
                for (left, right, bottom) in [(4, 29, 29), (36, 54, 22)] {
                    for y in 4..=bottom {
                        for x in left..=right {
                            if x == left || x == right || y == 4 || y == bottom {
                                pixels[((y * w + x) * 4 + 3) as usize] = 255;
                            }
                        }
                    }
                }
            })
            .unwrap()
            .unwrap();
            cx.apply(ArenaEdit(lines)).unwrap();
            ink
        });
        (folder, inks)
    })
}

fn history(s: &mut Session, kind: &str) {
    let moved = s.execute("sue_action", &json!({"kind":kind})).unwrap();
    assert_eq!(moved["history_moved"], true);
}

#[test]
fn interior_samples_track_held_drawings_and_apply_once_with_exclusions() {
    let workspace = Private::new().unwrap();
    let mut s = Session::boot(&workspace.0, true).unwrap();
    let (folder, [a, b]) = scene(&mut s);
    let layer = folder.to_string();
    let depth = s.runtime.engine.history.depth();
    let folders = call(&mut s, json!({"action":"list"}));
    assert_eq!(folders["folders"][0]["layer"], layer);
    let regions = call(
        &mut s,
        json!({"action":"candidates","frame":2,"layer":layer}),
    );
    assert_eq!(regions["ink"], a.to_string());
    assert_eq!(regions["count"], 2);
    assert_eq!(regions["max_candidates"], 256);
    let sample = &regions["candidates"][0];
    assert_eq!(sample["bounds"], json!([5, 5, 29, 29]));
    assert_eq!(sample["area"], 24 * 24);
    let mut request = json!({
        "action":"preview","layer":layer,"start_frame":1,"end_frame":4,
        "pins":[
            {"color":"#f4785c80","marks":[{"frame":2,"x":sample["x"],"y":sample["y"]}]},
            {"exclude":true,"marks":[{"frame":1,"x":41,"y":12}]}
        ]
    });
    let result = call(&mut s, request.clone());
    assert_eq!(result["changed"], false);
    assert_eq!(result["added_ids"], json!([1, 2]));
    assert_eq!(result["summary"]["drawings"], 2);
    assert_eq!(result["summary"]["repeated"], 2);
    assert_eq!(result["summary"]["regions"], 2);
    assert_eq!(result["summary"]["excluded"], 2);
    assert_eq!(result["summary"]["issues"], 0);
    assert_eq!(result["drawings"][0]["frame"], 1);
    assert_eq!(result["drawings"][1]["ink"], b.to_string());
    assert_eq!(result["drawings"][1]["targets"][0]["marked"], false);
    assert_eq!(result["drawings"][1]["targets"][0]["area"], 576);
    assert_eq!(s.runtime.engine.history.depth(), depth);
    assert!(
        pins::Pins::read(&s.runtime.engine.world.arena, folder)
            .unwrap()
            .pins
            .is_empty()
    );
    request["action"] = "apply".into();
    request["if_revision"] = result["revision"].clone();
    let applied = call(&mut s, request.clone());
    assert_eq!(applied["changed"], true);
    assert_eq!(s.runtime.engine.history.depth(), depth + 1);
    assert!(s.execute("sue_color_pins", &request).is_err());
    let arena = &s.runtime.engine.world.arena;
    let saved = pins::Pins::read(arena, folder).unwrap();
    assert_eq!(saved.pins[0].color, [244, 120, 92, 128]);
    for ink in [a, b] {
        let fill = pins::result_for(arena, ink, 1).unwrap();
        assert!(doc::mask_of(arena, fill).is_some());
        assert!(pins::result_for(arena, ink, 2).is_none());
    }
    let list = call(&mut s, json!({"action":"list","layer":layer}));
    assert_eq!(list["exposures"][0]["ink"], a.to_string());
    assert_eq!(list["marks"][0]["frame"], 0);
    assert_eq!(list["marks"][0]["ink"], a.to_string());
    history(&mut s, "undo");
    let arena = &s.runtime.engine.world.arena;
    assert!(pins::Pins::read(arena, folder).unwrap().pins.is_empty());
    assert_eq!(doc::folder_of(arena, a), Some(folder));
    assert!(pins::result_for(arena, b, 1).is_none());
    history(&mut s, "redo");
    let arena = &s.runtime.engine.world.arena;
    assert_eq!(pins::Pins::read(arena, folder), Some(saved));
    assert!(pins::result_for(arena, b, 1).is_some());
}

#[test]
fn a_broken_protected_detail_reports_both_conflicts_in_preview_proof_and_apply() {
    let home = Private::new().unwrap();
    let mut s = Session::boot(&home.0, true).unwrap();
    let (folder, [a, b]) = scene(&mut s);
    s.context(|cx| {
        for (ink, dx) in [(a, 0), (b, 3)] {
            let lines = doc::rewrite(
                cx.arena(),
                ink,
                &sue_lang::text("paint", "color-pins-title"),
                |pixels, w, _| {
                    pixels.fill(0);
                    for (left, top, right, bottom) in [
                        (4 + dx, 4, 29 + dx, 29),
                        (8 + dx, 9, 14 + dx, 15),
                        (17 + dx, 9, 23 + dx, 15),
                        (36, 4, 54, 22),
                    ] {
                        for y in top..=bottom {
                            for x in left..=right {
                                if x == left || x == right || y == top || y == bottom {
                                    pixels[((y * w + x) * 4 + 3) as usize] = 255;
                                }
                            }
                        }
                    }
                    if ink == b {
                        pixels[((9 * w + 14) * 4 + 3) as usize] = 0;
                    }
                },
            )
            .unwrap()
            .unwrap();
            cx.apply(ArenaEdit(lines)).unwrap();
        }
    });
    let depth = s.runtime.engine.history.depth();
    let mut request = json!({"action":"preview","layer":folder.to_string(),
    "pins":[
        {"color":"#1d88b9","marks":[{"frame":0,"x":10,"y":22}]},
        {"exclude":true,"marks":[{"frame":0,"x":11,"y":12}]},
        {"color":"#1d88b9","marks":[{"frame":0,"x":41,"y":12}]}
    ]});
    let preview = call(&mut s, request.clone());
    assert_eq!(preview["summary"]["regions"], 3);
    assert_eq!(preview["summary"]["issues"], 2);
    assert_eq!(preview["summary"]["uncertain_drawings"], 1);
    for i in 0..2 {
        assert_eq!(preview["issues"][i]["frame"], 3);
        let exclusion = &preview["drawings"][1]["targets"][1]["id"];
        assert!(exclusion.is_number());
        assert_eq!(&preview["issues"][i]["open_outline_id"], exclusion);
        assert_eq!(
            &preview["drawings"][1]["targets"][i]["open_outline_id"],
            exclusion
        );
        assert_eq!(preview["issues"][i]["problem"], "conflict");
        assert_eq!(preview["drawings"][1]["targets"][i]["area"], 0);
    }
    let proof = call(
        &mut s,
        json!({"action":"proof","layer":folder.to_string(),
        "frame":5,"pins":request["pins"],"samples":[[14,12],[13,22],[41,12]]}),
    );
    assert_eq!(proof["drawing_frame"], 3);
    for i in 0..2 {
        assert_eq!(proof["samples"][i]["rgba"], json!([255, 255, 255, 255]));
    }
    assert_eq!(proof["samples"][2]["rgba"], json!([29, 136, 185, 255]));
    assert_eq!(s.runtime.engine.history.depth(), depth);
    request["action"] = "apply".into();
    request["if_revision"] = preview["revision"].clone();
    let applied = call(&mut s, request);
    assert_eq!(applied["issues"], preview["issues"]);
    assert_eq!(s.runtime.engine.history.depth(), depth + 1);
    let arena = &s.runtime.engine.world.arena;
    assert!(pins::result_for(arena, a, 1).is_some());
    assert!(pins::result_for(arena, b, 1).is_none());
    assert!(pins::result_for(arena, b, 3).is_some());
}

#[test]
fn reverse_review_can_save_an_issue_then_correct_it_by_frame_and_keep_the_swatch() {
    let workspace = Private::new().unwrap();
    let mut s = Session::boot(&workspace.0, true).unwrap();
    let (folder, [a, b]) = scene(&mut s);
    let layer = folder.to_string();
    let swatch = s.context(|cx| {
        let (edit, ids) = swatches::add(
            cx.arena(),
            &[("Coat".into(), sue_core::Color::srgb8(44, 79, 206))],
        )
        .unwrap();
        cx.apply(ArenaEdit(edit)).unwrap();
        ids[0]
    });
    let list = call(&mut s, json!({"action":"list","layer":layer}));
    assert_eq!(list["swatches"][0]["swatch"], swatch.to_string());
    let result = call(
        &mut s,
        json!({
            "action":"save_marks","layer":layer,"reverse":true,"gap":1,
            "pins":[{"swatch":swatch.to_string(),"marks":[{"frame":5,"x":1,"y":1}]}]
        }),
    );
    assert_eq!(result["summary"]["regions"], 0);
    assert_eq!(result["tracked"], false);
    assert_eq!(result["mark_count"], 1);
    assert_eq!(result["added_ids"], json!([1]));
    assert!(result["summary"]["issues"].is_null());
    let evaluated = call(
        &mut s,
        json!({"action":"preview","layer":layer,"reverse":true}),
    );
    assert_eq!(evaluated["tracked"], true);
    assert_eq!(evaluated["summary"]["issues"], 2);
    assert_eq!(evaluated["issues"][0]["frame"], 3);
    assert_eq!(evaluated["issues"][0]["ink"], b.to_string());
    assert_eq!(evaluated["issues"][0]["problem"], "outside");
    assert_eq!(evaluated["issues"][0]["score"], 0.);
    let saved = pins::Pins::read(&s.runtime.engine.world.arena, folder).unwrap();
    assert_eq!(saved.gap, 1);
    assert_eq!(saved.pins[0].marks.len(), 1);
    assert!(pins::result_for(&s.runtime.engine.world.arena, b, 1).is_none());
    let preview = call(
        &mut s,
        json!({
            "action":"preview","layer":layer,"reverse":true,"offset":1,"issue_offset":1
        }),
    );
    assert_eq!(preview["drawings"][0]["ink"], a.to_string());
    assert_eq!(preview["issues"][0]["ink"], a.to_string());
    assert_eq!(preview["changed"], false);
    let applied = call(
        &mut s,
        json!({
            "action":"apply","layer":layer,"reverse":true,
            "pins":[{"id":1,"marks":[{"frame":4,"x":12.5,"y":13},{"frame":0,"x":12,"y":12}]}]
        }),
    );
    assert_eq!(applied["added_ids"], json!([]));
    assert_eq!(applied["summary"]["issues"], 0);
    assert_eq!(applied["drawings"][0]["targets"][0]["marked"], true);
    let arena = &s.runtime.engine.world.arena;
    let corrected = pins::Pins::read(arena, folder).unwrap();
    assert_eq!(corrected.get(1).unwrap().marks.len(), 2);
    assert_eq!(corrected.get(1).unwrap().marks[0].at, [12.5, 13.]);
    for ink in [a, b] {
        let fill = pins::result_for(arena, ink, 1).unwrap();
        assert_eq!(swatches::link(arena.get_by_id(fill).unwrap()), Some(swatch));
    }
    history(&mut s, "undo");
    assert_eq!(
        pins::Pins::read(&s.runtime.engine.world.arena, folder),
        Some(saved)
    );
    assert!(pins::result_for(&s.runtime.engine.world.arena, b, 1).is_none());
}

fn rejected(s: &mut Session, args: Json) {
    let revision = s.runtime.revision();
    let depth = s.runtime.engine.history.depth();
    assert!(s.execute("sue_color_pins", &args).is_err(), "{args}");
    assert_eq!(s.runtime.revision(), revision);
    assert_eq!(s.runtime.engine.history.depth(), depth);
}

#[test]
fn bad_instructions_wrong_drawings_and_locks_cannot_partially_edit_a_folder() {
    let workspace = Private::new().unwrap();
    let mut s = Session::boot(&workspace.0, true).unwrap();
    let (folder, [a, b]) = scene(&mut s);
    let layer = folder.to_string();
    let mark = json!({"frame":0,"x":11,"y":12});
    let pin = json!({"color":"#336699","marks":[mark]});
    for invalid in [
        json!({"color":"#336699","marks":[mark,{"frame":2,"x":13,"y":14}]}),
        json!({"color":"#336699","marks":[{"frame":6,"x":1,"y":1}]}),
        json!({"color":"#336699","marks":[{"frame":0,"x":64,"y":1}]}),
        json!({"color":"#336699","marks":[{"frame":0,"x":1,"y":-0.01}]}),
        json!({"color":"#336699","marks":[{"frame":0,"x":1,"y":1,"ink":b.to_string()}]}),
        json!({"color":"#336699","marks":[{"frame":1.5,"x":3,"y":5}]}),
        json!({"color":"#336699","swatch":layer,"marks":[mark]}),
        json!({"swatch":a.to_string(),"marks":[mark]}),
        json!({"exclude":1,"marks":[mark]}),
        json!({"color":"#ffó100","marks":[mark]}),
        json!({"color":"#336699","marks":[]}),
        json!({"id":1,"marks":[mark]}),
        json!({"marks":[mark]}),
    ] {
        rejected(
            &mut s,
            json!({"action":"apply","layer":layer,"pins":[pin,invalid]}),
        );
    }
    for args in [
        json!({"action":"list","layer":a.to_string()}),
        json!({"action":"candidates","layer":layer,"frame":6}),
        json!({"action":"apply","layer":layer,"pins":[pin],"offset":1}),
        json!({"action":"save_marks","layer":layer,"pins":[pin],"gap":4}),
        json!({"action":"apply","layer":layer,"pins":[pin],"start_frame":1}),
        json!({"action":"apply","layer":layer,"pins":[pin],"end_frame":6}),
        json!({"action":"apply","layer":layer,"pins":[pin],"start_frame":4,"end_frame":2}),
    ] {
        rejected(&mut s, args);
    }
    let conflict = call(
        &mut s,
        json!({
            "action":"preview","layer":layer,"end_frame":1,"pins":[pin,{"exclude":true,"marks":[mark]}]
        }),
    );
    assert_eq!(conflict["summary"]["regions"], 0);
    assert_eq!(conflict["issues"][0]["problem"], "conflict");
    rejected(
        &mut s,
        json!({"action":"apply","layer":layer,"pins":[pin,pin]}),
    );
    s.context(|cx| cx.apply(ArenaEdit(doc::set(b, picture::LOCKED, true))))
        .unwrap();
    rejected(&mut s, json!({"action":"apply","layer":layer,"pins":[pin]}));
    assert!(pins::result_for(&s.runtime.engine.world.arena, a, 1).is_none());
    s.context(|cx| cx.apply(ArenaEdit(doc::set(folder, picture::LOCKED, true))))
        .unwrap();
    let list = call(&mut s, json!({"action":"list","layer":layer}));
    assert_eq!(list["editable"], false);
    assert_eq!(list["pins"], json!([]));
    rejected(
        &mut s,
        json!({"action":"save_marks","layer":layer,"pins":[pin]}),
    );
    rejected(&mut s, json!({"action":"apply","layer":layer,"pins":[pin]}));
    let _other = scene(&mut s);
    rejected(&mut s, json!({"action":"list","layer":layer}));
    rejected(&mut s, json!({"action":"apply","layer":layer,"pins":[pin]}));
}

#[test]
fn discovery_caps_tiny_holes_and_issue_pages_keep_full_totals() {
    let workspace = Private::new().unwrap();
    let mut s = Session::boot(&workspace.0, true).unwrap();
    let (folder, [ink, _]) = scene(&mut s);
    let layer = folder.to_string();
    s.context(|cx| {
        let stipple = doc::rewrite(cx.arena(), ink, "Dots", |pixels, w, h| {
            for y in 0..h {
                for x in 0..w {
                    let hole = x % 3 == 1 && y % 3 == 1;
                    pixels[((y * w + x) * 4 + 3) as usize] = if hole { 0 } else { 255 };
                }
            }
        })
        .unwrap()
        .unwrap();
        cx.apply(ArenaEdit(stipple)).unwrap();
    });
    let depth = s.runtime.engine.history.depth();
    let first = call(
        &mut s,
        json!({"action":"candidates","layer":layer,"frame":0}),
    );
    assert_eq!(first["count"], 256);
    assert_eq!(first["next_offset"], 32);
    let last = call(
        &mut s,
        json!({"action":"candidates","layer":layer,"frame":0,"offset":255}),
    );
    assert!(last["next_offset"].is_null());
    assert_eq!(last["candidates"].as_array().unwrap().len(), 1);
    assert_eq!(last["candidates"][0]["area"], 1);
    let bad = json!({"color":"#d2cd40","marks":[{"frame":0,"x":0,"y":0}]});
    let mut preview = json!({"action":"preview","layer":layer,"end_frame":0,"pins":vec![bad; 33]});
    let first = call(&mut s, preview.clone());
    assert_eq!(first["summary"]["issues"], 33);
    assert_eq!(first["issues"].as_array().unwrap().len(), 32);
    assert_eq!(first["issues"][0]["problem"], "ink");
    preview["issue_offset"] = first["next_issue_offset"].clone();
    let last = call(&mut s, preview);
    assert_eq!(last["summary"]["issues"], 33);
    assert_eq!(last["issues"][0]["id"], 33);
    assert!(last["next_issue_offset"].is_null());
    assert_eq!(s.runtime.engine.history.depth(), depth);
}

#[test]
fn a_long_cut_reports_the_limit_and_can_save_without_a_preview() {
    let workspace = Private::new().unwrap();
    let mut s = Session::boot(&workspace.0, true).unwrap();
    s.execute(
        "sue_canvas",
        &json!({"action":"new","width":8,"height":8,"transparent":true}),
    )
    .unwrap();
    let page = s.picture().unwrap();
    let folder = s.context(|cx| {
        // A four-frame hold, then 512 distinct exposures. Reverse retry
        // guidance must skip the entire hold.
        let images = (0_u32..516).map(|i| {
            let [r, g, _, _] = i.saturating_sub(3).to_le_bytes();
            let tile = sue_core::RasterTile2D::from_bytes(
                8,
                8,
                sue_core::PixelFormat::Rgba8,
                [r, g, 0, 255].repeat(64),
            )
            .unwrap();
            Ok((i.to_string(), tile))
        });
        let timing = anim::SequenceTiming {
            new_fps: 24.,
            hold_identical: true,
            retained_bytes: None,
        };
        let (edit, row) =
            anim::import_sequence(cx.arena(), page, None, "Cut", images, timing, "Import").unwrap();
        cx.apply(ArenaEdit(edit)).unwrap();
        anim::track_folder(&anim::timeline(cx.arena(), page).unwrap().tracks[row]).unwrap()
    });
    let depth = s.runtime.engine.history.depth();
    let layer = folder.to_string();
    let list = call(&mut s, json!({"action":"list","layer":layer}));
    assert_eq!(list["limits"]["max_drawings"], 512);
    assert_eq!(list["limits"]["review_bytes"], json!(pins::REVIEW_BYTES));
    let mut request = json!({
        "action":"preview","layer":layer,"if_revision":list["revision"],
        "pins":[{"color":"#247c92","marks":[{"frame":510,"x":4,"y":4}]}]
    });
    let forward = s.execute("sue_color_pins", &request).unwrap_err();
    assert!(
        forward.contains("frame 515") && forward.contains("end_frame=514"),
        "{forward}"
    );
    request["action"] = "apply".into();
    request["reverse"] = true.into();
    let backward = s.execute("sue_color_pins", &request).unwrap_err();
    assert!(
        backward.contains("frame 0") && backward.contains("start_frame=4"),
        "{backward}"
    );
    let mut retry = request.clone();
    retry["start_frame"] = 4.into();
    retry["action"] = "preview".into();
    let at_limit = call(&mut s, retry);
    assert_eq!(at_limit["summary"]["drawings"], 512);
    assert_eq!(s.runtime.engine.history.depth(), depth);
    request["action"] = "save_marks".into();
    let response = call(&mut s, request.clone());
    assert_eq!(response["tracked"], false);
    assert_eq!(response["mark_count"], 1);
    assert_eq!(response["added_ids"], json!([1]));
    assert_eq!(s.runtime.engine.history.depth(), depth + 1);
    rejected(&mut s, request);
    let arena = &s.runtime.engine.world.arena;
    let saved = pins::Pins::read(arena, folder).unwrap();
    let ink = saved.pins[0].marks[0].ink;
    assert!(pins::result_for(arena, ink, 1).is_none());
    history(&mut s, "undo");
    assert_eq!(
        pins::Pins::read(&s.runtime.engine.world.arena, folder),
        Some(pins::Pins::default())
    );
    history(&mut s, "redo");
    assert_eq!(
        pins::Pins::read(&s.runtime.engine.world.arena, folder),
        Some(saved)
    );
}

#[test]
fn preview_clear_limits_the_range_and_leaves_the_pins_in_one_undo() {
    let workspace = Private::new().unwrap();
    let mut s = Session::boot(&workspace.0, true).unwrap();
    let (folder, [first, second]) = scene(&mut s);
    let layer = folder.to_string();
    let applied = call(
        &mut s,
        json!({"action":"apply","layer":layer,"pins":[
            {"color":"#681C43","marks":[{"frame":0,"x":11,"y":11}]},
            {"color":"#382916","marks":[{"frame":0,"x":42,"y":11}]}
        ]}),
    );
    assert_eq!(applied["summary"]["regions"], 4);
    let before = s.runtime.engine.history.depth();
    let mut request =
        json!({"action":"preview_clear","layer":layer,"pin":1,"start_frame":1,"end_frame":1});
    let plan = call(&mut s, request.clone());
    assert_eq!(plan["changed"], false);
    assert_eq!(plan["fills"], 1);
    assert_eq!(plan["shared_drawings"], true);
    assert_eq!(s.runtime.engine.history.depth(), before);
    rejected(&mut s, json!({"action":"clear_fills","layer":layer}));
    rejected(
        &mut s,
        json!({"action":"clear_fills","layer":layer,"pin":3}),
    );
    rejected(
        &mut s,
        json!({"action":"clear_fills","layer":layer,"pin":1,"gap":0}),
    );
    rejected(
        &mut s,
        json!({"action":"clear_fills","layer":layer,"pin":1,"if_revision":0}),
    );
    request["if_revision"] = plan["revision"].clone();
    request["action"] = json!("clear_fills");
    let result = call(&mut s, request.clone());
    assert_eq!(result["cleared"], true);
    assert_eq!(s.runtime.engine.history.depth(), before + 1);
    let a = &s.runtime.engine.world.arena;
    assert!(pins::result_for(a, first, 1).is_none());
    assert!(pins::result_for(a, second, 1).is_some());
    assert!(pins::result_for(a, first, 2).is_some());
    assert_eq!(pins::Pins::read(a, folder).unwrap().pins.len(), 2);
    rejected(&mut s, request);
    history(&mut s, "undo");
    assert!(pins::result_for(&s.runtime.engine.world.arena, first, 1).is_some());
    history(&mut s, "redo");
    assert!(pins::result_for(&s.runtime.engine.world.arena, first, 1).is_none());
}

#[test]
fn paged_auto_paint_reports_discard_masks_and_expire_after_edits() {
    let workspace = Private::new().unwrap();
    let mut s = Session::boot(&workspace.0, true).unwrap();
    let (folder, _) = scene(&mut s);
    let pins: Vec<_> = (0..48)
        .map(|n| json!({"color":"#684399","marks":[{"frame":0,"x":6+n%20,"y":10}]}))
        .collect();
    let mut request = json!({"action":"preview","layer":folder.to_string(),"pins":pins});
    let r = call(&mut s, request.clone());
    assert!(r["summary"]["issues"].as_u64().unwrap() >= 48);
    assert_eq!(r["next_issue_offset"], 32);
    assert!(s.auto_paint_pages.is_some());
    request["issue_offset"] = r["next_issue_offset"].clone();
    let second = call(&mut s, request.clone());
    assert_eq!(second["summary"], r["summary"]);
    assert_ne!(second["issues"][0], r["issues"][0]);
    s.auto_paint_pages = None;
    assert_eq!(call(&mut s, request.clone()), second);
    request["pins"][0]["marks"][0]["x"] = json!(44);
    let moved = call(&mut s, request.clone());
    assert_ne!(moved["summary"], second["summary"]);
    assert!(s.auto_paint_pages.is_some());
    request["action"] = json!("save_marks");
    request.as_object_mut().unwrap().remove("issue_offset");
    let saved = call(&mut s, request);
    assert_eq!(saved["tracked"], false);
    assert!(s.auto_paint_pages.is_none());
}

#[test]
fn all_layers_reads_pending_paint_on_a_hold_without_changing_ink_or_timing() {
    let home = Private::new().unwrap();
    let mut s = Session::boot(&home.0, true).unwrap();
    let (folder, [first, _]) = scene(&mut s);
    let depth = s.runtime.engine.history.depth();
    let mut request = json!({"action":"proof","layer":folder.to_string(),"frame":2,
        "pins":[{"color":"#1d88b9","marks":[{"frame":0,"x":15,"y":16}]}],
        "samples":[[12,10],[44,9],[1,1]]});
    let preview = call(&mut s, request.clone());
    assert_eq!(preview["changed"], false);
    assert_eq!(preview["ink"], first.to_string());
    assert_eq!(preview["drawing_frame"], 0);
    assert_eq!(preview["reduced"], false);
    assert_eq!(preview["samples"][0]["rgba"], json!([29, 136, 185, 255]));
    assert_eq!(preview["samples"][1]["rgba"], json!([255, 255, 255, 255]));
    assert_eq!(preview["samples"][2]["rgba"], json!([255, 255, 255, 255]));
    assert!(preview.get("image_block").is_none());
    request["image"] = json!(true);
    request["side"] = json!(32);
    let shown = call(&mut s, request.clone());
    assert_eq!(shown["size"], json!([32, 20]));
    assert_eq!(shown["samples"][0]["proof_pixel"], json!([6, 5]));
    assert_eq!(shown["image_block"]["mimeType"], "image/png");
    assert!(
        shown["image_block"]["data"]
            .as_str()
            .unwrap()
            .starts_with("iVBOR")
    );
    assert!(
        s.execute(
            "sue_batch",
            &json!({"steps":[{"tool":"sue_color_pins","arguments":request}]})
        )
        .is_err()
    );
    for invalid in [
        json!({"frame":9}),
        json!({"end_frame":0}),
        json!({"samples":[[64,0]]}),
        json!({"side":1025}),
        json!({"samples":[[2.5,3]]}),
        json!({"image":"yes"}),
    ] {
        let mut bad = request.clone();
        bad.as_object_mut()
            .unwrap()
            .extend(invalid.as_object().unwrap().clone());
        assert!(s.execute("sue_color_pins", &bad).is_err());
    }
    assert_eq!(s.runtime.engine.history.depth(), depth);
    let list = call(&mut s, json!({"action":"list","layer":folder.to_string()}));
    assert!(list["pins"].as_array().unwrap().is_empty());
}
