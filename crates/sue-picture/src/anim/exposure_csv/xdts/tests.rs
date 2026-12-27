use super::*;
use crate::doc;
use serde_json::{Value, json};
use sue_core::{
    ReversibleTransaction, UndoStack,
    txn::{Rename, SetProperty},
};

// Hand-authored from the schema, intentionally unlike the writer's output.
// The mark precedes its drawing, a second mark falls on a hold, records
// arrive out of order, and the non-cell fields have no instructions.
const EXAMPLE: &str = r#"exchangeDigitalTimeSheet Save Data
{
  "header": {"cut": "0003", "scene": "29"},
  "version": 9,
  "timeTables": [{
    "name": "Landing",
    "duration": 13,
    "timeTableHeaders": [{"fieldId": 0, "names": ["Body"]},
                         {"fieldId": 3, "names": ["Voice"]}],
    "fields": [
      {"fieldId": 0, "tracks": [{"trackNo": 0, "frames": [
        {"frame": 7, "data": [{"id": 0, "values": ["SYMBOL_NULL_CELL"]}]},
        {"frame": 0, "data": [{"id": 1, "values": ["CEL_MARK_1"]}, {"id": 0, "values": ["1"]}]},
        {"frame": 2, "data": [{"id": 0, "values": ["SYMBOL_TICK_1"]}]},
        {"frame": 4, "data": [{"id": 0, "values": ["SYMBOL_HYPHEN"]}]},
        {"frame": 6, "data": [{"id": 0, "values": ["SYMBOL_TICK_2"]}]},
        {"frame": 12, "data": [{"id": 1, "values": ["CEL_MARK_2"]}]},
        {"frame": 10, "data": [{"id": 0, "values": ["2"]}]}
      ]}]},
      {"fieldId": 3, "tracks": [{"trackNo": 0, "frames": []}]},
      {"fieldId": 5, "tracks": []}
    ]
  }]
}"#;

fn scene(length: u32) -> (Arena, EntityId, EntityId, EntityId, EntityId) {
    let mut arena = Arena::new();
    let (mut edit, picture) = doc::create(&doc::NewPicture {
        width: 8,
        height: 8,
        ..Default::default()
    })
    .unwrap();
    edit.apply(&mut arena).unwrap();
    anim::new_timeline(&arena, picture, 12, length)
        .apply(&mut arena)
        .unwrap();
    let folder = anim::track_folder(&anim::timeline(&arena, picture).unwrap().tracks[0]).unwrap();
    Rename::new(folder, "Body").apply(&mut arena).unwrap();
    let (mut edit, a) = anim::new_cel(&arena, picture, folder, 0).unwrap();
    edit.apply(&mut arena).unwrap();
    let (mut edit, b) = anim::new_cel(&arena, picture, folder, 1).unwrap();
    edit.apply(&mut arena).unwrap();
    (arena, picture, folder, a, b)
}

fn state(arena: &Arena) -> Vec<u8> {
    let mut writer = sue_core::codec::Writer::new();
    arena.encode(&mut writer);
    writer.into_bytes()
}

fn json_body(bytes: &[u8]) -> Value {
    let (signature, json) = std::str::from_utf8(bytes)
        .unwrap()
        .split_once('\n')
        .unwrap();
    assert_eq!(signature.trim_end(), "exchangeDigitalTimeSheet Save Data");
    serde_json::from_str(json).unwrap()
}

fn file(body: &Value) -> Vec<u8> {
    format!("\u{feff}exchangeDigitalTimeSheet Save Data\r\n{body}").into_bytes()
}

#[test]
fn sparse_schema_with_holds_marks_and_ticks_is_one_undoable_edit() {
    let (mut arena, picture, _, a, b) = scene(4);
    let before = state(&arena);
    let mut history = UndoStack::new();
    let edit = import(&arena, picture, EXAMPLE.as_bytes())
        .unwrap()
        .unwrap();
    assert_eq!(state(&arena), before);
    history.apply(&mut arena, edit).unwrap();
    let after = state(&arena);
    let seq = anim::timeline(&arena, picture).unwrap();
    let track = &seq.tracks[0];
    assert_eq!(anim::length(&arena, picture), 13);
    assert_eq!(
        anim::keys(track, seq.rate),
        [(0, Some(a)), (7, None), (10, Some(b))]
    );
    assert_eq!(anim::cel_at(track, seq.rate, 6), Some(a));
    assert_eq!(anim::cel_at(track, seq.rate, 9), None);
    assert_eq!(
        editing::track_labels(track),
        [(2, TrackLabel::InBetween), (6, TrackLabel::ReverseSheet)]
    );
    assert_eq!(Role::of(arena.get_by_id(a).unwrap()), Some(Role::Key));
    assert_eq!(Role::of(arena.get_by_id(b).unwrap()), Some(Role::Breakdown));
    let settings = setup::Settings::of(&arena, picture);
    assert_eq!(
        (settings.name.as_str(), settings.scene, settings.shot),
        ("Landing", 29, 3)
    );
    let (bytes, omitted) = export_with_report(&arena, picture).unwrap();
    assert_eq!(omitted, 0);
    let sheet = json_body(&bytes);
    assert_eq!(sheet["version"], 5);
    assert_eq!(sheet["header"], json!({"cut":"3","scene":"29"}));
    assert_eq!(
        sheet["timeTables"][0]["fields"][0]["tracks"][0]["frames"],
        json!([
            {"frame":0, "data":[{"id":0, "values":["1"]}, {"id":1, "values":["CEL_MARK_1"]}]},
            {"frame":2, "data":[{"id":0, "values":["SYMBOL_TICK_1"]}]},
            {"frame":6, "data":[{"id":0, "values":["SYMBOL_TICK_2"]}]},
            {"frame":7, "data":[{"id":0, "values":["SYMBOL_NULL_CELL"]}]},
            {"frame":10,"data":[{"id":0, "values":["2"]}, {"id":1, "values":["CEL_MARK_2"]}]}
        ])
    );
    assert!(import(&arena, picture, &bytes).unwrap().is_none());
    history.undo(&mut arena).unwrap();
    assert_eq!(state(&arena), before);
    history.redo(&mut arena).unwrap();
    assert_eq!(state(&arena), after);
}

#[test]
fn track_numbers_follow_layer_stack_not_sequence_or_input_order() {
    let (mut arena, picture, folder, a, b) = scene(100_000);
    let (mut edit, eyes, _) = anim::add_folder(&arena, picture, Some(folder));
    edit.apply(&mut arena).unwrap();
    Rename::new(eyes, "目 \"X\"").apply(&mut arena).unwrap();
    let (mut edit, blink) = anim::new_cel(&arena, picture, eyes, 99_998).unwrap();
    edit.apply(&mut arena).unwrap();
    let mut seq = anim::timeline(&arena, picture).unwrap().clone();
    seq.tracks.reverse();
    anim::set(picture, seq, "Order").apply(&mut arena).unwrap();
    let (bytes, _) = export_with_report(&arena, picture).unwrap();
    assert!(bytes.len() < 1024);
    let mut root = json_body(&bytes);
    let table = &mut root["timeTables"][0];
    assert_eq!(table["duration"], 100_000);
    assert_eq!(
        table["timeTableHeaders"][0]["names"],
        json!(["Body", "目 \"X\""])
    );
    table["fields"][0]["tracks"]
        .as_array_mut()
        .unwrap()
        .reverse();
    let mut seq = anim::timeline(&arena, picture).unwrap().clone();
    for row in &mut seq.tracks {
        row.clips_mut().clear();
    }
    anim::set(picture, seq, "Clear").apply(&mut arena).unwrap();
    import(&arena, picture, &file(&root))
        .unwrap()
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    let seq = anim::timeline(&arena, picture).unwrap();
    let find = |id| {
        seq.tracks
            .iter()
            .find(|t| anim::track_folder(t) == Some(id))
            .unwrap()
    };
    assert_eq!(
        anim::keys(find(folder), seq.rate),
        [(0, Some(a)), (1, Some(b))]
    );
    assert_eq!(anim::keys(find(eyes), seq.rate), [(99_998, Some(blink))]);
    assert_eq!(export_with_report(&arena, picture).unwrap().0, bytes);
}

#[test]
fn shorter_sheet_preserves_the_outside_hold_and_unmentioned_tracks() {
    let (mut arena, picture, _, a, b) = scene(20);
    let (mut edit, _, other) = anim::add_folder(&arena, picture, None);
    edit.apply(&mut arena).unwrap();
    let seq = anim::timeline(&arena, picture).unwrap();
    let other_before = seq.tracks[other].clone();
    let seq = editing::with_track_label(seq, 0, 15, Some(TrackLabel::ReverseSheet));
    anim::set(picture, seq, "Local tick")
        .apply(&mut arena)
        .unwrap();
    let mut root = json_body(EXAMPLE.as_bytes());
    let table = &mut root["timeTables"][0];
    table["duration"] = json!(6);
    table["fields"][0]["tracks"][0]["frames"] = json!([
        {"frame":0, "data":[{"id":0,"values":["1"]}]}
    ]);
    import(&arena, picture, &file(&root))
        .unwrap()
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    let seq = anim::timeline(&arena, picture).unwrap();
    assert_eq!(anim::length(&arena, picture), 20);
    assert_eq!(
        anim::keys(&seq.tracks[0], seq.rate),
        [(0, Some(a)), (6, Some(b))]
    );
    assert_eq!(
        editing::track_labels(&seq.tracks[0]),
        [(15, TrackLabel::ReverseSheet)]
    );
    assert_eq!(seq.tracks[other], other_before);
}

#[test]
fn unsupported_marks_warn_once_per_drawing_and_never_damage_native_data() {
    let (mut arena, picture, _, a, _) = scene(10);
    let mut seq = anim::timeline(&arena, picture).unwrap().clone();
    replace(
        &mut seq.tracks[0],
        seq.rate,
        10,
        picture,
        vec![(0, Some(a)), (4, Some(a))],
    );
    let seq = editing::with_track_label(&seq, 0, 4, Some(TrackLabel::ReverseSheet));
    let seq = editing::with_track_label(&seq, 0, 5, Some(TrackLabel::InBetweenDone));
    anim::set(picture, seq, "Mark")
        .then(SetProperty::new(a, drawing::PROPERTY, Role::Between.name()))
        .apply(&mut arena)
        .unwrap();
    let before = state(&arena);
    let (bytes, omitted) = export_with_report(&arena, picture).unwrap();
    assert_eq!(omitted, 2);
    let sheet = json_body(&bytes);
    assert_eq!(
        sheet["timeTables"][0]["fields"][0]["tracks"][0]["frames"],
        json!([
            {"frame":0, "data":[{"id":0, "values":["1"]}]},
            {"frame":4, "data":[{"id":0, "values":["1"]}, {"id":0, "values":["SYMBOL_TICK_2"]}]}
        ])
    );
    assert!(import(&arena, picture, &bytes).unwrap().is_none());
    assert_eq!(state(&arena), before);
}

#[test]
fn folder_cel_resolves_by_its_own_name_and_holds_its_own_role() {
    let (mut arena, picture, _, ink, _) = scene(13);
    let (mut edit, group) = doc::new_folder(&arena, picture, Some(ink), true);
    edit.apply(&mut arena).unwrap();
    Rename::new(group, "X").apply(&mut arena).unwrap();
    Rename::new(ink, "Inner").apply(&mut arena).unwrap();
    let example = |name: &str| EXAMPLE.replace(r#"["1"]"#, &format!(r#"["{name}"]"#));
    assert!(import(&arena, picture, example("Inner").as_bytes()).is_err());
    import(&arena, picture, example("X").as_bytes())
        .unwrap()
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    let seq = anim::timeline(&arena, picture).unwrap();
    assert_eq!(anim::cel_at(&seq.tracks[0], seq.rate, 2), Some(group));
    assert_eq!(Role::of(arena.get_by_id(group).unwrap()), Some(Role::Key));
    assert_eq!(Role::of(arena.get_by_id(ink).unwrap()), None);
    let (bytes, omitted) = export_with_report(&arena, picture).unwrap();
    assert_eq!(omitted, 0);
    assert!(import(&arena, picture, &bytes).unwrap().is_none());
}

#[test]
fn invalid_instructions_are_rejected_before_any_commit() {
    let (arena, picture, _, _, _) = scene(4);
    let before = state(&arena);
    for (from, to) in [
        ("Save Data", "Save"),
        ("0003", "10000"),
        (r#""version": 9"#, r#""version": "5""#),
        ("Body", "Missing"),
        (r#""trackNo": 0"#, r#""trackNo": 7"#),
        (r#""frame": 12"#, r#""frame": 13"#),
        (r#""frame": 12"#, r#""frame": 9"#),
        (r#""frame": 10"#, r#""frame": 0"#),
        (r#""duration": 13"#, r#""duration": 100001"#),
        (r#"["2"]"#, r#"["1"]"#),
        (r#"["2"]"#, r#"["Unknown"]"#),
        (r#"["2"]"#, r#"["2", "3"]"#),
        ("CEL_MARK_2", "CEL_MARK_9"),
        (r#""id": 1"#, r#""id": 2"#),
        (r#""fieldId": 5"#, r#""fieldId": 99"#),
    ] {
        let invalid = EXAMPLE.replace(from, to);
        assert_ne!(invalid, EXAMPLE);
        assert!(
            import(&arena, picture, invalid.as_bytes()).is_err(),
            "{from} to {to}"
        );
    }
    for kind in [3, 5] {
        let mut root = json_body(EXAMPLE.as_bytes());
        root["timeTables"][0]["fields"][1] = json!({"fieldId":kind, "tracks":[
            {"trackNo":0, "frames":[{"frame":0,"data":[{"id":0,"values":["Speaker", "Text"]}]}]}
        ]});
        assert!(import(&arena, picture, &file(&root)).is_err());
    }
    let mut root = json_body(EXAMPLE.as_bytes());
    let copy = root["timeTables"][0].clone();
    root["timeTables"].as_array_mut().unwrap().push(copy);
    assert!(import(&arena, picture, &file(&root)).is_err());
    assert_eq!(state(&arena), before);
}

#[test]
fn prevent_locked_or_ambiguous_assignments_and_reserved_names() {
    let (mut arena, picture, folder, a, b) = scene(4);
    for id in [folder, b] {
        SetProperty::new(id, picture::LOCKED, true)
            .apply(&mut arena)
            .unwrap();
        let before = state(&arena);
        assert!(import(&arena, picture, EXAMPLE.as_bytes()).is_err());
        assert!(export_with_report(&arena, picture).is_ok());
        assert_eq!(state(&arena), before);
        SetProperty::new(id, picture::LOCKED, false)
            .apply(&mut arena)
            .unwrap();
    }
    Rename::new(b, "1").apply(&mut arena).unwrap();
    assert!(export_with_report(&arena, picture).is_err());
    assert!(import(&arena, picture, EXAMPLE.as_bytes()).is_err());
    Rename::new(a, "SYMBOL_TICK_1").apply(&mut arena).unwrap();
    assert!(export_with_report(&arena, picture).is_err());
}

#[test]
fn protect_unrecognized_drawing_roles_and_planned_assignments() {
    let (mut arena, picture, _, a, _) = scene(5);
    SetProperty::new(a, drawing::PROPERTY, "future-role")
        .apply(&mut arena)
        .unwrap();
    assert!(import(&arena, picture, EXAMPLE.as_bytes()).is_err());
    assert!(export_with_report(&arena, picture).is_err());
    let mut seq = anim::timeline(&arena, picture).unwrap().clone();
    replace(&mut seq.tracks[0], seq.rate, 5, picture, vec![(0, None)]);
    seq.tracks[0].clips_mut()[0]
        .properties
        .set(editing::WANTED_CEL, "Awaiting ink");
    anim::set(picture, seq, "Plan").apply(&mut arena).unwrap();
    assert!(export_with_report(&arena, picture).is_err());
}
