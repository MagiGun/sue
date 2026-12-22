use super::*;
use crate::figure::{
    Body, Build, HAND_PRESETS, Kind, Side, apply, bones, gaze, hand_from_body, hand_preset,
    head_preset, human, limited, mul, preset, solve,
};

#[test]
fn legacy_menu_indices_and_their_endpoints_are_stable() {
    assert_eq!(
        &PRESETS[..FIRST_BODY],
        [
            "Stand",
            "T-pose",
            "Walk",
            "Run",
            "Sit",
            "Arms up",
            "Think",
            "Contrapposto",
            "Hands on hips",
            "Arms crossed",
            "Wave",
            "Reach forward",
            "Crouch",
            "Kneel",
            "Jump",
            "Punch",
            "Kick",
            "Sit on the floor",
            "Bow",
            "Look back",
        ]
    );
    assert_eq!(
        &HAND_PRESETS[..FIRST_HAND],
        [
            "Open hand",
            "Relaxed",
            "Fist",
            "Pointing",
            "Peace sign",
            "Thumbs up",
            "Holding",
            "Spread",
            "Flat fold",
            "OK sign",
            "Pinch",
            "Claw",
            "Rock",
            "Three",
            "Call me",
            "Finger gun",
        ]
    );
    assert_eq!(
        &HEAD_PRESETS[..FIRST_HEAD],
        [
            "Front",
            "Three-quarter",
            "Look up",
            "Look down",
            "Turn left",
            "Tilt",
            "Open mouth",
        ]
    );
    assert_eq!(preset(0).0[5], [0., 0., 12.]);
    assert_eq!(preset(19).0[3], [0., 38., 0.]);
    let hand = Body {
        kind: Kind::Hand,
        ..Body::default()
    };
    assert_eq!(hand.preset(15).0[1], [0., 0., 2.]);
    assert_eq!(head_preset(6).0[2], [26., 0., 0.]);
    assert_eq!(preset(usize::MAX), preset(0));
    assert_eq!(head_preset(usize::MAX), head_preset(0));
}

#[test]
fn appended_poses_are_distinct_storable_and_within_joint_stops() {
    for (kind, first) in [
        (Kind::Body, FIRST_BODY),
        (Kind::Hand, FIRST_HAND),
        (Kind::Head, FIRST_HEAD),
    ] {
        let body = Body {
            kind,
            ..Body::default()
        };
        let count = body.joints().len();
        let poses: Vec<_> = (0..body.presets().len()).map(|i| body.preset(i)).collect();
        for (index, pose) in poses.iter().enumerate().skip(first) {
            let name = body.presets()[index];
            assert_eq!(pose.0.len(), count);
            assert!(pose.0.iter().flatten().all(|v| v.is_finite()));
            assert_eq!(&Pose::from_text_for(&pose.to_text(), count), pose, "{name}");
            assert_eq!(&limited(pose, &body), pose, "{name}");
            assert!(!poses[..index].contains(pose), "{name}");
            if kind == Kind::Hand {
                assert_eq!(&hand_preset(index), pose);
            }
        }
    }
}

fn distance(a: [f32; 3], b: [f32; 3]) -> f32 {
    (a[0] - b[0]).hypot(a[1] - b[1]).hypot(a[2] - b[2])
}

#[test]
fn both_builds_keep_level_feet_and_the_intended_hand_silhouettes() {
    for build in Build::ALL {
        let body = Body {
            build,
            ..Body::default()
        };
        let shaped = human::shaped(&body);
        for (index, name) in PRESETS.iter().enumerate().skip(FIRST_BODY) {
            let pose = body.preset(index);
            let placed = solve(&pose, &body);
            let pos = |i: usize| placed[i].0;
            let palm = |side: usize| {
                let wrist = at::ARMS[side][2];
                let axes = mul(&placed[wrist].1, &shaped.hands[side]);
                apply(&axes, [0., 0., 1.])
            };
            for [a, b] in [[13, 16], [19, 20]] {
                assert!(
                    (pos(a)[1] - pos(b)[1]).abs() < 0.012,
                    "{build:?} {name} feet"
                );
            }
            assert!(
                pos(16)[0] < pos(0)[0] && pos(0)[0] < pos(13)[0],
                "{name} balance"
            );
            for [upper, lower, tip] in at::ARMS.into_iter().chain(at::LEGS) {
                for (a, b) in [(upper, lower), (lower, tip)] {
                    assert!(
                        (distance(pos(a), pos(b)) - distance([0.; 3], shaped.joints[b].offset))
                            .abs()
                            < 0.0001
                    );
                }
            }
            match index {
                20 => {
                    // Both open palms face up, separated from the elbows.
                    assert!(palm(0)[1] > 0.85 && palm(1)[1] > 0.85);
                    assert!(pos(7)[0] > pos(6)[0] + 0.14 && pos(10)[0] < pos(9)[0] - 0.14);
                }
                21 => {
                    // Halt. The left palm is out, the fingers reach up.
                    assert!(palm(0)[2] > 0.75);
                    assert!(pos(7)[2] > pos(5)[2] + 0.25);
                    assert!(pos(24)[1] > pos(7)[1] + 0.05);
                }
                22 => {
                    // Leave a book's width between two facing palms.
                    assert!(palm(0)[0] < -0.8 && palm(1)[0] > 0.8);
                    assert!((0.14..0.36).contains(&distance(pos(7), pos(10))));
                    assert!(pos(7)[2] > pos(2)[2] && pos(10)[2] > pos(2)[2]);
                    assert!(gaze(&pose, &body)[1] < -20.);
                }
                23 => {
                    // A visor above and in front of the eyes.
                    assert!(palm(1)[1] < -0.8);
                    let eye = pos(at::EYES[1]);
                    let brim = pos(at::FINGERS[1] + 3);
                    assert!((eye[1] - 0.02..eye[1] + 0.12).contains(&brim[1]));
                    assert!(brim[2] > eye[2] + 0.02 && brim[0] > pos(10)[0]);
                }
                24 => {
                    assert!(pos(7)[1] > pos(6)[1] && pos(10)[1] > pos(9)[1]);
                    assert!(pose.0[12][0] > 25. && pose.0[15][0] > 25.);
                    for side in [Side::Left, Side::Right] {
                        let fist = hand_from_body(&body, &pose, side);
                        assert!(fist.0[2][0] > 85.);
                    }
                }
                25 => {
                    // The bow arm is almost straight. The other elbow
                    // points back from the wrist beside the jaw.
                    assert!(pos(7)[0] - pos(5)[0] > 0.39);
                    assert!(pos(10)[0] - pos(9)[0] > 0.16);
                    assert!(distance(pos(10), pos(at::JAW)) < 0.24);
                    assert!(gaze(&pose, &body)[0] > 5.);
                }
                _ => unreachable!(),
            }
        }
    }
}

#[test]
fn finger_shapes_are_readable_on_either_hand() {
    for side in [Side::Left, Side::Right] {
        let hand = Body {
            kind: Kind::Hand,
            side,
            ..Body::default()
        };
        let tips = |i| bones(&hand.preset(i), &hand);
        let cup = tips(16);
        assert!(cup[12].1[2] > cup[3].1[2]);
        let beckon = tips(17);
        assert!(beckon[3].1[1] > beckon[6].1[1] + 0.035);
        assert!(beckon[3].1[2] > beckon[1].0[2] + 0.02);
        let promise = tips(18);
        assert!(promise[12].1[1] > promise[9].1[1] + 0.04);
        let hook = tips(19);
        for finger in [1, 4, 7, 10] {
            assert!(hook[finger + 2].1[1] < hook[finger].1[1]);
            assert!(hook[finger + 2].1[2] > hook[finger].0[2]);
        }
        let page = tips(20);
        assert!(page[3].1[1] > page[12].1[1] + 0.035);
    }
}

#[test]
fn expressive_heads_keep_gaze_paired_and_leave_face_sliders_free() {
    let head = Body {
        kind: Kind::Head,
        ..Body::default()
    };
    for i in FIRST_HEAD..HEAD_PRESETS.len() {
        let pose = head.preset(i);
        assert_eq!(pose.0[5], pose.0[6]);
        assert_eq!(pose, head.with_expression(1).preset(i));
    }
    let glance = head.preset(7);
    assert!(glance.0[0][1] > 0. && gaze(&glance, &head)[0] < -20.);
    assert!(head.preset(8).0[2][0] > 20.);
    let stare = head.preset(9);
    assert!(stare.0[0][0] + stare.0[1][0] > 20. && gaze(&stare, &head)[1] > 20.);
    assert!(head.preset(10).0[2][0] > 10.);
    let listen = head.preset(11);
    assert!(listen.0[0][2] + listen.0[1][2] > 20.);
}
