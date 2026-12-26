//! Checks against the shipped mesh itself, before projection.

use super::*;

#[test]
fn widening_a_short_body_preserves_the_selected_arm_lengths() {
    for length_slider in [-1., 0., 1.] {
        let body = Body::default().with_slider("arm_length", length_slider);
        let ratio = |joints: &[[[f32; 3]; 2]]| {
            let torso = joints[at::NECK][0][1] - joints[at::HIPS][0][1];
            at::ARMS.map(|[upper, fore, _]| {
                [upper, fore].map(|i| length(sub(joints[i][1], joints[i][0])) / torso)
            })
        };
        let (points, joints) = morphed(&body);
        let expected = ratio(&joints);
        for heads in [2., 2.5, 4., 6., 7.5] {
            let (mut points, mut joints) = (points.clone(), joints.clone());
            proportioned(&mut points, &mut joints, &asset().skin, Some(heads), 1.9);
            let actual = ratio(&joints);
            for (side, [upper, fore, hand]) in at::ARMS.into_iter().enumerate() {
                assert!(length(sub(joints[upper][1], joints[fore][0])) < 1e-6);
                assert!(length(sub(joints[fore][1], joints[hand][0])) < 1e-6);
                for (a, b) in actual[side].into_iter().zip(expected[side]) {
                    assert!(
                        (a - b).abs() < 1e-5,
                        "{length_slider} at {heads}: {a} vs {b}"
                    );
                }
            }
        }
    }
}

#[test]
fn short_figures_keep_their_elbows_at_the_waist_and_fingertips_above_the_knees() {
    for build in Build::ALL {
        for heads in [2., 3.] {
            let body = Body {
                build,
                heads,
                ..Body::default()
            };
            let figure = shaped(&body);
            for pose in [Pose::rest(), body.standing()] {
                let placed = posed(&pose, &figure, &body);
                let points = skin::skinned(&figure, &pose, &placed, 1.);
                let height = |joint: usize| placed[joint].0[1];
                for (side, [_, elbow, _]) in at::ARMS.into_iter().enumerate() {
                    let [hip, knee, _] = at::LEGS[side];
                    let thigh = height(hip) - height(knee);
                    let waist = height(at::CHEST);
                    assert!((height(elbow) - waist).abs() < 0.12 * thigh);
                    let first = at::FINGERS[side];
                    let tip = points
                        .iter()
                        .zip(&figure.skin)
                        .filter(|(_, skin)| (first..first + 15).contains(&usize::from(skin[0].0)))
                        .map(|(p, _)| p[1])
                        .fold(f32::INFINITY, f32::min);
                    let clearance = (tip - height(knee)) / thigh;
                    assert!(
                        (0.2..0.75).contains(&clearance),
                        "{build:?} {heads} heads, side {side}: {clearance}"
                    );
                }
            }
        }
    }
}

#[test]
fn two_head_figures_keep_a_full_neck_in_profile() {
    for build in Build::ALL {
        let body = Body {
            build,
            heads: 2.,
            ..Body::default()
        };
        let figure = shaped(&body);
        let neck = figure.bind[at::NECK].1;
        let shoulders = at::ARMS.map(|[upper, _, _]| figure.bind[upper].1[0]);
        let mut ring = Vec::new();
        sliced(
            &figure.rest,
            &figure.tris,
            neck,
            [0., 1., 0.],
            |t| {
                t.iter()
                    .all(|&i| follows(&figure.skin[i as usize], &[at::NECK]) > 0.03)
            },
            &mut ring,
        );
        let mut front = f32::NEG_INFINITY;
        let mut back = f32::INFINITY;
        for (a, b, t) in ring.into_iter().flatten() {
            let z = |i: u32| figure.rest[i as usize][2];
            let depth = z(a) + (z(b) - z(a)) * t;
            front = front.max(depth);
            back = back.min(depth);
        }
        let depth = (front - back) / (shoulders[0] - shoulders[1]);
        assert!((0.36..0.52).contains(&depth), "{build:?}: {depth}");
    }
}

#[test]
fn oversized_heads_clear_the_shoulders_and_keep_the_selected_ratio() {
    for build in Build::ALL {
        let plain = Body {
            build,
            ..Body::default()
        };
        let drawn = plain
            .with_slider("anime", 1.)
            .with_slider("head_length", -1.);
        for body in [plain, drawn] {
            for heads in [2., 3., 4., 5., 6., 7.5, 10.] {
                let (mut points, mut joints) = morphed(&body);
                let skin = &asset().skin;
                proportioned(&mut points, &mut joints, skin, Some(heads), 1.9);
                let top = points
                    .iter()
                    .map(|p| p[1])
                    .fold(f32::NEG_INFINITY, f32::max);
                let chin = points
                    .iter()
                    .zip(skin)
                    .filter(|(_, w)| follows(w, &HEAD_GROUP) > 0.95)
                    .map(|(p, _)| p[1])
                    .fold(f32::INFINITY, f32::min);
                let ratio = top / (top - chin);
                assert!((top - 1.9).abs() < 1e-4);
                assert!((ratio - heads).abs() < 0.05, "{build:?} {heads}: {ratio}");
                assert!(chin > joints[at::NECK][0][1], "{build:?} {heads}");
                if heads <= 3. {
                    let room = (chin - joints[at::NECK][0][1]) / top;
                    assert!(room > 0.025, "{build:?} {heads}: {room}");
                }
                assert_eq!(joints[at::NECK][1], joints[at::HEAD][0]);
                assert!(points.iter().flatten().all(|x| x.is_finite()));
            }
        }
    }
}
