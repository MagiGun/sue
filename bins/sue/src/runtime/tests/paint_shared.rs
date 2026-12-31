//! Two Sues in one shared folder: who has a page open, saves that cross,
//! what a broken file or a computer that vanished does, and going back.

use super::save::{paint, with_picture};
use super::*;
use sue_core::ReversibleTransaction;
use sue_paint::{doc, story};
use sue_rice::RiceValue;
use sue_wm::shared::{SharedAsk, SharedFolder};

/// A folder of its own, taken away at the end.
struct Folder(PathBuf);

impl Folder {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("sue-together-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn page(&self, name: &str) -> PathBuf {
        self.0.join(format!("{name}.sue"))
    }

    fn names(&self) -> Vec<String> {
        let folder = SharedFolder::at(&self.0).unwrap();
        let pages = folder.pages().unwrap();
        pages.into_iter().map(|page| page.name).collect()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn sue(person: &str) -> PaintDriver {
    let mut driver = PaintDriver::new(&format!("shared-{person}-{}", rand_tag()));
    let rice = &mut driver.runtime.engine.world.rice;
    rice.set("general.your_name", RiceValue::Text(person.to_owned()))
        .unwrap();
    driver
}

/// Each Sue of each test in a home of its own.
fn rand_tag() -> usize {
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

/// `minutes` go by for one Sue: its timer runs, and what it looks at is
/// waited for. Returns everything that was on screen meanwhile.
fn wait(driver: &mut PaintDriver, minutes: u32) -> Vec<String> {
    let mut seen = Vec::new();
    for _ in 0..=minutes {
        driver.runtime.timer(&mut NoTextures, driver.now);
        let start = Instant::now();
        while driver.runtime.together.busy() {
            assert!(start.elapsed() < Duration::from_secs(60), "a look ends");
            std::thread::sleep(Duration::from_millis(2));
            driver.now += Duration::from_millis(110);
            driver.runtime.timer(&mut NoTextures, driver.now);
        }
        driver.settle(2);
        seen.extend(driver.texts.iter().map(|(text, _)| text.clone()));
        driver.now += Duration::from_secs(60);
    }
    seen
}

fn open(driver: &mut PaintDriver, page: &std::path::Path) {
    let now = driver.now;
    driver.runtime.open_path(page, &mut NoTextures, now);
    driver.settle(6);
}

fn ask(driver: &mut PaintDriver, ask: SharedAsk) {
    let now = driver.now;
    driver
        .runtime
        .request(ShellRequest::Shared(ask), &mut NoTextures, now);
    wait(driver, 0);
    driver.settle(6);
}

/// Whether some piece of text on screen holds all of `words`.
fn says(driver: &PaintDriver, words: &[&str]) -> bool {
    driver
        .texts
        .iter()
        .any(|(text, _)| words.iter().all(|word| text.contains(word)))
}

/// The shades of the squares painted at `at` in the file at `path`.
fn squares(path: &std::path::Path, at: &[u32]) -> Vec<u8> {
    let bytes = std::fs::read(path).unwrap();
    let file = SueFile::from_bytes(&bytes).unwrap();
    let arena = file.arena(&sue_model::registry()).unwrap();
    let picture = arena
        .iter()
        .map(|(_, entity)| entity)
        .find(|entity| sue_model::picture::is_picture(entity))
        .unwrap()
        .id();
    let raster = doc::layers(&arena, picture)
        .iter()
        .find_map(|layer| doc::raster(&arena, layer.id).cloned())
        .unwrap();
    let bytes = raster.bytes().unwrap();
    at.iter()
        .map(|at| bytes[(*at as usize * raster.width() as usize + *at as usize) * 4])
        .collect()
}

/// A shared folder with one page, which `ann` made and has open.
fn begun(folder: &Folder, ann: &mut PaintDriver) -> PathBuf {
    let page = folder.page("Page 003");
    paint(&mut ann.runtime, 10, 50);
    ann.runtime.save_project_to(&page).unwrap();
    ask(ann, SharedAsk::Begin(folder.0.clone()));
    ann.runtime.shell.close_shared();
    wait(ann, 0);
    page
}

fn save(driver: &mut PaintDriver) {
    driver.runtime.save_project(false);
    driver.runtime.finish_jobs_now();
    driver.settle(4);
}

#[test]
fn the_second_person_is_asked_and_both_drawings_stay() {
    let folder = Folder::new("two");
    let (mut ann, mut bob) = (sue("Ann"), sue("Bob"));
    let page = begun(&folder, &mut ann);

    // Bob is asked before the page opens, and may leave it.
    open(&mut bob, &page);
    assert!(says(&bob, &["Ann", "Page 003"]), "{:?}", bob.texts);
    assert_eq!(bob.runtime.project(), None);
    bob.click_text("Cancel");
    assert_eq!(bob.runtime.project(), None);
    open(&mut bob, &page);
    bob.click_text("Open Anyway");
    assert_eq!(bob.runtime.project(), Some(page.as_path()));
    // Ann learns of it, once.
    wait(&mut bob, 0);
    let told = |seen: &[String]| seen.iter().any(|text| text.contains("Bob on "));
    assert!(told(&wait(&mut ann, 1)));
    assert_eq!(ann.runtime.together.told.len(), 1);
    wait(&mut bob, 3);
    wait(&mut ann, 3);
    assert_eq!(ann.runtime.together.told.len(), 1);

    paint(&mut ann.runtime, 40, 100);
    paint(&mut bob.runtime, 80, 200);
    save(&mut ann);
    assert_eq!(ann.runtime.project(), Some(page.as_path()));
    save(&mut bob);
    let copy = folder.page("Page 003 (Bob)");
    assert_eq!(bob.runtime.project(), Some(copy.as_path()));
    assert!(says(&bob, &["Ann", "Page 003 (Bob)"]), "{:?}", bob.texts);
    assert_eq!(squares(&page, &[10, 40, 80]), [50, 100, 0]);
    assert_eq!(squares(&copy, &[10, 40, 80]), [50, 0, 200]);

    // Each goes on in their own file.
    paint(&mut ann.runtime, 120, 110);
    paint(&mut bob.runtime, 120, 210);
    save(&mut bob);
    save(&mut ann);
    assert_eq!(squares(&page, &[40, 80, 120]), [100, 0, 110]);
    assert_eq!(squares(&copy, &[40, 80, 120]), [0, 200, 210]);
    assert_eq!(folder.names(), ["Page 003", "Page 003 (Bob)"]);
    // An hour later there is still nothing more in the folder.
    wait(&mut ann, 5);
    wait(&mut bob, 5);
    assert_eq!(folder.names(), ["Page 003", "Page 003 (Bob)"]);
}

#[test]
fn a_save_under_way_never_goes_over_one_that_was_faster() {
    let folder = Folder::new("cross");
    let (mut ann, mut bob) = (sue("Ann"), sue("Bob"));
    let page = begun(&folder, &mut ann);
    open(&mut bob, &page);
    bob.click_text("Open Anyway");
    paint(&mut ann.runtime, 40, 100);
    paint(&mut bob.runtime, 80, 200);
    // Bob's save has begun and waits; two more are asked for meanwhile.
    let (go, gate) = std::sync::mpsc::channel();
    bob.runtime.save_gate = Some(gate);
    bob.runtime.start_save(&page);
    paint(&mut bob.runtime, 120, 210);
    bob.runtime.start_save(&page);
    save(&mut ann);
    go.send(()).unwrap();
    bob.runtime.finish_jobs_now();
    let copy = folder.page("Page 003 (Bob)");
    assert_eq!(squares(&page, &[40, 80, 120]), [100, 0, 0]);
    assert_eq!(squares(&copy, &[40, 80, 120]), [0, 200, 210]);
    assert_eq!(folder.names(), ["Page 003", "Page 003 (Bob)"]);
    assert_eq!(bob.runtime.project(), Some(copy.as_path()));
}

#[test]
fn half_a_page_is_neither_opened_nor_saved_over() {
    let folder = Folder::new("half");
    let (mut ann, mut bob) = (sue("Ann"), sue("Bob"));
    let page = begun(&folder, &mut ann);
    paint(&mut ann.runtime, 40, 100);
    save(&mut ann);
    // The folder brings only half of somebody's newer page.
    let whole = std::fs::read(&page).unwrap();
    std::fs::write(&page, &whole[..whole.len() / 2]).unwrap();
    paint(&mut ann.runtime, 80, 200);
    save(&mut ann);
    let copy = folder.page("Page 003 (Ann)");
    assert_eq!(ann.runtime.project(), Some(copy.as_path()));
    assert_eq!(squares(&copy, &[40, 80]), [100, 200]);
    assert_eq!(std::fs::read(&page).unwrap(), whole[..whole.len() / 2]);

    // Bob cannot open it, and finds what it was among its versions.
    ask(&mut bob, SharedAsk::Begin(folder.0.clone()));
    assert!(says(&bob, &["Still copying"]), "{:?}", bob.texts);
    ask(&mut bob, SharedAsk::Earlier(page.clone()));
    let versions = SharedFolder::at(&folder.0).unwrap().earlier(&page).unwrap();
    assert_eq!(squares(&versions[0].path, &[40]), [100]);
    ask(
        &mut bob,
        SharedAsk::GoBack {
            page: page.clone(),
            version: versions[0].path.clone(),
        },
    );
    assert_eq!(bob.runtime.project(), Some(page.as_path()));
    paint(&mut bob.runtime, 120, 220);
    save(&mut bob);
    assert_eq!(bob.runtime.project(), Some(page.as_path()));
    assert_eq!(squares(&page, &[40, 120]), [100, 220]);
}

#[test]
fn a_full_disk_loses_nothing_and_the_next_save_works() {
    let folder = Folder::new("full");
    let mut ann = sue("Ann");
    let page = begun(&folder, &mut ann);
    let before = std::fs::read(&page).unwrap();
    paint(&mut ann.runtime, 40, 100);
    ann.runtime.fail_save_after = Some(200);
    save(&mut ann);
    assert_eq!(std::fs::read(&page).unwrap(), before);
    ann.runtime.fail_save_after = None;
    save(&mut ann);
    assert_eq!(ann.runtime.project(), Some(page.as_path()));
    assert_eq!(squares(&page, &[10, 40]), [50, 100]);
}

#[test]
fn a_computer_that_vanished_is_forgotten_whatever_its_clock_said() {
    for hours in [-7, 0, 7] {
        let folder = Folder::new(&format!("vanished{hours}"));
        let (mut ann, mut bob) = (sue("Ann"), sue("Bob"));
        ann.runtime.together.clock_off = hours * 3_600;
        let page = begun(&folder, &mut ann);
        wait(&mut ann, 3);
        ask(&mut bob, SharedAsk::Begin(folder.0.clone()));
        // Ann's file is there, and its last beat is minutes old.
        assert!(says(&bob, &["Ann has it open"]), "{hours}: {:?}", bob.texts);
        // Ann's computer is gone from here on; Bob's window stays open.
        wait(&mut bob, 11);
        assert!(
            !says(&bob, &["Ann has it open"]),
            "{hours}: {:?}",
            bob.texts
        );
        bob.runtime.shell.close_shared();
        open(&mut bob, &page);
        assert_eq!(bob.runtime.project(), Some(page.as_path()), "nothing asked");
        // Ann is back, and nothing of Ann's was lost.
        paint(&mut bob.runtime, 80, 200);
        save(&mut bob);
        paint(&mut ann.runtime, 40, 100);
        save(&mut ann);
        assert_eq!(squares(&page, &[40, 80]), [0, 200]);
        assert_eq!(squares(&folder.page("Page 003 (Ann)"), &[40, 80]), [100, 0]);
    }
}

#[test]
fn what_a_crash_left_unsaved_goes_beside_what_somebody_saved_since() {
    let folder = Folder::new("crash");
    let page = folder.page("Page 003");
    let named = |runtime: &mut Runtime| {
        let rice = &mut runtime.engine.world.rice;
        rice.set("general.your_name", RiceValue::Text("Ann".to_owned()))
            .unwrap();
    };
    let (mut ann, ann_root) = with_picture("shared-crash", true);
    named(&mut ann);
    SharedFolder::begin(&folder.0).unwrap();
    paint(&mut ann, 10, 50);
    ann.save_project_to(&page).unwrap();
    let now = Instant::now();
    ann.follow_shared(now);
    paint(&mut ann, 40, 100);
    ann.autosave();
    ann.wait_jobs();
    let data = ann.engine.paths.data_dir.clone();
    drop(ann);

    // Bob goes on with the page meanwhile.
    let mut bob = sue("Bob");
    open(&mut bob, &page);
    paint(&mut bob.runtime, 80, 200);
    save(&mut bob);
    assert_eq!(squares(&page, &[10, 40, 80]), [50, 0, 200]);

    let (mut next, next_root) = runtime("shared-crash-next");
    next.engine.paths.data_dir = data;
    let mut next = next.remembering(true);
    named(&mut next);
    let kept = next.work.unsaved().next().unwrap().id.clone();
    next.recover(&kept, &mut NoTextures, now);
    assert_eq!(next.project(), Some(page.as_path()));
    next.save_project(false);
    next.finish_jobs_now();
    let copy = folder.page("Page 003 (Ann)");
    assert_eq!(next.project(), Some(copy.as_path()));
    assert_eq!(squares(&page, &[10, 40, 80]), [50, 0, 200]);
    assert_eq!(squares(&copy, &[10, 40, 80]), [50, 100, 0]);
    let _ = std::fs::remove_dir_all(ann_root);
    let _ = std::fs::remove_dir_all(next_root);
}

#[test]
fn leaving_a_page_lets_go_of_it() {
    let folder = Folder::new("leave");
    let (mut ann, mut bob) = (sue("Ann"), sue("Bob"));
    let page = begun(&folder, &mut ann);
    let elsewhere = ann.root.join("My own.sue");
    std::fs::create_dir_all(&ann.root).unwrap();
    ann.runtime.save_project_to(&elsewhere).unwrap();
    wait(&mut ann, 0);
    open(&mut bob, &page);
    assert_eq!(bob.runtime.project(), Some(page.as_path()));
    wait(&mut bob, 0);
    // A file that left the folder says nothing of it any more.
    let own = SueFile::from_bytes(&std::fs::read(&elsewhere).unwrap()).unwrap();
    assert_eq!(sue_wm::shared::Saved::of(&own), None);
    let open_dir = folder.0.join(sue_wm::shared::HOME).join("open");
    assert_eq!(std::fs::read_dir(&open_dir).unwrap().count(), 1);
    bob.runtime.shutdown();
    assert_eq!(std::fs::read_dir(&open_dir).unwrap().count(), 0);
}

#[test]
fn the_window_is_there_at_once_and_turns_to_the_last_shared_folder() {
    let folder = Folder::new("last");
    let mut ann = sue("Ann");
    let window = |ann: &mut PaintDriver| {
        let now = ann.now;
        let ask = ShellRequest::Shared(SharedAsk::Window);
        ann.runtime.request(ask, &mut NoTextures, now);
        ann.settle(2);
    };
    // No shared folder yet: it asks for one, and goes on asking.
    window(&mut ann);
    assert!(ann.rect_of("Choose Folder...").is_some());
    wait(&mut ann, 0);
    assert!(ann.runtime.shell.shared_wants_folder());
    ann.runtime.shell.close_shared();

    begun(&folder, &mut ann);
    let elsewhere = ann.root.join("My own.sue");
    std::fs::create_dir_all(&ann.root).unwrap();
    ann.runtime.save_project_to(&elsewhere).unwrap();
    wait(&mut ann, 0);
    window(&mut ann);
    wait(&mut ann, 0);
    assert_eq!(ann.runtime.shell.shared_root(), Some(folder.0.as_path()));
    assert!(ann.rect_of("Page 003").is_some(), "{:?}", ann.texts);

    // Closed before the folder was found, it does not come back.
    ann.runtime.shell.close_shared();
    window(&mut ann);
    ann.runtime.shell.close_shared();
    wait(&mut ann, 0);
    assert_eq!(ann.runtime.shell.shared_root(), None);
}

#[test]
fn a_newer_page_is_told_of_and_one_goes_back_to_an_older_one() {
    let folder = Folder::new("newer");
    let (mut ann, mut bob) = (sue("Ann"), sue("Bob"));
    let page = begun(&folder, &mut ann);
    open(&mut bob, &page);
    bob.click_text("Open Anyway");
    paint(&mut ann.runtime, 40, 100);
    save(&mut ann);
    wait(&mut bob, 1);
    // Bob has drawn nothing yet, and opens Ann's.
    bob.click_text("Open the New One");
    paint(&mut bob.runtime, 80, 200);
    save(&mut bob);
    assert_eq!(bob.runtime.project(), Some(page.as_path()));
    assert_eq!(squares(&page, &[10, 40, 80]), [50, 100, 200]);

    // Ann looks at what was there before, with pictures.
    ask(&mut ann, SharedAsk::Window);
    assert!(ann.rect_of("Page 003").is_some(), "{:?}", ann.texts);
    let versions = SharedFolder::at(&folder.0).unwrap().earlier(&page).unwrap();
    assert_eq!(squares(&versions[0].path, &[40, 80]), [100, 0]);
    assert!(versions.iter().all(|one| {
        let bytes = std::fs::read(&one.path).unwrap();
        sue_wm::files::thumbs::preview(&bytes, 64).is_some()
    }));
    let old = versions.last().unwrap();
    assert_eq!(squares(&old.path, &[10, 40, 80]), [50, 0, 0]);
    ask(
        &mut ann,
        SharedAsk::GoBack {
            page: page.clone(),
            version: old.path.clone(),
        },
    );
    // Shown, not saved yet: the page is Bob's until Ann saves.
    assert_eq!(squares(&page, &[80]), [200]);
    assert_ne!(
        ann.runtime.saved_at,
        Some(ann.runtime.engine.world.arena.revision())
    );
    save(&mut ann);
    assert_eq!(squares(&page, &[10, 40, 80]), [50, 0, 0]);
    let versions = SharedFolder::at(&folder.0).unwrap().earlier(&page).unwrap();
    assert_eq!(squares(&versions[0].path, &[40, 80]), [100, 200]);
    assert_eq!(folder.names(), ["Page 003"]);
}

#[test]
fn a_page_stays_shared_when_the_folder_loses_its_own_part_and_a_copy_does_not() {
    let folder = Folder::new("part");
    let (mut ann, mut bob) = (sue("Ann"), sue("Bob"));
    let page = begun(&folder, &mut ann);
    open(&mut bob, &page);
    bob.click_text("Open Anyway");
    std::fs::remove_dir_all(folder.0.join(sue_wm::shared::HOME)).unwrap();
    paint(&mut ann.runtime, 40, 100);
    save(&mut ann);
    paint(&mut bob.runtime, 80, 200);
    save(&mut bob);
    assert_eq!(folder.names(), ["Page 003", "Page 003 (Bob)"]);
    wait(&mut ann, 5);
    assert_eq!(folder.names(), ["Page 003", "Page 003 (Bob)"]);

    // The whole folder is gone, as with a drive that was pulled out: the
    // save fails, says so, and works again when it is back.
    let away = folder.0.with_extension("away");
    std::fs::rename(&folder.0, &away).unwrap();
    std::fs::write(&folder.0, b"no folder").unwrap();
    paint(&mut ann.runtime, 120, 110);
    save(&mut ann);
    assert!(says(&ann, &["Page 003"]), "{:?}", ann.texts);
    assert_ne!(
        ann.runtime.saved_at,
        Some(ann.runtime.engine.world.arena.revision())
    );
    std::fs::remove_file(&folder.0).unwrap();
    std::fs::rename(&away, &folder.0).unwrap();
    save(&mut ann);
    assert_eq!(squares(&page, &[40, 80, 120]), [100, 0, 110]);
    assert_eq!(folder.names(), ["Page 003", "Page 003 (Bob)"]);

    // Copied to a folder of one's own, it is a file like any other.
    let own = Folder::new("own");
    let copy = own.page("Page 003");
    std::fs::copy(&page, &copy).unwrap();
    open(&mut bob, &copy);
    assert_eq!(bob.runtime.project(), Some(copy.as_path()));
    paint(&mut bob.runtime, 160, 90);
    save(&mut bob);
    assert_eq!(squares(&copy, &[120, 160]), [110, 90]);
    assert!(SharedFolder::at(&own.0).is_none());
    let file = SueFile::from_bytes(&std::fs::read(&copy).unwrap()).unwrap();
    assert_eq!(sue_wm::shared::Saved::of(&file), None);
}

/// The first picture of an arena, its color depth and the layer the tests
/// paint on.
fn deep_layer(arena: &sue_core::Arena) -> (bool, sue_core::RasterTile2D) {
    let picture = arena
        .iter()
        .map(|(_, entity)| entity)
        .find(|entity| sue_model::picture::is_picture(entity))
        .unwrap()
        .id();
    let raster = doc::layers(arena, picture)
        .iter()
        .find_map(|layer| doc::raster(arena, layer.id).cloned())
        .unwrap();
    (sue_paint::depth::is_deep(arena, picture), raster)
}

#[test]
fn a_layer_of_16_bits_comes_back_with_all_of_them() {
    let of = |path: &std::path::Path| {
        let file = SueFile::from_bytes(&std::fs::read(path).unwrap()).unwrap();
        deep_layer(&file.arena(&sue_model::registry()).unwrap())
    };
    let folder = Folder::new("deep");
    let (mut ann, mut bob) = (sue("Ann"), sue("Bob"));
    let page = begun(&folder, &mut ann);
    // Shades between the steps of 8 bits on the whole layer.
    let arena = &mut ann.runtime.engine.world.arena;
    let (id, layer) = arena
        .iter()
        .map(|(_, entity)| entity)
        .find(|entity| sue_model::picture::is_picture(entity))
        .map(|entity| entity.id())
        .and_then(|id| {
            let layers = doc::layers(arena, id);
            let layer = layers
                .iter()
                .find(|layer| doc::raster(arena, layer.id).is_some())?;
            Some((id, layer.id))
        })
        .unwrap();
    let mut deep = sue_paint::depth::convert(arena, id, true).unwrap();
    deep.apply(arena).unwrap();
    let old = doc::raster(arena, layer).unwrap();
    let samples: Vec<u16> = (0..old.width() * old.height())
        .flat_map(|at| [(at * 7 % 65_536) as u16, (at / 3) as u16, 30_001, u16::MAX])
        .collect();
    let fine =
        sue_core::RasterTile2D::from_samples16(old.width(), old.height(), old.format(), &samples)
            .unwrap();
    assert!(fine.fine().is_some());
    sue_core::txn::ReplaceComponent::new(layer, fine.clone(), "paint")
        .apply(arena)
        .unwrap();
    save(&mut ann);
    assert!(of(&page) == (true, fine.clone()));

    // Bob opens it whole, and both draw: the page and the copy keep it.
    open(&mut bob, &page);
    bob.click_text("Open Anyway");
    assert!(deep_layer(&bob.runtime.engine.world.arena) == (true, fine.clone()));
    paint(&mut ann.runtime, 40, 100);
    save(&mut ann);
    paint(&mut bob.runtime, 80, 200);
    save(&mut bob);
    assert_eq!(folder.names(), ["Page 003", "Page 003 (Bob)"]);
    let [hers, his] = ["Page 003", "Page 003 (Bob)"].map(|name| of(&folder.page(name)));
    let now = |driver: &PaintDriver| deep_layer(&driver.runtime.engine.world.arena);
    assert!(hers == now(&ann) && his == now(&bob) && hers.1 != his.1);
    for (deep, raster) in [&hers, &his] {
        assert!(*deep);
        // Away from the two squares nothing changed.
        let below = [0, 200, raster.width(), raster.height() - 200];
        assert!(raster.cut(below) == fine.cut(below) && raster.cut(below).is_some());
    }

    // The earlier version is whole, and so is a page put in from a project.
    let versions = SharedFolder::at(&folder.0).unwrap().earlier(&page).unwrap();
    assert!(
        versions
            .iter()
            .any(|one| of(&one.path) == (true, fine.clone()))
    );
    let elsewhere = Folder::new("deep-put");
    ask(&mut ann, SharedAsk::Begin(elsewhere.0.clone()));
    ann.click_text("Put This Project Here");
    wait(&mut ann, 0);
    let put = elsewhere.names();
    assert_eq!(put.len(), 1, "{put:?}");
    assert!(of(&elsewhere.page(&put[0])) == hers);
}

#[test]
fn a_save_with_nothing_new_makes_no_copy() {
    let folder = Folder::new("same");
    let (mut ann, mut bob) = (sue("Ann"), sue("Bob"));
    let page = begun(&folder, &mut ann);
    open(&mut bob, &page);
    bob.click_text("Open Anyway");
    paint(&mut ann.runtime, 40, 100);
    save(&mut ann);
    save(&mut bob);
    assert_eq!(folder.names(), ["Page 003"]);
}

#[test]
fn a_comic_is_put_in_as_a_file_for_each_page() {
    let folder = Folder::new("comic");
    let mut ann = sue("Ann");
    let arena = &ann.runtime.engine.world.arena;
    let picture = arena
        .iter()
        .map(|(_, entity)| entity)
        .find(|entity| sue_model::picture::is_picture(entity))
        .unwrap()
        .id();
    let (mut edit, book) = story::begin(arena, picture);
    let arena = &mut ann.runtime.engine.world.arena;
    edit.apply(arena).unwrap();
    for index in 1..3 {
        let (mut edit, _) = story::add_page(arena, book, picture, index).unwrap();
        edit.apply(arena).unwrap();
    }
    ask(&mut ann, SharedAsk::Begin(folder.0.clone()));
    assert!(says(&ann, &["No Pages Yet"]), "{:?}", ann.texts);
    ann.click_text("Put This Project Here");
    wait(&mut ann, 0);
    assert_eq!(folder.names(), ["Page 001", "Page 002", "Page 003"]);
    assert!(ann.rect_of("Page 002").is_some(), "{:?}", ann.texts);
    for number in 1..=3 {
        let bytes = std::fs::read(folder.page(&format!("Page 00{number}"))).unwrap();
        let arena = SueFile::from_bytes(&bytes)
            .unwrap()
            .arena(&sue_model::registry())
            .unwrap();
        let pictures: Vec<_> = arena
            .iter()
            .map(|(_, entity)| entity)
            .filter(|entity| sue_model::picture::is_picture(entity))
            .collect();
        assert_eq!(pictures.len(), 1);
        let book = story::story_of(&arena, pictures[0].id()).unwrap();
        assert_eq!(story::Folio::of(&arena, book).first, number);
    }
    // The project is still where it was, whole.
    assert_eq!(story::pages(&ann.runtime.engine.world.arena, book).len(), 3);
}

/// The stage and the artist of the cut in the file at `path`.
fn mark(path: &std::path::Path) -> (Option<sue_paint::cuts::Stage>, String) {
    let file = SueFile::from_bytes(&std::fs::read(path).unwrap()).unwrap();
    let arena = file.arena(&sue_model::registry()).unwrap();
    let mut pictures = arena
        .iter()
        .map(|(_, entity)| entity)
        .filter(|entity| sue_model::picture::is_picture(entity));
    let cut = pictures.next().expect("a cut").id();
    assert!(pictures.next().is_none(), "one cut in each file");
    let cut = sue_paint::cuts::list(&arena, &[cut]).remove(0);
    (cut.stage, cut.artist)
}

/// The middle of what column `named` of the Cut List shows for cut
/// `number`.
fn cell(who: &PaintDriver, named: &str, number: usize) -> egui::Pos2 {
    let head = who.rect_of("Cut List").expect("the list").bottom();
    let below = |text: &str, from: f32| {
        let found = |(known, rect): &&(String, egui::Rect)| known == text && rect.top() > from;
        let found = who.texts.iter().find(found);
        found
            .unwrap_or_else(|| panic!("no {text}: {:?}", who.texts))
            .1
    };
    let (column, numbers) = (below(named, head), below("No.", head));
    let number = number.to_string();
    let row = who.texts.iter().find(|(text, rect)| {
        *text == number
            && rect.top() > numbers.bottom()
            && (rect.left() - numbers.left()).abs() < 4.0
    });
    let row = row.unwrap_or_else(|| panic!("no cut {number}: {:?}", who.texts));
    egui::pos2(column.center().x, row.1.center().y)
}

#[test]
fn the_cut_list_shows_every_file_of_the_folder_and_opens_them() {
    let folder = Folder::new("list");
    let (mut ann, mut bob) = (sue("Ann"), sue("Bob"));
    ann.new_timeline();
    ann.command("anim.cuts");
    ann.settle(6);
    ann.click_text("New Cut");
    ann.click_text("New Cut");
    ask(&mut ann, SharedAsk::Begin(folder.0.clone()));
    ann.click_text("Put This Project Here");
    wait(&mut ann, 0);
    ann.runtime.shell.close_shared();
    let page = |number: usize| folder.page(&format!("Page {number:03}"));
    let elsewhere = ann.root.join("My own.sue");
    std::fs::create_dir_all(&ann.root).unwrap();
    ann.runtime.save_project_to(&elsewhere).unwrap();
    let marked = |path: &std::path::Path| {
        let file = SueFile::from_bytes(&std::fs::read(path).unwrap()).unwrap();
        file.meta().unwrap().get("shared.cuts").is_some()
    };
    assert!(marked(&page(1)) && !marked(&elsewhere));

    // Ann sees all three at once, though each is a file of its own.
    open(&mut ann, &page(1));
    wait(&mut ann, 0);
    assert!(says(&ann, &["3 cuts", "0 done"]), "{:?}", ann.texts);
    open(&mut bob, &page(2));
    bob.command("anim.cuts");
    bob.settle(6);
    wait(&mut bob, 0);
    let at = cell(&bob, "Stage", 2);
    super::paint_anim::click_at(&mut bob, at);
    bob.click_text("Done");
    save(&mut bob);
    // A minute later his mark is in her list, and that he is at it.
    wait(&mut ann, 1);
    assert!(says(&ann, &["3 cuts", "1 done"]), "{:?}", ann.texts);
    assert!(says(&ann, &["Bob has it open"]), "{:?}", ann.texts);
    let done = |who: &PaintDriver| {
        let at = cell(who, "Stage", 2);
        let here = |(text, rect): &(String, egui::Rect)| {
            text == "Done" && (rect.center().y - at.y).abs() < 4.0
        };
        who.texts.iter().any(here)
    };
    assert!(done(&ann));

    // His row is not changed from here: a click on it only picks it.
    let at = cell(&ann, "Stage", 2);
    super::paint_anim::click_at(&mut ann, at);
    assert!(!says(&ann, &["Composite"]), "{:?}", ann.texts);
    // A double click opens the file; the list stays whole meanwhile. The
    // clicks before it are long over.
    ann.settle(60);
    let at = cell(&ann, "Name", 3);
    let press = |pressed| egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    ann.step(vec![egui::Event::PointerMoved(at)]);
    for pressed in [true, false, true, false] {
        ann.step(vec![press(pressed)]);
    }
    ann.settle(2);
    assert_eq!(ann.runtime.project.as_deref(), Some(&*page(3)));
    assert!(says(&ann, &["3 cuts", "1 done"]), "{:?}", ann.texts);
    wait(&mut ann, 0);
    assert!(done(&ann));

    // A project of her own is alone in the list again.
    open(&mut ann, &elsewhere);
    wait(&mut ann, 0);
    assert!(says(&ann, &["3 cuts", "0 done"]), "{:?}", ann.texts);
}

#[test]
fn a_new_cut_in_a_shared_folder_is_a_file_after_the_last_one() {
    let folder = Folder::new("new-cut");
    let mut ann = sue("Ann");
    ann.new_timeline();
    ann.runtime.save_project_to(&folder.page("c001")).unwrap();
    ask(&mut ann, SharedAsk::Begin(folder.0.clone()));
    ann.runtime.shell.close_shared();
    ann.command("anim.cuts");
    ann.settle(6);
    wait(&mut ann, 0);
    let was = ann.runtime.engine.world.arena.revision();
    for (number, name) in [(2, "c002"), (3, "c003")] {
        ann.click_text("New Cut");
        wait(&mut ann, 0);
        assert!(folder.page(name).exists(), "{name}: {:?}", ann.texts);
        assert!(says(&ann, &[&format!("{number} cuts")]), "{:?}", ann.texts);
        cell(&ann, "Name", number);
    }
    // The open cut is as it was.
    assert_eq!(ann.runtime.engine.world.arena.revision(), was);
    let picture = |ann: &PaintDriver| {
        let pictures = ann.runtime.engine.world.arena.iter();
        let mut pictures = pictures.filter(|(_, entity)| sue_model::picture::is_picture(entity));
        let first = pictures.next().expect("a picture").1.id();
        assert!(pictures.next().is_none(), "one picture");
        first
    };
    let length = |ann: &PaintDriver| {
        let picture = picture(ann);
        sue_paint::cuts::Length::of(&ann.runtime.engine.world.arena, picture)
    };
    let own = length(&ann);
    assert!(own.is_some());
    open(&mut ann, &folder.page("c003"));
    wait(&mut ann, 0);
    assert_eq!(length(&ann), own);

    // A file with several cuts takes the new one in, as every project does.
    ann.command("anim.cuts");
    ann.settle(6);
    let page = picture(&ann);
    let arena = &mut ann.runtime.engine.world.arena;
    let story = story::story_of(arena, page).expect("a story");
    let (mut edit, _) = sue_paint::cuts::new_cut(arena, story, page).unwrap();
    edit.apply(arena).unwrap();
    ann.settle(4);
    ann.click_text("New Cut");
    wait(&mut ann, 0);
    assert!(says(&ann, &["5 cuts"]), "{:?}", ann.texts);
    assert_eq!(folder.names(), ["c001", "c002", "c003"]);
}

#[test]
fn a_cuts_stage_reaches_the_others_and_two_cuts_do_not_disturb_each_other() {
    use sue_paint::cuts::{self, Stage};
    let folder = Folder::new("cuts");
    let (mut ann, mut bob) = (sue("Ann"), sue("Bob"));
    ann.new_timeline();
    ann.command("anim.cuts");
    ann.settle(6);
    ann.click_text("New Cut");
    ann.click_text("New Cut");
    ask(&mut ann, SharedAsk::Begin(folder.0.clone()));
    ann.click_text("Put This Project Here");
    wait(&mut ann, 0);
    ann.runtime.shell.close_shared();
    assert_eq!(folder.names(), ["Page 001", "Page 002", "Page 003"]);
    let page = |number: usize| folder.page(&format!("Page {number:03}"));
    let elsewhere = ann.root.join("My own.sue");
    std::fs::create_dir_all(&ann.root).unwrap();
    ann.runtime.save_project_to(&elsewhere).unwrap();

    // Each marks a cut of their own, in the list.
    let mark_here = |who: &mut PaintDriver, number: usize, stage: &str| {
        who.command("anim.cuts");
        who.settle(6);
        wait(who, 0);
        let row = cell(who, "Stage", number);
        super::paint_anim::click_at(who, row);
        who.click_text(stage);
    };
    open(&mut ann, &page(1));
    open(&mut bob, &page(2));
    mark_here(&mut ann, 1, "Keys");
    mark_here(&mut bob, 2, "Done");
    save(&mut bob);
    save(&mut ann);
    assert_eq!(mark(&page(1)).0, Some(Stage::Keys));
    assert_eq!(mark(&page(2)).0, Some(Stage::Done));
    assert_eq!(mark(&page(3)).0, None);
    assert_eq!(folder.names(), ["Page 001", "Page 002", "Page 003"]);

    // Bob opens Ann's cut and finds her stage; what he adds goes with it.
    ann.runtime.save_project_to(&elsewhere).unwrap();
    wait(&mut ann, 0);
    open(&mut bob, &page(1));
    let arena = &bob.runtime.engine.world.arena;
    let cut = arena
        .iter()
        .map(|(_, entity)| entity)
        .find(|entity| sue_model::picture::is_picture(entity))
        .unwrap()
        .id();
    assert_eq!(cuts::list(arena, &[cut])[0].stage, Some(Stage::Keys));
    let mut edit = cuts::set_artist(arena, &[cut], "Mina").unwrap();
    edit.apply(&mut bob.runtime.engine.world.arena).unwrap();
    save(&mut bob);
    assert_eq!(mark(&page(1)), (Some(Stage::Keys), "Mina".to_owned()));
    assert_eq!(mark(&page(2)), (Some(Stage::Done), String::new()));
}
