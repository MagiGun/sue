//! The Cut List worked with the pointer on its real palette: cuts picked,
//! marked, made, dragged and sent to the render queue.

use super::*;
use std::path::Path;
use sue_core::{EntityId, ReversibleTransaction};
use sue_paint::cuts::{self, Cut, Stage};
use sue_paint::story;

const MORE: egui::Modifiers = egui::Modifiers::COMMAND;
const RANGE: egui::Modifiers = egui::Modifiers::SHIFT;

fn arena(paint: &PaintDriver) -> &sue_core::Arena {
    &paint.runtime.engine.world.arena
}

fn focus(paint: &PaintDriver) -> EntityId {
    let applet = AppletId::new(sue_paint::ID).unwrap();
    paint.runtime.applets.get(&applet).unwrap().focus().unwrap()
}

fn list(paint: &PaintDriver) -> Vec<Cut> {
    let arena = arena(paint);
    let story = story::story_of(arena, focus(paint)).expect("an episode");
    cuts::cuts(arena, story)
}

fn names(paint: &PaintDriver) -> Vec<String> {
    list(paint).into_iter().map(|cut| cut.name).collect()
}

fn apply<E: ReversibleTransaction<sue_core::Arena> + 'static>(paint: &mut PaintDriver, edit: E) {
    let engine = &mut paint.runtime.engine;
    let edit = sue_wm::ArenaEdit(edit);
    engine.history.apply(&mut engine.world, edit).unwrap();
    paint.settle(3);
}

/// Where the palette shows `text`, the first from the top under its
/// title.
fn shown(paint: &PaintDriver, text: &str) -> egui::Rect {
    let head = paint.rect_of("Cut List").expect("the palette");
    let mut found: Vec<egui::Rect> = paint
        .texts
        .iter()
        .filter(|(known, rect)| known == text && rect.top() > head.bottom())
        .map(|(_, rect)| *rect)
        .collect();
    found.sort_by(|a, b| a.top().total_cmp(&b.top()));
    *found
        .first()
        .unwrap_or_else(|| panic!("{text}: {:?}", paint.texts))
}

fn click_with(paint: &mut PaintDriver, at: Pos2, modifiers: egui::Modifiers) {
    let button = |pressed| egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers,
    };
    // Two clicks near each other would be a double click.
    paint.settle(30);
    for event in [
        egui::Event::ModifiersChanged(modifiers),
        egui::Event::PointerMoved(at),
        button(true),
        button(false),
        egui::Event::ModifiersChanged(egui::Modifiers::NONE),
    ] {
        paint.step(vec![event]);
    }
    paint.settle(4);
}

/// A click whose frames are looked at: what it put on the clipboard.
fn copied_by_click(paint: &mut PaintDriver, at: Pos2) -> Option<String> {
    let mut copied = None;
    for event in [
        egui::Event::PointerMoved(at),
        primary(at, true),
        primary(at, false),
    ] {
        let raw = next_frame_input(&paint.ctx, vec![event]);
        let (runtime, now) = (&mut paint.runtime, paint.now);
        let output = paint
            .ctx
            .run_ui(raw, |ui| runtime.ui(ui, &mut NoTextures, now));
        for command in &output.platform_output.commands {
            if let egui::OutputCommand::CopyText(text) = command {
                copied = Some(text.clone());
            }
        }
        output.drop_without_applying_deltas();
    }
    copied
}

/// The cell in the row of the cut `name` under the column `column`.
fn in_row(paint: &PaintDriver, name: &str, column: &str) -> Pos2 {
    let row = shown(paint, name).center().y;
    Pos2::new(shown(paint, column).center().x, row)
}

/// Three cuts, `c001` to `c003`, of 24 frames each, made with New Cut from
/// one picture with a timeline; the first is on the canvas.
fn episode(tag: &str) -> PaintDriver {
    let (runtime, root) = runtime(tag);
    let mut paint = PaintDriver::with(runtime.remembering(true), root);
    paint.new_timeline();
    let first = focus(&paint);
    let rename = cuts::rename(arena(&paint), first, "c001").unwrap();
    apply(&mut paint, rename);
    assert_eq!(sue_paint::anim::length(arena(&paint), first), 24);
    paint.command("anim.cuts");
    paint.settle(6);
    paint
}

#[test]
fn sue_paint_cut_list_makes_cuts_marks_several_and_undoes_in_one_step() {
    let mut paint = episode("paint-cuts");
    let depth = |paint: &PaintDriver| paint.runtime.engine.history.depth();
    let before = arena_bytes(&paint);
    let first = focus(&paint);

    // The lone picture becomes the first cut of an episode, in one step
    // with the cut that is made after it.
    paint.click_text("New Cut");
    assert_eq!(names(&paint), ["c001", "c002"]);
    assert_eq!(focus(&paint), first, "the canvas stays where it was");
    paint.command("edit.undo");
    paint.settle(4);
    assert!(arena_bytes(&paint) == before);
    paint.click_text("New Cut");
    paint.click_text("New Cut");
    let made = list(&paint);
    assert_eq!(names(&paint), ["c001", "c002", "c003"]);
    for cut in &made {
        assert_eq!(cut.length.unwrap().text(), "1+0");
        let size = |id| sue_model::picture::size(arena(&paint).get_by_id(id).unwrap()).unwrap();
        assert_eq!(size(cut.id), size(first));
    }
    assert!(paint.rect_of("3 cuts, 0 done, length 3+0").is_some());

    // The first two picked, the stage of one of them set: both change, in
    // one step.
    let depth_now = depth(&paint);
    let at = in_row(&paint, "c001", "No.");
    click_with(&mut paint, at, egui::Modifiers::NONE);
    let at = in_row(&paint, "c002", "No.");
    click_with(&mut paint, at, RANGE);
    let at = in_row(&paint, "c002", "Stage");
    click_at(&mut paint, at);
    paint.click_text("Done");
    let stages = |paint: &PaintDriver| -> Vec<Option<Stage>> {
        list(paint).iter().map(|cut| cut.stage).collect()
    };
    let done = Some(Stage::Done);
    assert_eq!(stages(&paint), [done, done, None]);
    assert_eq!(depth(&paint), depth_now + 1);
    assert!(paint.rect_of("3 cuts, 2 done, length 3+0").is_some());
    paint.command("edit.undo");
    paint.settle(4);
    assert_eq!(stages(&paint), [None; 3]);
    paint.command("edit.redo");
    paint.settle(4);

    // Ctrl takes one out and another in; the tick is for those.
    let at = in_row(&paint, "c001", "No.");
    click_with(&mut paint, at, MORE);
    let at = in_row(&paint, "c003", "No.");
    click_with(&mut paint, at, MORE);
    let at = in_row(&paint, "c003", "Retake");
    click_at(&mut paint, at);
    let retakes =
        |paint: &PaintDriver| -> Vec<bool> { list(paint).iter().map(|cut| cut.retake).collect() };
    assert_eq!(retakes(&paint), [false, true, true]);
    // A tick in a row that is not picked is for that row alone.
    let at = in_row(&paint, "c001", "Retake");
    click_at(&mut paint, at);
    assert_eq!(retakes(&paint), [true, true, true]);
    click_at(&mut paint, at);
    assert_eq!(retakes(&paint), [false, true, true]);

    // Show takes only the retakes, and Copy as Table those.
    let at = shown(&paint, "All").center();
    click_at(&mut paint, at);
    paint.click_text("Retakes");
    assert!(paint.rect_of("2 of 3 cuts, 1 done, length 2+0").is_some());
    let on_screen =
        |paint: &PaintDriver, name: &str| paint.texts.iter().any(|(text, _)| text == name);
    assert!(!on_screen(&paint, "c001") && on_screen(&paint, "c003"));
    let queue = shown(&paint, "Add to Queue...");
    let copy = Pos2::new(queue.right() + 24.0, queue.center().y);
    let copied = copied_by_click(&mut paint, copy).expect("the table");
    let lines: Vec<&str> = copied.lines().collect();
    assert_eq!(lines.len(), 3, "{copied}");
    assert_eq!(lines[0], "No.\tName\tLength\tStage\tRetake\tArtist\tNotes");
    assert!(lines[1].starts_with("2\tc002\t1+0\tDone\t"), "{copied}");
    assert!(lines[2].starts_with("3\tc003\t1+0\t\t"), "{copied}");
}

fn write(paint: &mut PaintDriver, text: &str, end: egui::Key) {
    paint.step(vec![
        key(egui::Key::A, egui::Modifiers::COMMAND),
        egui::Event::Text(text.to_owned()),
    ]);
    paint.step(vec![key(end, egui::Modifiers::NONE)]);
    paint.settle(4);
}

#[test]
fn sue_paint_cut_list_types_names_and_artists_and_drags_and_opens_cuts() {
    let mut paint = episode("paint-cuts-type");
    paint.click_text("New Cut");
    paint.click_text("New Cut");
    let ids: Vec<EntityId> = list(&paint).iter().map(|cut| cut.id).collect();

    // A second click on a picked name types over it.
    let at = shown(&paint, "c002").center();
    click_with(&mut paint, at, egui::Modifiers::NONE);
    click_with(&mut paint, at, egui::Modifiers::NONE);
    paint.settle(30);
    write(&mut paint, "c002 rain", egui::Key::Enter);
    assert_eq!(names(&paint), ["c001", "c002 rain", "c003"]);
    // Escape leaves the name as it was.
    let at = shown(&paint, "c003").center();
    click_with(&mut paint, at, egui::Modifiers::NONE);
    click_with(&mut paint, at, egui::Modifiers::NONE);
    paint.settle(30);
    write(&mut paint, "wrong", egui::Key::Escape);
    assert_eq!(names(&paint), ["c001", "c002 rain", "c003"]);

    // An artist typed in one row is offered in the next.
    let at = in_row(&paint, "c001", "Artist");
    click_at(&mut paint, at);
    write(&mut paint, "Mina", egui::Key::Enter);
    let artists = |paint: &PaintDriver| -> Vec<String> {
        list(paint).into_iter().map(|cut| cut.artist).collect()
    };
    assert_eq!(artists(&paint), ["Mina", "", ""]);

    // The first row dragged under the last one.
    let depth = paint.runtime.engine.history.depth();
    let from = in_row(&paint, "c001", "No.");
    let to = in_row(&paint, "c003", "No.") + egui::vec2(0.0, 16.0);
    paint.drag(from, to, egui::PointerButton::Primary);
    assert_eq!(names(&paint), ["c002 rain", "c003", "c001"]);
    assert_eq!(paint.runtime.engine.history.depth(), depth + 1);
    paint.command("edit.undo");
    paint.settle(4);
    assert_eq!(names(&paint), ["c001", "c002 rain", "c003"]);

    // A double click opens the cut and leaves the list open.
    let at = in_row(&paint, "c003", "No.");
    paint.settle(30);
    click_twice(&mut paint, at);
    assert_eq!(focus(&paint), ids[2]);
    assert!(paint.rect_of("Cut List").is_some());

    // The number of open notes opens the cut and Review.
    let by = sue_paint::review::By {
        author: "Ann",
        date: "2026-12-30",
    };
    let note = sue_paint::review::add(arena(&paint), ids[1], 0, None, by, "Closer").0;
    apply(&mut paint, note);
    let at = in_row(&paint, "c002 rain", "Notes");
    click_at(&mut paint, at);
    paint.settle(6);
    assert_eq!(focus(&paint), ids[1]);
    assert!(paint.rect_of("Closer").is_some(), "{:?}", paint.texts);
}

fn click_twice(paint: &mut PaintDriver, at: Pos2) {
    paint.step(vec![egui::Event::PointerMoved(at)]);
    for pressed in [true, false, true, false] {
        paint.step(vec![primary(at, pressed)]);
    }
    paint.settle(6);
}

fn files(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = walk_files(dir)
        .iter()
        .map(|path| {
            let path = path.strip_prefix(dir).unwrap();
            path.to_string_lossy().replace('\\', "/")
        })
        .collect();
    names.sort();
    names
}

/// The folder picked for the cuts.
fn pick_folder(paint: &mut PaintDriver, folder: &Path) {
    let applet = AppletId::new(sue_paint::ID).unwrap();
    paint.runtime.request(
        ShellRequest::Picked {
            pick: FilePick::open(Some(applet), "anim-cuts", "Folder").folder(),
            path: folder.to_path_buf(),
        },
        &mut NoTextures,
        paint.now,
    );
    paint.settle(2);
}

/// Frames until the Render Queue has made `count` files.
fn finish_queue(paint: &mut PaintDriver, count: usize) {
    let start = Instant::now();
    let done = |paint: &PaintDriver| {
        let done = paint.texts.iter().filter(|(text, _)| text == "Done");
        done.count() == count
    };
    while !done(paint) {
        assert!(
            start.elapsed() < Duration::from_secs(120),
            "the queue ends: {:?}",
            paint.texts
        );
        paint.runtime.transfers.poll();
        paint.settle(1);
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn sue_paint_cut_list_sends_three_cuts_to_the_queue_and_leaves_one_out() {
    let mut paint = episode("paint-cuts-queue");
    paint.click_text("New Cut");
    paint.click_text("New Cut");
    let episode = story::story_of(arena(&paint), focus(&paint)).unwrap();
    let last = list(&paint)[2].id;
    let page = story::add_page(arena(&paint), episode, last, 3).unwrap().0;
    apply(&mut paint, page);
    let ids: Vec<EntityId> = list(&paint).iter().map(|cut| cut.id).collect();
    // Two of one name, one with letters no file may have, one without a
    // timeline.
    for (cut, name) in [(1, "C001"), (2, "rain/2"), (3, "notes")] {
        let edit = cuts::rename(arena(&paint), ids[cut], name).unwrap();
        apply(&mut paint, edit);
    }
    let shorter = sue_paint::anim::edit_timeline(arena(&paint), ids[1], 24, 6).unwrap();
    apply(&mut paint, shorter);

    let folder = paint.root.join("cuts");
    std::fs::create_dir_all(&folder).unwrap();
    // One is there already: it is asked about, once.
    std::fs::write(folder.join("c001.gif"), b"mine").unwrap();
    let ask = |paint: &mut PaintDriver, format: &str| {
        paint.click_text("Add to Queue...");
        paint.click_text(format);
        paint.settle(4);
    };
    ask(&mut paint, "Animated GIF...");
    let says = |paint: &PaintDriver, words: &str| {
        let mut texts = paint.texts.iter();
        texts.any(|(text, _)| text.contains(words))
    };
    assert!(
        says(&paint, "3 cuts, one file for each"),
        "{:?}",
        paint.texts
    );
    assert!(says(&paint, "no timeline: notes"), "{:?}", paint.texts);
    paint.click_text("Add to Queue");
    pick_folder(&mut paint, &folder);
    assert!(says(&paint, "c001.gif"), "{:?}", paint.texts);
    assert_eq!(std::fs::read(folder.join("c001.gif")).unwrap(), b"mine");
    paint.click_text("Replace");
    finish_queue(&mut paint, 3);
    assert_eq!(files(&folder), ["C001 2.gif", "c001.gif", "rain 2.gif"]);
    let frames = |name: &str| {
        let bytes = std::fs::read(folder.join(name)).unwrap();
        // One graphic control block for each picture; pictures that stay
        // the same are held, so only the time is certain.
        let delays: u32 = bytes
            .windows(4)
            .enumerate()
            .filter(|(_, four)| four[..3] == [0x21, 0xF9, 0x04])
            .map(|(at, _)| u32::from(bytes[at + 4]) + 256 * u32::from(bytes[at + 5]))
            .sum();
        delays
    };
    assert_eq!([frames("c001.gif"), frames("C001 2.gif")], [100, 25]);

    // Pictures go into a folder for each cut, a new one the second time.
    for round in 1..=2 {
        ask(&mut paint, "Image Sequence...");
        paint.click_text("Add to Queue");
        pick_folder(&mut paint, &folder.join("frames"));
        finish_queue(&mut paint, 3 + round * 3);
    }
    let made = files(&folder.join("frames"));
    let count = |start: &str| made.iter().filter(|name| name.starts_with(start)).count();
    assert_eq!(
        [count("c001/"), count("C001 2/"), count("rain 2/")],
        [24, 6, 24],
        "{made:?}"
    );
    assert_eq!(made.len(), 2 * (24 + 6 + 24), "{made:?}");
}

#[test]
fn sue_paint_cut_list_queues_movies_of_cuts_with_and_without_sound() {
    let mut paint = episode("paint-cuts-movie");
    // The second cut gets the sound: its dialog is the one that asks.
    paint.click_text("New Cut");
    let ids: Vec<EntityId> = list(&paint).iter().map(|cut| cut.id).collect();
    let at = in_row(&paint, "c002", "No.");
    paint.settle(30);
    click_twice(&mut paint, at);
    assert_eq!(focus(&paint), ids[1]);
    paint.command("window.cuts");
    paint.settle(4);
    walk(&mut paint);
    paint.command("window.cuts");
    paint.settle(6);
    let folder = paint.root.join("movies");
    std::fs::create_dir_all(&folder).unwrap();
    paint.click_text("Add to Queue...");
    paint.click_text("Movie...");
    paint.settle(4);
    let shown = "The numbers below are those of c002.";
    assert!(
        paint.texts.iter().any(|(text, _)| text.contains(shown)),
        "{:?}",
        paint.texts
    );
    paint.click_text("Add to Queue");
    pick_folder(&mut paint, &folder);
    finish_queue(&mut paint, 2);
    let mp4 = sue_platform::movie::mp4_available();
    let (extension, track): (&str, &[u8]) = if mp4 {
        ("mp4", b"soun")
    } else {
        ("avi", b"auds")
    };
    let sounds = ["c001", "c002"].map(|name| {
        let bytes = std::fs::read(folder.join(format!("{name}.{extension}"))).unwrap();
        bytes.windows(4).any(|four| four == track)
    });
    assert_eq!(sounds, [false, true]);
    assert_eq!(files(&folder).len(), 2);

    // The whole episode as one movie, named after the story, with a sound
    // track though its first cut has none.
    let film = paint.root.join("film");
    std::fs::create_dir_all(&film).unwrap();
    paint.click_text("Add to Queue...");
    paint.click_text("Movie...");
    paint.settle(4);
    paint.click_text("One movie");
    paint.settle(2);
    let shown = "2 cuts, one after another in one movie of 00:00:0";
    assert!(
        paint.texts.iter().any(|(text, _)| text.contains(shown)),
        "{:?}",
        paint.texts
    );
    paint.click_text("Add to Queue");
    pick_folder(&mut paint, &film);
    finish_queue(&mut paint, 3);
    let story = story::story_of(arena(&paint), ids[0]).unwrap();
    let name = arena(&paint).get_by_id(story).unwrap().name().to_owned();
    assert_eq!(files(&film), [format!("{name}.{extension}")]);
    let bytes = std::fs::read(film.join(format!("{name}.{extension}"))).unwrap();
    assert!(bytes.windows(4).any(|four| four == track));
}

/// The time a frame takes, the quickest of `count`, in milliseconds: what
/// else the machine does at the same time only makes one slower.
fn frame_time(
    paint: &mut PaintDriver,
    count: usize,
    events: impl Fn(usize) -> Vec<egui::Event>,
) -> f64 {
    (0..count)
        .map(|index| {
            let events = events(index);
            let start = Instant::now();
            paint.step(events);
            start.elapsed().as_secs_f64() * 1000.0
        })
        .fold(f64::INFINITY, f64::min)
}

/// An episode of `count` cuts with the Cut List open.
fn long_episode(tag: &str, count: usize) -> PaintDriver {
    let mut paint = episode(tag);
    let first = focus(&paint);
    let engine = &mut paint.runtime.engine;
    let (mut edit, book) = story::begin(&engine.world.arena, first);
    edit.apply(&mut engine.world.arena).unwrap();
    for index in 1..count {
        let arena = &mut engine.world.arena;
        let (mut edit, page) = story::add_page(arena, book, first, index).unwrap();
        edit.apply(arena).unwrap();
        let mut timeline = sue_paint::anim::new_timeline(arena, page, 24, 24 + index as u32 % 60);
        timeline.apply(arena).unwrap();
        let mut named = sue_core::txn::Rename::new(page, format!("c{:03}", index + 1));
        named.apply(arena).unwrap();
        if index % 3 == 0 {
            cuts::set_retake(arena, &[page], true)
                .unwrap()
                .apply(arena)
                .unwrap();
        }
    }
    paint.settle(30);
    paint
}

/// 300 cuts take a frame no longer than 12 do: only the rows on screen are
/// laid out, and the list is read once for each change.
#[test]
fn sue_paint_cut_list_of_300_cuts_scrolls_and_filters_without_a_stutter() {
    let mut few = long_episode("paint-cuts-few", 12);
    let mut many = long_episode("paint-cuts-many", 300);
    assert!(
        many.rect_of("300 cuts, 0 done, length 668+18").is_some(),
        "{:?}",
        many.texts
    );
    let wheel = |at: Pos2| {
        move |_: usize| {
            vec![
                egui::Event::PointerMoved(at),
                egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: egui::vec2(0.0, -90.0),
                    modifiers: egui::Modifiers::NONE,
                    phase: egui::TouchPhase::Move,
                    source: egui::MouseWheelSource::Wheel,
                },
            ]
        }
    };
    let row = in_row(&many, "c003", "No.");
    let still = [&mut few, &mut many].map(|paint| frame_time(paint, 40, |_| Vec::new()));
    let scrolled = [&mut few, &mut many].map(|paint| frame_time(paint, 40, wheel(row)));
    // The tabs over the canvas have the cuts' names too.
    let head = many.rect_of("Cut List").unwrap().bottom();
    let rows: Vec<&str> = many
        .texts
        .iter()
        .filter(|(text, rect)| text.len() == 4 && text.starts_with('c') && rect.top() > head)
        .map(|(text, _)| text.as_str())
        .collect();
    assert!((8..30).contains(&rows.len()), "{rows:?}");
    assert!(!rows.contains(&"c003"), "it scrolled: {rows:?}");
    // The frame after a change reads the list again.
    let cut = list(&many)[0].id;
    let changed = (0..5)
        .map(|at| {
            let edit = cuts::set_retake(arena(&many), &[cut], at % 2 == 0).unwrap();
            let engine = &mut many.runtime.engine;
            let edit = sue_wm::ArenaEdit(edit);
            engine.history.apply(&mut engine.world, edit).unwrap();
            frame_time(&mut many, 1, |_| Vec::new())
        })
        .fold(0.0, f64::max);
    let at = shown(&many, "All").center();
    click_at(&mut many, at);
    many.click_text("Retakes");
    let says: Vec<&str> = many
        .texts
        .iter()
        .filter(|(text, _)| text.contains(" cuts"))
        .map(|(text, _)| text.as_str())
        .collect();
    assert_eq!(says, ["100 of 300 cuts, 0 done, length 218+18"]);
    let start = Instant::now();
    let lone = cuts::alone(arena(&many), cut);
    let alone = start.elapsed().as_secs_f64() * 1000.0;
    assert_eq!(
        cuts::cuts(&lone, story::story_of(&lone, cut).unwrap()).len(),
        1
    );
    println!(
        "a frame with 12 and 300 cuts: still {still:.1?} ms, scrolled {scrolled:.1?} ms; \
         after a change {changed:.1} ms; one of them alone for the queue {alone:.0} ms"
    );
    // 25 times as many cuts.
    assert!(still[1] < still[0] * 2.0 + 5.0, "{still:?}");
    assert!(scrolled[1] < scrolled[0] * 2.0 + 5.0, "{scrolled:?}");
}
