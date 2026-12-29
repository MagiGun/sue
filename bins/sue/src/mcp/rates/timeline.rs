//! Exercise the tool registry, the live picture and the actual exported files.

use super::super::{Session, files::Private, json};
use sue_core::{PCMFloat1D, Rate};
use sue_paint::anim;
use sue_wm::ArenaEdit;

fn canvas(root: &Private) -> Session {
    let mut s = Session::boot(&root.0, true).unwrap();
    s.execute(
        "sue_canvas",
        &json!({"action":"new","width":48,"height":36}),
    )
    .unwrap();
    s
}

#[test]
fn imported_exact_pair_survives_a_second_import_and_movie_export() {
    let root = Private::new().unwrap();
    let mut s = canvas(&root);
    s.execute("sue_preview", &json!({"name":"Source.png"}))
        .unwrap();
    let files = ["Source.png", "Source.png"];
    let first = s
        .execute(
            "sue_file",
            &json!({
                "action":"import_frames","files":files,"rate":[2997,100],"hold_identical":true
            }),
        )
        .unwrap();
    assert_eq!(first["drawings"], 1);
    assert_eq!(first["rate"], json!([2997, 100]));
    let next = s
        .execute(
            "sue_file",
            &json!({
                "action":"import_frames","files":files,"fps":29.97
            }),
        )
        .unwrap();
    assert_eq!(next["rate"], first["rate"]);
    let playback = s
        .execute("sue_playback", &json!({"action":"inspect"}))
        .unwrap();
    assert_eq!(playback["rate"], first["rate"]);
    assert_eq!(playback["fps"], json!(29.97));
    let movie = s
        .execute(
            "sue_file",
            &json!({"action":"export_movie","name":"Still.avi"}),
        )
        .unwrap();
    assert_eq!(movie["rate"], first["rate"]);
    assert_eq!(movie["frames"], 2);
    assert_eq!(movie["sound"], false);
    let bytes = std::fs::read(root.0.join("Still.avi")).unwrap();
    assert_eq!(
        sue_io::decode_frames_at_rate(&bytes).unwrap().1,
        Rate::new(2997, 100)
    );
}

#[test]
fn native_and_converted_exports_use_the_playback_range_and_exact_audio_duration() {
    let root = Private::new().unwrap();
    let mut s = canvas(&root);
    let created = s
        .execute(
            "sue_canvas",
            &json!({
                "action":"timeline","fps":29.97,"frames":600
            }),
        )
        .unwrap();
    assert_eq!(created["timeline"]["rate"], json!([30000, 1001]));
    let pic = s.active_picture().unwrap();
    let arena = &s.runtime.engine.world.arena;
    let markers = anim::setup::Settings {
        start: 16,
        end: Some(20),
        ..anim::setup::Settings::of(arena, pic)
    };
    let pcm = PCMFloat1D::new(48_000, 1, vec![0.25; 48_000]).unwrap();
    let (audio, _) = anim::add_audio(pic, anim::timeline(arena, pic).unwrap(), "Voice", pcm, 0);
    s.context(|cx| cx.apply(ArenaEdit(audio.then(markers.apply(pic)))))
        .unwrap();
    let revision = s.runtime.revision();
    let state = s.execute("sue_state", &json!({})).unwrap();
    let clock = s
        .execute("sue_playback", &json!({"action":"inspect"}))
        .unwrap();
    assert_eq!(state["timeline"]["rate"], clock["rate"]);
    assert_eq!(clock["rate"], json!([30000, 1001]));
    assert_eq!(clock["fps"], json!(Rate::FPS_29_97.as_f64()));
    for (name, request, target, count) in [
        ("Native.avi", json!({}), Rate::FPS_29_97, 5),
        ("Double.avi", json!({"fps":59.94}), Rate::FPS_59_94, 10),
        (
            "Film.avi",
            json!({"rate":[24000,1001]}),
            Rate::FPS_23_976,
            4,
        ),
    ] {
        let mut args = request;
        args["action"] = "export_movie".into();
        args["name"] = name.into();
        let movie = s.execute("sue_file", &args).unwrap();
        assert_eq!(movie["source_rate"], clock["rate"]);
        assert_eq!(movie["rate"], json!(super::pair(target)));
        assert_eq!(movie["frames"], count);
        assert_eq!(movie["sound"], true);
        assert_eq!(movie["range"], json!([16, 20]));
        let bytes = std::fs::read(root.0.join(name)).unwrap();
        let (pictures, rate) = sue_io::decode_frames_at_rate(&bytes).unwrap();
        assert_eq!((rate, pictures.len()), (target, count));
        let length = bytes.windows(4).position(|tag| tag == b"auds").unwrap() + 32;
        assert_eq!(
            u32::from_le_bytes(bytes[length..length + 4].try_into().unwrap()),
            8_008
        );
        assert!(s.execute("sue_file", &args).is_err());
        assert_eq!(std::fs::read(root.0.join(name)).unwrap(), bytes);
        let zip = name.replace(".avi", ".zip");
        args["name"] = json!(zip);
        args["action"] = "export_frames".into();
        let frames = s.execute("sue_file", &args).unwrap();
        assert_eq!(frames["rate"], movie["rate"]);
        assert_eq!(frames["frames"], count);
        let bytes = std::fs::read(root.0.join(zip)).unwrap();
        assert_eq!(sue_io::zip::read_zip(&bytes).unwrap().len(), count);
    }
    assert_eq!(s.runtime.revision(), revision);
}

#[test]
fn invalid_rates_and_unavailable_encoders_leave_no_edit_or_output() {
    let root = Private::new().unwrap();
    let mut s = canvas(&root);
    let revision = s.runtime.revision();
    for invalid in [
        json!({"action":"timeline","rate":[30000,0]}),
        json!({"action":"timeline","rate":[121,1]}),
        json!({"action":"timeline","rate":[2997,100],"fps":30}),
        json!({"action":"timeline","fps":29.5}),
    ] {
        assert!(s.execute("sue_canvas", &invalid).is_err());
        assert_eq!(s.runtime.revision(), revision);
    }
    let result = s
        .execute(
            "sue_canvas",
            &json!({"action":"timeline","rate":[2997,100],"frames":600}),
        )
        .unwrap();
    assert_eq!(result["timeline"]["rate"], json!([2997, 100]));
    let revision = s.runtime.revision();
    for bad in [
        json!({"action":"export_movie","name":"Bad.avi","rate":[30,0]}),
        json!({"action":"export_movie","name":"Bad.avi","fps":240}),
        json!({"action":"export_movie","name":"Bad.avi","crop":false}),
        json!({"action":"export_frames","name":"Bad.zip","rate":[2997,100],"fps":29.97}),
    ] {
        assert!(s.execute("sue_file", &bad).is_err());
    }
    sue_platform::movie::pretend_no_mp4_encoder(true);
    let missing = s.execute(
        "sue_file",
        &json!({"action":"export_movie","name":"Bad.mp4"}),
    );
    sue_platform::movie::pretend_no_mp4_encoder(false);
    assert_eq!(
        missing.unwrap_err(),
        sue_io::MovieError::NoEncoder.to_string()
    );
    assert_eq!(std::fs::read_dir(&root.0).unwrap().count(), 0);
    assert_eq!(s.runtime.revision(), revision);
}
