use super::*;

#[test]
fn partial_strength_respects_pins_and_never_drifts_from_the_original() {
    let body = Body {
        ground: false,
        ..Body::default()
    };
    let mut base = body.standing();
    base.0[6] = [-72., 0., 0.];
    let mut target = base.clone();
    target.0[2] = [2., 3., -1.];
    target.0[23] = [16., -2., -3.];
    let before = figure::solve(&base, &body);
    for i in 1..=10 {
        let amount = i as f32 / 10.;
        let pose = figure::blended_pose(&base, &body, &target, amount, &[7], true);
        let after = figure::solve(&pose, &body);
        assert_ne!(pose, base);
        for (a, b) in before[7].0.iter().zip(after[7].0) {
            assert!((a - b).abs() < 0.0002);
        }
        assert_eq!(
            pose,
            figure::blended_pose(&base, &body, &target, amount, &[7], true)
        );
    }
    for strength in [0., -1., f32::NAN] {
        assert_eq!(
            base,
            figure::blended_pose(&base, &body, &target, strength, &[], true)
        );
    }
}

#[test]
fn a_free_axis_uses_the_short_arc_and_leaves_unselected_turns_intact() {
    let body = Body::default();
    let mut base = body.standing();
    base.0[0][1] = 170.;
    base.0[3] = [151., -200., 0.];
    let mut target = base.clone();
    target.0[0][1] = -170.;
    let half = figure::blended_pose(&base, &body, &target, 0.5, &[], false);
    assert_eq!(half.0[3], base.0[3]);
    assert_eq!(half.0[0][1], 180.);
    assert_eq!(
        figure::blended_pose(&base, &body, &target, 1., &[], false),
        target
    );
}

#[test]
fn built_in_collections_offer_only_compatible_targets() {
    for kind in [Kind::Head, Kind::Hand, Kind::Body] {
        let body = Body {
            kind,
            ..Body::default()
        };
        let pose = body.standing();
        for entry in source::presets(&body, kind) {
            for (part, _) in source::parts(kind, kind) {
                let fitted =
                    figure::applied_part(&pose, &body, &entry.pose, entry.kind, part, &[], true);
                assert!(fitted.is_some(), "missing {:?} for {}", part, entry.name);
            }
        }
    }
}
