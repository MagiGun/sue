//! Test the registered request path, including revision and file guards.
use super::super::{Session, files::Private};
use super::*;
use std::fs;
use sue_paint::doc;

fn scene(s: &mut Session) {
    s.execute(
        "sue_canvas",
        &json!({"action":"new","width":64,"height":48,"transparent":true}),
    )
    .unwrap();
    s.execute(
        "sue_canvas",
        &json!({"action":"timeline","frames":12,"rate":[30000,1001]}),
    )
    .unwrap();
}

fn call(s: &mut Session, a: Json) -> Json {
    s.execute("sue_sheet", &a).unwrap()
}

fn file(s: &mut Session, a: Json) -> Json {
    s.execute("sue_file", &a).unwrap()
}

fn reject(s: &mut Session, tool: &str, a: Json) -> String {
    let before = (s.runtime.revision(), s.runtime.engine.history.depth());
    let error = s.execute(tool, &a).unwrap_err();
    assert_eq!(
        before,
        (s.runtime.revision(), s.runtime.engine.history.depth()),
        "{a}"
    );
    error
}

fn commit(s: &mut Session, mut a: Json) -> Json {
    let depth = s.runtime.engine.history.depth();
    a["action"] = "preview".into();
    let preview = call(s, a.clone());
    assert_eq!(preview["changed"], false);
    assert_eq!(s.runtime.engine.history.depth(), depth);
    a["action"] = "apply".into();
    a["if_revision"] = preview["revision"].clone();
    let reply = call(s, a);
    assert_eq!(reply["changed"], preview["would_change"]);
    assert_eq!(
        s.runtime.engine.history.depth(),
        depth + usize::from(reply["changed"] == true)
    );
    reply
}

fn history(s: &mut Session, kind: &str) {
    assert_eq!(
        s.execute("sue_action", &json!({"kind":kind})).unwrap()["history_moved"],
        true
    );
}

#[test]
fn headings_and_lines_use_numeric_columns_and_a_guarded_single_edit() {
    let root = Private::new().unwrap();
    let mut s = Session::boot(&root.0, true).unwrap();
    scene(&mut s);
    let initial = call(&mut s, json!({"action":"list"}));
    assert_eq!(initial["rate"], json!([30000, 1001]));
    assert_eq!(initial["fields"]["dialogue"]["columns"], 0);
    for track in 0..2 {
        let result = commit(
            &mut s,
            json!({"field":"dialogue","track":track,"heading":"D"}),
        );
        assert_eq!(result["append"], true);
    }
    let rename = json!({"field":"dialogue","track":1,"heading":""});
    assert_eq!(commit(&mut s, rename.clone())["append"], false);
    assert_eq!(commit(&mut s, rename)["changed"], false);
    let stale = json!({"action":"apply","field":"dialogue","track":0,"heading":"Other","if_revision":initial["revision"]});
    assert!(reject(&mut s, "sue_sheet", stale).contains("Stale revision"));
    assert!(
        reject(
            &mut s,
            "sue_sheet",
            json!({"action":"apply","field":"dialogue","track":0,"heading":"Other"})
        )
        .contains("if_revision")
    );
    let line = json!(["  ミナ  ", "Wait.\nNow!"]);
    commit(
        &mut s,
        json!({"field":"dialogue","track":1,"frame":2,"values":line}),
    );
    commit(
        &mut s,
        json!({"field":"dialogue","track":1,"frame":3,"values":[xdts::HOLD]}),
    );
    let read = json!({"action":"read","field":"dialogue","track":1,"frame":3});
    let held = call(&mut s, read.clone());
    assert_eq!(held["heading"], "");
    assert_eq!(held["record"]["continues"], true);
    assert_eq!(held["record"]["source_frame"], 2);
    let cleared = commit(
        &mut s,
        json!({"field":"dialogue","track":1,"frame":2,"values":[]}),
    );
    assert_eq!(cleared["record"]["values"], line);
    assert_eq!(cleared["restart_frame"], 3);
    assert_eq!(call(&mut s, read.clone())["record"]["values"], line);
    history(&mut s, "undo");
    assert_eq!(call(&mut s, read.clone())["record"], held["record"]);
    history(&mut s, "redo");
    assert_eq!(call(&mut s, read)["record"]["values"], line);
    let list = call(&mut s, json!({"action":"list","field":"dialogue"}));
    assert_eq!(list["columns"][0]["cues"], 0);
    assert_eq!(list["columns"][1]["cues"], 1);
}

#[test]
fn camera_strings_and_continuation_parameters_survive_validation_clear_and_undo() {
    let root = Private::new().unwrap();
    let mut s = Session::boot(&root.0, true).unwrap();
    scene(&mut s);
    commit(&mut s, json!({"field":"camera","track":0,"heading":"Pan"}));
    let key = json!(["PAN LEFT", "001.0", "", "105.50", "-3", "32", ""]);
    commit(
        &mut s,
        json!({"field":"camera","track":0,"frame":0,"values":key}),
    );
    let hold = json!([xdts::HOLD, "002.0", "-9.2"]);
    commit(
        &mut s,
        json!({"field":"camera","track":0,"frame":1,"values":hold}),
    );
    let read = json!({"action":"read","field":"camera","track":0});
    let rows = call(&mut s, read.clone());
    assert_eq!(rows["rows"][0]["values"], key);
    assert_eq!(rows["rows"][1]["values"], hold);
    commit(
        &mut s,
        json!({"field":"camera","track":0,"frame":0,"values":[]}),
    );
    assert_eq!(
        call(&mut s, read.clone())["rows"][0]["values"],
        json!(["PAN LEFT", "002.0", "-9.2"])
    );
    history(&mut s, "undo");
    assert_eq!(call(&mut s, read)["rows"], rows["rows"]);
    for args in [
        json!({"track":0,"frame":2,"values":["PAN",0]}),
        json!({"track":0,"frame":2,"values":["1","2","3","4","5","6","7","8"]}),
        json!({"track":0,"frame":5,"values":[xdts::HOLD]}),
        json!({"track":0,"frame":12,"values":["PAN"]}),
        json!({"track":0,"frame":2,"heading":"C","values":["PAN"]}),
        json!({"track":2,"heading":"skip"}),
        json!({"track":-1,"heading":"C"}),
        json!({"track":0,"values":["PAN"]}),
    ] {
        let mut bad = args;
        bad["action"] = "preview".into();
        bad["field"] = "camera".into();
        reject(&mut s, "sue_sheet", bad);
    }
    let page = s.picture().unwrap();
    s.context(|cx| cx.apply(ArenaEdit(doc::set(page, sue_model::picture::LOCKED, true))))
        .unwrap();
    let list = call(&mut s, json!({"action":"list"}));
    assert_eq!(list["editable"], false);
    reject(
        &mut s,
        "sue_sheet",
        json!({"action":"apply","field":"camera","track":0,"frame":1,"values":[],"if_revision":list["revision"]}),
    );
}

fn table(speaker: &str) -> Json {
    json!({
        "name":"Cut","duration":16,
        "timeTableHeaders":[
            {"fieldId":3,"names":["Voice","Voice"],"label":{"style":"a"}},
            {"fieldId":5,"names":[""]}
        ],
        "fields":[{"fieldId":3,"unit":"speech","tracks":[
            {"trackNo":1,"color":[0,1,2],"frames":[
                {"frame":0,"note":9,"data":[{"id":0,"values":[speaker,"Hi"],"vendor":{"n":3}}]},
                {"frame":2,"note":10,"data":[]}
            ]}
        ]}]
    })
}

fn book(tables: &[Json]) -> String {
    format!(
        "exchangeDigitalTimeSheet Save Data\n{}",
        json!({"version":10,"timeTables":tables})
    )
}

#[test]
fn table_choice_checks_file_changes_and_preserves_opaque_cue_metadata() {
    let root = Private::new().unwrap();
    let mut s = Session::boot(&root.0, true).unwrap();
    scene(&mut s);
    let path = root.0.join("book.xdts");
    let mut sheets = vec![table("Other"); 17];
    sheets[16] = table("Chosen");
    fs::write(&path, book(&sheets)).unwrap();
    let first = json!({"action":"import_sheet","name":"book.xdts","preview":true});
    let depth = s.runtime.engine.history.depth();
    let listing = file(&mut s, first.clone());
    assert_eq!(listing["selection_required"], true);
    assert_eq!(listing["next_offset"], 16);
    assert_eq!(listing["tables"].as_array().unwrap().len(), 16);
    let page = file(
        &mut s,
        json!({"action":"import_sheet","name":"book.xdts","preview":true,"table_offset":16}),
    );
    assert_eq!(page["tables"][0]["table"], 16);
    assert_eq!(page["tables"][0]["name"], listing["tables"][0]["name"]);
    reject(
        &mut s,
        "sue_file",
        json!({"action":"import_sheet","name":"book.xdts"}),
    );
    reject(
        &mut s,
        "sue_file",
        json!({"action":"import_sheet","name":"book.xdts","table":17}),
    );
    let mut request = first;
    request["table"] = 16.into();
    let preview = file(&mut s, request.clone());
    assert_eq!(preview["changed"], false);
    assert_eq!(preview["would_change"], true);
    assert_eq!(preview["selected"]["duration"], 16);
    assert_eq!(preview["other_tables"], 16);
    assert_eq!(s.runtime.engine.history.depth(), depth);
    request["preview"] = false.into();
    request["if_source"] = preview["source_stamp"].clone();
    request["if_revision"] = preview["revision"].clone();
    sheets[16] = table("Edited");
    fs::write(&path, book(&sheets)).unwrap();
    assert!(reject(&mut s, "sue_file", request.clone()).contains("file changed"));
    sheets[16] = table("Chosen");
    fs::write(&path, book(&sheets)).unwrap();
    let imported = file(&mut s, request.clone());
    assert_eq!(imported["frames"], 16);
    assert_eq!(s.runtime.engine.history.depth(), depth + 1);
    reject(&mut s, "sue_file", request);
    let read = json!({"action":"read","field":"dialogue","track":1});
    let result = call(&mut s, read.clone());
    assert_eq!(result["rate"], json!([30000, 1001]));
    assert_eq!(result["fields"]["dialogue"]["heading_extensions"], 1);
    assert_eq!(result["fields"]["dialogue"]["field_extensions"], 1);
    assert_eq!(result["track_extensions"], 1);
    assert_eq!(result["rows"][0]["frame_extensions"], 1);
    assert_eq!(result["rows"][0]["instruction_extensions"], 1);
    assert_eq!(result["rows"][0]["values"], json!(["Chosen", "Hi"]));
    assert_eq!(result["rows"][1]["values"], json!([]));
    assert_eq!(result["rows"][1]["present"], true);
    assert!(result["rows"][1]["instruction_extensions"].is_null());
    let missing = call(
        &mut s,
        json!({"action":"read","field":"dialogue","track":1,"frame":1}),
    );
    assert_eq!(missing["record"]["present"], false);
    history(&mut s, "undo");
    assert_eq!(call(&mut s, json!({"action":"list"}))["frames"], 12);
    history(&mut s, "redo");
    assert_eq!(call(&mut s, read)["rows"], result["rows"]);
    reject(
        &mut s,
        "sue_sheet",
        json!({"action":"preview","field":"dialogue","track":1,"frame":0,"values":[]}),
    );
    commit(
        &mut s,
        json!({"field":"dialogue","track":1,"frame":0,"values":["New","Line"]}),
    );
    let copy = file(&mut s, json!({"action":"export_sheet","name":"out.xdts"}));
    assert_eq!(copy["omitted_cue_columns"], 0);
    let text = fs::read_to_string(root.0.join("out.xdts")).unwrap();
    let out: Json = serde_json::from_str(text.split_once('\n').unwrap().1).unwrap();
    let tables = out["timeTables"].as_array().unwrap();
    assert_eq!(tables.len(), 1);
    let field = tables[0]["fields"]
        .as_array()
        .unwrap()
        .iter()
        .find(|field| field["fieldId"] == 3)
        .unwrap();
    let data = &field["tracks"][0]["frames"][0]["data"][0];
    assert_eq!(data["vendor"]["n"], 3);
    assert_eq!(data["values"], json!(["New", "Line"]));
    assert_eq!(fs::read_to_string(path).unwrap(), book(&sheets));
}

#[test]
fn lossy_exports_require_review_and_clean_single_sheet_calls_keep_working() {
    let root = Private::new().unwrap();
    let mut s = Session::boot(&root.0, true).unwrap();
    scene(&mut s);
    let layer = s
        .execute("sue_cel", &json!({"action":"folder","name":"A"}))
        .unwrap()["layer"]
        .clone();
    let cel = s
        .execute(
            "sue_cel",
            &json!({"action":"new","layer":layer,"frame":0,"name":"A1"}),
        )
        .unwrap()["cel"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    file(&mut s, json!({"action":"export_sheet","name":"clean.csv"}));
    let plain = file(&mut s, json!({"action":"import_sheet","name":"clean.csv"}));
    assert_eq!(plain["changed"], false);
    commit(&mut s, json!({"field":"camera","track":0,"heading":""}));
    let csv = json!({"action":"export_sheet","name":"drawings.csv"});
    let mut preview = csv.clone();
    preview["preview"] = true.into();
    let report = file(&mut s, preview);
    assert_eq!(report["omitted_cue_columns"], 1);
    assert_eq!(report["omitted_marks"], 0);
    assert_eq!(report["has_omissions"], true);
    assert!(!root.0.join("drawings.csv").exists());
    reject(&mut s, "sue_file", csv.clone());
    assert!(!root.0.join("drawings.csv").exists());
    let mut accepted = csv;
    accepted["allow_omissions"] = true.into();
    let published = file(&mut s, accepted.clone());
    assert_eq!(published["warnings"], report["warnings"]);
    reject(&mut s, "sue_file", accepted);
    let clean = file(&mut s, json!({"action":"export_sheet","name":"clean.xdts"}));
    assert_eq!(clean["has_omissions"], false);
    file(&mut s, json!({"action":"import_sheet","name":"clean.xdts"}));
    s.context(|cx| {
        cx.apply(ArenaEdit(doc::set(
            cel,
            anim::cels::drawing::PROPERTY,
            "between",
        )))
    })
    .unwrap();
    let mut with_mark = json!({"action":"export_sheet","name":"loss.xdts","preview":true});
    assert_eq!(file(&mut s, with_mark.clone())["omitted_marks"], 1);
    with_mark["preview"] = false.into();
    reject(&mut s, "sue_file", with_mark.clone());
    assert!(!root.0.join("loss.xdts").exists());
    with_mark["allow_omissions"] = true.into();
    assert_eq!(file(&mut s, with_mark)["omitted_marks"], 1);
    let mut bad = table("Bad");
    bad["fields"][0]["tracks"][0]["frames"][0]["data"][0]["id"] = 7.into();
    fs::write(root.0.join("bad.xdts"), book(&[bad])).unwrap();
    for preview in [true, false] {
        reject(
            &mut s,
            "sue_file",
            json!({"action":"import_sheet","name":"bad.xdts","preview":preview}),
        );
    }
    reject(
        &mut s,
        "sue_file",
        json!({"action":"import_sheet","name":"clean.csv","table":0}),
    );
    reject(&mut s, "sue_file", json!({"action":"list","preview":true}));
}

#[test]
fn bounded_pages_distinguish_snippets_from_exact_instruction_values() {
    let root = Private::new().unwrap();
    let mut s = Session::boot(&root.0, true).unwrap();
    scene(&mut s);
    let long = "語".repeat(500);
    let mut sheet = table("Pax");
    sheet["duration"] = 20.into();
    sheet["timeTableHeaders"][0]["names"] = json!(vec![long.clone(); 17]);
    sheet["fields"][0]["tracks"][0]["frames"] = Json::Array(
        (0..17)
            .map(|i| json!({"frame":i,"data":[{"id":0,"values":["Pax",long]}]}))
            .collect(),
    );
    fs::write(root.0.join("long.xdts"), book(&[sheet])).unwrap();
    file(&mut s, json!({"action":"import_sheet","name":"long.xdts"}));
    let list = call(&mut s, json!({"action":"list","field":"dialogue"}));
    assert_eq!(list["next_offset"], 16);
    assert_eq!(list["columns"][0]["heading_truncated"], true);
    let mut query = json!({"action":"read","field":"dialogue","track":1});
    let first = call(&mut s, query.clone());
    assert_eq!(first["heading"], long);
    assert_eq!(first["rows"][0]["truncated"], true);
    assert!(first["rows"][0]["values"].is_null());
    assert_eq!(first["next_offset"], 16);
    let mut next = query.clone();
    next["offset"] = first["next_offset"].clone();
    let last = call(&mut s, next);
    assert_eq!(last["rows"][0]["frame"], 16);
    assert!(last["next_offset"].is_null());
    query["frame"] = 0.into();
    let exact = call(&mut s, query);
    assert_eq!(exact["record"]["values"], json!(["Pax", long]));
}

#[test]
fn reordering_duplicate_headings_carries_holds_and_only_removes_empty_slots() {
    let root = Private::new().unwrap();
    let mut s = Session::boot(&root.0, true).unwrap();
    scene(&mut s);
    for track in 0..3 {
        commit(
            &mut s,
            json!({"field":"dialogue","track":track,"heading":"Guide"}),
        );
    }
    commit(&mut s, json!({"field":"camera","track":0,"heading":"Room"}));
    for (track, frame, values) in [
        (0, 0, json!(["A", "Ready?"])),
        (0, 1, json!([xdts::HOLD])),
        (2, 0, json!(["B", "Go!"])),
    ] {
        commit(
            &mut s,
            json!({"field":"dialogue","track":track,"frame":frame,"values":values}),
        );
    }
    let row = |s: &mut Session, track, frame| {
        call(
            s,
            json!({"action":"read","field":"dialogue","track":track,"frame":frame}),
        )
    };
    let a = row(&mut s, 0, 0);
    let b = row(&mut s, 2, 0);
    assert_eq!(a["can_remove_empty"], false);
    for args in [
        json!({"remove_empty":true}),
        json!({"remove_empty":false}),
        json!({"move_to":3}),
        json!({"move_to":2,"heading":"B"}),
    ] {
        let mut args = args;
        args["action"] = "preview".into();
        args["field"] = "dialogue".into();
        args["track"] = 0.into();
        reject(&mut s, "sue_sheet", args);
    }
    commit(&mut s, json!({"field":"dialogue","track":0,"move_to":2}));
    assert_eq!(row(&mut s, 0, 0)["can_remove_empty"], true);
    assert_eq!(row(&mut s, 1, 0)["record"], b["record"]);
    assert_eq!(row(&mut s, 2, 0)["record"], a["record"]);
    assert_eq!(row(&mut s, 2, 1)["record"]["source_frame"], 0);
    commit(
        &mut s,
        json!({"field":"dialogue","track":0,"remove_empty":true}),
    );
    assert_eq!(row(&mut s, 0, 0)["record"], b["record"]);
    assert_eq!(row(&mut s, 1, 0)["record"], a["record"]);
    history(&mut s, "undo");
    history(&mut s, "undo");
    assert_eq!(row(&mut s, 0, 0)["record"], a["record"]);
    assert_eq!(row(&mut s, 2, 0)["record"], b["record"]);
    commit(
        &mut s,
        json!({"field":"camera","track":0,"remove_empty":true}),
    );
    let report = call(&mut s, json!({"action":"list"}));
    assert_eq!(report["fields"]["camera"]["columns"], 0);
    assert_eq!(report["fields"]["dialogue"]["columns"], 3);
    history(&mut s, "undo");
    let camera = call(&mut s, json!({"action":"read","field":"camera","track":0}));
    assert_eq!(camera["heading"], "Room");
}
