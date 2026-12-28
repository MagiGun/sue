//! Compare the public sparse response with the regular compositor and probe.
use super::super::super::files::Private;
use super::*;

fn canvas(s: &mut Session) -> Json {
    s.execute(
        "sue_canvas",
        &json!({"action":"new","width":32,"height":24}),
    )
    .unwrap()["layer"]
        .clone()
}

fn paint(s: &mut Session, layer: &Json, path: &str) {
    s.execute(
        "sue_path",
        &json!({"layer":layer,"paths":[{"d":path,"fill":"#c88038"}]}),
    )
    .unwrap();
}

fn compare(s: &mut Session, mut args: Json) -> Json {
    let mut full = s.execute("sue_inspect", &args).unwrap();
    assert_eq!(full["changed"], false);
    assert!(full.get("samples_only").is_none());
    args["samples_only"] = true.into();
    let sparse = s.execute("sue_inspect", &args).unwrap();
    for field in [
        "pixels",
        "nontransparent",
        "opaque",
        "coverage",
        "mean_alpha",
        "content_bounds",
        "pinholes",
        "palette",
        "palette_method",
    ] {
        assert!(
            full.as_object_mut().unwrap().remove(field).is_some(),
            "{field}"
        );
    }
    full["samples_only"] = true.into();
    assert_eq!(sparse, full, "{args}");
    sparse
}

#[test]
fn sparse_only_reads_requested_pixels_in_source_order_including_repeats() {
    let args = json!({"samples_only":true,"samples":[[1279,959],[0,0],[2,4],[1279,0],[2,4]]});
    let probe = Probe::read(&args, [1280, 960]).unwrap();
    let reads = std::cell::Cell::new(0);
    let report = probe.measure(probe.crop, |index| {
        reads.set(reads.get() + 1);
        [(index % 1280) as u8, (index / 1280) as u8, 9, 17]
    });
    assert_eq!(reads.get(), 5);
    assert_eq!(
        report["samples"],
        json!([
            {"x":1279,"y":959,"rgba":[255,191,9,17]},
            {"x":0,"y":0,"rgba":[0,0,9,17]},
            {"x":2,"y":4,"rgba":[2,4,9,17]},
            {"x":1279,"y":0,"rgba":[255,0,9,17]},
            {"x":2,"y":4,"rgba":[2,4,9,17]}
        ])
    );
    // A window readback uses the full stride even with an offset crop.
    let corner = Probe::read(
        &json!({"crop":[1,1,3,2],"samples":[[2,1],[1,1]],"samples_only":true}),
        [3, 2],
    )
    .unwrap();
    let window = corner.rgba(&(0..24).collect::<Vec<_>>(), [0, 0, 3, 2]);
    assert_eq!(window["samples"][0]["rgba"], json!([20, 21, 22, 23]));
    assert_eq!(window["samples"][1]["rgba"], json!([16, 17, 18, 19]));
    assert!(window.get("coverage").is_none());
}

#[test]
fn sparse_cropped_mask_and_raw_layer_match_regular_inspection() {
    let root = Private::new().unwrap();
    let mut s = Session::boot(&root.0, true).unwrap();
    let layer = canvas(&mut s);
    paint(&mut s, &layer, "M2 2 L30 2 30 22 2 22 Z");
    let id = layer.as_str().unwrap().parse::<EntityId>().unwrap();
    s.context(|cx| {
        let (mask, _) = doc::new_mask(cx.arena(), id, |x, _| if x < 12 { 1. } else { 0. }).unwrap();
        cx.apply(ArenaEdit(mask))
    })
    .unwrap();
    let before = s.state(&json!({})).unwrap();
    let points = json!([[18, 9], [3, 5], [11, 9], [12, 9], [18, 9]]);
    let raw = compare(
        &mut s,
        json!({"source":"layer","layer":layer,"crop":[3,5,19,10],"samples":points}),
    );
    assert_eq!(raw["samples"][0]["rgba"][3], 255);
    let image = compare(
        &mut s,
        json!({"paper":false,"crop":[3,5,19,10],"samples":points}),
    );
    assert_eq!(image["samples"][0]["rgba"][3], 0);
    assert_eq!(image["samples"][1], raw["samples"][1]);
    let paper = compare(
        &mut s,
        json!({"samples":[[31,23],[0,0],[3,5],[31,0],[0,23]]}),
    );
    assert_eq!(paper["samples"][0]["rgba"], json!([255, 255, 255, 255]));
    assert_eq!(s.state(&json!({})).unwrap(), before);
}

#[test]
fn sparse_respects_holds_blank_frames_reuse_and_playhead() {
    let root = Private::new().unwrap();
    let mut s = Session::boot(&root.0, true).unwrap();
    canvas(&mut s);
    s.execute(
        "sue_canvas",
        &json!({"action":"timeline","frames":8,"fps":12}),
    )
    .unwrap();
    let cel = |s: &mut Session, args: Json| s.execute("sue_cel", &args).unwrap();
    let folder = cel(&mut s, json!({"action":"folder","name":"A"}))["layer"].clone();
    let key = cel(&mut s, json!({"action":"new","layer":folder,"frame":0}));
    paint(&mut s, &key["ink"], "M8 8 L16 8 16 16 8 16 Z");
    cel(&mut s, json!({"action":"blank","layer":folder,"frame":4}));
    cel(
        &mut s,
        json!({"action":"assign","layer":folder,"frame":7,"cel":key["cel"]}),
    );
    s.execute("sue_canvas", &json!({"action":"seek","frame":3}))
        .unwrap();
    let before = s.state(&json!({})).unwrap();
    let mut query = json!({"paper":false,"samples":[[12,12],[0,0],[31,23]]});
    let hold = compare(&mut s, query.clone());
    assert_eq!(hold["frame"], 3);
    assert_eq!(hold["samples"][0]["rgba"][3], 255);
    query["frame"] = 6.into();
    assert_eq!(compare(&mut s, query.clone())["samples"][0]["rgba"][3], 0);
    query["frame"] = 7.into();
    assert_eq!(compare(&mut s, query)["samples"], hold["samples"]);
    assert_eq!(s.state(&json!({})).unwrap(), before);
}

#[test]
fn sparse_uses_camera_coordinates_and_blur_outside_a_one_pixel_crop() {
    let root = Private::new().unwrap();
    let mut s = Session::boot(&root.0, true).unwrap();
    let art = canvas(&mut s);
    paint(&mut s, &art, "M16 12 L20 12 20 16 16 16 Z");
    s.execute(
        "sue_canvas",
        &json!({"action":"timeline","frames":5,"fps":12}),
    )
    .unwrap();
    let camera = s
        .execute(
            "sue_camera2d",
            &json!({"action":"new_camera","width":16,"height":12}),
        )
        .unwrap()["camera"]
        .clone();
    s.execute(
        "sue_layer",
        &json!({"action":"move","layer":art,"folder":camera}),
    )
    .unwrap();
    for (frame, x) in [(0, 16), (4, 20)] {
        s.execute(
            "sue_camera2d",
            &json!({"action":"key_camera","camera":camera,"frame":frame,"x":x}),
        )
        .unwrap();
    }
    let shot = json!({"paper":false,"frame":4,"samples":[[13,13],[11,13],[17,13],[31,23]]});
    let hard = compare(&mut s, shot.clone());
    assert_eq!(hard["samples"][0]["rgba"][3], 255);
    assert_eq!(hard["samples"][1]["rgba"][3], 0);
    s.execute(
        "sue_timeline_effects",
        &json!({"action":"apply","layer":art,"frame":4,
        "edits":[{"op":"key","stage":"blur","values":{"radius":3}}]}),
    )
    .unwrap();
    let soft = compare(&mut s, shot);
    let halo = &soft["samples"][1];
    assert!((1..255).contains(&halo["rgba"][3].as_u64().unwrap()));
    let cropped = compare(
        &mut s,
        json!({"paper":false,"frame":4,"crop":[11,13,12,14],"samples":[[11,13]]}),
    );
    assert_eq!(&cropped["samples"][0], halo);
}

#[test]
fn sparse_projects_a_tilted_paint_plane() {
    let root = Private::new().unwrap();
    let mut s = Session::boot(&root.0, true).unwrap();
    canvas(&mut s);
    s.execute("sue_world", &json!({"action":"new_camera"}))
        .unwrap();
    let plane = s
        .execute("sue_world", &json!({"action":"new_plane"}))
        .unwrap()["member"]
        .clone();
    paint(&mut s, &plane, "M5 4 L27 4 27 20 5 20 Z");
    s.execute(
        "sue_world",
        &json!({"action":"place","member":plane,"yaw":30,"pitch":-10}),
    )
    .unwrap();
    let shot = compare(
        &mut s,
        json!({"paper":false,"samples":[[0,0],[16,12],[6,6],[25,17],[31,23]]}),
    );
    assert_eq!(shot["samples"][1]["rgba"][3], 255);
}

#[test]
fn sparse_rejects_missing_conflicting_and_out_of_range_arguments_before_readback() {
    let root = Private::new().unwrap();
    let mut s = Session::boot(&root.0, true).unwrap();
    let layer = canvas(&mut s);
    let before = s.state(&json!({})).unwrap();
    for mut args in [
        json!({}),
        json!({"samples":[]}),
        json!({"samples":[[0,0]],"grid":2}),
        json!({"samples":[[0,0]],"frame":1}),
        json!({"samples":[[32,0]]}),
        json!({"samples":[[0,24]]}),
        json!({"samples":[[0,0],[1,2.5]]}),
        json!({"samples":[[0,0]],"crop":[1,0,2,1]}),
        json!({"samples":vec![[0,0];MAX_SAMPLES+1]}),
        json!({"source":"window","samples":[[0,0]],"frame":0}),
        json!({"source":"layer","layer":layer,"samples":[[0,0]],"paper":false}),
        json!({"layer":layer,"samples":[[0,0]]}),
        json!({"samples":[[0,0]],"if_revision":s.runtime.revision().wrapping_add(1)}),
    ] {
        args["samples_only"] = true.into();
        assert!(s.execute("sue_inspect", &args).is_err(), "{args}");
    }
    let window = json!({"source":"window","samples_only":true});
    assert!(
        s.execute("sue_inspect", &window)
            .unwrap_err()
            .contains("samples_only")
    );
    let mut bounded = json!({"samples_only":true,"samples":vec![[0,0];MAX_SAMPLES]});
    assert!(Probe::read(&bounded, [4096, 4097]).is_err());
    bounded["crop"] = json!([0, 0, 1, 1]);
    assert!(Probe::read(&bounded, [4096, 4097]).is_ok());
    let mut args = json!({"grid":2});
    let usual = s.execute("sue_inspect", &args).unwrap();
    args["samples_only"] = false.into();
    assert_eq!(s.execute("sue_inspect", &args).unwrap(), usual);
    assert_eq!(s.state(&json!({})).unwrap(), before);
}
