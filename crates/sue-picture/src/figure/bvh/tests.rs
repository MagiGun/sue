use super::*;
use crate::figure::{IDENTITY, JOINTS, euler, limits, mul, solve, unit};

// Original 12.5 fps gesture. The character raises the left forearm,
// waves twice with the wrist and relaxes again.
const GESTURE: &[u8] = include_bytes!("../../../tests/fixtures/gesture.bvh");

fn one(root: &str, body: &str, motion: &str) -> Result<Sequence, Error> {
    parse(
        format!(
            "\u{feff}HIERARCHY\r\nROOT {root}{{OFFSET 0 0 0 {body}}}
        MOTION\n Frames :1 \n Frame Time:4e-2\n{motion}"
        )
        .as_bytes(),
    )
}

fn sample(clip: &Sequence, keep: bool) -> Pose {
    clip.sample(0, &Pose::rest(), &Body::default(), keep)
        .unwrap()
}

fn near(a: Point, b: Point) {
    for i in 0..3 {
        assert!((a[i] - b[i]).abs() < 0.001, "{a:?} != {b:?}");
    }
}

fn same_rotation(a: &Mat3, b: &Mat3) {
    for i in 0..3 {
        near(a[i], b[i]);
    }
}

fn ray(pose: &Pose, a: usize, b: usize) -> Point {
    let placed = solve(pose, &Body::default());
    unit([0, 1, 2].map(|i| placed[b].0[i] - placed[a].0[i])).unwrap()
}

#[test]
fn gesture_scrubs_without_history_and_preserves_the_artist_hand_setup() {
    let clip = parse(GESTURE).unwrap();
    assert_eq!(clip.frame_count(), 31);
    assert_eq!(clip.joint_count(), 21);
    assert_eq!(clip.mapped_joints(), 21);
    assert_eq!(clip.frame_time(), 0.08);
    assert_eq!(clip.fps(), 12.5);
    assert!((clip.duration() - 2.48).abs() < 1e-9);
    assert_eq!(clip.frame_at(-1.), 0);
    assert_eq!(clip.frame_at(f64::NAN), 0);
    assert_eq!(clip.frame_at(0.07999), 0);
    assert_eq!(clip.frame_at(0.08), 1);
    assert_eq!(clip.frame_at(2.48), 30);
    assert_eq!(clip.frame_at(f64::INFINITY), 30);
    assert!(Arc::ptr_eq(&clip.0, &clip.clone().0));

    let body = Body::default();
    let mut base = Pose::rest();
    base.0[21] = [123., -37., 42.];
    base.0[46] = [92., 18., 80.];
    base.0[52] = [85., 85., 85.];
    let at = |frame| clip.sample(frame, &base, &body, true).unwrap();
    let peak = at(15);
    let start = solve(&at(0), &body);
    let raised = solve(&peak, &body);
    assert!(start[7].0[1] < start[5].0[1]);
    assert!(raised[7].0[1] > raised[5].0[1]);
    assert!(raised[10].0[1] < raised[8].0[1]);
    assert!((at(11).0[7][0] - at(14).0[7][0]).abs() > 30.);
    for i in (0..clip.frame_count()).rev() {
        assert_eq!(clip.frame_at(i as f64 * clip.frame_time()), i);
        let frame = at(i);
        assert_eq!(&frame.0[21..], &base.0[21..]);
        for part in 0..21 {
            for (v, [min, max]) in frame.0[part].into_iter().zip(limits(&body, part)) {
                assert!((min..=max).contains(&v));
            }
        }
    }
    assert_eq!(peak, at(15));
    assert_eq!(at(0), at(30));
    assert_eq!(Pose::from_text(&peak.to_text()), peak);
    assert!(clip.sample(31, &base, &body, false).is_none());
    assert!(clip.sample(usize::MAX, &base, &body, true).is_none());
    for kind in [Kind::Hand, Kind::Head, Kind::Imported] {
        let other = Body {
            kind,
            ..Body::default()
        };
        assert!(clip.sample(0, &base, &other, false).is_none());
        assert!(clip.root_delta(0, &other).is_none());
    }
}

#[test]
fn every_channel_order_and_pitch_poles_use_the_actual_rotation() {
    for order in ["XYZ", "XZY", "YXZ", "YZX", "ZXY", "ZYX"] {
        let mut fields = String::from("CHANNELS 3");
        let mut expected = IDENTITY;
        for (axis, v) in order.chars().zip([33., -71., 22.]) {
            fields.push_str(&format!(" {axis}rotation"));
            let mut turn = [0.0; 3];
            turn["XYZ".find(axis).unwrap()] = v;
            expected = mul(&expected, &euler(turn));
        }
        let pose = sample(&one("Pelvis", &fields, "33 -71 22").unwrap(), false);
        same_rotation(&euler(pose.0[0]), &expected);
    }
    for y in [-90., 90.] {
        let clip = one(
            "Hips",
            "CHANNELS 3 Zrotation Yrotation Xrotation",
            &format!("34 {y} 11"),
        )
        .unwrap();
        same_rotation(&euler(sample(&clip, true).0[0]), &euler([11., y, 34.]));
    }
}

#[test]
fn t_pose_elbows_flex_forward_and_a_pose_hangs_at_the_source_angle() {
    let clip = one(
        "mixamorig:Hips",
        "
        CHANNELS 1 Yrotation
        JOINT mixamorig:LeftArm { OFFSET 20 40 0 CHANNELS 1 Zrotation
          JOINT mixamorig:LeftForeArm { OFFSET 30 0 0 CHANNELS 1 Yrotation
            JOINT mixamorig:LeftHand { OFFSET 26 0 0 CHANNELS 1 Zrotation
              JOINT mixamorig:LeftHandIndex1 { OFFSET 8 0 0 CHANNELS 1 Zrotation }
            }
          }
        }
        JOINT Rig|upper_arm.R { OFFSET -20 40 0 CHANNELS 1 Zrotation
          JOINT forearm.R { OFFSET -20 -20 0 CHANNELS 1 Yrotation
            JOINT hand.R { OFFSET -18 -18 0 CHANNELS 1 Zrotation }
          }
        }",
        "0 0 -60 10 99 0 0 0",
    )
    .unwrap();
    assert_eq!(clip.mapped_joints(), 7);
    assert_eq!(clip.joint_count(), 8);
    for keep in [false, true] {
        let pose = sample(&clip, keep);
        near(pose.0[5], [0., 0., 90.]);
        near(pose.0[6], [-60., 0., 0.]);
        near(pose.0[7], [0., 0., 10.]);
        near(pose.0[8], [0., 0., -45.]);
        near(pose.0[9], [0.; 3]);
        near(pose.0[21], [0.; 3]);
        near(ray(&pose, 5, 6), [1., 0., 0.]);
        near(ray(&pose, 6, 7), [0.5, 0., 3_f32.sqrt() / 2.]);
    }
}

#[test]
fn keeps_a_sideways_bend_instead_of_straightening_a_limited_elbow() {
    let clip = one(
        "LeftArm",
        "CHANNELS 1 Xrotation
        JOINT LeftForeArm { OFFSET 20 0 0 CHANNELS 1 Zrotation
          JOINT LeftHand { OFFSET 20 0 0 CHANNELS 1 Yrotation }
        }",
        "0 90 0",
    )
    .unwrap();
    let pose = sample(&clip, true);
    assert_eq!(pose.0[6][2], 0.);
    assert!(pose.0[6][0] < -85.);
    near(ray(&pose, 5, 6), [1., 0., 0.]);
    near(ray(&pose, 6, 7), [0., 1., 0.]);
}

#[test]
fn spine_and_helpers_contribute_once_and_other_parts_remain_exact() {
    let clip = one(
        "Root",
        "CHANNELS 1 Yrotation
        JOINT mixamorig1:Hips { OFFSET 0 90 0 CHANNELS 1 Yrotation
          JOINT Spine { OFFSET 0 10 0 CHANNELS 1 Yrotation
            JOINT Spine1 { OFFSET 0 8 0 CHANNELS 1 Yrotation
              JOINT Spine2 { OFFSET 0 9 0 CHANNELS 1 Yrotation
                JOINT Helper { OFFSET 0 5 0 CHANNELS 1 Yrotation
                  JOINT Neck { OFFSET 0 3 0 CHANNELS 1 Yrotation }
                }
              }
            }
          }
        }",
        "2 3 4 5 6 7 8",
    )
    .unwrap();
    assert_eq!(clip.mapped_joints(), 4);
    let mut base = Pose::rest();
    base.0[4] = [155., 123., 90.];
    base.0[17] = [-89., -48., 31.];
    let posed = clip.sample(0, &base, &Body::default(), true).unwrap();
    for (i, y) in [5., 4., 11., 15.].into_iter().enumerate() {
        near(posed.0[i], [0., y, 0.]);
    }
    assert_eq!(posed.0[4..], base.0[4..]);
    let old = clip
        .sample(0, &Pose(vec![[0.; 3]; 17]), &Body::default(), false)
        .unwrap();
    assert_eq!(old.0.len(), JOINTS.len());
}

#[test]
fn root_motion_is_opt_in_relative_scaled_and_turned_with_the_figure() {
    let clip = parse(GESTURE).unwrap();
    let mut body = Body::default();
    body.place.position = [3., 4., 5.];
    body.place.turn = [90., 0., 0.];
    body.place.scale = 1.6;
    let len = |v: Point| v[0].hypot(v[1]).hypot(v[2]);
    let rest = body.joints();
    let factor = (len(rest[12].offset) + len(rest[13].offset)) / 89.;
    near(clip.root_delta(0, &body).unwrap(), [0.; 3]);
    near(
        clip.root_delta(15, &body).unwrap(),
        [0., -0.6 * factor, -1.5 * factor],
    );
    assert!(clip.root_delta(31, &body).is_none());
    assert_eq!(
        clip.sample(15, &Pose::rest(), &body, false),
        clip.sample(15, &Pose::rest(), &Body::default(), false)
    );
    let single = one("Hips", "CHANNELS 2 Xposition Zrotation", "3 90").unwrap();
    assert!(single.root_delta(0, &body).is_none());
}

#[test]
fn z_up_and_reversed_left_axis_change_basis_without_mirroring() {
    let clip = one(
        "Pelvis",
        "CHANNELS 1 Zrotation
        JOINT Head { OFFSET 0 0 60 CHANNELS 1 Zrotation }
        JOINT Thigh.L { OFFSET -9 0 0 CHANNELS 1 Xrotation
          JOINT Calf.L { OFFSET 0 0 -45 CHANNELS 1 Xrotation
            JOINT Foot.L { OFFSET 0 0 -44 CHANNELS 1 Xrotation }
          }
        }
        JOINT Thigh.R { OFFSET 9 0 0 CHANNELS 1 Xrotation }",
        "30 0 0 -60 0 0",
    )
    .unwrap();
    let pose = sample(&clip, true);
    near(pose.0[0], [0., 30., 0.]);
    near(pose.0[11], [0.; 3]);
    near(pose.0[12], [60., 0., 0.]);
}

#[test]
fn shoulders_end_sites_and_non_root_position_channels() {
    let clip = one(
        "Hips",
        "CHANNELS 1 Zrotation
        JOINT LeftCollar { OFFSET 1 20 0 CHANNELS 1 Zrotation
          JOINT LeftShoulder { OFFSET 12 0 0 CHANNELS 1 Zrotation
            JOINT LeftElbow { OFFSET 20 0 0 CHANNELS 2 Yposition Xrotation
              End Site { OFFSET 20 0 0 }
            }
          }
        }",
        "0 3 -10 -20 0",
    )
    .unwrap();
    let pose = sample(&clip, false);
    near(pose.0[17], [0., 0., 3.]);
    near(pose.0[5], [0., 0., 35.]);
    near(pose.0[6], [0., 0., 45.]);
    let clip = one("Head", "CHANNELS 1 Yrotation", "100").unwrap();
    same_rotation(&euler(sample(&clip, false).0[4]), &euler([0., 100., 0.]));
    near(sample(&clip, true).0[4], [0., 50., 0.]);
}

#[test]
fn ordered_translations_and_an_in_place_pose_are_independent() {
    let data = b"HIERARCHY ROOT Hips { OFFSET 0 90 0 CHANNELS 2 Zrotation Xposition
        JOINT LHip { OFFSET 9 0 0 CHANNELS 0
          JOINT LKnee { OFFSET 0 -45 0 CHANNELS 0
            JOINT LAnkle { OFFSET 0 -44 0 CHANNELS 0 }
          }
        }
    } MOTION Frames:2 Frame Time:0.041 0 0 90 89";
    let clip = parse(data).unwrap();
    let body = Body::default();
    let joints = body.joints();
    let height: f32 = [12, 13]
        .map(|i| {
            let [x, y, z] = joints[i].offset;
            x.hypot(y).hypot(z)
        })
        .into_iter()
        .sum();
    near(clip.root_delta(1, &body).unwrap(), [0., height, 0.]);
    let pose = clip.sample(1, &Pose::rest(), &body, true).unwrap();
    near(pose.0[0], [0., 0., 90.]);
    near(pose.0[12], [0.; 3]);
}

#[test]
fn unknown_and_ambiguous_bones_never_win_by_joint_count() {
    assert_eq!(
        one(
            "Object",
            "CHANNELS 1 Xrotation JOINT Stick {OFFSET 0 1 0 CHANNELS 1 Yrotation}",
            "10 20"
        )
        .unwrap_err(),
        Error::NoBody
    );
    assert_eq!(
        one("mixamorig:LeftHandThumb1", "CHANNELS 1 Xrotation", "10").unwrap_err(),
        Error::NoBody
    );
    assert_eq!(
        one("Hips", "CHANNELS 1 Xposition", "10").unwrap_err(),
        Error::NoBody
    );
    assert_eq!(
        one(
            "LeftArm",
            "CHANNELS 1 Yrotation JOINT upper_arm.L {OFFSET 0 3 0 CHANNELS 1 Xrotation}",
            "10 20"
        )
        .unwrap_err(),
        Error::Ambiguous
    );
    assert_eq!(
        one(
            "Chest",
            "CHANNELS 1 Xrotation
        JOINT Head {OFFSET 0 1 0 CHANNELS 1 Yrotation}
        JOINT Head {OFFSET 0 1 0 CHANNELS 1 Yrotation}",
            "0 0 0"
        )
        .unwrap_err(),
        Error::Ambiguous
    );
}

#[test]
fn rejects_truncated_surplus_nonfinite_or_unknown_channels() {
    const DATA: &str = "HIERARCHY ROOT Hips{OFFSET 1 2 3 CHANNELS 2 Xrotation Yrotation}
        MOTION Frames: 2 Frame Time: 0.08\n1 2 3 4";
    for (old, new) in [
        ("HIERARCHY", ""),
        ("OFFSET 1", "OFFSET nan"),
        ("OFFSET 1", "OFFSET 9e99"),
        ("CHANNELS 2", "CHANNELS 7"),
        ("Yrotation", "Xrotation"),
        ("Yrotation", "Yscale"),
        ("Yrotation", "Árotation"),
        ("Frames: 2", "Frames: 0"),
        ("Frames: 2", "Frames: -1"),
        ("Frames: 2", "Frames: 18446744073709551616"),
        ("0.08", "0"),
        ("0.08", "-1"),
        ("0.08", "nan"),
        ("0.08", "inf"),
        ("3 4", "3"),
        ("3 4", "3 4 5"),
        ("3 4", "inf 4"),
        ("3 4", "3 NaN"),
        ("3 4", "3 1000001"),
        ("3 4", "3 4 junk"),
    ] {
        assert!(
            parse(DATA.replace(old, new).as_bytes()).is_err(),
            "{old} -> {new}"
        );
    }
    for end in 0..DATA.len() {
        assert!(parse(&DATA.as_bytes()[..end]).is_err());
    }
    assert_eq!(parse(b"\xff").unwrap_err(), Error::Encoding);
    assert!(parse(format!("// motion\n{DATA} # credits").as_bytes()).is_ok());
}

#[test]
fn hierarchy_and_allocation_limits_are_checked_before_motion_allocation() {
    let deep = "JOINT helper { OFFSET 1 0 0 CHANNELS 1 Zrotation ".repeat(49);
    let wide = "JOINT helper { OFFSET 1 0 0 CHANNELS 1 Zrotation } ".repeat(256);
    for branch in [&deep, &wide] {
        let data = format!("CHANNELS 1 Yrotation {branch}");
        assert!(matches!(one("Hips", &data, "0"), Err(Error::Limit(_))));
    }
    let prefix = "HIERARCHY ROOT Hips {OFFSET 0 0 0 CHANNELS 1 Xrotation";
    let extra = "JOINT helper {OFFSET 0 1 0 CHANNELS 3 Xrotation Yrotation Zrotation}".repeat(14);
    for (bones, frames) in [("", 100_001), (extra.as_str(), 100_000)] {
        let text = format!("{prefix} {bones}}} MOTION Frames:{frames} Frame Time:0.1 0");
        assert!(matches!(parse(text.as_bytes()), Err(Error::Limit(_))));
    }
    assert!(matches!(
        one(&"a".repeat(257), "CHANNELS 1 Zrotation", "0"),
        Err(Error::Limit(_))
    ));
    assert!(matches!(
        parse(&vec![0; MAX_BYTES + 1]),
        Err(Error::Limit(_))
    ));
}

#[test]
fn generic_root_requires_a_named_torso_and_both_hips() {
    let root = one("Root", "CHANNELS 1 Yrotation", "45");
    assert_eq!(root.unwrap_err(), Error::NoBody);
    let clip = one(
        "Root",
        "CHANNELS 1 Yrotation
        JOINT Chest { OFFSET 0 20 0 CHANNELS 1 Yrotation }
        JOINT LeftHip { OFFSET 8 0 0 CHANNELS 1 Yrotation }
        JOINT RightHip { OFFSET -8 0 0 CHANNELS 1 Yrotation }",
        "45 7 0 0",
    )
    .unwrap();
    let pose = sample(&clip, false);
    near(pose.0[0], [0., 45., 0.]);
    near(pose.0[2], [0., 7., 0.]);
    near(pose.0[11], [0.; 3]);
    near(pose.0[14], [0.; 3]);
}
