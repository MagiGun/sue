use super::*;
use crate::composite::{Compositor, RenderOptions, render, thumbnail};
use crate::{doc, story};
use sue_core::{SueFile, UndoStack};

fn spec() -> doc::NewPicture {
    doc::NewPicture {
        width: 2,
        height: 1,
        paper: None,
        ..Default::default()
    }
}

fn page(arena: &mut Arena) -> EntityId {
    let (mut edit, id) = doc::create(&spec()).unwrap();
    edit.apply(arena).unwrap();
    id
}

fn fill(arena: &mut Arena, page: EntityId, swatch: EntityId) -> EntityId {
    let (mut edit, id) = new_fill(arena, page, None, swatch).unwrap();
    edit.apply(arena).unwrap();
    id
}

fn pixels(arena: &Arena, page: EntityId) -> Vec<u8> {
    render(arena, page, [0, 0, 2, 1], RenderOptions::default())
}

fn red() -> Color {
    Color::srgb8(255, 0, 0)
}

fn blue() -> Color {
    Color::srgb8(0, 0, 255)
}

#[test]
fn project_color_large_import_uses_short_ordered_keys() {
    let first = OrderKey::between(None, None);
    let mut keys = vec![first.clone()];
    append_orders(&mut keys, &first, None, 4095);
    assert_eq!(keys.len(), 4096);
    assert!(keys.windows(2).all(|pair| pair[0] < pair[1]));
    assert!(keys.iter().all(|key| key.as_str().len() < 10));
}

#[test]
fn project_color_updates_active_and_parked_views_by_id_and_skips_name_only_changes() {
    let mut arena = Arena::new();
    let (mut edit, ids) = add(&arena, &[("Eyes".into(), red()), ("Hair".into(), red())]).unwrap();
    edit.apply(&mut arena).unwrap();
    assert_ne!(ids[0], ids[1]);
    assert_eq!(list(&arena), ids);
    let [front, back, other] = std::array::from_fn(|_| page(&mut arena));
    let eyes = fill(&mut arena, front, ids[0]);
    fill(&mut arena, back, ids[0]);
    fill(&mut arena, other, ids[1]);
    let mut active = Compositor::new(front);
    let mut parked = Compositor::new(back);
    parked.park();
    assert!(active.sync(&arena) && parked.sync(&arena));
    let original = thumbnail(&arena, eyes, [2, 1]).unwrap().0;
    assert_eq!(original, [255, 0, 0, 255].repeat(2));
    let revision = arena.get_by_id(eyes).unwrap().revision();
    rename(&arena, ids[0], "  Iris  ")
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    assert_eq!(arena.get_by_id(ids[0]).unwrap().name(), "Iris");
    assert!(!active.sync(&arena) && !parked.artwork_changed(&arena));
    let mut change = recolor(&arena, ids[0], blue()).unwrap();
    change.apply(&mut arena).unwrap();
    assert!(active.artwork_changed(&arena) && parked.artwork_changed(&arena));
    assert!(active.sync(&arena) && parked.sync(&arena));
    assert!(!active.artwork_changed(&arena) && !parked.artwork_changed(&arena));
    let expected = [0, 0, 255, 255].repeat(2);
    assert_eq!(active.display().0, expected);
    assert_eq!(pixels(&arena, back), expected);
    assert_eq!(thumbnail(&arena, eyes, [2, 1]).unwrap().0, expected);
    assert_eq!(pixels(&arena, other), original);
    assert_eq!(arena.get_by_id(eyes).unwrap().revision(), revision);
    change.revert(&mut arena).unwrap();
    assert!(active.sync(&arena) && parked.artwork_changed(&arena));
    assert_eq!(active.display().0, original);
}

#[test]
fn project_color_history_checks_all_canvases_before_undo_redo_or_removal() {
    let mut arena = Arena::new();
    let mut palette = UndoStack::new();
    let mut canvas = UndoStack::new();
    let (edit, ids) = add(&arena, &[("Ink".into(), red()), ("Sky".into(), blue())]).unwrap();
    let created = palette.apply(&mut arena, edit).unwrap();
    let first = page(&mut arena);
    let second = page(&mut arena);
    let first_layer = fill(&mut arena, first, ids[0]);
    let hidden = fill(&mut arena, second, ids[0]);
    doc::set(hidden, picture::VISIBLE, false)
        .apply(&mut arena)
        .unwrap();
    assert_eq!(uses(&arena, ids[0]), 2);
    assert!(palette.undo(&mut arena).is_err());
    assert_eq!(palette.cursor(), created);
    assert_eq!(list(&arena), ids);
    let swap = bind(&arena, first_layer, Some(ids[1])).unwrap();
    canvas.apply(&mut arena, swap).unwrap();
    assert_eq!(pixels(&arena, first), [0, 0, 255, 255].repeat(2));
    let remove_red = remove(&arena, ids[0]).unwrap();
    assert!(palette.apply(&mut arena, remove_red).is_err());
    assert_eq!(uses(&arena, ids[0]), 1);
    bind(&arena, hidden, None)
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    let remove_red = remove(&arena, ids[0]).unwrap();
    palette.apply(&mut arena, remove_red).unwrap();
    assert!(canvas.undo(&mut arena).is_err());
    assert_eq!(link(arena.get_by_id(first_layer).unwrap()), Some(ids[1]));
    assert!(palette.undo(&mut arena).unwrap());
    assert!(canvas.undo(&mut arena).unwrap());
    assert!(palette.redo(&mut arena).is_err());
    assert_eq!(color(&arena, ids[0]), Some(red()));
    assert_eq!(pixels(&arena, first), [255, 0, 0, 255].repeat(2));
    assert!(canvas.redo(&mut arena).unwrap());
    assert!(palette.redo(&mut arena).unwrap());
    assert_eq!(list(&arena), [ids[1]]);
    assert!(palette.undo(&mut arena).unwrap());
    assert_eq!(list(&arena), ids);
}

#[test]
fn project_color_unlink_freezes_the_current_color_and_redo_checks_its_target() {
    let mut arena = Arena::new();
    let page = page(&mut arena);
    let (mut edit, ids) = add(&arena, &[("Pen".into(), red())]).unwrap();
    edit.apply(&mut arena).unwrap();
    let (edit, layer) = new_fill(&arena, page, None, ids[0]).unwrap();
    let mut history = UndoStack::new();
    history.apply(&mut arena, edit).unwrap();
    recolor(&arena, ids[0], blue())
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    let detach = bind(&arena, layer, None).unwrap();
    let detached = history.apply(&mut arena, detach).unwrap();
    let mut remove = remove(&arena, ids[0]).unwrap();
    remove.apply(&mut arena).unwrap();
    assert_eq!(pixels(&arena, page), [0, 0, 255, 255].repeat(2));
    assert!(history.undo(&mut arena).is_err());
    assert_eq!(history.cursor(), detached);
    remove.revert(&mut arena).unwrap();
    assert!(history.undo(&mut arena).unwrap());
    assert!(history.undo(&mut arena).unwrap());
    remove.apply(&mut arena).unwrap();
    assert!(history.redo(&mut arena).is_err());
    assert!(arena.get_by_id(layer).is_err());
    remove.revert(&mut arena).unwrap();
    assert!(history.redo(&mut arena).unwrap());
    assert_eq!(pixels(&arena, page), [0, 0, 255, 255].repeat(2));
}

#[test]
fn project_color_story_copies_and_masks_survive_a_project_round_trip() {
    let mut arena = Arena::new();
    let (mut edit, book, pages) = story::create(&spec(), 2, "Book", false).unwrap();
    edit.apply(&mut arena).unwrap();
    let (mut edit, ids) = add(&arena, &[("Iris".into(), red())]).unwrap();
    edit.apply(&mut arena).unwrap();
    let layer = fill(&mut arena, pages[0], ids[0]);
    let (mut edit, copy) = story::duplicate_page(&arena, book, pages[0]).unwrap();
    edit.apply(&mut arena).unwrap();
    doc::new_mask(&arena, layer, |x, _| if x == 0 { 1.0 } else { 0.0 })
        .unwrap()
        .0
        .apply(&mut arena)
        .unwrap();
    let mut file = SueFile::new();
    file.set_arena(&arena);
    let mut loaded = SueFile::from_bytes(&file.to_bytes())
        .unwrap()
        .arena(&sue_model::registry())
        .unwrap();
    assert_eq!(list(&loaded), ids);
    assert_eq!(uses(&loaded, ids[0]), 2);
    assert_eq!(loaded.get_by_id(ids[0]).unwrap().name(), "Iris");
    recolor(&loaded, ids[0], blue())
        .unwrap()
        .apply(&mut loaded)
        .unwrap();
    assert_eq!(pixels(&loaded, pages[0]), [0, 0, 255, 255, 0, 0, 0, 0]);
    assert_eq!(pixels(&loaded, copy), [0, 0, 255, 255].repeat(2));
    assert_eq!(pixels(&loaded, pages[1]), [0; 8]);
}

#[test]
fn project_color_missing_refs_use_literal_and_rasterizing_bakes_resolved_pixels() {
    let mut arena = Arena::new();
    let page = page(&mut arena);
    let (mut edit, ids) = add(&arena, &[("Pen".into(), red())]).unwrap();
    edit.apply(&mut arena).unwrap();
    let layer = fill(&mut arena, page, ids[0]);
    recolor(&arena, ids[0], blue())
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    let mut damaged = doc::set(layer, LINK, page);
    damaged.apply(&mut arena).unwrap();
    assert_eq!(pixels(&arena, page), [255, 0, 0, 255].repeat(2));
    damaged.revert(&mut arena).unwrap();
    let mut lock = doc::set(layer, picture::LOCKED, true);
    lock.apply(&mut arena).unwrap();
    assert!(bind(&arena, layer, None).is_none());
    lock.revert(&mut arena).unwrap();
    let (mut rasterize, baked) = doc::rasterize_any(&arena, page, layer).unwrap();
    rasterize.apply(&mut arena).unwrap();
    assert!(arena.get_by_id(baked).unwrap().property(LINK).is_none());
    assert_eq!(pixels(&arena, page), [0, 0, 255, 255].repeat(2));
    assert_eq!(uses(&arena, ids[0]), 0);
    recolor(&arena, ids[0], red())
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    assert_eq!(pixels(&arena, page), [0, 0, 255, 255].repeat(2));
    rasterize.revert(&mut arena).unwrap();
    assert_eq!(pixels(&arena, page), [255, 0, 0, 255].repeat(2));
}
