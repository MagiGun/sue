//! Verify the native layer rows after a complete editor round trip.
use super::*;
use crate::clip_io;
use sue_core::{ReversibleTransaction, UndoStack, txn::SetProperty};
use sue_io::clip::{column, read, write};
use sue_io::sqlite::Value as Sql;

fn tiny(folder_mode: i64, ink_mode: i64) -> ClipDocument {
    let mut source = ClipDocument::new(4, 3, 72.);
    let mut folder = ClipLayer::folder("A");
    folder.composite = folder_mode;
    folder.folder |= 64;
    folder
        .columns
        .push(("AnimationFolder".into(), Sql::Integer(1)));
    let mut ink = ClipLayer::raster("1", 0, 0, ClipBitmap::color(4, 3, &[185; 48]));
    ink.composite = ink_mode;
    let mut light = ClipLayer::raster("Light", 0, 0, ClipBitmap::color(4, 3, &[]));
    light.layer_type = 4098;
    light.columns.push((
        "FilterLayerInfo".into(),
        Sql::Blob(
            [1_i32, 8, -20, 50]
                .into_iter()
                .flat_map(i32::to_be_bytes)
                .collect(),
        ),
    ));
    for (index, layer) in [&mut folder, &mut ink, &mut light].into_iter().enumerate() {
        layer.id = 15 + index as i64;
        layer.uuid = format!("{:032x}", layer.id);
        layer
            .columns
            .push(("FutureSetting".into(), Sql::Blob(vec![8, index as u8, 6])));
    }
    folder.children.push(ink);
    source.root.children = vec![folder, light];
    source
}

fn open(source: &ClipDocument) -> (Arena, EntityId) {
    let (mut edit, picture, _) = clip_io::open(&write(source).unwrap(), "Test", "Open").unwrap();
    let mut arena = Arena::new();
    edit.apply(&mut arena).unwrap();
    (arena, picture)
}

fn layer(arena: &Arena, picture: EntityId, name: &str) -> EntityId {
    doc::layers(arena, picture)
        .into_iter()
        .find(|l| l.name == name)
        .unwrap()
        .id
}

fn saved(arena: &Arena, picture: EntityId) -> ClipDocument {
    read(&clip_io::encode(arena, picture).unwrap()).unwrap()
}

fn assert_native_rows(source: &ClipDocument, saved: &ClipDocument) {
    let before = source.all_layers();
    let after = saved.all_layers();
    assert_eq!(before.len(), after.len());
    for (a, b) in before.into_iter().zip(after) {
        assert_eq!((a.id, &a.uuid, a.layer_type), (b.id, &b.uuid, b.layer_type));
        for (key, value) in &a.columns {
            assert_eq!(column(&b.columns, key), Some(value), "{key}");
        }
    }
}

#[test]
fn close_folder_and_change_blends_without_rebuilding_the_native_rows() {
    let source = tiny(30, 0);
    let (mut arena, picture) = open(&source);
    let folder = layer(&arena, picture, "A");
    let ink = layer(&arena, picture, "1");
    let light = layer(&arena, picture, "Light");
    assert_eq!(doc::folder_blend(&arena, folder), BlendMode::Through);
    assert_eq!(arena.get_by_id(light).unwrap().class(), doc::CORRECTION);
    let edit = doc::set(folder, doc::OPEN, false)
        .then(doc::set(folder, picture::BLEND, BlendMode::Multiply.name()))
        .then(doc::set(ink, picture::BLEND, BlendMode::Screen.name()))
        .then(doc::set(light, picture::BLEND, BlendMode::Multiply.name()));
    let mut history = UndoStack::new();
    history.apply(&mut arena, edit).unwrap();
    let changed = saved(&arena, picture);
    assert_native_rows(&source, &changed);
    let row = &changed.layers()[0];
    assert_eq!((row.folder, row.composite), (1 | 64 | 16, 2));
    assert_eq!(row.children[0].composite, 8);
    assert_eq!(changed.layers()[1].composite, 2);
    history.undo(&mut arena).unwrap();
    let original = saved(&arena, picture);
    assert_native_rows(&source, &original);
    assert_eq!(original.layers()[0].folder, 1 | 64);
    assert_eq!(original.layers()[0].composite, 30);
    history.redo(&mut arena).unwrap();
    assert_eq!(saved(&arena, picture).layers(), changed.layers());

    let (mut reopened, picture) = open(&changed);
    let folder = layer(&reopened, picture, "A");
    let ink = layer(&reopened, picture, "1");
    assert!(!doc::is_open(&reopened, folder));
    assert_eq!(doc::folder_blend(&reopened, folder), BlendMode::Multiply);
    doc::set(folder, doc::OPEN, true)
        .then(SetProperty::remove(folder, picture::BLEND))
        .then(SetProperty::remove(ink, picture::BLEND))
        .apply(&mut reopened)
        .unwrap();
    let reset = saved(&reopened, picture);
    assert_native_rows(&source, &reset);
    assert_eq!(reset.layers()[0].folder, 1 | 64);
    assert_eq!(reset.layers()[0].composite, 30);
    assert_eq!(reset.layers()[0].children[0].composite, 0);
}

#[test]
fn unknown_native_blends_survive_unrelated_edits_until_explicitly_replaced() {
    let source = tiny(990, 991);
    let (mut arena, picture) = open(&source);
    let folder = layer(&arena, picture, "A");
    let ink = layer(&arena, picture, "1");
    assert_eq!(doc::folder_blend(&arena, folder), BlendMode::Normal);
    doc::set(folder, doc::OPEN, false)
        .then(doc::set(ink, picture::OPACITY, 0.5))
        .apply(&mut arena)
        .unwrap();
    let closed = saved(&arena, picture);
    assert_native_rows(&source, &closed);
    let row = &closed.layers()[0];
    assert!(!row.is_open());
    assert_eq!(row.composite, 990);
    assert_eq!(row.children[0].composite, 991);
    assert_eq!(row.children[0].opacity, 128);
    doc::set(folder, picture::BLEND, BlendMode::Through.name())
        .then(doc::set(ink, picture::BLEND, BlendMode::Multiply.name()))
        .apply(&mut arena)
        .unwrap();
    let replaced = saved(&arena, picture);
    assert_native_rows(&source, &replaced);
    assert_eq!(replaced.layers()[0].composite, 30);
    assert_eq!(replaced.layers()[0].children[0].composite, 2);
}

#[test]
fn opening_a_folder_marked_only_as_closed_keeps_its_children() {
    let mut source = tiny(0, 0);
    source.root.children[0].folder = 16;
    let (mut arena, picture) = open(&source);
    let folder = layer(&arena, picture, "A");
    assert!(!doc::is_open(&arena, folder));
    doc::set(folder, doc::OPEN, true).apply(&mut arena).unwrap();
    let opened = saved(&arena, picture);
    assert_native_rows(&source, &opened);
    assert!(opened.layers()[0].is_folder());
    assert!(opened.layers()[0].is_open());
    assert_eq!(opened.layers()[0].children[0].name, "1");
}

#[test]
fn a_blend_edit_does_not_hide_changed_pixels() {
    let source = tiny(0, 0);
    let (mut arena, picture) = open(&source);
    let ink = layer(&arena, picture, "1");
    doc::set(ink, picture::BLEND, BlendMode::Multiply.name())
        .apply(&mut arena)
        .unwrap();
    doc::raster_mut(&mut arena, ink)
        .unwrap()
        .bytes_mut()
        .unwrap()[..4]
        .copy_from_slice(&[1, 2, 3, 255]);
    let changed = saved(&arena, picture);
    let ink = &changed.layers()[0].children[0];
    assert_eq!(ink.composite, 2);
    assert_eq!(
        &ink.pixels.as_ref().unwrap().decode().unwrap().data[..4],
        &[1, 2, 3, 255]
    );
}

// Compare the external mixer payloads by id without copying any bitmaps.
fn mixers(doc: &ClipDocument) -> std::collections::BTreeMap<&[u8], &[u8]> {
    let tracks = doc
        .foreign
        .tables
        .iter()
        .find(|t| t.name == "Track")
        .unwrap();
    let mut payloads = std::collections::BTreeMap::new();
    for name in ["TrackActionMixer", "TrackActionMixer2"] {
        let col = tracks
            .columns
            .iter()
            .position(|column| column == name)
            .unwrap();
        for (_, row) in &tracks.rows {
            let id = row[col].bytes().unwrap();
            let chunk = doc
                .foreign
                .chunks
                .iter()
                .find(|chunk| chunk.kind == *b"Exta" && chunk.data.get(8..48) == Some(id))
                .unwrap();
            payloads.insert(id, chunk.data.as_slice());
        }
    }
    payloads
}

#[test]
#[ignore = "set SUE_CLIP_TUTORIAL to CSP tutorial.clip"]
fn tutorial_folder_disclosure_and_blend_keep_the_native_track_link() {
    let bytes = std::fs::read(std::env::var_os("SUE_CLIP_TUTORIAL").unwrap()).unwrap();
    let source = clip_io::read_for_editing(&bytes).unwrap();
    let (mut edit, picture, _) = clip_io::new_picture(&source, "Study", "Open").unwrap();
    let mut arena = Arena::new();
    edit.apply(&mut arena).unwrap();
    let id = layer(&arena, picture, "A");
    let original = source.layers().iter().find(|l| l.name == "A").unwrap();
    doc::set(id, doc::OPEN, !original.is_open())
        .then(doc::set(id, picture::BLEND, BlendMode::Multiply.name()))
        .apply(&mut arena)
        .unwrap();
    let mut changed = saved(&arena, picture);
    assert_eq!(mixers(&source).len(), 16);
    assert_eq!(mixers(&source), mixers(&changed));
    // Discard Sue's parts to prove the original Track.LayerUuidWithTrack
    // still resolves to this folder and the native mixer recovers its cels.
    changed.timeline = None;
    for row in &mut changed.root.children {
        if matches!(row.content, Some(ClipContent::AnimationFolder(_))) {
            row.content = None;
        }
    }
    assert!(changed.import_native_timeline());
    let row = changed.layers().iter().find(|l| l.name == "A").unwrap();
    assert_eq!(row.id, original.id);
    assert_eq!(row.uuid, original.uuid);
    assert_eq!(row.folder, original.folder ^ 16);
    assert_eq!(row.composite, 2);
    assert!(matches!(row.content, Some(ClipContent::AnimationFolder(_))));
    assert_eq!(row.content, original.content);
}

/// Painting should invalidate the old offscreen, never transfer an
/// animation link to the first surviving copy in display order.
#[test]
fn painting_and_duplicating_a_cel_keep_the_original_uuid_and_separate_ink() {
    let source = tiny(30, 0);
    let before = &source.root.children[0].children[0];
    let (mut arena, picture) = open(&source);
    let ink = layer(&arena, picture, "1");
    let (mut duplicate, copies) = doc::duplicate_layers(&arena, picture, &[ink]).unwrap();
    duplicate.apply(&mut arena).unwrap();
    assert_ne!(copies[0], ink);
    let copy = arena.get_by_id(copies[0]).unwrap().name().to_owned();
    for painted in [false, true] {
        if painted {
            let tile = doc::raster_mut(&mut arena, ink).unwrap();
            tile.bytes_mut().unwrap()[..4].copy_from_slice(&[7, 13, 42, 255]);
        }
        let doc = saved(&arena, picture);
        let rows = &doc.root.children[0].children;
        assert_eq!(rows.len(), 2);
        let original = rows.iter().find(|r| r.name == "1").unwrap();
        let copy = rows.iter().find(|r| r.name == copy).unwrap();
        assert_eq!(original.id, before.id);
        assert_eq!(original.uuid, before.uuid);
        assert_ne!(copy.id, before.id);
        assert_ne!(copy.uuid, before.uuid);
        let a = original.pixels.as_ref().unwrap();
        let b = copy.pixels.as_ref().unwrap();
        assert_ne!(a.ids, b.ids);
        assert!(a.external.is_empty() || a.external != b.external);
        assert_eq!(&b.decode().unwrap().data[..4], &[185; 4]);
        if painted {
            assert_eq!(&a.decode().unwrap().data[..4], &[7, 13, 42, 255]);
        } else {
            assert_eq!(&a.decode().unwrap().data[..4], &[185; 4]);
        }
    }
}

#[test]
fn marking_a_cel_does_not_throw_away_native_render_columns() {
    let source = tiny(30, 0);
    let (mut arena, picture) = open(&source);
    let ink = layer(&arena, picture, "1");
    doc::set(ink, crate::anim::cels::drawing::PROPERTY, "key")
        .apply(&mut arena)
        .unwrap();
    let doc = saved(&arena, picture);
    assert_native_rows(&source, &doc);
}
