use super::super::{Options, control_id, session};
use super::open;
use crate::avatar::{Channel, Pose, Rig, Studio, tests::portrait};

#[test]
fn a_stale_face_cannot_leak_into_the_idle_after_a_tracker_disconnects() {
    let (arena, picture, _) = portrait();
    let mut rig = Rig::load(&arena, picture).unwrap();
    rig.expressions
        .push(("Hello".into(), Pose::default().with(Channel::Smile, 1.)));
    let studio = Studio::capture(&arena, picture, &rig).unwrap();
    let (model, _, _) = open(&session(&studio, &rig, Options::default()).unwrap());
    for animation in model["animations"].as_object().unwrap().values() {
        let step = f64::from(animation["timestep"].as_f64().unwrap() as f32);
        assert_eq!((1. / step) as u32, 30);
    }
    let idle = &model["animations"]["tracking_lost"];
    let lanes = idle["lanes"].as_array().unwrap();
    assert_eq!(lanes.len(), Channel::ALL.len());
    for (channel, lane) in Channel::ALL.into_iter().zip(lanes) {
        assert_eq!(lane["merge_mode"], "Forced");
        assert_eq!(lane["uuid"], control_id(channel as usize));
        if matches!(
            channel,
            Channel::Smile | Channel::MouthOpen | Channel::BrowL | Channel::BrowR
        ) {
            let keys = lane["keyframes"].as_array().unwrap();
            assert_eq!(keys.len(), 4);
            for (key, frame) in keys.iter().zip([0, 12, 192, 204]) {
                assert_eq!(key["frame"], frame);
                assert_eq!(key["value"], 0.);
            }
        }
    }
}

#[test]
fn live_expressions_leave_talking_head_and_gaze_free_and_preserve_full_poses() {
    let (arena, picture, _) = portrait();
    let mut rig = Rig::load(&arena, picture).unwrap();
    let spoken = Pose::default()
        .with(Channel::MouthOpen, 1.)
        .with(Channel::GazeY, -0.5)
        .with(Channel::HeadRoll, 12.)
        .with(Channel::Breath, 0.45);
    let wink = spoken
        .with(Channel::Smile, 0.6)
        .with(Channel::BlinkL, 1.)
        .with(Channel::BrowR, -0.3);
    rig.expressions = vec![
        ("Wink".into(), wink),
        ("Live - Wink".into(), wink),
        ("Talk".into(), spoken),
        ("Quiet".into(), Pose::default()),
    ];
    let studio = Studio::capture(&arena, picture, &rig).unwrap();
    for live in [true, false] {
        let settings = Options {
            live_expressions: live,
            ..Options::default()
        };
        let (model, _, _) = open(&session(&studio, &rig, settings).unwrap());
        let clips = model["animations"].as_object().unwrap();
        assert_eq!(settings.live_count(&rig), if live { 2 } else { 0 });
        assert_eq!(clips.len(), 5 + settings.live_count(&rig));
        assert_eq!(settings.clips(&rig).len(), clips.len());
        assert!(settings.clips(&rig).iter().all(|k| clips.contains_key(k)));
        let named = if live {
            "expr.Live - Wink"
        } else {
            "Live - Wink"
        };
        for name in [named, "Wink", "Quiet", "Talk"] {
            let full = &clips[name];
            assert_eq!(full["additive"], false);
            let lanes = full["lanes"].as_array().unwrap();
            assert_eq!(lanes.len(), Channel::ALL.len());
            if name != "Quiet" {
                assert_eq!(
                    lanes[Channel::MouthOpen as usize]["keyframes"][1]["value"],
                    1.
                );
            }
        }
        if live {
            for name in ["Live - Wink", "Live - Live - Wink"] {
                let face = &clips[name];
                assert_eq!(face["additive"], true);
                let lanes = face["lanes"].as_array().unwrap();
                assert_eq!(lanes.len(), 3);
                for (lane, c) in lanes
                    .iter()
                    .zip([Channel::BlinkL, Channel::BrowR, Channel::Smile])
                {
                    assert_eq!(lane["uuid"], control_id(c as usize));
                    assert_eq!(lane["merge_mode"], "Additive");
                    let keys = lane["keyframes"].as_array().unwrap();
                    for (key, value) in keys.iter().zip([0., wink.get(c), wink.get(c), 0.]) {
                        assert_eq!(key["value"].as_f64().unwrap() as f32, value);
                    }
                }
            }
        }
    }
}

#[test]
fn smaller_inp_uploads_keep_the_mesh_mask_tracking_and_thumbnail() {
    let (arena, picture, _) = portrait();
    let rig = Rig::load(&arena, picture).unwrap();
    let studio = Studio::capture(&arena, picture, &rig).unwrap();
    let original = Options::default();
    let normal = session(&studio, &rig, original).unwrap();
    let (model, source, mapping) = open(&normal);
    let unchanged = Options {
        texture_edge: 8192,
        ..original
    };
    assert_eq!(unchanged.textures(&studio).reduced, 0);
    assert_eq!(normal, session(&studio, &rig, unchanged).unwrap());
    let cap = Options {
        texture_edge: 14,
        ..original
    };
    let stats = cap.textures(&studio);
    assert!(stats.reduced > 0 && stats.pixels < original.textures(&studio).pixels);
    assert_eq!(stats.longest, 14);
    let (after, small, tracking) = open(&session(&studio, &rig, cap).unwrap());
    assert_eq!(after, model);
    assert_eq!(mapping, tracking);
    assert_eq!(source.last(), small.last());
    assert_eq!(small.len(), source.len());
    let mut count = 0;
    for (texture, pixels) in studio.textures.iter().zip(small) {
        let [w, h] = cap.size(texture.size);
        assert!(w <= 14 && h <= 14);
        assert_eq!(pixels.len(), (w * h) as usize * 4);
        assert!(
            pixels
                .as_chunks::<4>()
                .0
                .iter()
                .all(|p| p[..3].iter().all(|c| *c <= p[3]))
        );
        count += (pixels.len() / 4) as u64;
    }
    assert_eq!(count, stats.pixels);
}
