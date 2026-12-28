use super::super::{clips, control_id};
use super::open;
use crate::anim::motion::Ease;
use crate::avatar::{Channel, Format, Pose, Rig, Studio, Take, tests::portrait};
use serde_json::{Value, json};

fn check_motion(clip: &Value, take: &Take) {
    let end = take.frames() + 1;
    assert_eq!(clip["leadIn"], 1);
    assert_eq!(clip["leadOut"], end);
    assert_eq!(clip["length"], end + 2);
    let step = clip["timestep"].as_f64().unwrap();
    assert!((step * f64::from(take.fps()) - 1.).abs() < f64::from(f32::EPSILON));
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
        assert_eq!(keys[1]["frame"], 1);
        assert_eq!(keys[keys.len() - 2]["frame"], end);
        assert_eq!(keys[keys.len() - 2]["value"], keys[1]["value"]);
        assert_eq!(keys.last().unwrap()["frame"], end + 1);
        assert_eq!(keys.last().unwrap()["value"], 0.);
        // Only constant interiors may be omitted. Verify the value at
        // every integer sample, including held and eased intervals.
        for pair in keys.windows(2) {
            let a = pair[0]["frame"].as_u64().unwrap();
            let b = pair[1]["frame"].as_u64().unwrap();
            assert!(a < b);
            if b > a + 1 {
                assert_eq!(pair[0]["value"], pair[1]["value"]);
            }
            for frame in a.max(1)..b.min(u64::from(end)) {
                assert_eq!(
                    pair[0]["value"].as_f64().unwrap() as f32,
                    take.sample(frame as f64).get(channel),
                    "{channel:?} frame {frame}",
                );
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
    assert_eq!(before["animations"].as_object().unwrap().len(), 3);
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
    let controls = clips::controls(&rig).unwrap();
    assert!(encoded.ends_with(&controls));
    let rows: Vec<Value> = serde_json::from_slice(&controls).unwrap();
    assert_eq!(rows.len(), 4);
    for (row, name) in
        rows[1..]
            .iter()
            .zip(["Performance", "expr.Performance", "expr.expr.Performance"])
    {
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
    for (fps, frames) in [(1, 1), (60, 360)] {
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
