use super::{Binding, Form, Parameter, Part, Puppet, encode};
use serde_json::{Value, json};

mod performance;
mod session;

fn part(name: &str, offset: [f32; 2]) -> Part {
    let png = sue_io::encode_png_rgba(
        2,
        2,
        &[
            255, 127, 27, 128, 240, 91, 113, 0, 6, 8, 11, 255, 48, 90, 180, 85,
        ],
    )
    .unwrap();
    Part {
        name: name.into(),
        clip_to: None,
        opacity: 1.0,
        png,
        vertices: [[0., 0.], [4., 0.], [4., 2.], [0., 2.]]
            .map(|[x, y]| [x + offset[0], y + offset[1]])
            .to_vec(),
        uvs: vec![[0., 0.], [1., 0.], [1., 1.], [0., 1.]],
        triangles: vec![[0, 1, 2], [0, 2, 3]],
        bindings: Vec::new(),
    }
}

fn parameter(id: &str, axis: &[f32]) -> Parameter {
    Parameter {
        id: id.into(),
        name: id.replace('_', " "),
        axis: axis.to_vec(),
        default: 0.0,
    }
}

fn eye() -> Puppet {
    let mut white = part("Eye \"L\"", [1., 2.]);
    white.opacity = 0.75;
    white.bindings.push(Binding {
        parameter: 0,
        forms: vec![
            Form {
                deltas: Vec::new(),
                opacity: 1.0,
            },
            Form {
                deltas: vec![[0., 0.5], [0., 0.5], [0., -0.5], [0., -0.5]],
                opacity: 0.5,
            },
            Form {
                deltas: vec![[0., 1.], [0., 1.], [0., -1.], [0., -1.]],
                opacity: 0.0,
            },
        ],
    });
    let mut iris = part("Iris", [1.5, 2.]);
    iris.opacity = 0.5;
    iris.clip_to = Some(0);
    iris.bindings.push(Binding {
        parameter: 1,
        forms: [-1.0, 0.0, 1.0]
            .map(|x| Form {
                deltas: vec![[x, 0.]; 4],
                opacity: 1.0,
            })
            .into(),
    });
    Puppet {
        name: "瞬き\nSue".into(),
        size: [9, 7],
        parameters: vec![
            parameter("blink_l", &[0., 0.75, 1.]),
            parameter("gaze_x", &[-1., 0., 1.]),
        ],
        parts: vec![white, iris],
    }
}

// Separate byte reader. Count actual UTF-8 bytes and require every
// section to end exactly at the following header or the end of file.
fn take<'a>(data: &mut &'a [u8], n: usize) -> &'a [u8] {
    let (value, rest) = data.split_at(n);
    *data = rest;
    value
}

fn number(data: &mut &[u8]) -> usize {
    u32::from_be_bytes(take(data, 4).try_into().unwrap()) as usize
}

fn bytes<'a>(data: &mut &'a [u8]) -> &'a [u8] {
    let n = number(data);
    take(data, n)
}

fn open(mut data: &[u8]) -> (Value, Vec<Vec<u8>>, Option<Value>) {
    assert_eq!(take(&mut data, 8), b"TRNSRTS\0");
    let model: Value = serde_json::from_slice(bytes(&mut data)).unwrap();
    assert_eq!(take(&mut data, 8), b"TEX_SECT");
    let mut textures = Vec::new();
    for _ in 0..number(&mut data) {
        let size = number(&mut data);
        assert_eq!(take(&mut data, 1), &[0]);
        let png = take(&mut data, size);
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
        let tile = sue_io::decode_png(png).unwrap().tile;
        textures.push(tile.bytes().unwrap().to_vec());
    }
    let tracking = if data.is_empty() {
        None
    } else {
        assert_eq!(take(&mut data, 8), b"EXT_SECT");
        let count = number(&mut data);
        assert_eq!(bytes(&mut data), b"com.inochi2d.inochi-session.bindings");
        let rows = serde_json::from_slice(bytes(&mut data)).unwrap();
        if model["animations"].as_object().unwrap().is_empty() {
            assert_eq!(count, 1);
        } else {
            assert_eq!(count, 2);
            assert_eq!(bytes(&mut data), b"com.inochi2d.inochi-session.animations");
            let events: Value = serde_json::from_slice(bytes(&mut data)).unwrap();
            assert_eq!(
                events[0],
                json!({"name":"tracking_lost","loop":true,"triggerType":"Event","playEvent":4,"stopEvent":0,"fullStopEvent":2})
            );
            let names = events.as_array().unwrap();
            assert_eq!(names.len(), model["animations"].as_object().unwrap().len());
            for row in names {
                assert!(model["animations"][row["name"].as_str().unwrap()].is_object());
            }
        }
        Some(rows)
    };
    assert!(data.is_empty());
    (model, textures, tracking)
}

#[test]
fn tracking_loss_loops_with_a_release_and_artist_names_do_not_replace_it() {
    use super::super::{Channel, Format, Pose, Rig, Studio};
    let (a, p, _) = super::super::tests::portrait();
    let mut rig = Rig::load(&a, p).unwrap();
    let smile = Pose::default()
        .with(Channel::Smile, 1.0)
        .with(Channel::HeadYaw, -11.);
    for name in ["Hi", "tracking_lost", "expr.tracking_lost"] {
        rig.expressions.push((name.to_owned(), smile));
    }
    let mut studio = Studio::capture(&a, p, &rig).unwrap();
    let (model, _, _) = open(&studio.export(&rig, Format::Inochi, 0, false).unwrap());
    let clips = &model["animations"];
    assert_eq!(clips.as_object().unwrap().len(), 7);
    let idle = &clips["tracking_lost"];
    let start = idle["leadIn"].as_u64().unwrap();
    let end = idle["leadOut"].as_u64().unwrap();
    assert!(start > 0 && end - start == 180 && end + 1 < idle["length"].as_u64().unwrap());
    let mut blinks = 0;
    for lane in idle["lanes"].as_array().unwrap() {
        let points = lane["keyframes"].as_array().unwrap();
        let key = |frame: u64| &points.iter().find(|v| v["frame"] == frame).unwrap()["value"];
        assert_eq!(key(start), key(end));
        let id = lane["uuid"].as_u64().unwrap();
        assert!(
            model["param"]
                .as_array()
                .unwrap()
                .iter()
                .any(|p| p["uuid"] == id)
        );
        if id == u64::from(super::control_id(Channel::BlinkL as usize)) {
            blinks = points.iter().filter(|p| p["value"] == 1.0).count();
        }
    }
    assert!(blinks >= 2);
    for alias in ["Hi", "expr.tracking_lost", "expr.expr.tracking_lost"] {
        let yaw = &clips[alias]["lanes"][Channel::HeadYaw as usize];
        assert_eq!(yaw["keyframes"][1]["value"], -11.0);
    }
}

#[test]
fn model_thumbnail_is_the_neutral_pose_in_a_separate_texture_slot() {
    use super::super::{Channel, Format, Pose, Rig, Studio};
    let (a, p, _) = super::super::tests::portrait();
    let mut rig = Rig::load(&a, p).unwrap();
    rig.pose.set(Channel::BlinkL, 1.);
    rig.pose.set(Channel::MouthOpen, 1.);
    let mut studio = Studio::capture(&a, p, &rig).unwrap();
    let size = studio.fitted(256);
    let neutral = studio.render(Pose::default(), size).unwrap();
    assert_ne!(neutral, studio.render(rig.pose, size).unwrap());
    let (model, textures, _) = open(&studio.export(&rig, Format::Inochi, 0, false).unwrap());
    let last = textures.len() - 1;
    assert_eq!(model["meta"]["thumbnailId"], last);
    assert_eq!(model["nodes"]["children"].as_array().unwrap().len(), last);
    assert_eq!(textures[last], neutral);
}

#[test]
fn straight_png_becomes_premultiplied_once_and_stays_top_down() {
    let mut puppet = eye();
    puppet.parts[1].png = sue_io::encode_png_rgba(1, 1, &[1, 2, 3, 255]).unwrap();
    let original = puppet.parts[0].png.clone();
    let encoded = encode(&puppet).unwrap();
    let (model, textures, tracking) = open(&encoded);
    assert_eq!(model["meta"]["name"], puppet.name);
    assert_eq!(model["meta"]["version"], "v0.8.2");
    assert_eq!(model["meta"]["thumbnailId"], u32::MAX);
    assert_eq!(textures.len(), 2);
    assert_eq!(
        textures[0],
        [128, 63, 13, 128, 0, 0, 0, 0, 6, 8, 11, 255, 16, 30, 60, 85]
    );
    assert_eq!(textures[1], [1, 2, 3, 255]);
    assert!(tracking.is_some());
    assert_eq!(puppet.parts[0].png, original);
    assert_eq!(encode(&puppet).unwrap(), encoded);
}

#[test]
fn the_mesh_reconstructs_the_canvas_and_layer_order_at_an_odd_size() {
    let puppet = eye();
    let (model, _, _) = open(&encode(&puppet).unwrap());
    let root = &model["nodes"];
    assert_eq!(root["type"], "Node");
    let parts = root["children"].as_array().unwrap();
    assert_eq!(parts.len(), puppet.parts.len());
    assert!(parts[0]["zsort"].as_i64().unwrap() > parts[1]["zsort"].as_i64().unwrap());
    for (i, source) in puppet.parts.iter().enumerate() {
        let part = &parts[i];
        assert_eq!(part["type"], "Part");
        assert_eq!(part["name"], source.name);
        assert_eq!(part["textures"], json!([i, u32::MAX, u32::MAX]));
        let mesh = &part["mesh"];
        assert_eq!(mesh["indices"], json!([0, 1, 2, 0, 2, 3]));
        assert_eq!(mesh["uvs"], json!(source.uvs.as_flattened()));
        let vertices: Vec<f32> = serde_json::from_value(mesh["verts"].clone()).unwrap();
        let translation: [f32; 3] =
            serde_json::from_value(part["transform"]["trans"].clone()).unwrap();
        let points: Vec<_> = vertices
            .as_chunks::<2>()
            .0
            .iter()
            .map(|v| [0, 1].map(|k| v[k] + translation[k] + puppet.size[k] as f32 / 2.0))
            .collect();
        assert_eq!(points, source.vertices);
    }
}

fn channel<'a>(parameter: &'a Value, part: &Value, property: &str) -> &'a Value {
    parameter["bindings"]
        .as_array()
        .unwrap()
        .iter()
        .find(|binding| binding["node"] == part["uuid"] && binding["param_name"] == property)
        .unwrap()
}

#[test]
fn a_clipped_iris_obeys_the_moving_stencil_and_the_blink_fade() {
    let (model, _, _) = open(&encode(&eye()).unwrap());
    let nodes = &model["nodes"]["children"];
    let white = &nodes[0];
    let iris = &nodes[1];
    assert_eq!(
        iris["masks"],
        json!([{"source": white["uuid"], "mode": "Mask"}])
    );
    assert_eq!(white["opacity"], 0.75);
    assert_eq!(iris["opacity"], 0.375);
    let blink = &model["param"][0];
    assert_eq!(blink["axis_points"], json!([[0.0, 0.75, 1.0], [0]]));
    let shape = channel(blink, white, "deform");
    assert_eq!(shape["interpolate_mode"], "Linear");
    assert_eq!(shape["isSet"], json!([[true], [true], [true]]));
    assert_eq!(shape["values"][0][0], json!(vec![[0.0, 0.0]; 4]));
    assert_eq!(shape["values"][1][0][3], json!([0.0, -0.5]));
    for target in [white, iris] {
        let opacity = channel(blink, target, "opacity");
        assert_eq!(opacity["values"], json!([[1.0], [0.5], [0.0]]));
    }
    assert_eq!(blink["bindings"].as_array().unwrap().len(), 3);
    let motion = channel(&model["param"][1], iris, "deform");
    assert_eq!(motion["values"][2][0][2], json!([1.0, 0.0]));
}

#[test]
fn shared_fade_controls_emit_one_multiplicative_channel_per_part() {
    let mut puppet = eye();
    puppet.parts[1].bindings.push(Binding {
        parameter: 0,
        forms: [1.0, 0.25, 0.0]
            .map(|opacity| Form {
                deltas: Vec::new(),
                opacity,
            })
            .into(),
    });
    let (model, _, _) = open(&encode(&puppet).unwrap());
    let blink = &model["param"][0];
    let iris = &model["nodes"]["children"][1];
    assert_eq!(blink["bindings"].as_array().unwrap().len(), 3);
    let fade = channel(blink, iris, "opacity");
    assert_eq!(fade["values"], json!([[1.0], [0.125], [0.0]]));
}

#[test]
fn session_resolves_editable_bindings_by_id_instead_of_display_name() {
    let mut puppet = eye();
    puppet.parameters.extend([
        parameter("head_yaw", &[-30., -15., 0., 15., 30.]),
        parameter("head_pitch", &[-30., 0., 30.]),
        parameter("head_roll", &[-30., 0., 30.]),
        parameter("gaze_y", &[-1., 0., 1.]),
        parameter("blink_r", &[0., 1.]),
        parameter("brow_l", &[-1., 0., 1.]),
        parameter("brow_r", &[-1., 0., 1.]),
        parameter("smile", &[0., 1.]),
        parameter("mouth_open", &[0., 1.]),
        parameter("body_lean", &[-1., 0., 1.]),
        parameter("breath", &[0., 1.]),
        parameter("hair", &[-1., 0., 1.]),
        parameter("accessory", &[-1., 0., 1.]),
    ]);
    puppet.parameters[2].name = "Turn".into();
    let (model, _, rows) = open(&encode(&puppet).unwrap());
    let rows = rows.unwrap();
    let controls = model["param"].as_array().unwrap();
    assert_eq!(rows.as_array().unwrap().len(), controls.len());
    let mut ids = std::collections::BTreeSet::new();
    for item in std::iter::once(&model["nodes"])
        .chain(model["nodes"]["children"].as_array().unwrap())
        .chain(controls)
    {
        let id = item["uuid"].as_u64().unwrap();
        assert!(id > 0 && id < u64::from(u32::MAX) && ids.insert(id));
    }
    for (i, control) in controls.iter().enumerate() {
        assert_eq!(rows[i]["param"], control["uuid"]);
        assert_eq!(rows[i]["axis"], 0);
        if [1, 5, 7, 8, 9, 12].contains(&i) {
            assert_eq!(rows[i]["bindingType"], "ExpressionBinding");
            assert!(
                rows[i]["expression"]
                    .as_str()
                    .is_some_and(|s| !s.is_empty())
            );
        } else {
            assert_eq!(rows[i]["bindingType"], "RatioBinding");
            if i < 11 {
                assert_eq!(rows[i]["outRange"][0], control["min"][0]);
                assert_eq!(rows[i]["outRange"][1], control["max"][0]);
            } else {
                assert_eq!(rows[i]["sourceName"], "Head");
                assert!(rows[i]["dampenLevel"].as_u64().unwrap() > 0);
            }
        }
        assert_eq!(rows[i]["name"], control["name"]);
        assert_eq!(control["is_vec2"], false);
    }
    assert_eq!(
        controls[2]["axis_points"],
        json!([[0.0, 0.25, 0.5, 0.75, 1.0], [0]])
    );
    assert_eq!(rows[2]["name"], "Turn");
    assert_eq!(rows[2]["inRange"], json!([-30.0, 30.0]));
    for (i, rotation) in ["BoneRotYaw", "BoneRotPitch", "BoneRotRoll"]
        .into_iter()
        .enumerate()
    {
        assert_eq!(rows[i + 2]["sourceName"], "Head");
        assert_eq!(rows[i + 2]["sourceType"], rotation);
    }
    assert_eq!(rows[0]["sourceName"], "ftEyeBlinkRight");
    assert_eq!(rows[0]["inverse"], false);
    let uses = |i: usize, s: &str| rows[i]["expression"].as_str().unwrap().contains(s);
    assert!(uses(1, "ftEyeXLeft") && uses(1, "YAW('LeftGaze')"));
    assert!(uses(5, "ftEyeYRight") && uses(5, "PITCH('RightGaze')"));
    assert_eq!(rows[6]["sourceName"], "ftEyeBlinkLeft");
    assert!(uses(7, "eyebrowUpDownRight") && uses(7, "BrowDownRight"));
    assert!(uses(8, "eyebrowUpDownLeft") && uses(8, "BrowDownLeft"));
    assert!(uses(9, "MouthSmileRight") && uses(9, "mouthCornerUpDownRight"));
    assert_eq!(rows[10]["sourceName"], "ftMouthOpen");
    assert!(uses(12, "cos(time()"));
    assert_eq!(rows[13]["inverse"], true);
    assert_eq!(rows[14]["inverse"], true);
}

#[test]
fn static_art_needs_no_tracking_extension() {
    let mut puppet = eye();
    puppet.parameters.clear();
    for part in &mut puppet.parts {
        part.bindings.clear();
    }
    let (model, textures, rows) = open(&encode(&puppet).unwrap());
    assert_eq!(model["param"], json!([]));
    assert_eq!(textures.len(), 2);
    assert!(rows.is_none());
}

#[test]
fn reject_malformed_authored_data_before_creating_an_invalid_puppet() {
    fn reject(break_it: impl FnOnce(&mut Puppet)) {
        let mut puppet = eye();
        break_it(&mut puppet);
        assert!(encode(&puppet).is_err());
    }
    reject(|p| p.parts.clear());
    reject(|p| p.size[1] = 0);
    reject(|p| p.parameters[0].axis.clear());
    reject(|p| p.parameters[0].axis[1] = 1.0);
    reject(|p| p.parameters[0].axis[1] = f32::NAN);
    reject(|p| p.parameters[0].default = 1.25);
    reject(|p| p.parameters[0].id = "gaze_x".into());
    reject(|p| p.parts[0].png.truncate(7));
    reject(|p| p.parts[0].opacity = -0.25);
    reject(|p| p.parts[0].vertices[0][0] = f32::INFINITY);
    reject(|p| p.parts[0].triangles[0][0] = 4);
    reject(|p| p.parts[0].uvs.truncate(3));
    reject(|p| p.parts[0].bindings[0].parameter = usize::MAX);
    reject(|p| p.parts[0].bindings[0].forms.truncate(2));
    reject(|p| p.parts[0].bindings[0].forms[0].opacity = f32::NAN);
    reject(|p| p.parts[0].bindings[0].forms[1].deltas.truncate(2));
    reject(|p| p.parts[0].bindings[0].forms[1].deltas[0][1] = f32::NAN);
    reject(|p| p.parts[0].clip_to = Some(1));
    reject(|p| p.parts[1].clip_to = Some(usize::MAX));
    reject(|p| {
        let mut nested = part("Nested", [2.0, 3.0]);
        nested.clip_to = Some(1);
        p.parts.push(nested);
    });
}
