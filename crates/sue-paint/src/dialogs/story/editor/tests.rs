use super::*;
use sue_core::{Relation, ReversibleTransaction, UndoStack};
use sue_model::picture;

fn add_text(arena: &mut Arena, page: EntityId, content: &str) -> EntityId {
    let mut text = Lettering::new([12.0, 38.0], [12, 58, 92]);
    text.content = content.to_owned();
    text.size = 18.0;
    text.style.bold = true;
    text.tracking = 0.02;
    let layer = lettering::text_layer(&text, 320, 160).unwrap();
    let id = layer.id();
    let order = arena.relations().next_order(page, CHILD);
    arena.insert(layer);
    arena
        .relate(Relation::new(page, CHILD, id).ordered(order))
        .unwrap();
    id
}

pub(super) fn two_pages() -> (Arena, Vec<EntityId>, [EntityId; 2]) {
    let mut arena = Arena::new();
    let spec = doc::NewPicture {
        width: 320,
        height: 160,
        ..Default::default()
    };
    let (mut create, _, pages) = story::create(&spec, 2, "Letters", true).unwrap();
    create.apply(&mut arena).unwrap();
    let first = add_text(&mut arena, pages[0], "red fox red");
    let second = add_text(&mut arena, pages[1], "A red kite");
    (arena, pages, [first, second])
}

pub(super) fn lettering_of(arena: &Arena, id: EntityId) -> Lettering {
    Lettering::of(arena.get_by_id(id).unwrap()).unwrap()
}

#[test]
fn replace_all_and_revert_move_inline_marks_with_each_word() {
    let (mut arena, pages, ids) = two_pages();
    let mut first = lettering_of(&arena, ids[0]);
    first.marks.add(sue_model::Mark::new(
        4..7,
        sue_model::mark_kind::BOLD,
        false,
    ));
    first.marks.add(sue_model::Mark::new(
        8..11,
        sue_model::mark_kind::ITALIC,
        true,
    ));
    lettering::retext(&arena, ids[0], &first, 320, 160)
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    let mut editor = StoryEditor::open(&arena, Some(pages[0]), Some(ids[0])).unwrap();
    editor.find = "red".into();
    editor.replacement = "rosé".into();
    editor.replace(true);
    let changed = &editor.entries[0].draft;
    assert_eq!(changed.content, "rosé fox rosé");
    let styles = changed
        .runs()
        .into_iter()
        .map(|(range, style)| (&changed.content[range], style.bold, style.italic))
        .collect::<Vec<_>>();
    assert_eq!(
        styles,
        [
            ("rosé ", true, false),
            ("fox", false, false),
            (" ", true, false),
            ("rosé", true, true)
        ]
    );
    editor.undo_replacement();
    assert_eq!(editor.entries[0].draft, first);
    editor.replace(true);
    editor.entries[0].reset();
    assert_eq!(editor.entries[0].draft, first);
}

#[test]
fn story_editor_drafts_replace_and_revert_before_one_exact_undo_step() {
    let (mut arena, pages, ids) = two_pages();
    let mut editor = StoryEditor::open(&arena, Some(pages[1]), None).unwrap();
    assert_eq!(editor.current, 1);
    editor.find = "red".to_owned();
    editor.replacement = "amber".to_owned();
    editor.navigate(false);
    assert_eq!(editor.current, 0);
    assert_eq!(editor.entries[0].matches(&editor.find), 2);
    editor.replace(false);
    assert_eq!(editor.entries[0].draft.content, "amber fox amber");
    assert_eq!(editor.entries[1].draft.content, "A red kite");
    editor.navigate(true);
    assert_eq!(editor.current, 1);
    editor.undo_replacement();
    assert!(editor.edits(&arena).unwrap().is_none());
    editor.replace(true);
    editor.entries[0].reset();
    assert!(!editor.entries[0].changed());
    assert!(editor.entries[1].changed());
    editor.replace(true);
    let before = ids.map(|id| lettering_of(&arena, id));
    assert_eq!(before[0].content, "red fox red");
    let pixels =
        |arena: &Arena| ids.map(|id| doc::raster(arena, id).unwrap().bytes().unwrap().to_vec());
    let original_pixels = pixels(&arena);
    let mut history = UndoStack::new();
    let edit = editor.edits(&arena).unwrap().unwrap();
    history.apply(&mut arena, edit).unwrap();
    assert_eq!(history.depth(), 1);
    let after = ids.map(|id| lettering_of(&arena, id));
    assert_eq!(after[0].content, "amber fox amber");
    assert_eq!(after[1].content, "A amber kite");
    assert_eq!(after[1].style, before[1].style);
    assert_eq!(after[1].at, before[1].at);
    let changed_pixels = pixels(&arena);
    assert_ne!(changed_pixels, original_pixels);
    assert!(history.undo(&mut arena).unwrap());
    assert_eq!(ids.map(|id| lettering_of(&arena, id)), before);
    assert_eq!(pixels(&arena), original_pixels);
    assert!(history.redo(&mut arena).unwrap());
    assert_eq!(ids.map(|id| lettering_of(&arena, id)), after);
    assert_eq!(pixels(&arena), changed_pixels);
}

#[test]
fn story_editor_does_not_touch_locked_layers_or_children_of_locked_folders() {
    let (mut arena, pages, ids) = two_pages();
    let free = add_text(&mut arena, pages[1], "red sparrow");
    let (mut folder, parent) = doc::new_folder(&arena, pages[1], Some(ids[1]), true);
    folder.apply(&mut arena).unwrap();
    for protected in [ids[0], parent] {
        doc::set(protected, picture::LOCKED, true)
            .apply(&mut arena)
            .unwrap();
    }
    let mut editor = StoryEditor::open(&arena, Some(pages[1]), Some(free)).unwrap();
    assert_eq!(editor.entries[editor.current].layer, free);
    assert_eq!(editor.entries.iter().filter(|row| row.locked).count(), 2);
    editor.find = "red".to_owned();
    editor.replacement = "blue".to_owned();
    editor.replace(true);
    editor
        .edits(&arena)
        .unwrap()
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    assert_eq!(lettering_of(&arena, ids[0]).content, "red fox red");
    assert_eq!(lettering_of(&arena, ids[1]).content, "A red kite");
    assert_eq!(lettering_of(&arena, free).content, "blue sparrow");
    assert!(lettering::retext(&arena, ids[1], &lettering_of(&arena, free), 320, 160).is_none());
}

#[test]
fn story_editor_revalidates_before_modifying_any_page() {
    let (mut arena, pages, ids) = two_pages();
    let mut editor = StoryEditor::open(&arena, Some(pages[0]), None).unwrap();
    editor.find = "red".to_owned();
    editor.replacement = "green".to_owned();
    editor.replace(true);
    doc::set(ids[1], picture::X, 123_i64)
        .apply(&mut arena)
        .unwrap();
    assert!(matches!(editor.edits(&arena), Err(1)));
    assert_eq!(lettering_of(&arena, ids[0]).content, "red fox red");
    editor.entries[1].reset();
    editor
        .edits(&arena)
        .unwrap()
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    assert_eq!(lettering_of(&arena, ids[0]).content, "green fox green");
    assert_eq!(lettering_of(&arena, ids[1]).content, "A red kite");
}

#[test]
fn story_editor_replacement_preserves_readings_between_unicode_matches() {
    let mut text = Lettering::new([0.0; 2], [0; 3]);
    text.content = "花 Tokyo 花 Kyoto".to_owned();
    text.set_ruby(0..1, "flower");
    text.set_ruby(2..7, "tokyo");
    text.set_ruby(10..15, "kyoto");
    text.replace_words("花", "a rose");
    assert_eq!(text.content, "a rose Tokyo a rose Kyoto");
    assert_eq!(text.ruby.len(), 2);
    assert_eq!(text.ruby[0].range, 7..12);
    assert_eq!(text.ruby[1].range, 20..25);
    text.replace_words("a rose ", "");
    assert_eq!(text.ruby[0].range, 0..5);
    assert_eq!(text.ruby[1].range, 6..11);
    text.replace_words("", "unused");
    assert_eq!(text.content, "Tokyo Kyoto");
}

#[test]
fn story_editor_warns_on_clipping_offset_and_missing_characters() {
    let (mut arena, pages, ids) = two_pages();
    doc::set(ids[0], picture::X, -100_i64)
        .apply(&mut arena)
        .unwrap();
    let mut editor = StoryEditor::open(&arena, Some(pages[0]), None).unwrap();
    assert!(editor.entries[0].clipped());
    editor.select(1);
    assert!(!editor.entries[1].clipped());
    let entry = &mut editor.entries[1];
    entry.draft.content = "W".repeat(45);
    entry.updated();
    assert!(entry.clipped());
    entry.draft.content = "A \u{10ffff}".to_owned();
    entry.updated();
    assert!(entry.needs_review());
    assert_eq!(entry.measured.unwrap().missing, 1);
    entry.reset();
    assert!(!entry.needs_review());
}

#[test]
fn story_editor_script_layout_avoids_overlaps_and_respects_binding() {
    let blocks = [
        "Long\nfirst\nblock\nwith\nmany\nlines".to_owned(),
        "Second".to_owned(),
        "W".repeat(44),
    ];
    for right in [false, true] {
        let lines = crate::pages::script_layout(&blocks, [320, 150], [0; 3], right);
        let mut bottom = 0.0;
        assert_eq!(lines.len(), blocks.len());
        for line in lines {
            let [x0, y0, x1, y1] = measure_runs(&line.spec(), &line.runs()).bounds.unwrap();
            assert!(y0 > bottom && y1 <= 150.0);
            assert!(x0 >= 0.0 && x1 <= 320.0);
            if right {
                assert!((x1 - 305.0).abs() < 0.1);
            } else {
                assert!((x0 - 15.0).abs() < 0.1);
            }
            bottom = y1;
        }
    }
}
