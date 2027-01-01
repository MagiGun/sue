use std::time::Duration;

use sue_core::EntityId;
use sue_core::clock::Instant;
use sue_io::{AnimationFormat, MovieFormat, MovieSettings};

use super::*;
use crate::panels::timeline::forms::SequenceForm;
use crate::panels::timeline::{Kind, Size, two_holds_arena};
use crate::studio::{hold_export_starts, hold_exports_to};

/// A folder for the work of one test, and the pictures it exports.
struct Bench {
    dir: PathBuf,
    arena: Arena,
    picture: EntityId,
}

impl Bench {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("sue-queue-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("queue")).unwrap();
        let (arena, picture) = two_holds_arena(48, 34);
        Self {
            dir,
            arena,
            picture,
        }
    }

    fn root(&self) -> PathBuf {
        self.dir.join("queue")
    }

    fn export(&self, name: &str, kind: Kind) -> Export {
        Export {
            target: self.dir.join(name),
            picture: self.picture,
            frames: 0..36,
            camera: true,
            kind,
            after: Vec::new(),
        }
    }

    /// What `export` makes without the queue, in a folder beside it.
    fn at_once(&self, export: &Export) -> Vec<u8> {
        let folder = self.dir.join("now");
        std::fs::create_dir_all(&folder).unwrap();
        let export = Export {
            target: folder.join(export.target.file_name().unwrap()),
            ..export.clone()
        };
        let frames = export.frames(self.arena.clone()).unwrap();
        let done = export.write(&frames, None, Steps::NOW).unwrap();
        assert!(done.frames >= 36 && done.files >= 1);
        std::fs::read(export.first(&frames).unwrap()).unwrap()
    }

    fn add(&self, queue: &mut Queue, export: &Export) {
        let frames = export.frames(self.arena.clone()).unwrap();
        let first = export.first(&frames).unwrap();
        queue
            .add(
                &self.root(),
                self.arena.clone(),
                export.clone(),
                &first,
                false,
            )
            .unwrap();
    }

    /// The queue as another run of Sue finds it.
    fn reopened(&self) -> Queue {
        let mut queue = Queue::default();
        queue.take_in(&self.root());
        queue
    }

    /// The jobs' folders on disk.
    fn folders(&self) -> usize {
        fs::list_dir(&self.root(), false)
            .unwrap()
            .iter()
            .filter(|entry| entry.is_dir)
            .count()
    }
}

impl Drop for Bench {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn poll_until(queue: &mut Queue, what: &str, done: impl Fn(&Queue) -> bool) -> Vec<String> {
    let start = Instant::now();
    let mut told = Vec::new();
    loop {
        queue.poll(|job, how| {
            told.push(match how {
                Ok(_) => job.name(),
                Err(why) => format!("{}: {why}", job.name()),
            });
        });
        if done(queue) {
            return told;
        }
        assert!(
            start.elapsed() < Duration::from_secs(120),
            "{what}: {queue:?}"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn movie(format: MovieFormat) -> Kind {
    Kind::Movie(format, MovieSettings::new(48, 34, 24))
}

fn kinds() -> Vec<(&'static str, Kind)> {
    let sequence = SequenceForm {
        digits: 4,
        ..SequenceForm::default()
    };
    let mut kinds = vec![
        ("Walk.avi", movie(MovieFormat::MjpegAvi)),
        ("Walk hq.mov", movie(MovieFormat::ProRes422)),
        ("Walk 4444.mov", movie(MovieFormat::ProRes4444)),
        ("Walk.png", Kind::Sequence(sequence.clone())),
        (
            "Walk.zip",
            Kind::Sequence(SequenceForm {
                archive: true,
                ..sequence
            }),
        ),
        (
            "Walk.gif",
            Kind::Animation(
                AnimationFormat::Gif {
                    loops: None,
                    dither: false,
                },
                Some(Size {
                    pixels: [24, 17],
                    hard: false,
                }),
            ),
        ),
        ("Walk.webp", Kind::Animation(AnimationFormat::WebP, None)),
    ];
    if sue_platform::movie::mp4_available() {
        kinds.push(("Walk.mp4", movie(MovieFormat::Mp4H264)));
    }
    kinds
}

/// An MP4 carries the time it was made: its pictures are counted.
fn same_file(name: &str, a: &[u8], b: &[u8]) {
    if name.ends_with("mp4") {
        for bytes in [a, b] {
            let sizes = bytes.windows(4).position(|kind| kind == b"stsz").unwrap();
            assert_eq!(bytes[sizes + 12..][..4], [0, 0, 0, 36], "{name}");
        }
    } else {
        assert!(a == b, "{name} is another file than the one made at once");
    }
}

#[test]
fn every_format_comes_out_as_if_made_at_once_while_the_picture_changes() {
    let mut bench = Bench::new("formats");
    let kinds = kinds();
    let mut wanted = Vec::new();
    for (name, kind) in &kinds {
        wanted.push(bench.at_once(&bench.export(name, kind.clone())));
    }
    let mut queue = Queue::default();
    for (name, kind) in &kinds {
        bench.add(&mut queue, &bench.export(name, kind.clone()));
    }
    // Drawn over after they were added.
    for layer in crate::doc::layers(&bench.arena, bench.picture) {
        if let Some(bytes) =
            crate::doc::raster_mut(&mut bench.arena, layer.id).and_then(|tile| tile.bytes_mut())
        {
            bytes.fill(77);
        }
    }
    let told = poll_until(&mut queue, "all made", |queue| !queue.busy());
    let first = |name: &str| match name {
        "Walk.png" => "Walk-0001.png".to_owned(),
        name => name.to_owned(),
    };
    let names: Vec<String> = kinds.iter().map(|(name, _)| first(name)).collect();
    assert_eq!(told, names, "one after another, in the order added");
    for ((name, _), wanted) in kinds.iter().zip(&wanted) {
        let made = std::fs::read(bench.dir.join(first(name))).unwrap();
        same_file(name, &made, wanted);
    }
    assert_eq!(bench.folders(), 0, "a finished job leaves nothing behind");
}

#[test]
fn a_stopped_job_goes_on_after_a_restart_with_the_frames_it_has() {
    for (name, kind) in kinds() {
        let bench = Bench::new("resume");
        let export = bench.export(name, kind);
        let wanted = bench.at_once(&export);
        let mut queue = Queue::default();
        // It makes everything and then waits before the file is put in
        // place.
        hold_exports_to(&bench.dir, true);
        bench.add(&mut queue, &export);
        poll_until(
            &mut queue,
            "nearly done",
            |queue| matches!(&queue.jobs[0].state, State::Running(_, run) if run.progress() > 0.9),
        );
        let dir = queue.jobs[0].dir.clone();
        // Another Sue that opens meanwhile leaves the job alone.
        assert!(bench.reopened().jobs.is_empty());
        drop(queue);
        hold_exports_to(&bench.dir, false);
        assert!(!export.target.exists());
        let leftovers = std::fs::read_dir(&bench.dir).unwrap().count();
        assert_eq!(leftovers, 2, "the queue and the one made at once");
        let frames = dir.join(concat!("frames-", env!("CARGO_PKG_VERSION")));
        if export.keeps_frames() {
            // Cut in the middle of a frame, as a crash leaves it.
            let kept = std::fs::read(&frames).unwrap();
            assert!(Store::open(&frames).unwrap().len() >= 30);
            std::fs::write(&frames, &kept[..kept.len() - 5]).unwrap();
        } else {
            assert!(!frames.exists());
        }
        let mut queue = bench.reopened();
        assert_eq!(queue.jobs.len(), 1);
        let told = poll_until(&mut queue, "made", |queue| !queue.busy());
        assert_eq!(told.len(), 1, "{told:?}");
        let first = match name {
            "Walk.png" => "Walk-0001.png",
            name => name,
        };
        same_file(
            name,
            &std::fs::read(bench.dir.join(first)).unwrap(),
            &wanted,
        );
        assert_eq!(bench.folders(), 0);
    }
}

#[test]
fn frames_a_job_has_are_not_made_again() {
    let bench = Bench::new("reuse");
    let export = bench.export("Walk.avi", movie(MovieFormat::MjpegAvi));
    let mut queue = Queue::default();
    hold_export_starts(&bench.dir, true);
    bench.add(&mut queue, &export);
    poll_until(&mut queue, "started", |queue| {
        matches!(queue.jobs[0].state, State::Running(..))
    });
    // A frame no render of these pictures gives.
    let green = sue_core::RasterTile2D::from_bytes(
        48,
        34,
        sue_core::PixelFormat::Rgba8,
        [0, 200, 0, 255].repeat(48 * 34),
    )
    .unwrap();
    let settings = MovieSettings::new(48, 34, 24);
    let packet = sue_io::FrameEncoder::new(MovieFormat::MjpegAvi, settings)
        .unwrap()
        .encode(&green)
        .unwrap();
    let frames = concat!("frames-", env!("CARGO_PKG_VERSION"));
    let mut store = Store::open(&queue.jobs[0].dir.join(frames)).unwrap();
    for _ in 0..20 {
        store.push(&packet).unwrap();
    }
    drop(store);
    hold_export_starts(&bench.dir, false);
    poll_until(&mut queue, "made", |queue| !queue.busy());
    let (made, _) = sue_io::decode_frames(&std::fs::read(&export.target).unwrap()).unwrap();
    assert_eq!(made.len(), 36);
    let is_green = |tile: &sue_core::RasterTile2D| {
        let bytes = tile.bytes().unwrap();
        bytes[1] > 150 && bytes[0] < 60
    };
    assert!(made[..20].iter().all(is_green) && !made[20..].iter().any(is_green));
}

#[test]
fn a_file_that_came_or_changed_since_is_left_alone_until_it_is_moved() {
    for (before, meanwhile) in [(None, "new"), (Some("old"), "newer"), (Some("old"), "odd")] {
        let bench = Bench::new("changed");
        let export = bench.export("Walk.gif", kinds().remove(5).1);
        if let Some(before) = before {
            std::fs::write(&export.target, before).unwrap();
        }
        let mut queue = Queue::default();
        hold_export_starts(&bench.dir, true);
        bench.add(&mut queue, &export);
        poll_until(&mut queue, "started", |queue| {
            matches!(queue.jobs[0].state, State::Running(..))
        });
        std::fs::write(&export.target, meanwhile).unwrap();
        hold_export_starts(&bench.dir, false);
        let told = poll_until(&mut queue, "refused", |queue| !queue.busy());
        assert!(told[0].contains("left alone"), "{told:?}");
        assert_eq!(std::fs::read_to_string(&export.target).unwrap(), meanwhile);
        drop(queue);
        // It still says so after a restart, and is not tried by itself.
        let mut queue = bench.reopened();
        assert!(matches!(&queue.jobs[0].state, State::Failed(_, why) if told[0].contains(why)));
        assert!(!queue.busy());
        std::fs::remove_file(&export.target).unwrap();
        queue.retry(0);
        poll_until(&mut queue, "made", |queue| !queue.busy());
        assert!(matches!(queue.jobs[0].state, State::Done));
        assert!(
            std::fs::read(&export.target)
                .unwrap()
                .starts_with(b"GIF89a")
        );
    }
    // The file it was to replace, still the same, is replaced.
    let bench = Bench::new("same");
    let export = bench.export("Walk.gif", kinds().remove(5).1);
    std::fs::write(&export.target, "old").unwrap();
    let mut queue = Queue::default();
    bench.add(&mut queue, &export);
    poll_until(&mut queue, "made", |queue| !queue.busy());
    assert!(std::fs::read(&export.target).unwrap().starts_with(b"GIF"));
}

#[test]
fn stop_start_and_remove_do_what_they_say_and_stop_outlives_a_restart() {
    let bench = Bench::new("buttons");
    let [one, two] = ["One.avi", "Two.avi"].map(|name| {
        let export = bench.export(name, movie(MovieFormat::MjpegAvi));
        (export.target.clone(), export)
    });
    let mut queue = Queue::default();
    assert!(!queue.open);
    hold_exports_to(&bench.dir, true);
    bench.add(&mut queue, &one.1);
    assert!(queue.open, "the window opens on the first add");
    queue.open = false;
    bench.add(&mut queue, &two.1);
    assert!(!queue.open, "and only then");
    let running = |queue: &Queue| {
        queue
            .jobs
            .iter()
            .filter(|job| matches!(job.state, State::Running(..)))
            .count()
    };
    poll_until(&mut queue, "one runs", |queue| {
        running(queue) == 1 && matches!(queue.jobs[1].state, State::Waiting(_))
    });
    queue.set_stopped(&bench.root(), true);
    poll_until(&mut queue, "stopped", |queue| running(queue) == 0);
    assert!(!queue.busy());
    drop(queue);
    let mut queue = bench.reopened();
    assert_eq!((queue.jobs.len(), queue.stopped), (2, true));
    queue.poll(|_, _| panic!("nothing ends"));
    assert_eq!(running(&queue), 0);
    // One added now waits with the others.
    let three = bench.export("Three.avi", movie(MovieFormat::MjpegAvi));
    bench.add(&mut queue, &three);
    poll_until(&mut queue, "three waits", |queue| {
        matches!(queue.jobs[2].state, State::Waiting(_))
    });
    assert!(queue.stopped);
    queue.set_stopped(&bench.root(), false);
    poll_until(&mut queue, "one runs again", |queue| running(queue) == 1);
    // Remove the running one and a waiting one.
    queue.remove(0);
    queue.remove(2);
    hold_exports_to(&bench.dir, false);
    let told = poll_until(&mut queue, "two is made", |queue| !queue.busy());
    assert_eq!(told, ["Two.avi"]);
    assert!(!one.0.exists() && two.0.exists() && !three.target.exists());
    assert_eq!(bench.folders(), 0);
}

#[test]
fn half_written_jobs_go_and_one_that_takes_sue_down_twice_waits_for_retry() {
    let bench = Bench::new("crash");
    let export = bench.export("Walk.avi", movie(MovieFormat::MjpegAvi));
    let mut queue = Queue::default();
    queue.set_stopped(&bench.root(), true);
    bench.add(&mut queue, &export);
    queue.stopped = true;
    poll_until(&mut queue, "kept", |queue| {
        matches!(queue.jobs[0].state, State::Waiting(_))
    });
    let dir = queue.jobs[0].dir.clone();
    drop(queue);
    // Sue went away before the note was written.
    let half = bench.root().join("000-half");
    std::fs::create_dir_all(&half).unwrap();
    std::fs::write(half.join("picture.sue"), b"part").unwrap();
    std::fs::write(dir.join("tries"), "+").unwrap();
    let queue = bench.reopened();
    assert!(matches!(
        queue.jobs[..],
        [Job {
            state: State::Waiting(_),
            ..
        }]
    ));
    assert!(!half.exists());
    drop(queue);
    std::fs::write(dir.join("tries"), "++").unwrap();
    let mut queue = bench.reopened();
    assert!(matches!(&queue.jobs[0].state, State::Failed(_, why) if why.contains("twice")));
    // The pictures kept for it are gone: it says so in plain words.
    std::fs::write(dir.join("picture.sue"), b"part").unwrap();
    queue.stopped = false;
    queue.retry(0);
    let told = poll_until(&mut queue, "refused", |queue| !queue.busy());
    assert!(told[0].contains("cannot be read"), "{told:?}");
    assert!(!export.target.exists());
}

#[test]
fn an_export_to_a_place_that_is_gone_fails_in_words_and_stays_for_a_retry() {
    let bench = Bench::new("gone");
    // The folder's name is taken by a file.
    std::fs::write(bench.dir.join("Films"), "a file").unwrap();
    let export = bench.export("Films/Walk.mov", movie(MovieFormat::ProRes422));
    let mut queue = Queue::default();
    bench.add(&mut queue, &export);
    let told = poll_until(&mut queue, "failed", |queue| !queue.busy());
    assert_eq!(told.len(), 1);
    std::fs::remove_file(bench.dir.join("Films")).unwrap();
    queue.retry(0);
    poll_until(&mut queue, "made", |queue| !queue.busy());
    assert!(export.target.exists());
}
