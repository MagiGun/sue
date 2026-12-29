//! What File, Save writes in Sue Paint: the Sue project by default; the
//! `.clip` a canvas came from only once the person said so; a flat
//! picture back in its format, with a word first when layers would be
//! merged. Save never writes a file the person did not choose.

use super::*;

fn paint() -> AppletId {
    AppletId::new(sue_paint::ID).unwrap()
}

/// Opens `path` with Sue Paint's own Open.
fn open(driver: &mut PaintDriver, path: &std::path::Path) {
    driver.runtime.request(
        ShellRequest::Picked {
            pick: FilePick::open(Some(paint()), "open", "Open"),
            path: path.to_path_buf(),
        },
        &mut NoTextures,
        driver.now,
    );
    driver.settle(20);
}

/// The canvas Sue Paint has in front.
fn canvas(driver: &PaintDriver) -> sue_core::EntityId {
    driver
        .runtime
        .applets
        .get(&paint())
        .and_then(|applet| applet.focus())
        .expect("a canvas is open")
}

/// The window title Sue Paint asks for.
fn title(driver: &PaintDriver) -> String {
    driver
        .runtime
        .applets
        .get(&paint())
        .and_then(|applet| applet.window_title(&driver.runtime.engine.world.arena))
        .unwrap_or_default()
}

/// Ctrl+S, and the frames after.
fn save(driver: &mut PaintDriver) {
    driver.step(vec![key(egui::Key::S, egui::Modifiers::COMMAND)]);
    driver.settle(6);
}

/// A `.clip` of `width` by `height` with one layer, made by Sue's writer
/// (as any file made elsewhere is read).
fn a_clip(width: u32, height: u32) -> Vec<u8> {
    let mut doc = sue_io::clip::ClipDocument::new(width, height, 300.0);
    doc.root.children.push(sue_io::clip::ClipLayer::raster(
        "Ink",
        4,
        4,
        sue_io::clip::ClipBitmap::color(8, 8, &[9_u8, 9, 9, 255].repeat(64)),
    ));
    sue_io::clip::write(&doc).unwrap()
}

/// The layers of the canvas in front.
fn layer_count(driver: &PaintDriver) -> usize {
    sue_model::picture::layers(&driver.runtime.engine.world.arena, canvas(driver)).len()
}

#[test]
fn a_new_canvas_saves_as_a_sue_project() {
    let mut driver = PaintDriver::new("save-new");
    assert_eq!(driver.runtime.pending_pick(), None);
    save(&mut driver);
    let asked = driver.runtime.pending_pick().expect("Save asks where");
    assert_eq!(asked.purpose, "save-project");
    assert!(
        asked.types.iter().all(|kind| kind.extensions == ["sue"]),
        "a Sue project, not a .clip: {:?}",
        asked.types
    );
    assert_eq!(
        driver
            .runtime
            .engine
            .world
            .rice
            .get_str("sue_paint.save_format"),
        Some("sue")
    );
}

#[test]
fn save_on_a_canvas_from_a_clip_asks_once_and_then_exports_back() {
    let mut driver = PaintDriver::new("save-clip");
    std::fs::create_dir_all(&driver.root).unwrap();
    let path = driver.root.join("Elsewhere.clip");
    let original = a_clip(64, 48);
    std::fs::write(&path, &original).unwrap();
    open(&mut driver, &path);
    assert!(
        title(&driver).starts_with("Elsewhere.clip"),
        "the title names the file: {}",
        title(&driver)
    );
    // The first Save writes nothing and asks.
    save(&mut driver);
    assert_eq!(
        std::fs::read(&path).unwrap(),
        original,
        "nothing written yet"
    );
    assert!(driver.rect_of("Export to the .clip").is_some(), "Save asks");
    assert!(driver.rect_of("Keep in a Sue Project").is_some());
    // Cancel: still nothing written, and the next Save asks again.
    driver.click_text("Cancel");
    assert!(driver.rect_of("Export to the .clip").is_none());
    assert_eq!(std::fs::read(&path).unwrap(), original);
    save(&mut driver);
    assert!(
        driver.rect_of("Export to the .clip").is_some(),
        "asked again"
    );
    driver.click_text("Export to the .clip");
    let written = sue_io::clip::read(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(written.sue, None, "no hidden Sue project");
    assert_eq!(written.layers()[0].name, "Ink");
    // Answered: the next Save exports without a word.
    std::fs::remove_file(&path).unwrap();
    save(&mut driver);
    assert!(
        driver.rect_of("Export to the .clip").is_none(),
        "asks only once"
    );
    assert!(path.exists(), "Save exported back");
}

#[test]
fn clip_save_compares_the_file_opened_even_before_the_first_confirmation() {
    for confirm_first in [false, true] {
        let name = if confirm_first {
            "clip-swap-during"
        } else {
            "clip-swap-before"
        };
        let mut driver = save_driver(name);
        let path = driver.root.join("Scene.clip");
        let first = a_clip(160, 160);
        let other = a_clip(161, 160);
        std::fs::write(&path, &first).unwrap();
        open(&mut driver, &path);
        save_stroke(&mut driver, 1.0);
        let dirty = dirty_pictures(&driver);
        assert!(!dirty.is_empty());
        if confirm_first {
            save(&mut driver);
        }
        std::fs::write(&path, &other).unwrap();
        if !confirm_first {
            save(&mut driver);
        }
        driver.click_text("Export to the .clip");
        driver.settle(8);
        assert_eq!(
            std::fs::read(&path).unwrap(),
            other,
            "preserve another artist's work"
        );
        assert_eq!(dirty_pictures(&driver), dirty);
        save(&mut driver);
        assert!(driver.rect_of("Export to the .clip").is_some());
    }
}

#[test]
fn clip_save_advances_the_approved_version_only_after_a_successful_save() {
    let mut driver = save_driver("clip-save-version");
    let path = driver.root.join("Scene.clip");
    let first = a_clip(160, 160);
    std::fs::write(&path, &first).unwrap();
    open(&mut driver, &path);
    save_stroke(&mut driver, -14.0);
    save(&mut driver);
    driver.click_text("Export to the .clip");
    driver.settle(8);
    let second = std::fs::read(&path).unwrap();
    assert_ne!(second, first);
    save_stroke(&mut driver, 14.0);
    save(&mut driver);
    assert!(driver.rect_of("Export to the .clip").is_none());
    let third = std::fs::read(&path).unwrap();
    assert_ne!(third, second, "our own second save should succeed");
    save_stroke(&mut driver, 0.0);
    let dirty = dirty_pictures(&driver);
    assert!(!dirty.is_empty());
    std::fs::write(&path, &second).unwrap();
    for _ in 0..2 {
        save(&mut driver);
        assert_eq!(
            std::fs::read(&path).unwrap(),
            second,
            "do not adopt another writer's version"
        );
        assert_eq!(dirty_pictures(&driver), dirty);
    }
}

#[test]
fn keeping_a_clip_canvas_in_a_project_asks_where_beside_it() {
    let mut driver = PaintDriver::new("save-clip-keep");
    std::fs::create_dir_all(&driver.root).unwrap();
    let path = driver.root.join("Comic page.clip");
    let original = a_clip(32, 32);
    std::fs::write(&path, &original).unwrap();
    open(&mut driver, &path);
    save(&mut driver);
    driver.click_text("Keep in a Sue Project");
    let asked = driver.runtime.pending_pick().expect("asks where").clone();
    assert_eq!(asked.purpose, "save-project");
    assert_eq!(asked.save_as.as_deref(), Some("Comic page.sue"));
    assert_eq!(asked.start.as_deref(), Some(driver.root.as_path()));
    assert_eq!(
        std::fs::read(&path).unwrap(),
        original,
        "the .clip is left alone"
    );
    // Saved where the person said: the project, from then on.
    let project = driver.root.join("Comic page.sue");
    driver.runtime.request(
        ShellRequest::Picked {
            pick: asked,
            path: project.clone(),
        },
        &mut NoTextures,
        driver.now,
    );
    driver.settle(4);
    assert!(sue_core::SueFile::from_bytes(&std::fs::read(&project).unwrap()).is_ok());
    assert!(!title(&driver).starts_with("Comic page.clip"));
    save(&mut driver);
    assert!(driver.rect_of("Export to the .clip").is_none());
    assert_eq!(std::fs::read(&path).unwrap(), original);
    // Export Back to the Same .clip still writes it, in one step; the
    // canvas was not changed, so the file comes back byte for byte.
    std::fs::remove_file(&path).unwrap();
    driver.command("file.export.clip_back");
    driver.settle(4);
    assert_eq!(
        std::fs::read(&path).unwrap(),
        original,
        "exported back as it was"
    );
}

#[test]
fn a_canvas_from_a_png_saves_back_and_warns_before_merging_layers() {
    let mut driver = PaintDriver::new("save-png");
    std::fs::create_dir_all(&driver.root).unwrap();
    let path = driver.root.join("Sketch.png");
    let pixels = [200_u8, 10, 10, 255].repeat(16 * 12);
    let tile =
        sue_core::RasterTile2D::from_bytes(16, 12, sue_core::PixelFormat::Rgba8, pixels).unwrap();
    std::fs::write(&path, sue_io::encode_png(&tile).unwrap()).unwrap();
    open(&mut driver, &path);
    assert!(
        title(&driver).starts_with("Sketch.png"),
        "{}",
        title(&driver)
    );
    // One layer: Save writes the PNG back, no question.
    std::fs::remove_file(&path).unwrap();
    save(&mut driver);
    assert!(driver.rect_of("Save as PNG").is_none(), "no question");
    let saved = sue_io::decode_png(&std::fs::read(&path).unwrap())
        .unwrap()
        .tile;
    assert_eq!([saved.width(), saved.height()], [16, 12]);
    assert_eq!(&saved.bytes().unwrap()[..4], &[200, 10, 10, 255]);
    // A second layer: Save says it merges them, and asks.
    driver.command("layer.new");
    driver.settle(4);
    assert_eq!(layer_count(&driver), 2);
    let before = std::fs::read(&path).unwrap();
    save(&mut driver);
    assert!(
        driver.rect_of("Save as PNG").is_some(),
        "the layers warning"
    );
    assert_eq!(std::fs::read(&path).unwrap(), before, "nothing written yet");
    driver.click_text("Save as PNG");
    assert!(sue_io::decode_png(&std::fs::read(&path).unwrap()).is_ok());
    assert_eq!(layer_count(&driver), 2, "the canvas keeps its layers");
    // Once said, Save writes it as it is.
    std::fs::remove_file(&path).unwrap();
    save(&mut driver);
    assert!(driver.rect_of("Save as PNG").is_none());
    assert!(path.exists());
}

#[test]
fn a_photo_and_a_masked_single_layer_both_get_a_save_review() {
    let tile = sue_core::RasterTile2D::from_bytes(
        40,
        32,
        sue_core::PixelFormat::Rgba8,
        [128, 64, 32, 255].repeat(40 * 32),
    )
    .unwrap();
    for (tag, name, bytes, accept) in [
        (
            "save-photo",
            "Photo.jpg",
            sue_io::encode_jpeg(&tile, 90).unwrap(),
            "Save as JPG",
        ),
        (
            "save-masked",
            "Masked.png",
            sue_io::encode_png(&tile).unwrap(),
            "Save as PNG",
        ),
    ] {
        let mut driver = PaintDriver::new(tag);
        std::fs::create_dir_all(&driver.root).unwrap();
        let path = driver.root.join(name);
        std::fs::write(&path, &bytes).unwrap();
        open(&mut driver, &path);
        if name.ends_with("png") {
            driver.command("layer.mask.outside");
            driver.settle(5);
        }
        save(&mut driver);
        assert!(
            driver.rect_of(accept).is_some(),
            "{accept} should require confirmation"
        );
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        driver.click_text("Cancel");
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
    }
}

/// An imported file with a new, Sue-only correction. Clip Studio Paint
/// cannot show it even though Sue can read it back from the file.
fn risky_clip(tag: &str) -> (PaintDriver, PathBuf, Vec<u8>) {
    let mut driver = PaintDriver::new(tag);
    std::fs::create_dir_all(&driver.root).unwrap();
    let path = driver.root.join("Page.clip");
    let original = a_clip(64, 48);
    std::fs::write(&path, &original).unwrap();
    open(&mut driver, &path);
    driver.command("layer.correction.invert");
    driver.settle(6);
    assert_eq!(layer_count(&driver), 2);
    (driver, path, original)
}

fn review_first_save(driver: &mut PaintDriver) {
    save(driver);
    driver.click_text("Export to the .clip");
    assert!(driver.rect_of("Review .clip export").is_some());
    assert!(
        driver
            .rect_of("Empty in Clip Studio Paint, editable in Sue")
            .is_some()
    );
}

fn save_as_clip(driver: &mut PaintDriver, path: &std::path::Path) {
    driver.runtime.request(
        ShellRequest::Picked {
            pick: FilePick::save(Some(paint()), "save-as", "Save As", "Page.clip"),
            path: path.to_path_buf(),
        },
        &mut NoTextures,
        driver.now,
    );
    driver.settle(6);
}

#[test]
fn clip_review_cancel_escape_enter_and_copy_leave_the_original_and_save_choice_alone() {
    let (mut driver, path, original) = risky_clip("clip-review-cancel");
    review_first_save(&mut driver);
    driver.click_text("Cancel");
    for keycode in [egui::Key::Escape, egui::Key::Enter] {
        review_first_save(&mut driver);
        driver.step(vec![key(keycode, egui::Modifiers::NONE)]);
        driver.settle(5);
        assert!(driver.rect_of("Review .clip export").is_none());
        assert_eq!(std::fs::read(&path).unwrap(), original);
    }
    let other = driver.root.join("Page (2).clip");
    std::fs::write(&other, b"keep me").unwrap();
    review_first_save(&mut driver);
    driver.click_text("Write a copy");
    let copy = driver.root.join("Page (3).clip");
    let copied = sue_io::clip::read(&std::fs::read(&copy).unwrap()).unwrap();
    assert_eq!(copied.layers().len(), 2);
    assert_eq!(std::fs::read(&other).unwrap(), b"keep me");
    assert_eq!(std::fs::read(&path).unwrap(), original);
    assert!(title(&driver).starts_with("Page.clip"));
    review_first_save(&mut driver);
    driver.click_text("Replace .clip");
    let written = std::fs::read(&path).unwrap();
    assert_ne!(written, original);
    assert_eq!(sue_io::clip::read(&written).unwrap().layers().len(), 2);
    // The destination choice now sticks. A later lossy conversion still asks.
    save(&mut driver);
    assert!(driver.rect_of("Export to the .clip").is_none());
    assert!(driver.rect_of("Replace .clip").is_some());
    driver.click_text("Cancel");
    assert_eq!(std::fs::read(&path).unwrap(), written);
}

#[test]
fn clip_review_rechecks_the_canvas_and_file_and_never_clobbers_a_new_copy() {
    let (mut driver, path, original) = risky_clip("clip-review-conflict");
    driver.command("file.export.clip_back");
    driver.settle(4);
    assert!(driver.rect_of("Replace .clip").is_some());
    assert_eq!(std::fs::read(&path).unwrap(), original);
    // A change from another view invalidates a pending export.
    let picture = canvas(&driver);
    driver
        .runtime
        .engine
        .world
        .arena
        .get_by_id_mut(picture)
        .unwrap();
    driver.settle(4);
    assert!(driver.rect_of("Replace .clip").is_none());
    assert_eq!(std::fs::read(&path).unwrap(), original);

    driver.command("file.export.clip_back");
    driver.settle(4);
    let copy = driver.root.join("Page (2).clip");
    std::fs::write(&copy, b"someone else's copy").unwrap();
    driver.click_text("Write a copy");
    assert_eq!(std::fs::read(&copy).unwrap(), b"someone else's copy");
    assert_eq!(std::fs::read(&path).unwrap(), original);

    driver.command("file.export.clip_back");
    driver.settle(4);
    std::fs::write(&path, b"newer file").unwrap();
    driver.click_text("Replace .clip");
    assert_eq!(std::fs::read(&path).unwrap(), b"newer file");
}

#[test]
fn clip_review_save_as_changes_the_target_only_on_success() {
    let (mut driver, path, original) = risky_clip("clip-review-save-as");
    let elsewhere = driver.root.join("Elsewhere.clip");
    save_as_clip(&mut driver, &elsewhere);
    assert!(!elsewhere.exists());
    assert!(driver.rect_of("Write .clip").is_some());
    driver.click_text("Cancel");
    assert!(title(&driver).starts_with("Page.clip"));
    review_first_save(&mut driver);
    driver.click_text("Cancel");

    save_as_clip(&mut driver, &elsewhere);
    std::fs::write(&elsewhere, b"occupied").unwrap();
    driver.click_text("Write .clip");
    assert_eq!(std::fs::read(&elsewhere).unwrap(), b"occupied");
    assert!(title(&driver).starts_with("Page.clip"));
    save_as_clip(&mut driver, &elsewhere);
    driver.click_text("Replace .clip");
    assert!(title(&driver).starts_with("Elsewhere.clip"));
    assert_eq!(std::fs::read(&path).unwrap(), original);
    assert!(sue_io::clip::read(&std::fs::read(&elsewhere).unwrap()).is_ok());
}

#[test]
fn clip_review_duplicate_uses_the_picked_path_and_keeps_the_save_target() {
    let (mut driver, path, original) = risky_clip("clip-review-duplicate");
    // A headless export still requires an answer for a lossy conversion.
    driver.command("file.duplicate.clip");
    driver.settle(4);
    assert!(driver.rect_of("Review .clip export").is_some());
    driver.click_text("Cancel");
    assert_eq!(std::fs::read(&path).unwrap(), original);
    // Ask for the desktop picker while the headless runtime still handles it.
    driver.runtime.shell.set_interactive(true);
    driver.command("file.duplicate.clip");
    driver.runtime.shell.set_interactive(false);
    driver.settle(3);
    let picked = driver.root.join("My duplicate.clip");
    assert!(
        driver
            .runtime
            .answer_pick(&picked, &mut NoTextures, driver.now)
    );
    driver.settle(4);
    assert!(!picked.exists());
    driver.click_text("Write .clip");
    assert!(sue_io::clip::read(&std::fs::read(&picked).unwrap()).is_ok());
    assert_eq!(std::fs::read(&path).unwrap(), original);
    review_first_save(&mut driver);
    driver.click_text("Cancel");
}

#[test]
fn clip_review_failed_lossless_save_as_preserves_the_original_target() {
    let mut driver = PaintDriver::new("clip-review-failure");
    let blocked = driver.root.join("Directory.clip");
    std::fs::create_dir_all(&blocked).unwrap();
    let path = driver.root.join("Original.clip");
    let original = a_clip(32, 32);
    std::fs::write(&path, &original).unwrap();
    open(&mut driver, &path);
    save_as_clip(&mut driver, &blocked);
    assert!(blocked.is_dir());
    assert!(title(&driver).starts_with("Original.clip"));
    save(&mut driver);
    assert!(driver.rect_of("Export to the .clip").is_some());
    driver.click_text("Cancel");
    assert_eq!(std::fs::read(&path).unwrap(), original);
}

fn save_driver(tag: &str) -> PaintDriver {
    let (runtime, root) = runtime(tag);
    last_canvas(&root, 160, 160);
    PaintDriver::with(runtime, root)
}

fn save_stroke(driver: &mut PaintDriver, offset: f32) {
    let start = paint_middle(&driver.runtime) + vec2(-28.0, offset);
    driver.drag(
        start,
        start + vec2(52.0, 17.0),
        egui::PointerButton::Primary,
    );
    driver.settle(8);
}

fn dirty_pictures(driver: &PaintDriver) -> Vec<String> {
    driver
        .runtime
        .applets
        .get(&paint())
        .unwrap()
        .unsaved(&driver.runtime.engine.world.arena)
        .into_iter()
        .map(|(key, _)| key)
        .collect()
}

#[test]
fn brush_undo_returns_to_a_clean_blank_and_redo_restores_the_quit_prompt() {
    let mut driver = save_driver("brush-undo-blank");
    let blank = driver.runtime.engine.history.cursor();
    let dirty = [canvas(&driver).to_string()];
    assert!(dirty_pictures(&driver).is_empty());
    save_stroke(&mut driver, -12.0);
    assert_eq!(dirty_pictures(&driver), dirty);
    let first = driver.runtime.engine.history.cursor();
    assert_ne!(blank, first);
    driver.command("edit.undo");
    driver.settle(8);
    assert_eq!(driver.runtime.engine.history.cursor(), blank);
    assert!(dirty_pictures(&driver).is_empty());
    driver.command("edit.redo");
    driver.settle(8);
    assert_eq!(driver.runtime.engine.history.cursor(), first);
    assert_eq!(dirty_pictures(&driver), dirty);
}

#[test]
fn brush_undo_to_saved_picture_is_clean_on_either_side_of_the_save() {
    let mut driver = save_driver("brush-undo-saved");
    save_stroke(&mut driver, -18.0);
    let path = driver.root.join("pencil.sue");
    driver.runtime.save_project_to(&path).unwrap();
    let saved = driver.runtime.engine.history.cursor();
    let dirty = [canvas(&driver).to_string()];
    assert!(dirty_pictures(&driver).is_empty());
    save_stroke(&mut driver, 18.0);
    for (command, clean) in [
        ("edit.undo", true),
        ("edit.undo", false),
        ("edit.redo", true),
        ("edit.redo", false),
    ] {
        driver.command(command);
        driver.settle(8);
        assert_eq!(driver.runtime.engine.history.cursor() == saved, clean);
        if clean {
            assert!(dirty_pictures(&driver).is_empty());
        } else {
            assert_eq!(dirty_pictures(&driver), dirty);
        }
    }
}

#[test]
fn shared_project_keeps_both_artists_work_after_conflicting_saves() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let mut ours = save_driver("shared-project-painter");
    let path = ours.root.join("comic.SUE");
    ours.runtime.save_project_to(&path).unwrap();
    let before = std::fs::read(&path).unwrap();
    let (mut other, other_root) = runtime("shared-project-colors");
    other.open_project(&path, &before).unwrap();

    // The other artist saves while our worker is waiting.
    save_stroke(&mut ours, -12.0);
    let dirty = [canvas(&ours).to_string()];
    let cursor = ours.runtime.engine.history.cursor();
    let (go, gate) = std::sync::mpsc::channel();
    ours.runtime.save_gate = Some(gate);
    ours.runtime.start_save(&path);
    super::save::paint(&mut other, 8, 128);
    other.save_project_to(&path).unwrap();
    let theirs = std::fs::read(&path).unwrap();
    assert_ne!(theirs, before);
    go.send(()).unwrap();
    ours.runtime.wait_jobs();
    assert_eq!(std::fs::read(&path).unwrap(), theirs);
    assert_eq!(ours.runtime.engine.history.cursor(), cursor);
    assert_eq!(dirty_pictures(&ours), dirty);
    let (message, error) = ours.runtime.shell.message().unwrap();
    assert!(
        error && message.contains(&tr!("project-save-conflict")),
        "{message}"
    );

    // Ordinary Save cannot discard the conflict on a retry. Follow
    // the error notice's Save As action and keep a separate project.
    save(&mut ours);
    assert_eq!(std::fs::read(&path).unwrap(), theirs);
    assert!(
        ours.runtime
            .transfers
            .list()
            .iter()
            .any(|item| matches!(item.state, sue_wm::TransferState::Failed(_)))
    );
    assert_eq!(dirty_pictures(&ours), dirty);
    let copy = ours.root.join("my-ink.sue");
    ours.runtime.request(
        ShellRequest::Command("file.save_as".into()),
        &mut NoTextures,
        ours.now,
    );
    assert!(ours.runtime.answer_pick(&copy, &mut NoTextures, ours.now));
    assert_eq!(ours.runtime.project(), Some(copy.as_path()));
    assert_eq!(std::fs::read(&path).unwrap(), theirs);
    assert!(dirty_pictures(&ours).is_empty());
    let _ = std::fs::remove_dir_all(other_root);
}

#[test]
fn project_save_cancelled_picker_and_disk_failure_leave_the_stroke_dirty() {
    let mut driver = save_driver("project-save-cancel");
    save_stroke(&mut driver, -25.0);
    let dirty = [canvas(&driver).to_string()];
    assert_eq!(dirty_pictures(&driver), dirty);
    save(&mut driver);
    let pick = driver.runtime.pending_pick.take().unwrap();
    driver.runtime.answered(pick, Picking::Cancelled);
    assert_eq!(dirty_pictures(&driver), dirty);
    let path = driver.root.join("sketch.sue");
    save(&mut driver);
    driver.runtime.fail_save_after = Some(10);
    assert!(
        driver
            .runtime
            .answer_pick(&path, &mut NoTextures, driver.now)
    );
    assert!(!path.exists());
    assert_eq!(driver.runtime.project(), None);
    assert_eq!(dirty_pictures(&driver), dirty);
    driver.runtime.fail_save_after = None;
    save(&mut driver);
    assert!(
        driver
            .runtime
            .answer_pick(&path, &mut NoTextures, driver.now)
    );
    assert_eq!(driver.runtime.project(), Some(path.as_path()));
    assert!(dirty_pictures(&driver).is_empty());
    let saved = driver.runtime.engine.history.cursor();
    save_stroke(&mut driver, 20.0);
    driver.runtime.fail_save_after = Some(20);
    save(&mut driver);
    assert_eq!(dirty_pictures(&driver), dirty);
    driver.command("file.revert");
    driver.settle(6);
    assert_eq!(
        driver.runtime.engine.history.cursor(),
        saved,
        "back to the last successful write"
    );
    assert!(dirty_pictures(&driver).is_empty());
}

#[test]
fn project_save_uses_the_parked_cursor_and_keeps_edits_during_the_write_dirty() {
    let mut driver = save_driver("project-save-tabs");
    save_stroke(&mut driver, -22.0);
    let first = canvas(&driver);
    let first_at = driver.runtime.engine.history.cursor();
    driver.step(vec![key(egui::Key::N, egui::Modifiers::COMMAND)]);
    driver.step(vec![key(egui::Key::Enter, egui::Modifiers::NONE)]);
    driver.settle(14);
    let second = canvas(&driver);
    assert_ne!(first, second);
    driver.command("layer.new");
    driver.settle(5);
    save_stroke(&mut driver, 8.0);
    let second_at = driver.runtime.engine.history.cursor();
    assert_ne!(first_at, second_at);
    let project = driver.root.join("two.sue");
    let (go, gate) = std::sync::mpsc::channel();
    driver.runtime.save_gate = Some(gate);
    driver.runtime.start_save(&project);
    assert_eq!(dirty_pictures(&driver).len(), 2);
    driver.command("window.next_tab");
    driver.settle(6);
    assert_eq!(canvas(&driver), first);
    save_stroke(&mut driver, 24.0);
    go.send(()).unwrap();
    driver.runtime.wait_jobs();
    assert_eq!(dirty_pictures(&driver), [first.to_string()]);
    driver.command("file.revert");
    driver.settle(6);
    assert_eq!(driver.runtime.engine.history.cursor(), first_at);
    assert!(dirty_pictures(&driver).is_empty());
    driver.command("window.next_tab");
    driver.settle(6);
    assert_eq!(canvas(&driver), second);
    save_stroke(&mut driver, -23.0);
    driver.command("file.revert");
    driver.settle(6);
    assert_eq!(driver.runtime.engine.history.cursor(), second_at);
    assert!(dirty_pictures(&driver).is_empty());
}

#[test]
fn project_save_cancelled_transfer_preserves_the_old_file_target_and_revert_mark() {
    let mut driver = save_driver("project-save-stop");
    save_stroke(&mut driver, -20.0);
    let original = driver.root.join("original.sue");
    driver.runtime.save_project_to(&original).unwrap();
    let at = driver.runtime.engine.history.cursor();
    save_stroke(&mut driver, 18.0);
    let alternate = driver.root.join("alternate.sue");
    std::fs::write(&alternate, b"existing file").unwrap();
    let (go, gate) = std::sync::mpsc::channel();
    driver.runtime.save_gate = Some(gate);
    driver.runtime.start_save(&alternate);
    let transfer = driver.runtime.saving.as_ref().unwrap().0.transfer;
    driver.runtime.transfers.cancel(transfer);
    // A worker cancelled before it started has already dropped the gate.
    let _ = go.send(());
    driver.runtime.wait_jobs();
    assert_eq!(std::fs::read(&alternate).unwrap(), b"existing file");
    assert_eq!(driver.runtime.project(), Some(original.as_path()));
    assert_eq!(dirty_pictures(&driver), [canvas(&driver).to_string()]);
    driver.command("file.revert");
    driver.settle(5);
    assert_eq!(driver.runtime.engine.history.cursor(), at);
}

#[test]
fn project_save_adopts_a_clip_only_after_the_project_write_succeeds() {
    let mut driver = save_driver("project-save-clip");
    let clip = driver.root.join("Imported.clip");
    let bytes = a_clip(32, 32);
    std::fs::write(&clip, &bytes).unwrap();
    open(&mut driver, &clip);
    let path = driver.root.join("New project.sue");
    save(&mut driver);
    driver.click_text("Keep in a Sue Project");
    let pick = driver.runtime.pending_pick.take().unwrap();
    driver.runtime.answered(pick, Picking::Cancelled);
    assert!(title(&driver).starts_with("Imported.clip"));
    save(&mut driver);
    driver.click_text("Keep in a Sue Project");
    driver.runtime.fail_save_after = Some(1);
    assert!(
        driver
            .runtime
            .answer_pick(&path, &mut NoTextures, driver.now)
    );
    assert!(title(&driver).starts_with("Imported.clip"));
    assert!(!path.exists());
    driver.runtime.fail_save_after = None;
    driver.runtime.request(
        ShellRequest::Picked {
            pick: FilePick::save(Some(paint()), "save-as", "Save As", "New project.sue"),
            path: path.clone(),
        },
        &mut NoTextures,
        driver.now,
    );
    assert!(title(&driver).starts_with("New project.sue"));
    assert_eq!(driver.runtime.project(), Some(path.as_path()));
    save(&mut driver);
    assert!(driver.rect_of("Export to the .clip").is_none());
    assert_eq!(std::fs::read(&clip).unwrap(), bytes);
}

#[test]
fn project_save_clear_history_rebases_only_the_state_that_became_root() {
    let mut driver = save_driver("project-save-clear");
    save_stroke(&mut driver, -22.0);
    let path = driver.root.join("canvas.sue");
    driver.runtime.save_project_to(&path).unwrap();
    driver.command("edit.clear_history");
    save_stroke(&mut driver, 19.0);
    driver.command("file.revert");
    driver.settle(6);
    assert_eq!(
        driver.runtime.engine.history.cursor(),
        sue_core::NodeId::ROOT
    );
    assert!(dirty_pictures(&driver).is_empty());
    // A different root must invalidate a still-pending mark, even if
    // the replacement history later allocates the same numeric node.
    save_stroke(&mut driver, -8.0);
    let (go, gate) = std::sync::mpsc::channel();
    driver.runtime.save_gate = Some(gate);
    driver.runtime.start_save(&path);
    save_stroke(&mut driver, 7.0);
    driver.command("edit.clear_history");
    for offset in [-31.0, 0.0, 25.0] {
        save_stroke(&mut driver, offset);
    }
    let at = driver.runtime.engine.history.cursor();
    go.send(()).unwrap();
    driver.runtime.wait_jobs();
    driver.command("file.revert");
    assert_eq!(driver.runtime.engine.history.cursor(), at);
    assert_eq!(dirty_pictures(&driver), [canvas(&driver).to_string()]);
}

#[test]
fn project_save_marks_all_views_of_one_picture_once() {
    let mut driver = save_driver("project-save-views");
    save_stroke(&mut driver, 12.0);
    let picture = canvas(&driver);
    driver.command("window.new");
    driver.settle(6);
    assert_eq!(canvas(&driver), picture);
    assert_eq!(dirty_pictures(&driver), [picture.to_string()]);
    let path = driver.root.join("views.sue");
    driver.runtime.save_project_to(&path).unwrap();
    assert!(dirty_pictures(&driver).is_empty());
    assert!(!title(&driver).contains('*'));
}

#[test]
fn close_waits_for_a_successful_save_of_the_edited_picture() {
    let mut driver = save_driver("confirm-close");
    save_stroke(&mut driver, -25.0);
    let id = canvas(&driver);
    driver.command("file.close");
    driver.settle(4);
    assert_eq!(canvas(&driver), id);
    driver.click_text("Save");
    driver.settle(3);
    let pick = driver.runtime.pending_pick.take().unwrap();
    driver.runtime.answered(pick, Picking::Cancelled);
    driver.settle(4);
    assert_eq!(dirty_pictures(&driver), [id.to_string()]);
    driver.click_text("Cancel");
    driver.settle(4);
    assert_eq!(canvas(&driver), id);
    driver.command("file.close");
    driver.settle(4);
    driver.click_text("Save");
    driver.settle(4);
    let path = driver.root.join("sketch.sue");
    assert!(
        driver
            .runtime
            .answer_pick(&path, &mut NoTextures, driver.now)
    );
    driver.settle(6);
    assert!(path.exists());
    assert!(
        driver
            .runtime
            .applets
            .get(&paint())
            .unwrap()
            .focus()
            .is_none()
    );
}
