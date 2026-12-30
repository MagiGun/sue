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
