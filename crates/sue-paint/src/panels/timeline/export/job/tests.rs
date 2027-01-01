use super::*;

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("sue-job-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn every_kind_of_export_reads_back_as_it_was_written() {
    let mut movie = MovieSettings::new(1921, 803, 30000);
    movie.rate.1 = 1001;
    movie.quality = MovieQuality::High;
    let mut loud = movie;
    loud.sound = Some(MovieSound {
        rate: 48000,
        channels: 2,
    });
    let sequence = SequenceForm {
        prefix: "Shot = 5 ".to_owned(),
        first_number: 1001,
        digits: 6,
        scale: 50,
        crop: true,
        paper: true,
        rate: Some(Rate::new(24000, 1001)),
        format: 1,
        ..SequenceForm::default()
    };
    let mut kinds: Vec<Kind> = MovieFormat::ALL
        .into_iter()
        .flat_map(|format| [Kind::Movie(format, movie), Kind::Movie(format, loud)])
        .collect();
    kinds.extend([
        Kind::Animation(AnimationFormat::Apng, None),
        Kind::Animation(
            AnimationFormat::WebP,
            Some(Size {
                pixels: [33, 7],
                hard: false,
            }),
        ),
        Kind::Animation(
            AnimationFormat::Gif {
                loops: Some(3),
                dither: true,
            },
            Some(Size {
                pixels: [64, 48],
                hard: true,
            }),
        ),
        Kind::Animation(
            AnimationFormat::Gif {
                loops: None,
                dither: false,
            },
            None,
        ),
        Kind::Sheet(SheetForm::default()),
        Kind::Sheet(SheetForm {
            settings: sue_io::sheet::Settings {
                layout: sue_io::sheet::Layout::Grid(7),
                outside: 3,
                between: 1,
                trim: true,
                merge: true,
                scale: 12,
            },
            layers: true,
            data: crate::panels::timeline::Data::Names,
        }),
        Kind::Sequence(sequence.clone()),
        Kind::Sequence(SequenceForm {
            layers: true,
            world: Some(true),
            ..sequence.clone()
        }),
        Kind::Sequence(SequenceForm {
            archive: true,
            rate: None,
            ..sequence
        }),
    ]);
    for kind in kinds {
        let export = Export {
            target: PathBuf::from("N:/Films/Night = train (2).mov"),
            picture: EntityId::new(),
            frames: 12..340,
            camera: false,
            kind,
            after: vec![(EntityId::new(), 0..24), (EntityId::new(), 6..30)],
        };
        let text = export.to_text().unwrap();
        let back = Export::from_text(&text).unwrap_or_else(|| panic!("unread: {text}"));
        assert_eq!(format!("{back:?}"), format!("{export:?}"));
        // A note cut short never becomes another export.
        for cut in text.lines().map(|line| text.replace(line, "")) {
            if let Some(other) = Export::from_text(&cut) {
                assert_eq!(other.target, export.target);
            }
        }
    }
}

#[test]
fn a_store_keeps_its_whole_frames_and_drops_what_was_cut_or_damaged() {
    let dir = folder("store");
    let path = dir.join("frames");
    let frames: [&[u8]; 5] = [b"one", b"one", b"two two", b"two two", b"three"];
    let mut store = Store::open(&path).unwrap();
    for frame in frames {
        store.push(frame).unwrap();
    }
    // A held frame takes 8 bytes.
    let whole = std::fs::read(&path).unwrap();
    assert_eq!(whole.len(), 5 * 8 + 3 + 7 + 5);
    let check = |store: &mut Store, count: usize| {
        assert_eq!(store.len(), count);
        for (index, frame) in frames.iter().enumerate().take(count) {
            assert_eq!(store.read(index).unwrap(), *frame);
        }
    };
    check(&mut store, 5);
    drop(store);
    check(&mut Store::open(&path).unwrap(), 5);
    let ends = [0, 11, 19, 34, 42, whole.len()];
    for cut in 0..whole.len() {
        std::fs::write(&path, &whole[..cut]).unwrap();
        let kept = ends.iter().rposition(|end| *end <= cut).unwrap();
        let mut store = Store::open(&path).unwrap();
        check(&mut store, kept);
        // It goes on from there.
        for frame in &frames[kept..] {
            store.push(frame).unwrap();
        }
        check(&mut store, 5);
        drop(store);
        assert_eq!(std::fs::read(&path).unwrap(), whole);
        // A damaged byte: the frames before it stay.
        let mut damaged = whole.clone();
        damaged[cut] ^= 0x55;
        std::fs::write(&path, &damaged).unwrap();
        check(&mut Store::open(&path).unwrap(), kept);
    }
    std::fs::remove_dir_all(dir).unwrap();
}
