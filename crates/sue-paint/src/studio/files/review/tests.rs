use super::*;
use crate::canvas::with_test_layers;
use crate::studio::files::comic::Sheet;
use sue_io::brushes::{ImportedBrush, sut::MaterialStatus};
use sue_wm::{AppletContext, Shell, ShellRequest, SueApplet, Theme, WmConfig};

// Dispatch routine notices through the real shell with the shipped settings.
// Results must remain discoverable after the requests are consumed.
fn dispatch_quietly(cx: &mut AppletContext<'_>) {
    let schema = &cx.world.rice;
    let mut shell = Shell::new(
        WmConfig::from_rice(schema).unwrap(),
        Theme::from_rice(schema),
        sue_rice::HardwareProfile::Balanced,
        60,
        sue_platform::FormFactor::Desktop,
    );
    let mut sent = 0;
    for request in cx.requests.drain(..) {
        match request {
            ShellRequest::Notify(text) => {
                sent += 1;
                shell.notify(text, false);
            }
            ShellRequest::Fail(message) => panic!("Import failed: {message}"),
            ShellRequest::FailWith { .. } => panic!("Import failed"),
            _ => {}
        }
    }
    assert!(sent > 0);
    assert_eq!(shell.notices(), 0);
}

#[test]
fn import_review_names_only_affected_brushes_without_a_toast_or_automatic_dialog() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    with_test_layers(Vec::new(), |paint, cx, _| {
        let picture = paint.picture().unwrap();
        let brush = |name: &str, missing, thumbnail| ImportedBrush {
            name: name.into(),
            preset: Some(sue_brush::presets::find("sue.pen.g_pen").unwrap()),
            status: MaterialStatus { missing, thumbnail },
            ..Default::default()
        };
        let cursor = cx.history.cursor();
        paint.add_imported_brushes(cx, "Plain.sut", vec![brush("Good", false, false)]);
        let clean = paint.last_brush_import().unwrap().clone();
        assert_eq!(
            (
                clean.added,
                clean.skipped,
                clean.preview,
                clean.missing,
                clean.temporary
            ),
            (1, 0, 0, 0, 0)
        );
        assert_eq!(clean.file, "Plain.sut");
        assert_eq!(clean.picked, "Good");
        assert!(!paint.files.has_brush_report());
        assert!(!paint.files.import_attention(&cx.world.arena, picture));
        paint.add_imported_brushes(
            cx,
            "Pencils.sut",
            vec![
                brush("Good", false, false),
                brush("Paper grain", true, false),
                brush("Frayed edge", false, true),
                ImportedBrush {
                    name: "Empty preset".to_owned(),
                    ..Default::default()
                },
            ],
        );
        let mixed = paint.last_brush_import().unwrap();
        assert_ne!(mixed.serial, clean.serial);
        assert_eq!(mixed.file, "Pencils.sut");
        assert_eq!(
            (mixed.added, mixed.skipped, mixed.preview, mixed.missing),
            (3, 1, 1, 1)
        );
        assert_eq!(mixed.picked, "Frayed edge");
        assert_eq!(mixed.tool, paint.toolbox.tool().id());
        dispatch_quietly(cx);
        assert!(!paint.files.dialog_open());
        assert!(paint.files.import_attention(&cx.world.arena, picture));
        assert!(paint.files.has_brush_report());
        paint.run("file.import_report", cx);
        assert!(paint.files.dialog_open());
        assert!(!paint.files.import_attention(&cx.world.arena, picture));
        let text = Sheet::new(None, &paint.files.review).unwrap().text();
        for expected in [
            "Pencils.sut",
            "Paper grain",
            "Frayed edge",
            "Empty preset",
            "missing",
            "previews",
            "could not be added",
        ] {
            assert!(text.contains(expected), "{text}");
        }
        assert!(!text.contains("Good") && !text.contains("Plain.sut"));
        paint.files.close();
        assert!(!paint.files.dialog_open());
        paint.docs.clear();
        assert!(paint.picture().is_none());
        paint.run("file.import_report", cx);
        assert!(paint.files.dialog_open());
        assert_eq!(Sheet::new(None, &paint.files.review).unwrap().text(), text);
        assert_eq!(cx.history.cursor(), cursor);
    });
}

#[test]
fn import_review_placed_clip_reports_omitted_parts_only_on_the_destination() {
    use sue_io::clip::{
        ClipBitmap, ClipComp, ClipCompState, ClipDocument, ClipLayer, ClipLayerPath,
    };
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let mut source = ClipDocument::new(16, 16, 72.);
    source.root.children = vec![ClipLayer::raster(
        "Ink",
        0,
        0,
        ClipBitmap::color(16, 16, &[20, 30, 40, 255].repeat(256)),
    )];
    source.comps = vec![ClipComp {
        name: "Original".to_owned(),
        states: vec![ClipCompState {
            layer: ClipLayerPath(vec![0]),
            visible: true,
            opacity: 1.,
            composite: 0,
        }],
    }];
    let bytes = sue_io::clip::write(&source).unwrap();
    with_test_layers(Vec::new(), |paint, cx, _| {
        let target = paint.picture().unwrap();
        paint
            .open_bytes(cx, std::path::Path::new("Lighting.clip"), &bytes, true)
            .unwrap();
        dispatch_quietly(cx);
        let arena = &cx.world.arena;
        assert_eq!(paint.picture(), Some(target));
        assert!(!paint.files.dialog_open());
        assert!(paint.files.import_attention(arena, target));
        assert!(Sheet::new(None, &paint.files.review).is_none());
        let other = Entity::empty("Other", sue_model::class::IMAGE);
        assert!(Sheet::new(Some(&other), &paint.files.review).is_none());
        paint.files.review.read(Some(other.id()));
        assert!(paint.files.import_attention(arena, target));
        let page = arena.get_by_id(target).unwrap();
        let sheet = Sheet::new(Some(page), &paint.files.review).unwrap();
        let summary = sheet.text();
        assert!(
            summary.contains("Lighting.clip") && summary.contains("layer comps"),
            "{summary}"
        );
        assert!(!sheet.can_filter());
        paint.files.review.read(Some(target));
        assert!(!paint.files.import_attention(arena, target));
        assert_eq!(
            Sheet::new(Some(page), &paint.files.review).unwrap().text(),
            summary
        );
        paint.files.reset_import_review();
        assert!(Sheet::new(Some(page), &paint.files.review).is_none());
        // A pointer drop intentionally places the file as one composite.
        // Keep the advice about preserving layers in the same report.
        let landing = crate::studio::files::Landing::Flat(egui::pos2(20., 20.));
        paint
            .open_bytes_at(
                cx,
                std::path::Path::new("Composite.clip"),
                &bytes,
                true,
                Some(landing),
            )
            .unwrap();
        dispatch_quietly(cx);
        let arena = &cx.world.arena;
        assert!(paint.files.import_attention(arena, target));
        let sheet = Sheet::new(arena.get_by_id(target).ok(), &paint.files.review).unwrap();
        let advice = sheet.text();
        assert!(
            advice.contains("Composite.clip") && advice.contains("Import Image as Separate Layers"),
            "{advice}"
        );
        assert!(!advice.contains("Lighting.clip"));
    });
}

#[test]
fn import_review_saved_page_details_and_palette_notes_share_one_copy() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let row = |name: &str, kind: &str, status: &str, approx: bool| {
        Value::List(vec![name.into(), kind.into(), status.into(), approx.into()])
    };
    let page = Entity::empty("Front", sue_model::class::IMAGE)
        .with_property(
            "sue.paint.clip_import",
            Value::List(vec![
                row("Clean", "layer", "ok", false),
                row("Lettering", "pixels", "ok", false),
                row("Glow", "layer", "ok", true),
                row("Line", "vector", "kept", false),
                Value::Int(1),
            ]),
        )
        .with_property("clip.source_timing_conflict", true);
    let mut files = Files::default();
    let mut brushes = Brushes::default();
    brushes.added("Session pencil", MaterialStatus::default(), false);
    files
        .review
        .brushes("Charcoal.sut", brushes, 1, "pencil", "Session pencil");
    assert_eq!(
        files.review.last_brush_import.as_ref().unwrap().temporary,
        1
    );
    let original = Sheet::new(Some(&page), &files.review).unwrap();
    assert!(original.can_filter());
    let text = original.text();
    assert!(text.contains("Items to check 5"), "{text}");
    for expected in [
        "Front",
        "Clean",
        "Lettering",
        "Glow",
        "Line",
        "Session pencil",
        "Charcoal.sut",
        "could not be saved",
        "different cel timing",
    ] {
        assert!(text.contains(expected), "{text}");
    }
    assert_eq!(text.matches("Lettering").count(), 1);
    files.reset_import_review();
    assert!(files.has_brush_report());
    assert!(page_issue(&page));
    let plain = Entity::empty("Layered", sue_model::class::IMAGE).with_property(
        "sue.paint.clip_import",
        Value::List(vec![row("Clean", "layer", "ok", false)]),
    );
    assert!(!page_issue(&plain));
    assert!(!page_issue(&Entity::empty(
        "Plain",
        sue_model::class::IMAGE
    )));
}

#[test]
fn import_review_ignored_profile_survives_page_metadata_and_psd_detail_rows() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let mut photo = Entity::empty("Ocean", sue_model::class::IMAGE);
    sue_io::PhotoInfo {
        icc_ignored: true,
        ..Default::default()
    }
    .attach(&mut photo);
    let psd = sue_io::psd::Psd {
        width: 1,
        height: 1,
        layers: Vec::new(),
        merged: vec![0; 4],
        ..sue_io::psd::Psd::default()
    };
    let source = photoshop::Source {
        document: &psd,
        dpi: 72.,
        features: sue_io::psd::PsdFeatures {
            profile_ignored: true,
            ..Default::default()
        },
        rounded: false,
    };
    let image = Entity::empty("Book", sue_model::class::IMAGE)
        .with_property("sue.paint.psd_import", source.report());
    for original in [&photo, &image] {
        assert!(page_issue(original));
        let review = Sheet::new(Some(original), &Review::default())
            .unwrap()
            .text();
        assert!(review.contains("embedded color profile"), "{review}");
    }
}

#[test]
fn import_review_recent_issues_are_bounded_and_new_imports_rearm_the_indicator() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let mut files = Files::default();
    let arena = Arena::new();
    let target = EntityId::new();
    files.review.placed(target, "normal.png", false, false);
    assert!(files.review.recent.is_empty());
    files.review.placed(target, "old.png", false, true);
    files.review.read(Some(target));
    assert!(!files.import_attention(&arena, target));
    for i in 0..MAX_IMPORTS {
        files
            .review
            .placed(target, &format!("{i}.png"), false, true);
    }
    assert!(files.import_attention(&arena, target));
    assert_eq!(files.review.recent.len(), MAX_IMPORTS);
    assert!(
        files
            .review
            .recent
            .iter()
            .all(|entry| entry.file != "old.png")
    );
    let mut brushes = Brushes::default();
    for _ in 0..NAMED + 3 {
        brushes.skipped(&"髪".repeat(4096));
    }
    assert_eq!(brushes.skipped.names.len(), NAMED);
    assert!(brushes.text().contains("3 more"));
    assert!(brushes.text().chars().count() < 1100);
}
