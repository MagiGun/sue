use super::super::{Session, files::Private};
use super::*;

fn call(s: &mut Session, args: Json) -> Json {
    s.execute("sue_playback", &args).unwrap()
}

fn reject(s: &mut Session, args: Json) {
    let before = (s.runtime.revision(), s.runtime.engine.history.depth());
    assert!(s.execute("sue_playback", &args).is_err(), "{args}");
    assert_eq!(
        before,
        (s.runtime.revision(), s.runtime.engine.history.depth())
    );
}

fn canvas(s: &mut Session) {
    s.execute(
        "sue_canvas",
        &json!({"action":"new","width":33,"height":25}),
    )
    .unwrap();
}

fn timeline(s: &mut Session) {
    s.execute(
        "sue_canvas",
        &json!({"action":"timeline","frames":48,"fps":24}),
    )
    .unwrap();
}

#[test]
fn preview_and_apply_preserve_the_markers_playhead_and_other_preferences() {
    let root = Private::new().unwrap();
    let mut s = Session::boot(&root.0, true).unwrap();
    canvas(&mut s);
    timeline(&mut s);
    let pic = s.picture().unwrap();
    let original = Playback {
        prefer_quality: true,
        ..Playback::default()
    };
    let markers = Settings {
        start: 3,
        end: Some(14),
        ..Settings::of(&s.runtime.engine.world.arena, pic)
    };
    s.context(|cx| cx.apply(ArenaEdit(markers.apply(pic).then(original.apply(pic)))))
        .unwrap();
    s.execute("sue_canvas", &json!({"action":"seek","frame":8}))
        .unwrap();

    let depth = s.runtime.engine.history.depth();
    let inspect = json!({"action":"inspect"});
    let before = call(&mut s, inspect.clone());
    assert_eq!(before["frames"], 48);
    assert_eq!(before["fps"].as_f64(), Some(24.));
    assert_eq!(before["start"], 3);
    assert_eq!(before["end"], 15);
    assert_eq!(before["playback_frames"], 12);
    assert_eq!(before["render_first"], false);
    assert_eq!(before["preview_divisor"], 1);
    assert_eq!(before["raw_bytes_per_frame"], 3300);
    assert_eq!(before["changed"], false);

    let mut args = json!({"action":"preview","preview_divisor":2});
    let plan = call(&mut s, args.clone());
    assert_eq!(plan["preview_size"], json!([17, 13]));
    assert_eq!(plan["raw_bytes_per_frame"], 884);
    assert_eq!(plan["render_first"], true);
    assert_eq!(plan["would_change"], true);
    assert_eq!(plan["applied"], false);
    assert_eq!(plan["changed"], false);
    assert_eq!(plan["revision"], before["revision"]);
    assert_eq!(call(&mut s, inspect), before);
    assert_eq!(s.runtime.engine.history.depth(), depth);

    args["action"] = "apply".into();
    args["if_revision"] = plan["revision"].clone();
    let done = call(&mut s, args.clone());
    assert_eq!(done["changed"], true);
    assert_eq!(done["applied"], true);
    assert_eq!(done["preview_size"], plan["preview_size"]);
    assert_eq!(s.runtime.engine.history.depth(), depth + 1);
    let updated = Playback {
        render_first: true,
        preview_divisor: 2,
        ..original
    };
    let arena = &s.runtime.engine.world.arena;
    assert_eq!(Playback::of(arena, pic), updated);
    assert_eq!(Settings::of(arena, pic), markers);
    let state = s.state(&json!({})).unwrap();
    assert_eq!(state["timeline"]["frame"], 8);
    assert_eq!(state["timeline"]["playing"], false);

    args["preview_divisor"] = 4.into();
    reject(&mut s, args);
    let noop = call(&mut s, json!({"action":"apply","preview_divisor":2}));
    assert_eq!(noop["would_change"], false);
    assert_eq!(noop["applied"], false);
    assert_eq!(noop["changed"], false);
    assert_eq!(noop["revision"], done["revision"]);
    assert_eq!(s.runtime.engine.history.depth(), depth + 1);

    for (kind, expected) in [("undo", original), ("redo", updated)] {
        let result = s.execute("sue_action", &json!({"kind":kind})).unwrap();
        assert_eq!(result["history_moved"], true);
        let arena = &s.runtime.engine.world.arena;
        assert_eq!(Playback::of(arena, pic), expected);
        assert_eq!(Settings::of(arena, pic), markers);
    }
}

#[test]
fn explicit_off_wins_and_missing_fields_keep_their_settings() {
    let root = Private::new().unwrap();
    let mut s = Session::boot(&root.0, true).unwrap();
    canvas(&mut s);
    timeline(&mut s);
    let depth = s.runtime.engine.history.depth();
    let off = call(
        &mut s,
        json!({
            "action":"apply","preview_divisor":4,"render_first":false,
            "real_time":false,"render_camera":false
        }),
    );
    assert_eq!(off["start"], 0);
    assert_eq!(off["end"], 48);
    assert_eq!(off["playback_frames"], 48);
    assert_eq!(off["preview_size"], json!([9, 7]));
    assert_eq!(off["raw_bytes_per_frame"], 252);
    assert_eq!(s.runtime.engine.history.depth(), depth + 1);
    let saved = call(
        &mut s,
        json!({"action":"inspect","if_revision":off["revision"]}),
    );
    for key in ["render_first", "real_time", "render_camera"] {
        assert_eq!(saved[key], false);
    }
    let on = call(&mut s, json!({"action":"apply","render_first":true}));
    assert_eq!(on["preview_divisor"], 4);
    assert_eq!(on["real_time"], false);
    assert_eq!(on["render_camera"], false);
    assert_eq!(on["render_first"], true);
    let full = call(&mut s, json!({"action":"preview","preview_divisor":1}));
    assert_eq!(full["preview_size"], json!([33, 25]));
    assert_eq!(full["changed"], false);
}

#[test]
fn requires_a_timeline_and_rejects_invalid_settings_before_applying() {
    let root = Private::new().unwrap();
    let mut s = Session::boot(&root.0, true).unwrap();
    canvas(&mut s);
    reject(&mut s, json!({"action":"inspect"}));
    reject(&mut s, json!({"action":"apply","render_first":true}));
    timeline(&mut s);
    let before = call(&mut s, json!({"action":"inspect"}));
    for divisor in [
        json!(0),
        json!(-1),
        json!(3),
        json!(1.5),
        json!("2"),
        json!(4_294_967_298_u64),
    ] {
        reject(
            &mut s,
            json!({"action":"apply","real_time":false,"preview_divisor":divisor}),
        );
    }
    for args in [
        json!({"render_first":true}),
        json!({"action":"play"}),
        json!({"action":"inspect","preview_divisor":2}),
        json!({"action":"preview","preview_divisor":8}),
        json!({"action":"apply","render_first":1}),
        json!({"action":"apply","real_time":null}),
        json!({"action":"apply","render_camera":"true"}),
        json!({"action":"apply","render_first":true,"start":2}),
        json!({"action":"apply","end":10}),
    ] {
        reject(&mut s, args);
    }
    assert_eq!(call(&mut s, json!({"action":"inspect"})), before);
}
