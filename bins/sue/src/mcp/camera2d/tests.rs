use super::super::files::Private;
use super::*;
use sue_core::txn::{SetExtension, SetProperty};

fn canvas(s: &mut Session) -> Json {
    s.execute(
        "sue_canvas",
        &json!({"action":"new","width":32,"height":24,"transparent":true}),
    )
    .unwrap()["layer"]
        .clone()
}

fn timeline(s: &mut Session) {
    s.execute(
        "sue_canvas",
        &json!({"action":"timeline","frames":5,"fps":12}),
    )
    .unwrap();
}

fn cam(s: &mut Session, args: Json) -> Json {
    s.execute("sue_camera2d", &args).unwrap()
}

fn reject(s: &mut Session, cases: &[Json]) {
    let revision = s.runtime.revision();
    let depth = s.runtime.engine.history.depth();
    for args in cases {
        assert!(s.execute("sue_camera2d", args).is_err(), "{args}");
        assert_eq!(s.runtime.revision(), revision);
        assert_eq!(s.runtime.engine.history.depth(), depth);
    }
}

fn undo(s: &mut Session) {
    assert_eq!(
        s.execute("sue_action", &json!({"kind":"undo"})).unwrap()["history_moved"],
        true
    );
}

fn exported_square(s: &mut Session, name: &str, camera: bool, crop: bool) {
    let report = s
        .execute(
            "sue_file",
            &json!({
                "action":"export_frames","name":name,"camera":camera,"paper":false,"crop":crop,
                "frame":0,"last_frame":4
            }),
        )
        .unwrap();
    let size = if crop { [16, 12] } else { [32, 24] };
    assert_eq!(report["size"], json!(size));
    let bytes = std::fs::read(s.workspace.join(name)).unwrap();
    let frames = sue_io::zip::read_zip(&bytes).unwrap();
    assert_eq!(frames.len(), 5);
    for (frame, (_, png)) in frames.iter().enumerate() {
        let tile = sue_io::decode_png(png).unwrap().tile;
        assert_eq!([tile.width(), tile.height()], size);
        let (x, y) = if crop { (9, 7) } else { (17, 13) };
        let rgba = tile.bytes().unwrap();
        let sample = |u: usize, v: usize| {
            let index = (v * tile.width() as usize + u) * 4;
            &rgba[index..index + 4]
        };
        let shift = if camera { frame } else { 0 };
        assert_eq!(
            sample(x - shift, y),
            &[255, 0, 0, 255],
            "{name} frame {frame}"
        );
        assert_eq!(sample(x - shift + 4, y)[3], 0);
        assert_eq!(sample(x - shift - 4, y)[3], 0);
        assert_eq!(
            sample(x - 6, y - 4),
            &[0, 0, 255, 255],
            "Fixed art moved in {name}"
        );
    }
}

#[test]
fn shot_moves_only_member_art_and_survives_undo_and_native_reopen() {
    let workspace = Private::new().unwrap();
    let mut s = Session::boot(&workspace.0, true).unwrap();
    let layer = canvas(&mut s);
    let fixed = s
        .execute("sue_canvas", &json!({"action":"layer","name":"Fixed"}))
        .unwrap()["layer"]
        .clone();
    s.execute(
        "sue_path",
        &json!({"layer":fixed,"paths":[
            {"d":"M10 8 L13 8 13 11 10 11 Z","fill":"#0000ff"}
        ]}),
    )
    .unwrap();
    s.execute(
        "sue_path",
        &json!({"layer":layer,"paths":[
            {"d":"M16 12 L20 12 20 16 16 16 Z","fill":"#ff0000"}
        ]}),
    )
    .unwrap();
    timeline(&mut s);
    let before = s.state(&json!({})).unwrap();
    let make = json!({"action":"new_camera","name":" Pan ","width":16,"height":12});
    let made = cam(&mut s, make.clone());
    assert_eq!(made["output_rect"], json!([8, 6, 16, 12]));
    assert_eq!(made["item"]["name"], "Pan");
    assert_eq!(made["camera"], made["layer"]);
    assert_eq!(made["item"]["members"], 0);
    undo(&mut s);
    let restored = s.state(&json!({})).unwrap();
    assert_eq!(
        restored["timeline"]["output_frame"],
        before["timeline"]["output_frame"]
    );
    assert_eq!(restored["timeline"]["tracks"], before["timeline"]["tracks"]);
    assert_eq!(cam(&mut s, json!({"action":"list"}))["camera_count"], 0);

    let id = cam(&mut s, make)["camera"].clone();
    s.execute(
        "sue_layer",
        &json!({"action":"move","layer":layer,"folder":id}),
    )
    .unwrap();
    cam(
        &mut s,
        json!({"action":"key_camera","camera":id,"frame":0,"x":16,"ease":"linear"}),
    );
    cam(
        &mut s,
        json!({"action":"key_camera","camera":id,"frame":4,"x":20}),
    );
    s.execute("sue_canvas", &json!({"action":"seek","frame":3}))
        .unwrap();
    let read = json!({"action":"inspect","camera":id,"frame":2});
    let middle = cam(&mut s, read.clone());
    assert_eq!(middle["changed"], false);
    assert_eq!(middle["item"]["members"], 1);
    assert_eq!(middle["item"]["x"], 18.0);
    assert_eq!(
        middle["item"]["output_quad"],
        json!([[10.0, 6.0], [26.0, 6.0], [26.0, 18.0], [10.0, 18.0]])
    );
    assert_eq!(middle["key_frames"], json!([0, 4]));
    assert_eq!(middle["item"]["keyed"], json!({}));
    assert_eq!(
        cam(&mut s, json!({"action":"list","frame":2}))["cameras"][0],
        middle["item"]
    );
    assert_eq!(s.state(&json!({})).unwrap()["timeline"]["frame"], 3);
    exported_square(&mut s, "Motion.zip", true, true);
    exported_square(&mut s, "Static.zip", false, true);
    exported_square(&mut s, "Canvas.zip", true, false);
    let removed = cam(
        &mut s,
        json!({"action":"remove_camera_key","camera":id,"frame":4}),
    );
    assert_eq!(removed["key_frames"], json!([0]));
    assert_eq!(removed["item"]["x"], 16.0);
    undo(&mut s);
    assert_eq!(cam(&mut s, read.clone())["item"], middle["item"]);
    s.execute("sue_file", &json!({"action":"save","name":"Shot.sue"}))
        .unwrap();
    drop(s);
    let mut s = Session::boot(&workspace.0, true).unwrap();
    s.execute("sue_file", &json!({"action":"open","name":"Shot.sue"}))
        .unwrap();
    let reopened = cam(&mut s, read);
    assert_eq!(reopened["item"], middle["item"]);
    assert_eq!(reopened["key_frames"], middle["key_frames"]);
    assert_eq!(reopened["output_rect"], middle["output_rect"]);
    exported_square(&mut s, "Reopened.zip", true, true);
}

#[test]
fn still_then_timeline_guards_output_targets_and_existing_keys() {
    let workspace = Private::new().unwrap();
    let mut s = Session::boot(&workspace.0, true).unwrap();
    let plain = canvas(&mut s);
    reject(
        &mut s,
        &[
            json!({"action":"new_camera","name":"  "}),
            json!({"action":"new_camera","name":"Pan\n"}),
            json!({"action":"new_camera","width":16}),
            json!({"action":"new_camera","width":33,"height":12}),
            json!({"action":"new_camera","camera":plain}),
            json!({"action":"inspect","camera":plain}),
        ],
    );
    let id = cam(
        &mut s,
        json!({"action":"new_camera","width":20,"height":10}),
    )["camera"]
        .clone();
    let key =
        json!({"action":"key_camera","camera":id,"frame":0,"scale":2,"angle":90,"ease":"hold"});
    reject(
        &mut s,
        &[
            key.clone(),
            json!({"action":"new_camera","width":16,"height":12}),
        ],
    );
    assert_eq!(
        cam(&mut s, json!({"action":"new_camera"}))["output_rect"],
        json!([6, 7, 20, 10])
    );
    timeline(&mut s);
    let made = cam(&mut s, key.clone());
    assert_eq!(made["item"]["keyed"]["angle"], "hold");
    assert_eq!(made["item"]["scale"], 2.0);
    let corner = &made["item"]["output_quad"][0];
    assert!((corner[0].as_f64().unwrap() - 18.5).abs() < 0.001);
    assert!((corner[1].as_f64().unwrap() - 7.0).abs() < 0.001);
    reject(
        &mut s,
        &[
            key,
            json!({"action":"key_camera","camera":id,"frame":5,"x":7}),
            json!({"action":"key_camera","camera":id,"scale":2}),
            json!({"action":"key_camera","camera":id,"frame":2}),
            json!({"action":"key_camera","camera":id,"frame":1,"scale":0}),
            json!({"action":"key_camera","camera":id,"frame":1,"scale":1,"if_revision":made["revision"].as_u64().unwrap()+1}),
            json!({"action":"remove_camera_key","camera":id,"frame":3}),
            json!({"action":"remove_camera_key","camera":id,"frame":0,"x":1}),
            json!({"action":"inspect","camera":"not a uuid"}),
        ],
    );
    let changed = cam(
        &mut s,
        json!({"action":"key_camera","camera":id,"frame":0,"x":21,"replace":true,"ease":"linear"}),
    );
    assert_eq!(changed["item"]["x"], 21.0);
    assert_eq!(changed["item"]["scale"], 2.0);
    assert_eq!(changed["item"]["keyed"]["x"], "hold");
    canvas(&mut s);
    reject(&mut s, &[json!({"action":"inspect","camera":id})]);
}

#[test]
fn protected_tracks_folders_and_drawings_cannot_be_bypassed() {
    let workspace = Private::new().unwrap();
    let mut s = Session::boot(&workspace.0, true).unwrap();
    canvas(&mut s);
    timeline(&mut s);
    let pic = s.active_picture().unwrap();
    let id = cam(&mut s, json!({"action":"new_camera"}))["camera"].clone();
    let camera = id.as_str().unwrap().parse::<EntityId>().unwrap();
    let key = json!({"action":"key_camera","camera":id,"frame":0,"x":2});
    cam(&mut s, key);
    let cases = [
        json!({"action":"key_camera","camera":id,"frame":1,"x":4}),
        json!({"action":"remove_camera_key","camera":id,"frame":0}),
    ];
    let mut seq = anim::timeline(&s.runtime.engine.world.arena, pic)
        .unwrap()
        .clone();
    let index = setup::track_of_layer(&seq, camera).unwrap();
    seq.tracks[index].locked = true;
    s.context(|cx| cx.apply(ArenaEdit(SetExtension::set(pic, seq))))
        .unwrap();
    reject(&mut s, &cases);
    let locked = cam(&mut s, json!({"action":"inspect","camera":id}));
    assert_eq!(locked["item"]["can_key"], false);
    assert_eq!(locked["key_frames"], json!([0]));
    undo(&mut s);

    let outer = s
        .execute("sue_layer", &json!({"action":"folder","name":"BG"}))
        .unwrap()["layer"]
        .clone();
    s.execute(
        "sue_layer",
        &json!({"action":"move","layer":id,"folder":outer}),
    )
    .unwrap();
    let outer = outer.as_str().unwrap().parse::<EntityId>().unwrap();
    for target in [pic, outer, camera] {
        s.context(|cx| cx.apply(ArenaEdit(SetProperty::new(target, picture::LOCKED, true))))
            .unwrap();
        reject(&mut s, &cases);
        if target == pic {
            reject(&mut s, &[json!({"action":"new_camera"})]);
        }
        undo(&mut s);
    }
    let (add, folder, _) = anim::add_folder(&s.runtime.engine.world.arena, pic, None);
    s.context(|cx| cx.apply(ArenaEdit(add))).unwrap();
    let (assign, cel) = anim::cels::new_cel(&s.runtime.engine.world.arena, pic, folder, 0).unwrap();
    s.context(|cx| cx.apply(ArenaEdit(assign))).unwrap();
    let arena = &s.runtime.engine.world.arena;
    let original = anim::timeline(arena, pic).unwrap();
    let index = anim::track_of(original, folder).unwrap();
    let mut locked = anim::assign(original, index, 1, None, pic, anim::length(arena, pic));
    locked.tracks[index].locked = true;
    s.context(|cx| cx.apply(ArenaEdit(SetExtension::set(pic, locked))))
        .unwrap();
    for layer in [folder, cel] {
        assert!(
            s.execute(
                "sue_layer",
                &json!({"action":"move","layer":layer.to_string(),"folder":id})
            )
            .is_err()
        );
    }
    // A blank key used to make the entire picture appear locked.
    let state = s
        .execute("sue_layer", &json!({"action":"inspect","layer":id}))
        .unwrap();
    assert_eq!(state["item"]["effective_locked"], false);
    undo(&mut s);
    assert!(
        s.execute(
            "sue_layer",
            &json!({"action":"move","layer":cel.to_string(),"folder":id})
        )
        .is_err()
    );
    // A pre-existing camera inside an animation folder is read-only.
    let nest = doc::set_folder(&s.runtime.engine.world.arena, outer, Some(folder)).unwrap();
    s.context(|cx| cx.apply(ArenaEdit(nest))).unwrap();
    reject(&mut s, &cases);
    undo(&mut s);
    assert_eq!(cam(&mut s, cases[0].clone())["key_frames"], json!([0, 1]));
}

#[test]
fn keyed_pivot_and_opacity_survive_a_pose_and_deletion_spares_layer_motion() {
    use anim::motion;
    let workspace = Private::new().unwrap();
    let mut s = Session::boot(&workspace.0, true).unwrap();
    canvas(&mut s);
    timeline(&mut s);
    let id = cam(&mut s, json!({"action":"new_camera"}))["camera"].clone();
    let layer = id.as_str().unwrap().parse::<EntityId>().unwrap();
    let time = Time::ZERO;
    let movement = motion::key(
        &s.runtime.engine.world.arena,
        layer,
        time,
        &[(motion::POSITION_X, 4.0)],
        Ease::Linear,
    );
    s.context(|cx| cx.apply(ArenaEdit(movement))).unwrap();
    let inspect = json!({"action":"inspect","camera":id});
    let remove = json!({"action":"remove_camera_key","camera":id,"frame":0});
    let initial = cam(&mut s, inspect.clone());
    assert_eq!(initial["key_count"], 0);
    assert_eq!(initial["item"]["output_quad"][0], json!([-4.0, 0.0]));
    reject(&mut s, std::slice::from_ref(&remove));
    for (channel, value) in [
        (camera::PIVOT_X, 10.0),
        (camera::PIVOT_Y, 9.0),
        (camera::OPACITY, 0.5),
    ] {
        let edit = camera::key_value(
            &s.runtime.engine.world.arena,
            layer,
            channel,
            time,
            value,
            Ease::Hold,
        );
        s.context(|cx| cx.apply(ArenaEdit(edit))).unwrap();
    }
    let pose = cam(
        &mut s,
        json!({"action":"key_camera","camera":id,"frame":0,"x":12,"y":6,"angle":90}),
    );
    let item = &pose["item"];
    assert_eq!(item["pivot"], json!([10.0, 9.0]));
    assert_eq!(item["opacity"], 0.5);
    assert_eq!(item["keyed"]["opacity"], "hold");
    assert_eq!(item["keyed"]["angle"], "smooth");
    for (field, wanted) in [("x", 12.0), ("y", 6.0)] {
        assert!((item[field].as_f64().unwrap() - wanted).abs() < 0.001);
    }
    assert_eq!(cam(&mut s, remove)["key_count"], 0);
    let arena = &s.runtime.engine.world.arena;
    assert!(camera::keyed(arena, layer, motion::POSITION_X, time));
    assert!(!camera::keyed(arena, layer, camera::OPACITY, time));
    undo(&mut s);
    assert_eq!(cam(&mut s, inspect)["item"], pose["item"]);
}
