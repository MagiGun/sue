//! Several Sues on one folder, and on folders a cloud service keeps the
//! same: whatever happens, no stroke anybody saved is lost.

use std::collections::BTreeSet;
use std::io::Write as _;

use sue_core::clock::Instant;
use sue_core::file::Chunk;

use super::*;

const STROKES: [u8; 4] = *b"TSTR";
const CLOCK: u64 = 1_790_000_000;

fn root(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("sue-shared-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// The strokes drawn in `file`, by name.
fn strokes(file: &SueFile) -> BTreeSet<String> {
    file.chunk(STROKES)
        .map(|chunk| {
            String::from_utf8_lossy(&chunk.payload)
                .split_whitespace()
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

fn strokes_at(path: &Path) -> BTreeSet<String> {
    read_whole(path).map(|(_, file, _)| strokes(&file)).unwrap()
}

fn write_page(path: &Path, expected: Option<Stamp>, file: &SueFile) -> io::Result<Option<Stamp>> {
    let bytes = file.to_bytes();
    project::write_if_unchanged(path, expected, &bytes).map(|()| Some(Stamp::of_bytes(&bytes)))
}

/// One person's Sue with one page open.
struct Sue {
    folder: SharedFolder,
    me: Me,
    session: Session,
    path: PathBuf,
    file: SueFile,
    stamp: Option<Stamp>,
}

impl Sue {
    fn open(root: &Path, person: &str, page: &str) -> Self {
        let path = root.join(page);
        let (bytes, file, _) = read_whole(&path).expect("a whole page");
        Self {
            folder: SharedFolder::of(&path).expect("a shared folder"),
            me: me(person),
            session: Session::begin(),
            stamp: Some(Stamp::of_bytes(&bytes)),
            path,
            file,
        }
    }

    fn draw(&mut self, stroke: &str) {
        let mut all = strokes(&self.file);
        all.insert(stroke.to_owned());
        let words: Vec<String> = all.into_iter().collect();
        self.file.set(Chunk {
            tag: STROKES,
            version: 1,
            payload: words.join(" ").into_bytes(),
        });
    }

    fn try_save(&mut self) -> io::Result<Written> {
        let version = self.session.next_version();
        let written = self.folder.save(
            &self.path,
            &mut self.file,
            self.stamp,
            &self.me,
            version,
            &write_page,
        )?;
        self.path.clone_from(&written.path);
        self.stamp = written.stamp;
        Ok(written)
    }

    fn save(&mut self, stroke: &str) -> Written {
        self.draw(stroke);
        self.try_save().unwrap()
    }
}

fn me(person: &str) -> Me {
    Me {
        person: person.to_owned(),
        computer: format!("{person}-PC"),
        clock: CLOCK,
    }
}

/// A shared folder with `Page 003.sue` in it, as somebody put it there.
fn shared(tag: &str) -> PathBuf {
    let root = root(tag);
    let mut file = SueFile::new();
    file.set(Chunk {
        tag: STROKES,
        version: 1,
        payload: b"paper".to_vec(),
    });
    std::fs::write(root.join("Page 003.sue"), file.to_bytes()).unwrap();
    SharedFolder::begin(&root).unwrap();
    root
}

fn names(root: &Path) -> Vec<String> {
    let folder = SharedFolder::at(root).unwrap();
    let pages = folder.pages().unwrap();
    pages.into_iter().map(|page| page.name).collect()
}

/// Every stroke that is in some page file.
fn all_strokes(root: &Path) -> BTreeSet<String> {
    let folder = SharedFolder::at(root).unwrap();
    let pages = folder.pages().unwrap();
    pages
        .iter()
        .filter_map(|page| read_whole(&page.path))
        .flat_map(|(_, file, _)| strokes(&file))
        .collect()
}

/// Rounds until nothing is astray any more.
fn settle(root: &Path) -> Vec<(String, String)> {
    let folder = SharedFolder::at(root).unwrap();
    let mut watch = Watch::default();
    let mut now = Instant::now();
    let mut beside = Vec::new();
    for _ in 0..12 {
        let round = folder.round(&mut watch, &me("Nobody"), None, now).unwrap();
        beside.extend(round.beside);
        now += BEAT;
    }
    beside
}

/// Brings `from`'s file `name` to `to`, over what is there.
fn bring(from: &Path, to: &Path, name: &Path) {
    let target = to.join(name);
    std::fs::create_dir_all(target.parent().unwrap()).unwrap();
    std::fs::copy(from.join(name), target).unwrap();
}

/// Opens the latest of the earlier versions of the page `name` and saves
/// it.
fn go_back_to_last(root: &Path, name: &Path, session: Session) {
    let path = root.join(name);
    let folder = SharedFolder::at(root).unwrap();
    // One that broke before anybody saved it in Sue has none.
    let Some(last) = folder.earlier(&path).unwrap().into_iter().next() else {
        return;
    };
    let (file, stamp) = folder.go_back(&path, &last.path).unwrap();
    let mut sue = Sue {
        folder,
        me: me("Ann"),
        session,
        path,
        file,
        stamp,
    };
    assert_eq!(sue.try_save().unwrap().beside, None);
}

/// Every file under `root`, by its place in it.
fn files(root: &Path) -> BTreeSet<PathBuf> {
    let mut found = BTreeSet::new();
    let mut dirs = vec![root.to_path_buf()];
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                dirs.push(path);
            } else {
                found.insert(path.strip_prefix(root).unwrap().to_path_buf());
            }
        }
    }
    found
}

fn has(strokes: &BTreeSet<String>, all: &[&str]) -> bool {
    all.iter().all(|stroke| strokes.contains(*stroke))
}

#[test]
fn the_second_of_two_people_on_a_page_gets_a_copy_with_their_name() {
    let root = shared("two");
    let mut ann = Sue::open(&root, "Ann", "Page 003.sue");
    let mut bob = Sue::open(&root, "Bob", "Page 003.sue");
    assert_eq!(ann.save("a1").beside, None);
    let first = std::fs::read(root.join("Page 003.sue")).unwrap();
    let written = bob.save("b1");
    assert_eq!(written.beside.as_deref(), Some("Ann"));
    assert_eq!(written.path, root.join("Page 003 (Bob).sue"));
    assert_eq!(std::fs::read(root.join("Page 003.sue")).unwrap(), first);
    // Both go on, each in their own file.
    assert_eq!(ann.save("a2").beside, None);
    assert_eq!(bob.save("b2").beside, None);
    assert!(has(
        &strokes_at(&root.join("Page 003.sue")),
        &["paper", "a1", "a2"]
    ));
    let copy = strokes_at(&root.join("Page 003 (Bob).sue"));
    assert!(has(&copy, &["paper", "b1", "b2"]) && !copy.contains("a1"));
    assert_eq!(names(&root), ["Page 003", "Page 003 (Bob)"]);
    // Nothing is left to put right.
    assert_eq!(settle(&root), []);
    assert_eq!(names(&root), ["Page 003", "Page 003 (Bob)"]);
    // Bob opens the page again and falls behind again: a second copy, not
    // the first one overwritten.
    let mut bob = Sue::open(&root, "Bob", "Page 003.sue");
    ann.save("a3");
    assert_eq!(bob.save("b3").path, root.join("Page 003 (Bob 2).sue"));
    assert!(has(
        &all_strokes(&root),
        &["a1", "a2", "a3", "b1", "b2", "b3"]
    ));
}

#[test]
fn a_page_taken_away_while_it_is_open_is_saved_again() {
    let root = shared("gone");
    let mut ann = Sue::open(&root, "Ann", "Page 003.sue");
    std::fs::remove_file(root.join("Page 003.sue")).unwrap();
    assert_eq!(ann.save("a1").beside, None);
    assert!(has(
        &strokes_at(&root.join("Page 003.sue")),
        &["paper", "a1"]
    ));
}

#[test]
fn a_page_another_program_holds_is_waited_for() {
    let root = shared("held");
    let mut ann = Sue::open(&root, "Ann", "Page 003.sue");
    let file = std::fs::File::open(root.join("Page 003.sue")).unwrap();
    file.lock().unwrap();
    let holder = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(700));
        file.unlock().unwrap();
    });
    let written = ann.save("a1");
    holder.join().unwrap();
    assert_eq!(
        (written.beside, written.path),
        (None, root.join("Page 003.sue"))
    );
}

#[test]
fn a_full_disk_leaves_everything_as_it_was() {
    let root = shared("full");
    let mut ann = Sue::open(&root, "Ann", "Page 003.sue");
    ann.save("a1");
    let before = std::fs::read(root.join("Page 003.sue")).unwrap();
    ann.draw("a2");
    // First not even the version fits, then the page does not.
    for fits in 0..2 {
        let left = std::cell::Cell::new(fits);
        let version = ann.session.next_version();
        let failed = ann.folder.save(
            &ann.path,
            &mut ann.file,
            ann.stamp,
            &ann.me,
            version,
            &|path, expected, file| {
                if left.get() == 0 {
                    return Err(io::Error::other("the disk is full"));
                }
                left.set(left.get() - 1);
                write_page(path, expected, file)
            },
        );
        assert!(failed.is_err());
        assert_eq!(std::fs::read(root.join("Page 003.sue")).unwrap(), before);
    }
    // There is room again.
    assert_eq!(ann.try_save().unwrap().beside, None);
    assert!(has(&strokes_at(&ann.path), &["a1", "a2"]));
}

#[test]
fn a_half_written_page_is_never_saved_over() {
    let root = shared("half");
    let page = root.join("Page 003.sue");
    let mut ann = Sue::open(&root, "Ann", "Page 003.sue");
    let mut bob = Sue::open(&root, "Bob", "Page 003.sue");
    bob.save("b1");
    let whole = std::fs::read(&page).unwrap();
    // Bob's save is on its way to Ann: half the file is here.
    std::fs::write(&page, &whole[..whole.len() / 2]).unwrap();
    let folder = SharedFolder::at(&root).unwrap();
    assert_eq!(peek(&page), PageFile::Broken);
    assert!(folder.look(&folder.versions().unwrap(), &page).broken);
    let written = ann.save("a1");
    assert_eq!(written.path, root.join("Page 003 (Ann).sue"));
    assert_eq!(std::fs::read(&page).unwrap().len(), whole.len() / 2);
    // The rest arrives.
    std::fs::write(&page, &whole).unwrap();
    assert!(has(&all_strokes(&root), &["a1", "b1"]));
    assert_eq!(settle(&root), []);
    assert_eq!(names(&root), ["Page 003", "Page 003 (Ann)"]);
}

#[test]
fn a_page_that_stays_broken_can_be_gone_back_from() {
    let root = shared("broken");
    let page = root.join("Page 003.sue");
    let mut ann = Sue::open(&root, "Ann", "Page 003.sue");
    ann.save("a1");
    ann.save("a2");
    std::fs::write(&page, b"SUE? no").unwrap();
    let folder = SharedFolder::at(&root).unwrap();
    let earlier = folder.earlier(&page).unwrap();
    assert!(has(&strokes_at(&earlier[0].path), &["a1", "a2"]));
    let (file, stamp) = folder.go_back(&page, &earlier[0].path).unwrap();
    let mut again = Sue {
        folder,
        me: me("Ann"),
        session: Session::begin(),
        path: page.clone(),
        file,
        stamp,
    };
    assert_eq!(again.save("a3").beside, None);
    assert!(has(&strokes_at(&page), &["a1", "a2", "a3"]));
}

#[test]
fn versions_half_here_are_waited_for() {
    let root = shared("late");
    let page = root.join("Page 003.sue");
    let base = std::fs::read(&page).unwrap();
    let mut bob = Sue::open(&root, "Bob", "Page 003.sue");
    bob.save("b1");
    // Of Bob's save only half of the version is here, the page not at all.
    std::fs::write(&page, &base).unwrap();
    let folder = SharedFolder::at(&root).unwrap();
    let versions = folder.versions().unwrap();
    let version = versions
        .0
        .iter()
        .find(|kept| kept.version.by == bob.session.id);
    let version = version.unwrap().path.clone();
    let whole = std::fs::read(&version).unwrap();
    std::fs::write(&version, &whole[..whole.len() - 9]).unwrap();
    assert_eq!(settle(&root), []);
    assert_eq!(std::fs::read(&page).unwrap(), base);
    // It arrives whole, and Bob's computer never sends the page itself.
    std::fs::write(&version, &whole).unwrap();
    settle(&root);
    assert!(has(&strokes_at(&page), &["paper", "b1"]));
    assert_eq!(names(&root), ["Page 003"]);
}

/// Two computers that were apart: the cloud folder keeps the last page.
#[test]
fn of_two_saves_a_cloud_folder_made_into_one_both_stay() {
    for last in 0..2 {
        let one = shared(&format!("cloud-one-{last}"));
        let two = root(&format!("cloud-two-{last}"));
        for name in files(&one) {
            bring(&one, &two, &name);
        }
        std::fs::create_dir_all(two.join(HOME).join(VERSIONS)).unwrap();
        let mut ann = Sue::open(&one, "Ann", "Page 003.sue");
        let mut bob = Sue::open(&two, "Bob", "Page 003.sue");
        assert_eq!(ann.save("a1").beside, None);
        assert_eq!(bob.save("b1").beside, None, "neither knows of the other");
        ann.save("a2");
        // The folder brings both together; one page wins.
        let (won, lost) = if last == 0 {
            (&one, &two)
        } else {
            (&two, &one)
        };
        for name in files(lost) {
            bring(lost, won, &name);
        }
        for name in files(won) {
            bring(won, lost, &name);
        }
        let beside = settle(&one);
        assert_eq!(beside.len(), 1, "{beside:?}");
        assert!(has(&all_strokes(&one), &["a1", "a2", "b1"]));
        assert_eq!(names(&one).len(), 2);
        // Both computers find the same, and make the same file of it.
        settle(&two);
        let copy = names(&one)[1].clone() + ".sue";
        assert_eq!(
            std::fs::read(one.join(&copy)).unwrap(),
            std::fs::read(two.join(&copy)).unwrap()
        );
        // Thrown away on purpose, it does not come back.
        std::fs::remove_file(one.join(&copy)).unwrap();
        assert_eq!(settle(&one), []);
        assert_eq!(names(&one), ["Page 003"]);
        // Whoever lost the page goes on in their own copy.
        let written = if last == 0 {
            ann.save("a3")
        } else {
            bob.save("b3")
        };
        assert!(written.beside.is_some());
        assert!(names(&one).len() == 2 || names(&two).len() == 2);
    }
}

/// A small random number, the same in every run.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % sides as u64) as usize
    }
}

/// Three people on three computers whose folders are kept the same by a
/// service that brings files one at a time, in any order, sometimes half,
/// and never asks: whatever they do, every stroke saved is in a page.
#[test]
fn whatever_a_cloud_folder_does_no_stroke_is_lost() {
    for seed in 1..=60_u64 {
        let mut dice = Dice(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let first = shared(&format!("dice-{seed}-0"));
        let mut roots = vec![first.clone()];
        for other in 1..3 {
            let next = root(&format!("dice-{seed}-{other}"));
            SharedFolder::begin(&next).unwrap();
            bring(&first, &next, Path::new("Page 003.sue"));
            roots.push(next);
        }
        let people = ["Ann", "Bob", "Cleo"];
        let mut sues: Vec<Sue> = (0..3)
            .map(|at| Sue::open(&roots[at], people[at], "Page 003.sue"))
            .collect();
        for (at, sue) in sues.iter_mut().enumerate() {
            sue.session = Session::named(&format!("{seed} {at}"));
        }
        let mut watches: Vec<Watch> = (0..3).map(|_| Watch::default()).collect();
        let mut now = Instant::now();
        let mut drawn = Vec::new();
        for turn in 0..40 {
            now += BEAT;
            let at = dice.roll(3);
            match dice.roll(6) {
                0 | 1 => {
                    let stroke = format!("{}{turn}", people[at]);
                    sues[at].save(&stroke);
                    drawn.push(stroke);
                }
                // The service brings one file, over what is there.
                2 | 3 => {
                    let from = dice.roll(3);
                    let all: Vec<PathBuf> = files(&roots[from]).into_iter().collect();
                    let name = all[dice.roll(all.len())].clone();
                    // A version is written once, so a half one that is on
                    // its way is never sent on. A half page may be.
                    let sent =
                        !name.starts_with(HOME) || read_whole(&roots[from].join(&name)).is_some();
                    if from != at && sent {
                        bring(&roots[from], &roots[at], &name);
                        if dice.roll(4) == 0 {
                            let target = roots[at].join(&name);
                            let bytes = std::fs::read(&target).unwrap();
                            std::fs::write(&target, &bytes[..bytes.len() / 2]).unwrap();
                        }
                    }
                }
                4 => {
                    let folder = SharedFolder::at(&roots[at]).unwrap();
                    let _ = folder.round(&mut watches[at], &me(people[at]), None, now);
                }
                // Somebody opens the page anew.
                _ => {
                    if peek(&roots[at].join("Page 003.sue")) != PageFile::Broken {
                        sues[at] = Sue::open(&roots[at], people[at], "Page 003.sue");
                        sues[at].session = Session::named(&format!("{seed} {at} {turn}"));
                    }
                }
            }
        }
        // Everything arrives everywhere: every file, and of files with one
        // name the one from any computer.
        for sweep in 0..6 {
            let names: BTreeSet<PathBuf> = roots.iter().flat_map(|root| files(root)).collect();
            for name in names {
                let whole = |at: &usize| read_whole(&roots[*at].join(&name)).is_some();
                let having: Vec<usize> = (0..3).filter(whole).collect();
                if having.is_empty() {
                    // Broken on every computer: somebody goes back to the
                    // version before, as the window offers.
                    if !name.starts_with(HOME) {
                        let session = Session::named(&format!("{seed} back {sweep} {name:?}"));
                        go_back_to_last(&roots[0], &name, session);
                    }
                    continue;
                }
                let from = having[dice.roll(having.len())];
                for to in 0..3 {
                    if to != from {
                        bring(&roots[from], &roots[to], &name);
                    }
                }
            }
            for root in &roots {
                settle(root);
            }
        }
        for root in &roots {
            let kept = all_strokes(root);
            for stroke in &drawn {
                assert!(
                    kept.contains(stroke),
                    "seed {seed}: {stroke} of {drawn:?} in {:?}",
                    names(root)
                );
            }
            let _ = std::fs::remove_dir_all(root);
        }
    }
}

#[test]
fn earlier_versions_are_listed_and_gone_back_to() {
    let root = shared("earlier");
    let page = root.join("Page 003.sue");
    let mut ann = Sue::open(&root, "Ann", "Page 003.sue");
    ann.save("a1");
    let mut bob = Sue::open(&root, "Bob", "Page 003.sue");
    bob.save("b1");
    let folder = SharedFolder::at(&root).unwrap();
    let earlier = folder.earlier(&page).unwrap();
    let shown: Vec<(String, usize)> = earlier
        .iter()
        .map(|one| (one.saved.person.clone(), strokes_at(&one.path).len()))
        .collect();
    // What lay there before the folder was shared is among them.
    assert_eq!(shown, [("Ann".to_owned(), 2), (String::new(), 1)]);

    // Back to Ann's, while Bob goes on: Bob's newer save is not replaced.
    let (file, stamp) = folder.go_back(&page, &earlier[0].path).unwrap();
    let mut back = Sue {
        folder: folder.clone(),
        me: me("Ann"),
        session: Session::begin(),
        path: page.clone(),
        file,
        stamp,
    };
    bob.save("b2");
    assert!(back.save("a2").beside.is_some());
    // And back again with nobody in between: the page is Ann's.
    let bobs = bob.path.clone();
    let mine = folder.earlier(&bobs).unwrap();
    let old = mine
        .iter()
        .find(|one| strokes_at(&one.path).len() == 2)
        .unwrap();
    let (file, stamp) = folder.go_back(&bobs, &old.path).unwrap();
    let mut back = Sue {
        folder: folder.clone(),
        me: me("Ann"),
        session: Session::begin(),
        path: bobs.clone(),
        file,
        stamp,
    };
    assert_eq!(back.save("a3").beside, None);
    assert!(!strokes_at(&bobs).contains("b2"));
    // Bob's strokes are an earlier version now, and nothing is astray.
    assert!(
        folder
            .earlier(&bobs)
            .unwrap()
            .iter()
            .any(|one| strokes_at(&one.path).contains("b2"))
    );
    assert_eq!(settle(&root), []);
}

#[test]
fn old_versions_go_and_work_of_its_own_never_does() {
    let root = shared("thin");
    let mut ann = Sue::open(&root, "Ann", "Page 003.sue");
    let mut bob = Sue::open(&root, "Bob", "Page 003.sue");
    ann.save("a0");
    // Bob's version waits beside the page and is counted to nobody yet.
    let version = bob.session.next_version();
    bob.draw("b1");
    let refused = |path: &Path, expected: Option<Stamp>, file: &SueFile| {
        if path.starts_with(root.join(HOME)) {
            write_page(path, expected, file)
        } else {
            Err(io::Error::other("the drive went away"))
        }
    };
    assert!(
        bob.folder
            .save(
                &bob.path,
                &mut bob.file,
                bob.stamp,
                &bob.me,
                version,
                &refused
            )
            .is_err()
    );
    for save in 1..20 {
        ann.save(&format!("a{save}"));
    }
    let folder = SharedFolder::at(&root).unwrap();
    let left = folder.versions().unwrap().0;
    // All of one day: the newest few and the day's last, and the page's own.
    assert!(left.len() <= NEWEST + 3, "{}", left.len());
    assert!(left.iter().any(|kept| kept.version.by == bob.session.id));
    assert_eq!(
        settle(&root),
        [("Bob".to_owned(), "Page 003 (Bob)".to_owned())]
    );
    assert!(has(&all_strokes(&root), &["a19", "b1"]));
}

#[test]
fn a_page_saved_over_another_keeps_what_was_there() {
    let root = shared("over");
    std::fs::copy(root.join("Page 003.sue"), root.join("Page 004.sue")).unwrap();
    let mut ann = Sue::open(&root, "Ann", "Page 004.sue");
    ann.save("four");
    let mut bob = Sue::open(&root, "Bob", "Page 003.sue");
    bob.save("three");
    // Save As over Page 4, chosen in the dialog.
    bob.path = root.join("Page 004.sue");
    bob.stamp = Some(Stamp::of_bytes(&std::fs::read(&bob.path).unwrap()));
    assert_eq!(bob.save("over").beside, None);
    assert!(has(
        &strokes_at(&root.join("Page 004.sue")),
        &["three", "over"]
    ));
    let earlier = bob.folder.earlier(&bob.path).unwrap();
    assert!(
        earlier
            .iter()
            .any(|one| strokes_at(&one.path).contains("four"))
    );
    assert_eq!(settle(&root), [], "it was chosen: no copy of it");
}

#[test]
fn a_computer_that_vanished_lets_go_by_itself() {
    let root = shared("vanished");
    let folder = SharedFolder::at(&root).unwrap();
    let (mut ann, mut bob) = (Watch::default(), Watch::default());
    let page = root.join("Page 003.sue");
    // Bob's clock is five hours ahead.
    let theirs = CLOCK + 5 * 3_600;
    let claim = |session: &Session, person: &str, clock: u64, count: u32| Claim {
        session: session.id.clone(),
        person: person.to_owned(),
        computer: format!("{person}-PC"),
        page: "Page 003.sue".to_owned(),
        opened: clock,
        beat: clock + u64::from(count) * 60,
        count,
    };
    let (a, b) = (Session::begin(), Session::begin());
    let start = Instant::now();
    let mut open = Vec::new();
    for minute in 0..30_u32 {
        let now = start + BEAT * minute;
        let clock = CLOCK + u64::from(minute) * 60;
        // Bob's computer loses its power after ten minutes.
        if minute < 10 {
            let mine = claim(&b, "Bob", theirs, minute);
            folder.claim(&mine).unwrap();
            let clock = theirs + u64::from(minute) * 60;
            let me = Me { clock, ..me("Bob") };
            let round = folder.round(&mut bob, &me, Some(&page), now).unwrap();
            assert!(minute < 2 || round.pages[0].open[0].person == "Ann");
        }
        folder.claim(&claim(&a, "Ann", CLOCK, minute)).unwrap();
        let me = Me { clock, ..me("Ann") };
        let round = folder.round(&mut ann, &me, Some(&page), now).unwrap();
        open.push(round.pages[0].open.len());
        if minute == 9 {
            assert_eq!(round.pages[0].open[0].person, "Bob");
            assert_eq!(round.pages[0].open[0].open_for(), 540);
        }
        // Half a file is nobody.
        if minute == 12 {
            let mut half =
                std::fs::File::create(folder.inside(OPEN).join("0123456789abcdef.txt")).unwrap();
            half.write_all(b"person Cleo\ncomp").unwrap();
        }
    }
    assert_eq!(open[..19], [1; 19]);
    assert_eq!(open[20..], [0; 10]);
    // Days later the file itself goes.
    assert_eq!(folder.claims(CLOCK + 90 * 86_400).unwrap().len(), 2);
    let old = std::fs::File::options()
        .write(true)
        .open(folder.claim_path(&b.id))
        .unwrap();
    old.set_modified(UNIX_EPOCH + Duration::from_secs(CLOCK))
        .unwrap();
    drop(old);
    folder.claims(CLOCK + 90 * 86_400).unwrap();
    assert!(!folder.claim_path(&b.id).exists());
}

#[test]
fn pages_are_in_reading_order_and_names_fit_every_system() {
    let root = root("order");
    let folder = SharedFolder::begin(&root).unwrap();
    for name in ["Page 10", "page 9", "Cover", "Page 9 (Ann)"] {
        std::fs::write(root.join(format!("{name}.sue")), SueFile::new().to_bytes()).unwrap();
    }
    std::fs::write(root.join("notes.txt"), b"").unwrap();
    let pages = folder.pages().unwrap();
    let names: Vec<&str> = pages.iter().map(|page| page.name.as_str()).collect();
    assert_eq!(names, ["Cover", "page 9", "Page 9 (Ann)", "Page 10"]);
    assert_eq!(for_file_name("A/B: \"C\"."), "A B C");
    assert_eq!(for_file_name("///"), tr!("person-unnamed"));
    assert_eq!(page_of_copy("Page 3 (Ann)", "Ann"), "Page 3");
    assert_eq!(page_of_copy("Page 3 (Ann 2)", "Ann"), "Page 3");
    assert_eq!(page_of_copy("Page 3 (Anna)", "Ann"), "Page 3 (Anna)");
    assert_eq!(page_of_copy("Page (3)", "Ann"), "Page (3)");
}
