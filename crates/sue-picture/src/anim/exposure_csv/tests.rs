use super::*;
use crate::{anim, doc};
use sue_core::{ReversibleTransaction, UndoStack, txn::Rename};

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
    let folder = track_folder(&timeline(&arena, picture).unwrap().tracks[0]).unwrap();
    Rename::new(folder, "Body").apply(&mut arena).unwrap();
    let (mut edit, a) = anim::new_cel(&arena, picture, folder, 0).unwrap();
    edit.apply(&mut arena).unwrap();
    let (mut edit, b) = anim::new_cel(&arena, picture, folder, 1).unwrap();
    edit.apply(&mut arena).unwrap();
    (arena, picture, folder, a, b)
}

fn clear_keys(arena: &mut Arena, picture: EntityId) {
    let mut sequence = timeline(arena, picture).unwrap().clone();
    sequence.tracks[0].clips_mut().clear();
    anim::set(picture, sequence, "Clear").apply(arena).unwrap();
}

fn apply(arena: &mut Arena, picture: EntityId, bytes: &[u8]) {
    from_sheet_csv(arena, picture, bytes)
        .unwrap()
        .unwrap()
        .apply(arena)
        .unwrap();
}

fn state(arena: &Arena) -> Vec<u8> {
    let mut writer = sue_core::codec::Writer::new();
    arena.encode(&mut writer);
    writer.into_bytes()
}

#[test]
fn exposure_sheets_write_and_read_as_csv() {
    let (mut arena, picture, folder, a, b) = scene(5);
    Rename::new(folder, "Body, front")
        .apply(&mut arena)
        .unwrap();
    // Sue's earlier LF exports used lowercase x for a blank and
    // an empty cell for a hold. Keep those files byte-exact.
    let original = "Frame,\"Body, front\"\n1,1\n2,\n3,x\n4,2\n5,\n";
    apply(&mut arena, picture, original.as_bytes());
    let data = sheet_csv(&arena, picture).unwrap();
    assert_eq!(data, original.as_bytes());
    assert!(from_sheet_csv(&arena, picture, &data).unwrap().is_none());
    clear_keys(&mut arena, picture);
    apply(&mut arena, picture, &data);
    let seq = timeline(&arena, picture).unwrap();
    assert_eq!(
        anim::sheet(&seq.tracks[0], seq.rate, 5),
        vec![Some(Some(a)), None, Some(None), Some(Some(b)), None]
    );
    assert_eq!(length(&arena, picture), 5);
}

#[test]
fn unchanged_blank_keeps_the_planned_drawing_when_another_cell_changes() {
    let (mut arena, picture, _, _, _) = scene(5);
    apply(&mut arena, picture, b"Frame,Body\n1,1\n3,x\n");
    let mut seq = timeline(&arena, picture).unwrap().clone();
    seq.tracks[0].clips_mut()[1]
        .properties
        .set(anim::editing::WANTED_CEL, "future");
    anim::set(picture, seq, "Plan").apply(&mut arena).unwrap();
    apply(&mut arena, picture, b"Frame,Body\n1,2\n3,x\n");
    let seq = timeline(&arena, picture).unwrap();
    assert_eq!(
        anim::editing::wanted_cels(&seq.tracks[0], seq.rate),
        [(2, "future".to_owned())]
    );
}

#[test]
fn sparse_numbers_replace_selected_keys_only_and_extend_length_in_one_undo_step() {
    let (mut arena, picture, _, a, b) = scene(5);
    let (mut add, other, track) = anim::add_folder(&arena, picture, None);
    add.apply(&mut arena).unwrap();
    let (mut add, _) = anim::new_cel(&arena, picture, other, 0).unwrap();
    add.apply(&mut arena).unwrap();
    let mut seq = timeline(&arena, picture).unwrap().clone();
    seq.tracks[0].clips_mut()[0].id = 12;
    seq.tracks[0].clips_mut()[0]
        .properties
        .set("sheet.note", "key pose");
    let untouched = seq.tracks[track].clone();
    anim::set(picture, seq, "Mark").apply(&mut arena).unwrap();
    let before = state(&arena);
    // Deliberately out of order. Frame 2 originally showed b but is
    // skipped, so frame 1 holds right up to the blank on frame 4.
    let csv = "\u{feff}Frame,Body\r\n1,1\r\n8,2\r\n4,x\r\n10,\r\n";
    let edit = from_sheet_csv(&arena, picture, csv.as_bytes())
        .unwrap()
        .unwrap();
    assert_eq!(state(&arena), before);
    let mut history = UndoStack::new();
    history.apply(&mut arena, edit).unwrap();
    let after = state(&arena);
    let seq = timeline(&arena, picture).unwrap();
    let first = &seq.tracks[0];
    assert_eq!(
        anim::keys(first, seq.rate),
        [(0, Some(a)), (3, None), (7, Some(b))]
    );
    assert_eq!(anim::cel_at(first, seq.rate, 2), Some(a));
    assert_eq!(anim::cel_at(first, seq.rate, 6), None);
    assert_eq!(first.clips()[0].id, 12);
    assert_eq!(
        first.clips()[0]
            .properties
            .get("sheet.note")
            .and_then(sue_core::Value::as_str),
        Some("key pose")
    );
    assert_eq!(seq.tracks[track], untouched);
    assert_eq!(length(&arena, picture), 10);
    history.undo(&mut arena).unwrap();
    assert_eq!(state(&arena), before);
    history.redo(&mut arena).unwrap();
    assert_eq!(state(&arena), after);
}

#[test]
fn quoted_names_folder_cels_and_literal_x_round_trip() {
    let (mut arena, picture, folder, ink, lower) = scene(6);
    let (mut edit, folder_cel) = doc::new_folder(&arena, picture, Some(ink), true);
    edit.apply(&mut arena).unwrap();
    Rename::new(folder_cel, "X").apply(&mut arena).unwrap();
    Rename::new(ink, "Inner").apply(&mut arena).unwrap();
    Rename::new(lower, "x").apply(&mut arena).unwrap();
    assert_eq!(doc::folder_of(&arena, folder_cel), Some(folder));
    assert_eq!(doc::folder_of(&arena, ink), Some(folder_cel));
    assert!(from_sheet_csv(&arena, picture, b"Frame,Body\n1,Inner\n").is_err());
    apply(
        &mut arena,
        picture,
        b"Frame,Body\n1,\"X\"\n2,'x\n3,x\n5,X\n",
    );
    let data = sheet_csv(&arena, picture).unwrap();
    assert_eq!(
        data.as_slice(),
        b"Frame,Body\n1,X\n2,'x\n3,x\n4,\n5,X\n6,\n"
    );
    clear_keys(&mut arena, picture);
    apply(&mut arena, picture, &data);
    let seq = timeline(&arena, picture).unwrap();
    assert_eq!(
        anim::keys(&seq.tracks[0], seq.rate),
        [
            (0, Some(folder_cel)),
            (1, Some(lower)),
            (2, None),
            (4, Some(folder_cel))
        ]
    );

    Rename::new(folder, "Line, \"A\"\n pass")
        .apply(&mut arena)
        .unwrap();
    Rename::new(folder_cel, "  Snow, \"bright\"\r\n  ")
        .apply(&mut arena)
        .unwrap();
    Rename::new(lower, "'x").apply(&mut arena).unwrap();
    let data = sheet_csv(&arena, picture).unwrap();
    let text = std::str::from_utf8(&data).unwrap();
    assert!(text.contains("\"Line, \"\"A\"\"\n pass\"") && text.contains("2,''x"));
    clear_keys(&mut arena, picture);
    apply(&mut arena, picture, &data);
    assert_eq!(sheet_csv(&arena, picture).unwrap(), data);
}

#[test]
fn malformed_sheet_is_rejected_before_any_keys_change() {
    let (arena, picture, _, _, _) = scene(5);
    let before = state(&arena);
    for bytes in [
        &b""[..],
        b"Frame,Body\n",
        b"Frame\n1\n",
        b"Layer,Body\n1,1\n",
        b"Frame,Missing\n1,1\n",
        b"Frame,Body,Body\n1,1,1\n",
        b"Frame,Body\n1,2\n2,unknown\n",
        b"Frame,Body\n1,2\n8,X\n",
        b"Frame,Body\n2,1\n02,2\n",
        b"Frame,Body\n0,1\n",
        b"Frame,Body\n-2,1\n",
        b"Frame,Body\n+1,1\n",
        b"Frame,Body\n1.5,1\n",
        b"Frame,Body\n100001,1\n",
        b"Frame,Body\n1,\"broken",
        b"Frame,Body\n1,\"broken\"tail\n",
        b"Frame,Body\n1,1,2\n",
        b"Frame,Body\n1\n",
        b"Frame,Body\n1,1\0\n",
        b"Frame,Body\n1,\xff\n",
    ] {
        assert!(from_sheet_csv(&arena, picture, bytes).is_err(), "{bytes:?}");
        assert_eq!(state(&arena), before);
    }
}

#[test]
fn duplicate_names_and_locked_targets_reject_the_entire_sheet() {
    let (mut arena, picture, _, _, b) = scene(5);
    Rename::new(b, "1").apply(&mut arena).unwrap();
    assert!(from_sheet_csv(&arena, picture, b"Frame,Body\n1,1\n").is_err());
    assert!(sheet_csv(&arena, picture).is_err());
    Rename::new(b, "2").apply(&mut arena).unwrap();
    let (mut edit, other, index) = anim::add_folder(&arena, picture, None);
    edit.apply(&mut arena).unwrap();
    Rename::new(other, "Body").apply(&mut arena).unwrap();
    assert!(from_sheet_csv(&arena, picture, b"Frame,Body\n1,1\n").is_err());
    assert!(sheet_csv(&arena, picture).is_err());

    Rename::new(other, "Eyes").apply(&mut arena).unwrap();
    let (mut edit, _) = anim::new_cel(&arena, picture, other, 0).unwrap();
    edit.apply(&mut arena).unwrap();
    // The same drawing name in two different folders resolves locally.
    let csv = b"Frame,Body,Eyes\n1,2,1\n8,x,1\n";
    assert!(from_sheet_csv(&arena, picture, csv).unwrap().is_some());
    for locked in [false, true] {
        let mut seq = timeline(&arena, picture).unwrap().clone();
        seq.tracks[index].locked = locked;
        anim::set(picture, seq, "Lock")
            .then(SetProperty::new(other, sue_model::picture::LOCKED, !locked))
            .apply(&mut arena)
            .unwrap();
        let before = state(&arena);
        assert!(from_sheet_csv(&arena, picture, csv).is_err());
        assert_eq!(state(&arena), before);
        assert!(
            sheet_csv(&arena, picture).is_ok(),
            "locked artwork remains readable"
        );
        assert!(
            from_sheet_csv(&arena, picture, b"Frame,Body\n1,2\n")
                .unwrap()
                .is_some()
        );
    }
}

#[test]
fn spreadsheet_formulas_are_text_only_and_require_an_escape() {
    let (mut arena, picture, folder, a, b) = scene(2);
    Rename::new(a, "=1+2").apply(&mut arena).unwrap();
    Rename::new(b, " @sum").apply(&mut arena).unwrap();
    assert!(from_sheet_csv(&arena, picture, b"Frame,Body\n1,\"=1+2\"\n").is_err());
    assert!(from_sheet_csv(&arena, picture, b"Frame,Body\n1, @sum\n").is_err());
    Rename::new(folder, "-Body").apply(&mut arena).unwrap();
    let exported = sheet_csv(&arena, picture).unwrap();
    assert_eq!(exported.as_slice(), b"Frame,'-Body\n1,'=1+2\n2,' @sum\n");
    assert!(from_sheet_csv(&arena, picture, b"Frame,-Body\n1,'=1+2\n").is_err());
    clear_keys(&mut arena, picture);
    apply(&mut arena, picture, &exported);
    assert_eq!(sheet_csv(&arena, picture).unwrap(), exported);
}

#[test]
fn long_sparse_sheet_retains_final_duration_without_a_dense_grid() {
    let (mut arena, picture, _, _, _) = scene(100_000);
    for i in 1..10 {
        let (mut edit, folder, _) = anim::add_folder(&arena, picture, None);
        edit.apply(&mut arena).unwrap();
        Rename::new(folder, format!("Track {i}"))
            .apply(&mut arena)
            .unwrap();
    }
    let data = sheet_csv(&arena, picture).unwrap();
    let text = std::str::from_utf8(&data).unwrap();
    assert_eq!(text.lines().count(), 4);
    assert!(text.lines().last().unwrap().starts_with("100000,"));
    clear_keys(&mut arena, picture);
    SetProperty::new(picture, LENGTH, 2_i64)
        .apply(&mut arena)
        .unwrap();
    apply(&mut arena, picture, &data);
    assert_eq!(length(&arena, picture), 100_000);
    assert_eq!(sheet_csv(&arena, picture).unwrap(), data);
}
