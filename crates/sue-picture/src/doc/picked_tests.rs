//! The picture model's edits of several layers and of folders, each with
//! its undo pair: done, undone (the arena as before, ids included) and
//! redone (the arena as after).

use sue_core::{
    Arena, Color, ComponentKind, EntityId, PixelFormat, RasterTile2D, ReversibleTransaction,
    UndoStack, Value,
};
use sue_model::picture;

use super::*;
use crate::composite::{RenderOptions, render};

/// Everything an edit can change, in an order that does not depend on
/// where entities sit in the arena: each entity (id, name, class,
/// properties, pixels) and each relation.
fn state(arena: &Arena) -> (Vec<String>, Vec<String>) {
    let mut entities: Vec<String> = arena
        .iter()
        .map(|(_, entity)| {
            let mut properties: Vec<String> = entity
                .properties()
                .iter()
                .map(|(key, value)| format!("{key}={value:?}"))
                .collect();
            properties.sort();
            let pixels = entity
                .component(ComponentKind::RasterTile2D)
                .and_then(|component| component.as_raster())
                .map(|raster| {
                    (
                        raster.width(),
                        raster.height(),
                        raster.bytes().map(<[u8]>::to_vec),
                    )
                });
            format!(
                "{:?} {} {} {properties:?} {pixels:?}",
                entity.id(),
                entity.name(),
                entity.class()
            )
        })
        .collect();
    entities.sort();
    let mut relations: Vec<String> = arena
        .relations()
        .iter()
        .map(|relation| {
            format!(
                "{:?} {} {:?} {:?}",
                relation.from, relation.kind, relation.to, relation.order
            )
        })
        .collect();
    relations.sort();
    (entities, relations)
}

/// Applies `edit`, then checks its undo pair: undone, the arena is as
/// before; redone, as after.
fn undo_pair(arena: &mut Arena, history: &mut UndoStack<Arena>, edit: Edit) {
    let before = state(arena);
    history.apply(arena, edit).unwrap();
    let after = state(arena);
    assert_ne!(before, after, "the edit changes something");
    history.undo(arena).unwrap();
    assert_eq!(state(arena), before, "undo is exact");
    history.redo(arena).unwrap();
    assert_eq!(state(arena), after, "redo is exact");
}

fn picture_of(width: u32, height: u32) -> (Arena, EntityId, UndoStack<Arena>, EntityId) {
    let mut arena = Arena::new();
    let mut history = UndoStack::new();
    let (edit, picture) = create(&NewPicture {
        width,
        height,
        paper: Some(Color::srgb8(255, 255, 255)),
        ..NewPicture::default()
    })
    .unwrap();
    history.apply(&mut arena, edit).unwrap();
    let first = layers(&arena, picture).last().unwrap().id;
    (arena, picture, history, first)
}

fn ids(arena: &Arena, picture: EntityId) -> Vec<EntityId> {
    layers(arena, picture).iter().map(|info| info.id).collect()
}

fn fill(arena: &mut Arena, layer: EntityId, rgba: [u8; 4]) {
    for pixel in raster_mut(arena, layer)
        .unwrap()
        .bytes_mut()
        .unwrap()
        .as_chunks_mut::<4>()
        .0
    {
        *pixel = rgba;
    }
}

#[test]
fn new_layers_land_in_the_picked_folder() {
    let (mut arena, picture, mut history, first) = picture_of(4, 2);
    let (edit, folder) = new_folder(&arena, picture, Some(first), true);
    history.apply(&mut arena, edit).unwrap();
    // The folder picked: a new layer goes in it, on top of what it holds.
    let (spawn, raster_layer) =
        add_raster_layer(&arena, picture, Some(folder), "In".to_owned(), None).unwrap();
    undo_pair(&mut arena, &mut history, Edit::new("Add").then(spawn));
    assert_eq!(folder_of(&arena, raster_layer), Some(folder));
    let stack = ids(&arena, picture);
    assert_eq!(&stack[1..], &[first, raster_layer, folder]);
    // A layer in it picked: right above that layer, in the same folder.
    let (spawn, vector) = add_vector_layer(&arena, picture, Some(first), "Ink".to_owned()).unwrap();
    history
        .apply(&mut arena, Edit::new("Add").then(spawn))
        .unwrap();
    assert_eq!(folder_of(&arena, vector), Some(folder));
    assert_eq!(
        &ids(&arena, picture)[1..],
        &[first, vector, raster_layer, folder]
    );
    let (edit, correction) = new_correction(&arena, picture, Some(vector), "Fix", "invert");
    history.apply(&mut arena, edit).unwrap();
    assert_eq!(folder_of(&arena, correction), Some(folder));
    let tile = || RasterTile2D::new(4, 2, PixelFormat::Rgba8).unwrap();
    let (spawns, made) = add_layers_pixels(
        &arena,
        picture,
        Some(folder),
        vec![("A".to_owned(), tile()), ("B".to_owned(), tile())],
    )
    .unwrap();
    let mut edit = Edit::new("Add");
    for spawn in spawns {
        edit = edit.then(spawn);
    }
    history.apply(&mut arena, edit).unwrap();
    assert!(made.iter().all(|id| folder_of(&arena, *id) == Some(folder)));
    let stack = ids(&arena, picture);
    assert_eq!(&stack[stack.len() - 3..], &[made[0], made[1], folder]);
    // A new folder with a member picked goes in that member's folder.
    let (edit, inner) = new_folder(&arena, picture, Some(first), false);
    history.apply(&mut arena, edit).unwrap();
    assert_eq!(folder_of(&arena, inner), Some(folder));
    // Nothing picked: on top, in no folder.
    let (spawn, loose) = add_layer_pixels(&arena, picture, None, "Top".to_owned(), tile()).unwrap();
    history
        .apply(&mut arena, Edit::new("Add").then(spawn))
        .unwrap();
    assert_eq!(folder_of(&arena, loose), None);
    assert_eq!(ids(&arena, picture).last(), Some(&loose));
}

#[test]
fn a_folder_duplicates_with_what_it_holds_masks_and_track() {
    let (mut arena, picture, mut history, first) = picture_of(4, 2);
    fill(&mut arena, first, [10, 20, 30, 255]);
    let (edit, _) = new_mask(&arena, first, |x, _| if x < 2 { 1.0 } else { 0.0 }).unwrap();
    history.apply(&mut arena, edit).unwrap();
    let (edit, inner) = new_folder(&arena, picture, Some(first), true);
    history.apply(&mut arena, edit).unwrap();
    let (edit, outer) = new_folder(&arena, picture, Some(inner), true);
    history.apply(&mut arena, edit).unwrap();
    history
        .apply(&mut arena, set(outer, picture::BLEND, "multiply"))
        .unwrap();
    let shown = |arena: &Arena| render(arena, picture, [0, 0, 4, 2], RenderOptions::default());
    let before_pixels = shown(&arena);
    let (edit, copy) = duplicate(&arena, picture, outer).unwrap();
    undo_pair(&mut arena, &mut history, edit);
    // The copy sits right above the original, outside it, and holds
    // copies of all it held, under new ids.
    let stack = ids(&arena, picture);
    let at = stack.iter().position(|id| *id == outer).unwrap();
    assert_eq!(stack.last(), Some(&copy));
    assert_eq!(stack.len(), at + 4);
    assert_eq!(folder_of(&arena, copy), None);
    let held = members(&arena, picture, copy);
    assert_eq!(held.len(), 2, "a folder and a layer");
    assert!(held.iter().all(|id| *id != first && *id != inner));
    let copied_layer = held[0];
    assert_eq!(folder_of(&arena, copied_layer), Some(held[1]));
    assert_eq!(folder_of(&arena, held[1]), Some(copy));
    assert_eq!(
        raster(&arena, copied_layer).unwrap().bytes(),
        raster(&arena, first).unwrap().bytes()
    );
    let (mask, copied_mask) = (mask_of(&arena, first), mask_of(&arena, copied_layer));
    assert!(copied_mask.is_some() && copied_mask != mask, "its own mask");
    assert_eq!(folder_blend(&arena, copy), sue_model::BlendMode::Multiply);
    assert_eq!(arena.get_by_id(copy).unwrap().name(), "Folder 2 Copy");
    // The original is as it was, and the picture looks the same twice.
    assert_eq!(members(&arena, picture, outer), vec![first, inner]);
    // The copy multiplies over the original where the mask shows it; the
    // paper elsewhere stays white.
    let now = shown(&arena);
    assert_eq!(&now[8..16], &before_pixels[8..16]);
    assert_eq!(&now[..4], &[0, 2, 4, 255], "10, 20, 30 times themselves");
    // An animation folder's copy gets a track of its own showing its cels.
    let (edit, animation, track) = crate::anim::add_folder(&arena, picture, None);
    history.apply(&mut arena, edit).unwrap();
    let (edit, cel) = crate::anim::new_cel(&arena, picture, animation, 0).unwrap();
    history.apply(&mut arena, edit).unwrap();
    let (edit, twin) = duplicate(&arena, picture, animation).unwrap();
    undo_pair(&mut arena, &mut history, edit);
    let sequence = crate::anim::timeline(&arena, picture).unwrap();
    let copied = crate::anim::track_of(sequence, twin).expect("a track for the copy");
    assert_eq!(copied, track + 1, "right after the original's");
    let twin_cel = members(&arena, picture, twin)[0];
    assert_ne!(twin_cel, cel);
    assert_eq!(
        sequence.tracks[copied]
            .clips()
            .iter()
            .map(|clip| clip.source)
            .collect::<Vec<_>>(),
        vec![twin_cel]
    );
}

#[test]
fn picked_layers_show_hide_lock_and_go_together() {
    let (mut arena, picture, mut history, first) = picture_of(4, 2);
    let (spawn, second) =
        add_raster_layer(&arena, picture, Some(first), "Two".to_owned(), None).unwrap();
    history
        .apply(&mut arena, Edit::new("Add").then(spawn))
        .unwrap();
    let (edit, folder) = new_folder(&arena, picture, Some(second), true);
    history.apply(&mut arena, edit).unwrap();
    let picked = [first, folder];
    let edit = set_layers(&arena, &picked, picture::LOCKED, true).unwrap();
    assert_eq!(edit.label(), "Lock Layer");
    undo_pair(&mut arena, &mut history, edit);
    assert!(
        picked
            .iter()
            .all(|id| picture::is_locked(arena.get_by_id(*id).unwrap()))
    );
    assert!(set_layers(&arena, &picked, picture::LOCKED, true).is_none());
    let edit = set_layers(&arena, &picked, picture::VISIBLE, false).unwrap();
    undo_pair(&mut arena, &mut history, edit);
    // Deleting a folder takes what it holds; the paper keeps the picture.
    let edit = delete_layers(&arena, picture, &picked).unwrap();
    undo_pair(&mut arena, &mut history, edit);
    assert_eq!(layers(&arena, picture).len(), 1, "only the paper");
    assert!(arena.get_by_id(second).is_err());
    history.undo(&mut arena).unwrap();
    let paper = layers(&arena, picture)[0].id;
    assert!(
        delete_layers(&arena, picture, &[paper, first, folder]).is_err(),
        "something stays"
    );
}

#[test]
fn create_folder_and_insert_layer_takes_every_picked_layer() {
    let (mut arena, picture, mut history, first) = picture_of(4, 2);
    let mut made = vec![first];
    for name in ["Two", "Three", "Four"] {
        let (spawn, id) =
            add_raster_layer(&arena, picture, made.last().copied(), name.to_owned(), None).unwrap();
        history
            .apply(&mut arena, Edit::new("Add").then(spawn))
            .unwrap();
        made.push(id);
    }
    // Pick One and Three: they go into a new folder above Three, in their
    // order; Two stays where it is.
    let (edit, folder) = folder_insert(&arena, picture, &[made[2], made[0]]).unwrap();
    undo_pair(&mut arena, &mut history, edit);
    let paper = layers(&arena, picture)[0].id;
    assert_eq!(
        ids(&arena, picture),
        vec![paper, made[1], made[0], made[2], folder, made[3]]
    );
    assert_eq!(members(&arena, picture, folder), vec![made[0], made[2]]);
    // Again with the folder and Four: a folder inside a new folder.
    let (edit, outer) = folder_insert(&arena, picture, &[folder, made[3]]).unwrap();
    undo_pair(&mut arena, &mut history, edit);
    assert_eq!(folders_around(&arena, made[0]), vec![folder, outer]);
    assert_eq!(folder_of(&arena, made[3]), Some(outer));
    assert_eq!(ids(&arena, picture).last(), Some(&outer));
}

#[test]
fn move_layer_moves_every_picked_layer_and_what_folders_hold() {
    let (mut arena, picture, mut history, first) = picture_of(4, 2);
    let (spawn, second) =
        add_raster_layer(&arena, picture, Some(first), "Two".to_owned(), None).unwrap();
    history
        .apply(&mut arena, Edit::new("Add").then(spawn))
        .unwrap();
    let (edit, folder) = new_folder(&arena, picture, Some(second), true);
    history.apply(&mut arena, edit).unwrap();
    let edit = move_layers(&arena, picture, &[first, folder], [3, -1]).unwrap();
    undo_pair(&mut arena, &mut history, edit);
    for id in [first, second] {
        assert_eq!(
            sue_model::picture::LayerStyle::of(arena.get_by_id(id).unwrap()).offset,
            [3, -1]
        );
    }
    assert!(move_layers(&arena, picture, &[first], [0, 0]).is_none());
}

#[test]
fn merging_a_folder_bakes_it_into_one_layer() {
    // As in the Crash Course: group, duplicate, hide the original, Merge
    // Selected Layers on the copy: one raster layer with the copy's name,
    // the masks applied, the original untouched.
    let (mut arena, picture, mut history, first) = picture_of(4, 1);
    fill(&mut arena, first, [200, 0, 0, 255]);
    let (edit, _) = new_mask(&arena, first, |x, _| if x < 2 { 1.0 } else { 0.0 }).unwrap();
    history.apply(&mut arena, edit).unwrap();
    let (edit, folder) = new_folder(&arena, picture, Some(first), true);
    history.apply(&mut arena, edit).unwrap();
    let (edit, copy) = duplicate(&arena, picture, folder).unwrap();
    history.apply(&mut arena, edit).unwrap();
    history
        .apply(&mut arena, set(folder, picture::VISIBLE, false))
        .unwrap();
    let before = render(&arena, picture, [0, 0, 4, 1], RenderOptions::default());
    let (edit, merged) = merge_layers(&arena, picture, &[copy]).unwrap();
    undo_pair(&mut arena, &mut history, edit);
    assert!(arena.get_by_id(copy).is_err());
    assert!(!is_folder(&arena, merged));
    assert_eq!(arena.get_by_id(merged).unwrap().name(), "Folder 1 Copy");
    assert_eq!(mask_of(&arena, merged), None, "the mask is in the pixels");
    let alpha: Vec<u8> = raster(&arena, merged)
        .unwrap()
        .bytes()
        .unwrap()
        .iter()
        .skip(3)
        .step_by(4)
        .copied()
        .collect();
    assert_eq!(alpha, [255, 255, 0, 0]);
    assert_eq!(
        render(&arena, picture, [0, 0, 4, 1], RenderOptions::default()),
        before,
        "it looks the same"
    );
    assert_eq!(members(&arena, picture, folder), vec![first]);
    // Merge Down on a folder lays it on the layer below.
    let (spawn, base) = add_layer_pixels(
        &arena,
        picture,
        Some(layers(&arena, picture)[0].id),
        "Base".to_owned(),
        RasterTile2D::from_bytes(4, 1, PixelFormat::Rgba8, [0, 0, 255, 255].repeat(4)).unwrap(),
    )
    .unwrap();
    history
        .apply(&mut arena, Edit::new("Add").then(spawn))
        .unwrap();
    history
        .apply(&mut arena, set(folder, picture::VISIBLE, true))
        .unwrap();
    let before = render(&arena, picture, [0, 0, 4, 1], RenderOptions::default());
    let (edit, into) = merge_down(&arena, picture, folder).unwrap();
    assert_eq!(into, base);
    undo_pair(&mut arena, &mut history, edit);
    assert!(arena.get_by_id(folder).is_err() && arena.get_by_id(first).is_err());
    let pixels = raster(&arena, base).unwrap().bytes().unwrap().to_vec();
    assert_eq!(&pixels[..4], &[200, 0, 0, 255]);
    assert_eq!(&pixels[8..12], &[0, 0, 255, 255]);
    assert_eq!(
        render(&arena, picture, [0, 0, 4, 1], RenderOptions::default()),
        before
    );
}

#[test]
fn rasterize_bakes_the_effects_of_any_layer() {
    let (mut arena, picture, mut history, first) = picture_of(5, 1);
    raster_mut(&mut arena, first).unwrap().bytes_mut().unwrap()[8..12]
        .copy_from_slice(&[0, 0, 0, 255]);
    // A white border round the one black pixel, and half opacity.
    history
        .apply(&mut arena, set(first, crate::effects::BORDER, true))
        .unwrap();
    history
        .apply(&mut arena, set(first, crate::effects::BORDER_WIDTH, 1.0))
        .unwrap();
    history
        .apply(
            &mut arena,
            set(first, crate::effects::BORDER_COLOR, Color::srgb8(255, 0, 0)),
        )
        .unwrap();
    history
        .apply(&mut arena, set(first, picture::OPACITY, 0.5))
        .unwrap();
    assert!(rasterizes(&arena, first));
    let before = render(&arena, picture, [0, 0, 5, 1], RenderOptions::default());
    let (edit, flat) = rasterize(&arena, picture, first).unwrap();
    undo_pair(&mut arena, &mut history, edit);
    let entity = arena.get_by_id(flat).unwrap();
    assert!(
        entity
            .properties()
            .iter()
            .all(|(key, _)| !key.starts_with("effect.")),
        "the effects are in the pixels"
    );
    assert_eq!(entity.property(picture::OPACITY), Some(&Value::from(0.5)));
    assert!(!rasterizes(&arena, flat));
    let pixels = raster(&arena, flat).unwrap().bytes().unwrap().to_vec();
    assert_eq!(&pixels[8..12], &[0, 0, 0, 255], "the layer's own pixel");
    assert!(
        pixels[4] == 255 && pixels[5] == 0 && pixels[7] > 0,
        "the border, red: {pixels:?}"
    );
    assert_eq!(
        render(&arena, picture, [0, 0, 5, 1], RenderOptions::default()),
        before,
        "it looks the same"
    );
    // A folder rasterizes into one layer of what it shows.
    let (edit, folder) = new_folder(&arena, picture, Some(flat), true);
    history.apply(&mut arena, edit).unwrap();
    let (edit, whole) = rasterize(&arena, picture, folder).unwrap();
    undo_pair(&mut arena, &mut history, edit);
    assert!(arena.get_by_id(folder).is_err() && arena.get_by_id(flat).is_err());
    // The folder's composite holds the layer's half opacity now: the same
    // picture, give or take the rounding of one more step.
    let now = render(&arena, picture, [0, 0, 5, 1], RenderOptions::default());
    assert!(
        now.iter().zip(&before).all(|(a, b)| a.abs_diff(*b) <= 1),
        "{now:?} against {before:?}"
    );
    assert_eq!(arena.get_by_id(whole).unwrap().name(), "Folder 1");
}

#[test]
fn masks_and_live_layers_follow_the_canvas_size_and_resolution() {
    let (mut arena, picture, mut history, first) = picture_of(4, 1);
    fill(&mut arena, first, [0, 0, 0, 255]);
    let (edit, _) = new_mask(&arena, first, |x, _| if x < 2 { 1.0 } else { 0.0 }).unwrap();
    history.apply(&mut arena, edit).unwrap();
    let gradient = Gradient::two(
        [[0.0, 0.0], [4.0, 0.0]],
        [[1.0, 0.0, 0.0, 1.0], [0.0, 0.0, 1.0, 1.0]],
        false,
    );
    let (edit, live) = new_gradient_layer(&arena, picture, None, "Grad", gradient);
    history.apply(&mut arena, edit).unwrap();
    history
        .apply(&mut arena, set(live, picture::OPACITY, 0.0))
        .unwrap();
    let alpha = |arena: &Arena, width: u32| -> Vec<u8> {
        render(
            arena,
            picture,
            [0, 0, width, 1],
            RenderOptions {
                paper: false,
                drafts: true,
            },
        )
        .iter()
        .skip(3)
        .step_by(4)
        .copied()
        .collect()
    };
    assert_eq!(alpha(&arena, 4), [255, 255, 0, 0]);
    // Two more pixels on the left: the drawing and its mask move along.
    let edit = resize_canvas(&arena, picture, [6, 1], [2, 0]).unwrap();
    undo_pair(&mut arena, &mut history, edit);
    assert_eq!(alpha(&arena, 6), [0, 0, 255, 255, 0, 0]);
    let line = Gradient::of(arena.get_by_id(live).unwrap()).line;
    assert_eq!(line, [[2.0, 0.0], [6.0, 0.0]], "the gradient moved too");
    // Twice the resolution: so do they.
    let edit = resample(&arena, picture, [12, 2], 144.0).unwrap();
    undo_pair(&mut arena, &mut history, edit);
    let wide: Vec<u8> = alpha(&arena, 12);
    // Smoothed at its edges (and, one pixel high before, a little
    // across too).
    assert_eq!(&wide[..3], &[0, 0, 0]);
    assert!(wide[5] == wide[6] && wide[5] > 100, "{wide:?}");
    assert_eq!(&wide[10..], &[0, 0]);
    let line = Gradient::of(arena.get_by_id(live).unwrap()).line;
    assert_eq!(line, [[4.0, 0.0], [12.0, 0.0]]);
}

#[test]
fn a_mask_stays_on_its_layer_when_a_moved_layer_changes_resolution() {
    // An 8 by 2 picture: the layer moved two pixels right, its mask
    // showing it at picture x 2 and 3 only.
    let (mut arena, picture, mut history, first) = picture_of(8, 2);
    fill(&mut arena, first, [0, 0, 0, 255]);
    history
        .apply(&mut arena, set(first, picture::X, 2_i64))
        .unwrap();
    let (edit, _) = new_mask(
        &arena,
        first,
        |x, _| {
            if (2..4).contains(&x) { 1.0 } else { 0.0 }
        },
    )
    .unwrap();
    history.apply(&mut arena, edit).unwrap();
    let alpha = |arena: &Arena, width: u32| -> Vec<u8> {
        render(
            arena,
            picture,
            [0, 0, width, 2],
            RenderOptions {
                paper: false,
                drafts: true,
            },
        )
        .iter()
        .skip(3)
        .step_by(4)
        .take(width as usize)
        .copied()
        .collect()
    };
    assert_eq!(alpha(&arena, 8), [0, 0, 255, 255, 0, 0, 0, 0]);
    // Twice the resolution: the layer sits at x 4, and its mask still
    // shows it at picture x 4 to 7 (smoothed at the edges), not further
    // right by the layer's offset.
    let edit = resample(&arena, picture, [16, 4], 144.0).unwrap();
    undo_pair(&mut arena, &mut history, edit);
    let wide = alpha(&arena, 16);
    assert_eq!(&wide[..3], &[0, 0, 0], "{wide:?}");
    assert!(wide[5] == wide[6] && wide[5] > 100, "{wide:?}");
    assert_eq!(&wide[9..], &[0; 7], "{wide:?}");
    // The mask lies over the layer's pixels, their size, as painting a
    // mask expects.
    let aligned = |arena: &Arena| {
        let mask = mask_of(arena, first).unwrap();
        let (layer, cover) = (raster(arena, first).unwrap(), raster(arena, mask).unwrap());
        let at = picture::LayerStyle::of(arena.get_by_id(first).unwrap()).offset;
        assert_eq!(mask_offset(arena, first), Some(at));
        assert_eq!(
            [layer.width(), layer.height()],
            [cover.width(), cover.height()]
        );
    };
    aligned(&arena);
    // Back to the first canvas, cut two pixels on the left: the mask
    // keeps to the drawing there too.
    history.undo(&mut arena).unwrap();
    let edit = resize_canvas(&arena, picture, [6, 2], [-2, 0]).unwrap();
    undo_pair(&mut arena, &mut history, edit);
    assert_eq!(alpha(&arena, 6), [255, 255, 0, 0, 0, 0]);
    aligned(&arena);
}

#[test]
fn a_quarter_turn_turns_moved_layers_with_their_masks() {
    // A 5 by 3 picture, a layer moved one right and its mask showing a
    // corner of it, and the mask of a second layer unlinked: the turned
    // picture is the picture turned, both ways.
    let (mut arena, picture, mut history, first) = picture_of(5, 3);
    for (index, pixel) in raster_mut(&mut arena, first)
        .unwrap()
        .bytes_mut()
        .unwrap()
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .enumerate()
    {
        *pixel = [(index * 17) as u8, 40, 200, 255];
    }
    history
        .apply(&mut arena, set(first, picture::X, 1_i64))
        .unwrap();
    let (edit, _) = new_mask(&arena, first, |x, y| if x < 3 && y < 2 { 1.0 } else { 0.3 }).unwrap();
    history.apply(&mut arena, edit).unwrap();
    let (spawn, second) = add_raster_layer(
        &arena,
        picture,
        Some(first),
        "Top".to_owned(),
        Some([250, 200, 0, 255]),
    )
    .unwrap();
    history
        .apply(&mut arena, Edit::new("Add").then(spawn))
        .unwrap();
    let (edit, _) = new_mask(&arena, second, |x, _| if x == 4 { 1.0 } else { 0.0 }).unwrap();
    history.apply(&mut arena, edit).unwrap();
    let unlink = set_mask_linked(&arena, second, false).unwrap();
    history.apply(&mut arena, unlink).unwrap();
    let shown = |arena: &Arena, size: [u32; 2]| -> Vec<[u8; 4]> {
        render(
            arena,
            picture,
            [0, 0, size[0], size[1]],
            RenderOptions::default(),
        )
        .as_chunks::<4>()
        .0
        .to_vec()
    };
    let before = shown(&arena, [5, 3]);
    for clockwise in [true, false] {
        let edit = rotate_canvas(&arena, picture, clockwise).unwrap();
        undo_pair(&mut arena, &mut history, edit);
        let after = shown(&arena, [3, 5]);
        for y in 0..5_usize {
            for x in 0..3_usize {
                // Where the turned pixel came from.
                let (ox, oy) = if clockwise { (y, 2 - x) } else { (4 - y, x) };
                assert_eq!(after[y * 3 + x], before[oy * 5 + ox], "{clockwise} {x},{y}");
            }
        }
        history.undo(&mut arena).unwrap();
    }
}

#[test]
fn flips_and_a_half_turn_take_masks_and_vector_lines_along() {
    // A 5 by 3 picture: a layer moved one right with a mask over a corner
    // of it, a second layer with an unlinked mask, and a vector layer with
    // one line. Each flip shows the picture mirrored, and the line is
    // mirrored with it.
    let (mut arena, picture, mut history, first) = picture_of(5, 3);
    for (index, pixel) in raster_mut(&mut arena, first)
        .unwrap()
        .bytes_mut()
        .unwrap()
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .enumerate()
    {
        *pixel = [(index * 17) as u8, 40, 200, 255];
    }
    history
        .apply(&mut arena, set(first, picture::X, 1_i64))
        .unwrap();
    let (edit, _) = new_mask(&arena, first, |x, y| if x < 3 && y < 2 { 1.0 } else { 0.3 }).unwrap();
    history.apply(&mut arena, edit).unwrap();
    let (spawn, second) = add_raster_layer(
        &arena,
        picture,
        Some(first),
        "Top".to_owned(),
        Some([250, 200, 0, 255]),
    )
    .unwrap();
    history
        .apply(&mut arena, Edit::new("Add").then(spawn))
        .unwrap();
    let (edit, _) = new_mask(&arena, second, |x, _| if x == 4 { 1.0 } else { 0.0 }).unwrap();
    history.apply(&mut arena, edit).unwrap();
    let unlink = set_mask_linked(&arena, second, false).unwrap();
    history.apply(&mut arena, unlink).unwrap();
    let (spawn, ink) = add_vector_layer(&arena, picture, Some(second), "Ink".to_owned()).unwrap();
    history
        .apply(&mut arena, Edit::new("Add").then(spawn))
        .unwrap();
    let sample = |at: [f32; 2]| crate::brush::Sample {
        at,
        pressure: 1.0,
        speed: 0.0,
        tilt: 0.0,
        lean: [0.0, 0.0],
        width: 1.0,
        alpha: 1.0,
    };
    let line = crate::vector::Line {
        samples: vec![sample([0.5, 0.5]), sample([2.0, 1.0])],
        tip: crate::brush::Tip::default(),
        colors: [[0.0; 3]; 2],
        finish: crate::brush::Finish::default(),
        copies: Vec::new(),
        marks: Vec::new(),
        engine: None,
    };
    history
        .apply(
            &mut arena,
            Edit::new("Line").then(sue_core::txn::SetExtension::set(
                ink,
                crate::vector::to_geometry(&[line]),
            )),
        )
        .unwrap();
    let shown = |arena: &Arena| -> Vec<[u8; 4]> {
        render(arena, picture, [0, 0, 5, 3], RenderOptions::default())
            .as_chunks::<4>()
            .0
            .to_vec()
    };
    let first_line = |arena: &Arena| -> Vec<[f32; 2]> {
        crate::vector::lines(&crate::vector::geometry(arena, ink))[0]
            .samples
            .iter()
            .map(|sample| sample.at)
            .collect()
    };
    let before = shown(&arena);
    let line_before = first_line(&arena);
    for (flip_h, flip_v) in [(true, false), (false, true), (true, true)] {
        let edit = flip_canvas(&arena, picture, flip_h, flip_v, "Flip").unwrap();
        undo_pair(&mut arena, &mut history, edit);
        let after = shown(&arena);
        for y in 0..3_usize {
            for x in 0..5_usize {
                let ox = if flip_h { 4 - x } else { x };
                let oy = if flip_v { 2 - y } else { y };
                assert_eq!(
                    after[y * 5 + x],
                    before[oy * 5 + ox],
                    "{flip_h} {flip_v} {x},{y}"
                );
            }
        }
        let [lw, lh] = {
            let pixels = raster(&arena, ink).unwrap();
            [pixels.width() as f32, pixels.height() as f32]
        };
        let want: Vec<[f32; 2]> = line_before
            .iter()
            .map(|[x, y]| {
                [
                    if flip_h { lw - x } else { *x },
                    if flip_v { lh - y } else { *y },
                ]
            })
            .collect();
        assert_eq!(first_line(&arena), want, "{flip_h} {flip_v}");
        history.undo(&mut arena).unwrap();
    }
    // Neither way is no change at all.
    let edit = flip_canvas(&arena, picture, false, false, "None").unwrap();
    assert!(edit.is_empty());
}

#[test]
fn a_moved_layers_mask_keeps_to_it_through_merge_down_and_rasterize() {
    // The mask lies over the layer's pixels, their size, as painting a
    // mask expects, and the picture shows the same.
    fn aligned(arena: &Arena, layer: EntityId) {
        let mask = mask_of(arena, layer).unwrap();
        let (pixels, cover) = (raster(arena, layer).unwrap(), raster(arena, mask).unwrap());
        let at = picture::LayerStyle::of(arena.get_by_id(layer).unwrap()).offset;
        assert_eq!(mask_offset(arena, layer), Some(at));
        assert_eq!(
            [pixels.width(), pixels.height()],
            [cover.width(), cover.height()]
        );
    }
    let (mut arena, picture, mut history, first) = picture_of(6, 2);
    fill(&mut arena, first, [10, 20, 30, 255]);
    history
        .apply(&mut arena, set(first, picture::X, 2_i64))
        .unwrap();
    let (edit, _) = new_mask(&arena, first, |x, _| if x < 4 { 1.0 } else { 0.0 }).unwrap();
    history.apply(&mut arena, edit).unwrap();
    // Over it a layer with a layer color: merging it down bakes.
    let (spawn, top) = add_raster_layer(
        &arena,
        picture,
        Some(first),
        "Top".to_owned(),
        Some([200, 200, 200, 128]),
    )
    .unwrap();
    history
        .apply(&mut arena, Edit::new("Add").then(spawn))
        .unwrap();
    history
        .apply(&mut arena, set(top, crate::effects::COLOR, true))
        .unwrap();
    let shown = |arena: &Arena| render(arena, picture, [0, 0, 6, 2], RenderOptions::default());
    let before = shown(&arena);
    let (edit, into) = merge_down(&arena, picture, top).unwrap();
    assert_eq!(into, first);
    undo_pair(&mut arena, &mut history, edit);
    // The layer below keeps its mask, so what the top layer showed
    // outside it is gone (as before 0.0.8); inside it, nothing changed.
    let after = shown(&arena);
    for row in 0..2 {
        let inside = (row * 6 + 2) * 4..(row * 6 + 4) * 4;
        assert_eq!(after[inside.clone()], before[inside]);
    }
    aligned(&arena, first);
    // A vector layer moved and masked, rasterized.
    let (spawn, ink) = add_vector_layer(&arena, picture, Some(first), "Ink".to_owned()).unwrap();
    history
        .apply(&mut arena, Edit::new("Add").then(spawn))
        .unwrap();
    fill(&mut arena, ink, [0, 0, 0, 255]);
    history
        .apply(&mut arena, set(ink, picture::Y, 1_i64))
        .unwrap();
    let (edit, _) = new_mask(&arena, ink, |x, _| if x % 2 == 0 { 1.0 } else { 0.0 }).unwrap();
    history.apply(&mut arena, edit).unwrap();
    let before = shown(&arena);
    let (edit, flat) = rasterize(&arena, picture, ink).unwrap();
    undo_pair(&mut arena, &mut history, edit);
    assert_eq!(shown(&arena), before);
    aligned(&arena, flat);
}

#[test]
fn a_3d_layer_lands_in_the_picked_folder() {
    let (mut arena, picture, mut history, first) = picture_of(4, 2);
    let (edit, folder) = new_folder(&arena, picture, Some(first), true);
    history.apply(&mut arena, edit).unwrap();
    let model =
        sue_core::Entity::empty("Cube", sue_model::class::MODEL).with_ext(crate::three::shape(0));
    let (edit, layer) =
        crate::three::new_layer(&arena, picture, Some(folder), "Cube", model).unwrap();
    undo_pair(&mut arena, &mut history, edit);
    assert_eq!(folder_of(&arena, layer), Some(folder));
    assert_eq!(&ids(&arena, picture)[1..], &[first, layer, folder]);
}

#[test]
fn merging_layers_clipped_to_an_unpicked_layer_keeps_the_clip() {
    // A base with ink at its left half, two layers clipped to it filled
    // all over; the two are merged, the base is not: the merged layer
    // stays clipped to the base and the picture looks the same.
    let (mut arena, picture, mut history, base) = picture_of(4, 1);
    for (x, pixel) in raster_mut(&mut arena, base)
        .unwrap()
        .bytes_mut()
        .unwrap()
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .enumerate()
    {
        *pixel = if x < 2 { [0, 0, 0, 255] } else { [0; 4] };
    }
    let mut clipped = Vec::new();
    let mut below = base;
    for rgba in [[200, 0, 0, 255], [0, 200, 0, 128]] {
        let (spawn, id) =
            add_raster_layer(&arena, picture, Some(below), "Clipped".to_owned(), None).unwrap();
        history
            .apply(&mut arena, Edit::new("Add").then(spawn))
            .unwrap();
        fill(&mut arena, id, rgba);
        history
            .apply(&mut arena, set(id, picture::CLIP, true))
            .unwrap();
        clipped.push(id);
        below = id;
    }
    let before = render(&arena, picture, [0, 0, 4, 1], RenderOptions::default());
    let (edit, merged) = merge_layers(&arena, picture, &clipped).unwrap();
    undo_pair(&mut arena, &mut history, edit);
    assert_eq!(merged, clipped[0], "the lowest takes the pixels in");
    assert!(layers(&arena, picture).last().unwrap().style.clip);
    let alpha: Vec<u8> = raster(&arena, merged)
        .unwrap()
        .bytes()
        .unwrap()
        .iter()
        .skip(3)
        .step_by(4)
        .copied()
        .collect();
    assert_eq!(alpha, [255; 4], "its own pixels went in whole");
    assert_eq!(
        render(&arena, picture, [0, 0, 4, 1], RenderOptions::default()),
        before,
        "it looks the same"
    );
}

#[test]
fn change_image_resolution_resamples_through_the_shared_resampler() {
    // Change Image Resolution and every export resample alike: the
    // layer's pixels come out as `sue_io::picture_ops::resize` makes
    // them, bicubic, and undo and redo are exact.
    let (mut arena, picture, mut history, first) = picture_of(6, 4);
    for (index, pixel) in raster_mut(&mut arena, first)
        .unwrap()
        .bytes_mut()
        .unwrap()
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .enumerate()
    {
        let shade = (index * 40 % 256) as u8;
        *pixel = [shade, 255 - shade, 90, 255];
    }
    let before = raster(&arena, first).unwrap().bytes().unwrap().to_vec();
    let expected = sue_io::picture_ops::resize(
        &before,
        (6, 4),
        (15, 10),
        sue_io::picture_ops::Filter::Bicubic,
    );
    let edit = resample(&arena, picture, [15, 10], 180.0).unwrap();
    undo_pair(&mut arena, &mut history, edit);
    let after = raster(&arena, first).unwrap();
    assert_eq!((after.width(), after.height()), (15, 10));
    assert_eq!(after.bytes().unwrap(), expected.as_slice());
}

#[test]
fn partial_world_merges_and_conversions_cannot_replace_art_with_blank_pixels() {
    use crate::three::world;

    let (mut arena, picture, mut history, first) = picture_of(36, 24);
    let (make, camera) = world::create(&arena, picture, Some(first)).unwrap();
    history.apply(&mut arena, make).unwrap();
    let (make, plane) = world::add_plane(&arena, picture, camera).unwrap();
    history.apply(&mut arena, make).unwrap();
    fill(&mut arena, plane, [200, 10, 0, 255]);
    let (make, model) = world::add_object(&arena, picture, camera, 0).unwrap();
    history.apply(&mut arena, make).unwrap();
    let (make, overlay) = add_raster_layer(
        &arena,
        picture,
        Some(camera),
        "Ink".into(),
        Some([1, 2, 3, 120]),
    )
    .unwrap();
    history.apply(&mut arena, make).unwrap();
    let original = state(&arena);
    for id in [overlay, camera, model, plane] {
        assert!(merge_down(&arena, picture, id).is_err());
        assert!(transfer_down(&arena, picture, id).is_err());
    }
    for id in [camera, model] {
        assert!(rasterize(&arena, picture, id).is_err());
    }
    for id in [camera, model, plane] {
        assert!(vectorize(&arena, picture, id).is_err());
        assert!(lines_and_tones(&arena, picture, id, &LinesAndTones::default()).is_err());
    }
    assert!(merge_layers(&arena, picture, &[plane, model]).is_err());
    assert!(merge_layers(&arena, picture, &[camera, plane]).is_err());
    assert_eq!(state(&arena), original);
    for id in [camera, model, plane] {
        let (make, _) = new_mask(&arena, id, |_, _| 0.5).unwrap();
        history.apply(&mut arena, make).unwrap();
        assert_eq!(apply_mask(&arena, id).is_ok(), id == plane);
    }

    // Picking a folder also picks all of its descendants.
    let (make, folder) = new_folder(&arena, picture, Some(plane), true);
    history.apply(&mut arena, make).unwrap();
    let (make, outer) = new_folder(&arena, picture, Some(folder), true);
    history.apply(&mut arena, make).unwrap();
    assert!(rasterize(&arena, picture, outer).is_err());
    assert!(merge_down(&arena, picture, outer).is_err());
    assert!(merge_layers(&arena, picture, &[outer]).is_err());
    history
        .apply(&mut arena, set(outer, picture::VISIBLE, false))
        .unwrap();
    assert!(merge_visible_here(&arena, picture).is_err());
}

#[test]
fn whole_world_bakes_keep_the_projected_pixels_and_undo_restores_the_sources() {
    use crate::three::{self, world};

    let (mut arena, picture, mut history, first) = picture_of(36, 24);
    let (make, folder) = new_folder(&arena, picture, Some(first), false);
    history.apply(&mut arena, make).unwrap();
    let (make, camera) = world::create(&arena, picture, Some(folder)).unwrap();
    history.apply(&mut arena, make).unwrap();
    let (make, plane) = world::add_plane(&arena, picture, camera).unwrap();
    history.apply(&mut arena, make).unwrap();
    let ink = [200, 10, 0, 255];
    fill(&mut arena, plane, ink);
    let placement = three::Placement {
        position: [1., 0., 0.],
        ..Default::default()
    };
    let move_plane = world::place(&arena, camera, plane, &placement).unwrap();
    history.apply(&mut arena, move_plane).unwrap();
    let (make, object) = world::add_object(&arena, picture, camera, 0).unwrap();
    history.apply(&mut arena, make).unwrap();
    let model = three::model_of(&arena, object).unwrap();
    let shown = |arena: &Arena| render(arena, picture, [0, 0, 36, 24], RenderOptions::default());
    let projected = shown(&arena);
    assert_eq!(&projected[..4], &[255; 4]);
    assert_eq!(&projected[35 * 4..36 * 4], &ink);
    let (copy, flat) = merge_visible(&arena, picture, false).unwrap();
    undo_pair(&mut arena, &mut history, copy);
    assert_eq!(
        raster(&arena, flat).unwrap().bytes().unwrap(),
        projected.as_slice()
    );
    assert_eq!(world::members(&arena, picture, camera), [plane, object]);
    history.undo(&mut arena).unwrap();
    for (edit, _) in [
        merge_visible(&arena, picture, true).unwrap(),
        merge_visible_here(&arena, picture).unwrap(),
        rasterize(&arena, picture, folder).unwrap(),
        merge_layers(&arena, picture, &[folder]).unwrap(),
        merge_down(&arena, picture, folder).unwrap(),
    ] {
        undo_pair(&mut arena, &mut history, edit);
        assert_eq!(shown(&arena), projected);
        assert!(arena.get_by_id(model).is_err());
        history.undo(&mut arena).unwrap();
        assert_eq!(three::model_of(&arena, object), Some(model));
        assert_eq!(world::owner(&arena, plane), Some(camera));
        assert_eq!(shown(&arena), projected);
    }

    // A hidden camera's visible sources stay in the picture and remain linked.
    history
        .apply(&mut arena, set(camera, picture::VISIBLE, false))
        .unwrap();
    let (merged, _) = merge_visible_here(&arena, picture).unwrap();
    undo_pair(&mut arena, &mut history, merged);
    assert_eq!(world::members(&arena, picture, camera), [plane, object]);
    assert_eq!(three::model_of(&arena, object), Some(model));
    history.undo(&mut arena).unwrap();
    history
        .apply(&mut arena, set(camera, picture::VISIBLE, true))
        .unwrap();
    assert_eq!(shown(&arena), projected);
}

#[test]
fn keyed_world_merge_uses_the_shot_instead_of_the_stored_view() {
    use crate::anim::{self, motion};
    use crate::three::world;
    let (mut arena, picture, mut history, first) = picture_of(36, 24);
    let (add, camera) = world::create(&arena, picture, Some(first)).unwrap();
    history.apply(&mut arena, add).unwrap();
    let (add, plane) = world::add_plane(&arena, picture, camera).unwrap();
    history.apply(&mut arena, add).unwrap();
    fill(&mut arena, plane, [48, 113, 189, 255]);
    let timeline = anim::setup::create_timeline(
        &arena,
        picture,
        24,
        24,
        &anim::setup::Settings::named("Shot"),
    );
    history.apply(&mut arena, timeline).unwrap();
    let rate = anim::timeline(&arena, picture).unwrap().rate;
    for (frame, x) in [(0, 0.), (8, 1.)] {
        let mut view = world::home();
        view.pan[0] = x;
        let key = motion::key_camera(
            &arena,
            camera,
            sue_core::Time::from_frames(frame, rate),
            &view,
            motion::Ease::Linear,
        );
        history.apply(&mut arena, key).unwrap();
    }
    let render_at = |i| {
        let view = anim::frame_view(&arena, picture, i, None, Some(false)).unwrap();
        crate::composite::render_view(
            &arena,
            picture,
            [0, 0, 36, 24],
            RenderOptions::default(),
            Some(&view),
        )
    };
    let wanted = render_at(8);
    assert_ne!(render_at(0), wanted);
    assert!(merge_visible(&arena, picture, true).is_err());
    assert!(merge_visible_here(&arena, picture).is_err());
    for flatten in [false, true] {
        let (mut edit, id) = merge_visible_at(&arena, picture, 8, flatten).unwrap();
        edit.apply(&mut arena).unwrap();
        assert_eq!(raster(&arena, id).unwrap().bytes().unwrap(), wanted);
        assert_eq!(world::is_world(&arena, camera), !flatten);
        edit.revert(&mut arena).unwrap();
        assert_eq!(world::owner(&arena, plane), Some(camera));
    }
}

#[test]
fn a_new_canvas_size_moves_what_a_layer_is_drawn_from() {
    // A line on a vector layer moved 5 right and 2 down.
    let (mut arena, picture, mut history, first) = picture_of(40, 30);
    let tip = crate::brush::Tip {
        size: 3.0,
        ..Default::default()
    };
    let points = [[6.0, 8.0], [25.0, 20.0]];
    let line = crate::vector::figure_line(&points, tip, [[0.0; 3]; 2], true);
    let (spawn, lines) =
        add_vector_lines(&arena, picture, None, "Ink".to_owned(), &[line]).unwrap();
    history.apply(&mut arena, spawn).unwrap();
    let edit = move_layers(&arena, picture, &[lines], [5, 2]).unwrap();
    history.apply(&mut arena, edit).unwrap();
    // Words, effect lines and a balloon as they are kept, two up.
    let text = "sue.paint.text";
    let words = sue_core::Entity::new("Words", raster(&arena, first).unwrap().clone())
        .with_class(text)
        .with_property("text.x", 10.5)
        .with_property("text.y", 12.0)
        .with_property("text.path", "1.5,2;3,4")
        .with_property("text.box", "10,11,20,16.25")
        .with_property(picture::Y, -2_i64);
    let words = {
        let id = words.id();
        let spawn = landed(&arena, picture, None, words);
        history.apply(&mut arena, spawn).unwrap();
        id
    };
    let look = |arena: &Arena, height: u32| {
        let options = RenderOptions {
            paper: true,
            drafts: true,
        };
        render(arena, picture, [0, 0, 40, height], options)
    };
    let before = look(&arena, 30);
    // Longer at the bottom: every pixel stays, and drawing the lines
    // again puts them where they are.
    let edit = resize_canvas(&arena, picture, [40, 50], [0, 0]).unwrap();
    undo_pair(&mut arena, &mut history, edit);
    let after = look(&arena, 50);
    assert_eq!(after[..before.len()], before);
    assert!(after[before.len()..].iter().all(|value| *value == 255));
    let kept = crate::vector::layer_lines(&arena, lines);
    assert_eq!(kept[0].samples[0].at, [11.0, 10.0]);
    let again = crate::vector::render_like(&kept, raster(&arena, lines).unwrap()).unwrap();
    let covered = |tile: &RasterTile2D| -> Vec<bool> {
        let (pixels, _) = tile.bytes().unwrap().as_chunks::<4>();
        pixels.iter().map(|pixel| pixel[3] > 127).collect()
    };
    let drawn = covered(raster(&arena, lines).unwrap());
    assert!(drawn.contains(&true));
    let apart = drawn
        .iter()
        .zip(covered(&again))
        .filter(|(a, b)| **a != *b)
        .count();
    assert!(apart < 4, "{apart} pixels moved");
    let read = |key: &str| {
        let entity = arena.get_by_id(words).unwrap();
        entity.property(key).cloned().unwrap()
    };
    assert_eq!(read("text.x").as_f64(), Some(10.5));
    assert_eq!(read("text.y").as_f64(), Some(10.0));
    assert_eq!(read("text.path").as_str(), Some("1.5,0;3,2"));
    assert_eq!(read("text.box").as_str(), Some("10,9,20,14.25"));
    assert_eq!(read(picture::Y).as_i64(), Some(0));
}

/// The pixels a vector layer shows and those its lines draw.
fn shown_and_drawn(arena: &Arena, layer: EntityId) -> (Vec<u8>, Vec<u8>) {
    let shown = raster(arena, layer).unwrap();
    let lines = crate::vector::layer_lines(arena, layer);
    let drawn = crate::vector::render_like(&lines, shown).unwrap();
    let cover = |tile: &RasterTile2D| {
        let (pixels, _) = tile.bytes().unwrap().as_chunks::<4>();
        pixels.iter().map(|pixel| pixel[3]).collect()
    };
    (cover(shown), cover(&drawn))
}

#[test]
fn vector_lines_draw_the_same_after_the_canvas_changes() {
    let (mut arena, picture, mut history, _) = picture_of(60, 40);
    // Painted through a mirror, on a layer moved off the corner.
    let tip = crate::brush::Tip {
        size: 9.0,
        ..Default::default()
    };
    let points = [[8.0, 8.0], [20.0, 30.0]];
    let mut line = crate::vector::figure_line(&points, tip, [[0.0; 3]; 2], true);
    line.copies = vec![crate::brush::SAME, [-1.0, 0.0, 0.0, 1.0, 60.0, 0.0]];
    let (spawn, lines) =
        add_vector_lines(&arena, picture, None, "Ink".to_owned(), &[line]).unwrap();
    history.apply(&mut arena, spawn).unwrap();
    let edit = move_layers(&arena, picture, &[lines], [3, -2]).unwrap();
    history.apply(&mut arena, edit).unwrap();
    let close = |arena: &Arena, step: &str| {
        let (shown, drawn) = shown_and_drawn(arena, lines);
        let ink = shown.iter().filter(|cover| **cover > 127).count();
        let pairs = shown.iter().zip(&drawn);
        let apart = pairs.filter(|(a, b)| a.abs_diff(**b) > 110).count();
        assert!(ink > 100, "{step}: {ink} pixels of ink");
        assert!(apart * 25 < ink, "{step}: {apart} of {ink} pixels differ");
    };
    close(&arena, "as drawn");
    let edit = rotate_canvas(&arena, picture, true).unwrap();
    undo_pair(&mut arena, &mut history, edit);
    close(&arena, "turned right");
    let edit = flip_canvas(&arena, picture, true, false, "Flip").unwrap();
    undo_pair(&mut arena, &mut history, edit);
    close(&arena, "mirrored");
    let edit = rotate_canvas(&arena, picture, false).unwrap();
    undo_pair(&mut arena, &mut history, edit);
    close(&arena, "turned left");
    let edit = resize_canvas(&arena, picture, [70, 50], [4, 6]).unwrap();
    undo_pair(&mut arena, &mut history, edit);
    close(&arena, "widened");
    let edit = resample(&arena, picture, [210, 150], 300.0).unwrap();
    undo_pair(&mut arena, &mut history, edit);
    close(&arena, "three times as fine");
    let kept = crate::vector::layer_lines(&arena, lines);
    assert!((kept[0].tip.size - 27.0).abs() < 0.01);
}

#[test]
fn room_at_a_line_moves_what_lies_below_it_in_one_piece() {
    use crate::manga::{self, Shape};
    let (mut arena, picture, mut history, first) = picture_of(60, 100);
    let mut add = |arena: &mut Arena, entity: sue_core::Entity| {
        let id = entity.id();
        let spawn = landed(arena, picture, None, entity);
        history.apply(arena, spawn).unwrap();
        id
    };
    let solid = |color: [u8; 4]| {
        let bytes = color.repeat(60 * 100);
        RasterTile2D::from_bytes(60, 100, PixelFormat::Rgba8, bytes).unwrap()
    };
    let clear = raster(&arena, first).unwrap().clone();
    // A painted layer, one pixel to the right and two down.
    let paint = add(
        &mut arena,
        sue_core::Entity::new("Paint", solid([200, 0, 0, 255]))
            .with_property(picture::X, 1_i64)
            .with_property(picture::Y, 2_i64),
    );
    // Words whose middle lies above the line though they cross it, and
    // some in a balloon that goes down.
    let text = |area: &str, y: f64| {
        sue_core::Entity::new("Words", clear.clone())
            .with_class(TEXT)
            .with_property("text.x", 5.0)
            .with_property("text.y", y)
            .with_property("text.box", area)
    };
    let stays = add(&mut arena, text("38,30,58,48", 44.0));
    let goes = add(&mut arena, text("10,34,30,42", 40.0));
    let balloons = [
        Shape::Ellipse([5.0, 30.0, 35.0, 60.0]),
        Shape::Tail([[18.0, 56.0], [24.0, 56.0], [22.0, 70.0]]),
        Shape::Rounded([40.0, 2.0, 58.0, 20.0]),
    ];
    let drawn = manga::render_balloons(&balloons, 60, 100, 2.0);
    let drawn = RasterTile2D::from_bytes(60, 100, PixelFormat::Rgba8, drawn).unwrap();
    let balloon = add(
        &mut arena,
        sue_core::Entity::new("Balloons", drawn)
            .with_class(manga::BALLOON)
            .with_property(manga::SHAPES, manga::encode_shapes(&balloons))
            .with_property(manga::LINE, 2.0),
    );
    let panels = vec![
        manga::rectangle([4.0, 4.0], [56.0, 30.0]),
        manga::rectangle([4.0, 36.0], [56.0, 96.0]),
    ];
    let drawn = manga::render_frames(&panels, 60, 100, 2.0, [255; 3]);
    let drawn = RasterTile2D::from_bytes(60, 100, PixelFormat::Rgba8, drawn).unwrap();
    let frames = add(
        &mut arena,
        sue_core::Entity::new("Frames", drawn)
            .with_class(manga::FRAME)
            .with_property(manga::PANELS, manga::encode_panels(&panels))
            .with_property(manga::BORDER, 2.0),
    );
    let tip = crate::brush::Tip {
        size: 4.0,
        ..Default::default()
    };
    let stroke =
        |a: [f32; 2], b: [f32; 2]| crate::vector::figure_line(&[a, b], tip, [[0.0; 3]; 2], true);
    let strokes = [
        stroke([10.0, 10.0], [50.0, 20.0]),
        stroke([30.0, 30.0], [30.0, 80.0]),
        stroke([10.0, 60.0], [50.0, 70.0]),
    ];
    let (spawn, lines) =
        add_vector_lines(&arena, picture, None, "Ink".to_owned(), &strokes).unwrap();
    history.apply(&mut arena, spawn).unwrap();

    let read = |arena: &Arena, id: EntityId, key: &str| {
        let entity = arena.get_by_id(id).unwrap();
        entity
            .property(key)
            .and_then(Value::as_str)
            .map(str::to_owned)
    };
    let red = |arena: &Arena| -> Vec<bool> {
        let tile = raster(arena, paint).unwrap();
        let (pixels, _) = tile.bytes().unwrap().as_chunks::<4>();
        (0..tile.height() as usize)
            .map(|y| pixels[y * 60 + 30][3] > 0)
            .collect()
    };

    // Twenty rows in at row 40.
    let edit = change_height(&arena, picture, Band { at: 40, by: 20 }).unwrap();
    undo_pair(&mut arena, &mut history, edit);
    assert_eq!(size_of(&arena, picture), Ok([60, 120]));
    let rows = red(&arena);
    assert_eq!(rows.len(), 120);
    for (y, shown) in rows.iter().enumerate() {
        assert_eq!(*shown, (2..40).contains(&y) || y >= 60, "row {y}");
    }
    assert_eq!(read(&arena, stays, "text.box").unwrap(), "38,30,58,48");
    assert_eq!(read(&arena, goes, "text.box").unwrap(), "10,54,30,62");
    let shapes = manga::decode_shapes(&read(&arena, balloon, manga::SHAPES).unwrap());
    assert_eq!(shapes[0], balloons[0].moved([0.0, 20.0]));
    assert_eq!(shapes[1], balloons[1].moved([0.0, 20.0]));
    assert_eq!(shapes[2], balloons[2]);
    let drawn = manga::render_balloons(&shapes, 60, 120, 2.0);
    assert_eq!(raster(&arena, balloon).unwrap().bytes().unwrap(), drawn);
    let taller = manga::decode_panels(&read(&arena, frames, manga::PANELS).unwrap());
    assert_eq!(taller[0], panels[0]);
    assert_eq!(taller[1], manga::rectangle([4.0, 36.0], [56.0, 116.0]));
    let drawn = manga::render_frames(&taller, 60, 120, 2.0, [255; 3]);
    assert_eq!(raster(&arena, frames).unwrap().bytes().unwrap(), drawn);
    let kept = crate::vector::layer_lines(&arena, lines);
    let ends = |index: usize| {
        let samples = &kept[index].samples;
        [samples[0].at[1], samples[samples.len() - 1].at[1]]
    };
    assert_eq!(
        [ends(0), ends(1), ends(2)],
        [[10., 20.], [30., 100.], [80., 90.]]
    );
    let (shown, drawn) = shown_and_drawn(&arena, lines);
    assert_eq!(shown, drawn);

    // The same rows out again: as it was, where nothing was in them.
    let edit = change_height(&arena, picture, Band { at: 40, by: -20 }).unwrap();
    undo_pair(&mut arena, &mut history, edit);
    assert_eq!(size_of(&arena, picture), Ok([60, 100]));
    assert!(red(&arena)[2..].iter().all(|shown| *shown));
    let back = manga::decode_panels(&read(&arena, frames, manga::PANELS).unwrap());
    assert_eq!(back, panels);
    // A line in what is taken out goes with it.
    let edit = change_height(&arena, picture, Band { at: 55, by: -30 }).unwrap();
    undo_pair(&mut arena, &mut history, edit);
    assert_eq!(crate::vector::layer_lines(&arena, lines).len(), 2);
    assert!(change_height(&arena, picture, Band { at: 0, by: -70 }).is_err());
}

#[test]
fn frames_balloons_and_words_turn_with_the_canvas() {
    use crate::manga::{self, Shape};
    let (mut arena, picture, mut history, first) = picture_of(60, 40);
    let clear = raster(&arena, first).unwrap().clone();
    let mut add = |entity: sue_core::Entity| {
        let id = entity.id();
        let spawn = landed(&arena, picture, None, entity);
        history.apply(&mut arena, spawn).unwrap();
        id
    };
    let panels = vec![
        manga::rectangle([4.0, 4.0], [30.0, 36.0]),
        vec![[34.0, 4.0], [56.0, 4.0], [56.0, 36.0], [40.0, 36.0]],
    ];
    let drawn = manga::render_frames(&panels, 60, 40, 2.0, [255; 3]);
    let drawn = RasterTile2D::from_bytes(60, 40, PixelFormat::Rgba8, drawn).unwrap();
    let frames = add(sue_core::Entity::new("Frames", drawn)
        .with_class(manga::FRAME)
        .with_property(manga::PANELS, manga::encode_panels(&panels)));
    let balloons = [
        Shape::Ellipse([5.0, 6.0, 35.0, 22.0]),
        Shape::Tail([[18.0, 20.0], [24.0, 20.0], [22.0, 36.0]]),
    ];
    let drawn = manga::render_balloons(&balloons, 60, 40, 2.0);
    let drawn = RasterTile2D::from_bytes(60, 40, PixelFormat::Rgba8, drawn).unwrap();
    let balloon = add(sue_core::Entity::new("Balloons", drawn)
        .with_class(manga::BALLOON)
        .with_property(manga::SHAPES, manga::encode_shapes(&balloons)));
    let words = add(sue_core::Entity::new("Words", clear)
        .with_class(TEXT)
        .with_property("text.x", 10.0)
        .with_property("text.y", 16.0)
        .with_property("text.box", "10,10,30,18"));
    let read = |arena: &Arena, id: EntityId, key: &str| {
        let entity = arena.get_by_id(id).unwrap();
        let text = entity.property(key).and_then(Value::as_str);
        text.unwrap().to_owned()
    };
    // What they keep draws what they show.
    let same = |arena: &Arena, step: &str| {
        let near = |id: EntityId, drawn: Vec<u8>| {
            let shown = raster(arena, id).unwrap().bytes().unwrap();
            let apart = shown
                .iter()
                .zip(&drawn)
                .filter(|(a, b)| a.abs_diff(**b) > 60);
            assert!(apart.count() < 24, "{step}");
        };
        let [w, h] = size_of(arena, picture).unwrap();
        let panels = manga::decode_panels(&read(arena, frames, manga::PANELS));
        near(frames, manga::render_frames(&panels, w, h, 2.0, [255; 3]));
        let shapes = manga::decode_shapes(&read(arena, balloon, manga::SHAPES));
        near(balloon, manga::render_balloons(&shapes, w, h, 2.0));
    };
    same(&arena, "as drawn");
    let edit = rotate_canvas(&arena, picture, true).unwrap();
    undo_pair(&mut arena, &mut history, edit);
    same(&arena, "turned right");
    // Their middle was at 20, 14: 26 from the right after the turn.
    assert_eq!(read(&arena, words, "text.box"), "16,16,36,24");
    let edit = flip_canvas(&arena, picture, true, false, "Flip").unwrap();
    undo_pair(&mut arena, &mut history, edit);
    same(&arena, "mirrored");
    let edit = rotate_canvas(&arena, picture, true).unwrap();
    undo_pair(&mut arena, &mut history, edit);
    let edit = flip_canvas(&arena, picture, false, true, "Flip").unwrap();
    undo_pair(&mut arena, &mut history, edit);
    same(&arena, "turned and mirrored");
}

#[test]
fn a_new_resolution_scales_words_borders_and_effect_lines() {
    let (mut arena, picture, mut history, first) = picture_of(40, 30);
    let lines = crate::manga::EffectLines {
        speed: true,
        a: [2.0, 4.0],
        b: [20.0, 10.0],
        count: 12,
        line: 1.5,
        seed: 3,
        rgb: [0; 3],
        style: crate::manga::EffectStyle::speed(),
    };
    let layer = sue_core::Entity::new("Words", raster(&arena, first).unwrap().clone())
        .with_class("sue.paint.text")
        .with_property("text.x", 10.0)
        .with_property("text.y", 6.0)
        .with_property("text.size", 12.0)
        .with_property("text.path", "1,2;3,4")
        .with_property("text.fit", "14,12;3:20")
        .with_property(crate::manga::BORDER, 3.0)
        .with_property(crate::manga::EFFECT_SPEC, lines.encode())
        .with_property(crate::effects::BORDER, true)
        .with_property(crate::effects::WATERCOLOR_WIDTH, 5.0);
    let layer = {
        let id = layer.id();
        let spawn = landed(&arena, picture, None, layer);
        history.apply(&mut arena, spawn).unwrap();
        id
    };
    let edit = resample(&arena, picture, [80, 60], 144.0).unwrap();
    undo_pair(&mut arena, &mut history, edit);
    let entity = arena.get_by_id(layer).unwrap();
    let number = |key: &str| entity.property(key).and_then(Value::as_f64);
    let text = |key: &str| entity.property(key).and_then(Value::as_str);
    assert_eq!(number("text.x"), Some(20.0));
    assert_eq!(number("text.y"), Some(12.0));
    assert_eq!(number("text.size"), Some(24.0));
    assert_eq!(text("text.path"), Some("2,4;6,8"));
    assert_eq!(text("text.fit"), Some("28,24;3:20"));
    assert_eq!(number(crate::manga::BORDER), Some(6.0));
    // An effect that is on at its usual width, and one that is off.
    assert_eq!(number(crate::effects::BORDER_WIDTH), Some(8.0));
    assert_eq!(number(crate::effects::WATERCOLOR_WIDTH), Some(10.0));
    let spec = text(crate::manga::EFFECT_SPEC).unwrap();
    let spec = crate::manga::EffectLines::decode(spec).unwrap();
    assert_eq!((spec.a, spec.b), ([4.0, 8.0], [40.0, 20.0]));
    assert!((spec.line - 3.0).abs() < 1e-6);
}

#[test]
fn the_lowest_drawing_is_found_on_any_layer() {
    let (mut arena, picture, mut history, first) = picture_of(20, 30);
    assert_eq!(drawn_height(&arena, picture), 0, "an empty page");
    let dot = |arena: &mut Arena, layer: EntityId, y: usize| {
        let tile = raster_mut(arena, layer).unwrap();
        tile.bytes_mut().unwrap()[(y * 20 + 7) * 4 + 3] = 255;
    };
    dot(&mut arena, first, 11);
    assert_eq!(drawn_height(&arena, picture), 12);
    // A layer filled all over is a background.
    let (spawn, ground) =
        add_raster_layer(&arena, picture, None, "Ground".to_owned(), None).unwrap();
    history.apply(&mut arena, spawn).unwrap();
    fill(&mut arena, ground, [90, 120, 200, 255]);
    assert_eq!(drawn_height(&arena, picture), 12);
    // Something on a hidden layer counts, where the layer lies.
    let (spawn, hidden) =
        add_raster_layer(&arena, picture, None, "Hidden".to_owned(), None).unwrap();
    history.apply(&mut arena, spawn).unwrap();
    dot(&mut arena, hidden, 20);
    let mut edit = set(hidden, picture::VISIBLE, false).then(set(hidden, picture::Y, 4_i64));
    edit.apply(&mut arena).unwrap();
    assert_eq!(drawn_height(&arena, picture), 25);
}

#[test]
fn the_lowest_drawing_is_found_at_16_bits() {
    let spec = NewPicture {
        width: 20,
        height: 30,
        deep: true,
        ..NewPicture::default()
    };
    let mut arena = Arena::new();
    let (mut edit, picture) = create(&spec).unwrap();
    edit.apply(&mut arena).unwrap();
    let (mut spawn, layer) =
        add_raster_layer(&arena, picture, None, "Ink".to_owned(), None).unwrap();
    spawn.apply(&mut arena).unwrap();
    assert_eq!(drawn_height(&arena, picture), 0, "an empty page");
    // Full ink, then ink so thin that 8 bits would round it to nothing.
    for (row, alpha) in [(11, u16::MAX), (20, 100)] {
        let tile = raster_mut(&mut arena, layer).unwrap();
        let mut samples = tile.samples16().unwrap();
        samples[(row * 20 + 7) * 4 + 3] = alpha;
        *tile = tile.with_samples16(&samples).unwrap();
        assert!(tile.is_deep());
        assert_eq!(drawn_height(&arena, picture), row as u32 + 1);
    }
}
