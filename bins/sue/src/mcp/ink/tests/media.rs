use super::*;
use sue_brush::paint::{Behaviours, wet::MixingSpace};

const PENCIL: &str = "sue.pencil.pencil";
const WASH: &str = "sue.brush.wet_wash";
const GLAZE: &str = "sue.brush.round_watercolor";

fn listed(id: &str) -> Value {
    let items = list(&json!({"query":id})).unwrap();
    assert_eq!(items["presets"][0]["id"], id);
    items["presets"][0]["medium"].clone()
}

fn brush(args: Value) -> Result<vector::LineBrush, String> {
    Style::read(&args, None)?.brush()
}

#[test]
fn ink_medium_lists_only_supported_defaults_and_preserves_brush_identity() {
    let tool = schema();
    let properties = &tool["inputSchema"]["properties"];
    assert_eq!(properties["medium"]["additionalProperties"], false);
    assert_eq!(
        properties["medium"],
        properties["strokes"]["items"]["properties"]["medium"]
    );
    assert_eq!(listed("sue.pen.g_pen"), json!({}));
    assert_eq!(listed("sue.brush.pointillism"), json!({}));
    assert_eq!(listed("sue.brush.oil_paint")["mixing"], "rgb");
    assert!(listed(GLAZE).get("mixing").is_none());
    let wet = listed(WASH);
    assert_eq!(wet["mixing"], "pigment");
    assert_eq!(wet["edge"], true);
    assert_eq!(wet["paper"].as_f64().unwrap() as f32, 0.28);
    assert_eq!(wet["pooling"].as_f64().unwrap() as f32, 0.82);
    for id in [WASH, PENCIL, GLAZE, "sue.brush.oil_paint"] {
        let native = brush(json!({"preset":id})).unwrap();
        let explicit = brush(json!({"preset":id,"medium":listed(id)})).unwrap();
        assert_eq!(native.hash(), explicit.hash());
        assert!(!explicit.resources().pictures.is_empty());
    }
}

#[test]
fn ink_medium_keeps_the_contact_and_applies_each_inherited_field() {
    let batch = json!({"medium":{"paper":0.47,"pooling":0.36,"mixing":"rgb"},"strokes":[
        {"preset":WASH,"points":[[40,23]]},
        {"preset":WASH,"medium":{"paper":0,"edge":false},"points":[[40,60]]},
        {"preset":WASH,"medium":{"mixing":"pigment"},"points":[[40,95]]}
    ]});
    let strokes = strokes(&batch, [256, 128]).unwrap();
    let first = strokes[0].style.brush().unwrap();
    let second = strokes[1].style.brush().unwrap();
    let third = strokes[2].style.brush().unwrap();
    assert_eq!(first.preset.value(param::TEXTURE_STRENGTH), Some(0.47));
    assert!(first.resources().paper.is_some());
    assert!(second.resources().paper.is_none());
    assert!(!second.resources().pictures.is_empty());
    assert_eq!(first.preset.tip, second.preset.tip);
    assert!(Behaviours::from_preset(&second.preset).watercolor.is_none());
    assert_eq!(MixingSpace::of_preset(&second.preset), MixingSpace::Classic);
    assert_eq!(MixingSpace::of_preset(&third.preset), MixingSpace::Pigment);
    assert_eq!(Behaviours::from_preset(&third.preset).pooling, 0.36);
    assert_ne!(first.hash(), third.hash());
}

#[test]
fn ink_medium_rejects_inert_and_conflicting_settings_including_late_strokes() {
    for invalid in [
        json!({}),
        json!(null),
        json!({"unknown":0}),
        json!({"paper":-0.1}),
        json!({"paper":1.01}),
        json!({"paper":false}),
        json!({"edge":1}),
        json!({"pooling":1.01}),
        json!({"edge":false,"pooling":0}),
        json!({"mixing":"spectral"}),
    ] {
        assert!(brush(json!({"preset":WASH,"medium":invalid})).is_err());
    }
    for invalid in [
        json!({"preset":"sue.pen.g_pen","medium":{"paper":0}}),
        json!({"preset":PENCIL,"medium":{"edge":false}}),
        json!({"preset":PENCIL,"medium":{"pooling":0.4}}),
        json!({"preset":GLAZE,"medium":{"mixing":"rgb"}}),
        json!({"preset":PENCIL,"medium":{"paper":1},"controls":{"texture_strength":{"input":"pressure"}}}),
    ] {
        assert!(brush(invalid).is_err());
    }
    let (arena, picture, layer) = canvas();
    let args = json!({"preset":WASH,"medium":{"mixing":"rgb"},"strokes":[
        {"points":[[30,44],[210,44]]},{"preset":GLAZE,"points":[[10,80],[190,80]]}
    ]});
    assert!(draw(&arena, picture, layer, &args).is_err());
}

fn paint(args: &Value) -> Vec<u8> {
    let (mut arena, picture, layer) = canvas();
    let before = doc::raster(&arena, layer)
        .unwrap()
        .bytes()
        .unwrap()
        .to_vec();
    let (mut edit, _, _) = draw(&arena, picture, layer, args).unwrap();
    edit.apply(&mut arena).unwrap();
    let pixels = doc::raster(&arena, layer)
        .unwrap()
        .bytes()
        .unwrap()
        .to_vec();
    edit.revert(&mut arena).unwrap();
    assert!(before == doc::raster(&arena, layer).unwrap().bytes().unwrap());
    pixels
}

#[test]
fn ink_medium_changes_real_paper_edges_pooling_and_pickup_with_a_fixed_seed() {
    let graph = |paper: f32| {
        paint(&json!({"preset":PENCIL,"medium":{"paper":paper},
        "seed":418,"speed":500,"size":22,"points":[[15,38,0.4],[120,88,0.72],[220,56,1]]}))
    };
    assert!(graph(0.) != graph(0.85));

    let glaze = |medium: Value| {
        paint(&json!({"preset":GLAZE,"medium":medium,"seed":714,
        "size":46,"color":"#285aca","points":[[24,45],[208,70]]}))
    };
    let edge = glaze(json!({"edge":true,"pooling":0}));
    assert!(edge != glaze(json!({"edge":false})));
    assert!(edge != glaze(json!({"pooling":0.85})));

    let wash = |medium: Value| {
        paint(&json!({"seed":871,"strokes":[
            {"preset":"sue.pen.g_pen","color":"#ffdd00","size":65,"points":[[110,10],[110,118]]},
            {"preset":WASH,"color":"#1746df","size":44,"medium":medium,
            "points":[[24,64],[224,64]]}
        ]}))
    };
    let pigment = wash(json!({"mixing":"pigment"}));
    let rgb = wash(json!({"mixing":"rgb"}));
    assert!(pigment == wash(listed(WASH)));
    assert!(pigment != wash(json!({"paper":0})));
    assert!(pigment != wash(json!({"edge":false})));
    assert!(pigment != wash(json!({"pooling":0})));
    assert!((54..74).any(|y| {
        let offset = (y * 256 + 110) * 4;
        pigment[offset..offset + 3] != rgb[offset..offset + 3]
    }));
}
