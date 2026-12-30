//! Review notes: the Review palette, drawing on a note, and a copy sent
//! to another Sue and back.

use super::*;
use egui::{Event, Modifiers, PointerButton, pos2};
use sue_core::{Arena, EntityId};
use sue_paint::review::{self, Note};
use sue_paint::{anim, doc};

fn paint() -> AppletId {
    AppletId::new(sue_paint::ID).unwrap()
}

fn arena(driver: &PaintDriver) -> &Arena {
    &driver.runtime.engine.world.arena
}

fn picture(driver: &PaintDriver) -> EntityId {
    let applet = driver.runtime.applets.get(&paint()).unwrap();
    applet.focus().expect("a canvas is open")
}

fn notes(driver: &PaintDriver) -> Vec<Note> {
    review::notes(arena(driver), picture(driver))
}

/// How much ink the raster of `id` holds.
fn ink(driver: &PaintDriver, id: EntityId) -> u64 {
    doc::raster(arena(driver), id)
        .and_then(|raster| raster.bytes())
        .map_or(0, |bytes| {
            bytes
                .as_chunks::<4>()
                .0
                .iter()
                .map(|pixel| u64::from(pixel[3]))
                .sum()
        })
}

/// The ink of every layer.
fn drawn(driver: &PaintDriver) -> Vec<u64> {
    doc::layers(arena(driver), picture(driver))
        .iter()
        .map(|layer| ink(driver, layer.id))
        .collect()
}

fn sheet_ink(driver: &PaintDriver, note: &Note) -> u64 {
    review::sheet_of(arena(driver), note.id).map_or(0, |sheet| ink(driver, sheet))
}

/// The Review palette open, and a note that says `text`.
fn noted(driver: &mut PaintDriver, text: &str) -> Note {
    if driver.rect_of("New Note").is_none() {
        driver.command("window.review");
        driver.settle(6);
    }
    driver.click_text("New Note");
    // The new note takes the keyboard.
    driver.step(vec![Event::Text(text.to_owned())]);
    driver.settle(2);
    // A click elsewhere ends the typing.
    driver.click_text("Review");
    notes(driver)
        .into_iter()
        .find(|note| note.text == text)
        .unwrap_or_else(|| panic!("{text:?} was written: {:?}", notes(driver)))
}

/// Whether the project has changes its file lacks.
fn unsaved(driver: &PaintDriver) -> bool {
    driver.runtime.saved_at != Some(arena(driver).revision())
}

fn undo(driver: &mut PaintDriver) {
    driver.command("edit.undo");
    driver.settle(4);
}

fn stroke(driver: &mut PaintDriver) {
    let middle = paint_middle(&driver.runtime);
    driver.drag(
        middle + vec2(40.0, -60.0),
        middle + vec2(140.0, 40.0),
        PointerButton::Primary,
    );
}

/// A click on the first note's button named `name`, which has a picture
/// and no words.
fn row_button(driver: &mut PaintDriver, name: &str) {
    driver.ctx.enable_accesskit();
    let raw = next_frame_input(&driver.ctx, Vec::new());
    let (runtime, now) = (&mut driver.runtime, driver.now);
    let output = driver
        .ctx
        .run_ui(raw, |ui| runtime.ui(ui, &mut NoTextures, now));
    let at = output
        .platform_output
        .accesskit_update
        .iter()
        .flat_map(|update| update.nodes.iter())
        .find(|(_, node)| node.label() == Some(name))
        .and_then(|(_, node)| node.bounds())
        .map(|bounds| {
            pos2(
                ((bounds.x0 + bounds.x1) / 2.0) as f32,
                ((bounds.y0 + bounds.y1) / 2.0) as f32,
            )
        });
    output.drop_without_applying_deltas();
    driver.ctx.disable_accesskit();
    let at = at.unwrap_or_else(|| panic!("a button named {name}"));
    driver.drag(at, at, PointerButton::Primary);
}

/// Waits for a job and hands back the file it wrote.
fn send(driver: &mut PaintDriver, name: &str) -> PathBuf {
    driver.click_text("Send for Review...");
    let asked = driver.runtime.pending_pick().expect("Send asks where");
    assert_eq!(asked.purpose, "review-out");
    std::fs::create_dir_all(&driver.root).unwrap();
    let path = driver.root.join(name);
    let now = driver.now;
    assert!(driver.runtime.answer_pick(&path, &mut NoTextures, now));
    driver.finish_exports();
    assert!(path.is_file(), "the copy was written");
    path
}

fn open(driver: &mut PaintDriver, path: &std::path::Path) {
    let now = driver.now;
    driver.runtime.open_path(path, &mut NoTextures, now);
    driver.settle(20);
}

fn save_as(driver: &mut PaintDriver, path: &std::path::Path) {
    driver.runtime.save_project_to(path).unwrap();
    driver.settle(6);
}

#[test]
fn a_note_is_drawn_on_with_the_pen_and_never_into_the_picture() {
    let mut driver = PaintDriver::new("review-draw");
    driver.command("tool.pick.pen");
    driver.settle(2);
    let note = noted(&mut driver, "The hand is too big");
    assert_eq!(
        note.author,
        sue_wm::person(&driver.runtime.engine.world.rice)
    );
    let before = drawn(&driver);
    driver.click_text("Draw");
    stroke(&mut driver);
    let one = sheet_ink(&driver, &note);
    assert!(one > 0, "the stroke is on the sheet");
    assert_eq!(drawn(&driver), before, "and in no layer");
    stroke(&mut driver);
    assert!(sheet_ink(&driver, &note) >= one);

    // Another tool says why it does nothing.
    driver.command("tool.pick.fill");
    driver.settle(2);
    let middle = paint_middle(&driver.runtime);
    driver.drag(middle, middle, PointerButton::Primary);
    assert_eq!(drawn(&driver), before);
    driver.command("tool.pick.pen");
    driver.settle(2);

    driver.click_text("Done Drawing");
    let sheet = review::sheet_of(arena(&driver), note.id).unwrap();
    let size =
        sue_model::picture::size(arena(&driver).get_by_id(picture(&driver)).unwrap()).unwrap();
    let cut = doc::raster(arena(&driver), sheet).unwrap();
    assert!(cut.width() < size[0] / 2, "only the drawn part is kept");

    // The canvas shows it over the picture while the note is picked.
    let [x, y] = {
        let entity = arena(&driver).get_by_id(sheet).unwrap();
        let offset = sue_model::picture::LayerStyle::of(entity).offset;
        let bytes = cut.bytes().unwrap();
        let at = bytes
            .as_chunks::<4>()
            .0
            .iter()
            .position(|pixel| pixel[3] == 255)
            .unwrap() as u32;
        [
            offset[0] as u32 + at % cut.width(),
            offset[1] as u32 + at / cut.width(),
        ]
    };
    sue_paint::probe_canvas(vec![[x, y]]);
    driver.settle(2);
    let shown = sue_paint::canvas_probed()[0].unwrap();
    driver.click_text("The hand is too big");
    driver.settle(2);
    let hidden = sue_paint::canvas_probed()[0].unwrap();
    assert_ne!(shown, hidden, "let go, its drawing is out of the way");
    assert_eq!(hidden[..3], [255; 3]);
    sue_paint::probe_canvas(Vec::new());

    // The pen is back on the picture.
    stroke(&mut driver);
    assert_ne!(drawn(&driver), before);
    undo(&mut driver);
    assert_eq!(drawn(&driver), before);
    // Undo takes one stroke of the drawing after the other.
    let two = sheet_ink(&driver, &note);
    undo(&mut driver);
    assert_eq!(sheet_ink(&driver, &note), one);
    assert!(one <= two);
    undo(&mut driver);
    assert_eq!(sheet_ink(&driver, &note), 0);
    undo(&mut driver);
    assert_eq!(review::sheet_of(arena(&driver), note.id), None);
    assert_eq!(notes(&driver).len(), 1);
}

/// The files every kind of export writes now, by their name in `tag`.
fn exports(driver: &mut PaintDriver, tag: &str) -> Vec<(PathBuf, Vec<u8>)> {
    let root = driver.root.join(tag);
    std::fs::create_dir_all(&root).unwrap();
    // The system's MP4 has the time in it. Sue's own movie is the same
    // to the byte whenever it is made.
    sue_platform::movie::pretend_no_mp4_encoder(true);
    let movie = root.join("Walk.avi");
    for (command, purpose, path) in [
        ("file.export.gif", "anim-gif", root.join("Walk.gif")),
        ("file.export.sequence", "anim-sequence", root.join("F.png")),
        ("file.export.cels", "anim-cels", root.join("Cel.png")),
        ("file.export.movie", "anim-movie", movie),
    ] {
        super::paint_jobs::export_now(driver, command, purpose, &path);
        assert!(
            !super::paint_anim::walk_files(&root).is_empty(),
            "{command}: {:?}",
            driver.runtime.shell.message()
        );
    }
    sue_platform::movie::pretend_no_mp4_encoder(false);
    for name in ["Still.png", "Still.jpg", "Still.psd"] {
        let path = root.join(name);
        let pick = FilePick::save(Some(paint()), "save-as", "Save As", name);
        let now = driver.now;
        driver.runtime.request(
            ShellRequest::Picked {
                pick,
                path: path.clone(),
            },
            &mut NoTextures,
            now,
        );
        driver.finish_exports();
        if name == "Still.psd" {
            // Photoshop has no animation, so Sue asks first.
            driver.click_text("Export copy");
            driver.finish_exports();
        }
        assert!(path.exists(), "{name}: {:?}", driver.texts);
    }
    let mut files: Vec<_> = super::paint_anim::walk_files(&root)
        .into_iter()
        .map(|path| {
            let bytes = std::fs::read(&path).unwrap();
            (path.strip_prefix(&root).unwrap().to_path_buf(), bytes)
        })
        .collect();
    files.sort();
    files
}

#[test]
fn no_movie_and_no_picture_has_the_notes_in_it() {
    let mut driver = PaintDriver::new("review-exports");
    driver.command("tool.pick.pen");
    driver.settle(2);
    super::paint_anim::walk(&mut driver);
    let before = exports(&mut driver, "before");
    assert!(before.len() >= 7, "{:?}", before.len());

    let note = noted(&mut driver, "Slower here");
    driver.click_text("Draw");
    stroke(&mut driver);
    assert!(sheet_ink(&driver, &note) > 0);
    // Exported while the note is on the canvas, and again put away.
    for tag in ["drawing", "done"] {
        if tag == "done" {
            driver.click_text("Done Drawing");
        }
        let after = exports(&mut driver, tag);
        let names = |files: &[(PathBuf, Vec<u8>)]| -> Vec<PathBuf> {
            files.iter().map(|(name, _)| name.clone()).collect()
        };
        assert_eq!(names(&after), names(&before), "{tag}");
        for ((name, was), (_, is)) in before.iter().zip(&after) {
            assert!(was == is, "{tag}: {} is another", name.display());
        }
    }
    assert!(
        sheet_ink(&driver, &note) > 0,
        "the note still has its marks"
    );
}

#[test]
fn draw_without_a_stroke_leaves_no_trace_and_undo_past_it_lets_the_pen_go() {
    let mut driver = PaintDriver::new("review-empty-sheet");
    driver.command("tool.pick.pen");
    let note = noted(&mut driver, "Nothing");
    let at = driver.runtime.engine.history.cursor();
    let entities = arena(&driver).len();
    driver.click_text("Draw");
    assert_eq!(arena(&driver).len(), entities + 1);
    driver.click_text("Done Drawing");
    assert_eq!(arena(&driver).len(), entities);
    assert_eq!(driver.runtime.engine.history.cursor(), at);

    driver.click_text("Draw");
    undo(&mut driver);
    assert_eq!(review::sheet_of(arena(&driver), note.id), None);
    assert!(driver.rect_of("Draw").is_some(), "the pen was let go");
    let before = drawn(&driver);
    stroke(&mut driver);
    assert_ne!(drawn(&driver), before, "the pen draws in the picture");
}

#[test]
fn a_note_is_ticked_off_answered_and_taken_away() {
    let mut driver = PaintDriver::new("review-answers");
    let note = noted(&mut driver, "Warmer light");
    let field = driver.rect_of("Answer").expect("a place to answer");
    driver.drag(field.center(), field.center(), PointerButton::Primary);
    driver.step(vec![Event::Text("On it".to_owned())]);
    driver.step(vec![key(egui::Key::Enter, Modifiers::NONE)]);
    driver.settle(4);
    let now = notes(&driver);
    assert_eq!(now[0].replies.len(), 1);
    assert_eq!(now[0].replies[0].text, "On it");
    row_button(&mut driver, "Done");
    assert!(notes(&driver)[0].done);
    row_button(&mut driver, "Done");
    assert!(!notes(&driver)[0].done);
    row_button(&mut driver, "Delete Note");
    assert!(notes(&driver).is_empty());
    undo(&mut driver);
    assert_eq!(notes(&driver)[0].id, note.id);
}

#[test]
fn a_note_shows_on_its_drawing_and_a_click_goes_there() {
    let mut driver = PaintDriver::new("review-frames");
    driver.command("tool.pick.pen");
    driver.new_timeline();
    let page = picture(&driver);
    driver.command("anim.next");
    driver.command("anim.next");
    driver.settle(4);
    let at = sue_paint::last_view().map_or(0, |view| view.frame);
    let note = noted(&mut driver, "Blink here");
    assert_eq!(review::frame_of(arena(&driver), page, note.id), at);
    assert_eq!(note.frame, Some(at));
    assert!(anim::timeline(arena(&driver), page).is_some());
}

#[test]
fn a_copy_goes_to_a_friend_and_its_notes_come_back() {
    let mut artist = PaintDriver::new("review-artist");
    artist.command("tool.pick.pen");
    artist.settle(2);
    stroke(&mut artist);
    let layers = drawn(&artist);
    let mine = noted(&mut artist, "Is the pose clear?");
    let project = artist.root.join("Poster.sue");
    std::fs::create_dir_all(&artist.root).unwrap();
    save_as(&mut artist, &project);
    let copy = send(&mut artist, "Poster review.sue");

    // The friend opens it: the picture is flat, the note is there.
    let mut friend = PaintDriver::new("review-friend");
    std::fs::create_dir_all(&friend.root).unwrap();
    let got = friend.root.join("Poster review.sue");
    std::fs::copy(&copy, &got).unwrap();
    open(&mut friend, &got);
    assert_eq!(notes(&friend).len(), 1);
    assert_eq!(doc::layers(arena(&friend), picture(&friend)).len(), 1);
    if friend.rect_of("New Note").is_none() {
        friend.command("window.review");
        friend.settle(6);
    }
    assert!(
        friend.rect_of("Send for Review...").is_none(),
        "it is a copy"
    );
    let theirs = noted(&mut friend, "Turn the head");
    friend.command("tool.pick.pen");
    friend.settle(2);
    friend.click_text("Draw");
    stroke(&mut friend);
    friend.click_text("Done Drawing");
    assert!(sheet_ink(&friend, &theirs) > 0);
    // They save it the ordinary way and send the file back.
    friend.runtime.save_project(false);
    friend.settle(4);
    assert!(friend.runtime.pending_pick().is_none(), "it has a file");
    let start = Instant::now();
    while unsaved(&friend) {
        assert!(start.elapsed() < Duration::from_secs(60), "the save ends");
        friend.settle(1);
    }
    let back = artist.root.join("back.sue");
    std::fs::copy(&got, &back).unwrap();

    // Meanwhile the artist wrote on.
    let third = noted(&mut artist, "And the shoes?");
    let steps = artist.runtime.engine.history.depth();
    open(&mut artist, &back);
    let said: Vec<String> = notes(&artist).into_iter().map(|note| note.text).collect();
    assert_eq!(said.len(), 3);
    assert!(said.contains(&theirs.text) && said.contains(&third.text) && said.contains(&mine.text));
    assert_eq!(drawn(&artist), layers, "the drawing is as it was");
    assert!(
        review::sheet_of(arena(&artist), theirs.id).is_some(),
        "their marks came with it"
    );
    assert_eq!(artist.runtime.engine.history.depth(), steps + 1, "one step");
    // The project stays the one that is open and saved to.
    assert_eq!(artist.runtime.project.as_deref(), Some(project.as_path()));
    assert!(unsaved(&artist));
    undo(&mut artist);
    assert_eq!(notes(&artist).len(), 2);
    artist.command("edit.redo");
    artist.settle(4);
    // The same file once more changes nothing.
    let steps = artist.runtime.engine.history.depth();
    open(&mut artist, &back);
    assert_eq!(notes(&artist).len(), 3);
    assert_eq!(artist.runtime.engine.history.depth(), steps);
}

#[test]
fn a_copy_never_goes_over_a_project() {
    let mut driver = PaintDriver::new("review-over");
    driver.command("tool.pick.pen");
    driver.settle(2);
    stroke(&mut driver);
    std::fs::create_dir_all(&driver.root).unwrap();
    let project = driver.root.join("Only.sue");
    save_as(&mut driver, &project);
    let bytes = std::fs::read(&project).unwrap();
    driver.command("window.review");
    driver.settle(6);
    driver.click_text("Send for Review...");
    let now = driver.now;
    assert!(driver.runtime.answer_pick(&project, &mut NoTextures, now));
    driver.finish_exports();
    assert_eq!(std::fs::read(&project).unwrap(), bytes);
}
