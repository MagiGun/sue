use super::super::model::{Binding, Form, Parameter};
use super::*;
use serde_json::{Value, json};

fn layer(clip_to: Option<usize>) -> Part {
    Part {
        name: "Private source layer".into(),
        clip_to,
        opacity: 0.75,
        png: sue_io::encode_png_rgba(1, 1, &[206, 101, 74, 128]).unwrap(),
        vertices: vec![[1.0, 1.0], [3.0, 1.0], [3.0, 3.0], [1.0, 3.0]],
        uvs: vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
        triangles: vec![[0, 1, 2], [0, 2, 3]],
        bindings: vec![Binding {
            parameter: 0,
            forms: vec![
                Form {
                    deltas: vec![],
                    opacity: 1.0,
                },
                Form {
                    deltas: vec![[0.125, -0.5]; 4],
                    opacity: 0.5,
                },
                Form {
                    deltas: vec![],
                    opacity: 0.0,
                },
            ],
        }],
    }
}

fn example() -> Puppet {
    Puppet {
        name: "夏 <\"Ink\"> & \n</script><script>bad()</script>".into(),
        size: [4, 4],
        parameters: vec![Parameter {
            id: "mouth_open".into(),
            name: "Mouth </SCRIPT>".into(),
            axis: vec![0.0, 0.25, 1.0],
            default: 0.0,
        }],
        parts: vec![layer(None), layer(Some(0))],
    }
}

#[test]
fn single_page_keeps_only_escaped_data_and_authenticates_the_exact_runtime() {
    let model = example();
    let page = String::from_utf8(encode(&model).unwrap()).unwrap();
    assert_eq!(page, String::from_utf8(encode(&model).unwrap()).unwrap());
    assert!(page.starts_with("<!doctype html>"));
    assert!(!page.contains(&model.parts[0].name));
    assert_eq!(page.to_ascii_lowercase().matches("</script>").count(), 2);
    let (_, rest) = page
        .split_once(r#"<script id="puppet" type="application/json">"#)
        .unwrap();
    let (block, tail) = rest.split_once("</script>").unwrap();
    assert!(!block.contains('<'));
    let data: Value = serde_json::from_str(block).unwrap();
    assert_eq!(data["name"], model.name);
    assert_eq!(data["size"], json!([4, 4]));
    assert_eq!(data["parameters"][0]["name"], model.parameters[0].name);
    assert_eq!(data["parameters"][0]["axis"], json!([0.0, 0.25, 1.0]));
    let layers = data["parts"].as_array().unwrap();
    assert_eq!(layers.len(), 2);
    assert_eq!(layers[0]["clip_to"], Value::Null);
    assert_eq!(layers[1]["clip_to"], 0);
    assert_eq!(
        layers[0]["texture"],
        format!("data:image/png;base64,{}", base64(&model.parts[0].png))
    );
    assert_eq!(
        layers[0]["triangles"],
        base64(&[0, 0, 1, 0, 2, 0, 0, 0, 2, 0, 3, 0])
    );
    let forms = &layers[1]["bindings"][0]["forms"];
    assert_eq!(forms[0]["deltas"], "");
    let expected = [0.125_f32, -0.5]
        .repeat(4)
        .into_iter()
        .flat_map(f32::to_le_bytes)
        .collect::<Vec<_>>();
    assert_eq!(forms[1]["deltas"], base64(&expected));
    assert_eq!(forms[1]["opacity"], 0.5);
    let code = tail
        .split_once("<script>")
        .unwrap()
        .1
        .split_once("</script>")
        .unwrap()
        .0;
    let hash = base64(&Sha256::digest(code.as_bytes()));
    assert!(page.contains(&format!("script-src 'sha256-{hash}'")));
    assert!(page.contains("connect-src ws://127.0.0.1:*\""));
    assert!(page.contains(r#"<button id="vtsConnect" aria-pressed="false">Connect"#));
    assert!(!block.contains("authenticationToken"));
    assert!(page.contains(r#"<aside id="tray" hidden"#));
    assert!(!page.contains("http://") && !page.contains("https://"));
}

#[test]
fn item_control_is_separate_from_connecting_and_never_embeds_a_target() {
    let page = String::from_utf8(encode(&example()).unwrap()).unwrap();
    let (inert, code) = page.split_once("<script>").unwrap();
    assert!(inert.contains(r#"<details id="vtsItem">"#));
    assert!(inert.contains(r#"<button id="itemScan" disabled>"#));
    assert!(inert.contains(r#"<button id="itemLink" aria-pressed="false" disabled>"#));
    assert!(inert.contains(r#"<option value="">Choose an item</option>"#));
    assert!(!inert.contains("instanceID"));
    assert_eq!(code.matches("new WebSocket(").count(), 1);
    assert!(code.contains("itemLink.disconnect()"));
    assert!(code.contains("includeAvailableItemFiles: false"));
    assert!(code.contains("onlyItemsWithInstanceID: item.instanceID"));
    assert!(code.contains("setAnimationPlayState: true, animationPlayState: false"));
    for action in [
        "ItemLoad",
        "ItemUnload",
        "ItemSort",
        "ItemMove",
        "InjectParameterData",
    ] {
        assert!(!code.contains(action));
    }
}

#[test]
fn artist_expressions_follow_parameter_ids_and_stay_in_the_inert_data_block() {
    use super::super::{Channel, MAX_EXPRESSIONS, Pose};
    let mut model = example();
    model.parameters.push(Parameter {
        id: "head_yaw".into(),
        name: "Turn".into(),
        axis: vec![-30.0, 0.0, 30.0],
        default: 0.0,
    });
    let named = vec![
        (
            "Smile".into(),
            Pose::default()
                .with(Channel::HeadYaw, 22.0)
                .with(Channel::MouthOpen, 0.25),
        ),
        ("</script><b>Wink</b>".into(), Pose::default()),
    ];
    let page = String::from_utf8(encode_with_expressions(&model, &named).unwrap()).unwrap();
    let block = page
        .split_once(r#"type="application/json">"#)
        .unwrap()
        .1
        .split_once("</script>")
        .unwrap()
        .0;
    assert!(!block.contains('<'));
    let data: Value = serde_json::from_str(block).unwrap();
    assert_eq!(data["expressions"][0]["values"], json!([0.25, 22]));
    assert_eq!(data["expressions"][1]["name"], named[1].0);
    let mut many = (0..MAX_EXPRESSIONS)
        .map(|i| (format!("Face {i}"), Pose::default()))
        .collect::<Vec<_>>();
    assert!(encode_with_expressions(&model, &many).is_ok());
    many.push(named[0].clone());
    assert!(encode_with_expressions(&model, &many).is_err());
    assert!(encode_with_expressions(&model, &[named[0].clone(), named[0].clone()]).is_err());
    assert!(encode_with_expressions(&model, &[(" ".into(), Pose::default())]).is_err());
}

#[test]
fn unkeyed_take_keeps_the_live_export_without_playback_controls() {
    use super::super::{Pose, Take};
    let model = example();
    let mut take = Take::default();
    take.configure(60, 360).unwrap();
    let named = [("Hello".into(), Pose::default())];
    let bytes = encode_with_take(&model, &named, &take).unwrap();
    assert_eq!(bytes, encode_with_expressions(&model, &named).unwrap());
    let page = String::from_utf8(bytes).unwrap();
    assert!(!page.contains("takePlay"));
    assert!(!page.contains(r#""take":"#));
    assert!(!page.contains("@@TAKE@@"));
}

#[test]
fn take_samples_numbered_frames_in_parameter_order_and_authenticates_the_player() {
    use super::super::{Channel, Pose, Take};
    use crate::anim::motion::Ease;
    let mut model = example();
    model.parameters.push(Parameter {
        id: "unmapped".into(),
        name: "Other".into(),
        axis: vec![0.0, 0.5, 1.0],
        default: 0.5,
    });
    model.parameters.push(Parameter {
        id: "head_yaw".into(),
        name: "Turn".into(),
        axis: vec![-30.0, 0.0, 30.0],
        default: 0.0,
    });
    let turn = Pose::default()
        .with(Channel::HeadYaw, 16.0)
        .with(Channel::MouthOpen, 0.75);
    let mut take = Take::default();
    take.configure(24, 7).unwrap();
    take.put(1, Pose::default(), Ease::Linear).unwrap();
    take.put(3, turn, Ease::Hold).unwrap();
    take.put(5, Pose::default(), Ease::Smooth).unwrap();
    let named = [("</script>@@TAKE@@".into(), turn)];
    let bytes = encode_with_take(&model, &named, &take).unwrap();
    assert_eq!(bytes, encode_with_take(&model, &named, &take).unwrap());
    let page = String::from_utf8(bytes).unwrap();
    assert!(page.contains(r#"id="takePlay""#));
    assert!(page.contains(r#"id="takeScrub""#));
    assert_eq!(page.to_ascii_lowercase().matches("</script>").count(), 2);
    let (block, tail) = page
        .split_once(r#"type="application/json">"#)
        .unwrap()
        .1
        .split_once("</script>")
        .unwrap();
    assert!(!block.contains('<'));
    let data: Value = serde_json::from_str(block).unwrap();
    assert_eq!(data["expressions"][0]["name"], named[0].0);
    assert_eq!(data["expressions"][0]["values"], json!([0.75, 0.5, 16]));
    assert_eq!(data["take"]["fps"], 24);
    let frames: Vec<[f32; 3]> = serde_json::from_value(data["take"]["frames"].clone()).unwrap();
    assert_eq!(frames.len(), 7);
    for (frame, values) in (1..=take.frames()).zip(frames) {
        let pose = take.sample(f64::from(frame));
        assert_eq!(
            values,
            [
                pose.get(Channel::MouthOpen),
                0.5,
                pose.get(Channel::HeadYaw)
            ]
        );
    }
    let code = tail
        .split_once("<script>")
        .unwrap()
        .1
        .split_once("</script>")
        .unwrap()
        .0;
    let hash = base64(&Sha256::digest(code.as_bytes()));
    assert!(page.contains(&format!("script-src 'sha256-{hash}'")));
}

#[test]
fn malformed_data_does_not_reach_the_browser() {
    let mut p = example();
    p.parameters[0].axis[1] = 1.0;
    assert!(encode(&p).is_err());
    let mut p = example();
    p.parts[0].vertices[2][0] = f32::NAN;
    assert!(encode(&p).is_err());
    let mut p = example();
    p.parts[1].bindings[0].forms[1].deltas.pop();
    assert!(encode(&p).is_err());
    let mut p = example();
    p.parts[0].triangles[0][1] = 4;
    assert!(encode(&p).is_err());
    let mut p = example();
    p.parts[0].clip_to = Some(1);
    assert!(encode(&p).is_err());
    let mut p = example();
    p.parts.push(layer(Some(1)));
    assert!(encode(&p).is_err());
    let mut p = example();
    p.parts[0].png.clear();
    assert!(encode(&p).is_err());
}

#[test]
fn texture_budget_counts_all_parts_even_with_tiny_compressed_sources() {
    let mut p = example();
    p.parts[0].png[16..20].copy_from_slice(&8192_u32.to_be_bytes());
    p.parts[0].png[20..24].copy_from_slice(&8192_u32.to_be_bytes());
    assert_eq!(png_area(&p.parts[0].png), Some(MAX_PIXELS));
    assert_eq!(encode(&p).unwrap_err(), tr!("avatar-stream-limit"));
}

#[test]
fn streaming_geometry_preserves_base64_boundaries() {
    let pairs = vec![[1.25_f32, -0.125]; 6145];
    let mut page = Page(Vec::new());
    page.pairs(&pairs).unwrap();
    let bytes: Vec<_> = pairs
        .iter()
        .flatten()
        .flat_map(|v| v.to_le_bytes())
        .collect();
    assert_eq!(page.0, base64(&bytes).as_bytes());
}
