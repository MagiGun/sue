use super::super::{Session, files::Private};
use super::*;
use sue_core::txn::SetProperty;
use sue_model::picture;

fn canvas(s: &mut Session) -> Json {
    s.execute(
        "sue_canvas",
        &json!({"action":"new","width":96,"height":72,"transparent":true}),
    )
    .unwrap()["layer"]
        .clone()
}

fn timeline(s: &mut Session) {
    s.execute(
        "sue_canvas",
        &json!({"action":"timeline","fps":60,"frames":20}),
    )
    .unwrap();
}

fn call(s: &mut Session, args: Json) -> Json {
    let before = s.runtime.engine.history.depth();
    let edit = !matches!(args["action"].as_str(), Some("list" | "inspect"));
    let result = s.execute("sue_light", &args).unwrap();
    assert_eq!(result["changed"], edit);
    assert_eq!(s.runtime.engine.history.depth(), before + usize::from(edit));
    result
}

fn reject(s: &mut Session, args: Json) {
    let before = (s.runtime.revision(), s.runtime.engine.history.depth());
    assert!(s.execute("sue_light", &args).is_err(), "{args}");
    assert_eq!(
        (s.runtime.revision(), s.runtime.engine.history.depth()),
        before
    );
}

fn history(s: &mut Session, kind: &str) {
    assert_eq!(
        s.execute("sue_action", &json!({"kind":kind})).unwrap()["history_moved"],
        true
    );
}

#[test]
fn world_light_uses_every_project_frame_during_an_actor_hold() {
    let root = Private::new().unwrap();
    let mut s = Session::boot(&root.0, true).unwrap();
    let raster = canvas(&mut s);
    let world = s
        .execute("sue_world", &json!({"action":"new_camera"}))
        .unwrap();
    let camera = &world["camera"];
    let model = s
        .execute(
            "sue_world",
            &json!({"action":"add_model","camera":camera,"model":"sphere"}),
        )
        .unwrap();
    let layer = &model["member"];
    let id = layer.as_str().unwrap().parse().unwrap();
    let list = call(&mut s, json!({"action":"list"}));
    assert_eq!(list["models"].as_array().unwrap().len(), 1);
    assert_eq!(&list["models"][0]["layer"], layer);
    assert_eq!(&list["models"][0]["world_camera"], camera);
    assert_eq!(list["models"][0]["editable"], false);
    reject(&mut s, json!({"action":"key","layer":layer,"frame":0}));
    timeline(&mut s);
    let timing = s.execute("sue_timing", &json!({"action":"list"})).unwrap();
    let row = timing["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| &r["owner"] == layer)
        .unwrap();
    s.execute(
        "sue_timing",
        &json!({"action":"apply","rows":[row["index"]],"motion":12,"start":0,"end":20}),
    )
    .unwrap();
    for wrong in [camera, &raster] {
        reject(&mut s, json!({"action":"key","layer":wrong,"frame":0}));
    }
    for (frame, yaw) in [(0, -20), (10, 20)] {
        s.execute(
            "sue_world",
            &json!({"action":"key_placement","camera":camera,
            "member":layer,"frame":frame,"yaw":yaw,"ease":"linear"}),
        )
        .unwrap();
    }
    let first = call(
        &mut s,
        json!({"action":"key","layer":layer,"frame":0,
        "light":170,"light_height":0,"intensity":0,"ambient":0,"fog":0,"ease":"linear"}),
    );
    call(
        &mut s,
        json!({"action":"key","layer":layer,"frame":10,
        "light":-170,"light_height":50,"intensity":2,"ambient":0.5,"fog":0.5,"ease":"hold",
        "if_revision":first["revision"]}),
    );
    reject(
        &mut s,
        json!({"action":"remove","layer":layer,"frame":10,"if_revision":first["revision"]}),
    );
    let inspect = json!({"action":"inspect","layer":layer,"frame":7});
    let at7 = call(&mut s, inspect.clone());
    assert_eq!(at7["frame"], 7);
    assert_eq!(at7["motion_frame"], 5);
    assert_eq!(at7["key_frames"], json!([0, 10]));
    assert_eq!(at7["at_key"], false);
    assert_eq!(at7["values"]["light_height"], 35.);
    assert!((at7["values"]["intensity"].as_f64().unwrap() - 1.4).abs() < 1e-5);
    let picture = s.picture().unwrap();
    let arena = &s.runtime.engine.world.arena;
    let at = |f| Time::from_frames(f, Rate::new(60, 1));
    assert_eq!(anim::cadence::movement_time(arena, id, at(7)), at(5));
    let frame = |f| anim::frame_view(arena, picture, f, None, None).unwrap();
    let (six, seven) = (frame(6), frame(7));
    let held = seven.world_placement(id).unwrap();
    assert_eq!(held, six.world_placement(id).unwrap());
    assert_ne!(held, frame(10).world_placement(id).unwrap());
    assert_eq!(values(seven.view_3d(id).unwrap()), at7["values"]);
    assert_ne!(six.view_3d(id), seven.view_3d(id));
    assert!(motion::camera_at(arena, id, at(7)).is_none());
    let render = |s: &mut Session, frame: u32| {
        s.execute(
            "sue_preview",
            &json!({"source":"canvas","frame":frame,"side":64}),
        )
        .unwrap()["image_block"]
            .clone()
    };
    assert!(
        render(&mut s, 6) != render(&mut s, 7),
        "held actor also froze the rendered lighting"
    );

    let removed = call(&mut s, json!({"action":"remove","layer":layer,"frame":10}));
    assert_eq!(removed["values"]["intensity"], 0.);
    assert!(motion::placement_at(&s.runtime.engine.world.arena, id, at(10)).is_some());
    history(&mut s, "undo");
    assert_eq!(call(&mut s, inspect.clone())["values"], at7["values"]);
    history(&mut s, "redo");
    assert_eq!(call(&mut s, inspect)["key_frames"], json!([0]));
    let camera = camera.as_str().unwrap().parse().unwrap();
    s.context(|cx| cx.apply(ArenaEdit(SetProperty::new(camera, picture::LOCKED, true))))
        .unwrap();
    reject(
        &mut s,
        json!({"action":"key","layer":layer,"frame":7,"intensity":1.}),
    );
}

#[test]
fn standalone_light_preserves_handles_until_explicit_ease_change() {
    let root = Private::new().unwrap();
    let mut s = Session::boot(&root.0, true).unwrap();
    canvas(&mut s);
    let page = s.picture().unwrap();
    let id = s.context(|cx| {
        let cube = Entity::empty("Cube", sue_model::class::MODEL).with_ext(three::shape(0));
        let (edit, id) = three::new_layer(cx.arena(), page, None, "Cube", cube).unwrap();
        cx.apply(ArenaEdit(edit)).unwrap();
        id
    });
    let layer = id.to_string();
    timeline(&mut s);
    let inspect = json!({"action":"inspect","layer":layer,"frame":0});
    let still = call(&mut s, inspect.clone());
    assert!(still["world_camera"].is_null());
    let request =
        json!({"action":"key","layer":layer,"frame":12,"intensity":0.25,"fog_height":0.75});
    for (field, value) in [
        ("frame", json!(20)),
        ("frame", json!(0.5)),
        ("light", json!(181)),
        ("intensity", json!(1e100)),
        ("light_height", json!(-90)),
        ("fog_height", json!(1.1)),
        ("replace", json!(true)),
        ("ease", json!("auto")),
        ("offset", json!(0)),
    ] {
        let mut bad = request.clone();
        bad[field] = value;
        reject(&mut s, bad);
    }
    reject(&mut s, json!({"action":"key","layer":layer}));
    reject(
        &mut s,
        json!({"action":"reset","layer":layer,"frame":5,"fog":0.25}),
    );
    call(&mut s, request.clone());
    reject(&mut s, request);
    let anchor = call(&mut s, inspect.clone());
    assert_eq!(anchor["key_frames"], json!([0, 12]));
    assert_eq!(anchor["values"], still["stored"]);
    s.context(|cx| {
        let drag = graph::Drag::Handle {
            start: Time::ZERO,
            side: graph::Side::Out,
            offset: [0.05, 0.1],
        };
        let change = graph::edit(cx.arena(), id, three::INTENSITY, drag).unwrap();
        cx.apply(ArenaEdit(change))
    })
    .unwrap();
    call(
        &mut s,
        json!({"action":"key","layer":layer,"frame":0,"intensity":1.5,"replace":true}),
    );
    let custom = call(&mut s, inspect.clone());
    assert_eq!(custom["manual_fields"], json!(["intensity"]));
    assert_eq!(custom["ease"], "smooth");
    let mut mode = json!({"action":"set_ease","layer":layer,"frame":0,"ease":"hold"});
    reject(&mut s, mode.clone());
    mode["replace"] = true.into();
    call(&mut s, mode);
    let restored = call(
        &mut s,
        json!({"action":"reset","layer":layer,"frame":0,"replace":true}),
    );
    assert_eq!(restored["values"], still["stored"]);
    assert_eq!(restored["ease"], "hold");
    assert_eq!(call(&mut s, inspect.clone())["manual_fields"], json!([]));
    s.context(|cx| cx.apply(ArenaEdit(motion::enable_keyframes(id, false))))
        .unwrap();
    let paused = call(&mut s, inspect);
    assert_eq!(paused["keyed"], true);
    assert_eq!(paused["active"], false);
    assert_eq!(paused["editable"], false);
    reject(
        &mut s,
        json!({"action":"key","layer":layer,"frame":5,"ambient":0.3}),
    );
}
