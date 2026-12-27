use super::super::{Session, files::Private};
use super::*;
use sue_core::{ReversibleTransaction, UndoStack};

fn canvas() -> (Arena, EntityId, EntityId) {
    let mut arena = Arena::new();
    let (mut create, pic) = doc::create(&doc::NewPicture {
        width: 128,
        height: 128,
        paper: None,
        ..Default::default()
    })
    .unwrap();
    create.apply(&mut arena).unwrap();
    let id = picture::layers(&arena, pic)[0];
    (arena, pic, id)
}

fn pixel(arena: &Arena, id: EntityId, x: usize, y: usize) -> [u8; 4] {
    let raster = doc::raster(arena, id).unwrap();
    let i = (y * raster.width() as usize + x) * 4;
    raster.bytes().unwrap()[i..i + 4].try_into().unwrap()
}

#[test]
fn even_odd_holes_cross_strips_and_subpixel_edges_composite_in_order() {
    let (mut arena, pic, id) = canvas();
    let paths = json!({"layer":id.to_string(),"paths":[
        {"fill":"#ff000080","d":"M-5,-8 L135,-8 135,130 -5,130 Z M16 20 L48 20 48 75 16 75 Z"},
        {"fill":"#0000ff","opacity":0.5,"d":"M0 0 L10 0 10 10 0 10"},
        {"fill":"#abcdef","d":"M20.25 30.5 L40.25 30.5 40.25 45.5 20.25 45.5 Z"}
    ]});
    let (edit, report) = draw(&arena, pic, &paths).unwrap();
    assert_eq!(report["bounds"], json!([0, 0, 128, 128]));
    assert_eq!(report["changed_pixels"], 128 * 128 - 32 * 55 + 21 * 16);
    let mut history = UndoStack::new();
    history.apply(&mut arena, edit).unwrap();
    assert_eq!(history.depth(), 1);
    assert_eq!(pixel(&arena, id, 127, 127), [255, 0, 0, 128]);
    assert_eq!(pixel(&arena, id, 4, 4), [85, 0, 170, 192]);
    assert_eq!(pixel(&arena, id, 22, 64), [0; 4]);
    assert_eq!(pixel(&arena, id, 20, 30), [171, 205, 239, 96]);
    assert_eq!(pixel(&arena, id, 22, 32), [171, 205, 239, 255]);
    assert!(history.undo(&mut arena).unwrap());
    assert_eq!(pixel(&arena, id, 4, 4), [0; 4]);
    assert!(history.redo(&mut arena).unwrap());
    assert_eq!(pixel(&arena, id, 4, 4), [85, 0, 170, 192]);
}

#[test]
fn round_ink_keeps_pressure_knots_curves_closures_and_endpoints() {
    let (mut arena, pic, id) = canvas();
    let batch = json!({"layer":id.to_string(),"paths":[
        {"d":"M8 20 120 20","stroke":"#222222","width":12,"pressure":[[0,0],[0.5,1],[1,0]]},
        {"d":"M8 66 Q64 12 120 66","stroke":"#ff0000","width":4},
        {"d":"M8 108 C8 68 120 68 120 108","stroke":"#0000ff","width":4},
        {"d":"M60 118 L80 118 80 98 Z","stroke":"#00ff00","width":3},
        {"d":"M26 114 Z","stroke":"#ff9900","width":6}
    ]});
    draw(&arena, pic, &batch)
        .unwrap()
        .0
        .apply(&mut arena)
        .unwrap();
    let weight = |x| {
        (0..32)
            .map(|y| u32::from(pixel(&arena, id, x, y)[3]))
            .sum::<u32>()
    };
    assert!(weight(64) > weight(16) * 3);
    assert!(weight(64) > weight(112) * 3);
    assert_eq!(pixel(&arena, id, 64, 39), [255, 0, 0, 255]);
    assert_eq!(pixel(&arena, id, 64, 78), [0, 0, 255, 255]);
    assert_eq!(pixel(&arena, id, 70, 107), [0, 255, 0, 255]);
    assert_eq!(pixel(&arena, id, 26, 114), [255, 153, 0, 255]);
    assert_eq!(pixel(&arena, id, 8, 108), [0, 0, 255, 255]);
    assert!((0..128).any(|x| (1..255).contains(&pixel(&arena, id, x, 40)[3])));
}

#[test]
fn a_seed_replays_real_textured_and_wet_presets() {
    let (mut arena, pic, id) = canvas();
    let paths = json!({"layer":id.to_string(),"seed":123,"paths":[
        {"d":"M10 26 Q64 8 118 26","stroke":"#d23950","preset":"sue.pen.textured_pen","width":12},
        {"d":"M10 90 C32 75 86 100 118 90","stroke":"#2350d4","preset":"sue.brush.round_watercolor",
            "width":18,"pressure":[[0,0.3],[0.6,1],[1,0.7]]}
    ]});
    let (mut first, report) = draw(&arena, pic, &paths).unwrap();
    let (second, _) = draw(&arena, pic, &paths).unwrap();
    assert_eq!(first.patches(), second.patches());
    assert_eq!(report["seed"], 123);
    first.apply(&mut arena).unwrap();
    for (rows, channel) in [(0..48, 0), (60..120, 2)] {
        assert!(
            rows.flat_map(|y| (0..128).map(move |x| (x, y)))
                .any(|(x, y)| {
                    let p = pixel(&arena, id, x, y);
                    p[3] > 0 && p[channel] > p[1]
                })
        );
    }
}

#[test]
fn alpha_lock_applies_to_flat_paint_and_strokes_and_ancestor_locks_block_both() {
    let (mut arena, pic, id) = canvas();
    let paths = json!({"layer":id.to_string(),"paths":[
        {"d":"M-4 -4 L132 -4 132 132 -4 132 Z","fill":"#33ee66"},
        {"d":"M0 64 L128 64","stroke":"#221144","width":8}
    ]});
    let hold = json!({"layer":id.to_string(),"paths":[
        {"d":"M32 32 L96 32 96 96 32 96 Z","fill":"#ff000080"}
    ]});
    doc::set(id, picture::ALPHA_LOCKED, true)
        .apply(&mut arena)
        .unwrap();
    assert!(draw(&arena, pic, &paths).unwrap().0.is_empty());
    doc::set(id, picture::ALPHA_LOCKED, false)
        .apply(&mut arena)
        .unwrap();
    draw(&arena, pic, &hold)
        .unwrap()
        .0
        .apply(&mut arena)
        .unwrap();
    doc::set(id, picture::ALPHA_LOCKED, true)
        .apply(&mut arena)
        .unwrap();
    let (mut edit, stats) = draw(&arena, pic, &paths).unwrap();
    assert_eq!(stats["changed_pixels"], 64 * 64);
    assert_eq!(stats["bounds"], json!([32, 32, 96, 96]));
    edit.apply(&mut arena).unwrap();
    assert_eq!(pixel(&arena, id, 14, 64), [0; 4]);
    assert_eq!(pixel(&arena, id, 64, 64), [34, 17, 68, 128]);
    assert_eq!(pixel(&arena, id, 64, 40), [51, 238, 102, 128]);
    assert!(draw(&arena, EntityId::new(), &paths).is_err());
    let (mut group, folder) = doc::new_folder(&arena, pic, Some(id), true);
    group.apply(&mut arena).unwrap();
    for layer in [folder, id] {
        for (key, value) in [(picture::LOCKED, true), (picture::VISIBLE, false)] {
            let mut property = doc::set(layer, key, value);
            property.apply(&mut arena).unwrap();
            assert!(draw(&arena, pic, &paths).is_err());
            property.revert(&mut arena).unwrap();
        }
    }
}

#[test]
fn tool_rejects_late_errors_without_partial_paint_or_an_undo_step() {
    let workspace = Private::new().unwrap();
    let mut s = Session::boot(&workspace.0, true).unwrap();
    let state = s
        .execute(
            "sue_canvas",
            &json!({"action":"new","width":128,"height":128,"transparent":true}),
        )
        .unwrap();
    let layer = &state["layers"][0]["id"];
    let first = json!({"d":"M4 4 L116 4 116 120 4 120 Z","fill":"#002266"});
    let stroke = json!({"d":"M10 12 Q92 100 118 35","stroke":"#fa80cd","width":4});
    let rev = s.runtime.revision();
    let depth = s.runtime.engine.history.depth();
    for bad in [
        json!({"d":"M0 0 c1 2 3 4 5 6","stroke":"#101010"}),
        json!({"d":"M0 0 Q1 2 3","stroke":"#101010"}),
        json!({"d":"M0 0 L1 2","stroke":"#12🖊"}),
        json!({"d":"M0 0 L1 2","width":4,"fill":"#101010"}),
        json!({"d":"M0 0 L1 2","stroke":"#101010","pressure":[[0,1],[0,0],[1,0]]}),
        json!({"d":"M0 0 L1 2","stroke":"#101010","pressure":[[0,1],[1,2]]}),
        json!({"d":"M0 0 L1 2","stroke":"#101010","width":0}),
        json!({"d":"M0 0 L1 2","stroke":"#101010","preset":"missing"}),
        json!({"d":"M0 0 L1 2","stroke":"#101010","opacity":2}),
        json!({"d":"M0 0 L1 2","stroke":"#101010","typo":true}),
        json!({"d":"M0 0 L70000 5","stroke":"#101010"}),
        json!({"d":"M0 0 Q100000 3 4 5","stroke":"#101010"}),
        json!({"d":format!("M0 0{}"," 128 128 0 0".repeat(2100)),"fill":"#123456"}),
    ] {
        let error = s
            .execute("sue_path", &json!({"layer":layer,"paths":[first,bad]}))
            .unwrap_err();
        assert!(error.contains("paths[1]"), "{error}");
        assert_eq!(s.runtime.revision(), rev);
        assert_eq!(s.runtime.engine.history.depth(), depth);
    }
    let args = json!({"layer":layer,"paths":[first,stroke],"if_revision":rev});
    let result = s.execute("sue_path", &args).unwrap();
    assert_eq!(result["changed"], true);
    assert_eq!(s.runtime.engine.history.depth(), depth + 1);
    assert!(s.execute("sue_path", &args).is_err());
    let id = layer.as_str().unwrap().parse().unwrap();
    let read = |s: &Session| pixel(&s.runtime.engine.world.arena, id, 10, 110);
    assert_eq!(read(&s), [0, 34, 102, 255]);
    s.execute("sue_action", &json!({"kind":"undo"})).unwrap();
    assert_eq!(read(&s), [0; 4]);
    s.execute("sue_action", &json!({"kind":"redo"})).unwrap();
    assert_eq!(read(&s), [0, 34, 102, 255]);
}

#[test]
fn parity_handles_crossings_coincident_shapes_and_offscreen_strokes() {
    let (mut arena, pic, id) = canvas();
    let crossing = json!({"layer":id.to_string(), "paths":[
        {"d":"M8 8 L40 40 8 40 40 8 Z","fill":"#202030"}
    ]});
    draw(&arena, pic, &crossing)
        .unwrap()
        .0
        .apply(&mut arena)
        .unwrap();
    assert_eq!(pixel(&arena, id, 24, 12)[3], 255);
    assert_eq!(pixel(&arena, id, 24, 34)[3], 255);
    assert_eq!(pixel(&arena, id, 12, 24)[3], 0);
    let none = json!({"layer":id.to_string(),"paths":[
        {"d":"M.2 .4 L80 10 55 77 Z M.2 .4 L80 10 55 77 Z","fill":"#ffffff"},
        {"d":"M-41 -23 Q-24 -32 -80 -79","stroke":"#77aadd","width":15}
    ]});
    let (edit, report) = draw(&arena, pic, &none).unwrap();
    assert!(edit.is_empty());
    assert_eq!(report["bounds"], Json::Null);
    assert_eq!(report["changed_pixels"], 0);
}
