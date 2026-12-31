//! Sue Paint 0.0.85: comic pages on their way out. Export All Pages asks
//! which pages, as what and how spreads and layer comps go to files. The
//! files stay in `SUE_TEST_COMICS_OUT` when it is set, for another
//! program to read.

use std::path::{Path, PathBuf};

use sue_core::EntityId;

use super::paint_3d::picture;
use super::*;

/// Where the files of the test `name` stay: the driver's folder, or one
/// in the folder asked for.
fn out(paint: &PaintDriver, name: &str) -> PathBuf {
    let dir = std::env::var_os("SUE_TEST_COMICS_OUT")
        .map_or(paint.root.join("out"), PathBuf::from)
        .join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Answers the file dialog that was asked for.
fn answer(paint: &mut PaintDriver, path: &Path) {
    let now = paint.now;
    assert!(paint.runtime.answer_pick(path, &mut NoTextures, now));
    paint.settle(4);
    paint.finish_exports();
}

/// The files under `dir`, their paths from there, sorted.
fn files(dir: &Path) -> Vec<String> {
    let mut found = Vec::new();
    let mut folders = vec![dir.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(&folder).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                folders.push(path);
            } else {
                let name = path.strip_prefix(dir).unwrap().to_string_lossy();
                found.push(name.replace('\\', "/"));
            }
        }
    }
    found.sort();
    found
}

fn pages(paint: &PaintDriver) -> Vec<EntityId> {
    let arena = &paint.runtime.engine.world.arena;
    let story = sue_paint::story::story_of(arena, picture(paint)).unwrap();
    sue_paint::story::pages(arena, story)
}

/// A line with the pen across the page, `down` points under the middle.
fn line(paint: &mut PaintDriver, down: f32) {
    let middle = paint_middle(&paint.runtime) + vec2(0.0, down);
    paint.drag(
        middle - vec2(90.0, 20.0),
        middle + vec2(90.0, 20.0),
        egui::PointerButton::Primary,
    );
    paint.settle(12);
}

/// A story of five pages of 320 by 480, a line on each.
fn book(tag: &str) -> PaintDriver {
    let (host, root) = runtime(tag);
    last_canvas(&root, 320, 480);
    let mut paint = PaintDriver::with(host, root);
    paint.command("tool.pick.pen");
    paint.settle(4);
    line(&mut paint, -80.0);
    for page in 1..5_u8 {
        paint.command("story.add");
        paint.settle(8);
        line(&mut paint, -80.0 + 40.0 * f32::from(page));
    }
    assert_eq!(pages(&paint).len(), 5);
    paint
}

fn size(path: &Path) -> (u32, u32) {
    let bytes = std::fs::read(path).unwrap();
    let tile = sue_io::picture_ops::read_picture(path, &bytes).unwrap();
    (tile.width(), tile.height())
}

#[test]
fn p85_export_all_pages_asks_and_writes_each_page() {
    let mut paint = book("p85-export-pages");
    // As before when nothing is changed: every page, one file each.
    let dir = out(&paint, "plain");
    paint.command("story.export_pages");
    paint.settle(4);
    paint.click_text("OK");
    let pick = paint.runtime.pending_pick().expect("a save dialog");
    assert_eq!(pick.purpose, "story-pages");
    assert_eq!(pick.extensions, ["png"]);
    answer(&mut paint, &dir.join("Book.png"));
    let numbered = |numbers: &[&str], extension: &str| -> Vec<String> {
        numbers
            .iter()
            .map(|number| format!("Book-{number}.{extension}"))
            .collect()
    };
    let all = ["001", "002", "003", "004", "005"];
    assert_eq!(files(&dir), numbered(&all, "png"));

    // Pages 2 and 3 of a book bound on the left become one.
    let second = pages(&paint)[1];
    paint.command("story.first");
    paint.settle(4);
    paint.command("story.next");
    paint.settle(4);
    assert_eq!(picture(&paint), second);
    let depth = paint.runtime.engine.history.depth();
    paint.command("story.combine");
    paint.settle(8);
    assert_eq!(paint.runtime.engine.history.depth(), depth + 1);
    assert_eq!(pages(&paint).len(), 4);

    let dir = out(&paint, "spread");
    paint.command("file.export.batch");
    paint.settle(4);
    paint.click_text("OK");
    answer(&mut paint, &dir.join("Book.png"));
    assert_eq!(
        files(&dir),
        numbered(&["001", "002-003", "004", "005"], "png")
    );
    assert_eq!(size(&dir.join("Book-002-003.png")), (640, 480));

    // Apart again on paper, from page 2 on, as JPEG.
    let dir = out(&paint, "apart");
    paint.command("file.export.batch");
    paint.settle(4);
    paint.click_text("PNG picture");
    paint.settle(4);
    paint.click_text("JPEG picture");
    paint.click_text("A file for each page");
    paint.click_text("Some");
    paint.settle(4);
    super::paint_anim::fill(&mut paint, "From page", "2");
    paint.click_text("OK");
    let pick = paint.runtime.pending_pick().expect("a save dialog");
    assert!(pick.extensions.contains(&"jpg".to_owned()), "{pick:?}");
    answer(&mut paint, &dir.join("Book.jpg"));
    assert_eq!(files(&dir), numbered(&all[1..], "jpg"));
    for name in files(&dir) {
        assert_eq!(size(&dir.join(name)), (320, 480));
    }

    // Nothing in the book changed by exporting it.
    assert_eq!(paint.runtime.engine.history.depth(), depth + 1);
}

/// The picture in front as it looks, paper and all, from the top to row
/// `height`.
fn look(paint: &PaintDriver, height: u32) -> Vec<u8> {
    let arena = &paint.runtime.engine.world.arena;
    let options = sue_paint::composite::RenderOptions {
        paper: true,
        drafts: true,
    };
    let page = picture(paint);
    sue_paint::composite::render(arena, page, [0, 0, 320, height], options)
}

/// Whether something on screen says `part`.
fn says(paint: &mut PaintDriver, part: &str) -> bool {
    paint.settle(1).iter().any(|(text, _)| text.contains(part))
}

fn canvas(paint: &PaintDriver) -> [u32; 2] {
    let arena = &paint.runtime.engine.world.arena;
    sue_model::picture::size(arena.get_by_id(picture(paint)).unwrap()).unwrap()
}

#[test]
fn p85_change_canvas_height_keeps_the_picture_at_the_top() {
    let (host, root) = runtime("p85-canvas-height");
    last_canvas(&root, 320, 480);
    let mut paint = PaintDriver::with(host, root);
    paint.command("tool.pick.pen");
    paint.settle(4);
    line(&mut paint, 40.0);
    let before = look(&paint, 480);
    let depth = paint.runtime.engine.history.depth();

    // Longer: the new part is paper, and it is one step.
    paint.command("edit.canvas_height");
    paint.settle(4);
    super::paint_anim::fill(&mut paint, "Height", "900");
    paint.click_text("OK");
    paint.settle(8);
    assert_eq!(canvas(&paint), [320, 900]);
    assert_eq!(paint.runtime.engine.history.depth(), depth + 1);
    let longer = look(&paint, 900);
    assert_eq!(longer[..before.len()], before, "every pixel stays");
    assert!(longer[before.len()..].iter().all(|value| *value == 255));

    // Shorter, under the drawing: nothing is lost and nothing is said.
    let arena = &paint.runtime.engine.world.arena;
    let drawn = sue_paint::doc::drawn_height(arena, picture(&paint));
    assert!((200..480).contains(&drawn), "{drawn}");
    paint.command("edit.canvas_height");
    paint.settle(4);
    super::paint_anim::fill(&mut paint, "Height", &drawn.to_string());
    paint.settle(4);
    assert!(!says(&mut paint, "is cut off"));
    paint.click_text("OK");
    paint.settle(8);
    assert_eq!(canvas(&paint), [320, drawn]);
    assert_eq!(look(&paint, drawn), before[..(320 * 4 * drawn) as usize]);

    // Through the drawing: the dialog says so, and undo brings all back.
    paint.command("edit.canvas_height");
    paint.settle(4);
    // While the number is still being typed, so nobody who clicks OK
    // right after it misses it.
    paint.click_text(&drawn.to_string());
    paint.settle(2);
    let every = key(egui::Key::A, egui::Modifiers::COMMAND);
    paint.step(vec![every]);
    paint.step(vec![egui::Event::Text("200".to_owned())]);
    paint.settle(2);
    let reaches = format!("The drawing reaches down to {drawn} px");
    assert!(says(&mut paint, &reaches));
    assert_eq!(canvas(&paint), [320, drawn]);
    paint.click_text("OK");
    paint.settle(8);
    assert_eq!(canvas(&paint), [320, 200]);
    assert_eq!(paint.runtime.engine.history.depth(), depth + 3);
    for _ in 0..3 {
        paint.command("edit.undo");
        paint.settle(4);
    }
    assert_eq!(canvas(&paint), [320, 480]);
    assert_eq!(look(&paint, 480), before);
}

/// Where the canvas mark `id` was drawn last.
fn canvas_mark(paint: &PaintDriver, id: &str) -> egui::Pos2 {
    let name = format!("mark.{id}");
    sue_paint::shown_buttons(&paint.ctx)
        .into_iter()
        .find(|(found, _)| *found == name)
        .map(|(_, area)| area.center())
        .unwrap()
}

/// The second number of "What lies between ... px and ... px".
fn says_line(paint: &mut PaintDriver) -> u32 {
    let shown = paint.settle(1);
    let (words, _) = shown
        .iter()
        .find(|(text, _)| text.starts_with("What lies between"))
        .unwrap();
    let mut numbers = words.split(' ').filter_map(|word| word.parse().ok());
    numbers.nth(1).unwrap()
}

#[test]
fn p85_change_canvas_height_puts_room_in_at_a_line() {
    let (host, root) = runtime("p85-canvas-line");
    last_canvas(&root, 320, 480);
    let mut paint = PaintDriver::with(host, root);
    paint.command("tool.pick.pen");
    paint.settle(4);
    line(&mut paint, -80.0);
    line(&mut paint, 80.0);
    let before = look(&paint, 480);
    let depth = paint.runtime.engine.history.depth();
    let row = 320 * 4;

    // Room between the two strokes: the lower one goes down.
    paint.command("edit.canvas_height");
    paint.settle(4);
    paint.click_text("A line");
    paint.settle(4);
    assert!(says(&mut paint, "What lies below the line moves"));
    super::paint_anim::fill(&mut paint, "Line", "240");
    super::paint_anim::fill(&mut paint, "Height", "600");
    paint.click_text("OK");
    paint.settle(8);
    assert_eq!(canvas(&paint), [320, 600]);
    assert_eq!(paint.runtime.engine.history.depth(), depth + 1);
    let longer = look(&paint, 600);
    assert_eq!(longer[..240 * row], before[..240 * row]);
    assert!(
        longer[240 * row..360 * row]
            .iter()
            .all(|value| *value == 255)
    );
    assert_eq!(longer[360 * row..], before[240 * row..]);

    // The same room out again, above a line at its lower edge.
    paint.command("edit.canvas_height");
    paint.settle(4);
    paint.click_text("A line");
    paint.settle(4);
    super::paint_anim::fill(&mut paint, "Line", "360");
    super::paint_anim::fill(&mut paint, "Height", "480");
    assert!(says(&mut paint, "between 240 px and 360 px is taken out"));
    paint.click_text("OK");
    paint.settle(8);
    assert_eq!(canvas(&paint), [320, 480]);
    assert_eq!(look(&paint, 480), before);

    // The line's edge dragged up on the canvas takes out what is above.
    paint.command("edit.canvas_height");
    paint.settle(4);
    paint.click_text("A line");
    paint.settle(4);
    let edge = canvas_mark(&paint, "canvas_size.6");
    paint.drag(
        edge,
        edge - egui::vec2(0.0, 40.0),
        egui::PointerButton::Primary,
    );
    paint.settle(4);
    assert!(says(&mut paint, "is taken out"));
    // The line itself, held away from its handle, goes down with it.
    let line = says_line(&mut paint);
    let handle = canvas_mark(&paint, "canvas_size.8") + egui::vec2(12.0, 0.0);
    paint.drag(
        handle,
        handle + egui::vec2(0.0, 30.0),
        egui::PointerButton::Primary,
    );
    paint.settle(4);
    assert!(says_line(&mut paint) > line);
    paint.click_text("OK");
    paint.settle(8);
    assert!(canvas(&paint)[1] < 480);
    for _ in 0..3 {
        paint.command("edit.undo");
        paint.settle(4);
    }
    assert_eq!(canvas(&paint), [320, 480]);
    assert_eq!(look(&paint, 480), before);
}

fn stack(paint: &PaintDriver) -> Vec<EntityId> {
    let arena = &paint.runtime.engine.world.arena;
    sue_paint::doc::layers(arena, picture(paint))
        .into_iter()
        .map(|info| info.id)
        .collect()
}

/// Selects the box from `from` to `to`, points from the middle of the
/// canvas, and puts the tone Simple Tone Settings offers there.
fn tone(paint: &mut PaintDriver, from: egui::Vec2, to: egui::Vec2, together: bool) {
    paint.command("tool.selection");
    paint.settle(4);
    let middle = paint_middle(&paint.runtime);
    paint.drag(middle + from, middle + to, egui::PointerButton::Primary);
    paint.settle(4);
    paint.command("layer.new.tone");
    paint.settle(4);
    let asked = "Add to the layer with the same tone";
    assert!(says(paint, asked));
    if !together {
        paint.click_text(asked);
    }
    paint.click_text("OK");
    paint.settle(4);
}

/// Undoes until `depth` steps are left.
fn back_to(paint: &mut PaintDriver, depth: usize) {
    while paint.runtime.engine.history.depth() > depth {
        paint.command("edit.undo");
        paint.settle(4);
    }
}

#[test]
fn p85_a_tone_goes_into_the_layer_that_has_it() {
    let (host, root) = runtime("p85-same-tone");
    last_canvas(&root, 320, 480);
    let mut paint = PaintDriver::with(host, root);
    let count = stack(&paint).len();
    let (left, right) = (vec2(-60.0, -60.0), vec2(20.0, -60.0));
    let size = vec2(40.0, 50.0);
    tone(&mut paint, left, left + size, true);
    assert_eq!(stack(&paint).len(), count + 1, "the first of its kind");
    let one = look(&paint, 480);

    // Beside it, once on a layer of its own and once together: the same
    // picture, one layer less.
    let depth = paint.runtime.engine.history.depth();
    tone(&mut paint, right, right + size, false);
    let apart = look(&paint, 480);
    assert_eq!(stack(&paint).len(), count + 2);
    assert_ne!(apart, one);
    back_to(&mut paint, depth);
    assert_eq!(look(&paint, 480), one);
    tone(&mut paint, right, right + size, true);
    assert_eq!(stack(&paint).len(), count + 1);
    assert_eq!(look(&paint, 480), apart, "pixel for pixel");
    // One step takes it back.
    let done = paint.runtime.engine.history.depth();
    back_to(&mut paint, done - 1);
    assert_eq!(look(&paint, 480), one);
    back_to(&mut paint, depth);

    // Merge Down does the same with two layers of one tone.
    tone(&mut paint, right, right + size, false);
    assert_eq!(stack(&paint).len(), count + 2);
    paint.command("layer.merge_down");
    paint.settle(4);
    let merged = stack(&paint);
    assert_eq!(merged.len(), count + 1);
    assert_eq!(look(&paint, 480), apart);
    let arena = &paint.runtime.engine.world.arena;
    let top = arena.get_by_id(*merged.last().unwrap()).unwrap();
    let toned = top.property(sue_paint::effects::TONE);
    assert_eq!(toned.and_then(|value| value.as_bool()), Some(true));
}

#[test]
fn p85_fanzine_printing_data_writes_what_a_printer_asks_for() {
    let mut paint = book("p85-fanzine");
    let depth = paint.runtime.engine.history.depth();
    let opened = |paint: &mut PaintDriver| {
        paint.command("file.export.fanzine");
        paint.settle(12);
    };
    let saved = |paint: &mut PaintDriver, path: &Path| {
        let purpose = &paint.runtime.pending_pick().expect("a save dialog").purpose;
        assert_eq!(purpose, "story-fanzine");
        answer(paint, path);
    };
    // As it is: one PDF, and the reasons a printer has against it.
    opened(&mut paint);
    for reason in [
        "5 pages. A stapled book",
        "The pages show no page numbers.",
        "dpi is low.",
    ] {
        assert!(says(&mut paint, reason), "{reason}: {:?}", paint.settle(1));
    }
    paint.click_text("OK");
    let dir = out(&paint, "fanzine-pdf");
    saved(&mut paint, &dir.join("Book.pdf"));
    assert_eq!(files(&dir), ["Book.pdf"]);

    // A5 at 300 dpi in black ink, bound on the right, as pictures.
    opened(&mut paint);
    let drawn = paint
        .settle(1)
        .into_iter()
        .map(|(text, _)| text)
        .find(|text| text.starts_with("As drawn"))
        .expect("the size the pages have");
    paint.click_text(&drawn);
    paint.settle(4);
    paint.click_text("A5 (148 x 210 mm)");
    super::paint_anim::fill(&mut paint, "Resolution", "300");
    paint.click_text("Right");
    paint.click_text("Full color");
    paint.settle(4);
    paint.click_text("Black and white");
    paint.settle(4);
    let shown = paint.settle(1);
    assert!(
        says(&mut paint, "154.0 x 216.0 mm, 1,819 x 2,551 px"),
        "{:?}",
        shown.iter().map(|(text, _)| text).collect::<Vec<_>>()
    );
    paint.click_text("OK");
    let dir = out(&paint, "fanzine-black");
    saved(&mut paint, &dir.join("Book.pdf"));

    for (write, name, extension) in [
        ("Numbered PNG files", "fanzine-png", "png"),
        ("Numbered TIFF files", "fanzine-tiff", "tiff"),
    ] {
        // What was chosen for this story is still chosen.
        opened(&mut paint);
        let now = if extension == "png" {
            "One PDF"
        } else {
            "Numbered PNG files"
        };
        paint.click_text(now);
        paint.settle(4);
        paint.click_text(write);
        paint.settle(4);
        paint.click_text("OK");
        let dir = out(&paint, name);
        saved(&mut paint, &dir.join(format!("Book.{extension}")));
        let all: Vec<String> = (1..=5)
            .map(|n| format!("Book-{n:03}.{extension}"))
            .collect();
        assert_eq!(files(&dir), all);
        for file in all {
            assert_eq!(size(&dir.join(file)), (1819, 2551));
        }
    }
    assert_eq!(paint.runtime.engine.history.depth(), depth);
}
