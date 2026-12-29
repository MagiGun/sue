//! Original production-style fixtures based on the published CELSYS schema.

use super::*;
use CueKind::{Camera, Dialogue};
use editing::range::{Frames, sheet};

const MIXED: &[u8] = include_bytes!("mixed.xdts");
const HEADINGS: &[u8] = include_bytes!("headings.xdts");

fn reopen(arena: &Arena) -> Arena {
    let mut project = sue_core::SueFile::new();
    project.set_arena(arena);
    sue_core::SueFile::from_bytes(&project.to_bytes())
        .unwrap()
        .arena(&sue_model::registry())
        .unwrap()
}

fn cues_of(arena: &Arena, picture: EntityId) -> Cues {
    Cues::of(anim::timeline(arena, picture).unwrap()).unwrap()
}

fn load(arena: &mut Arena, picture: EntityId, bytes: &[u8]) {
    import(arena, picture, bytes)
        .unwrap()
        .unwrap()
        .apply(arena)
        .unwrap();
}

fn exported(arena: &Arena, picture: EntityId) -> Value {
    let (bytes, omitted) = export_with_report(arena, picture).unwrap();
    assert_eq!(omitted, 0);
    json_body(&bytes)["timeTables"][0].take()
}

#[test]
fn mixed_cut_and_reserved_headings_survive_drawing_edits_and_native_reopen() {
    for bytes in [MIXED, HEADINGS] {
        let (mut arena, picture, _, _, _) = scene(4);
        let mut history = UndoStack::new();
        let original = state(&arena);
        let change = import(&arena, picture, bytes).unwrap().unwrap();
        assert_eq!(original, state(&arena));
        history.apply(&mut arena, change).unwrap();
        let after = state(&arena);
        history.undo(&mut arena).unwrap();
        assert_eq!(original, state(&arena));
        history.redo(&mut arena).unwrap();
        assert_eq!(after, state(&arena));
        assert!(import(&arena, picture, bytes).unwrap().is_none());

        let mut arena = reopen(&arena);
        let before = cues_of(&arena, picture);
        assert_eq!(before.names(Dialogue), ["Guide"]);
        assert_eq!(before.names(Camera), ["Cam B"]);
        assert_eq!(
            before.cells(Dialogue, 0).count(),
            if bytes == MIXED { 2 } else { 0 }
        );
        let (change, _) = sheet::change(
            &arena,
            picture,
            &editing::Selection::dragged(vec![0], 3, 3),
            sheet::Command::Blank,
            &Frames::default(),
        )
        .unwrap();
        let mut history = UndoStack::new();
        history.apply(&mut arena, change.unwrap()).unwrap();
        assert_eq!(cues_of(&arena, picture), before);
        history.undo(&mut arena).unwrap();
        assert_eq!(exported(&arena, picture), json_body(bytes)["timeTables"][0]);
        history.redo(&mut arena).unwrap();

        let mut expected = json_body(bytes)["timeTables"][0].take();
        expected["fields"][0]["tracks"][0]["frames"]
            .as_array_mut()
            .unwrap()
            .push(json!({"frame":3,"data":[{"id":0,"values":[BLANK]}]}));
        assert_eq!(exported(&reopen(&arena), picture), expected);
    }
}

#[test]
fn metadata_and_camera_numbers_are_kept_on_the_exact_track_and_frame() {
    let (mut arena, picture, _, _, _) = scene(4);
    let mut document = json_body(MIXED);
    let table = &mut document["timeTables"][0];
    table["timeTableHeaders"][2] = json!({"fieldId":5, "names":["", "鏡", "鏡"], "vendor":42});
    let field = &mut table["fields"][2];
    field["extra"] = json!({"rgb":[2,3,5]});
    let track = &mut field["tracks"][0];
    track["trackNo"] = json!(2);
    track["note"] = json!("Guide only");
    track["frames"][0]["key"] = json!(true);
    track["frames"][1]["data"][0] = json!({"id":0, "mode":"manual",
        "values":[HOLD,"-0.500","", "099.000", "+2.5", "32","18"]});
    track["frames"]
        .as_array_mut()
        .unwrap()
        .push(json!({"frame":3,"data":[],"tag":1}));
    load(&mut arena, picture, &file(&document));
    let mut arena = reopen(&arena);
    let mut expected = document["timeTables"][0].take();
    assert_eq!(exported(&arena, picture), expected);
    assert!(cues_of(&arena, picture).cell(Camera, 0, 1).is_none());
    let before = state(&arena);
    let values = [HOLD.to_owned(), "0.125".into(), String::new()];
    let change = set_cue(&arena, picture, Camera, 2, 2, &values)
        .unwrap()
        .unwrap();
    let mut history = UndoStack::new();
    history.apply(&mut arena, change).unwrap();
    expected["fields"][2]["tracks"][0]["frames"][1]["data"][0]["values"] = json!(values);
    assert_eq!(exported(&arena, picture), expected);
    assert!(
        set_cue(&arena, picture, Camera, 2, 2, &values)
            .unwrap()
            .is_none()
    );
    assert!(set_cue(&arena, picture, Camera, 2, 2, &[]).is_err());
    assert!(
        editing::try_shift_tracks(anim::timeline(&arena, picture).unwrap(), 1, -1, 3, None)
            .is_err()
    );
    history.undo(&mut arena).unwrap();
    assert_eq!(state(&arena), before);
}

#[test]
fn explicit_table_selection_never_imports_neighboring_tracks() {
    let (mut arena, picture, _, _, _) = scene(4);
    let mut book = json_body(MIXED);
    let other = json!({"name":"Turn","duration":8,"timeTableHeaders":[
        {"fieldId":5,"names":["Cam A","Cam B"]}]});
    book["timeTables"].as_array_mut().unwrap().push(other);
    let bytes = file(&book);
    let entries = tables(&bytes).unwrap();
    assert_eq!(entries[0].name, entries[1].name);
    assert_eq!((entries[0].duration, entries[1].duration), (4, 8));
    let before = state(&arena);
    assert!(import(&arena, picture, &bytes).is_err());
    assert!(import_table(&arena, picture, &bytes, 2).is_err());
    let change = import_table(&arena, picture, &bytes, 1).unwrap().unwrap();
    assert_eq!(state(&arena), before);
    let original = anim::timeline(&arena, picture).unwrap().tracks.clone();
    let mut history = UndoStack::new();
    history.apply(&mut arena, change).unwrap();
    let cues = cues_of(&arena, picture);
    assert_eq!(anim::length(&arena, picture), 8);
    assert_eq!(anim::timeline(&arena, picture).unwrap().tracks, original);
    assert!(cues.names(Dialogue).is_empty());
    assert_eq!(cues.names(Camera), ["Cam A", "Cam B"]);
    assert_eq!(cues.cells(Camera, 0).count(), 0);
    history.undo(&mut arena).unwrap();
    assert_eq!(state(&arena), before);
}

#[test]
fn a_shorter_overlay_keeps_the_suffix_and_unmentioned_tracks() {
    let (mut arena, picture, _, _, _) = scene(4);
    load(&mut arena, picture, MIXED);
    let incoming = json!({"version":10, "timeTables":[{
        "duration":1,"name":"Turn","timeTableHeaders":[{"fieldId":3,"names":["Guide"]}],
        "fields":[{"fieldId":3,"tracks":[{"trackNo":0,"frames":[
            {"frame":0,"data":[{"id":0,"values":["先生","次へ"]}]}
        ]}]}]
    }]});
    let original = cues_of(&arena, picture);
    load(&mut arena, picture, &file(&incoming));
    let cues = cues_of(&arena, picture);
    assert_eq!(anim::length(&arena, picture), 4);
    assert_eq!(cues.cell(Dialogue, 0, 0).unwrap(), ["先生", "次へ"]);
    assert_eq!(cues.cell(Dialogue, 0, 1), original.cell(Dialogue, 0, 0));
    assert!(cues.cells(Camera, 0).eq(original.cells(Camera, 0)));
    assert!(import(&arena, picture, &file(&incoming)).unwrap().is_none());
}

#[test]
fn shift_cues_only_with_the_whole_timeline_and_protect_the_end_of_a_cut() {
    let (mut arena, picture, _, _, _) = scene(4);
    load(&mut arena, picture, MIXED);
    let sequence = anim::timeline(&arena, picture).unwrap();
    let original = Cues::of(sequence).unwrap();
    assert!(check_duration(sequence, 2).is_err());
    assert!(anim::edit_timeline(&arena, picture, 24, 2).is_none());
    assert!(anim::edit_timeline(&arena, picture, 24, 3).is_some());
    let selected = editing::try_shift_tracks(sequence, 0, 1, 4, Some(&[0])).unwrap();
    assert_eq!(Cues::of(&selected).unwrap(), original);
    let moved = editing::try_shift_tracks(sequence, 0, 2, 6, None).unwrap();
    let cues = Cues::of(&moved).unwrap();
    assert_eq!(cues.cells(Dialogue, 0).count(), 4);
    assert_eq!(cues.cell(Dialogue, 0, 2).unwrap(), [HOLD]);
    assert_eq!(cues.cell(Camera, 0, 3), original.cell(Camera, 0, 1));
    let back = editing::try_shift_tracks(&moved, 0, -2, 4, None).unwrap();
    assert_eq!(Cues::of(&back).unwrap(), original);
    let removed = editing::try_shift_tracks(sequence, 0, -1, 3, None).unwrap();
    let cues = Cues::of(&removed).unwrap();
    assert_eq!(cues.cell(Camera, 0, 1), original.cell(Camera, 0, 1));
    assert_eq!(cues.cells(Dialogue, 0).count(), 1);
    assert_eq!(cues_of(&arena, picture), original);
}

#[test]
fn cue_edits_follow_their_own_timeline() {
    let (mut arena, picture, _, _, _) = scene(4);
    let original = state(&arena);
    let mut history = UndoStack::new();
    let heading = set_heading(&arena, picture, Dialogue, 0, "Speaker")
        .unwrap()
        .unwrap();
    history.apply(&mut arena, heading).unwrap();
    assert!(
        set_heading(&arena, picture, Dialogue, 0, "Speaker")
            .unwrap()
            .is_none()
    );
    for (at, values) in [
        (0, vec!["Pax".to_owned(), "Hey!\nWhat?".to_owned()]),
        (1, vec![HOLD.to_owned()]),
        (0, vec![]),
    ] {
        let change = set_cue(&arena, picture, Dialogue, 0, at, &values)
            .unwrap()
            .unwrap();
        history.apply(&mut arena, change).unwrap();
    }
    let active = cues_of(&arena, picture);
    assert!(active.cell(Dialogue, 0, 0).is_none());
    assert_eq!(active.cell(Dialogue, 0, 1).unwrap(), ["Pax", "Hey!\nWhat?"]);
    let other = setup::create_timeline(&arena, picture, 24, 12, &setup::Settings::named("Other"));
    history.apply(&mut arena, other).unwrap();
    assert_eq!(cues_of(&arena, picture), Cues::default());
    let aside = setup::timelines(&arena, picture)
        .into_iter()
        .find_map(|e| e.aside)
        .unwrap();
    let swap = setup::switch_timeline(&arena, picture, aside).unwrap();
    history.apply(&mut arena, swap).unwrap();
    assert_eq!(cues_of(&reopen(&arena), picture), active);
    for _ in 0..6 {
        history.undo(&mut arena).unwrap();
    }
    assert_eq!(state(&arena), original);
}

#[test]
fn malformed_cues_and_unsupported_payloads_leave_the_project_intact() {
    let (mut arena, picture, _, _, _) = scene(4);
    load(&mut arena, picture, MIXED);
    let original = state(&arena);
    for (path, value) in [
        ("/timeTableHeaders/1/fieldId", json!(5)),
        ("/timeTableHeaders/2/names", json!([null])),
        ("/fields/1/fieldId", json!(6)),
        ("/fields/1/tracks/0/trackNo", json!(1)),
        ("/fields/2/tracks/0/frames/0/frame", json!(4)),
        ("/fields/2/tracks/0/frames/0/frame", json!(2)),
        ("/fields/1/tracks/0/frames/0/data/0/id", json!(1)),
        ("/fields/1/tracks/0/frames/0/data/0/values", json!([])),
        (
            "/fields/1/tracks/0/frames/0/data/0/values",
            json!(["A", "B", "C"]),
        ),
        (
            "/fields/2/tracks/0/frames/0/data/0/values",
            json!(["A", "B", "C", "D", "E", "F", "G", "H"]),
        ),
        ("/fields/2/tracks/0/frames/0/data/0/values", json!(["A", 0])),
        ("/fields/1/tracks/0/frames/0/data/0/values", json!([HOLD])),
        (
            "/fields/1/tracks/0/frames/0/data",
            json!([{"id":0,"values":["A"]},{"id":0,"values":["B"]}]),
        ),
    ] {
        let mut bad = json_body(MIXED);
        *bad["timeTables"][0].pointer_mut(path).unwrap() = value;
        assert!(import(&arena, picture, &file(&bad)).is_err(), "{path}");
    }
    let mut bad = json_body(MIXED);
    bad["timeTables"][0]["fields"][0]["opaque"] = json!([100]);
    assert!(import(&arena, picture, &file(&bad)).is_err());
    assert!(set_heading(&arena, picture, Camera, 2, "Gap").is_err());
    assert!(set_cue(&arena, picture, Camera, 0, 4, &["Beyond".into()]).is_err());
    assert!(set_cue(&arena, picture, Dialogue, 0, 0, &[HOLD.into()]).is_err());
    assert_eq!(state(&arena), original);
    let mut broken = anim::timeline(&arena, picture).unwrap().clone();
    broken.properties.set(
        cues::PROPERTY,
        r#"{"v":99,"timeTableHeaders":[],"fields":[]}"#,
    );
    anim::set(picture, broken, "Unknown")
        .apply(&mut arena)
        .unwrap();
    let before = state(&arena);
    assert!(export_with_report(&arena, picture).is_err());
    assert!(import(&arena, picture, MIXED).is_err());
    assert!(set_heading(&arena, picture, Camera, 0, "Changed").is_err());
    assert_eq!(state(&arena), before);
}

#[test]
fn structural_budget_counts_json_and_ignores_escaped_dialogue() {
    let nested = "{}, ".repeat(240_001);
    assert!(read::check_size(&nested).is_err());
    let quoted = serde_json::to_string(&format!("An escape \" {nested}")).unwrap();
    assert!(read::check_size(&quoted).is_ok());
}
