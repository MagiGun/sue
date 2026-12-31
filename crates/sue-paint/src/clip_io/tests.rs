//! The `.clip` converter's promises, on generated pictures and documents
//! only: no file made by Clip Studio enters the repository.

use sue_core::{Arena, Entity, EntityId, PixelFormat, RasterTile2D, ReversibleTransaction};
use sue_io::clip::{ClipBitmap, ClipDocument, ClipLayer, read, testkit, write};
use sue_model::{BlendMode, Foreign, class, picture};

use super::*;
use crate::composite::{self, RenderOptions};
use crate::doc::{self, NewPicture};

fn apply(arena: &mut Arena, mut edit: impl ReversibleTransaction<Arena>) {
    edit.apply(arena).expect("the edit applies");
}

/// A raster layer `width` by `height` at `at`, its pixels from `paint`.
fn raster(
    name: &str,
    width: u32,
    height: u32,
    at: [i64; 2],
    paint: impl Fn(u32, u32) -> [u8; 4],
) -> Entity {
    let mut pixels = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        for x in 0..width {
            pixels.extend_from_slice(&paint(x, y));
        }
    }
    let tile = RasterTile2D::from_bytes(width, height, PixelFormat::Rgba8, pixels).unwrap();
    let mut entity = Entity::new(name, tile).with_class(class::LAYER);
    if at[0] != 0 {
        entity = entity.with_property(picture::X, at[0]);
    }
    if at[1] != 0 {
        entity = entity.with_property(picture::Y, at[1]);
    }
    entity
}

/// A picture with paper, moved and masked layers, a folder with its own
/// blend mode holding a clipped layer, the two glow modes, a hidden layer,
/// a draft and a reference layer.
fn a_picture(arena: &mut Arena) -> EntityId {
    let (edit, picture) = doc::create(&NewPicture {
        width: 300,
        height: 260,
        paper: Some(sue_core::Color::srgb8(250, 240, 200)),
        ..NewPicture::default()
    })
    .unwrap();
    apply(arena, edit);
    let add = |arena: &mut Arena, entity: Entity| {
        let id = entity.id();
        let spawn = doc::landed(arena, picture, None, entity);
        apply(arena, spawn);
        id
    };
    let back = add(
        arena,
        raster("Back", 300, 260, [0, 0], |x, y| {
            [(x % 256) as u8, (y % 256) as u8, 90, 255]
        }),
    );
    apply(arena, doc::set(back, picture::OPACITY, 0.75));
    let moved = add(
        arena,
        raster("Moved", 120, 90, [-20, 40], |x, y| {
            [
                200,
                (x * 2) as u8,
                (y * 2) as u8,
                ((x + y) % 200) as u8 + 30,
            ]
        }),
    );
    let (mask, _) = doc::new_mask(arena, moved, |x, _| if x < 50 { 1.0 } else { 0.25 }).unwrap();
    apply(arena, mask);
    apply(
        arena,
        doc::set(moved, picture::BLEND, BlendMode::GlowDodge.name()),
    );
    let glow = add(
        arena,
        raster("Glow", 300, 260, [0, 0], |x, y| {
            [40, 80, 160, if (x / 9 + y / 7) % 2 == 0 { 140 } else { 0 }]
        }),
    );
    apply(
        arena,
        doc::set(glow, picture::BLEND, BlendMode::AddGlow.name()),
    );
    let inside = add(
        arena,
        raster("Inside", 300, 260, [0, 0], |x, _| {
            [10, 200, 30, (x % 255) as u8]
        }),
    );
    let clipped = add(
        arena,
        raster("Clipped", 300, 260, [0, 0], |_, y| {
            [250, 10, 10, (y % 255) as u8]
        }),
    );
    apply(arena, doc::set(clipped, picture::CLIP, true));
    let (folder_edit, folder) = doc::new_folder(arena, picture, Some(clipped), true);
    apply(arena, folder_edit);
    if let Some(edit) = doc::set_folder(arena, inside, Some(folder)) {
        apply(arena, edit);
    }
    apply(
        arena,
        doc::set(folder, picture::BLEND, BlendMode::Multiply.name()),
    );
    apply(arena, doc::set(folder, picture::OPACITY, 0.5));
    let hidden = add(
        arena,
        raster("Hidden", 300, 260, [0, 0], |_, _| [0, 0, 0, 255]),
    );
    apply(arena, doc::set(hidden, picture::VISIBLE, false));
    let draft = add(
        arena,
        raster("Draft", 300, 260, [0, 0], |_, _| [9, 9, 9, 255]),
    );
    apply(arena, doc::set(draft, picture::DRAFT, true));
    let reference = add(
        arena,
        raster("Reference", 300, 260, [0, 0], |x, _| {
            [0, 0, 255, (x / 3) as u8]
        }),
    );
    apply(arena, doc::set(reference, doc::REFERENCE, true));
    picture
}

fn flat(arena: &Arena, picture: EntityId) -> Vec<u8> {
    composite::flatten(
        arena,
        picture,
        RenderOptions {
            paper: true,
            drafts: true,
        },
    )
    .unwrap()
    .bytes()
    .unwrap()
    .to_vec()
}

/// The layers in words: kind, name, style, folder, locks, mask switch.
fn described(arena: &Arena, picture: EntityId) -> Vec<String> {
    doc::layers(arena, picture)
        .iter()
        .map(|info| {
            let folder = doc::folder_of(arena, info.id)
                .and_then(|folder| arena.get_by_id(folder).ok())
                .map(|folder| folder.name().to_owned());
            let blend = if doc::is_folder(arena, info.id) {
                doc::folder_blend(arena, info.id)
            } else {
                info.style.blend
            };
            format!(
                "{:?} {} {} {:?} {} {} {} {} {:?} {} {}",
                info.kind,
                info.name,
                info.style.opacity,
                blend,
                info.style.visible,
                info.style.clip,
                info.style.draft,
                doc::is_reference(arena, info.id),
                folder,
                doc::mask_of(arena, info.id).is_some(),
                doc::mask_on(arena, info.id),
            )
        })
        .collect()
}

/// Opens `bytes` into a fresh arena.
fn opened(bytes: &[u8]) -> (Arena, EntityId, Report) {
    let mut arena = Arena::new();
    let (edit, picture, report) = open(bytes, "Opened", "Open").unwrap();
    apply(&mut arena, edit);
    (arena, picture, report)
}

#[test]
fn every_blend_mode_has_a_clip_number_both_ways() {
    for mode in BlendMode::ALL.iter().chain(&[BlendMode::Through]) {
        assert_eq!(blend_of(composite_of(*mode)), Some(*mode), "{mode:?}");
    }
    assert_eq!(composite_of(BlendMode::GlowDodge), 10);
    assert_eq!(composite_of(BlendMode::AddGlow), 12);
    assert_eq!(blend_of(99), None);
}

#[test]
fn a_picture_through_a_clip_comes_back_with_the_same_composite_and_layers() {
    let mut arena = Arena::new();
    let picture = a_picture(&mut arena);
    let (bytes, report) = encode_with_report(&arena, picture).unwrap();
    assert!(report.exact(), "{}", report.summary());
    let doc = read(&bytes).unwrap();
    assert_eq!(doc.sue, None, "no hidden copy of the project");
    assert_eq!((doc.width, doc.height), (300, 260));
    let (back, again, report) = opened(&bytes);
    assert!(report.exact(), "{}", report.summary());
    assert_eq!(
        flat(&back, again),
        flat(&arena, picture),
        "the same picture"
    );
    assert_eq!(described(&back, again), described(&arena, picture));
    let moved = doc::layers(&back, again)
        .into_iter()
        .find(|info| info.name == "Moved")
        .unwrap()
        .id;
    let mask = doc::mask_of(&back, moved).unwrap();
    assert_eq!(
        doc::raster(&back, mask).unwrap().format(),
        PixelFormat::Gray8,
        "a gray mask, as Sue makes and paints them"
    );
    // Written again unchanged, the file is the same.
    assert_eq!(encode(&back, again).unwrap(), bytes);
}

#[test]
fn a_world_camera_goes_into_a_clip_as_what_it_sees() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let bytes = write(&testkit::raster_subset(80, 60, 7)).unwrap();
    let (mut arena, picture, _) = opened(&bytes);
    let (create, camera) = crate::three::world::create(&arena, picture, None).unwrap();
    let mut history = sue_core::UndoStack::new();
    history.apply(&mut arena, create).unwrap();
    let (add, plane) = crate::three::world::add_plane(&arena, picture, camera).unwrap();
    history.apply(&mut arena, add).unwrap();
    let ink = doc::raster_mut(&mut arena, plane).unwrap();
    ink.bytes_mut().unwrap().fill(255);
    let looks = |arena: &Arena, picture| {
        crate::composite::flatten(arena, picture, crate::composite::RenderOptions::default())
            .unwrap()
            .bytes()
            .unwrap()
            .to_vec()
    };
    let before = looks(&arena, picture);

    let (bytes, report) = encode_with_report(&arena, picture).unwrap();
    let name = format!("{} (camera)", arena.get_by_id(camera).unwrap().name());
    assert_eq!(report.names(Outcome::Flattened), [name.as_str()]);
    assert!(!report.exact());
    let (back, again, _) = opened(&bytes);
    let layers = doc::layers(&back, again);
    let shown = |name: &str| {
        let layer = layers.iter().find(|layer| layer.name == name).unwrap();
        layer.style.visible
    };
    assert!(shown(&name));
    assert!(!shown(arena.get_by_id(plane).unwrap().name()));
    assert_eq!(looks(&back, again), before);

    // The scene keeps its camera, and undo still leads out of it.
    assert_eq!(crate::three::world::owner(&arena, plane), Some(camera));
    assert!(history.undo(&mut arena).unwrap());
    assert!(history.undo(&mut arena).unwrap());
    let (_, report) = encode_with_report(&arena, picture).unwrap();
    assert!(report.names(Outcome::Flattened).is_empty());
}

#[test]
fn poster_frame_changes_only_the_clip_preview_and_keeps_the_live_exposures() {
    use crate::anim;
    let mut arena = Arena::new();
    let (edit, picture) = doc::create(&NewPicture {
        width: 4,
        height: 3,
        paper: None,
        ..Default::default()
    })
    .unwrap();
    apply(&mut arena, edit);
    let timeline = anim::new_timeline(&arena, picture, 12, 6);
    apply(&mut arena, timeline);
    let folder = anim::track_folder(&anim::timeline(&arena, picture).unwrap().tracks[0]).unwrap();
    for (frame, x, rgba) in [(0, 0_usize, [255, 0, 0, 255]), (3, 1, [0, 255, 0, 255])] {
        let (edit, id) = anim::new_cel(&arena, picture, folder, frame).unwrap();
        apply(&mut arena, edit);
        doc::raster_mut(&mut arena, id)
            .unwrap()
            .bytes_mut()
            .unwrap()[x * 4..x * 4 + 4]
            .copy_from_slice(&rgba);
    }
    let sequence = anim::timeline(&arena, picture).unwrap();
    let blank = anim::assign(sequence, 0, 5, None, picture, 6);
    apply(&mut arena, anim::set(picture, blank, "Blank"));
    apply(
        &mut arena,
        doc::set(picture, anim::setup::PLAY_START, 4_i64),
    );
    let revision = arena.revision();
    let first = encode(&arena, picture).unwrap();
    let file = read(&first).unwrap();
    let preview = file.preview.as_ref().unwrap();
    assert_eq!((preview.width, preview.height), (4, 3));
    assert_eq!(&preview.rgba[..8], &[0, 0, 0, 0, 0, 255, 0, 255]);

    // A fresh playhead must update the thumbnail even when the imported
    // document's layer and timeline fingerprints still match exactly.
    let (back, page, _) = opened(&first);
    let (bytes, _) = encode_with_report_at(&back, page, Some(1)).unwrap();
    let selected = read(&bytes).unwrap();
    assert_eq!(
        &selected.preview.as_ref().unwrap().rgba[..8],
        &[255, 0, 0, 255, 0, 0, 0, 0]
    );
    assert_eq!(selected.timeline, file.timeline);
    assert_eq!(selected.root, file.root);
    let (bytes, _) = encode_with_report_at(&arena, picture, Some(5)).unwrap();
    assert!(
        read(&bytes)
            .unwrap()
            .preview
            .unwrap()
            .rgba
            .iter()
            .all(|&v| v == 0)
    );
    assert_eq!(arena.revision(), revision);
    let (again, page, _) = opened(&bytes);
    for (frame, poster) in [(1, selected.preview.as_ref().unwrap()), (4, preview)] {
        let view = anim::frame_view(&again, page, frame, None, None).unwrap();
        let shown = composite::flatten_view(
            &again,
            page,
            RenderOptions {
                paper: true,
                drafts: false,
            },
            Some(&view),
        )
        .unwrap();
        assert_eq!(shown.bytes().unwrap(), poster.rgba.as_slice());
    }
}

#[test]
fn an_untouched_imported_document_exports_to_the_same_document() {
    for (name, mut doc) in testkit::documents() {
        let bytes = write(&doc).unwrap();
        let (arena, picture, report) = opened(&bytes);
        let back = read(&encode(&arena, picture).unwrap()).unwrap();
        let mut want = read(&bytes).unwrap();
        // The hidden copy of a Sue project is no longer written.
        want.sue = None;
        want.foreign.sue_columns.clear();
        want.foreign
            .shapes
            .retain(|shape| shape.table != "SueProject");
        assert_eq!(back, want, "{name}");
        // Going back, nothing is said: every layer goes as it came.
        let (_, wrote) = encode_with_report(&arena, picture).unwrap();
        assert!(wrote.exact(), "{name}: {}", wrote.summary());
        // Coming in, a file of only what Sue maps is said exact.
        if name.starts_with("raster subset") && doc.sue.take().is_none() {
            assert!(report.exact(), "{name}: {}", report.summary());
        }
    }
}

/// The document `doc` with the layer named `name` (anywhere) changed.
fn layer_named<'a>(layers: &'a mut [ClipLayer], name: &str) -> Option<&'a mut ClipLayer> {
    for layer in layers {
        if layer.name == name {
            return Some(layer);
        }
        if let Some(found) = layer_named(&mut layer.children, name) {
            return Some(found);
        }
    }
    None
}

#[test]
fn an_edited_layer_loses_its_kept_data_and_only_it_across_a_save_and_reopen() {
    let mut doc = testkit::raster_subset(80, 60, 7);
    testkit::add_foreign(&mut doc, 7);
    doc.sue = None;
    let bytes = write(&doc).unwrap();
    let want = read(&bytes).unwrap();
    let (arena, picture, _) = opened(&bytes);
    // Into a Sue project and out again.
    let mut file = sue_core::SueFile::new();
    file.set_arena(&arena);
    let mut arena = sue_core::SueFile::from_bytes(&file.to_bytes())
        .unwrap()
        .arena(&sue_model::registry())
        .unwrap();
    let back = doc::layers(&arena, picture)
        .into_iter()
        .find(|info| info.name == "Back")
        .unwrap()
        .id;
    assert!(
        arena.get_by_id(back).unwrap().ext::<Foreign>().is_some(),
        "the kept data was saved"
    );
    // One pixel of one layer painted.
    doc::raster_mut(&mut arena, back)
        .unwrap()
        .bytes_mut()
        .unwrap()[0] ^= 0xff;
    let (bytes, report) = encode_with_report(&arena, picture).unwrap();
    assert!(report.exact());
    let mut got = read(&bytes).unwrap();
    let mut want = want;
    let edited = layer_named(&mut got.root.children, "Back").unwrap().clone();
    let kept = layer_named(&mut want.root.children, "Back")
        .unwrap()
        .clone();
    assert!(!kept.columns.is_empty(), "the file had columns of its own");
    assert!(
        kept.columns
            .iter()
            .any(|column| !edited.columns.contains(column)),
        "the edited layer's own columns are gone"
    );
    assert_ne!(edited.pixels, kept.pixels);
    // Everything else is as it was read; what described the edited
    // layer's stored bitmaps went with them.
    let gone: Vec<String> = [&kept.pixels, &edited.pixels]
        .into_iter()
        .flatten()
        .map(|bitmap| bitmap.external.clone())
        .collect();
    for doc in [&mut got, &mut want] {
        doc.foreign.external.retain(|(id, _)| !gone.contains(id));
    }
    *layer_named(&mut got.root.children, "Back").unwrap() = kept;
    // Both fresh previews must agree exactly at this size. Only the
    // observed native cover and the Sue thumbnail are new records.
    assert_eq!(got.foreign.tables.len(), want.foreign.tables.len() + 1);
    let index = got
        .foreign
        .tables
        .iter()
        .position(|table| table.name == "CanvasPreview")
        .unwrap();
    let native = got.foreign.tables.remove(index);
    assert_eq!(native.rows.len(), 1);
    let data = native
        .columns
        .iter()
        .position(|name| name == "ImageData")
        .unwrap();
    let image = sue_io::decode_png(native.rows[0].1[data].bytes().unwrap()).unwrap();
    assert_eq!((image.tile.width(), image.tile.height()), (80, 60));
    assert_eq!(
        image.tile.bytes().unwrap(),
        got.preview.as_ref().unwrap().rgba
    );

    got.preview.clone_from(&want.preview);
    got.foreign
        .shapes
        .retain(|shape| shape.table != "SueDocumentPart");
    assert_eq!(got, want);
}

#[test]
fn opening_is_one_undo_step_that_leaves_nothing_behind() {
    let doc = testkit::raster_subset(40, 30, 3);
    let bytes = write(&ClipDocument { sue: None, ..doc }).unwrap();
    let mut arena = Arena::new();
    let (edit, picture, _) = new_picture(&read(&bytes).unwrap(), "A", "Open").unwrap();
    let mut edit = edit;
    edit.apply(&mut arena).unwrap();
    let after: Vec<_> = arena.iter().map(|(_, entity)| entity.clone()).collect();
    assert!(arena.get_by_id(picture).is_ok());
    edit.revert(&mut arena).unwrap();
    assert_eq!(arena.iter().count(), 0, "undo takes every entity away");
    assert!(arena.relations().iter().next().is_none());
    edit.apply(&mut arena).unwrap();
    let again: Vec<_> = arena.iter().map(|(_, entity)| entity.clone()).collect();
    assert_eq!(again.len(), after.len());
    for entity in &after {
        assert_eq!(
            arena.get_by_id(entity.id()).unwrap(),
            entity,
            "redo, same ids"
        );
    }
}

#[test]
fn layers_imported_into_a_picture_land_in_the_picked_folder() {
    let mut arena = Arena::new();
    let (edit, picture) = doc::create(&NewPicture {
        width: 64,
        height: 48,
        ..NewPicture::default()
    })
    .unwrap();
    apply(&mut arena, edit);
    let (folder_edit, folder) = doc::new_folder(&arena, picture, None, false);
    apply(&mut arena, folder_edit);
    let mut doc = ClipDocument::new(64, 48, 72.0);
    doc.root.children = vec![
        ClipLayer::raster(
            "One",
            0,
            0,
            ClipBitmap::color(64, 48, &[5, 5, 5, 255].repeat(64 * 48)),
        ),
        ClipLayer::raster(
            "Two",
            3,
            4,
            ClipBitmap::color(8, 8, &[7, 7, 7, 255].repeat(64)),
        ),
    ];
    let before = doc::layers(&arena, picture).len();
    let (edit, report) = into_picture(&arena, picture, Some(folder), &doc, "Import").unwrap();
    assert!(report.exact());
    apply(&mut arena, edit);
    let layers = doc::layers(&arena, picture);
    assert_eq!(layers.len(), before + 2);
    for name in ["One", "Two"] {
        let id = layers.iter().find(|info| info.name == name).unwrap().id;
        assert_eq!(doc::folder_of(&arena, id), Some(folder), "{name}");
    }
}

#[test]
fn a_correction_layer_is_kept_for_sue_and_said() {
    let mut arena = Arena::new();
    let (edit, picture) = doc::create(&NewPicture {
        width: 32,
        height: 32,
        ..NewPicture::default()
    })
    .unwrap();
    apply(&mut arena, edit);
    let (correction, _) = doc::new_correction(&arena, picture, None, "Posterize", "posterize:4");
    apply(&mut arena, correction);
    let (bytes, report) = encode_with_report(&arena, picture).unwrap();
    assert!(!report.exact());
    assert_eq!(report.names(Outcome::SueOnly), ["Posterize"]);
    assert!(
        report
            .summary()
            .contains("kept for Sue only, empty in Clip Studio: Posterize"),
        "{}",
        report.summary()
    );
    let doc = read(&bytes).unwrap();
    assert_eq!(
        doc.all_layers().len(),
        3,
        "paper, the layer and the correction"
    );
    let correction = doc.all_layers()[2];
    assert_eq!(
        correction.content,
        Some(sue_io::clip::ClipContent::Correction(
            sue_io::clip::ClipCorrection::Posterize { levels: 4 }
        ))
    );
    // Clip Studio is given a layer with nothing on it.
    let shown = correction.pixels.as_ref().unwrap().decode().unwrap();
    assert!(shown.data.iter().all(|value| *value == 0));
}

#[test]
fn a_changed_layer_clip_studio_drew_from_more_than_pixels_is_said_flattened() {
    let mut doc = ClipDocument::new(40, 30, 72.0);
    let layer = |name: &str| {
        ClipLayer::raster(
            name,
            0,
            0,
            ClipBitmap::color(40, 30, &[5_u8, 6, 7, 255].repeat(40 * 30)),
        )
    };
    let mut tone = layer("Tone");
    tone.columns.push((
        "FilterLayerInfo".to_owned(),
        sue_io::sqlite::Value::Blob(vec![1, 2, 3]),
    ));
    let mut text = layer("Words");
    text.layer_type = 7;
    doc.root.children = vec![layer("Ink"), tone, text];
    let (mut arena, picture, opened) = opened(&write(&doc).unwrap());
    assert_eq!(opened.names(Outcome::Kept), ["Tone", "Words"]);
    // Untouched, each goes back as it came: nothing to say.
    let (_, report) = encode_with_report(&arena, picture).unwrap();
    assert!(report.exact(), "{}", report.summary());
    // Painted on in Sue: the plain layer is still exact, the other two
    // lose what Clip Studio drew them from, and the report says so.
    for info in doc::layers(&arena, picture) {
        doc::raster_mut(&mut arena, info.id)
            .unwrap()
            .bytes_mut()
            .unwrap()[0] ^= 0xff;
    }
    let (_, report) = encode_with_report(&arena, picture).unwrap();
    assert_eq!(report.names(Outcome::Exact), ["Ink"]);
    assert_eq!(report.names(Outcome::Flattened), ["Tone", "Words"]);
    assert!(
        report
            .summary()
            .contains("written as their pixels: Tone, Words")
    );
}

/// Writes `.clip` files for the hands-on check in Clip Studio into the
/// folder `SUE_CLIP_HANDS_ON` names: the test picture, and a generated
/// document with every raster feature taken through Sue and back.
#[test]
#[ignore = "writes files for a person to open in Clip Studio"]
fn write_files_for_the_hands_on_check() {
    let Some(dir) = std::env::var_os("SUE_CLIP_HANDS_ON") else {
        return;
    };
    let dir = std::path::PathBuf::from(dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut arena = Arena::new();
    let picture = a_picture(&mut arena);
    std::fs::write(
        dir.join("sue-picture.clip"),
        encode(&arena, picture).unwrap(),
    )
    .unwrap();
    let mut doc = testkit::raster_subset(600, 400, 11);
    doc.sue = None;
    let (arena, picture, _) = opened(&write(&doc).unwrap());
    std::fs::write(
        dir.join("raster-subset-through-sue.clip"),
        encode(&arena, picture).unwrap(),
    )
    .unwrap();
}
