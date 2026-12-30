//! Edit lists through the menus, the dialogs and the files on disk.

use super::*;
use sue_io::cut::{Media, any, read_otio, write_otio};
use sue_paint::anim::storyboard::Board;

fn board(paint: &PaintDriver) -> Board {
    Board::open(&paint.runtime.engine.world.arena, open_picture(paint)).unwrap()
}

fn shows(paint: &PaintDriver, words: &str) -> bool {
    paint.texts.iter().any(|(text, _)| text.contains(words))
}

#[test]
fn sue_paint_edit_list_goes_out_whole_and_a_revised_one_is_one_undo_step() {
    let mut paint = PaintDriver::new("paint-edit-list");
    walk(&mut paint);
    paint.command("anim.storyboard.add");
    for _ in 0..12 {
        paint.command("anim.next");
    }
    paint.command("anim.storyboard.add");
    paint.settle(2);
    let before = arena_bytes(&paint);
    let depth = paint.runtime.engine.history.depth();

    sue_platform::movie::pretend_no_mp4_encoder(true);
    paint.command("anim.storyboard.export");
    paint.settle(4);
    assert!(shows(&paint, "Export Edit List") && shows(&paint, "2 shots"));
    paint.click_text("Export");
    let list = paint.root.join("Film.otio");
    picked(&mut paint, "anim-cut-write", &list);
    sue_platform::movie::pretend_no_mp4_encoder(false);
    assert!(arena_bytes(&paint) == before, "sending it changes nothing");
    let (mut cut, unread) = read_otio(&std::fs::read(&list).unwrap(), &any).unwrap();
    assert_eq!(unread, []);
    assert_eq!(cut.shots.len(), 2);
    for media in cut.shots.iter().filter_map(|shot| shot.media.as_ref()) {
        let Media::File { path, .. } = media else {
            panic!("a movie for each shot");
        };
        assert!(std::path::Path::new(path).is_file(), "{path}");
    }
    assert!(paint.root.join("Film Media").join("Tone.wav").is_file());

    // The editor turns the two around and trims one.
    cut.shots.swap(0, 1);
    cut.shots[1].length = 10;
    let revised = paint.root.join("Film v2.otio");
    std::fs::write(&revised, write_otio(&cut)).unwrap();
    let old = board(&paint);
    paint.command("anim.storyboard.import");
    paint.settle(2);
    picked(&mut paint, "anim-cut-read", &revised);
    paint.settle(4);
    assert!(shows(&paint, "What changes in the storyboard"));
    assert!(shows(&paint, "lasts 10 frames instead of 24"));
    assert!(arena_bytes(&paint) == before, "only shown so far");
    paint.click_text("Change Storyboard");
    paint.settle(4);
    let new = board(&paint);
    assert_eq!(new.panels[0], old.panels[1]);
    assert_eq!(new.panels[1].duration, 10);
    assert_eq!(paint.runtime.engine.history.depth(), depth + 1);
    assert!(shows(&paint, "Play Animatic"), "the storyboard is shown");
    press(&mut paint, egui::Key::Escape);
    paint.settle(2);
    paint.command("edit.undo");
    paint.settle(2);
    assert!(arena_bytes(&paint) == before, "one step back");

    // A list that says what is there already has nothing to accept.
    paint.command("anim.storyboard.import");
    picked(&mut paint, "anim-cut-read", &list);
    paint.settle(4);
    assert!(shows(&paint, "Nothing changes."));
    assert!(!shows(&paint, "Change Storyboard"));
}

#[test]
fn sue_paint_storyboard_dialog_leads_to_the_edit_list_and_keeps_its_draft() {
    let mut paint = PaintDriver::new("paint-edit-list-dialog");
    walk(&mut paint);
    paint.command("anim.storyboard.export");
    paint.settle(4);
    assert!(shows(&paint, "There is no storyboard yet."));
    press(&mut paint, egui::Key::Escape);
    paint.settle(4);
    assert!(!shows(&paint, "There is no storyboard yet."));
    paint.command("anim.storyboard");
    paint.settle(6);
    paint.click_text("Add Panel");
    assert!(shows(&paint, "1. Panel 1"), "{:?}", paint.texts);
    // The dialog grows with its first panel.
    paint.settle(8);
    paint.click_text("Export Edit List");
    paint.settle(4);
    assert!(shows(&paint, "One shot"), "{:?}", paint.texts);
    assert_eq!(board(&paint).panels.len(), 1, "the draft is kept first");
    paint.click_text("Cancel");
    paint.settle(2);
    assert!(!shows(&paint, "One shot"));
}
