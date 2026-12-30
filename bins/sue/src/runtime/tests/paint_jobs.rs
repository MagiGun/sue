//! Exports that run in the background: the window keeps drawing and
//! taking strokes while they run, they export the document as it was when
//! they began, Cancel leaves no file, and what they write is what an
//! export made at once writes. Also CTV-7, Export Timelapse with its
//! preview and its aspect ratio.

use super::paint_anim::{line_on_canvas, walk};
use super::*;
use std::path::Path;

/// Hands Sue Paint the file a save dialog for `purpose` would pick, and
/// leaves the export it starts running.
fn pick(paint: &mut PaintDriver, purpose: &str, path: &Path) {
    let applet = AppletId::new(sue_paint::ID).unwrap();
    paint.runtime.request(
        ShellRequest::Picked {
            pick: FilePick::save(Some(applet), purpose, "Export", "x"),
            path: path.to_path_buf(),
        },
        &mut NoTextures,
        paint.now,
    );
    paint.settle(2);
}

/// Runs `command`, exporting image sequences at 30 fps so cancellation
/// also covers repeated pictures, and picks `path` for it.
fn start_export(paint: &mut PaintDriver, command: &str, purpose: &str, path: &Path) {
    // The cels' dialog is no movie: it has OK and no queue.
    let cels = command == "file.export.cels";
    ask(
        paint,
        command,
        purpose,
        path,
        if cels { "OK" } else { "Export" },
    );
}

/// Runs `command`, presses `button` in its dialog and picks `path`.
fn ask(paint: &mut PaintDriver, command: &str, purpose: &str, path: &Path, button: &str) {
    paint.command(command);
    paint.settle(3);
    if purpose == "anim-sequence" {
        super::paint_anim::fill(paint, "Frame rate", "30");
    }
    paint.click_text(button);
    pick(paint, purpose, path);
}

/// [`start_export`] made at once, the window waiting: the synchronous
/// export the background one is compared with.
pub(super) fn export_now(paint: &mut PaintDriver, command: &str, purpose: &str, path: &Path) {
    sue_paint::export_at_once(true);
    start_export(paint, command, purpose, path);
    sue_paint::export_at_once(false);
    paint.settle(4);
}

/// One frame, the transfers read as the desktop's timer reads them; what
/// it drew.
fn frame(paint: &mut PaintDriver) -> Vec<(String, egui::Rect)> {
    paint.runtime.transfers.poll();
    paint.step(Vec::new())
}

/// The files in `dir` (not in its folders), by name.
fn names_in(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .map(|entries| {
            entries
                .filter_map(Result::ok)
                .map(|entry| entry.file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    names
}

fn export_notices(paint: &mut PaintDriver, on: bool) {
    paint
        .runtime
        .engine
        .world
        .rice
        .set("display.show_notifications", sue_rice::RiceValue::Bool(on))
        .unwrap();
    paint.settle(3);
    assert_eq!(paint.runtime.shell.config().show_notifications, on);
}

#[test]
fn sue_paint_keeps_drawing_while_an_export_runs_and_exports_what_was_there() {
    let mut paint = PaintDriver::new("paint-jobs-live");
    // This case also tests the optional completion notice and its reveal action.
    export_notices(&mut paint, true);
    walk(&mut paint);
    let root = paint.root.clone();
    // What the animation is now, made at once.
    let now = root.join("Now.gif");
    export_now(&mut paint, "file.export.gif", "anim-gif", &now);
    let reference = std::fs::read(&now).expect("the export made at once");
    // The same export in the background, held before it reads anything
    // of its snapshot, so whatever is drawn meanwhile is drawn before it
    // renders a frame.
    let gif = root.join("Walk.gif");
    sue_paint::hold_export_starts(&gif, true);
    start_export(&mut paint, "file.export.gif", "anim-gif", &gif);
    // The window draws every frame meanwhile, and each shows the
    // export's notice with its progress and Cancel.
    for _ in 0..30 {
        let texts = frame(&mut paint);
        assert!(
            texts.iter().any(|(text, _)| text == "Exporting Walk.gif"),
            "{texts:?}"
        );
        assert!(texts.iter().any(|(text, _)| text == "Cancel"));
    }
    assert!(!gif.exists(), "nothing written while it runs");
    let transfer = paint
        .runtime
        .transfers
        .list()
        .iter()
        .find(|transfer| transfer.path.as_deref() == Some(gif.as_path()))
        .map(|transfer| transfer.id)
        .expect("in the transfers list");
    assert!(
        paint.runtime.shell.working_notice_rects(transfer).is_some(),
        "its notice"
    );
    // The canvas takes a stroke while it runs: the document changes.
    let before = paint.runtime.engine.world.arena.revision();
    line_on_canvas(&mut paint, 0.0);
    assert_ne!(
        paint.runtime.engine.world.arena.revision(),
        before,
        "the stroke went in"
    );
    sue_paint::hold_export_starts(&gif, false);
    paint.finish_exports();
    // It exported the document as it was when it began, not the stroke
    // drawn meanwhile.
    assert_eq!(std::fs::read(&gif).unwrap(), reference);
    assert!(
        paint
            .texts
            .iter()
            .any(|(text, _)| text.starts_with("Saved Walk.gif")),
        "{:?}",
        paint.texts
    );
    assert!(paint.rect_of("Show in Folder").is_some());
    assert!(paint.runtime.shell.working_notice_rects(transfer).is_none());
    // Listed once, done.
    let listed: Vec<_> = paint
        .runtime
        .transfers
        .list()
        .iter()
        .filter(|transfer| transfer.path.as_deref() == Some(gif.as_path()))
        .collect();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].state, sue_wm::TransferState::Done);
    // The stroke is in the animation: an export started now has it, so
    // the equal file above is the snapshot at work, not a stroke the
    // export could not have seen anyway.
    let after = root.join("After.gif");
    export_now(&mut paint, "file.export.gif", "anim-gif", &after);
    assert_ne!(
        std::fs::read(&after).unwrap(),
        reference,
        "the stroke shows"
    );
}

#[test]
fn sue_paint_cancelling_an_export_leaves_no_file() {
    let mut paint = PaintDriver::new("paint-jobs-cancel");
    walk(&mut paint);
    // Keep the export destination separate from writes to the test profile
    // when switching completion notices during this test.
    let root = paint.root.join("exports");
    std::fs::create_dir(&root).unwrap();
    let before = names_in(&root);
    sue_paint::hold_exports_to(&root, true);
    let mp4 = sue_platform::movie::mp4_available();
    let movie = root.join(if mp4 { "Walk.mp4" } else { "Walk.avi" });
    for (command, purpose, path) in [
        ("file.export.movie", "anim-movie", movie),
        (
            "file.export.sequence",
            "anim-sequence",
            root.join("Walk.png"),
        ),
        ("file.export.cels", "anim-cels", root.join("Cels.png")),
    ] {
        // A working export always offers Cancel. Completion notices are optional.
        let show = purpose == "anim-sequence";
        export_notices(&mut paint, show);
        start_export(&mut paint, command, purpose, &path);
        frame(&mut paint);
        assert!(
            paint.rect_of("Cancel").is_some(),
            "{command}: {:?}",
            paint.texts
        );
        paint.click_text("Cancel");
        paint.finish_exports();
        assert!(
            paint
                .runtime
                .shell
                .message()
                .is_some_and(|(message, error)| !error && message.contains("nothing was written")),
            "{command}: {:?}",
            paint.runtime.shell.message()
        );
        assert_eq!(
            paint
                .texts
                .iter()
                .any(|(text, _)| text.contains("nothing was written")),
            show,
            "{command}: {:?}",
            paint.texts
        );
        // No file, no temporary file and no folder of cels.
        assert_eq!(names_in(&root), before, "{command}");
        let last = &paint.runtime.transfers.list()[0];
        assert_eq!(last.state, sue_wm::TransferState::Cancelled, "{command}");
    }
    sue_paint::hold_exports_to(&root, false);
    // The same exports let run write their files.
    start_export(
        &mut paint,
        "file.export.sequence",
        "anim-sequence",
        &root.join("Walk.png"),
    );
    paint.finish_exports();
    let pngs = names_in(&root)
        .into_iter()
        .filter(|name| name.starts_with("Walk-") && name.ends_with(".png"))
        .collect::<Vec<_>>();
    assert_eq!(pngs.len(), 30);
    assert_eq!(pngs[0], "Walk-0001.png");
    assert_eq!(pngs[29], "Walk-0030.png");
    assert!(
        !names_in(&root)
            .iter()
            .any(|name| name.ends_with(".sue-part")),
        "no temporary name left"
    );
}

/// The frames of the movie at `path`, decoded by FFmpeg to plain RGB, or
/// `None` where no FFmpeg runs (`SUE_FFMPEG` names one, else the one on
/// the path).
fn decoded(path: &Path) -> Option<Vec<u8>> {
    let ffmpeg = std::env::var("SUE_FFMPEG").unwrap_or_else(|_| "ffmpeg".to_owned());
    let output = std::process::Command::new(ffmpeg)
        .args(["-v", "error", "-i"])
        .arg(path)
        .args(["-f", "rawvideo", "-pix_fmt", "rgb24", "-"])
        .output()
        .ok()?;
    assert!(
        output.status.success(),
        "FFmpeg reads {}: {}",
        path.display(),
        String::from_utf8_lossy(&output.stderr)
    );
    Some(output.stdout)
}

#[test]
fn sue_paint_a_movie_made_in_the_background_equals_one_made_at_once() {
    let mut paint = PaintDriver::new("paint-jobs-same");
    walk(&mut paint);
    let root = paint.root.clone();
    let mp4 = sue_platform::movie::mp4_available();
    let extension = if mp4 { "mp4" } else { "avi" };
    let at_once = root.join(format!("Now.{extension}"));
    export_now(&mut paint, "file.export.movie", "anim-movie", &at_once);
    let background = root.join(format!("Later.{extension}"));
    start_export(&mut paint, "file.export.movie", "anim-movie", &background);
    paint.finish_exports();
    let (a, b) = (
        std::fs::read(&at_once).expect("made at once"),
        std::fs::read(&background).expect("made in the background"),
    );
    if !mp4 {
        // Sue's own AVI writer: the very same bytes.
        assert_eq!(a, b);
        return;
    }
    assert_eq!(&b[4..8], b"ftyp");
    match (decoded(&at_once), decoded(&background)) {
        (Some(a), Some(b)) => {
            assert!(!a.is_empty(), "frames decoded");
            assert_eq!(a.len(), b.len(), "as many frames");
            assert!(a == b, "every frame the same");
            eprintln!(
                "FFmpeg decoded {} bytes of frames from each movie: equal",
                a.len()
            );
        }
        _ => eprintln!("no FFmpeg here: the movies were not decoded and compared"),
    }
}

#[test]
fn sue_paint_export_timelapse_previews_the_video_and_takes_its_shape() {
    // CTV-7: a preview that plays, the aspect ratio, and the progress of
    // the export in its notice.
    let mut paint = PaintDriver::new("paint-jobs-timelapse");
    paint.command("file.timelapse.record");
    paint.settle(3);
    for dy in [-40.0, 0.0, 40.0] {
        line_on_canvas(&mut paint, dy);
        paint.settle(20);
    }
    paint.command("file.timelapse.export");
    let start = Instant::now();
    // The preview's frames are read in the background.
    while !paint.texts.iter().any(|(text, _)| text.contains(" px, ")) {
        assert!(
            start.elapsed() < Duration::from_secs(60),
            "{:?}",
            paint.texts
        );
        paint.step(Vec::new());
    }
    assert!(paint.rect_of("Aspect ratio").is_some());
    assert!(paint.rect_of("Same as the canvas").is_some());
    // It plays at once: the time moves on.
    let time = |paint: &PaintDriver| {
        paint
            .texts
            .iter()
            .find(|(text, _)| text.contains(" of "))
            .map(|(text, _)| text.clone())
            .unwrap_or_default()
    };
    let first = time(&paint);
    for _ in 0..90 {
        paint.step(Vec::new());
    }
    assert!(!first.is_empty(), "{:?}", paint.texts);
    assert_ne!(time(&paint), first, "it plays");
    // A square video: the size says so.
    paint.click_text("Same as the canvas");
    paint.click_text("1:1 (square)");
    assert!(
        paint
            .texts
            .iter()
            .any(|(text, _)| text.starts_with("1,080 by 1,080 px")),
        "{:?}",
        paint.texts
    );
    paint.click_text("OK");
    paint.settle(2);
    let root = paint.root.clone();
    std::fs::create_dir_all(&root).unwrap();
    let mp4 = sue_platform::movie::mp4_available();
    let path = root.join(if mp4 { "Drawing.mp4" } else { "Drawing.avi" });
    pick(&mut paint, "timelapse", &path);
    paint.finish_exports();
    let bytes = std::fs::read(&path).expect("the timelapse is written");
    if mp4 {
        assert_eq!(&bytes[4..8], b"ftyp");
        if let Some(frames) = decoded(&path) {
            // Square, 1080 a side, three bytes a pixel.
            assert_eq!(frames.len() % (1080 * 1080 * 3), 0);
        }
    } else {
        assert_eq!(&bytes[..4], b"RIFF");
    }
}

#[test]
fn sue_paint_quitting_while_an_export_runs_asks_and_stopping_writes_nothing() {
    let mut paint = PaintDriver::new("paint-jobs-quit");
    walk(&mut paint);
    let root = paint.root.clone();
    let gif = root.join("Walk.gif");
    sue_paint::hold_exports_to(&gif, true);
    start_export(&mut paint, "file.export.gif", "anim-gif", &gif);
    frame(&mut paint);
    let ask = |paint: &mut PaintDriver| {
        paint.runtime.shell.begin_quit();
        paint.settle(3);
        // The work not saved is asked about first.
        paint.click_text("Do Not Save");
        paint.settle(3);
        assert!(
            paint
                .texts
                .iter()
                .any(|(text, _)| text.starts_with("Walk.gif is still being exported")),
            "{:?}",
            paint.texts
        );
    };
    // Keep Exporting: Sue stays open and the export goes on.
    ask(&mut paint);
    paint.click_text("Keep Exporting");
    paint.settle(3);
    assert!(!paint.runtime.shell.quitting());
    assert!(!paint.runtime.wants_exit());
    assert!(paint.runtime.transfers.running() > 0, "it goes on");
    // Stop and Quit: the export stops, nothing is written, Sue quits.
    ask(&mut paint);
    paint.click_text("Stop and Quit");
    paint.settle(3);
    assert!(paint.runtime.wants_exit(), "{:?}", paint.texts);
    while paint.runtime.transfers.poll() {
        std::thread::yield_now();
    }
    sue_paint::hold_exports_to(&gif, false);
    let last = paint
        .runtime
        .transfers
        .list()
        .iter()
        .find(|transfer| transfer.path.as_deref() == Some(gif.as_path()))
        .map(|transfer| transfer.state.clone());
    assert_eq!(last, Some(sue_wm::TransferState::Cancelled));
    assert!(!gif.exists(), "nothing written");
}

#[test]
fn sue_paint_a_book_export_is_cancellable_and_reads_its_starting_artwork() {
    let mut paint = PaintDriver::new("paint-book-transfer");
    let root = paint.root.clone();
    std::fs::create_dir_all(&root).unwrap();
    let before = root.join("before.pdf");
    sue_paint::export_at_once(true);
    pick(&mut paint, "book-pdf", &before);
    sue_paint::export_at_once(false);
    let expected = std::fs::read(&before).unwrap();
    let background = root.join("background.pdf");
    sue_paint::hold_export_starts(&background, true);
    pick(&mut paint, "book-pdf", &background);
    frame(&mut paint);
    assert!(!background.exists());
    paint.command("select.all");
    paint.command("edit.fill");
    paint.command("select.none");
    paint.settle(3);
    sue_paint::hold_export_starts(&background, false);
    paint.finish_exports();
    assert!(std::fs::read(&background).unwrap() == expected);
    let after = root.join("after.pdf");
    pick(&mut paint, "book-pdf", &after);
    paint.finish_exports();
    assert!(std::fs::read(&after).unwrap() != expected);
    for (purpose, file) in [("book-pdf", "book.pdf"), ("book-epub", "book.epub")] {
        let path = root.join(file);
        std::fs::write(&path, b"old book").unwrap();
        sue_paint::hold_exports_to(&path, true);
        pick(&mut paint, purpose, &path);
        frame(&mut paint);
        paint.click_text("Cancel");
        paint.finish_exports();
        sue_paint::hold_exports_to(&path, false);
        assert_eq!(std::fs::read(&path).unwrap(), b"old book");
        assert!(names_in(&root).iter().all(|name| !name.ends_with(".tmp")));
    }
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn file_menu_exports_numbered_transparent_cels_as_tga() {
    let mut paint = PaintDriver::new("paint-menu-export-cels");
    walk(&mut paint);
    paint.settle(4);
    let root = paint.root.join("cel-pictures");
    std::fs::create_dir_all(&root).unwrap();
    for cancel in [true, false] {
        paint.click_text("File");
        let title = paint.rect_of("File").unwrap();
        let row = paint.scroll_menu_to(title, "Export Animation").unwrap();
        paint.step(vec![egui::Event::PointerMoved(row.center())]);
        paint.settle(30);
        paint.click_text("Export Animation Cels...");
        assert!(
            paint.rect_of("Export Animation Cels").is_some(),
            "{:?}",
            paint.texts
        );
        if cancel {
            paint.click_text("Cancel");
            assert!(paint.runtime.pending_pick().is_none());
            assert!(names_in(&root).is_empty());
        }
    }
    paint.click_text("Cel name");
    paint.click_text("Animation folder name + number");
    paint.click_text("PNG picture (.png)");
    paint.click_text("TGA picture (.tga)");
    paint.click_text("OK");
    let pick = paint
        .runtime
        .pending_pick()
        .expect("choose the destination folder");
    assert_eq!(pick.purpose, "anim-cels");
    assert!(pick.folders);
    assert!(paint.runtime.answer_pick(&root, &mut NoTextures, paint.now));
    paint.finish_exports();
    let folders = names_in(&root);
    assert_eq!(folders.len(), 1, "{:?}", paint.texts);
    let folder = &folders[0];
    let dir = root.join(folder);
    let names = names_in(&dir);
    assert_eq!(
        names,
        [format!("{folder}-0001.tga"), format!("{folder}-0002.tga")]
    );
    for file in names {
        let bytes = std::fs::read(dir.join(file)).unwrap();
        let image = sue_io::decode_picture(&bytes, Some(sue_io::PictureFormat::Tga)).unwrap();
        let mut pixels = image.bytes().unwrap().as_chunks::<4>().0.iter();
        assert!(
            pixels.clone().any(|pixel| pixel[3] == 0),
            "transparent background"
        );
        assert!(pixels.any(|pixel| pixel[3] != 0), "the cel drawing");
    }
}

/// Draws frames until one is as `done` wants it.
fn wait_until(paint: &mut PaintDriver, what: &str, done: impl Fn(&PaintDriver) -> bool) {
    let start = Instant::now();
    while !done(paint) {
        assert!(
            start.elapsed() < Duration::from_secs(120),
            "{what}: {:?}",
            paint.texts
        );
        frame(paint);
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// Whether the last frame drew `text`.
fn shows(paint: &PaintDriver, text: &str) -> bool {
    paint.rect_of(text).is_some()
}

#[test]
fn add_to_queue_makes_what_was_there_while_the_artist_draws_on() {
    let (runtime, root) = runtime("paint-queue");
    let mut paint = PaintDriver::with(runtime.remembering(true), root.clone());
    walk(&mut paint);
    let now = root.join("Now.gif");
    export_now(&mut paint, "file.export.gif", "anim-gif", &now);
    let (gif, second) = (root.join("Walk.gif"), root.join("Second.gif"));
    let add = |paint: &mut PaintDriver, path: &Path| {
        ask(paint, "file.export.gif", "anim-gif", path, "Add to Queue");
    };
    sue_paint::hold_export_starts(&gif, true);
    add(&mut paint, &gif);
    // The window opens by itself on the first one.
    wait_until(&mut paint, "it runs", |paint| shows(paint, "0%"));
    for text in ["Render Queue", "Walk.gif", "Animated GIF", "Start", "Stop"] {
        assert!(shows(&paint, text), "{text}: {:?}", paint.texts);
    }
    // It wakes Sue now and then for the progress, not for every frame.
    paint.settle(40);
    let raw = next_frame_input(&paint.ctx, Vec::new());
    let output = paint.ctx.run_ui(raw, |ui| {
        paint.runtime.ui(ui, &mut NoTextures, paint.now);
    });
    let next = output
        .viewport_output
        .values()
        .map(|seen| seen.repaint_delay);
    let next = next.min().unwrap();
    output.drop_without_applying_deltas();
    let causes = paint.ctx.repaint_causes();
    assert!(next > Duration::from_millis(50), "{next:?}: {causes:?}");
    line_on_canvas(&mut paint, 0.0);
    add(&mut paint, &second);
    wait_until(&mut paint, "the second waits", |paint| {
        shows(paint, "Waiting")
    });
    // Stop lets go of the one that runs, Start takes it up again.
    paint.click_text("Stop");
    wait_until(&mut paint, "it stops", |paint| !shows(paint, "0%"));
    assert!(!gif.exists() && !second.exists());
    sue_paint::hold_export_starts(&gif, false);
    paint.settle(30);
    assert!(!gif.exists(), "it waits for Start");
    paint.click_text("Start");
    wait_until(&mut paint, "both are made", |_| second.exists());
    wait_until(&mut paint, "it says so", |paint| shows(paint, "Done"));
    let reference = std::fs::read(&now).unwrap();
    assert_eq!(std::fs::read(&gif).unwrap(), reference);
    assert_ne!(std::fs::read(&second).unwrap(), reference, "with the line");
    paint.command("file.export.queue");
    paint.settle(3);
    assert!(shows(&paint, "Render Queue"), "File, Export Animation");
}

/// Five seconds at 24 fps on fours: 30 drawings, three files.
#[test]
fn a_queue_of_a_longer_cut_makes_every_file_whole() {
    let (runtime, root) = runtime("paint-queue-long");
    let mut paint = PaintDriver::with(runtime.remembering(true), root.clone());
    paint.command("anim.timeline.new");
    paint.settle(3);
    super::paint_anim::fill(&mut paint, "Timeline name", "Cut 12");
    super::paint_anim::fill(&mut paint, "Playback time", "120");
    paint.step(vec![key(egui::Key::Enter, egui::Modifiers::NONE)]);
    paint.settle(4);
    paint.command("anim.layer.folder");
    for drawing in 0..30 {
        if drawing > 0 {
            for _ in 0..4 {
                paint.command("anim.next");
            }
        }
        paint.command("anim.cel.new");
        paint.settle(1);
        line_on_canvas(&mut paint, drawing as f32 * 6.0 - 90.0);
    }
    let out = root.join("exports");
    std::fs::create_dir(&out).unwrap();
    let mp4 = sue_platform::movie::mp4_available();
    let movie = out.join(if mp4 { "Cut.mp4" } else { "Cut.avi" });
    let gif = out.join("Cut.gif");
    for (command, purpose, path) in [
        ("file.export.movie", "anim-movie", &movie),
        (
            "file.export.sequence",
            "anim-sequence",
            &out.join("Cut.png"),
        ),
        ("file.export.gif", "anim-gif", &gif),
    ] {
        ask(&mut paint, command, purpose, path, "Add to Queue");
    }
    // They are made one after the other, in the order they came.
    wait_until(&mut paint, "all three are made", |paint| {
        paint
            .texts
            .iter()
            .filter(|(text, _)| text == "Done")
            .count()
            == 3
    });
    let pictures = names_in(&out)
        .into_iter()
        .filter(|name| name.ends_with(".png"))
        .count();
    assert_eq!(pictures, 150, "five seconds at 30 fps");
    let whole = std::fs::read(&gif).unwrap();
    assert!(whole.starts_with(b"GIF89a") && whole.ends_with(b";"));
    if let Some(frames) = decoded(&movie) {
        let one = frames.len() / 120;
        assert_eq!(frames.len() % 120, 0, "120 frames");
        assert_ne!(frames[..one], frames[one * 119..], "it moves");
    }
    assert!(
        names_in(&out).iter().all(|name| name.starts_with("Cut")),
        "nothing unfinished stays: {:?}",
        names_in(&out)
    );
}
