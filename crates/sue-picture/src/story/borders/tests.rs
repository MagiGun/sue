use super::*;
use crate::{doc::NewPicture, story};
use sue_core::{Arena, SueFile, UndoStack};

#[test]
fn zero_bleed_and_offsets_match_the_panel_tutorial() {
    let mut settings = BorderSettings {
        bleed_mm: 0.0,
        inner: Some(InnerBorder {
            size: [2800.0, 1800.0],
            offset: [0.0; 2],
        }),
        ..Default::default()
    };
    let before = settings.borders([3000, 2000], 600.0);
    assert_eq!(before.trim, [0.0, 0.0, 3000.0, 2000.0]);
    assert_eq!(before.inner, [100.0, 100.0, 2900.0, 1900.0]);
    // Keep the top at 100 and leave 200 below the panels for lettering.
    settings.inner = Some(InnerBorder {
        size: [2800.0, 1700.0],
        offset: [0.0, -50.0],
    });
    let after = settings.borders([3000, 2000], 600.0);
    assert_eq!(after.inner, [100.0, 100.0, 2900.0, 1800.0]);
}

#[test]
fn a_smaller_trim_keeps_the_custom_border_inside_the_page() {
    let settings = BorderSettings {
        bleed_mm: 1.0,
        inner: Some(InnerBorder {
            size: [280.0, 120.0],
            offset: [10.0, -40.0],
        }),
        ..Default::default()
    };
    let guides = settings.borders([240, 160], 254.0);
    assert_eq!(guides.trim, [10.0, 10.0, 230.0, 150.0]);
    assert_eq!(guides.inner, [10.0, 10.0, 230.0, 130.0]);
}

#[test]
fn standalone_art_has_no_automatic_print_guides() {
    let spec = NewPicture {
        width: 300,
        height: 200,
        ..NewPicture::default()
    };
    let (create, picture) = crate::doc::create(&spec).unwrap();
    let mut arena = Arena::new();
    let mut history: UndoStack<Arena> = UndoStack::new();
    history.apply(&mut arena, create).unwrap();
    assert_eq!(story::borders(&arena, picture), None);
    let settings = BorderSettings {
        bleed_mm: 0.0,
        inner: Some(InnerBorder {
            size: [260.0, 180.0],
            offset: [-10.0, 0.0],
        }),
        ..Default::default()
    };
    history
        .apply(
            &mut arena,
            settings.write(Edit::new("Show guides"), picture),
        )
        .unwrap();
    assert_eq!(
        story::borders(&arena, picture).unwrap().inner,
        [10.0, 10.0, 270.0, 190.0]
    );
    history.undo(&mut arena).unwrap();
    assert_eq!(story::borders(&arena, picture), None);
}

#[test]
fn a_page_border_round_trips_and_undo_restores_the_original_uniform_inset() {
    let spec = NewPicture {
        width: 300,
        height: 200,
        dpi: 254.0,
        ..NewPicture::default()
    };
    let mut arena = Arena::new();
    let mut history: UndoStack<Arena> = UndoStack::new();
    let (create, book, pages) = story::create(&spec, 2, "Borders", false).unwrap();
    history.apply(&mut arena, create).unwrap();
    let page = pages[0];
    let original = story::borders(&arena, page).unwrap();
    let custom = BorderSettings {
        bleed_mm: 0.0,
        inner: Some(InnerBorder {
            size: [260.0, 170.0],
            offset: [5.0, -5.0],
        }),
        ..Default::default()
    };
    history
        .apply(&mut arena, custom.write(Edit::new("Border"), page))
        .unwrap();
    let changed = story::borders(&arena, page).unwrap();
    assert_eq!(changed.inner, [25.0, 10.0, 285.0, 180.0]);
    assert_eq!(story::borders(&arena, pages[1]), Some(original));

    let mut saved = SueFile::new();
    saved.set_arena(&arena);
    let loaded = SueFile::from_bytes(&saved.to_bytes())
        .unwrap()
        .arena(&sue_model::registry())
        .unwrap();
    assert_eq!(BorderSettings::of(loaded.get_by_id(page).unwrap()), custom);
    assert_eq!(story::borders(&loaded, page), Some(changed));
    assert_eq!(story::borders(&loaded, pages[1]), Some(original));

    history.undo(&mut arena).unwrap();
    assert_eq!(story::borders(&arena, page), Some(original));
    assert!(
        BorderSettings::of(arena.get_by_id(page).unwrap())
            .inner
            .is_none()
    );
    history.redo(&mut arena).unwrap();
    assert_eq!(story::borders(&arena, page), Some(changed));

    let uniform = story::page_settings(&arena, book, [300, 200], 254.0, 0.0, 2.0).unwrap();
    history.apply(&mut arena, uniform).unwrap();
    assert_eq!(
        story::borders(&arena, page).unwrap().inner,
        [20.0, 20.0, 280.0, 180.0]
    );
    history.undo(&mut arena).unwrap();
    assert_eq!(story::borders(&arena, page), Some(changed));
}
