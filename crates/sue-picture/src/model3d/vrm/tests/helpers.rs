//! A skinned helper is a real joint, including when it has no direct
//! weights. Keep the authored skeleton and solve only the declared limb.

use super::{Body, Gltf, Pose, at, avatar, figure, humanoid, import, json, ray};

type Point = [f32; 3];
type Frame = (Point, [Point; 3]);

fn scene(legacy: bool) -> Gltf {
    let mut gltf = avatar::scene(legacy);
    let data = &mut gltf.json;
    data["nodes"][19]["scale"] = json!([1.27, 0.82, 1.64]);
    // Split an existing offset into two non-collinear ones. The mapped
    // end points stay in place. Skin order is unrelated to parent order.
    let mut split = |parent: usize, child: usize, shift: [f64; 3]| {
        let nodes = data["nodes"].as_array_mut().unwrap();
        let helper = nodes.len();
        let rest = [0, 1, 2].map(|i| nodes[child]["translation"][i].as_f64().unwrap() - shift[i]);
        nodes[child]["translation"] = json!(rest);
        nodes[parent]["children"] = json!([helper]);
        nodes.push(json!({"name": "Twist", "translation": shift, "children": [child]}));
        data["skins"][0]["joints"]
            .as_array_mut()
            .unwrap()
            .push(json!(helper));
        helper
    };
    split(6, 7, [0.16, -0.03, 0.04]);
    let forearm = split(7, 8, [0.08, 0.015, -0.01]);
    split(forearm, 8, [0.11, 0.02, 0.02]);
    split(13, 14, [-0.01, -0.25, 0.03]);
    gltf
}

fn robot(legacy: bool) -> (Body, Pose) {
    let file = import(scene(legacy).to_glb(), "Robot", "vrm", &|_| None).unwrap();
    let mut body = Body::of(&file);
    body.place.position = [-2.4, 0.37, 1.55];
    body.place.turn = [-72., 34., 121.];
    body.place.scale = 1.77;
    let map = humanoid(body.rig).unwrap();
    let mut pose = Pose::of(&file);
    pose.0[map.joints[at::HIPS].unwrap()] = [11., -32., 5.];
    pose.0[map.joints[at::CHEST].unwrap()] = [13., 21., -28.];
    (body, pose)
}

fn same_frame((a, old): Frame, (b, new): Frame) {
    for (u, v) in std::iter::once((a, b)).chain(old.into_iter().zip(new)) {
        assert!(
            u.into_iter().zip(v).all(|(x, y)| (x - y).abs() < 0.0001),
            "{u:?} vs {v:?}"
        );
    }
}

#[test]
fn vrm_helpers_preserve_reach_swivel_and_pins_in_placed_frames() {
    for legacy in [false, true] {
        let (body, base) = robot(legacy);
        let map = humanoid(body.rig).unwrap();
        for slots in [at::ARMS[0], at::LEGS[0]] {
            let limb = slots.map(|i| map.joints[i].unwrap());
            let [upper, lower, end] = limb;
            assert_eq!(figure::limb_of(&body, lower), Some(limb));
            assert_eq!(figure::limb_of(&body, end), Some(limb));
            let mut example = base.clone();
            example.0[upper] = [18., -14., 30.];
            example.0[lower] = [9., -13., 55.];
            let target = figure::solve(&example, &body)[end].0;
            let bent = figure::dragged(&base, &body, end, target, false);
            let before = figure::solve(&bent, &body);
            assert!(ray(target, before[end].0).1 < 0.0001);
            for (i, turn) in bent.0.iter().enumerate() {
                if i != upper && i != lower {
                    assert_eq!(turn, &base.0[i], "unrelated joint {i}");
                }
            }
            let swivel = figure::swiveled(&bent, &body, limb, -42., false);
            let after = figure::solve(&swivel, &body);
            assert!(ray(before[lower].0, after[lower].0).1 > 0.01);
            same_frame(before[end], after[end]);

            let mut lean = bent.clone();
            lean.0[map.joints[at::HIPS].unwrap()][0] += 2.;
            let held = figure::held(&lean, &bent, &body, &[end], false);
            same_frame(before[end], figure::solve(&held, &body)[end]);
            let (moved, position) = figure::moved(&bent, &body, [0.02, -0.01, 0.01], &[end], false);
            assert!(ray(position, body.place.position).1 > 0.01);
            let mut shifted = body;
            shifted.place.position = position;
            same_frame(before[end], figure::solve(&moved, &shifted)[end]);
        }
    }
}

#[test]
fn vrm_helpers_decline_authored_twists_and_arbitrary_skips() {
    let (body, base) = robot(false);
    let map = humanoid(body.rig).unwrap();
    let arm = at::ARMS[0].map(|i| map.joints[i].unwrap());
    let [_, elbow, hand] = arm;
    let target = [0.4, -1., 0.5];
    let joints = body.joints();
    for child in [elbow, hand] {
        let helper = joints[child].parent.unwrap();
        assert_eq!(joints[helper].name, "Twist");
        let mut pose = base.clone();
        pose.0[helper] = [0., 11., -17.];
        assert_eq!(figure::reached(&pose, &body, arm, target, false), pose);
        assert_eq!(figure::swiveled(&pose, &body, arm, 50., false), pose);
        assert_eq!(
            figure::moved(&pose, &body, [0.1, 0., 0.], &[hand], false),
            (pose, body.place.position)
        );
    }
    let wrong = [map.joints[at::CHEST].unwrap(), elbow, hand];
    assert_eq!(figure::reached(&base, &body, wrong, target, false), base);
}

#[test]
fn vrm_helpers_cannot_bridge_a_missing_declared_ancestor() {
    // Hang the hand's helpers directly from the upper arm, bypassing
    // the declared elbow. This remains a tree but is not a valid arm.
    let mut file = scene(false);
    let nodes = file.json["nodes"].as_array_mut().unwrap();
    let hand = nodes[7]["children"].as_array_mut().unwrap().pop().unwrap();
    nodes[6]["children"].as_array_mut().unwrap().push(hand);
    assert!(import(file.to_glb(), "Bad arm", "vrm", &|_| None).is_err());
}
