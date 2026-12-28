use super::{Duration, Instant, Tracker};

fn string(out: &mut Vec<u8>, value: &str) {
    out.extend_from_slice(value.as_bytes());
    out.push(0);
    out.resize(out.len().next_multiple_of(4), 0);
}

fn message(address: &str, tags: &str) -> Vec<u8> {
    let mut msg = Vec::new();
    string(&mut msg, &format!("/VMC/Ext/{address}"));
    string(&mut msg, &format!(",{tags}"));
    msg
}

fn status(fields: &[i32]) -> Vec<u8> {
    let mut msg = message("OK", &"i".repeat(fields.len()));
    for i in fields {
        msg.extend(i.to_be_bytes());
    }
    msg
}

fn bone(name: &str, q: [f32; 4]) -> Vec<u8> {
    let mut msg = message("Bone/Pos", "sfffffff");
    string(&mut msg, name);
    for f in [0., 0., 0.].into_iter().chain(q) {
        msg.extend(f.to_be_bytes());
    }
    msg
}

fn weight(name: &str, value: f32) -> Vec<u8> {
    let mut msg = message("Blend/Val", "sf");
    string(&mut msg, name);
    msg.extend(value.to_be_bytes());
    msg
}

fn apply() -> Vec<u8> {
    message("Blend/Apply", "")
}

fn bundle(items: impl IntoIterator<Item = Vec<u8>>) -> Vec<u8> {
    let mut data = b"#bundle\0".to_vec();
    data.extend(1u64.to_be_bytes());
    for item in items {
        data.extend((item.len() as i32).to_be_bytes());
        data.extend(item);
    }
    data
}

fn near(measured: f32, expected: f32) {
    assert!(
        (measured - expected).abs() < 0.0001,
        "{measured} != {expected}"
    );
}

impl Tracker {
    fn values(&self, now: Instant) -> Option<[f32; 15]> {
        self.sample(now)
            .map(|sample| sample.map(Option::unwrap_or_default))
    }
}

#[test]
fn absent_tracking_survives_calibration_and_does_not_freeze_eyelids() {
    let t = Instant::now();
    let mut tracker = Tracker::default();
    tracker.ingest(&bone("Head", RIGHT), t);
    let pose = tracker.sample(t).unwrap();
    near(pose[0].unwrap(), 20.);
    assert_eq!(pose[5..7], [None, None]);
    let later = t + Duration::from_millis(402);
    tracker.ingest(
        &bundle([weight("jawOpen", 0.4), weight("Blink_L", 0.), apply()]),
        later,
    );
    let pose = tracker.sample(later + Duration::from_millis(210)).unwrap();
    assert_eq!(pose[..3], [None; 3]);
    assert_eq!(pose[5..7], [None, Some(0.)]);
    assert_eq!(pose[10], Some(0.4));
    tracker.ingest(
        &bundle([weight("blink", 0.), apply()]),
        later + Duration::from_millis(240),
    );
    let pose = tracker.sample(later + Duration::from_millis(260)).unwrap();
    assert_eq!(pose[5..7], [Some(0.), Some(0.)]);
    assert!(pose[10].is_none());
}

const FORWARD: [f32; 4] = [0., 0., 0., 1.];
const RIGHT: [f32; 4] = [0., -0.17364818, 0., 0.9848077];

#[test]
fn mixed_unity_angles_and_equivalent_quaternions_are_in_canvas_space() {
    let now = Instant::now();
    let mut tracker = Tracker::default();
    // Hamilton product of Y(-23), X(17), Z(11) in Unity local coordinates.
    let mixed = [0.1252766, -0.21015278, 0.12222277, 0.96187484];
    for q in [mixed, mixed.map(|v| -2. * v)] {
        assert!(tracker.ingest(&bone("Head", q), now));
        let p = tracker.values(now).unwrap();
        near(p[0], 23.);
        near(p[1], 17.);
        near(p[2], 11.);
        assert_eq!(p[3..], [0.; 12]);
    }
    assert!(tracker.ingest(&bone("Head", [0., 1., 0., 1.]), now));
    near(tracker.values(now).unwrap()[0], -90.);
    // Straight down with 20 degrees of yaw. The remaining axis is singular.
    assert!(tracker.ingest(&bone("Head", [1., -0.17632698, 0.17632698, 1.]), now));
    let p = tracker.values(now).unwrap();
    near(p[0], 20.);
    near(p[1], 90.);
    near(p[2], 0.);
}

#[test]
fn partial_bundles_publish_only_on_apply_and_replace_the_previous_face() {
    let now = Instant::now();
    let mut tracker = Tracker::default();
    let mut extra = message("Custom", "sb");
    string(&mut extra, "未使用");
    extra.extend(3_i32.to_be_bytes());
    extra.extend([1, 2, 3, 0]);
    assert!(tracker.ingest(
        &bundle([
            status(&[1, 3, 0, 1]),
            extra,
            bone("Head", RIGHT),
            bundle([
                bone("LeftHand", FORWARD),
                weight("Blink_R", 0.8),
                weight("A", 0.5)
            ])
        ]),
        now
    ));
    assert!(!tracker.ingest(&weight("aa", 0.65), now));
    let p = tracker.values(now).unwrap();
    near(p[0], 20.);
    assert_eq!(p[3..], [0.; 12]);
    assert!(tracker.ingest(
        &bundle([weight("Joy", 0.4), weight("lookLeft", 0.25), apply()]),
        now
    ));
    let p = tracker.values(now).unwrap();
    assert_eq!(p[3..11], [0.25, 0., 0.8, 0., 0., 0., 0.4, 0.65]);
    assert!(!tracker.ingest(&weight("blinkLeft", 0.3), now));
    assert_eq!(tracker.values(now), Some(p));
    assert!(tracker.ingest(&apply(), now));
    assert_eq!(
        tracker.values(now).unwrap()[3..11],
        [0., 0., 0., 0.3, 0., 0., 0., 0.]
    );
    assert!(!tracker.ingest(&apply(), now));
}

#[test]
fn vrm_presets_and_arkit_use_face_relative_sides_and_bounded_weights() {
    let now = Instant::now();
    let mut tracker = Tracker::default();
    for vowel in ["A", "I", "U", "E", "O", "aa", "ih", "ou", "ee", "oh"] {
        assert!(tracker.ingest(
            &bundle([
                weight("Blink", 0.4),
                weight("BLINK_L", 0.9),
                weight("LookUp", 0.75),
                weight("happy", 0.25),
                weight(vowel, 1.),
                weight(vowel, 0.5),
                apply()
            ]),
            now
        ));
        assert_eq!(
            tracker.values(now).unwrap()[3..11],
            [0., -0.75, 0.4, 0.9, 0., 0., 0.25, 0.5]
        );
    }
    assert!(tracker.ingest(
        &bundle([
            weight("eyeBlinkRight", 0.8),
            weight("Blink_R", 0.),
            weight("eyeLookInRight", 0.6),
            weight("eyeLookOut_L", 0.6),
            weight("EyeLookDownLeft", 0.3),
            weight("browOuterUpRight", 0.5),
            weight("browDownLeft", 0.25),
            weight("mouthSmileLeft", 0.9),
            weight("jawOpen", 1.5),
            weight("A", -0.1),
            apply()
        ]),
        now
    ));
    assert_eq!(
        tracker.values(now).unwrap(),
        [
            0., 0., 0., 0.6, 0.3, 0.8, 0., 0.5, -0.25, 0.9, 1., 0., 0., 0., 0.
        ]
    );
}

#[test]
fn eye_bones_fill_missing_gaze_axes_and_torso_tilt_is_bounded() {
    let now = Instant::now();
    let mut tracker = Tracker::default();
    let tilt = [0., 0., 0.17364818, 0.9848077];
    assert!(tracker.ingest(
        &bundle([
            bone("LeftEye", RIGHT),
            bone("RightEye", FORWARD),
            bone("Spine", tilt),
            bone("Chest", tilt),
            weight("LookDown", 0.5),
            apply()
        ]),
        now
    ));
    let p = tracker.values(now).unwrap();
    near(p[3], 1. / 3.);
    near(p[4], 0.5);
    near(p[11], 1.);
    assert_eq!(p[12..], [0.; 3]);
}

#[test]
fn fresh_head_never_keeps_an_old_face_or_unapplied_batch_alive() {
    let t = Instant::now();
    let later = |ms| t + Duration::from_millis(ms);
    let mut tracker = Tracker::default();
    assert!(tracker.values(t).is_none());
    tracker.ingest(&bundle([weight("blink", 1.), apply(), weight("aa", 1.)]), t);
    assert!(tracker.ingest(&bone("Head", RIGHT), later(500)));
    assert_eq!(tracker.values(later(599)).unwrap()[5], 1.);
    assert!(!tracker.ingest(&apply(), later(600)));
    assert_eq!(tracker.values(later(600)).unwrap()[3..11], [0.; 8]);
    assert!(tracker.ingest(&bundle([weight("happy", 1.), apply()]), later(900)));
    let p = tracker.values(later(1100)).unwrap();
    assert_eq!(p[0], 0.);
    assert_eq!(p[9], 1.);
    assert!(!tracker.ingest(&status(&[1, 3, 0]), later(1499)));
    assert_eq!(tracker.values(later(1500)), None);
}

#[test]
fn lost_or_unloaded_stops_pending_and_current_data_until_reenabled() {
    let t = Instant::now();
    for loss in [status(&[0]), status(&[1, 3, 0, 0])] {
        let mut tracker = Tracker::default();
        assert!(tracker.ingest(&bundle([bone("Head", RIGHT), weight("aa", 1.)]), t));
        assert!(tracker.ingest(&bundle([loss, bone("Head", RIGHT), apply()]), t));
        assert_eq!(tracker.values(t), None);
        assert!(!tracker.ingest(&bone("Head", RIGHT), t));
        assert!(!tracker.ingest(&bundle([status(&[1]), apply()]), t));
        assert!(tracker.ingest(&bone("Head", FORWARD), t));
        assert_eq!(tracker.values(t), Some([0.; 15]));
    }
}

#[test]
fn invalid_or_incomplete_datagrams_cannot_change_pending_or_published_values() {
    let t = Instant::now();
    let mut tracker = Tracker::default();
    tracker.ingest(
        &bundle([bone("Head", FORWARD), weight("blinkLeft", 0.5)]),
        t,
    );
    let before = tracker.values(t);
    let mut bad_padding = weight("A", 1.);
    let end = bad_padding.len();
    bad_padding[end - 5] = 1;
    let mut bad_name = weight("A", 1.);
    bad_name[end - 8] = 0xff;
    let mut bad_length = bundle([apply()]);
    bad_length[16..20].copy_from_slice(&i32::MAX.to_be_bytes());
    let mut bad_blob = message("Unknown", "b");
    bad_blob.extend((-1_i32).to_be_bytes());
    for invalid in [
        Vec::new(),
        vec![0; 4],
        vec![0; 7],
        bad_padding,
        bad_name,
        bad_length,
        bad_blob,
        weight("A", f32::NAN),
        bone("Head", [0.; 4]),
        bone("Head", [f32::INFINITY, 0., 0., 1.]),
        message("Blend/Val", "sf"),
    ] {
        let bad = bundle([bone("Head", RIGHT), weight("A", 1.), apply(), invalid]);
        assert!(!tracker.ingest(&bad, t));
        assert_eq!(tracker.values(t), before);
    }
    for i in 0..bone("Head", RIGHT).len() {
        assert!(!tracker.ingest(&bone("Head", RIGHT)[..i], t));
    }
    assert!(tracker.ingest(&apply(), t));
    assert_eq!(
        tracker.values(t).unwrap()[3..11],
        [0., 0., 0., 0.5, 0., 0., 0., 0.]
    );
}

#[test]
fn caps_packet_and_bundle_depth_without_rejecting_nested_valid_frames() {
    let t = Instant::now();
    let mut tracker = Tracker::default();
    let mut packet = bone("Head", RIGHT);
    for _ in 0..8 {
        packet = bundle([packet]);
    }
    assert!(!tracker.ingest(&bundle([packet.clone()]), t));
    let mut giant = message("Unknown", "b");
    giant.extend(65_500_i32.to_be_bytes());
    giant.resize(giant.len() + 65_500, 0);
    assert!(!tracker.ingest(&bundle([bone("Head", RIGHT), giant]), t));
    assert_eq!(tracker.values(t), None);
    assert!(tracker.ingest(&packet, t));
    near(tracker.values(t).unwrap()[0], 20.);
}

#[test]
fn trailing_apply_arguments_are_validated_then_ignored() {
    let mut tracker = Tracker::default();
    let t = Instant::now();
    let mut integer = message("Blend/Apply", "i");
    let mut text = message("Blend/Apply", "s");
    integer.extend(1i32.to_be_bytes());
    string(&mut text, "");
    for (weight_value, command) in [(0.75, integer), (0.25, text)] {
        assert!(!tracker.ingest(&weight("jawOpen", weight_value), t));
        assert!(!tracker.ingest(&command[..command.len() - 4], t));
        assert!(tracker.ingest(&command, t));
        assert_eq!(tracker.sample(t).unwrap()[10], Some(weight_value));
    }
}

#[test]
fn noise_cannot_hold_a_link_and_reopening_the_same_socket_releases_loss() {
    use super::Source;
    let t = Instant::now();
    let later = |ms| t + Duration::from_millis(ms);
    let a = ([127, 0, 0, 1], 30000).into();
    let b = ([127, 0, 0, 1], 30001).into();
    let mut source = Source::default();
    let mut clock = message("T", "f");
    clock.extend(0.2f32.to_be_bytes());
    source.ingest(a, &clock, t);
    source.ingest(a, &[1, 2, 3, 4], t);
    source.ingest(b, &weight("Blink_R", 1.), later(10));
    source.ingest(a, &bone("Head", RIGHT), later(20));
    source.ingest(b, &apply(), later(32));
    let pose = source.sample(later(32)).unwrap();
    assert_eq!(pose[5], Some(1.));
    assert!(pose[0].is_none());
    source.ingest(b, &clock, later(598));
    source.ingest(a, &bone("Head", RIGHT), later(650));
    let pose = source.sample(later(650)).unwrap();
    near(pose[0].unwrap(), 20.);
    assert!(pose[5].is_none());
    source.ingest(a, &status(&[0]), later(680));
    source.ingest(a, &bone("Head", RIGHT), later(681));
    assert!(source.sample(later(720)).is_none());
    source.ingest(a, &bone("Head", RIGHT), later(1500));
    near(source.sample(later(1500)).unwrap()[0].unwrap(), 20.);
    source.ingest(a, &status(&[0]), later(1520));
    source.ingest(b, &bone("Head", FORWARD), later(1540));
    assert_eq!(source.sample(later(1540)).unwrap()[0], Some(0.));
}

#[test]
fn common_vseeface_brows_mix_with_individual_arkit_weights() {
    let t = Instant::now();
    let mut tracker = Tracker::default();
    tracker.ingest(
        &bundle([
            weight("Brows up", 0.5),
            weight("browInnerUp", 0.),
            weight("BROWS_down", 0.1),
            weight("BrowDownRight", 0.3),
            apply(),
        ]),
        t,
    );
    let pose = tracker.sample(t).unwrap();
    near(pose[7].unwrap(), 0.2);
    near(pose[8].unwrap(), 0.4);
}

#[test]
fn lens_and_head_calibration_keep_unclamped_local_angles() {
    let t = Instant::now();
    let mut tracker = Tracker::default();
    tracker.ingest(&bundle([bone("Head", RIGHT), bone("Neck", RIGHT)]), t);
    near(tracker.sample(t).unwrap()[0].unwrap(), 40.);
    tracker.ingest(&bone("Neck", FORWARD), t);
    near(tracker.sample(t).unwrap()[0].unwrap(), 20.);
}
