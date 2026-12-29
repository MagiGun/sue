use super::super::files::Private;
use super::*;

fn canvas(s: &mut Session) -> Json {
    s.execute(
        "sue_canvas",
        &json!({"action":"new","width":256,"height":144,"transparent":true}),
    )
    .unwrap()
}

fn call(s: &mut Session, a: Json) -> Json {
    s.execute("sue_text", &a).unwrap()
}

fn apply(s: &mut Session, mut fields: Json) -> Json {
    fields["action"] = "preview".into();
    let preview = call(s, fields.clone());
    assert_eq!(preview["changed"], false);
    assert_eq!(preview["blocked"], Json::Null, "{preview}");
    fields["action"] = "apply".into();
    fields["if_revision"] = preview["revision"].clone();
    let written = call(s, fields);
    assert_eq!(written["bounds"], preview["bounds"]);
    written
}

#[test]
fn lettering_preview_is_read_only_and_apply_requires_a_current_revision() {
    let workspace = Private::new().unwrap();
    let mut s = Session::boot(&workspace.0, true).unwrap();
    let page = canvas(&mut s);
    let raster = &page["layers"][0]["id"];
    let before = s.runtime.revision();
    let mut label = json!({"action":"preview","text":"MIRA","x":128,"y":72,"size":30,
        "color":"#fff7eb","center":true,"bold":true});
    let review = call(&mut s, label.clone());
    assert_eq!(review["layer"], Json::Null);
    assert_eq!(review["revision"], before);
    assert_eq!(review["changed"], false);
    assert_eq!(review["missing"], 0);
    assert_eq!(review["clipped"], false);
    assert_eq!(review["bounds"].as_array().unwrap().len(), 4);
    label["action"] = "apply".into();
    for invalid in [
        label.clone(),
        json!({"action":"inspect","layer":raster}),
        json!({"action":"inspect","layer":raster,"text":"bad"}),
        json!({"action":"preview","text":"missing position","y":5}),
        json!({"action":"preview","text":"bad ink","x":20,"y":10,"color":"#12ffAB00"}),
        json!({"action":"preview","text":"tight","x":12,"y":15,"leading":0.25}),
        json!({"action":"preview","text":"no","x":1,"y":2,"tracking":12}),
        json!({"action":"preview","layer":"wrong ID","size":20}),
        json!({"action":"apply","text":"off canvas","x":600,"y":30,"if_revision":before}),
    ] {
        assert!(s.execute("sue_text", &invalid).is_err(), "{invalid}");
        assert_eq!(s.runtime.revision(), before);
    }
    label["if_revision"] = review["revision"].clone();
    let written = call(&mut s, label.clone());
    let id = &written["layer"];
    assert!(id.is_string());
    assert_eq!(written["changed"], true);
    assert_eq!(written["bounds"], review["bounds"]);
    assert!(s.execute("sue_text", &label).is_err(), "stale create");
    let read = call(&mut s, json!({"action":"inspect","layer":id}));
    assert_eq!(read["text"], "MIRA");
    assert_eq!(read["bold"], true);
    assert_eq!(read["color"], "#fff7eb");
    assert_eq!(read["revision"], written["revision"]);
    let same = apply(&mut s, json!({"layer":id,"text":"MIRA"}));
    assert_eq!(same["changed"], false);
    s.execute("sue_action", &json!({"kind":"undo"})).unwrap();
    assert!(
        s.execute("sue_text", &json!({"action":"inspect","layer":id}))
            .is_err()
    );
    s.execute("sue_action", &json!({"kind":"redo"})).unwrap();
    assert_eq!(
        call(&mut s, json!({"action":"inspect","layer":id}))["text"],
        "MIRA"
    );
}

#[test]
fn a_locked_group_remains_readable_and_cannot_be_changed_through_a_child() {
    let workspace = Private::new().unwrap();
    let mut s = Session::boot(&workspace.0, true).unwrap();
    canvas(&mut s);
    let label = apply(&mut s, json!({"text":"A","x":60,"y":60,"size":24}));
    let id = &label["layer"];
    let folder = s
        .execute("sue_layer", &json!({"action":"folder","name":"Signs"}))
        .unwrap();
    let group = &folder["layer"];
    s.execute(
        "sue_layer",
        &json!({"action":"move","layer":id,"folder":group}),
    )
    .unwrap();
    s.execute("sue_layer", &json!({"action":"select","layer":group}))
        .unwrap();
    s.execute(
        "sue_action",
        &json!({"kind":"command","id":"layer.toggle.lock"}),
    )
    .unwrap();
    let state = call(&mut s, json!({"action":"inspect","layer":id}));
    assert_eq!(state["locked"], true);
    assert_eq!(state["editable"], false);
    let bad = json!({"action":"apply","layer":id,"text":"B","if_revision":state["revision"]});
    assert!(s.execute("sue_text", &bad).is_err());
    assert_eq!(state, call(&mut s, json!({"action":"inspect","layer":id})));
}

#[test]
fn attached_text_edits_refresh_the_native_source_without_moving_its_world_plane() {
    let workspace = Private::new().unwrap();
    let mut s = Session::boot(&workspace.0, true).unwrap();
    canvas(&mut s);
    let caption = apply(
        &mut s,
        json!({"text":"MIRA","x":128,"y":72,"center":true,"size":20,
        "font":"Hack","color":"#fff7eb","bold":true,"tracking":0.1,"leading":1.2,
        "justify":"end","italic":true,"underline":true}),
    );
    let id = &caption["layer"];
    let camera = s
        .execute("sue_world", &json!({"action":"new_camera"}))
        .unwrap();
    s.execute("sue_world", &json!({"action":"attach","member":id}))
        .unwrap();
    s.execute(
        "sue_world",
        &json!({"action":"place","member":id,"x":2,"yaw":12}),
    )
    .unwrap();
    let list = json!({"action":"list"});
    let before = s.execute("sue_world", &list).unwrap();
    let edited = apply(
        &mut s,
        json!({"layer":id,"text":"2","strike":true,"vertical":true}),
    );
    assert_eq!(edited["layer"], *id);
    assert_eq!(edited["camera"], camera["camera"]);
    assert_eq!(edited["world_member"], *id);
    for key in [
        "font",
        "center",
        "x",
        "y",
        "size",
        "bold",
        "italic",
        "underline",
        "color",
        "tracking",
        "leading",
        "justify",
    ] {
        assert_eq!(edited[key], caption[key], "{key}");
    }
    let after = s.execute("sue_world", &list).unwrap();
    assert_eq!(before["members"], after["members"]);
    let inspect = json!({"action":"inspect","layer":id});
    let new = call(&mut s, inspect.clone());
    assert_eq!(new["text"], "2");
    assert_eq!(new["vertical"], true);
    assert_eq!(new["strike"], true);
    assert_ne!(new["bounds"], caption["bounds"]);
    s.execute("sue_action", &json!({"kind":"undo"})).unwrap();
    let restored = call(&mut s, inspect);
    assert_eq!(restored["text"], "MIRA");
    assert_eq!(restored["vertical"], false);
    assert_eq!(restored["camera"], camera["camera"]);
}
