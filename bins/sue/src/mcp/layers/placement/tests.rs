use super::super::super::files::Private;
use super::*;
use sue_core::{Time, txn::SetExtension};
use sue_paint::anim::setup;

fn scene(root: &Private) -> Session {
    let mut s = Session::boot(&root.0, true).unwrap();
    s.execute(
        "sue_canvas",
        &json!({"action":"new","width":40,"height":32,"transparent":true}),
    )
    .unwrap();
    s.execute(
        "sue_canvas",
        &json!({"action":"timeline","frames":4,"fps":12}),
    )
    .unwrap();
    s
}

fn layer(s: &mut Session, args: Json) -> Json {
    s.execute("sue_layer", &args).unwrap()
}

fn cel(s: &mut Session, args: Json) -> Json {
    s.execute("sue_cel", &args).unwrap()
}

fn drawing(s: &mut Session, name: &str) -> Json {
    let folder = cel(s, json!({"action":"folder","name":name}));
    cel(s, json!({"action":"new","layer":folder["layer"],"frame":0}))
}

fn history(s: &mut Session, kind: &str) {
    assert_eq!(
        s.execute("sue_action", &json!({"kind":kind})).unwrap()["history_moved"],
        true
    );
}

fn reject(s: &mut Session, args: &Json) {
    let before = s.runtime.revision();
    let depth = s.runtime.engine.history.depth();
    assert!(s.execute("sue_layer", args).is_err(), "{args}");
    assert_eq!(s.runtime.revision(), before);
    assert_eq!(s.runtime.engine.history.depth(), depth);
}

#[test]
fn every_take_and_the_entire_subtree_must_allow_the_move() {
    let root = Private::new().unwrap();
    let mut s = scene(&root);
    let pic = s.picture().unwrap();
    let a = painted(&mut s);
    let b = drawing(&mut s, "Blue");
    let extra = cel(&mut s, json!({"action":"new","layer":a["layer"],"frame":3}));
    cel(
        &mut s,
        json!({"action":"blank","layer":a["layer"],"frame":3,"replace":true}),
    );
    for part in [&extra["cel"], &a["cel"], &a["ink"]] {
        reject(
            &mut s,
            &json!({"action":"move","layer":part,"folder":"root"}),
        );
    }
    let group = layer(&mut s, json!({"action":"folder"}));
    let target = layer(&mut s, json!({"action":"folder"}));
    let into = json!({"action":"move","layer":a["layer"],"folder":target["layer"]});
    layer(
        &mut s,
        json!({"action":"move","layer":a["layer"],"folder":group["layer"]}),
    );
    let other = setup::create_timeline(
        &s.runtime.engine.world.arena,
        pic,
        12,
        4,
        &setup::Settings::named("Take 2"),
    );
    s.context(|cx| cx.apply(ArenaEdit(other))).unwrap();
    cel(
        &mut s,
        json!({"action":"assign","layer":a["layer"],"frame":1,"cel":a["cel"]}),
    );

    let arena = &s.runtime.engine.world.arena;
    let aside = setup::timelines(arena, pic)
        .into_iter()
        .find_map(|entry| entry.aside)
        .unwrap();
    let active = anim::timeline(arena, pic).unwrap().clone();
    let inactive = anim::timeline(arena, aside).unwrap().clone();
    let id = uuid(&a, "layer").unwrap();
    let ink = uuid(&a, "ink").unwrap();
    let fill = anim::color_pins::result_for(arena, ink, 1).unwrap();
    let mask = doc::mask_of(arena, fill).unwrap();
    let cel_id = uuid(&a, "cel").unwrap();
    let parent = uuid(&group, "layer").unwrap();
    let destination = uuid(&target, "layer").unwrap();
    let unused = uuid(&extra, "cel").unwrap();
    for lock in [
        pic,
        parent,
        destination,
        id,
        cel_id,
        ink,
        fill,
        mask,
        unused,
    ] {
        s.context(|cx| cx.apply(ArenaEdit(doc::set(lock, picture::LOCKED, true))))
            .unwrap();
        reject(&mut s, &into);
        history(&mut s, "undo");
    }
    let check = |s: &mut Session, owner, sequence: sue_model::Sequence| {
        s.context(|cx| cx.apply(ArenaEdit(SetExtension::set(owner, sequence))))
            .unwrap();
        reject(s, &into);
        history(s, "undo");
    };
    for (owner, seq) in [(pic, &active), (aside, &inactive)] {
        for index in [
            anim::track_of(seq, id).unwrap(),
            setup::track_of_layer(seq, parent).unwrap(),
            setup::track_of_layer(seq, destination).unwrap(),
        ] {
            let mut locked = seq.clone();
            locked.tracks[index].locked = true;
            check(&mut s, owner, locked);
        }
    }
    check(
        &mut s,
        aside,
        anim::with_linked_folder(&inactive, "Duplicate", id),
    );
    let wrong = anim::assign(
        &inactive,
        anim::track_of(&inactive, id).unwrap(),
        2,
        Some(uuid(&b, "cel").unwrap()),
        pic,
        4,
    );
    check(&mut s, aside, wrong);
    let loose = anim::with_folder(&inactive, "Unlinked");
    let shared = anim::assign(&loose, loose.tracks.len() - 1, 2, Some(cel_id), pic, 4);
    check(&mut s, aside, shared);
    // Moving the outer group must not smuggle a track along with it.
    reject(
        &mut s,
        &json!({"action":"move","layer":group["layer"],"folder":"root"}),
    );
    // The same folder can have different timing in two unlocked takes.
    assert_eq!(layer(&mut s, into)["item"]["folder"], target["layer"]);
    let arena = &s.runtime.engine.world.arena;
    assert_eq!(anim::timeline(arena, pic), Some(&active));
    assert_eq!(anim::timeline(arena, aside), Some(&inactive));
}

#[test]
fn reject_partial_moves_world_planes_nested_tracks_and_changes_to_clip_bases() {
    let root = Private::new().unwrap();
    let mut s = scene(&root);
    let a = drawing(&mut s, "A");
    let b = drawing(&mut s, "B");
    let c = drawing(&mut s, "C");
    layer(
        &mut s,
        json!({"action":"update","layer":b["layer"],"clip":true}),
    );
    let read = json!({"action":"inspect","layer":b["layer"]});
    assert_eq!(layer(&mut s, read.clone())["item"]["clip_base"], a["layer"]);
    for args in [
        json!({"action":"move","layer":a["layer"],"folder":"root"}),
        json!({"action":"move","layer":b["layer"],"folder":"root"}),
        json!({"action":"move","layer":c["layer"],"above":a["layer"]}),
        json!({"action":"move","layer":c["layer"],"folder":c["layer"]}),
        json!({"action":"move","layer":c["layer"],"above":b["cel"]}),
        json!({"action":"move","layer":c["layer"],"folder":b["layer"]}),
        json!({"action":"move","layer":c["cel"],"folder":"root"}),
    ] {
        reject(&mut s, &args);
    }
    assert_eq!(layer(&mut s, read)["item"]["clip_base"], a["layer"]);
    layer(
        &mut s,
        json!({"action":"update","layer":b["layer"],"clip":false}),
    );
    assert_eq!(
        layer(
            &mut s,
            json!({"action":"move","layer":c["layer"],"above":a["layer"]})
        )["changed"],
        true
    );
    let nest = doc::set_folder(
        &s.runtime.engine.world.arena,
        uuid(&c, "layer").unwrap(),
        Some(uuid(&b, "layer").unwrap()),
    )
    .unwrap();
    s.context(|cx| cx.apply(ArenaEdit(nest))).unwrap();
    for track in [&b, &c] {
        reject(
            &mut s,
            &json!({"action":"move","layer":track["layer"],"folder":"root"}),
        );
    }
    history(&mut s, "undo");
    s.execute("sue_world", &json!({"action":"new_camera"}))
        .unwrap();
    let plane = s
        .execute("sue_world", &json!({"action":"new_plane"}))
        .unwrap();
    let track = s
        .execute(
            "sue_world",
            &json!({"action":"animate_plane","member":plane["member"]}),
        )
        .unwrap();
    reject(
        &mut s,
        &json!({"action":"move","layer":track["member"],"above":b["layer"]}),
    );
}

// An actual folder cel with its ink and a separate masked color layer.
fn painted(s: &mut Session) -> Json {
    let raw = drawing(s, "Red");
    let folder = &raw["layer"];
    s.execute(
        "sue_path",
        &json!({"layer":raw["ink"],"paths":[
            {"fill":"#161616","d":"M4 4 L32 4 32 28 4 28 Z M8 8 L28 8 28 24 8 24 Z"}
        ]}),
    )
    .unwrap();
    s.execute(
        "sue_color_pins",
        &json!({"action":"apply","layer":folder,
            "pins":[{"color":"#ff0000","marks":[{"frame":0,"x":12,"y":12}]}]
        }),
    )
    .unwrap();
    let result = cel(s, json!({"action":"inspect","layer":folder,"frame":0}));
    assert_eq!(result["folder_cel"], true);
    assert_eq!(result["ink"], raw["ink"]);
    assert_ne!(result["ink"], result["cel"]);
    result
}

const RED: [u8; 4] = [255, 0, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];

fn colors(s: &mut Session, name: &str, expected: [[u8; 4]; 4]) {
    s.execute(
        "sue_file",
        &json!({"action":"export_frames","name":name,"frame":0,"last_frame":3,"paper":false}),
    )
    .unwrap();
    let zip = std::fs::read(s.workspace.join(name)).unwrap();
    let frames = sue_io::zip::read_zip(&zip).unwrap();
    assert_eq!(frames.len(), 4);
    for (index, (_, bytes)) in frames.iter().enumerate() {
        let image = sue_io::decode_png(bytes).unwrap().tile;
        assert_eq!([image.width(), image.height()], [40, 32]);
        let start = (40 * 12 + 12) * 4;
        assert_eq!(
            &image.bytes().unwrap()[start..start + 4],
            &expected[index],
            "{name} frame {index}"
        );
    }
}

#[test]
fn reorder_and_reparent_a_layered_cel_track_without_changing_assignments() {
    let root = Private::new().unwrap();
    let mut s = scene(&root);
    let red = painted(&mut s);
    let a = &red["layer"];
    cel(&mut s, json!({"action":"blank","layer":a,"frame":2}));
    cel(
        &mut s,
        json!({"action":"assign","layer":a,"frame":3,"cel":red["cel"]}),
    );
    let blue = drawing(&mut s, "Blue");
    s.execute(
        "sue_path",
        &json!({"layer":blue["ink"],"paths":[
            {"fill":"#0000ff","d":"M1 1 L39 1 39 31 1 31 Z"}
        ]}),
    )
    .unwrap();
    let normal = layer(&mut s, json!({"action":"folder","name":"Group"}))["layer"].clone();
    let pic = s.picture().unwrap();
    let (camera_edit, camera_id) = camera::new_camera(&s.runtime.engine.world.arena, pic, None);
    s.context(|cx| cx.apply(ArenaEdit(camera_edit))).unwrap();
    let mut pan = camera::Camera::still([40, 32]);
    pan.center[0] += 24.0;
    let key = camera::key(&s.runtime.engine.world.arena, camera_id, Time::ZERO, pan);
    s.context(|cx| cx.apply(ArenaEdit(key))).unwrap();
    let sequence = anim::timeline(&s.runtime.engine.world.arena, pic)
        .unwrap()
        .clone();
    let check = |s: &mut Session| {
        assert_eq!(
            anim::timeline(&s.runtime.engine.world.arena, pic),
            Some(&sequence)
        );
        for frame in [0, 1, 3] {
            let held = cel(s, json!({"action":"inspect","layer":a,"frame":frame}));
            assert_eq!(held["cel"], red["cel"]);
            assert_eq!(held["ink"], red["ink"]);
            assert_eq!(held["held"], frame == 1);
        }
        assert_eq!(
            cel(s, json!({"action":"inspect","layer":a,"frame":2}))["status"],
            "blank"
        );
    };
    colors(&mut s, "Back.zip", [BLUE; 4]);
    let initial = layer(&mut s, json!({"action":"list"}));
    let depth = s.runtime.engine.history.depth();
    let moved = layer(
        &mut s,
        json!({"action":"move","layer":a,"above":blue["layer"],"folder":"root"}),
    );
    assert_eq!(moved["item"]["kind"], "AnimationFolder");
    assert_eq!(moved["layer"], *a);
    assert_eq!(moved["item"]["folder"], Json::Null);
    assert_eq!(s.runtime.engine.history.depth(), depth + 1);
    check(&mut s);
    colors(&mut s, "Front.zip", [RED, RED, BLUE, RED]);
    history(&mut s, "undo");
    assert_eq!(
        layer(&mut s, json!({"action":"list"}))["layers"],
        initial["layers"]
    );
    check(&mut s);
    colors(&mut s, "Undone.zip", [BLUE; 4]);
    history(&mut s, "redo");
    let in_camera = layer(
        &mut s,
        json!({"action":"move","layer":a,"folder":camera_id.to_string()}),
    );
    assert_eq!(in_camera["item"]["folder"], camera_id.to_string());
    check(&mut s);
    colors(&mut s, "Panned.zip", [BLUE; 4]);
    let in_group = layer(&mut s, json!({"action":"move","layer":a,"folder":normal}));
    assert_eq!(in_group["item"]["folder"], normal);
    check(&mut s);
    colors(&mut s, "Unpanned.zip", [RED, RED, BLUE, RED]);
    history(&mut s, "undo");
    let inspected = layer(&mut s, json!({"action":"inspect","layer":a}));
    assert_eq!(inspected["item"], in_camera["item"]);
    let top = layer(&mut s, json!({"action":"move","layer":a,"folder":"root"}));
    assert_eq!(top["item"]["folder"], Json::Null);
    check(&mut s);
    let depth = s.runtime.engine.history.depth();
    assert_eq!(
        layer(&mut s, json!({"action":"move","layer":a,"folder":"root"}))["changed"],
        false
    );
    assert_eq!(s.runtime.engine.history.depth(), depth);
}
