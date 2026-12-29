use super::super::{Session, files::Private};
use super::*;
use sue_core::{SueFile, txn::SetExtension};
use sue_model::{AttributeData, Domain};
use sue_paint::anim::{between, setup};

fn canvas(s: &mut Session) {
    s.execute(
        "sue_canvas",
        &json!({"action":"new","width":96,"height":64,"transparent":true}),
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

fn call(s: &mut Session, args: Json) -> Json {
    let depth = s.runtime.engine.history.depth();
    let answer = s.execute("sue_vector", &args).unwrap();
    let edit = args["action"] != "inspect";
    assert_eq!(answer["changed"], edit);
    assert_eq!(s.runtime.engine.history.depth(), depth + usize::from(edit));
    answer
}

fn reject(s: &mut Session, args: Json) {
    let before = s.runtime.revision();
    let depth = s.runtime.engine.history.depth();
    assert!(s.execute("sue_vector", &args).is_err(), "{args}");
    assert_eq!(s.runtime.revision(), before);
    assert_eq!(s.runtime.engine.history.depth(), depth);
}

fn history(s: &mut Session, kind: &str) {
    let response = s.execute("sue_action", &json!({"kind":kind})).unwrap();
    assert_eq!(response["history_moved"], true);
}

fn assert_replay(arena: &Arena, layer: EntityId) {
    let lines = vector::layer_lines(arena, layer);
    assert!(vector::can_replay(&lines));
    let rendered = vector::render(&lines, 96, 64).unwrap();
    let actual = doc::raster(arena, layer).unwrap();
    assert_eq!(rendered.bytes().unwrap(), actual.bytes().unwrap());
}

#[test]
fn vector_ink_preserves_pressure_knots_and_enforces_size_limits() {
    assert!(size([4096, 4096]).is_ok());
    for pair in [
        [0, 1],
        [4096, 4097],
        [doc::MAX_SIDE + 1, 1],
        [u32::MAX, u32::MAX],
    ] {
        assert!(size(pair).is_err());
    }
    let mut lines = Vec::new();
    let input =
        json!({"action":"append","strokes":[{"width":4,"points":[[4,2,0],[12,2,1],[12,10,0.5]]}]});
    strokes::extend(&input, [16, 16], &mut lines).unwrap();
    let geometry = strokes::encode(&lines, None).unwrap();
    let decoded = strokes::read(&geometry).unwrap();
    let line = &decoded[0];
    let pen = &line.engine.as_ref().unwrap().pen;
    assert_eq!(pen.len(), line.samples.len());
    for (at, pressure, mark) in [
        ([4., 2.], 0., true),
        ([8., 2.], 0.5, false),
        ([12., 2.], 1., true),
        ([12., 6.], 0.75, false),
        ([12., 10.], 0.5, true),
    ] {
        let index = line.samples.iter().position(|p| p.at == at).unwrap();
        assert_eq!(pen[index].pressure, Some(pressure));
        assert_eq!(line.samples[index].pressure, pressure);
        assert_eq!(line.marks[index] & vector::CONTROL != 0, mark);
        assert_eq!(line.marks[index] & vector::CORNER, 0);
    }
}

#[test]
fn vector_ink_cel_conversion_and_native_inbetweens() {
    let root = Private::new().unwrap();
    let mut s = Session::boot(&root.0, true).unwrap();
    let folder = scene(&mut s);
    let cel_a = cel(
        &mut s,
        json!({"action":"new","layer":folder,"frame":0,"name":"A1"}),
    );
    let ink = &cel_a["ink"];
    let a = id(&cel_a, "ink").unwrap();
    let start = call(
        &mut s,
        json!({"action":"convert","layer":ink,"if_revision":cel_a["revision"],
        "strokes":[{"points":[[8,12,0.25],[36,12,1],[64,12,0.5]],"width":6,"color":"#3467ABCC"}]}),
    );
    assert_eq!(start["ink"], *ink);
    assert_eq!(start["cel"], cel_a["cel"]);
    assert_eq!(start["folder"], folder);
    assert_eq!(start["frame"], 0);
    assert_eq!(start["strokes"][0]["color"], "#3467abcc");
    assert_eq!(
        start["strokes"][0]["points"],
        json!([[8.0, 12.0, 0.25], [36.0, 12.0, 1.0], [64.0, 12.0, 0.5]])
    );
    assert_eq!(start["bounds"], json!([8.0, 12.0, 64.0, 12.0]));
    assert!((start["strokes"][0]["arc_fractions"][1].as_f64().unwrap() - 0.5).abs() < 0.001);
    let probe = s
        .execute(
            "sue_inspect",
            &json!({"source":"layer","layer":ink,"samples":[[36,12],[0,0]]}),
        )
        .unwrap();
    assert!(probe["samples"][0]["rgba"][3].as_u64().unwrap() > 0);
    assert_eq!(probe["samples"][1]["rgba"], json!([0, 0, 0, 0]));
    assert_replay(&s.runtime.engine.world.arena, a);
    history(&mut s, "undo");
    let arena = &s.runtime.engine.world.arena;
    assert!(!vector::is_vector(arena, a));
    assert!(arena.get_by_id(a).unwrap().ext::<Geometry>().is_none());
    assert!(
        doc::raster(arena, a)
            .unwrap()
            .bytes()
            .unwrap()
            .iter()
            .all(|b| *b == 0)
    );
    assert_eq!(
        cel(&mut s, json!({"action":"inspect","layer":folder,"frame":0}))["ink"],
        *ink
    );
    history(&mut s, "redo");
    assert!(vector::is_vector(&s.runtime.engine.world.arena, a));
    let end = call(
        &mut s,
        json!({"action":"new_cel","folder":folder,"name":"A2","frame":8,
        "strokes":[{"points":[[64,44,0.5],[8,44,0.25]],"width":4,"color":"#196344cc"}]}),
    );
    assert_eq!(end["frame"], 8);
    assert_eq!(end["ink"], end["cel"]);
    let b = id(&end, "ink").unwrap();
    assert_replay(&s.runtime.engine.world.arena, b);
    let page = s.picture().unwrap();
    let track = id(&start, "folder").unwrap();
    let arena = &s.runtime.engine.world.arena;
    let plan = between::plan(arena, page, track, 3).unwrap();
    assert_eq!((plan.first, plan.last), (a, b));
    assert!(plan.pairs[0].reverse);
    let (edit, created) = plan.generate(arena, &[4], between::Timing::Linear).unwrap();
    s.context(|cx| cx.apply(ArenaEdit(edit))).unwrap();
    let mid = created[0].1;
    let middle = call(&mut s, json!({"action":"inspect","layer":mid.to_string()}));
    assert_eq!(middle["frame"], 4);
    assert_eq!(middle["strokes"][0]["width"], 5.0);
    assert_eq!(middle["strokes"][0]["points"][0], json!([8.0, 28.0, 0.25]));
    assert_replay(&s.runtime.engine.world.arena, mid);
    history(&mut s, "undo");
    assert_eq!(
        cel(&mut s, json!({"action":"inspect","layer":folder,"frame":4}))["ink"],
        *ink
    );
    history(&mut s, "undo");
    assert!(s.runtime.engine.world.arena.get_by_id(b).is_err());
    assert_eq!(
        cel(&mut s, json!({"action":"inspect","layer":folder,"frame":8}))["ink"],
        *ink
    );
    history(&mut s, "redo");
    assert_replay(&s.runtime.engine.world.arena, b);
}

#[test]
fn vector_ink_append_and_inspect_pages_survive_reopen() {
    let root = Private::new().unwrap();
    let mut s = Session::boot(&root.0, true).unwrap();
    canvas(&mut s);
    let key = call(
        &mut s,
        json!({"action":"new_layer","name":"Contours","strokes":[
            {"points":[[4,12],[91,12,0.5],[6,20],[91,20]],"width":1},
            {"points":[[24,36],[36,55],[12,55]],"closed":true,"corners":true,"color":"#ff3366"}
        ]}),
    );
    let layer = &key["layer"];
    let target = id(&key, "layer").unwrap();
    let initial = doc::raster(&s.runtime.engine.world.arena, target)
        .unwrap()
        .clone();
    let triangle = &key["strokes"][1];
    assert_eq!(triangle["closed"], true);
    assert_eq!(triangle["points"].as_array().unwrap().len(), 4);
    assert_eq!(triangle["corner_indices"], triangle["point_indices"]);
    let dots: Vec<_> = (0..17)
        .map(|i| json!({"points":[[40+i*3,36,0.75]],"width":2}))
        .collect();
    let reply = call(
        &mut s,
        json!({"action":"append","layer":layer,"strokes":dots}),
    );
    assert_eq!(reply["added"], 17);
    assert_eq!(reply["stroke_count"], 19);
    assert_eq!(reply["offset"], 2);
    assert_eq!(reply["strokes"][0]["dot"], true);
    let glance = call(&mut s, json!({"action":"inspect","layer":layer}));
    assert_eq!(glance["strokes"][1], *triangle);
    assert_eq!(glance["next_offset"], 16);
    let more = call(
        &mut s,
        json!({"action":"inspect","layer":layer,"offset":glance["next_offset"]}),
    );
    assert_eq!(more["strokes"][0]["index"], 16);
    assert_eq!(more["strokes"][2]["points"], json!([[88.0, 36.0, 0.75]]));
    assert!(more["next_offset"].is_null());
    let exact = call(&mut s, json!({"action":"inspect","layer":layer,"stroke":0}));
    assert_eq!(exact["next_point_offset"], 256);
    let next = call(
        &mut s,
        json!({"action":"inspect","layer":layer,"stroke":0,"point_offset":exact["next_point_offset"]}),
    );
    assert_eq!(next["strokes"][0]["point_indices"][0], 256);
    let arena = &s.runtime.engine.world.arena;
    let actual = vector::layer_lines(arena, target)[0].samples[256];
    assert_eq!(
        next["strokes"][0]["points"][0],
        json!([actual.at[0], actual.at[1], actual.pressure])
    );
    assert_replay(arena, target);
    let mut file = SueFile::new();
    file.set_arena(arena);
    let loaded = SueFile::from_bytes(&file.to_bytes())
        .unwrap()
        .arena(&sue_model::registry())
        .unwrap();
    assert_replay(&loaded, target);
    assert_eq!(vector::layer_lines(&loaded, target).len(), 19);
    history(&mut s, "undo");
    let arena = &s.runtime.engine.world.arena;
    assert_eq!(doc::raster(arena, target).unwrap().bytes(), initial.bytes());
    assert_eq!(vector::layer_lines(arena, target).len(), 2);
    history(&mut s, "redo");
    assert_replay(&s.runtime.engine.world.arena, target);
}

#[test]
fn vector_ink_bad_requests_cannot_partly_commit_or_discard_hidden_rgb() {
    let root = Private::new().unwrap();
    let mut s = Session::boot(&root.0, true).unwrap();
    canvas(&mut s);
    let raster = s.execute("sue_canvas", &json!({"action":"layer"})).unwrap();
    let layer = &raster["layer"];
    let target = id(&raster, "layer").unwrap();
    let dot = json!({"points":[[2,2]]});
    reject(
        &mut s,
        json!({"action":"append","layer":layer,"strokes":[dot]}),
    );
    reject(&mut s, json!({"action":"inspect","layer":layer}));
    s.context(|cx| {
        let edit = doc::rewrite(cx.arena(), target, "Hidden RGB", |rgba, _, _| rgba[0] = 25)
            .unwrap()
            .unwrap();
        cx.apply(ArenaEdit(edit)).unwrap();
    });
    reject(
        &mut s,
        json!({"action":"convert","layer":layer,"strokes":[dot]}),
    );
    assert_eq!(
        doc::raster(&s.runtime.engine.world.arena, target)
            .unwrap()
            .bytes()
            .unwrap()[0],
        25
    );
    history(&mut s, "undo");
    let empty = call(&mut s, json!({"action":"convert","layer":layer}));
    assert_eq!(empty["stroke_count"], 0);
    reject(&mut s, json!({"action":"convert","layer":layer}));
    for bad in [
        json!({"points":[]}),
        json!({"points":[[96,1]]}),
        json!({"points":[[1,-1]]}),
        json!({"points":[[0,0,0]]}),
        json!({"points":[[2,3,1.1]]}),
        json!({"points":[[1,1],[1,1]]}),
        json!({"points":[[5,6]],"width":513}),
        json!({"points":[[1,2]],"color":"#00112200"}),
        json!({"points":[[5,6]],"color":"#ffeé9"}),
        json!({"points":[[0,0],[1,1]],"closed":true}),
        json!({"points":[[1,2]],"corners":1}),
        json!({"points":[[1,1]],"colour":"#000000"}),
        json!({"points":vec![[1,2];4097]}),
        json!({"points":(0..800).map(|i|[95*(i%2),2]).collect::<Vec<_>>()}),
    ] {
        reject(
            &mut s,
            json!({"action":"append","layer":layer,"strokes":[dot,bad]}),
        );
    }
    for bad in [
        json!({"action":"append","layer":layer,"strokes":vec![&dot;65]}),
        json!({"action":"append","layer":layer,"strokes":[dot],"if_revision":raster["revision"]}),
        json!({"action":"append","layer":layer}),
        json!({"action":"append","layer":layer,"strokes":[dot],"offset":0}),
        json!({"action":"inspect","layer":layer,"point_offset":0}),
        json!({"action":"inspect","layer":layer,"stroke":0}),
        json!({"action":"inspect","layer":"not-a-uuid"}),
        json!({"action":"new_layer","name":" "}),
    ] {
        reject(&mut s, bad);
    }
    assert!(vector::layer_lines(&s.runtime.engine.world.arena, target).is_empty());
    call(
        &mut s,
        json!({"action":"append","layer":layer,"strokes":[dot]}),
    );
    reject(
        &mut s,
        json!({"action":"inspect","layer":layer,"stroke":0,"offset":0}),
    );
    reject(
        &mut s,
        json!({"action":"inspect","layer":layer,"stroke":0,"point_offset":2}),
    );
    let mut custom = vector::geometry(&s.runtime.engine.world.arena, target);
    custom
        .set_attribute(
            Domain::Detail,
            "future",
            AttributeData::Text(vec!["preserve".to_owned()]),
        )
        .unwrap();
    let ext = doc::Edit::new("Custom").then(SetExtension::set(target, custom));
    s.context(|cx| cx.apply(ArenaEdit(ext))).unwrap();
    reject(
        &mut s,
        json!({"action":"append","layer":layer,"strokes":[dot]}),
    );
    assert!(
        vector::geometry(&s.runtime.engine.world.arena, target)
            .attribute(Domain::Detail, "future")
            .is_some()
    );
    canvas(&mut s);
    reject(&mut s, json!({"action":"inspect","layer":layer}));
}

#[test]
fn vector_ink_counts_only_the_winning_assignment_at_each_start() {
    let root = Private::new().unwrap();
    let mut s = Session::boot(&root.0, true).unwrap();
    let folder = scene(&mut s);
    let a = call(
        &mut s,
        json!({"action":"new_cel","folder":folder,"frame":2}),
    );
    let b = call(
        &mut s,
        json!({"action":"new_cel","folder":folder,"frame":3}),
    );
    let page = s.picture().unwrap();
    let target = id(&a, "layer").unwrap();
    s.context(|cx| {
        let mut seq = anim::timeline(cx.arena(), page).unwrap().clone();
        let row = anim::track_of(&seq, id(&a, "folder").unwrap()).unwrap();
        for (frame, key) in [
            (4, Some(target)),
            (5, None),
            (6, Some(target)),
            (7, Some(target)),
        ] {
            seq = anim::assign(&seq, row, frame, key, page, 12);
        }
        // Imported ties: A then B at 2, A then blank at 4, A twice at 6.
        let track = &mut seq.tracks[row];
        for pair in track.clips_mut().as_chunks_mut::<2>().0 {
            pair[1].start = pair[0].start;
        }
        track.sort();
        cx.apply(ArenaEdit(anim::set(page, seq, "Tied keys")))
            .unwrap();
    });
    let reused = call(&mut s, json!({"action":"inspect","layer":a["layer"]}));
    assert_eq!(reused["frame"], 6);
    assert_eq!(reused["exposure_count"], 1);
    let winner = call(&mut s, json!({"action":"inspect","layer":b["layer"]}));
    assert_eq!(winner["frame"], 2);
    assert_eq!(winner["exposure_count"], 1);
}

#[test]
fn vector_ink_reports_only_starts_where_linked_rows_agree() {
    let root = Private::new().unwrap();
    let mut s = Session::boot(&root.0, true).unwrap();
    let folder = scene(&mut s);
    let key = call(
        &mut s,
        json!({"action":"new_cel","folder":folder,"frame":2}),
    );
    let inspect = json!({"action":"inspect","layer":key["layer"]});
    let page = s.picture().unwrap();
    let target = id(&key, "layer").unwrap();
    s.context(|cx| {
        let seq = anim::timeline(cx.arena(), page).unwrap();
        let linked = anim::with_linked_folder(seq, "Second", id(&key, "folder").unwrap());
        cx.apply(ArenaEdit(anim::set(page, linked, "Empty linked row")))
            .unwrap();
    });
    let hidden = call(&mut s, inspect.clone());
    assert_eq!(hidden["frame"], Json::Null);
    assert_eq!(hidden["exposure_count"], 0);
    s.context(|cx| {
        let mut seq = anim::timeline(cx.arena(), page).unwrap().clone();
        let row = seq.tracks.len() - 1;
        for (frame, key) in [(5, Some(target)), (7, None), (9, Some(target))] {
            seq = anim::assign(&seq, row, frame, key, page, 12);
        }
        cx.apply(ArenaEdit(anim::set(page, seq, "Linked keys")))
            .unwrap();
    });
    let shared = call(&mut s, inspect);
    assert_eq!(shared["frame"], 5);
    assert_eq!(shared["exposure_count"], 2);
}

#[test]
fn vector_ink_can_split_a_painted_hold_only_if_the_original_ink_is_unlocked() {
    let root = Private::new().unwrap();
    let mut s = Session::boot(&root.0, true).unwrap();
    let folder = scene(&mut s);
    let key = call(
        &mut s,
        json!({"action":"new_cel","folder":folder,"frame":0,
        "strokes":[{"closed":true,"corners":true,"width":3.0,"color":"#342640",
        "points":[[16,12],[80,12],[80,55],[16,55]]}]}),
    );
    let layer = id(&key, "layer").unwrap();
    let painted = s
        .execute(
            "sue_color_pins",
            &json!({"action":"apply","layer":folder,
        "pins":[{"color":"#23BBBC","marks":[{"frame":0,"x":40,"y":32}]}]}),
        )
        .unwrap();
    assert_eq!(painted["summary"]["regions"], 1);
    let before = cel(&mut s, json!({"action":"inspect","layer":folder,"frame":3}));
    assert_ne!(before["cel"], key["layer"]);
    assert_eq!(before["ink"], key["layer"]);
    let split = json!({"action":"new_cel","folder":folder,"frame":3});
    s.context(|cx| cx.apply(ArenaEdit(doc::set(layer, picture::LOCKED, true))))
        .unwrap();
    reject(&mut s, split.clone());
    history(&mut s, "undo");
    let created = call(&mut s, split);
    let read = |s: &mut Session, frame: u32| {
        cel(s, json!({"action":"inspect","layer":folder,"frame":frame}))
    };
    assert_eq!(read(&mut s, 3)["cel"], created["cel"]);
    assert_eq!(read(&mut s, 2)["cel"], before["cel"]);
    history(&mut s, "undo");
    assert_eq!(read(&mut s, 3)["cel"], before["cel"]);
}

#[test]
fn vector_ink_protects_keys_holds_reuse_and_locked_takes() {
    let root = Private::new().unwrap();
    let mut s = Session::boot(&root.0, true).unwrap();
    let folder = scene(&mut s);
    let key = call(
        &mut s,
        json!({"action":"new_cel","folder":folder,"frame":2,"name":"A1"}),
    );
    let layer = &key["layer"];
    let target = id(&key, "layer").unwrap();
    cel(&mut s, json!({"action":"blank","layer":folder,"frame":4}));
    cel(
        &mut s,
        json!({"action":"assign","layer":folder,"frame":6,"cel":layer}),
    );
    let append = json!({"action":"append","layer":layer,"strokes":[{"points":[[24,24]]}]});
    let shared = call(&mut s, append.clone());
    assert_eq!(shared["exposure_count"], 2);
    assert_eq!(shared["frame"], 2);
    let split = json!({"action":"new_cel","folder":folder,"frame":3});
    for bad in [
        json!({"action":"new_cel","folder":folder,"frame":2}),
        json!({"action":"new_cel","folder":folder,"frame":4}),
        json!({"action":"new_cel","folder":folder,"frame":3,"name":"A1"}),
        json!({"action":"new_cel","folder":folder,"frame":12}),
        json!({"action":"new_cel","folder":layer,"frame":1}),
        json!({"action":"convert","layer":folder}),
    ] {
        reject(&mut s, bad);
    }
    for (id, flag) in [
        (target, picture::LOCKED),
        (target, picture::ALPHA_LOCKED),
        (id(&key, "folder").unwrap(), picture::LOCKED),
    ] {
        s.context(|cx| cx.apply(ArenaEdit(doc::set(id, flag, true))))
            .unwrap();
        reject(&mut s, append.clone());
        reject(&mut s, split.clone());
        assert_eq!(
            call(&mut s, json!({"action":"inspect","layer":layer}))["editable"],
            false
        );
        history(&mut s, "undo");
    }
    let page = s.picture().unwrap();
    s.context(|cx| {
        let mut sequence = anim::timeline(cx.arena(), page).unwrap().clone();
        let row = anim::track_of(&sequence, id(&key, "folder").unwrap()).unwrap();
        sequence.tracks[row].locked = true;
        cx.apply(ArenaEdit(anim::set(page, sequence, "Lock")))
            .unwrap();
        let other = setup::create_timeline(
            cx.arena(),
            page,
            12,
            12,
            &setup::Settings::named("Other take"),
        );
        cx.apply(ArenaEdit(other)).unwrap();
    });
    reject(&mut s, append);
    assert_eq!(
        call(&mut s, json!({"action":"inspect","layer":layer}))["editable"],
        false
    );
}

#[test]
fn vector_ink_appends_to_a_live_world_source_and_respects_camera_protection() {
    let root = Private::new().unwrap();
    let mut s = Session::boot(&root.0, true).unwrap();
    canvas(&mut s);
    let created = call(&mut s, json!({"action":"new_layer","name":"Logo"}));
    let layer = id(&created, "layer").unwrap();
    let camera = s
        .execute("sue_world", &json!({"action":"new_camera"}))
        .unwrap();
    let owner = id(&camera, "camera").unwrap();
    let name = layer.to_string();
    s.execute("sue_world", &json!({"action":"attach","member":name}))
        .unwrap();
    let members = s.execute("sue_world", &json!({"action":"list"})).unwrap();
    assert_eq!(members["members"][0]["source_kind"], "vector");
    assert_eq!(members["members"][0]["live_source"], true);
    let append = json!({"action":"append","layer":name,"strokes":[
        {"points":[[5,6],[42,19],[11,31]],"width":2}
    ]});
    assert_eq!(call(&mut s, append.clone())["added"], 1);
    assert_replay(&s.runtime.engine.world.arena, layer);
    history(&mut s, "undo");
    assert!(vector::layer_lines(&s.runtime.engine.world.arena, layer).is_empty());
    history(&mut s, "redo");
    assert_replay(&s.runtime.engine.world.arena, layer);
    s.context(|cx| cx.apply(ArenaEdit(doc::set(owner, picture::LOCKED, true))))
        .unwrap();
    reject(&mut s, append);
    let info = call(&mut s, json!({"action":"inspect","layer":name}));
    assert_eq!(info["editable"], false);
    assert_eq!(info["stroke_count"], 1);
    assert_eq!(
        sue_paint::three::world::owner(&s.runtime.engine.world.arena, layer),
        Some(owner)
    );
}
