use super::*;
use crate::composite::{Compositor, RenderOptions, render, thumbnail};
use crate::{doc, story};
use sue_core::{ReversibleTransaction, SueFile, UndoStack};

const RED: [u8; 4] = [255, 0, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];

fn spec(width: u32) -> doc::NewPicture {
    doc::NewPicture {
        width,
        height: 1,
        paper: None,
        ..doc::NewPicture::default()
    }
}

fn canvas(arena: &mut Arena, width: u32) -> (EntityId, EntityId) {
    let (mut create, page) = doc::create(&spec(width)).unwrap();
    create.apply(arena).unwrap();
    (page, picture::layers(arena, page)[0])
}

fn paint(arena: &Arena, layer: EntityId, color: [u8; 4]) -> sue_core::txn::RasterEdit {
    doc::rewrite(arena, layer, "Change source", |pixels, _, _| {
        pixels[..4].copy_from_slice(&color);
    })
    .unwrap()
    .unwrap()
}

fn row(arena: &Arena, page: EntityId) -> Vec<[u8; 4]> {
    let [width, height] = size_of(arena, page).unwrap();
    render(arena, page, [0, 0, width, height], RenderOptions::default())
        .as_chunks::<4>()
        .0
        .to_vec()
}

fn linked(arena: &mut Arena, page: EntityId, layer: EntityId) -> EntityId {
    let (mut edit, id) = paste(arena, page, None, layer).unwrap();
    edit.apply(arena).unwrap();
    id
}

#[test]
fn linked_pixels_follow_source_undo_across_active_and_parked_canvases() {
    let mut arena = Arena::new();
    let (_, from) = canvas(&mut arena, 1);
    let (page, _) = canvas(&mut arena, 3);
    paint(&arena, from, RED).apply(&mut arena).unwrap();
    let instance = linked(&mut arena, page, from);
    let backup = embedded(&arena, instance).unwrap();
    assert_eq!(row(&arena, page), [[0; 4], RED, [0; 4]]);
    let mut display = Compositor::new(page);
    let mut parked = Compositor::new(page);
    parked.park();
    assert!(display.sync(&arena));
    assert!(parked.sync(&arena));
    assert!(!parked.artwork_changed(&arena));
    let before = parked.display().2;
    let mut source_undo = UndoStack::new();
    let change = paint(&arena, from, BLUE);
    source_undo.apply(&mut arena, change).unwrap();
    assert!(parked.artwork_changed(&arena));
    assert!(display.sync(&arena));
    assert!(parked.sync(&arena));
    assert!(!parked.artwork_changed(&arena));
    assert_ne!(parked.display().2, before);
    assert_eq!(&display.display().0[4..8], &BLUE);
    assert_eq!(&thumbnail(&arena, instance, [3, 1]).unwrap().0[4..8], &BLUE);
    assert_eq!(raster(&arena, backup).unwrap().bytes().unwrap(), &RED);
    source_undo.undo(&mut arena).unwrap();
    assert!(display.sync(&arena));
    assert_eq!(&display.display().0[4..8], &RED);
    source_undo.redo(&mut arena).unwrap();
    source_undo.apply(&mut arena, doc::delete(from)).unwrap();
    assert_eq!(source(&arena, instance), Some(from));
    assert_eq!(image_id(&arena, instance), Some(backup));
    assert_eq!(row(&arena, page)[1], RED);
    source_undo.undo(&mut arena).unwrap();
    assert_eq!(image_id(&arena, instance), Some(from));
    assert_eq!(row(&arena, page)[1], BLUE);
}

#[test]
fn linked_artwork_keeps_snapshot_and_live_source_on_disk_even_when_disconnected() {
    let mut arena = Arena::new();
    let (_, from) = canvas(&mut arena, 1);
    let (page, _) = canvas(&mut arena, 1);
    paint(&arena, from, RED).apply(&mut arena).unwrap();
    let instance = linked(&mut arena, page, from);
    paint(&arena, from, BLUE).apply(&mut arena).unwrap();
    let reopen = |arena: &Arena| {
        let mut file = SueFile::new();
        file.set_arena(arena);
        SueFile::from_bytes(&file.to_bytes())
            .unwrap()
            .arena(&sue_model::registry())
            .unwrap()
    };
    let restored = reopen(&arena);
    assert_eq!(source(&restored, instance), Some(from));
    assert_eq!(row(&restored, page), [BLUE]);
    doc::delete(from).apply(&mut arena).unwrap();
    let mut restored = reopen(&arena);
    assert_eq!(source(&restored, instance), Some(from));
    assert_eq!(row(&restored, page), [RED]);
    reconnect(&restored, instance, None)
        .unwrap()
        .apply(&mut restored)
        .unwrap();
    assert_eq!(source(&restored, instance), None);
    assert_eq!(row(&restored, page), [RED]);
}

#[test]
fn linked_relink_detach_and_rasterize_keep_masks_placement_and_exact_handles() {
    let mut arena = Arena::new();
    let (_, first) = canvas(&mut arena, 1);
    let (_, second) = canvas(&mut arena, 1);
    let (page, _) = canvas(&mut arena, 3);
    paint(&arena, first, RED).apply(&mut arena).unwrap();
    paint(&arena, second, BLUE).apply(&mut arena).unwrap();
    let instance = linked(&mut arena, page, first);
    let backup = embedded(&arena, instance).unwrap();
    let handles = [instance, backup].map(|id| arena.handle_of(id));
    doc::set(instance, doc::MATERIAL_TILE, true)
        .apply(&mut arena)
        .unwrap();
    let (mut add_mask, mask) =
        doc::new_mask(&arena, instance, |x, _| if x == 1 { 0.0 } else { 1.0 }).unwrap();
    add_mask.apply(&mut arena).unwrap();
    let mut history = UndoStack::new();
    let connect = reconnect(&arena, instance, Some(second)).unwrap();
    history.apply(&mut arena, connect).unwrap();
    assert_eq!(row(&arena, page), [BLUE, [0; 4], BLUE]);
    history.undo(&mut arena).unwrap();
    assert_eq!(source(&arena, instance), Some(first));
    assert_eq!(raster(&arena, backup).unwrap().bytes().unwrap(), &RED);
    history.redo(&mut arena).unwrap();
    paint(&arena, second, RED).apply(&mut arena).unwrap();
    let freeze = reconnect(&arena, instance, None).unwrap();
    history.apply(&mut arena, freeze).unwrap();
    paint(&arena, second, BLUE).apply(&mut arena).unwrap();
    assert_eq!(row(&arena, page), [RED, [0; 4], RED]);
    history.undo(&mut arena).unwrap();
    assert_eq!(row(&arena, page), [BLUE, [0; 4], BLUE]);
    let (bake, pixels) = doc::rasterize(&arena, page, instance).unwrap();
    history.apply(&mut arena, bake).unwrap();
    assert_eq!(row(&arena, page), [BLUE, [0; 4], BLUE]);
    assert_eq!(doc::mask_of(&arena, pixels), Some(mask));
    assert!(arena.get_by_id(pixels).unwrap().property(SOURCE).is_none());
    assert!(arena.get_by_id(backup).is_err());
    history.undo(&mut arena).unwrap();
    assert_eq!([instance, backup].map(|id| arena.handle_of(id)), handles);
    assert_eq!(doc::mask_of(&arena, instance), Some(mask));
    assert_eq!(source(&arena, instance), Some(second));
}

#[test]
fn linked_cycles_and_damaged_ownership_never_replace_or_delete_a_real_layer() {
    let mut arena = Arena::new();
    let (_, from) = canvas(&mut arena, 1);
    let (page, _) = canvas(&mut arena, 1);
    paint(&arena, from, RED).apply(&mut arena).unwrap();
    let a = linked(&mut arena, page, from);
    let b = linked(&mut arena, page, from);
    assert!(paste(&arena, page, None, a).is_err());
    assert!(reconnect(&arena, a, Some(a)).is_err());
    assert!(reconnect(&arena, a, Some(b)).is_err());
    doc::set(a, SOURCE, b).apply(&mut arena).unwrap();
    doc::set(b, SOURCE, a).apply(&mut arena).unwrap();
    assert_eq!(row(&arena, page), [RED]);
    let backup = embedded(&arena, a).unwrap();
    arena.unrelate(a, MATERIAL_IMAGE, backup);
    arena
        .relate(Relation::new(a, MATERIAL_IMAGE, from))
        .unwrap();
    assert!(reconnect(&arena, a, Some(from)).is_err());
    doc::delete_layers(&arena, page, &[a])
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    assert_eq!(artwork(&arena, from).unwrap().bytes().unwrap(), &RED);
}

#[test]
fn linked_same_canvas_partial_refresh_reaches_pixels_outside_the_stroke() {
    let mut arena = Arena::new();
    let (page, layer) = canvas(&mut arena, 300);
    let instance = linked(&mut arena, page, layer);
    doc::set(instance, doc::MATERIAL_X, 415.0)
        .apply(&mut arena)
        .unwrap();
    let mut display = Compositor::new(page);
    display.sync(&arena);
    paint(&arena, layer, RED).apply(&mut arena).unwrap();
    display.refresh_rects(&arena, &[[0, 0, 1, 1]], Some(layer));
    let at = 265 * 4;
    assert_eq!(&display.display().0[at..at + 4], &RED);
    paint(&arena, layer, BLUE).apply(&mut arena).unwrap();
    display.refresh(&arena, [0, 0, 1, 1]);
    assert_eq!(&display.display().0[at..at + 4], &BLUE);
}

#[test]
fn linked_page_copy_retains_external_source_and_owns_its_embedded_copy_and_mask() {
    let mut arena = Arena::new();
    let (mut new, book, pages) = story::create(&spec(1), 2, "Story", false).unwrap();
    new.apply(&mut arena).unwrap();
    let from = picture::layers(&arena, pages[0])[0];
    let instance = linked(&mut arena, pages[1], from);
    let (mut add_mask, mask) = doc::new_mask(&arena, instance, |_, _| 1.0).unwrap();
    add_mask.apply(&mut arena).unwrap();
    let (mut copy, duplicate) = story::duplicate_page(&arena, book, pages[1]).unwrap();
    copy.apply(&mut arena).unwrap();
    let twin = *picture::layers(&arena, duplicate).last().unwrap();
    assert_eq!(source(&arena, twin), Some(from));
    assert_ne!(doc::mask_of(&arena, twin).unwrap(), mask);
    let image = embedded(&arena, twin).unwrap();
    assert_ne!(Some(image), embedded(&arena, instance));
    let mut delete = story::delete_page(&arena, duplicate);
    delete.apply(&mut arena).unwrap();
    assert!(arena.get_by_id(image).is_err());
    assert!(artwork(&arena, from).is_some());
    delete.revert(&mut arena).unwrap();
    assert_eq!(embedded(&arena, twin), Some(image));
    paint(&arena, from, RED).apply(&mut arena).unwrap();
    assert_eq!(row(&arena, duplicate), [RED]);
}
