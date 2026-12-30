use std::sync::atomic::{AtomicU32, Ordering};

use sue_core::JobPool;

use super::*;

fn temp(tag: &str) -> PathBuf {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "sue-keepsakes-{tag}-{}-{}",
        sue_platform::process_id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

/// Saves `parcel` on a job, as the window does.
fn save(parcel: Parcel, parent: &Path) -> Saved {
    let parent = parent.to_path_buf();
    JobPool::inline()
        .spawn("save", move |job| parcel.save(&parent, "Mine", job))
        .wait()
        .unwrap()
}

fn thing(group: &str, name: &str, count: usize, source: KeepsakeSource) -> Keepsake {
    Keepsake {
        group: group.to_owned(),
        back: format!("Drop it back into {group}."),
        name: name.to_owned(),
        count,
        source,
    }
}

fn file(name: &str, unsaved: bool, path: &Path) -> Work {
    Work {
        name: name.to_owned(),
        unsaved,
        source: WorkSource::File(path.to_path_buf()),
    }
}

/// A project as two pages other programs open.
fn two_pages(
    _: &SueFile,
    title: &str,
    _: &JobContext,
    put: &mut PutCopy<'_>,
) -> Result<(), String> {
    put(&format!("{title} 01.clip"), b"one")?;
    put(&format!("{title} 02.clip"), b"two")
}

fn text(path: &Path) -> String {
    fs::read_to_string(path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

#[test]
fn everything_goes_into_a_new_folder_beside_the_one_before() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let root = temp("whole");
    let (one, two) = (
        root.join("a").join("Ink.sue"),
        root.join("b").join("ink.sue"),
    );
    let bytes = SueFile::new().to_bytes();
    for path in [&one, &two] {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, &bytes).unwrap();
    }
    let own = root.join("own");
    fs::create_dir_all(own.join("deep")).unwrap();
    fs::write(own.join("deep").join("layout.txt"), b"left").unwrap();
    let make = || Parcel {
        // The same name twice, apart only in how it is written.
        work: vec![file("Ink", false, &one), file("ink", false, &two)],
        keepsakes: vec![
            thing(
                "Brushes",
                "My brushes.suebrush",
                3,
                KeepsakeSource::Make(Box::new(|_| Made {
                    files: vec![b"first".to_vec(), b"second".to_vec()],
                    left: Vec::new(),
                })),
            ),
            thing(
                "Color sets",
                "Sky/sea.gpl",
                1,
                KeepsakeSource::Bytes(b"gpl".to_vec()),
            ),
            thing("Settings", "Files", 0, KeepsakeSource::Folder(own.clone())),
        ],
        copies: vec![two_pages],
    };
    assert_eq!(
        make().groups(),
        [
            ("Projects".to_owned(), 2),
            ("Brushes".to_owned(), 3),
            ("Color sets".to_owned(), 1),
        ],
        "what is only good to have is not counted"
    );
    let parent = root.join("Documents");
    let saved = save(make(), &parent);
    assert_eq!(saved.folder, parent.join("Mine"));
    assert_eq!(saved.left, Vec::<String>::new());
    let folder = &saved.folder;
    assert_eq!(
        fs::read(folder.join("Projects").join("Ink.sue")).unwrap(),
        bytes
    );
    assert_eq!(
        fs::read(folder.join("Projects").join("ink (2).sue")).unwrap(),
        bytes
    );
    for (name, held) in [
        ("Projects/Ink 01.clip", "one"),
        ("Projects/Ink 02.clip", "two"),
        ("Projects/ink (2) 01.clip", "one"),
        ("Brushes/My brushes.suebrush", "first"),
        ("Brushes/My brushes (2).suebrush", "second"),
        ("Color sets/Sky_sea.gpl", "gpl"),
        ("Settings/Files/deep/layout.txt", "left"),
    ] {
        assert_eq!(text(&folder.join(name)), held, "{name}");
    }
    assert_eq!(saved.files, 10);
    let about = text(&folder.join("About this folder.txt"));
    assert!(about.contains("Drop it back into Brushes."), "{about}");
    assert!(about.contains(".clip"), "{about}");
    // A second copy never touches the first.
    assert_eq!(save(make(), &parent).folder, parent.join("Mine (2)"));
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn one_thing_that_fails_is_named_and_the_rest_is_saved() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let root = temp("partly");
    let good = root.join("good.sue");
    fs::write(&good, SueFile::new().to_bytes()).unwrap();
    // A file from another version still goes in as it is.
    let old = root.join("old.sue");
    fs::write(&old, b"SUE from long ago").unwrap();
    let saved = save(
        Parcel {
            work: vec![
                file("Gone", false, &root.join("gone.sue")),
                file("Old", false, &old),
                file("Good", true, &good),
            ],
            keepsakes: vec![thing(
                "Brushes",
                "My brushes.suebrush",
                1,
                KeepsakeSource::Make(Box::new(|_| Made {
                    files: Vec::new(),
                    left: vec!["Wobbly: too large".to_owned()],
                })),
            )],
            copies: vec![two_pages],
        },
        &root,
    );
    assert_eq!(saved.left.len(), 2, "{:?}", saved.left);
    assert!(saved.left[0].starts_with("Gone: "), "{:?}", saved.left);
    assert_eq!(saved.left[1], "Wobbly: too large");
    assert_eq!(
        text(&saved.folder.join("Projects").join("Old.sue")),
        "SUE from long ago"
    );
    assert!(fs::exists(
        saved.folder.join("Unsaved work").join("Good.sue")
    ));
    let about = text(&saved.folder.join("About this folder.txt"));
    assert!(about.contains("- Wobbly: too large"), "{about}");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn a_stopped_copy_leaves_nothing_behind() {
    let root = temp("stopped");
    let made = root.join("made");
    let parent = made.clone();
    let (started, wait) = std::sync::mpsc::channel();
    let (go_on, may) = std::sync::mpsc::channel::<()>();
    let parcel = Parcel {
        keepsakes: vec![thing(
            "Brushes",
            "My brushes.suebrush",
            1,
            KeepsakeSource::Make(Box::new(move |_| {
                started.send(()).unwrap();
                may.recv().unwrap();
                Made {
                    files: vec![b"late".to_vec()],
                    left: Vec::new(),
                }
            })),
        )],
        ..Parcel::default()
    };
    let pool = JobPool::new(1);
    let job = pool.spawn("save", move |job| parcel.save(&parent, "Mine", job));
    wait.recv().unwrap();
    assert!(fs::exists(made.join("Mine")));
    job.cancel();
    go_on.send(()).unwrap();
    assert!(job.wait().is_err());
    assert!(fs::exists(&made), "the person's own folder stays");
    assert!(!fs::exists(made.join("Mine")));
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn a_copy_put_inside_the_folder_it_copies_does_not_copy_itself() {
    let root = temp("inside");
    fs::write(root.join("layout.txt"), b"left").unwrap();
    let saved = save(
        Parcel {
            keepsakes: vec![thing(
                "Settings",
                "Files",
                0,
                KeepsakeSource::Folder(root.clone()),
            )],
            ..Parcel::default()
        },
        &root,
    );
    assert_eq!((saved.files, saved.left.len()), (1, 0));
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn file_names_are_ones_every_system_takes() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    for (name, clean) in [
        ("Ink", "Ink"),
        ("a/b\\c:d*?\"<>|", "a_b_c_d______"),
        ("  Trailing. . ", "Trailing"),
        ("con", "_con"),
        ("Com1.txt", "_Com1.txt"),
        ("Compass", "Compass"),
        ("..", "Untitled"),
        ("", "Untitled"),
        ("線画", "線画"),
    ] {
        assert_eq!(file_name(name), clean, "{name:?}");
    }
    let long = file_name(&"線".repeat(300));
    assert!(long.len() <= 120 && !long.is_empty());
}
