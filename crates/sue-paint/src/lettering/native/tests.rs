//! Exercise the Paint facade without a window, file, or external font.
use super::*;
use crate::lettering::{self, Lettering};
use sue_core::{ReversibleTransaction, UndoStack};
use sue_model::{Mark, mark_kind};

fn page() -> (Arena, EntityId) {
    let mut arena = Arena::new();
    let (mut create, id) = doc::create(&doc::NewPicture {
        width: 320,
        height: 160,
        ..Default::default()
    })
    .unwrap();
    create.apply(&mut arena).unwrap();
    (arena, id)
}

fn line(text: &str) -> Patch<'_> {
    Patch {
        text: Some(text),
        x: Some(160.),
        y: Some(80.),
        size: Some(24.),
        center: Some(true),
        bold: Some(true),
        color: Some([255, 247, 235]),
        ..Default::default()
    }
}

#[test]
fn native_lettering_preview_matches_ink_and_each_apply_is_one_edit() {
    let (mut arena, picture) = page();
    let mut history = UndoStack::new();
    let before = picture::layers(&arena, picture);
    let patch = line("MIRA");
    let (preview, edit) = prepare(&arena, picture, None, Request::Preview(patch)).unwrap();
    assert!(edit.is_none());
    assert!(preview.layer.is_none());
    assert!(preview.measure.bounds.is_some());
    assert_eq!(preview.measure.missing, 0);
    assert_eq!(picture::layers(&arena, picture), before);
    let (report, edit) = prepare(&arena, picture, None, Request::Apply(patch)).unwrap();
    let id = report.layer.unwrap();
    history.apply(&mut arena, edit.unwrap()).unwrap();
    let entity = arena.get_by_id(id).unwrap();
    assert_eq!(entity.class(), lettering::TEXT);
    assert_eq!(lettering::area_of(entity), preview.measure.bounds);
    assert_eq!(entity.name(), "MIRA");
    assert!(
        doc::raster(&arena, id)
            .unwrap()
            .bytes()
            .unwrap()
            .as_chunks::<4>()
            .0
            .iter()
            .any(|px| px[3] != 0)
    );
    let old = Lettering::of(entity).unwrap();
    let patch = Patch {
        text: Some("Track 2"),
        tracking: Some(0.1),
        leading: Some(1.2),
        italic: Some(true),
        ..Default::default()
    };
    let (report, edit) = prepare(&arena, picture, Some(id), Request::Apply(patch)).unwrap();
    assert_eq!(report.layer, Some(id));
    assert_eq!(report.at, old.at);
    assert_eq!(report.color, old.rgb);
    assert!(report.center && report.style.bold && report.style.italic);
    history.apply(&mut arena, edit.unwrap()).unwrap();
    assert_eq!(history.depth(), 2);
    assert_eq!(arena.get_by_id(id).unwrap().name(), "MIRA");
    let (same, no_edit) = prepare(&arena, picture, Some(id), Request::Apply(patch)).unwrap();
    assert!(!same.would_change && no_edit.is_none());
    history.undo(&mut arena).unwrap();
    assert_eq!(Lettering::of(arena.get_by_id(id).unwrap()).unwrap(), old);
    history.undo(&mut arena).unwrap();
    assert_eq!(picture::layers(&arena, picture), before);
    history.redo(&mut arena).unwrap();
    assert_eq!(Lettering::of(arena.get_by_id(id).unwrap()).unwrap(), old);
}

#[test]
fn rich_words_move_with_their_ranges_but_cannot_silently_lose_them() {
    let (mut arena, picture) = page();
    let mut words = Lettering::new([24., 56.], [16, 32, 64]);
    words.content = "A bold word".into();
    words.size = 18.;
    words.marks.add(Mark::new(2..6, mark_kind::BOLD, true));
    words.set_ruby(7..11, "read");
    let source = text_layer(&words, 320, 160).unwrap();
    let id = source.id();
    SpawnEntity::new(source)
        .with_relation(Relation::new(picture, CHILD, id))
        .apply(&mut arena)
        .unwrap();
    let change = |text| {
        Request::Apply(Patch {
            text: Some(text),
            ..Default::default()
        })
    };
    for text in ["A blue word", "A bold term", "A single line"] {
        assert!(prepare(&arena, picture, Some(id), change(text)).is_err());
    }
    assert_eq!(Lettering::of(arena.get_by_id(id).unwrap()), Some(words));
    let (info, edit) = prepare(&arena, picture, Some(id), change("Some bold word")).unwrap();
    assert_eq!((info.marks, info.readings), (1, 1));
    edit.unwrap().apply(&mut arena).unwrap();
    let source = Lettering::of(arena.get_by_id(id).unwrap()).unwrap();
    assert_eq!(source.marks.marks()[0].range, 5..9);
    assert_eq!(source.ruby[0].range, 10..14);
    assert_eq!(source.ruby[0].text, "read");
    doc::set(id, "text.future.layout", true)
        .apply(&mut arena)
        .unwrap();
    let (info, _) = prepare(&arena, picture, Some(id), Request::Inspect).unwrap();
    assert!(info.blocked.is_some());
    assert_eq!(info.text, source.content);
    assert!(prepare(&arena, picture, Some(id), change("Code bold word")).is_err());
}

#[test]
fn native_lettering_protects_locked_folders_and_unrenderable_changes() {
    let (mut arena, picture) = page();
    let (info, edit) = prepare(&arena, picture, None, Request::Apply(line("Exit"))).unwrap();
    let id = info.layer.unwrap();
    edit.unwrap().apply(&mut arena).unwrap();
    let (mut group, folder) = doc::new_folder(&arena, picture, Some(id), true);
    group.apply(&mut arena).unwrap();
    doc::set(folder, picture::LOCKED, true)
        .apply(&mut arena)
        .unwrap();
    assert!(prepare(&arena, picture, Some(id), Request::Apply(line("Locked"))).is_err());
    let (read, _) = prepare(&arena, picture, Some(id), Request::Inspect).unwrap();
    assert_eq!(read.text, "Exit");
    assert!(read.blocked.is_some());
    let outside = Patch {
        x: Some(900.),
        ..line("Far away")
    };
    let (proof, _) = prepare(&arena, picture, None, Request::Preview(outside)).unwrap();
    assert!(proof.blocked.is_some());
    assert!(proof.measure.bounds.is_some());
    for patch in [
        outside,
        Patch {
            x: Some(f32::NAN),
            ..line("A")
        },
        Patch {
            font: Some("NoSuchFaceForThisDrawing112233"),
            ..line("B")
        },
        line("  "),
    ] {
        assert!(prepare(&arena, picture, None, Request::Apply(patch)).is_err());
    }
}
