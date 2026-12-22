//! Public posing API on the same shaped joints the editor draws.
//! All measurements use world-space positions and orientations.

use sue_picture::figure::{
    Body, Build, Kind, Pose, held, limb_of, limited, limits, moved, reached, solve, swiveled,
};
use sue_picture::three::Placement;

type Point = [f32; 3];
type Frame = [Point; 3];
type Placed = (Point, Frame);

fn minus(a: Point, b: Point) -> Point {
    [0, 1, 2].map(|i| a[i] - b[i])
}
fn dot(a: Point, b: Point) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn length(v: Point) -> f32 {
    dot(v, v).sqrt()
}
fn at(start: Point, dir: Point, distance: f32) -> Point {
    [0, 1, 2].map(|i| start[i] + dir[i] * distance)
}
fn unit(v: Point) -> Point {
    v.map(|x| x / length(v))
}
fn cross(a: Point, b: Point) -> Point {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn close(a: Point, b: Point, eps: f32) {
    let error = length(minus(a, b));
    assert!(error < eps, "{a:?} vs {b:?}, error {error}");
}

fn unchanged_bones(old: &[Placed], new: &[Placed], [upper, lower, end]: [usize; 3]) {
    for (parent, child) in [(upper, lower), (lower, end)] {
        let before = length(minus(old[parent].0, old[child].0));
        let after = length(minus(new[parent].0, new[child].0));
        assert!((after - before).abs() < 2e-5, "bone {child} changed length");
    }
}

fn same_orientation(a: Frame, b: Frame) {
    for (x, y) in a.into_iter().zip(b) {
        close(x, y, 2e-4);
    }
}

fn legal(body: &Body, pose: &Pose, limb: [usize; 3]) {
    for joint in limb {
        for (angle, [lo, hi]) in pose.0[joint].into_iter().zip(limits(body, joint)) {
            assert!(
                (lo..=hi).contains(&angle),
                "joint {joint}, {angle} outside {lo}..={hi}"
            );
        }
    }
}

fn placed_body() -> Body {
    Body {
        ground: false,
        place: Placement {
            position: [0.8, 1.1, -0.3],
            turn: [41., -18., 7.],
            scale: 1.4,
        },
        ..Body::default()
    }
}

fn bend(placed: &[Placed], [upper, lower, end]: [usize; 3]) -> Point {
    let axis = unit(minus(placed[end].0, placed[upper].0));
    let elbow = minus(placed[lower].0, placed[upper].0);
    unit(minus(elbow, axis.map(|x| x * dot(elbow, axis))))
}

fn swivel_angle(before: &[Placed], after: &[Placed], limb: [usize; 3]) -> f32 {
    let axis = unit(minus(before[limb[2]].0, before[limb[0]].0));
    let old = bend(before, limb);
    let new = bend(after, limb);
    dot(axis, cross(old, new)).atan2(dot(old, new)).to_degrees()
}

#[test]
fn elbow_and_knee_swivels_are_world_space_arcs_around_fixed_endpoints() {
    let body = placed_body();
    for end in [7, 10, 13, 16] {
        let limb = limb_of(&body, end).unwrap();
        let [upper, lower, _] = limb;
        assert_eq!(limb_of(&body, lower), Some(limb));
        let mut base = body.standing();
        base.0[lower][0] = if end < 11 { -68. } else { 68. };
        base.0[end] = [6., -1., 2.];
        let before = solve(&base, &body);
        for by in [-12., 12.] {
            let result = swiveled(&base, &body, limb, by, true);
            let after = solve(&result, &body);
            close(before[upper].0, after[upper].0, 1e-5);
            close(before[end].0, after[end].0, 1e-5);
            same_orientation(before[end].1, after[end].1);
            unchanged_bones(&before, &after, limb);
            let angle = swivel_angle(&before, &after, limb);
            assert!(
                (angle - by).abs() < 0.002,
                "swivel {limb:?} asked {by}, got {angle}"
            );
            legal(&body, &result, limb);
            for joint in 0..base.0.len() {
                if joint != upper && joint != end {
                    assert_eq!(result.0[joint], base.0[joint]);
                }
            }
            assert_eq!(Pose::from_text(&result.to_text()), result);
            let reversed = swiveled(&result, &body, limb, -by, true);
            let restored = solve(&reversed, &body);
            close(restored[lower].0, before[lower].0, 2e-5);
        }
        let blocked = swiveled(&base, &body, limb, 170., true);
        legal(&body, &blocked, limb);
        close(solve(&blocked, &body)[end].0, before[end].0, 0.00005);
    }
}

#[test]
fn a_straight_arm_remembers_its_swivel_for_the_next_bend() {
    let body = placed_body();
    let pose = Pose::rest();
    for limb in [[5, 6, 7], [8, 9, 10]] {
        let [upper, _, end] = limb;
        let before = solve(&pose, &body);
        let swivel = swiveled(&pose, &body, limb, 38., false);
        let after = solve(&swivel, &body);
        close(before[end].0, after[end].0, 1e-5);
        same_orientation(before[end].1, after[end].1);
        let target = at(before[upper].0, minus(before[end].0, before[upper].0), 0.78);
        let plain = solve(&reached(&pose, &body, limb, target, false), &body);
        let set = solve(&reached(&swivel, &body, limb, target, false), &body);
        close(plain[end].0, target, 1e-5);
        close(set[end].0, target, 1e-5);
        let angle = swivel_angle(&plain, &set, limb);
        assert!((angle - 38.).abs() < 0.005, "next bend {angle}");
    }
}

#[test]
fn repeated_reach_to_full_extension_and_back_does_not_flip_the_hinge() {
    let body = placed_body();
    let mut base = body.standing();
    // A different joint can deliberately be outside the limits. Dragging
    // the wrist must not silently change the artist's face pose.
    base.0[4][1] = 89.;
    let before = solve(&base, &body);
    for limb in [[5, 6, 7], [8, 9, 10], [11, 12, 13], [14, 15, 16]] {
        let [upper, lower, end] = limb;
        let mut pose = base.clone();
        let start = before[upper].0;
        let ray = minus(before[end].0, start);
        let capacity =
            length(minus(before[lower].0, start)) + length(minus(before[end].0, before[lower].0));
        let mut previous = None;
        for fraction in [0.83, 0.98, 0.9999, 1.12, 1.6, 0.9999, 0.98, 0.83] {
            let target = at(start, ray, fraction);
            pose = reached(&pose, &body, limb, target, true);
            let after = solve(&pose, &body);
            legal(&body, &pose, limb);
            unchanged_bones(&before, &after, limb);
            assert_eq!(pose.0[4], base.0[4]);
            assert_eq!(pose.0[end], base.0[end]);
            if fraction < 1. {
                close(after[end].0, target, 0.00005);
                if fraction < 0.99 {
                    let normal = bend(&after, limb);
                    if let Some(old) = previous {
                        assert!(dot(old, normal) > 0.90, "flipped {limb:?}");
                    }
                    previous = Some(normal);
                }
            } else {
                let stretched = minus(after[end].0, start);
                assert!(dot(unit(stretched), unit(ray)) > 0.99999);
                assert!(length(stretched) >= length(ray) - 0.00005);
                assert!(length(stretched) <= capacity + 0.00005);
            }
        }
        let folded = reached(&pose, &body, limb, start, true);
        legal(&body, &folded, limb);
        assert!(folded.0[lower][0].abs() > 130.);
        unchanged_bones(&before, &solve(&folded, &body), limb);
    }
}

#[test]
fn a_pin_holds_the_palm_frame_and_the_fingers_through_a_torso_turn() {
    let body = placed_body();
    let mut pose = body.standing();
    pose.0[6] = [-80., 6., 0.];
    pose.0[7] = [12., 3., -6.];
    pose.0[21] = [35., 0., 0.];
    let mut lean = pose.clone();
    lean.0[2] = [2., 4., -1.];
    let before = solve(&pose, &body);
    let pinned = held(&lean, &pose, &body, &[7, 7, usize::MAX], true);
    let after = solve(&pinned, &body);
    close(before[7].0, after[7].0, 1e-5);
    same_orientation(before[7].1, after[7].1);
    close(before[21].0, after[21].0, 1e-5);
    assert_eq!(pinned.0[2], lean.0[2]);
    assert_eq!(pinned.0[21], pose.0[21]);
    assert_eq!(pinned, held(&lean, &pose, &body, &[7], true));
}

#[test]
fn sideways_pelvis_drags_lower_the_hips_before_the_planted_feet_can_slide() {
    for build in [Build::Male, Build::Female] {
        let body = Body {
            build,
            ground: true,
            place: Placement {
                turn: [29., 0., 0.],
                position: [0.4, 0., -0.6],
                scale: 1.2,
            },
            ..Body::default()
        };
        let base = body.standing();
        let before = solve(&base, &body);
        for shift in [
            [0.18, 0., 0.04],
            [0.08, -0.14, 0.05],
            [3., 0., 1.],
            [0., -4., 0.],
        ] {
            let (pose, position) = moved(&base, &body, shift, &[13, 16], true);
            let mut placed = body;
            placed.place.position = position;
            let after = solve(&pose, &placed);
            for limb in [[11, 12, 13], [14, 15, 16]] {
                let foot = limb[2];
                close(before[foot].0, after[foot].0, 0.0005);
                unchanged_bones(&before, &after, limb);
                legal(&body, &pose, limb);
                let sole = |frame: Frame| [0, 1, 2].map(|i| frame[i][1]);
                close(sole(before[foot].1), sole(after[foot].1), 0.011);
            }
            let actual = minus(after[0].0, before[0].0);
            if length(shift) < 0.3 {
                assert!(
                    (actual[0] - shift[0]).abs() < 0.001,
                    "moved {actual:?}, wanted {shift:?}"
                );
                assert!((actual[2] - shift[2]).abs() < 0.001);
                assert!(actual[1] < -0.002);
            } else {
                assert!(
                    length(actual) > 0.05 && length(actual) < 1.5,
                    "hip drag {actual:?}"
                );
            }
        }
    }
}

#[test]
fn shoulder_limits_accept_a_legal_half_turn_and_its_equivalent_angles() {
    let body = Body::default();
    let mut pose = Pose::rest();
    pose.0[5] = [-184., 0., 184.];
    pose.0[8] = [-184., 0., -184.];
    assert_eq!(limited(&pose, &body), pose);
    let mut wrapped = pose.clone();
    wrapped.0[5] = [176., 0., -176.];
    wrapped.0[8] = [176., 0., 176.];
    assert_eq!(limited(&wrapped, &body), pose);
}

#[test]
fn invalid_or_empty_gestures_leave_pose_data_alone() {
    let body = Body::default();
    let base = body.standing();
    assert_eq!(swiveled(&base, &body, [5, 6, 7], 0., true), base);
    assert_eq!(swiveled(&base, &body, [5, 6, 7], f32::NAN, true), base);
    assert_eq!(swiveled(&base, &body, [usize::MAX, 6, 7], 25., true), base);
    assert_eq!(
        reached(&base, &body, [5, 6, 7], [f32::INFINITY; 3], true),
        base
    );
    assert_eq!(reached(&base, &body, [5, 6, 10], [0.; 3], true), base);
    assert_eq!(
        moved(&base, &body, [0.; 3], &[7, 13], true),
        (base.clone(), body.place.position)
    );
    let hand = Body {
        kind: Kind::Hand,
        ..Body::default()
    };
    let still = hand.standing();
    assert_eq!(swiveled(&still, &hand, [5, 6, 7], 20., true), still);
}

#[test]
fn swiveling_a_crouched_knee_cannot_roll_the_sole_off_the_ground() {
    let body = Body::default();
    let (base, _) = moved(&body.standing(), &body, [0., -0.14, 0.], &[13, 16], true);
    let before = solve(&base, &body);
    for limb in [[11, 12, 13], [14, 15, 16]] {
        let end = limb[2];
        let posed = swiveled(&base, &body, limb, 150., true);
        let after = solve(&posed, &body);
        assert!(length(minus(before[limb[1]].0, after[limb[1]].0)) > 0.01);
        close(before[end].0, after[end].0, 0.0001);
        same_orientation(before[end].1, after[end].1);
        close(before[0].0, after[0].0, 0.0001);
        legal(&body, &posed, limb);
    }
}
