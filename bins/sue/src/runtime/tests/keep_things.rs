//! Save My Things, driven through real frames: the step before an update
//! (what there is, where it goes, Save, Update Without Saving, Back), the
//! same by itself, and what ends up in the folder.

use super::*;

fn release() -> sue_platform::update::Release {
    sue_platform::update::Release {
        tag: "v9.9.9".to_owned(),
        name: "Sue 9.9.9".to_owned(),
        notes: "- A better brush.".to_owned(),
        page: "https://example.com/releases/v9.9.9".to_owned(),
        assets: Vec::new(),
        published: None,
    }
}

fn shows(paint: &PaintDriver, text: &str) -> bool {
    paint.texts.iter().any(|(found, _)| found.contains(text))
}

/// The home folder of a test, with Documents and Downloads in it.
fn home(paint: &PaintDriver) -> PathBuf {
    let home = paint.runtime.engine.paths.home_dir.clone();
    for name in ["Documents", "Downloads"] {
        std::fs::create_dir_all(home.join(name)).unwrap();
    }
    home
}

/// Offers to save, as the update's own button does.
fn offer(paint: &mut PaintDriver, updating: bool) {
    let now = paint.now;
    paint.runtime.offer_to_keep(updating, &mut NoTextures, now);
    paint.settle(8);
}

/// Frames until the copy is written.
fn until_kept(paint: &mut PaintDriver) {
    let start = Instant::now();
    while paint.runtime.keep_job.is_some() {
        assert!(start.elapsed() < Duration::from_secs(120), "it is written");
        paint.runtime.transfers.poll();
        paint.step(Vec::new());
        std::thread::sleep(Duration::from_millis(2));
    }
    paint.settle(8);
}

fn names(folder: &std::path::Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(folder)
        .unwrap_or_else(|error| panic!("{}: {error}", folder.display()))
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

fn folder_name() -> String {
    format!("Saved from Sue {}", sue_core::SUE_VERSION)
}

/// Save and Update: the open drawing and a project go into a new folder
/// in Documents, as projects and as `.clip`, and the update goes on by
/// itself.
#[test]
fn an_update_offers_to_save_everything_first() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let mut paint = PaintDriver::new("keep-update");
    let home = home(&paint);
    let project = paint.root.join("Lighthouse.sue");
    paint.runtime.save_project_to(&project).unwrap();
    // Drawn on since, and nobody saved it.
    paint.drag(
        Pos2::new(600.0, 380.0),
        Pos2::new(760.0, 460.0),
        egui::PointerButton::Primary,
    );
    paint.runtime.updater_mut().offer(release());
    offer(&mut paint, true);
    for text in [
        "Save your things first?",
        "Projects (1)",
        "Unsaved work (1)",
        "Save and Update",
        "Update Without Saving",
        "Other Folder",
    ] {
        assert!(shows(&paint, text), "{text}: {:?}", paint.texts);
    }
    let into = home.join("Documents");
    assert!(
        shows(&paint, &into.display().to_string()),
        "{:?}",
        paint.texts
    );
    paint.click_text("Save and Update");
    until_kept(&mut paint);

    let folder = into.join(folder_name());
    assert_eq!(
        names(&folder),
        [
            "About this folder.txt",
            "Projects",
            "Settings",
            "Unsaved work"
        ]
    );
    for group in ["Projects", "Unsaved work"] {
        assert_eq!(
            names(&folder.join(group)),
            ["Lighthouse.clip", "Lighthouse.sue"],
            "{group}"
        );
    }
    assert!(
        folder
            .join("Settings")
            .join("Sue settings.suerice")
            .is_file()
    );
    // The unsaved copy is the work as it is now, the project is untouched.
    let now = SueFile::from_bytes(
        &std::fs::read(folder.join("Unsaved work").join("Lighthouse.sue")).unwrap(),
    )
    .unwrap()
    .arena(&sue_model::registry())
    .unwrap();
    let live = &paint.runtime.engine.world.arena;
    assert_eq!(now.iter().count(), live.iter().count());
    assert_eq!(
        std::fs::read(folder.join("Projects").join("Lighthouse.sue")).unwrap(),
        std::fs::read(&project).unwrap()
    );
    assert_ne!(
        std::fs::read(folder.join("Unsaved work").join("Lighthouse.clip")).unwrap(),
        std::fs::read(folder.join("Projects").join("Lighthouse.clip")).unwrap()
    );
    // The step is over and the update has its turn (this release has
    // nothing to download, so the card is back).
    assert!(
        !shows(&paint, "Save your things first?"),
        "{:?}",
        paint.texts
    );
    assert!(shows(&paint, "Sue 9.9.9 is out"), "{:?}", paint.texts);
    let _ = std::fs::remove_dir_all(&paint.root);
}

/// Back returns to the release, and Update Without Saving writes nothing.
#[test]
fn an_update_can_go_on_without_saving() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let mut paint = PaintDriver::new("keep-skip");
    let home = home(&paint);
    paint.runtime.updater_mut().offer(release());
    for answer in ["Back", "Update Without Saving"] {
        offer(&mut paint, true);
        assert!(
            shows(&paint, "Save your things first?"),
            "{:?}",
            paint.texts
        );
        paint.click_text(answer);
        paint.settle(8);
        assert!(
            !shows(&paint, "Save your things first?"),
            "{:?}",
            paint.texts
        );
        assert!(shows(&paint, "Sue 9.9.9 is out"), "{:?}", paint.texts);
    }
    assert_eq!(names(&home.join("Documents")), Vec::<String>::new());
    let _ = std::fs::remove_dir_all(&paint.root);
}

/// Save My Things by itself, into a folder the person picks; then Close
/// puts the card away.
#[test]
fn things_go_into_a_folder_of_ones_own_choice() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let mut paint = PaintDriver::new("keep-other");
    home(&paint);
    // From its own button in Settings, General.
    paint.runtime.request(
        ShellRequest::OpenSettings(Some("general".to_owned())),
        &mut NoTextures,
        paint.now,
    );
    paint.settle(8);
    paint.step(vec![egui::Event::PointerMoved(Pos2::new(800.0, 600.0))]);
    for _ in 0..12 {
        paint.step(vec![egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, -120.0),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
            modifiers: egui::Modifiers::NONE,
        }]);
    }
    paint.settle(20);
    assert!(
        shows(&paint, "copies your projects, brushes and materials"),
        "{:?}",
        paint.texts
    );
    paint.click_text("Save My Things...");
    paint.settle(8);
    paint.step(vec![key(egui::Key::Escape, egui::Modifiers::NONE)]);
    paint.settle(20);
    assert!(shows(&paint, "Save My Things"), "{:?}", paint.texts);
    assert!(!shows(&paint, "Update Without Saving"), "{:?}", paint.texts);
    paint.click_text("Other Folder");
    paint.settle(4);
    let pick = paint
        .runtime
        .pending_pick()
        .expect("it asks for a folder")
        .clone();
    assert!(pick.folders && pick.requester.is_none());
    let chosen = paint.root.join("USB stick");
    let now = paint.now;
    assert!(paint.runtime.answer_pick(&chosen, &mut NoTextures, now));
    paint.settle(8);
    assert!(shows(&paint, "USB stick"), "{:?}", paint.texts);
    paint.click_text("Save");
    until_kept(&mut paint);
    assert!(shows(&paint, "Your things are saved"), "{:?}", paint.texts);
    assert!(shows(&paint, "Show Folder"), "{:?}", paint.texts);
    assert_eq!(names(&chosen), [folder_name()]);
    paint.click_text("Close");
    paint.settle(8);
    assert!(!shows(&paint, "Your things are saved"), "{:?}", paint.texts);
    let _ = std::fs::remove_dir_all(&paint.root);
}

/// When something could not be saved the update waits and names it.
#[test]
fn an_update_waits_when_something_was_not_saved() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let mut paint = PaintDriver::new("keep-partly");
    home(&paint);
    paint.runtime.updater_mut().offer(release());
    offer(&mut paint, true);
    let folder = paint.root.join("copy");
    paint
        .runtime
        .updater_mut()
        .kept(Ok(sue_wm::keepsakes::Saved {
            folder,
            files: 3,
            left: vec!["Night train: the disk is full".to_owned()],
        }));
    paint.settle(8);
    for text in [
        "Saved, but not everything",
        "Night train: the disk is full",
        "Update Now",
    ] {
        assert!(shows(&paint, text), "{text}: {:?}", paint.texts);
    }
    paint.click_text("Back");
    paint.settle(8);
    // A folder that cannot be made says why and lets one try again.
    offer(&mut paint, true);
    paint
        .runtime
        .updater_mut()
        .kept(Err("Access is denied.".to_owned()));
    paint.settle(8);
    assert!(shows(&paint, "Access is denied."), "{:?}", paint.texts);
    paint.click_text("Try Again");
    paint.settle(8);
    assert!(shows(&paint, "Save and Update"), "{:?}", paint.texts);
    let _ = std::fs::remove_dir_all(&paint.root);
}

/// Stop goes back to the question and leaves no folder.
#[test]
fn stop_takes_the_unfinished_folder_away() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let mut paint = PaintDriver::new("keep-stop");
    let documents = home(&paint).join("Documents");
    offer(&mut paint, false);
    let now = paint.now;
    paint
        .runtime
        .keep_in(documents.clone(), &mut NoTextures, now);
    // What Stop does, before the job can have packed the picture.
    paint.runtime.updater_mut().keep_stopping();
    paint.runtime.stop_keeping();
    until_kept(&mut paint);
    assert!(shows(&paint, "A new folder in"), "{:?}", paint.texts);
    assert_eq!(names(&documents), Vec::<String>::new());
    let _ = std::fs::remove_dir_all(&paint.root);
}

/// Closing Sue while the copy is written leaves no half of one.
#[test]
fn closing_sue_stops_the_copy() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let mut paint = PaintDriver::new("keep-close");
    let documents = home(&paint).join("Documents");
    offer(&mut paint, false);
    let now = paint.now;
    paint
        .runtime
        .keep_in(documents.clone(), &mut NoTextures, now);
    paint.runtime.shutdown();
    assert!(paint.runtime.keep_job.is_none());
    for name in names(&documents) {
        assert!(
            documents.join(name).join("About this folder.txt").is_file(),
            "a copy that is there is a whole one"
        );
    }
    let _ = std::fs::remove_dir_all(&paint.root);
}
