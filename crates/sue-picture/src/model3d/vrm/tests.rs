mod avatar;
mod helpers;

use serde_json::json;
use sue_core::Value;

use super::{Gltf, NAMES, at};
use crate::figure::{self, Body, Kind, Pose, PosePart, Side};
use crate::model3d::{self, MORPHS, file_of, humanoid, import, is_vrm_humanoid};

fn ray(a: [f32; 3], b: [f32; 3]) -> ([f32; 3], f32) {
    let v = [0, 1, 2].map(|i| b[i] - a[i]);
    let length = v[0].hypot(v[1]).hypot(v[2]);
    (v.map(|x| x / length), length)
}

#[test]
fn vrm_both_generations_pose_in_their_own_axes_and_preserve_origin_and_lengths() {
    for legacy in [false, true] {
        let bytes = avatar::scene(legacy).to_glb();
        let entity = import(bytes.clone(), "Robot", "VRM", &|_| panic!("no sidecar")).unwrap();
        let target = Body::of(&entity);
        assert_eq!(target.kind, Kind::Imported);
        assert!(is_vrm_humanoid(target.rig));
        assert_eq!(file_of(&entity), Some((bytes.as_slice(), "glb")));
        let map = humanoid(target.rig).unwrap();
        let joint = |slot: usize| map.joints[slot].unwrap();
        assert_eq!(joint(at::ARMS[0][1]), 0, "first skin joint is still first");
        assert_eq!(joint(at::CHEST), 17, "unweighted control appended");
        assert_eq!(target.joints()[0].name, "Control 7");
        assert_eq!(target.joints()[0].mirror, Some(joint(at::ARMS[1][1])));
        assert_eq!(
            figure::pose_part(&target, 0),
            Some(PosePart::Arm(Side::Left))
        );
        let base = Pose::of(&entity);
        let rest = figure::solve(&base, &target);
        let sign = if legacy { -1. } else { 1. };
        let mut bent = Pose::rest();
        bent.0[at::HIPS] = [0., 29., 0.];
        bent.0[at::CHEST] = [6., -9., 12.];
        bent.0[at::SHOULDERS[0]] = [0., 0., 13.];
        bent.0[at::ARMS[0][0]] = [-42., 18., 35.];
        bent.0[at::ARMS[0][1]] = [-94., 0., 0.];
        bent.0[at::ARMS[1][0]] = [30., 25., -51.];
        bent.0[at::LEGS[1][0]] = [-72., 0., 0.];
        bent.0[at::LEGS[1][1]] = [82., 0., 0.];
        for source in [Pose::rest(), bent, figure::preset(4)] {
            let moved = figure::applied_part(
                &base,
                &target,
                &source,
                Kind::Body,
                PosePart::All,
                &[],
                false,
            )
            .unwrap();
            let wanted = figure::solve(&source, &Body::default());
            let posed = figure::solve(&moved, &target);
            assert_eq!(posed[joint(at::HIPS)].0, rest[joint(at::HIPS)].0);
            for [up, low, end] in at::ARMS.into_iter().chain(at::LEGS) {
                for (a, b) in [(up, low), (low, end)] {
                    let ([x, y, z], _) = ray(wanted[a].0, wanted[b].0);
                    let (a, b) = (joint(a), joint(b));
                    let (got, length) = ray(posed[a].0, posed[b].0);
                    let dot = got[0] * sign * x + got[1] * y + got[2] * sign * z;
                    assert!(
                        dot > 0.9999,
                        "legacy={legacy} joint {a} to {b} alignment {dot}"
                    );
                    assert!((length - ray(rest[a].0, rest[b].0).1).abs() < 1e-5);
                }
            }
            let again = import(bytes.clone(), "Embedded", "glb", &|_| None)
                .unwrap()
                .with_property(figure::POSE, Value::from(moved.to_text()));
            assert_eq!(moved, Pose::of(&again));
            assert!(is_vrm_humanoid(Body::of(&again).rig));
        }
    }
}

#[test]
fn vrm_active_morph_face_turn_material_and_pins_survive_partial_transfer() {
    let plain = import(avatar::scene(false).to_glb(), "Robot", "vrm", &|_| None).unwrap();
    let active = plain
        .clone()
        .with_property(MORPHS, Value::from("Wide helmet=0.75"));
    let mut body = Body::of(&active);
    let mut original = Body::of(&plain);
    assert_ne!(body.rig, original.rig);
    body.place.position = [1.5, -0.8, 2.1];
    body.place.scale = 1.8;
    body.place.turn = [40., 10., -15.];
    original.place = body.place;
    let mut base = Pose::of(&active);
    let jaw = body
        .joints()
        .iter()
        .position(|j| j.name == "Control 18")
        .unwrap();
    base.0[jaw] = [11., 0., 0.];
    base.0[0] = [-14., 2., 12.];
    let map = humanoid(body.rig).unwrap();
    let upper = map.joints[at::ARMS[0][0]].unwrap();
    let before = figure::surface(&base, &body);
    let part = figure::applied_part(
        &base,
        &body,
        &Pose::rest(),
        Kind::Body,
        PosePart::Arm(Side::Left),
        &[0],
        false,
    )
    .unwrap();
    for (i, angle) in part.0.iter().enumerate() {
        assert_eq!(*angle != base.0[i], i == upper, "joint {i}");
    }
    let after = figure::surface(&part, &body);
    let unedited = figure::surface(&part, &original);
    assert!(after.positions != before.positions, "the left arm moved");
    assert!(
        after.positions != unedited.positions,
        "the wide helmet remains"
    );
    assert!(!after.colors.is_empty() && after.colors == before.colors);
    assert_eq!(after.textures.len(), 1);
    assert!(std::sync::Arc::ptr_eq(
        &after.textures[0],
        &before.textures[0]
    ));
    assert!(
        figure::applied_part(
            &base,
            &body,
            &Pose::rest(),
            Kind::Body,
            PosePart::Face,
            &[],
            false
        )
        .is_none()
    );
    let full = figure::applied_part(
        &base,
        &body,
        &Pose::rest(),
        Kind::Body,
        PosePart::All,
        &[],
        false,
    )
    .unwrap();
    assert_eq!(full.0[jaw], base.0[jaw]);
    assert_eq!(file_of(&plain), file_of(&active));
}

#[test]
fn vrm_sparse_expression_points_match_dense_and_bad_indices_are_rejected() {
    let mut gltf = avatar::scene(false);
    let dense = super::deltas(
        &gltf,
        &json!(2),
        gltf.json["accessors"][2]["count"].as_u64().unwrap() as usize,
    )
    .unwrap();
    let count = dense.len() / 3;
    let mut keys = Vec::new();
    let mut moves = Vec::new();
    for (i, xyz) in dense.as_chunks::<3>().0.iter().enumerate() {
        if xyz.iter().any(|&v| v != 0.0) {
            keys.extend_from_slice(&(i as u32).to_le_bytes());
            moves.extend(xyz.iter().flat_map(|x| x.to_le_bytes()));
        }
    }
    let n = keys.len() / 4;
    let start = gltf.buffers[0].len();
    let views = gltf.json["bufferViews"].as_array_mut().unwrap();
    let view = views.len();
    for bytes in [keys, moves] {
        views.push(
            json!({"buffer":0, "byteOffset":gltf.buffers[0].len(), "byteLength":bytes.len()}),
        );
        gltf.buffers[0].extend(bytes);
    }
    gltf.json["accessors"][2] = json!({"componentType":5126, "type":"VEC3", "count":count,
        "sparse":{"count":n, "indices":{"componentType":5125,"bufferView":view},
            "values":{"bufferView":view+1}}});
    assert!(super::deltas(&gltf, &json!(2), count).unwrap() == dense);
    let active = import(gltf.to_glb(), "Sparse", "vrm", &|_| None).unwrap();
    assert_eq!(
        model3d::Look::of(&active).morphs,
        vec![("Wide helmet".to_owned(), 0.)]
    );
    gltf.buffers[0][start..start + 4].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(import(gltf.to_glb(), "Broken", "vrm", &|_| None).is_err());
}

#[test]
fn vrm_refuses_malformed_trees_indices_external_images_and_unbounded_counts() {
    let reject = |bytes| assert!(import(bytes, "Bad", "vrm", &|_| panic!("no sidecar")).is_err());
    let changes: &[fn(&mut serde_json::Value)] = &[
        |v| v["extensions"]["VRMC_vrm"]["humanoid"]["humanBones"] = json!({}),
        |v| v["extensions"]["VRMC_vrm"]["humanoid"]["humanBones"]["head"]["node"] = json!(999),
        |v| v["extensions"]["VRMC_vrm"]["humanoid"]["humanBones"]["leftHand"]["node"] = json!(7),
        |v| v["extensions"]["VRMC_vrm"]["specVersion"] = json!("2.0"),
        |v| v["nodes"][8]["children"] = json!([19]),
        |v| v["nodes"][7]["children"] = json!([5, 8]),
        |v| v["nodes"][7]["translation"] = json!([0, 0, 0]),
        |v| v["images"][0]["uri"] = json!("other.png"),
        |v| v["skins"][0]["joints"][0] = json!(100_000),
        |v| v["skins"][0]["joints"] = json!([19]),
        |v| v["accessors"][0]["count"] = json!(u64::MAX),
        |v| v["accessors"][0]["byteOffset"] = json!(u64::MAX),
        |v| v["bufferViews"][0]["byteStride"] = json!(0),
    ];
    for change in changes {
        let mut gltf = avatar::scene(false);
        change(&mut gltf.json);
        reject(gltf.to_glb());
    }
    let mut gltf = avatar::scene(true);
    gltf.json["extensions"]["VRM"]["humanoid"]["humanBones"][5]["bone"] = json!("head");
    reject(gltf.to_glb());
    let mut bytes = gltf.to_glb();
    bytes[12..16].copy_from_slice(&u32::MAX.to_le_bytes());
    reject(bytes);
}

#[test]
fn vrm_does_not_relabel_other_glb_skeletons() {
    let mut gltf = avatar::scene(false);
    gltf.json["extensions"] = json!({});
    gltf.json["extensionsUsed"] = json!([]);
    let bytes = gltf.to_glb();
    assert!(import(bytes.clone(), "Plain", "vrm", &|_| None).is_err());
    let model = import(bytes, "Plain", "glb", &|_| None).unwrap();
    let plain = Body::of(&model);
    assert_eq!(plain.joints().len(), 17);
    assert!(!is_vrm_humanoid(plain.rig));
}

#[test]
#[ignore = "Writes synthetic VRM import probes only when SUE_VRM_DIR is set"]
fn write_vrm_probes() {
    use std::io::Write as _;
    let Some(folder) = std::env::var_os("SUE_VRM_DIR") else {
        return;
    };
    let path = std::path::Path::new(&folder);
    std::fs::create_dir_all(path).unwrap();
    for (name, old) in [("robot-0.vrm", true), ("robot-1.vrm", false)] {
        let bytes = avatar::scene(old).to_glb();
        import(bytes.clone(), "Robot", "vrm", &|_| None).unwrap();
        std::fs::File::create_new(path.join(name))
            .unwrap()
            .write_all(&bytes)
            .unwrap();
    }
}
