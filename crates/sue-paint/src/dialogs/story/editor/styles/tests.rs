use super::super::tests::{lettering_of, two_pages};
use super::*;
use crate::{doc, lettering, manga};
use sue_core::{CHILD, Entity, Relation, ReversibleTransaction, UndoStack, Value};
use sue_model::picture;
use sue_type::raster::Justify;

fn balloon_layer(arena: &mut Arena, page: EntityId, shape: manga::Shape) -> EntityId {
    let entity = Entity::empty("Speech", manga::BALLOON)
        .with_property(manga::SHAPES, Value::from(manga::encode_shapes(&[shape])))
        .with_property(picture::X, Value::from(6_i64));
    let id = entity.id();
    let order = arena.relations().next_order(page, CHILD);
    arena.insert(entity);
    arena
        .relate(Relation::new(page, CHILD, id).ordered(order))
        .unwrap();
    id
}

#[test]
fn a_named_look_preserves_words_anchors_ruby_languages_and_one_undo_for_the_book() {
    let (mut arena, pages, ids) = two_pages();
    let mut text = lettering_of(&arena, ids[0]);
    text.set_ruby(4..7, "fox");
    lettering::retext(&arena, ids[0], &text, 320, 160)
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    let draft_key = "sue.paint.script.draft.fr";
    doc::set(ids[0], draft_key, "Renard")
        .apply(&mut arena)
        .unwrap();
    let before = ids.map(|id| lettering_of(&arena, id));
    let pixels =
        |arena: &Arena| ids.map(|id| doc::raster(arena, id).unwrap().bytes().unwrap().to_vec());
    let bytes = pixels(&arena);
    let mut editor = StoryEditor::open(&arena, Some(pages[0]), Some(ids[0])).unwrap();
    let mut name = Look::of(&before[0]);
    name.font = sue_wm::fonts::SANS.to_owned();
    name.center = true;
    name.vertical = true;
    name.justify = Justify::End;
    name.size = 24.;
    name.tracking = 0.08;
    name.leading = 1.45;
    name.style = lettering::text_style(15);
    name.rgb = [14, 93, 32];
    for index in 0..2 {
        editor.select(index);
        let mut preview = Workshop::new(&editor.entries[index], &arena);
        preview.shelf.add("Dialogue", name.clone()).unwrap();
        preview.select(1);
        preview.keep_ink = index == 1;
        preview.stage(&mut editor, &arena).unwrap();
        assert!(!editor.entries[index].words_changed());
    }
    editor.find = "kite".into();
    editor.replacement = "boat".into();
    editor.replace(false);
    assert_eq!(ids.map(|id| lettering_of(&arena, id)), before);
    assert_eq!(pixels(&arena), bytes);
    let mut history = UndoStack::new();
    let edit = editor.edits(&arena).unwrap().unwrap();
    history.apply(&mut arena, edit).unwrap();
    assert_eq!(history.depth(), 1);
    let after = ids.map(|id| lettering_of(&arena, id));
    assert_eq!(after[0].content, before[0].content);
    assert_eq!(after[1].content, "A red boat");
    assert_eq!(after[0].ruby, before[0].ruby);
    assert_eq!(after[0].rgb, name.rgb);
    assert_eq!(after[1].rgb, before[1].rgb);
    assert_eq!(
        arena
            .get_by_id(ids[0])
            .unwrap()
            .property(draft_key)
            .and_then(Value::as_str),
        Some("Renard")
    );
    for index in 0..2 {
        assert_eq!(after[index].at, before[index].at);
        assert_eq!(after[index].vertical, before[index].vertical);
        assert_eq!(after[index].center, before[index].center);
        assert_eq!(after[index].size, 24.);
        assert_eq!(after[index].font, name.font);
        assert_eq!(after[index].tracking, 0.08);
        assert_eq!(after[index].leading, 1.45);
        assert_eq!(after[index].justify, Justify::End);
        assert_eq!(after[index].style, name.style);
    }
    assert_ne!(pixels(&arena), bytes);
    assert!(history.undo(&mut arena).unwrap());
    assert_eq!(ids.map(|id| lettering_of(&arena, id)), before);
    assert_eq!(pixels(&arena), bytes);
    assert!(history.redo(&mut arena).unwrap());
    assert_eq!(ids.map(|id| lettering_of(&arena, id)), after);
}

#[test]
fn fitting_uses_both_layer_offsets_and_rejects_a_moved_balloon() {
    let (mut arena, pages, ids) = two_pages();
    let mut text = lettering_of(&arena, ids[0]);
    text.at = [136., 80.];
    text.center = true;
    text.size = 45.;
    lettering::retext(&arena, ids[0], &text, 320, 160)
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    doc::set(ids[0], picture::X, 20_i64)
        .apply(&mut arena)
        .unwrap();
    let balloon = balloon_layer(
        &mut arena,
        pages[0],
        manga::Shape::Ellipse([65., 18., 235., 142.]),
    );
    let mut editor = StoryEditor::open(&arena, Some(pages[0]), Some(ids[0])).unwrap();
    let entry = &editor.entries[0];
    let mut preview = Workshop::new(entry, &arena);
    assert!(preview.target.use_balloon);
    assert_eq!(preview.target.frame(entry).center(), egui::pos2(136., 80.));
    assert!(preview.proposed(entry).1.overset);
    preview.target.minimum = 8.;
    preview.target.shrink = true;
    let (fit, result) = preview.proposed(entry);
    assert!(result.safe(true));
    assert!(fit.size < 45. && fit.size >= 8.);
    assert_eq!(fit.at, text.at);
    assert_eq!(fit.content, text.content);
    preview.stage(&mut editor, &arena).unwrap();
    assert_eq!(lettering_of(&arena, ids[0]), text);
    assert!(editor.edits(&arena).unwrap().is_some());
    let again = Workshop::new(&editor.entries[0], &arena);
    doc::set(balloon, picture::Y, 5_i64)
        .apply(&mut arena)
        .unwrap();
    assert!(again.stage(&mut editor, &arena).is_err());
    assert!(editor.edits(&arena).is_err());
    editor.entries[0].reset();
    assert_eq!(editor.entries[0].draft, text);
    assert!(editor.edits(&arena).unwrap().is_none());
}

#[test]
fn a_custom_box_refuses_too_small_stale_changed_or_locked_text() {
    let (mut arena, pages, ids) = two_pages();
    balloon_layer(
        &mut arena,
        pages[0],
        manga::Shape::Drawn(vec![[0., 0.], [80., 40.], [0., 100.]]),
    );
    let open = |arena: &Arena| StoryEditor::open(arena, Some(pages[0]), Some(ids[0])).unwrap();
    let mut editor = open(&arena);
    let mut preview = Workshop::new(&editor.entries[0], &arena);
    assert!(preview.target.balloon.is_none());
    preview.target.shrink = true;
    preview.target.minimum = 8.;
    preview.target.size = egui::vec2(6., 12.);
    assert!(preview.stage(&mut editor, &arena).is_err());
    assert!(!editor.entries[0].changed());
    preview.target.size = egui::vec2(68., 45.);
    preview.stage(&mut editor, &arena).unwrap();
    assert!(editor.entries[0].draft.size < 18.);
    let again = Workshop::new(&editor.entries[0], &arena);
    editor.entries[0].draft.content = "very long text ".repeat(20);
    editor.entries[0].updated();
    assert!(editor.entries[0].outgrew_fit());
    assert!(editor.entries[0].needs_review());
    assert!(again.stage(&mut editor, &arena).is_err());
    assert!(editor.edits(&arena).is_err());
    editor.entries[0].reset();
    assert!(!editor.entries[0].changed());
    let mut locked = open(&arena);
    doc::set(ids[0], picture::LOCKED, true)
        .apply(&mut arena)
        .unwrap();
    assert!(preview.stage(&mut locked, &arena).is_err());
    assert!(!locked.entries[0].changed());
    let mut moved = open(&arena);
    assert!(moved.entries[0].locked);
    assert!(preview.stage(&mut moved, &arena).is_err());
}
