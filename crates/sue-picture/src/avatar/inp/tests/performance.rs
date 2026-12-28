use super::super::{Options, Session, clips, control_id};
use super::open;
use crate::anim::motion::Ease;
use crate::avatar::{Channel, Format, Pose, Rig, Studio, Take, tests::portrait};
use serde_json::{Value, json};

fn read_sample(keys: &[Value], tick: u64) -> f32 {
    let right = keys.partition_point(|k| k["frame"].as_u64().unwrap() < tick);
    if keys[right]["frame"] != tick {
        // Only interiors of constant segments may be omitted.
        assert_eq!(keys[right - 1]["value"], keys[right]["value"]);
    }
    keys[right]["value"].as_f64().unwrap() as f32
}

fn check_motion(clip: &Value, take: &Take) {
    let start = clip["leadIn"].as_u64().unwrap();
    let end = clip["leadOut"].as_u64().unwrap();
    let last = clip["length"].as_u64().unwrap() - 1;
    let stride = (end - start) / u64::from(take.frames());
    assert_eq!(end - start, stride * u64::from(take.frames()));
    assert!(start > 0 && stride >= 2 && last >= end + 2);
    let step = clip["timestep"].as_f64().unwrap();
    assert!((step * stride as f64 * f64::from(take.fps()) - 1.).abs() < f64::from(f32::EPSILON));
    let lanes = clip["lanes"].as_array().unwrap();
    assert_eq!(lanes.len(), Channel::ALL.len());
    for (channel, lane) in Channel::ALL.into_iter().zip(lanes) {
        assert_eq!(lane["uuid"], control_id(channel as usize));
        assert_eq!(lane["target"], 0);
        assert_eq!(lane["merge_mode"], "Forced");
        assert_eq!(lane["interpolation"], "Linear");
        let keys = lane["keyframes"].as_array().unwrap();
        assert_eq!(keys[0]["frame"], 0);
        assert_eq!(keys[0]["value"], 0.);
        assert_eq!(keys[1]["frame"], start);
        let seam = keys.iter().find(|key| key["frame"] == end).unwrap();
        assert_eq!(seam["value"], keys[1]["value"]);
        assert_eq!(keys.last().unwrap()["frame"], last);
        assert_eq!(keys.last().unwrap()["value"], 0.);
        assert_eq!(read_sample(keys, last - 1), 0.);
        assert!(keys.len() <= take.frames() as usize + take.keyframes().len() + 4);
        for pair in keys.windows(2) {
            let a = pair[0]["frame"].as_u64().unwrap();
            let b = pair[1]["frame"].as_u64().unwrap();
            assert!(a < b);
        }
        for index in 0..take.frames() {
            let tick = start + u64::from(index) * stride;
            let expected = take.sample(f64::from(index + 1)).get(channel);
            assert_eq!(read_sample(keys, tick), expected, "{channel:?} at {index}");
        }
        let authored = take.keyframes();
        for (i, &(_, pose, ease)) in authored.iter().enumerate() {
            if ease == Ease::Hold {
                let next = authored[(i + 1) % authored.len()].0;
                let edge = if next == 1 {
                    end
                } else {
                    start + u64::from(next - 1) * stride
                };
                assert_eq!(read_sample(keys, edge - 1), pose.get(channel));
            }
        }
    }
}

#[test]
fn manual_performance_preserves_expressions_and_tracking() {
    let (arena, picture, _) = portrait();
    let mut rig = Rig::load(&arena, picture).unwrap();
    let smile = Pose::default().with(Channel::Smile, 1.);
    let turn = Pose::default().with(Channel::HeadYaw, -17.);
    rig.expressions = vec![
        ("Performance".into(), smile),
        ("expr.Performance".into(), turn),
    ];
    let mut studio = Studio::capture(&arena, picture, &rig).unwrap();
    let mut export = |rig: &Rig| studio.export(rig, Format::Inochi, 0, false).unwrap();
    let original = export(&rig);
    let (before, textures, tracking) = open(&original);
    rig.take.configure(24, 11).unwrap();
    assert!(rig.take.is_empty());
    assert!(original == export(&rig));
    assert_eq!(before["animations"].as_object().unwrap().len(), 4);
    assert!(before["animations"]["Performance"].is_object());

    rig.take.put(1, turn, Ease::Hold).unwrap();
    rig.take.put(4, smile, Ease::Smooth).unwrap();
    rig.take.put(8, Pose::default(), Ease::Linear).unwrap();
    rig.take
        .put(11, Pose::default().with(Channel::BlinkL, 1.), Ease::Linear)
        .unwrap();
    let encoded = export(&rig);
    let (model, after_textures, after_tracking) = open(&encoded);
    assert_eq!(textures, after_textures);
    assert_eq!(tracking, after_tracking);
    let animations = &model["animations"];
    assert_eq!(
        animations["tracking_lost"],
        before["animations"]["tracking_lost"]
    );
    assert_eq!(
        animations["expr.Performance"],
        before["animations"]["Performance"]
    );
    assert_eq!(
        animations["expr.expr.Performance"],
        before["animations"]["expr.expr.Performance"]
    );
    check_motion(&animations["Performance"], &rig.take);
    let controls = clips::controls(Session {
        rig: &rig,
        options: Options::default(),
    })
    .unwrap();
    assert!(encoded.ends_with(&controls));
    let rows: Vec<Value> = serde_json::from_slice(&controls).unwrap();
    assert_eq!(rows.len(), 5);
    for (row, name) in rows[1..].iter().zip([
        "Performance",
        "expr.Performance",
        "expr.expr.Performance",
        "Live - Performance",
    ]) {
        assert_eq!(
            row,
            &json!({"name":name, "loop":true, "triggerType":"None"})
        );
    }
}

#[test]
fn one_frame_and_long_loops_keep_both_boundary_keys_without_presets() {
    let (arena, picture, _) = portrait();
    let mut rig = Rig::load(&arena, picture).unwrap();
    let mut studio = Studio::capture(&arena, picture, &rig).unwrap();
    for (fps, frames) in [(1, 1), (1, 360), (60, 360)] {
        rig.take = Take::default();
        rig.take.configure(fps, frames).unwrap();
        rig.take
            .put(1, Pose::default().with(Channel::Smile, 0.75), Ease::Linear)
            .unwrap();
        if frames > 1 {
            rig.take.put(frames, Pose::default(), Ease::Hold).unwrap();
        }
        let (model, _, _) = open(&studio.export(&rig, Format::Inochi, 0, false).unwrap());
        assert_eq!(model["animations"].as_object().unwrap().len(), 2);
        check_motion(&model["animations"]["Performance"], &rig.take);
    }
}
