use super::*;
use crate::figure::{Build, euler};
use crate::model3d;

fn degrees_of(index: usize) -> [f32; 3] {
    let angle = index as f32 + 1.;
    [angle, -angle * 0.5, angle * 0.25]
}

fn sequence(count: usize) -> Pose {
    Pose((0..count).map(degrees_of).collect())
}

fn assert_turn(a: [f32; 3], b: [f32; 3]) {
    for (x, y) in euler(a)
        .into_iter()
        .flatten()
        .zip(euler(b).into_iter().flatten())
    {
        assert!((x - y).abs() < 0.00005, "different turns {a:?} and {b:?}");
    }
}

fn assert_hand(body: &Body, pose: &Pose, side: Side, expected: &Pose) {
    let hand = hand_from_body(body, pose, side);
    for (turn, wanted) in hand.0.into_iter().zip(&expected.0).skip(1) {
        assert_turn(turn, *wanted);
    }
}

#[test]
fn regions_partition_a_real_body_including_shoulders_toes_and_face() {
    use PosePart::{Arm, Face, Hand, Head, Leg, Lower, Torso, Upper};
    use Side::{Left, Right};
    let body = Body::default();
    let base = body.standing();
    let source = sequence(JOINTS.len());
    let groups = [
        (Torso, vec![1, 2]),
        (Head, vec![3, 4, 51, 52, 53]),
        (Face, vec![51, 52, 53]),
        (Arm(Left), vec![5, 6, 17]),
        (Arm(Right), vec![8, 9, 18]),
        (Hand(Left), std::iter::once(7).chain(21..36).collect()),
        (Hand(Right), std::iter::once(10).chain(36..51).collect()),
        (Leg(Left), vec![11, 12, 13, 19]),
        (Leg(Right), vec![14, 15, 16, 20]),
        (Lower, vec![0, 11, 12, 13, 14, 15, 16, 19, 20]),
        (Upper, (1..11).chain(17..19).chain(21..54).collect()),
    ];
    for (part, indices) in groups {
        let result = applied_part(&base, &body, &source, Kind::Body, part, &[], false).unwrap();
        for joint in 0..JOINTS.len() {
            let wanted = if indices.contains(&joint) {
                source.0[joint]
            } else {
                base.0[joint]
            };
            assert_eq!(result.0[joint], wanted, "{part:?} changed joint {joint}");
            if indices.contains(&joint) && !matches!(part, Upper | Lower | Head) {
                assert_eq!(pose_part(&body, joint), Some(part));
            }
        }
        assert_eq!(Pose::from_text(&result.to_text()), result);
    }
    assert_eq!(pose_part(&body, 0), Some(Lower));
    assert_eq!(pose_part(&body, 4), Some(Head));
    assert_eq!(pose_part(&body, 54), None);
}

#[test]
fn limits_and_short_materials_cannot_reset_unselected_or_missing_channels() {
    let body = Body::default();
    let mut base = body.preset(5);
    base.0[4][1] = 130.;
    base.0[9][0] = 50.;
    let mut source = sequence(17);
    source.0[5][2] = 240.;
    source.0[6] = [43., -130., 50.];
    let result = applied_part(
        &base,
        &body,
        &source,
        Kind::Body,
        PosePart::Arm(Side::Left),
        &[],
        true,
    )
    .unwrap();
    assert_eq!(result.0[6], [0., -95., 0.]);
    assert!((-35.0..=185.).contains(&result.0[5][2]));
    for i in 0..base.0.len() {
        if ![5, 6].contains(&i) {
            assert_eq!(result.0[i], base.0[i], "{i}");
        }
    }
    // A local lock suppresses just that joint. An invalid turn is skipped.
    source.0[5] = [f32::NAN, 0., 0.];
    assert!(
        applied_part(
            &base,
            &body,
            &source,
            Kind::Body,
            PosePart::Arm(Side::Left),
            &[6],
            false
        )
        .is_none()
    );
}

#[test]
fn a_hand_material_on_an_arm_preserves_the_wrist_and_an_opposite_grip() {
    let body = Body {
        build: Build::Female,
        ..Body::default()
    };
    let mut base = body.preset(6);
    base.0[10] = [21., 9., -19.];
    let mut hand = Body {
        kind: Kind::Hand,
        ..Body::default()
    }
    .preset(2);
    hand.0[0] = [30., 20., 10.];
    let result = applied_part(
        &base,
        &body,
        &hand,
        Kind::Hand,
        PosePart::Arm(Side::Right),
        &[],
        false,
    )
    .unwrap();
    for i in 0..base.0.len() {
        if !(36..51).contains(&i) {
            assert_eq!(result.0[i], base.0[i], "{i}");
        }
    }
    assert_hand(&body, &result, Side::Right, &hand);
    let both = applied_part(&base, &body, &hand, Kind::Hand, PosePart::All, &[], false).unwrap();
    for side in [Side::Left, Side::Right] {
        assert_hand(&body, &both, side, &hand);
    }
    let standalone = Body {
        kind: Kind::Hand,
        side: Side::Right,
        ..Body::default()
    };
    let mut current = standalone.standing();
    current.0[0] = [51., 2., -34.];
    let back = applied_part_from(
        &current,
        &standalone,
        &result,
        &body,
        PosePart::All,
        &[],
        false,
    )
    .unwrap();
    assert_eq!(back.0[0], current.0[0]);
    for i in 1..HAND.len() {
        assert_turn(back.0[i], hand.0[i]);
    }
    assert_eq!(pose_part(&standalone, 9), Some(PosePart::Hand(Side::Right)));
    assert!(
        mirrored_parts(
            &current,
            &standalone,
            None,
            MirrorParts::default(),
            &[],
            false
        )
        .is_none()
    );
}

#[test]
fn head_and_body_agree_on_neck_skull_jaw_and_eyes_without_replacing_the_face() {
    let body = Body::default();
    let head = Body {
        kind: Kind::Head,
        ..body
    };
    let source = sequence(9);
    let base = body.preset(19);
    let result = applied_part(
        &base,
        &body,
        &source,
        Kind::Head,
        PosePart::Face,
        &[],
        false,
    )
    .unwrap();
    for i in 0..51 {
        assert_eq!(result.0[i], base.0[i]);
    }
    assert_eq!(result.0[51], source.0[2]);
    assert_eq!(result.0[52], source.0[5]);
    assert_eq!(result.0[53], source.0[6]);
    let all = applied_part(
        &base,
        &body,
        &source,
        Kind::Head,
        PosePart::Head,
        &[],
        false,
    )
    .unwrap();
    assert_eq!(all.0[3], source.0[0]);
    assert_eq!(all.0[4], source.0[1]);
    let recovered =
        applied_part(&source, &head, &all, Kind::Body, PosePart::Head, &[], false).unwrap();
    assert_eq!(recovered, source);
    assert_eq!(pose_part(&head, 1), Some(PosePart::Head));
    assert_eq!(pose_part(&head, 6), Some(PosePart::Face));
    assert!(
        applied_part(
            &base,
            &body,
            &source,
            Kind::Head,
            PosePart::Leg(Side::Left),
            &[],
            false
        )
        .is_none()
    );
}

#[test]
fn one_way_mirror_keeps_the_source_and_exchange_reads_both_original_sides() {
    let body = Body::default();
    assert_eq!(
        mirrored_parts(
            &Pose::rest(),
            &body,
            None,
            MirrorParts::default(),
            &[],
            false
        ),
        Some(Pose::rest())
    );
    let mut base = body.preset(3);
    base.0[17] = [8., 3., 12.];
    base.0[18] = [-3., 4., 5.];
    base.0[7] = [12., 5., 7.];
    base.0[10] = [-21., 16., 14.];
    base.0[19] = [21., 0., 0.];
    base.0[20] = [-9., 0., 0.];
    base.0[52] = [12., 9., 0.];
    let model = Body {
        kind: Kind::Hand,
        ..body
    };
    let left = model.preset(2);
    let right = model.preset(4);
    hand_onto_body(&body, &mut base, Side::Left, &left);
    hand_onto_body(&body, &mut base, Side::Right, &right);
    let arms = MirrorParts {
        arms: true,
        hands: false,
        legs: false,
    };
    let right_to_left = mirrored_parts(&base, &body, Some(Side::Right), arms, &[], false).unwrap();
    for i in 0..base.0.len() {
        if ![5, 6, 17].contains(&i) {
            assert_eq!(right_to_left.0[i], base.0[i]);
        }
    }
    assert_eq!(right_to_left.0[17], [-3., -4., -5.]);
    let hands = MirrorParts {
        hands: true,
        arms: false,
        legs: false,
    };
    let left_to_right = mirrored_parts(&base, &body, Some(Side::Left), hands, &[], false).unwrap();
    assert_eq!(left_to_right.0[7], base.0[7]);
    assert_eq!(left_to_right.0[10], [12., -5., -7.]);
    assert_hand(&body, &left_to_right, Side::Right, &left);
    assert_eq!(left_to_right.0[8], base.0[8]);
    let swapped = mirrored_parts(&base, &body, None, MirrorParts::default(), &[], false).unwrap();
    assert_eq!(swapped.0[19], base.0[20]);
    assert_eq!(swapped.0[20], base.0[19]);
    assert_eq!(swapped.0[10], [12., -5., -7.]);
    assert_eq!(swapped.0[7], [-21., -16., -14.]);
    assert_hand(&body, &swapped, Side::Left, &right);
    assert_hand(&body, &swapped, Side::Right, &left);
    for i in [0, 1, 2, 3, 4, 51, 52, 53] {
        assert_eq!(swapped.0[i], base.0[i]);
    }
    let back = mirrored_parts(&swapped, &body, None, MirrorParts::default(), &[], false).unwrap();
    for i in 0..base.0.len() {
        assert_turn(back.0[i], base.0[i]);
    }
}

fn held_still(before: &Pose, after: &Pose, body: &Body, index: usize) {
    let old = solve(before, body)[index];
    let new = solve(after, body)[index];
    for (a, b) in old.0.into_iter().zip(new.0) {
        assert!((a - b).abs() < 0.0002, "pin {index} drifted");
    }
    for (a, b) in old.1.into_iter().flatten().zip(new.1.into_iter().flatten()) {
        assert!((a - b).abs() < 0.002, "pin {index} turned");
    }
}

#[test]
fn pins_counter_rotate_a_reachable_grip_and_block_only_conflicting_ancestors() {
    let body = Body {
        ground: false,
        ..Body::default()
    };
    let mut base = body.standing();
    base.0[6] = [-72., 0., 0.];
    let mut source = base.clone();
    source.0[2] = [2., 3., -1.];
    let lean = applied_part(
        &base,
        &body,
        &source,
        Kind::Body,
        PosePart::Torso,
        &[7, 7, usize::MAX],
        true,
    )
    .unwrap();
    assert_eq!(lean.0[2], source.0[2]);
    held_still(&base, &lean, &body, 7);
    held_still(&base, &lean, &body, 21);
    let straight = Pose::rest();
    let mut lifted = straight.clone();
    lifted.0[17] = [0., 0., 40.];
    lifted.0[9] = [-65., 0., 0.];
    lifted.0[51] = [12., 0., 0.];
    let safe = applied_part(
        &straight,
        &body,
        &lifted,
        Kind::Body,
        PosePart::Upper,
        &[7],
        true,
    )
    .unwrap();
    held_still(&straight, &safe, &body, 7);
    assert_eq!(safe.0[9], lifted.0[9]);
    assert_eq!(safe.0[51], lifted.0[51]);
    let mut gesture = base.clone();
    gesture.0[10] = [40., -17., 12.];
    let hands = MirrorParts {
        arms: false,
        hands: true,
        legs: false,
    };
    let pinned = mirrored_parts(&gesture, &body, Some(Side::Right), hands, &[7], false).unwrap();
    held_still(&gesture, &pinned, &body, 7);
}

#[test]
fn transfers_between_body_builds_use_their_own_finger_frames() {
    let from = Body::default();
    let to = Body {
        build: Build::Female,
        ..from
    }
    .with_slider("arm_length", 0.35);
    let mut pose = from.standing();
    let hand = Body {
        kind: Kind::Hand,
        ..from
    }
    .preset(5);
    hand_onto_body(&from, &mut pose, Side::Right, &hand);
    pose.0[10] = [11., 12., -15.];
    let base = to.preset(5);
    let result = applied_part_from(
        &base,
        &to,
        &pose,
        &from,
        PosePart::Hand(Side::Right),
        &[],
        false,
    )
    .unwrap();
    assert_eq!(result.0[10], pose.0[10]);
    assert_eq!(result.0[8], base.0[8]);
    assert_hand(&to, &result, Side::Right, &hand);
}

/// A real imported skeleton with no file I/O. Keep the model alive
/// beside the Body so the source bytes survive the whole test.
fn imported(names: &[&str]) -> (sue_core::Entity, Body) {
    let bytes = model3d::sample::many_bones_gltf(names.len());
    let mut file: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    for (i, &name) in names.iter().enumerate() {
        file["nodes"][i + 1]["name"] = name.into();
    }
    let model =
        model3d::import(serde_json::to_vec(&file).unwrap(), "Rig", "gltf", &|_| None).unwrap();
    let body = Body::of(&model);
    assert_eq!(body.kind, Kind::Imported);
    assert_eq!(body.joints().len(), names.len());
    (model, body)
}

#[test]
fn nine_imported_joints_are_not_mistaken_for_the_nine_bones_of_a_head() {
    let (_model, body) = imported(&[
        "mixamorig:RightForeArm",
        "Tail",
        "upper_arm.L",
        "hand.L",
        "mixamorig:LeftForeArm",
        "mixamorig:RightArm",
        "hand.R",
        "RightHandIndex1",
        "L_index_01",
    ]);
    let mut base = sequence(9);
    assert_eq!(pose_part(&body, 0), Some(PosePart::Arm(Side::Right)));
    assert_eq!(pose_part(&body, 8), Some(PosePart::Hand(Side::Left)));
    assert_eq!(pose_part(&body, 1), None);
    let mirror = mirrored_parts(
        &base,
        &body,
        Some(Side::Left),
        MirrorParts::default(),
        &[],
        false,
    )
    .unwrap();
    for (a, b) in [(4, 0), (2, 5), (3, 6), (8, 7)] {
        let [x, y, z] = base.0[a];
        assert_eq!(mirror.0[b], [x, -y, -z]);
        assert_eq!(mirror.0[a], base.0[a]);
    }
    assert_eq!(mirror.0[1], base.0[1]);
    let source = sequence(54);
    let left = applied_part(
        &base,
        &body,
        &source,
        Kind::Body,
        PosePart::Arm(Side::Left),
        &[],
        false,
    )
    .unwrap();
    base.0[2] = source.0[5];
    base.0[4] = source.0[6];
    assert_eq!(left, base);
    let right = applied_part_from(
        &Pose::rest(),
        &Body::default(),
        &mirror,
        &body,
        PosePart::Arm(Side::Right),
        &[],
        false,
    )
    .unwrap();
    assert_eq!(right.0[8], mirror.0[5]);
    assert_eq!(right.0[9], mirror.0[0]);
    assert_eq!(right.0[10], [0.; 3]);
    assert!(
        applied_part(
            &base,
            &body,
            &mirror,
            Kind::Imported,
            PosePart::All,
            &[],
            false
        )
        .is_none()
    );
    assert_eq!(
        applied_part_from(&base, &body, &mirror, &body, PosePart::All, &[], false),
        Some(mirror)
    );
}

#[test]
fn imported_rigs_require_unique_pairs_and_never_guess_unfamiliar_slots_by_index() {
    let (_m1, from) = imported(&[
        "LeftArm",
        "upper_arm.L",
        "RightArm",
        "Tail",
        "Spare",
        "Spare",
    ]);
    let (_m2, to) = imported(&[
        "Tail",
        "Spare",
        "LeftArm",
        "upper_arm.R",
        "Foot.L",
        "Bright light",
    ]);
    let source = sequence(6);
    let base = to.standing();
    assert!(mirrored_parts(&source, &from, None, MirrorParts::default(), &[], false).is_none());
    let matched = applied_part_from(&base, &to, &source, &from, PosePart::All, &[], false).unwrap();
    assert_eq!(matched.0[0], source.0[3]);
    assert_eq!(matched.0[1], base.0[1], "ambiguous accessory name");
    assert_eq!(matched.0[2], base.0[2], "two possible left arms");
    assert_eq!(matched.0[3], source.0[2]);
    assert_eq!(matched.0[4], base.0[4]);
    assert_eq!(pose_part(&to, 5), None);
    assert!(
        applied_part_from(
            &base,
            &to,
            &source,
            &from,
            PosePart::Arm(Side::Left),
            &[],
            false
        )
        .is_none()
    );
    assert!(
        applied_part(
            &base,
            &to,
            &sequence(16),
            Kind::Hand,
            PosePart::Hand(Side::Left),
            &[],
            false
        )
        .is_none()
    );
    let unknown = Body {
        kind: Kind::Imported,
        ..Body::default()
    };
    assert!(
        applied_part(
            &base,
            &unknown,
            &sequence(54),
            Kind::Body,
            PosePart::Torso,
            &[],
            true
        )
        .is_none()
    );
}

#[test]
fn every_official_joint_name_round_trips_through_the_import_map() {
    for (index, joint) in JOINTS.iter().enumerate() {
        assert_eq!(slots::named(joint.name), Some(index), "{}", joint.name);
    }
    for (slot, joint) in HEAD.into_iter().zip(crate::figure::HEAD_JOINTS) {
        assert_eq!(slots::named(joint.name), Some(slot), "{}", joint.name);
    }
    assert_eq!(slots::named("bright light"), None);
    assert_eq!(slots::named("RightHandProp"), None);
    assert_eq!(slots::named("LeftHandIndex10"), None);
    assert_eq!(slots::named(&"R".repeat(500)), None);
}
