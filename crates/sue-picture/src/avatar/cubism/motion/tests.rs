use super::encode;
use crate::anim::motion::Ease;
use crate::avatar::{Channel::*, Pose, Rig, Take};
use serde_json::Value;
use std::collections::BTreeMap;

fn rig() -> Rig {
    Rig {
        parts: Vec::new(),
        sort: false,
        head: None,
        pose: Pose::default(),
        expressions: Vec::new(),
        take: Take::default(),
    }
}

type Files = BTreeMap<String, Vec<u8>>;

fn unpack(rig: &Rig) -> Files {
    let entries = sue_io::zip::read_zip(&encode(rig).unwrap()).unwrap();
    let count = entries.len();
    let files: Files = entries.into_iter().collect();
    assert_eq!(files.len(), count);
    assert_eq!(count, rig.expressions.len().max(1) + 3);
    files
}

fn parse(files: &Files, name: &str) -> Value {
    serde_json::from_slice(&files[name]).unwrap()
}

fn near(actual: f64, expected: f64) {
    assert!((actual - expected).abs() < 3e-6, "{actual} != {expected}");
}

// Decode the actual flat arrays independently. Recount every point,
// including Bezier handles and one initial point for each curve.
struct Segment {
    start: f64,
    end: f64,
    kind: u64,
    y: [f64; 4],
}

fn decode_motion(files: &Files, rig: &Rig) -> BTreeMap<String, Vec<Segment>> {
    let root = parse(files, "sue/motions/performance.motion3.json");
    let meta = &root["Meta"];
    assert_eq!(root["Version"], 3);
    assert_eq!(meta["Fps"], rig.take.fps());
    assert_eq!(meta["Loop"], true);
    assert_eq!(meta["AreBeziersRestricted"], true);
    let duration = f64::from(rig.take.frames()) / f64::from(rig.take.fps());
    near(meta["Duration"].as_f64().unwrap(), duration);
    let mut curves = BTreeMap::new();
    let mut segments = 0;
    let mut points = 0;
    for curve in root["Curves"].as_array().unwrap() {
        assert_eq!(curve["Target"], "Parameter");
        let id = curve["Id"].as_str().unwrap().to_owned();
        let flat = curve["Segments"].as_array().unwrap();
        let number = |i: usize| flat[i].as_f64().unwrap();
        assert_eq!(number(0), 0.);
        points += 1;
        let mut pieces = Vec::new();
        let mut i = 0;
        while i + 2 < flat.len() {
            let kind = flat[i + 2].as_u64().unwrap();
            assert!(matches!(kind, 0..=2));
            let j = i + if kind == 1 { 7 } else { 3 };
            let (start, end) = (number(i), number(j));
            assert!(end > start);
            let mut y = [number(i + 1), 0., 0., number(j + 1)];
            if kind == 1 {
                near(number(i + 3), (2. * start + end) / 3.);
                near(number(i + 5), (start + 2. * end) / 3.);
                y[1] = number(i + 4);
                y[2] = number(i + 6);
                points += 2;
            }
            pieces.push(Segment {
                start,
                end,
                kind,
                y,
            });
            segments += 1;
            points += 1;
            i = j;
        }
        assert_eq!(i + 2, flat.len());
        near(number(i), duration);
        assert_eq!(number(i + 1), number(1));
        assert!(curves.insert(id, pieces).is_none());
    }
    assert_eq!(curves.len(), 16);
    assert_eq!(meta["CurveCount"], curves.len());
    assert_eq!(meta["TotalSegmentCount"], segments);
    assert_eq!(meta["TotalPointCount"], points);
    curves
}

fn sample(curve: &[Segment], seconds: f64) -> f64 {
    let Some(p) = curve.iter().find(|p| seconds < p.end - 1e-12) else {
        return curve.last().unwrap().y[3];
    };
    let t = (seconds - p.start) / (p.end - p.start);
    let s = 1. - t;
    let [a, b, c, d] = p.y;
    match p.kind {
        0 => a * s + d * t,
        1 => a * s * s * s + 3. * b * s * s * t + 3. * c * s * t * t + d * t * t * t,
        2 => a,
        _ => unreachable!(),
    }
}

#[test]
fn sparse_authored_keys_keep_holds_and_subframe_easing_across_the_loop_cut() {
    let mut rig = rig();
    rig.take.configure(13, 19).unwrap();
    for (frame, yaw, ease) in [
        (4, -12., Ease::Linear),
        (8, 8., Ease::Hold),
        (11, -8., Ease::Smooth),
        (17, 12., Ease::Smooth),
    ] {
        let pose = Pose::default()
            .with(HeadYaw, yaw)
            .with(BlinkL, (yaw + 12.) / 24.);
        rig.take.put(frame, pose, ease).unwrap();
    }
    let tracks = decode_motion(&unpack(&rig), &rig);
    let yaw = &tracks["ParamAngleX"];
    assert_eq!(
        yaw.iter().map(|p| p.kind).collect::<Vec<_>>(),
        [1, 0, 2, 1, 1]
    );
    for (frame, expected) in [
        (1., 0.),
        (2.5, -8.25),
        (4., -12.),
        (6., -2.),
        (10.999, 8.),
        (11., -8.),
        (12.5, -4.875),
        (17., 12.),
        (18.5, 8.25),
        (20., 0.),
    ] {
        near(sample(yaw, (frame - 1.) / 13.), expected);
    }
    for i in 0..=19 * 8 {
        let offset = f64::from(i) / 8.;
        let pose = rig.pose_at_frame(1. + offset);
        near(sample(yaw, offset / 13.), f64::from(pose.get(HeadYaw)));
        near(
            sample(&tracks["ParamEyeROpen"], offset / 13.),
            1. - f64::from(pose.get(BlinkL)),
        );
    }
}

#[test]
fn asymmetric_cut_uses_the_outgoing_ease_of_the_last_key() {
    let mut rig = rig();
    rig.take.configure(60, Take::MAX_FRAMES).unwrap();
    rig.take
        .put(6, Pose::default().with(GazeY, -1.), Ease::Linear)
        .unwrap();
    for ease in Ease::ALL {
        rig.take
            .put(360, Pose::default().with(GazeY, 1.), ease)
            .unwrap();
        let tracks = decode_motion(&unpack(&rig), &rig);
        for frame in [1., 1.5, 3.25, 5.999, 6., 360., 360.5, 361.] {
            let gaze = f64::from(rig.pose_at_frame(frame).get(GazeY));
            near(sample(&tracks["ParamEyeBallY"], (frame - 1.) / 60.), -gaze);
        }
    }
}

#[test]
fn idle_bakes_each_displayed_frame_but_expression_uses_the_chosen_pose() {
    let mut rig = rig();
    rig.pose = Pose::default().with(HeadRoll, -10.);
    let files = unpack(&rig);
    let tracks = decode_motion(&files, &rig);
    let roll = &tracks["ParamAngleZ"];
    assert_eq!(roll.len(), 72);
    assert!(roll.iter().all(|p| p.kind == 0));
    for i in 0..72 {
        let pose = rig.pose_at_frame(f64::from(i + 1));
        near(
            sample(roll, f64::from(i) / 12.),
            f64::from(pose.get(HeadRoll)),
        );
        near(
            sample(&tracks["ParamEyeLOpen"], f64::from(i) / 12.),
            1. - f64::from(pose.get(BlinkR)),
        );
    }
    let file = parse(&files, "sue/expressions/01.exp3.json");
    let snap = file["Parameters"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["Id"] == "ParamAngleZ")
        .unwrap();
    near(snap["Value"].as_f64().unwrap(), -10.);
}

#[test]
fn matching_ranges_and_numbered_paths_keep_artists_names_only_in_the_manifest() {
    let mut rig = rig();
    let pose = Pose::default()
        .with(HeadYaw, 30.)
        .with(HeadPitch, 16.)
        .with(HeadRoll, -7.)
        .with(GazeX, 0.25)
        .with(GazeY, -0.75)
        .with(BlinkL, 1.)
        .with(BlinkR, 0.25)
        .with(BrowL, -0.5)
        .with(BrowR, 1.)
        .with(Smile, 0.75)
        .with(MouthOpen, 0.125)
        .with(BodyLean, -1.)
        .with(Breath, 1.)
        .with(Hair, 0.5)
        .with(Accessory, -1.);
    rig.take.configure(1, 1).unwrap();
    rig.take.put(1, pose, Ease::Hold).unwrap();
    let name = "../笑顔/\"Happy\"\\A";
    rig.expressions = vec![(name.into(), pose), ("Neutral".into(), Pose::default())];
    let files = unpack(&rig);
    let manifest = parse(&files, "file-references.json");
    let refs = &manifest["FileReferences"];
    assert_eq!(
        refs["Motions"]["Sue"][0]["File"],
        "sue/motions/performance.motion3.json"
    );
    let expressions = refs["Expressions"].as_array().unwrap();
    assert_eq!(expressions.len(), 2);
    assert_eq!(expressions[0]["Name"], name);
    assert_eq!(expressions[0]["File"], "sue/expressions/01.exp3.json");
    assert_eq!(expressions[1]["File"], "sue/expressions/02.exp3.json");
    assert!(files.contains_key("sue/expressions/02.exp3.json"));
    let expression = parse(&files, "sue/expressions/01.exp3.json");
    assert_eq!(expression["Type"], "Live2D Expression");
    assert_eq!(expression["Version"], 3);
    let params = expression["Parameters"].as_array().unwrap();
    assert_eq!(params.len(), 16);
    let tracks = decode_motion(&files, &rig);
    let guide = std::str::from_utf8(&files["README.txt"]).unwrap();
    for (id, y) in [
        ("ParamAngleX", 30.),
        ("ParamAngleY", -16.),
        ("ParamAngleZ", -7.),
        ("ParamEyeBallX", 0.25),
        ("ParamEyeBallY", 0.75),
        ("ParamEyeLOpen", 0.75),
        ("ParamEyeROpen", 0.),
        ("ParamBrowLY", 1.),
        ("ParamBrowRY", -0.5),
        ("ParamMouthForm", 0.75),
        ("ParamMouthOpenY", 0.125),
        ("ParamBodyAngleZ", -10.),
        ("ParamBreath", 1.),
        ("ParamHairFront", 0.5),
        ("ParamHairSide", 0.5),
        ("ParamHairBack", 0.5),
    ] {
        assert!(guide.contains(id));
        let entry = params.iter().find(|p| p["Id"] == id).unwrap();
        assert_eq!(entry["Blend"], "Overwrite");
        near(entry["Value"].as_f64().unwrap(), y);
        near(sample(&tracks[id], 0.), y);
    }
}

#[test]
fn rejects_ambiguous_or_invalid_expression_names() {
    let mut rig = rig();
    for name in ["", "Duplicate", "line\nbreak"] {
        rig.expressions = vec![("Duplicate".into(), rig.pose), (name.into(), rig.pose)];
        assert!(encode(&rig).is_err());
    }
}
