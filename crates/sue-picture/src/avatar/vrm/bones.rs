//! A normalized VRM 0.x T-pose in metres. The avatar faces -Z, its own left
//! is -X, and Y is up. The illustrated skull pivots at (0, height(HEAD), 0).
//! <https://github.com/vrm-c/vrm-specification/blob/master/specification/0.0/README.md#vrm-rules>

use serde_json::{Value, json};

pub(super) const HIPS: usize = 0;
pub(super) const SPINE: usize = 1;
pub(super) const CHEST: usize = 2;
pub(super) const NECK: usize = 3;
pub(super) const HEAD: usize = 4;

// VRM role, parent, absolute rest pivot. Node and skin indices both follow
// Sue's first 21 figure joints, so the clavicles come *after* their children.
// Hands pivot at the wrists. Feet pivot at the ankles, toes touch the floor.
const BONES: [(&str, Option<usize>, [f32; 3]); 21] = [
    ("hips", None, [0., 0.91, 0.]),
    ("spine", Some(HIPS), [0., 1.035, 0.]),
    ("chest", Some(SPINE), [0., 1.18, 0.]),
    ("neck", Some(CHEST), [0., 1.34, 0.]),
    ("head", Some(NECK), [0., 1.44, 0.]),
    ("leftUpperArm", Some(17), [-0.174, 1.32, 0.]),
    ("leftLowerArm", Some(5), [-0.45, 1.32, 0.]),
    ("leftHand", Some(6), [-0.69, 1.32, 0.]),
    ("rightUpperArm", Some(18), [0.174, 1.32, 0.]),
    ("rightLowerArm", Some(8), [0.45, 1.32, 0.]),
    ("rightHand", Some(9), [0.69, 1.32, 0.]),
    ("leftUpperLeg", Some(HIPS), [-0.088, 0.84, 0.]),
    ("leftLowerLeg", Some(11), [-0.088, 0.465, 0.]),
    ("leftFoot", Some(12), [-0.088, 0.072, 0.]),
    ("rightUpperLeg", Some(HIPS), [0.088, 0.84, 0.]),
    ("rightLowerLeg", Some(14), [0.088, 0.465, 0.]),
    ("rightFoot", Some(15), [0.088, 0.072, 0.]),
    ("leftShoulder", Some(CHEST), [-0.055, 1.32, 0.]),
    ("rightShoulder", Some(CHEST), [0.055, 1.32, 0.]),
    ("leftToes", Some(13), [-0.088, 0., -0.165]),
    ("rightToes", Some(16), [0.088, 0., -0.165]),
];

pub(super) const fn height(bone: usize) -> f32 {
    BONES[bone].2[1]
}

pub(super) fn nodes() -> Vec<Value> {
    let mut children = vec![Vec::new(); BONES.len()];
    for (child, (_, parent, _)) in BONES.into_iter().enumerate() {
        if let Some(parent) = parent {
            children[parent].push(child);
        }
    }
    BONES
        .into_iter()
        .zip(children)
        .map(|((name, parent, pivot), children)| {
            let origin = parent.map_or([0.; 3], |i| BONES[i].2);
            let local = [0, 1, 2].map(|i| pivot[i] - origin[i]);
            let mut node = json!({"name": name, "translation": local});
            if !children.is_empty() {
                node["children"] = json!(children);
            }
            node
        })
        .collect()
}

/// UniVRM's default human limits and retargeting parameters.
/// <https://github.com/vrm-c/UniVRM/blob/master/Packages/VRM/Runtime/Format/glTF_VRM_Humanoid.cs#L145-L186>
pub(super) fn humanoid() -> Value {
    let bones: Vec<_> = BONES
        .into_iter()
        .enumerate()
        .map(|(node, (bone, _, _))| json!({"bone": bone, "node": node, "useDefaultValues": true}))
        .collect();
    json!({
        "humanBones": bones,
        "armStretch": 0.05, "legStretch": 0.05,
        "upperArmTwist": 0.5, "lowerArmTwist": 0.5,
        "upperLegTwist": 0.5, "lowerLegTwist": 0.5,
        "feetSpacing": 0.0, "hasTranslationDoF": false,
    })
}

/// Column-major MAT4s for an identity mesh node in model space. All rest
/// transforms are translations, so the inverse subtracts the world pivot.
/// <https://registry.khronos.org/glTF/specs/2.0/glTF-2.0.html#skins>
pub(super) fn inverse_bind() -> Vec<[f32; 16]> {
    BONES.into_iter().map(|(_, _, p)| inverse(p)).collect()
}

pub(super) fn inverse([x, y, z]: [f32; 3]) -> [f32; 16] {
    [
        1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., -x, -y, -z, 1.,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roles_and_ancestry_match_sue_even_for_late_shoulders() {
        let nodes = nodes();
        let mapping = humanoid();
        let roles = mapping["humanBones"].as_array().unwrap();
        assert_eq!((nodes.len(), roles.len()), (21, 21));
        let names = "hips spine chest neck head leftUpperArm leftLowerArm leftHand \
            rightUpperArm rightLowerArm rightHand leftUpperLeg leftLowerLeg leftFoot \
            rightUpperLeg rightLowerLeg rightFoot leftShoulder rightShoulder leftToes rightToes";
        let mut parents = [None; 21];
        for (i, name) in names.split_whitespace().enumerate() {
            assert_eq!(nodes[i]["name"], name);
            assert_eq!(roles[i]["bone"], name);
            assert_eq!(roles[i]["node"], i);
            assert_eq!(roles[i]["useDefaultValues"], true);
            if let Some(children) = nodes[i].get("children") {
                let children = children.as_array().unwrap();
                assert!(!children.is_empty());
                for child in children {
                    let id = child.as_u64().unwrap() as usize;
                    assert!(parents[id].replace(i).is_none());
                }
            }
        }
        assert_eq!(parents[0], None);
        assert_eq!(
            parents[1..],
            [
                0, 1, 2, 3, 17, 5, 6, 18, 8, 9, 0, 11, 12, 0, 14, 15, 2, 2, 13, 16
            ]
            .map(Some)
        );
    }

    // Reconstruct the bind pose from exported JSON alone, walking from node 0.
    fn world() -> [[f32; 3]; 21] {
        let nodes = nodes();
        let mut points = [None; 21];
        let mut stack = vec![(0_usize, [0_f32; 3])];
        while let Some((i, parent)) = stack.pop() {
            let node = &nodes[i];
            for key in ["rotation", "scale", "matrix"] {
                assert!(node.get(key).is_none());
            }
            let local = node["translation"].as_array().unwrap();
            assert_eq!(local.len(), 3);
            let point = [0, 1, 2].map(|k| parent[k] + local[k].as_f64().unwrap() as f32);
            assert!(points[i].replace(point).is_none());
            for child in node["children"].as_array().into_iter().flatten() {
                stack.push((child.as_u64().unwrap() as usize, point));
            }
        }
        points.map(Option::unwrap)
    }

    #[test]
    fn symmetric_t_pose_faces_negative_z_with_grounded_toes() {
        let p = world();
        let body = [HIPS, SPINE, CHEST, NECK, HEAD];
        assert_eq!(body.map(height), [0.91, 1.035, 1.18, 1.34, 1.44]);
        for i in body {
            assert_eq!(p[i], [0., height(i), 0.]);
        }
        for (left, right) in [
            (5, 8),
            (6, 9),
            (7, 10),
            (11, 14),
            (12, 15),
            (13, 16),
            (17, 18),
            (19, 20),
        ] {
            let [x, y, z] = p[left];
            assert!(x < 0.);
            assert_eq!(p[right], [-x, y, z]);
        }
        for [a, b] in [[17, 5], [5, 6], [6, 7]] {
            assert!(p[a][0] > p[b][0]);
            assert_eq!(p[a][1..], p[b][1..]);
        }
        for [a, b] in [[11, 12], [12, 13]] {
            assert_eq!(p[a][0], p[b][0]);
            assert!(p[a][1] > p[b][1] && p[b][1] > 0.);
        }
        assert_eq!(p[19][1], 0.);
        assert!(p[19][2] < p[13][2]);
    }

    #[test]
    fn world_times_inverse_bind_is_identity_for_every_joint() {
        let matrices = inverse_bind();
        assert_eq!(matrices.len(), 21);
        for (pivot, matrix) in world().into_iter().zip(matrices) {
            for (i, column) in matrix.as_chunks::<4>().0.iter().enumerate() {
                let [x, y, z] = pivot.map(|p| p * column[3]);
                let result = [column[0] + x, column[1] + y, column[2] + z, column[3]];
                let mut unit = [0.; 4];
                unit[i] = 1.;
                assert_eq!(result, unit);
            }
        }
    }
}
