use super::super::{Session, files::Private};
use super::*;
use sue_core::{PCMFloat1D, Rate};
use sue_paint::anim;

fn session(root: &Private) -> Session {
    let mut s = Session::boot(&root.0, true).unwrap();
    s.execute(
        "sue_canvas",
        &json!({"action":"new","width":672,"height":48}),
    )
    .unwrap();
    s.execute(
        "sue_canvas",
        &json!({"action":"timeline","frames":24,"rate":[24000,1001]}),
    )
    .unwrap();
    s
}

fn first(s: &mut Session) {
    let reply = s
        .execute(
            "sue_storyboard",
            &json!({
                "action":"apply","if_revision":s.runtime.revision(),"append":true,"title":"Start","first":0,"last":5,"duration":6
            }),
        )
        .unwrap();
    assert_eq!(reply["frames"], 6);
    assert_eq!(reply["panel"]["max_overlap"], 0);
}

#[test]
fn preview_and_apply_one_cut_preserve_other_panels_and_undo_as_a_unit() {
    let root = Private::new().unwrap();
    let mut s = session(&root);
    let empty = s
        .execute("sue_storyboard", &json!({"action":"inspect"}))
        .unwrap();
    assert_eq!(empty["panels"], 0);
    first(&mut s);
    let before = s.runtime.engine.history.depth();
    let mut append = json!({
        "action":"preview","append":true,"first":11,"last":8,"duration":4,
        "transition":"wipe","overlap":2,"sound_in":-1,"sound_out":1
    });
    let plan = s.execute("sue_storyboard", &append).unwrap();
    assert_eq!(plan["would_change"], true);
    assert_eq!(plan["changed"], false);
    assert_eq!(plan["frames"], 8);
    assert_eq!(plan["panel"]["start"], 4);
    assert_eq!(plan["panel"]["max_overlap"], 3);
    assert_eq!(s.runtime.engine.history.depth(), before);
    append["action"] = "apply".into();
    assert!(s.execute("sue_storyboard", &append).is_err());
    assert_eq!(s.runtime.engine.history.depth(), before);
    append["if_revision"] = plan["revision"].clone();
    let done = s.execute("sue_storyboard", &append).unwrap();
    assert_eq!(done["applied"], true);
    assert_eq!(done["panel"], plan["panel"]);
    assert!(s.execute("sue_storyboard", &append).is_err());
    assert_eq!(s.runtime.engine.history.depth(), before + 1);
    let first = s
        .execute("sue_storyboard", &json!({"action":"inspect","panel":0}))
        .unwrap();
    assert_eq!(first["panel"]["title"], "Start");
    let mut cut = json!({"action":"apply","panel":1,"transition":"cut"});
    cut["if_revision"] = first["revision"].clone();
    let updated = s.execute("sue_storyboard", &cut).unwrap();
    cut.as_object_mut().unwrap().remove("if_revision");
    assert_eq!(updated["frames"], 10);
    assert_eq!(updated["panel"]["sound_in"], -1);
    assert_eq!(updated["panel"]["sound_out"], 1);
    cut["action"] = "inspect".into();
    cut.as_object_mut().unwrap().remove("transition");
    s.execute("sue_action", &json!({"kind":"undo"})).unwrap();
    let restored = s.execute("sue_storyboard", &cut).unwrap();
    assert_eq!(restored["panel"], done["panel"]);
    assert_eq!(s.runtime.engine.history.depth(), before + 1);
}

#[test]
fn invalid_cuts_and_crossed_sound_boundaries_cannot_commit_partial_changes() {
    let root = Private::new().unwrap();
    let mut s = session(&root);
    first(&mut s);
    let inspect = json!({"action":"inspect"});
    let before = s.execute("sue_storyboard", &inspect).unwrap();
    for mut args in [
        json!({"action":"inspect","duration":4}),
        json!({"action":"apply","panel":0,"append":true,"first":1}),
        json!({"action":"apply","panel":0,"title":"Changed","overlap":1}),
        json!({"action":"apply","panel":0,"first":24}),
        json!({"action":"apply","panel":0,"transition":"cut","overlap":1}),
        json!({"action":"apply","panel":0,"transition":"wipe"}),
        json!({"action":"apply","panel":0,"duration":2,"sound_in":2,"sound_out":-1}),
        json!({"action":"apply","panel":0,"sound_out":100001}),
        json!({"action":"apply","append":true,"first":2,"duration":3,"overlap":3}),
        json!({"action":"apply","panel":1,"duration":3}),
    ] {
        args["if_revision"] = before["revision"].clone();
        assert!(s.execute("sue_storyboard", &args).is_err(), "{args}");
        assert_eq!(s.execute("sue_storyboard", &inspect).unwrap(), before);
    }
}

#[test]
fn animatic_exports_the_whole_board_at_its_exact_rate_with_workspace_guards() {
    let root = Private::new().unwrap();
    let mut s = session(&root);
    let picture = s.active_picture().unwrap();
    let timeline = anim::timeline(&s.runtime.engine.world.arena, picture).unwrap();
    let pcm = PCMFloat1D::new(48_000, 1, vec![0.25; 48_000]).unwrap();
    let (audio, _) = anim::add_audio(picture, timeline, "Voice", pcm, 0);
    s.context(|cx| cx.apply(ArenaEdit(audio))).unwrap();
    first(&mut s);
    s.execute(
        "sue_storyboard",
        &json!({
            "action":"apply","if_revision":s.runtime.revision(),"append":true,"first":6,"last":9,"duration":4,
            "transition":"dissolve","overlap":2,"sound_in":-1
        }),
    )
    .unwrap();
    let revision = s.runtime.revision();
    for full in [true, false] {
        let name = if full { "Full.avi" } else { "Silent.avi" };
        let mut args = json!({"action":"export_animatic","name":name});
        if !full {
            args["full"] = false.into();
            args["sound"] = false.into();
        }
        let saved = s.execute("sue_file", &args).unwrap();
        assert_eq!(saved["frames"], 8);
        assert_eq!(saved["sound"], full);
        assert_eq!(saved["full"], full);
        assert_eq!(saved["rate"], json!([24000, 1001]));
        let path = root.0.join(name);
        let bytes = std::fs::read(&path).unwrap();
        assert_eq!(bytes.windows(4).any(|tag| tag == b"auds"), full);
        let (frames, rate) = sue_io::decode_frames_at_rate(&bytes).unwrap();
        assert_eq!(rate, Rate::new(24000, 1001));
        assert_eq!(frames.len(), 8);
        if full {
            assert_eq!((frames[0].width(), frames[0].height()), (672, 48));
        } else {
            assert!(frames[0].width() <= 640 && frames[0].height() <= 360);
        }
        assert!(s.execute("sue_file", &args).is_err());
        assert_eq!(std::fs::read(path).unwrap(), bytes);
    }
    if sue_platform::movie::mp4_available() {
        let args = json!({"action":"export_animatic","name":"Review.mp4","sound":false});
        let saved = s.execute("sue_file", &args).unwrap();
        assert_eq!(saved["frames"], 8);
        let bytes = std::fs::read(root.0.join("Review.mp4")).unwrap();
        assert_eq!(&bytes[4..8], b"ftyp");
    }
    for args in [
        json!({"action":"export_animatic","name":"../outside.avi"}),
        json!({"action":"export_animatic","name":"Blocked.mov"}),
        json!({"action":"export_animatic","name":"Blocked.avi","frame":1}),
        json!({"action":"export_animatic","name":"Blocked.avi","fps":30}),
        json!({"action":"export_movie","name":"Blocked.avi","full":false}),
    ] {
        assert!(s.execute("sue_file", &args).is_err(), "{args}");
    }
    assert_eq!(s.runtime.revision(), revision);
    s.execute(
        "sue_storyboard",
        &json!({"action":"apply","if_revision":revision,"panel":0,"duration":4096}),
    )
    .unwrap();
    let too_long = json!({"action":"export_animatic","name":"Blocked.avi"});
    assert!(s.execute("sue_file", &too_long).is_err());
    assert!(!root.0.join("Blocked.avi").exists());
}
