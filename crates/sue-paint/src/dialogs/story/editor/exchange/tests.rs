use super::super::tests::{lettering_of, two_pages};
use super::*;
use sue_core::{EntityId, ReversibleTransaction, UndoStack};
use sue_model::picture;

fn exported(
    format: &DelimitedFormat,
    editor: &StoryEditor,
    arena: &Arena,
    languages: &str,
) -> Vec<Vec<String>> {
    let tags = table::targets(languages).unwrap();
    let bytes = table::export(format, editor, arena, &tags).unwrap();
    format.read_rows(&bytes).unwrap()
}

fn review(
    format: &DelimitedFormat,
    rows: &[Vec<String>],
    editor: &StoryEditor,
    arena: &Arena,
) -> Exchange {
    let mut exchange = Exchange::new(editor, arena);
    exchange.sheet = Some(Sheet::read(format, &format.write_rows(rows)).unwrap());
    exchange.review(editor, arena);
    exchange
}

#[test]
fn script_exchange_keeps_original_ink_readings_and_history_across_language_switches() {
    let (mut arena, pages, ids) = two_pages();
    let mut first = lettering_of(&arena, ids[0]);
    first.set_ruby(4..7, "reading, one");
    first.marks.add(sue_model::Mark::new(
        4..7,
        sue_model::mark_kind::ITALIC,
        true,
    ));
    lettering::retext(&arena, ids[0], &first, 320, 160)
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    let original = ids.map(|id| lettering_of(&arena, id));
    let pixels = |arena: &Arena| {
        doc::raster(arena, ids[0])
            .unwrap()
            .bytes()
            .unwrap()
            .to_vec()
    };
    let ink = pixels(&arena);
    let open = |arena: &Arena| StoryEditor::open(arena, Some(pages[0]), None).unwrap();
    let mut editor = open(&arena);
    let format = DelimitedFormat::csv();
    let mut rows = exported(&format, &editor, &arena, "Fr, pt-BR");
    assert_eq!(
        &rows[0][5..],
        ["draft:fr", "draft:pt-br", "base:fr", "base:pt-br"]
    );
    rows[1][5] = "Un renard".to_owned();
    rows[1][6] = "Uma raposa".to_owned();
    rows[2][5] = "Un cerf-volant".to_owned();
    // An editor can sort rows or reorder columns without changing their meaning.
    rows.swap(1, 2);
    for row in &mut rows {
        row.swap(0, 4);
        row.swap(2, 8);
    }
    let mut exchange = review(&format, &rows, &editor, &arena);
    assert_eq!(exchange.choices(), ["fr", "pt-br"]);
    exchange.proposals[0].selected = false;
    exchange.stage(&mut editor, &arena).unwrap();
    assert_eq!(editor.entries[0].draft.content, "Un renard");
    assert!(editor.entries[0].draft.ruby.is_empty());
    assert!(editor.entries[0].draft.marks.marks().is_empty());
    assert!(!editor.entries[1].changed());
    assert_eq!(ids.map(|id| lettering_of(&arena, id)), original);
    assert_eq!(pixels(&arena), ink);
    let mut history = UndoStack::new();
    let edit = editor.edits(&arena).unwrap().unwrap();
    history.apply(&mut arena, edit).unwrap();
    assert_eq!(history.depth(), 1);
    let entity = arena.get_by_id(ids[0]).unwrap();
    assert_eq!(entity.property(ACTIVE).and_then(Value::as_str), Some("fr"));
    assert_eq!(
        entity.property(SOURCE).and_then(Value::as_str),
        Some("red fox red")
    );
    assert!(entity.property(&words_key("fr")).is_none());
    assert!(entity.property(&words_key("pt-br")).is_none());
    assert_eq!(lettering_of(&arena, ids[0]).content, "Un renard");
    assert_eq!(lettering_of(&arena, ids[1]), original[1]);
    assert_ne!(pixels(&arena), ink);
    let (mut make_flat, flat_id) = doc::rasterize(&arena, pages[0], ids[0]).unwrap();
    let mut copy = arena.clone();
    make_flat.apply(&mut copy).unwrap();
    let flat = copy.get_by_id(flat_id).unwrap();
    assert!(flat.property(ACTIVE).is_none());
    assert!(flat.property(SOURCE).is_none());
    assert!(flat.property(&ruby_key("")).is_none());
    assert!(flat.property(&marks_key("")).is_none());
    assert!(flat.property("text.content").is_none());
    make_flat.revert(&mut copy).unwrap();
    assert_eq!(lettering_of(&copy, ids[0]).content, "Un renard");
    assert_eq!(
        copy.get_by_id(ids[0])
            .unwrap()
            .property(SOURCE)
            .and_then(Value::as_str),
        Some("red fox red")
    );
    assert!(history.undo(&mut arena).unwrap());
    assert_eq!(ids.map(|id| lettering_of(&arena, id)), original);
    assert_eq!(pixels(&arena), ink);
    assert!(arena.get_by_id(ids[0]).unwrap().property(SOURCE).is_none());
    assert!(history.redo(&mut arena).unwrap());
    // A second column can still be accepted from the same file. A
    // changed French draft cannot overwrite the translation we just kept.
    let mut editor = open(&arena);
    let mut exchange = review(&format, &rows, &editor, &arena);
    assert_eq!(exchange.proposals[1].state, State::Stale);
    exchange.chosen = 1;
    exchange.review(&editor, &arena);
    assert_eq!(exchange.proposals[0].state, State::NoDraft);
    exchange.stage(&mut editor, &arena).unwrap();
    let edit = editor.edits(&arena).unwrap().unwrap();
    history.apply(&mut arena, edit).unwrap();
    assert_eq!(lettering_of(&arena, ids[0]).content, "Uma raposa");
    let mut editor = open(&arena);
    let current = exported(&format, &editor, &arena, "fr, pt-br");
    assert_eq!(
        &current[1][4..7],
        ["red fox red", "Un renard", "Uma raposa"]
    );
    let exchange = Exchange::new(&editor, &arena);
    assert_eq!(exchange.choices(), ["", "fr", "pt-br"]);
    exchange.stage(&mut editor, &arena).unwrap();
    let edit = editor.edits(&arena).unwrap().unwrap();
    history.apply(&mut arena, edit).unwrap();
    assert_eq!(ids.map(|id| lettering_of(&arena, id)), original);
    assert_eq!(pixels(&arena), ink);
    let entity = arena.get_by_id(ids[0]).unwrap();
    assert!(entity.property(SOURCE).is_none());
    assert!(entity.property(ACTIVE).is_none());
    assert_eq!(
        entity.property(&words_key("fr")).and_then(Value::as_str),
        Some("Un renard")
    );
    assert_eq!(
        entity.property(&words_key("pt-br")).and_then(Value::as_str),
        Some("Uma raposa")
    );
    assert!(history.undo(&mut arena).unwrap());
    assert_eq!(lettering_of(&arena, ids[0]).content, "Uma raposa");
}

#[test]
fn script_exchange_guards_against_wrong_layers_locks_and_pending_edits() {
    let (mut arena, pages, ids) = two_pages();
    let (mut folder, parent) = doc::new_folder(&arena, pages[1], Some(ids[1]), true);
    folder.apply(&mut arena).unwrap();
    let mut editor = StoryEditor::open(&arena, Some(pages[0]), None).unwrap();
    let format = DelimitedFormat::tsv();
    let mut rows = exported(&format, &editor, &arena, "");
    assert_eq!(rows[0][5], "draft:translation");
    rows[1][5] = "first".to_owned();
    rows[2][5] = "second".to_owned();
    let mut wrong = rows.clone();
    wrong[1][2] = pages[1].to_string();
    wrong[2][3] = EntityId::new().to_string();
    let exchange = review(&format, &wrong, &editor, &arena);
    assert_eq!(exchange.proposals[0].state, State::Stale);
    assert_eq!(exchange.proposals[1].state, State::Other);
    assert!(exchange.stage(&mut editor, &arena).is_err());
    wrong = rows.clone();
    wrong[1][4].push('!');
    editor.entries[1].draft.content = "typing".to_owned();
    let exchange = review(&format, &wrong, &editor, &arena);
    assert_eq!(exchange.proposals[0].state, State::Stale);
    assert_eq!(exchange.proposals[1].state, State::Editing);
    assert_eq!(exported(&format, &editor, &arena, "")[2][4], "A red kite");
    editor.entries[1].reset();
    let exchange = review(&format, &rows, &editor, &arena);
    assert!(exchange.proposals.iter().all(|row| row.selected));
    // Even a folder locked after the review invalidates the whole batch.
    doc::set(parent, picture::LOCKED, true)
        .apply(&mut arena)
        .unwrap();
    assert!(exchange.stage(&mut editor, &arena).is_err());
    assert!(editor.entries.iter().all(|entry| !entry.changed()));
    let exchange = review(&format, &rows, &editor, &arena);
    assert_eq!(exchange.proposals[1].state, State::Locked);
    exchange.stage(&mut editor, &arena).unwrap();
    assert_eq!(editor.entries[0].draft.content, "first");
    assert!(!editor.entries[1].changed());
    editor.entries[0].reset();
    assert!(editor.edits(&arena).unwrap().is_none());
}

#[test]
fn script_exchange_handles_quotes_multiline_unicode_and_spreadsheet_prefixes() {
    let (arena, pages, _) = two_pages();
    let mut editor = StoryEditor::open(&arena, Some(pages[0]), None).unwrap();
    for format in [DelimitedFormat::csv(), DelimitedFormat::tsv()] {
        for source in [
            "=SUM(A1)",
            " @name",
            "+1",
            "-1",
            "'literal",
            "'=text",
            "\ttext",
            "花\n\"hello\",\tfox",
        ] {
            editor.entries[0].original = source.to_owned();
            let rows = exported(&format, &editor, &arena, "fr");
            if !source.starts_with('花') {
                assert_eq!(rows[1][4], format!("'{source}"));
            }
            let mut bytes = b"\xef\xbb\xbf".to_vec();
            bytes.extend_from_slice(&format.write_rows(&rows));
            let sheet = Sheet::read(&format, &bytes).unwrap();
            assert_eq!(sheet.rows[0].source, source);
        }
    }
}

#[test]
fn script_exchange_rejects_ambiguous_or_malformed_records() {
    let (arena, pages, _) = two_pages();
    let editor = StoryEditor::open(&arena, Some(pages[0]), None).unwrap();
    let format = DelimitedFormat::csv();
    let rows = exported(&format, &editor, &arena, "fr, en");
    let rejected = |rows: &[Vec<String>]| Sheet::read(&format, &format.write_rows(rows)).is_err();
    for invalid in ["fr, FR", "fr,", "/en", "-fr", "a--b", "es:mx", "0"] {
        assert!(table::targets(invalid).is_err());
    }
    assert!(rejected(&rows[..1]));
    let mut duplicate = rows.clone();
    duplicate.push(rows[1].clone());
    assert!(rejected(&duplicate));
    for (row, column, bad) in [
        (0, 0, "page_id"),
        (0, 4, "words"),
        (0, 6, "draft:FR"),
        (0, 8, "base:de"),
        (1, 2, "missing"),
        (2, 3, "00000000-0000-0000-0000-000000000000"),
    ] {
        let mut wrong = rows.clone();
        wrong[row][column] = bad.to_owned();
        assert!(rejected(&wrong));
    }
    let mut short = rows.clone();
    short[2].pop();
    assert!(rejected(&short));
    let mut long = rows.clone();
    long[1][5] = "a".repeat(65_537);
    assert!(rejected(&long));
    let mut bytes = format.write_rows(&rows);
    bytes.extend_from_slice(b"\"unfinished");
    assert!(Sheet::read(&format, &bytes).is_err());
    for bad in [0, 0xff] {
        let mut bytes = format.write_rows(&rows);
        let index = bytes.len() / 2;
        bytes[index] = bad;
        assert!(Sheet::read(&format, &bytes).is_err());
    }
}
