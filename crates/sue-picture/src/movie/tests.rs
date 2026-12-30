//! Movie layers against real files, made with Sue's own MP4 writer in a
//! temporary folder. Where the system cannot write or read one, the tests
//! that need it pass without looking.

use std::path::PathBuf;
use std::time::Duration;

use sue_core::{ComponentRegistry, SueFile, UndoStack};
use sue_platform::time::Instant;

use super::*;
use crate::composite::{Compositor, RenderOptions, flatten_view};
use crate::doc::{self, NewPicture};
use crate::{anim, composite};

/// The picture of frame `n`: its number in two grays, sixteens in the
/// right half and ones in the left.
fn picture(size: [u32; 2], n: u32) -> RasterTile2D {
    let mut rgba = Vec::with_capacity((size[0] * size[1] * 4) as usize);
    for _ in 0..size[1] {
        for x in 0..size[0] {
            let part = if x < size[0] / 2 { n % 16 } else { n / 16 };
            let gray = (part * 16 + 8) as u8;
            rgba.extend_from_slice(&[gray, gray, gray, 255]);
        }
    }
    RasterTile2D::from_bytes(size[0], size[1], PixelFormat::Rgba8, rgba).unwrap()
}

/// The number of the frame that shows at `x` of `row` in `rgba`, `None`
/// where nothing does.
fn number(rgba: &[u8], size: [u32; 2], half: u32) -> Option<u32> {
    let at = |x: u32| {
        let i = ((size[1] / 2 * size[0] + x) * 4) as usize;
        (rgba[i + 3] > 0).then(|| u32::from(rgba[i + 1]) / 16)
    };
    Some(at(size[0] / 2 - half / 2)? + at(size[0] / 2 + half / 2)? * 16)
}

/// A movie of `frames` frames, `None` where the system has no encoder or
/// no decoder.
fn file(name: &str, size: [u32; 2], rate: (u32, u32), frames: u32) -> Option<PathBuf> {
    file_with(name, size, rate, frames, None)
}

/// As [`file()`], with the stereo sound `pcm` at 48 kHz.
fn file_with(
    name: &str,
    size: [u32; 2],
    rate: (u32, u32),
    frames: u32,
    pcm: Option<&[f32]>,
) -> Option<PathBuf> {
    use sue_io::{MovieFormat, MovieSettings};
    if !sue_platform::movie::mp4_available() || !video::available() {
        return None;
    }
    let mut settings = MovieSettings::new(size[0], size[1], 24);
    settings.rate = rate;
    settings.sound = pcm.map(|_| sue_io::MovieSound {
        rate: 48_000,
        channels: 2,
    });
    let mut sink = sue_platform::movie::open(MovieFormat::Mp4H264, settings).unwrap();
    if let Some(pcm) = pcm {
        sink.push_sound(pcm).unwrap();
    }
    for n in 0..frames {
        sink.push_frame(&picture(size, n)).unwrap();
    }
    let bytes = sink.finish().unwrap();
    let path = std::env::temp_dir().join(format!("sue-movie-{name}-{}.mp4", std::process::id()));
    std::fs::write(&path, bytes).unwrap();
    Some(path)
}

struct Scene {
    arena: Arena,
    history: UndoStack<Arena>,
    page: EntityId,
    layer: EntityId,
}

const SIZE: [u32; 2] = [96, 64];

impl Scene {
    /// A canvas with a movie of 96 by 64 taken in at `frame` of a timeline
    /// of `length` frames at `rate` (none: the movie makes one).
    fn new(found: Found, timeline: Option<(Rate, u32)>, frame: u32) -> Self {
        let mut arena = Arena::new();
        let mut history = UndoStack::new();
        let (edit, page) = doc::create(&NewPicture {
            width: SIZE[0],
            height: SIZE[1],
            paper: None,
            ..NewPicture::default()
        })
        .unwrap();
        history.apply(&mut arena, edit).unwrap();
        if let Some((rate, length)) = timeline {
            let edit = anim::new_timeline_at_rate(&arena, page, rate, length);
            history.apply(&mut arena, edit).unwrap();
        }
        let (edit, layer) = anim::movie::import(&arena, page, None, "Walk", found, frame).unwrap();
        history.apply(&mut arena, edit).unwrap();
        Self {
            arena,
            history,
            page,
            layer,
        }
    }

    fn view(&self, frame: u32) -> FrameView {
        anim::frame_view(&self.arena, self.page, frame, None, None).unwrap()
    }

    /// The movie's frame an export shows on `frame`.
    fn exported(&self, frame: u32) -> Option<u32> {
        let view = self.view(frame);
        let flat = flatten_view(
            &self.arena,
            self.page,
            RenderOptions::default(),
            Some(&view),
        )
        .unwrap();
        number(flat.bytes().unwrap(), SIZE, SIZE[0] / 2)
    }

    /// What a screen shows on `frame` once every picture is there.
    fn settled(&self, screen: &mut Compositor, frame: u32) -> u32 {
        let started = Instant::now();
        loop {
            let mut view = self.view(frame);
            let waiting = resolve(&self.arena, &mut view, 2);
            screen.set_view(Some(view));
            screen.sync(&self.arena);
            if !waiting {
                return number(screen.display().0, SIZE, SIZE[0] / 2).unwrap();
            }
            assert!(started.elapsed() < Duration::from_secs(20), "frame {frame}");
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

#[test]
fn a_movie_is_one_layer_that_follows_the_timeline_and_comes_back_on_undo() {
    let Some(path) = file("one", SIZE, (24, 1), 40) else {
        return;
    };
    let found = read(&path, Some(SIZE)).unwrap();
    std::fs::remove_file(&path).unwrap();
    assert_eq!(
        found.facts,
        Facts {
            rate: Rate::FPS_24,
            frames: 40
        }
    );
    let mut scene = Scene::new(found, Some((Rate::FPS_24, 12)), 5);
    // One layer, and the timeline grew to hold the movie from frame 5.
    assert_eq!(anim::length(&scene.arena, scene.page), 45);
    for (frame, want) in [
        (5, Some(0)),
        (6, Some(1)),
        (44, Some(39)),
        (30, Some(25)),
        (4, None),
    ] {
        assert_eq!(scene.exported(frame), want, "frame {frame}");
    }
    // Moved to start at frame 8, by its clip alone.
    let mut sequence = anim::timeline(&scene.arena, scene.page).unwrap().clone();
    let track = anim::setup::track_of_layer(&sequence, scene.layer).unwrap();
    for clip in sequence.tracks[track].clips_mut() {
        clip.start = sue_core::Time::from_frames(8, Rate::FPS_24);
    }
    let edit = anim::set(scene.page, sequence, "Move");
    scene.history.apply(&mut scene.arena, edit).unwrap();
    assert_eq!(scene.exported(7), None);
    assert_eq!(scene.exported(8), Some(0));
    scene.history.undo(&mut scene.arena).unwrap();
    assert_eq!(scene.exported(5), Some(0));
    // The import itself, away and back.
    scene.history.undo(&mut scene.arena).unwrap();
    assert!(scene.arena.get_by_id(scene.layer).is_err());
    assert_eq!(anim::length(&scene.arena, scene.page), 12);
    scene.history.redo(&mut scene.arena).unwrap();
    assert_eq!(scene.exported(9), Some(4));
}

#[test]
fn a_movie_keeps_its_own_speed_on_a_timeline_of_another_rate() {
    let Some(path) = file("speed", SIZE, (30, 1), 60) else {
        return;
    };
    let found = read(&path, None).unwrap();
    std::fs::remove_file(&path).unwrap();
    let scene = Scene::new(found, Some((Rate::FPS_24, 12)), 0);
    // Two seconds.
    assert_eq!(anim::length(&scene.arena, scene.page), 48);
    assert_eq!(scene.exported(4), Some(5));
    assert_eq!(scene.exported(24), Some(30));
    assert_eq!(scene.exported(47), Some(58));
}

#[test]
fn every_frame_is_the_right_one_at_broadcast_rates() {
    let Some(path) = file("ntsc", SIZE, (24_000, 1001), 50) else {
        return;
    };
    let found = read(&path, None).unwrap();
    std::fs::remove_file(&path).unwrap();
    assert_eq!(found.facts.frames, 50);
    let rate = found.facts.rate;
    assert!((rate.as_f64() - 23.976).abs() < 0.001, "{rate:?}");
    let scene = Scene::new(found, None, 3);
    // Without a timeline one is made, as long as the movie.
    assert_eq!(anim::length(&scene.arena, scene.page), 50);
    for frame in 0..50 {
        assert_eq!(scene.exported(frame), Some(frame));
    }
}

#[test]
fn the_canvas_never_waits_and_keeps_the_last_picture_until_the_right_one() {
    let Some(path) = file("live", SIZE, (24, 1), 200) else {
        return;
    };
    let found = read(&path, None).unwrap();
    std::fs::remove_file(&path).unwrap();
    let scene = Scene::new(found, None, 0);
    let mut screen = Compositor::new(scene.page);
    // Nothing decoded yet: the first picture stands in.
    let mut view = scene.view(120);
    let started = Instant::now();
    assert!(resolve(&scene.arena, &mut view, 2));
    assert!(matches!(
        view.movies[0].picture,
        Some(Picture::Nearby(None))
    ));
    screen.set_view(Some(view));
    screen.sync(&scene.arena);
    assert_eq!(number(screen.display().0, SIZE, SIZE[0] / 2), Some(0));
    assert!(started.elapsed() < Duration::from_millis(500));
    assert_eq!(scene.settled(&mut screen, 120), 120);
    // Each picture seen on the way is no further off than the last one.
    let mut view = scene.view(60);
    let mut far = 60;
    let started = Instant::now();
    while resolve(&scene.arena, &mut view, 2) {
        let Some(Picture::Nearby(Some(near))) = &view.movies[0].picture else {
            panic!("a picture stays");
        };
        assert!(near.index.abs_diff(60) <= far, "{} after {far}", near.index);
        far = near.index.abs_diff(60);
        assert!(started.elapsed() < Duration::from_secs(20));
        view = scene.view(60);
    }
    for frame in [60, 61, 10, 199, 0, 100, 99] {
        assert_eq!(scene.settled(&mut screen, frame), frame);
    }
    // The memory they share stays within its limit.
    assert!(frames::lock(&room().cache).bytes() <= LIVE);
}

#[test]
fn before_and_after_the_movie_nothing_shows() {
    let Some(path) = file("ends", SIZE, (24, 1), 10) else {
        return;
    };
    let found = read(&path, None).unwrap();
    std::fs::remove_file(&path).unwrap();
    let mut scene = Scene::new(found, Some((Rate::FPS_24, 30)), 4);
    assert_eq!(anim::length(&scene.arena, scene.page), 30);
    // Its clip pulled out past the end of the movie.
    let mut sequence = anim::timeline(&scene.arena, scene.page).unwrap().clone();
    let track = anim::setup::track_of_layer(&sequence, scene.layer).unwrap();
    for clip in sequence.tracks[track].clips_mut() {
        clip.duration = sue_core::Time::from_frames(26, Rate::FPS_24);
    }
    let edit = anim::set(scene.page, sequence, "Longer");
    scene.history.apply(&mut scene.arena, edit).unwrap();
    assert_eq!(scene.exported(3), None);
    assert_eq!(scene.exported(13), Some(9));
    assert_eq!(scene.exported(14), None);
    assert_eq!(scene.exported(29), None);
    let mut view = scene.view(29);
    assert!(!resolve(&scene.arena, &mut view, 2));
    assert!(take_trouble().is_empty());
}

#[test]
fn a_movie_survives_saving_duplicating_and_rasterizing() {
    let Some(path) = file("saved", SIZE, (24, 1), 20) else {
        return;
    };
    let found = read(&path, None).unwrap();
    std::fs::remove_file(&path).unwrap();
    let mut scene = Scene::new(found, Some((Rate::FPS_24, 30)), 3);
    let mut registry = ComponentRegistry::new();
    sue_model::register(&mut registry);
    let mut file = SueFile::new();
    file.set_arena(&scene.arena);
    let loaded = SueFile::from_bytes(&file.to_bytes())
        .unwrap()
        .arena(&registry)
        .unwrap();
    let (_, movie, facts) = of_layer(&loaded, scene.layer).unwrap();
    assert_eq!(facts.frames, 20);
    assert_eq!(movie.format, "mp4");
    let before = std::mem::replace(&mut scene.arena, loaded);
    assert_eq!(scene.exported(13), Some(10));
    scene.arena = before;

    let (edit, copies) = doc::duplicate_layers(&scene.arena, scene.page, &[scene.layer]).unwrap();
    scene.history.apply(&mut scene.arena, edit).unwrap();
    let copy = copies[0];
    let (_, copied, _) = of_layer(&scene.arena, copy).unwrap();
    let (_, original, _) = of_layer(&scene.arena, scene.layer).unwrap();
    assert!(
        sue_core::Shared::ptr_eq(&copied.bytes, &original.bytes),
        "the file is shared, not copied"
    );
    let edit = doc::delete_layers(&scene.arena, scene.page, &[scene.layer]).unwrap();
    scene.history.apply(&mut scene.arena, edit).unwrap();
    assert_eq!(scene.exported(7), Some(4), "the copy keeps its place");
    scene.history.undo(&mut scene.arena).unwrap();

    let (edit, baked) = doc::rasterize_at(&scene.arena, scene.page, scene.layer, 14).unwrap();
    scene.history.apply(&mut scene.arena, edit).unwrap();
    assert!(of_layer(&scene.arena, baked).is_none());
    let baked = doc::raster(&scene.arena, baked).unwrap();
    assert_eq!(number(baked.bytes().unwrap(), SIZE, SIZE[0] / 2), Some(11));
}

#[test]
fn a_movie_brings_its_sound_where_it_starts_in_the_same_step() {
    // Silent for a second, then a tone for one.
    let pcm: Vec<f32> = (0..96_000)
        .flat_map(|n| {
            let tone = (n as f32 * 440.0 * std::f32::consts::TAU / 48_000.0).sin();
            [if n < 48_000 { 0.0 } else { tone * 0.5 }; 2]
        })
        .collect();
    let Some(path) = file_with("sound", [160, 96], (24, 1), 48, Some(&pcm)) else {
        return;
    };
    let found = read(&path, None).unwrap();
    std::fs::remove_file(&path).unwrap();
    let Sound::Kept(sound) = &found.sound else {
        panic!("it has sound: {:?}", found.sound);
    };
    assert_eq!((sound.sample_rate(), sound.channels()), (48_000, 2));
    assert_eq!(sound.frames(), 96_000, "as long as the pictures");

    let mut scene = Scene::new(found, Some((Rate::FPS_24, 24)), 12);
    let sequence = anim::timeline(&scene.arena, scene.page).unwrap();
    let mix = anim::mix(&scene.arena, sequence).unwrap();
    // Half a second into the timeline, the tone a second later.
    let loud = |from: f32| {
        let from = (from * 48_000.0) as usize * 2;
        mix.samples()[from..from + 4_800]
            .iter()
            .fold(0.0_f32, |most, v| most.max(v.abs()))
    };
    assert!(loud(1.3) < 0.02, "{}", loud(1.3));
    assert!(loud(1.6) > 0.3, "{}", loud(1.6));

    scene.history.undo(&mut scene.arena).unwrap();
    let left = anim::timeline(&scene.arena, scene.page).unwrap();
    assert!(anim::mix(&scene.arena, left).is_none(), "one step to undo");
}

#[test]
fn without_a_decoder_the_layer_is_empty_and_says_why_once() {
    // What another system wrote.
    let found = Found {
        movie: Encoded::new("mp4", vec![1, 2, 3]),
        facts: Facts {
            rate: Rate::FPS_24,
            frames: 24,
        },
        first: picture(SIZE, 3),
        sound: Sound::None,
    };
    let scene = Scene::new(found, None, 0);
    video::pretend_no_decoder(true);
    assert!(read(std::path::Path::new("any.mp4"), None).is_err());
    let mut view = scene.view(5);
    assert!(!resolve(&scene.arena, &mut view, 2));
    let mut screen = Compositor::new(scene.page);
    screen.set_view(Some(view));
    screen.sync(&scene.arena);
    assert_eq!(scene.exported(6), None);
    let _ = composite::flatten(&scene.arena, scene.page, RenderOptions::default());
    let told = take_trouble();
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(told[0].contains("Walk"));
    resolve(&scene.arena, &mut scene.view(7), 2);
    assert!(take_trouble().is_empty());
}

#[test]
fn a_damaged_movie_is_empty_and_says_why_once() {
    if !video::available() {
        return;
    }
    let found = Found {
        movie: Encoded::new("mp4", b"not a movie at all".to_vec()),
        facts: Facts {
            rate: Rate::FPS_24,
            frames: 24,
        },
        first: picture(SIZE, 3),
        sound: Sound::None,
    };
    let scene = Scene::new(found, None, 0);
    let started = Instant::now();
    while resolve(&scene.arena, &mut scene.view(5), 2) {
        assert!(started.elapsed() < Duration::from_secs(20));
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(scene.exported(6), None);
    assert_eq!(take_trouble().len(), 1);
}

#[test]
fn a_file_over_the_limit_or_without_pictures_is_refused_in_words() {
    let path = std::env::temp_dir().join(format!("sue-movie-large-{}.mp4", std::process::id()));
    let file = std::fs::File::create(&path).unwrap();
    // Sparse: nothing is written.
    file.set_len(LARGEST + 1).unwrap();
    drop(file);
    let error = read(&path, None).unwrap_err();
    std::fs::remove_file(&path).unwrap();
    if video::available() {
        assert!(error.contains("1,024 MB"), "{error}");
    }
    assert!(read(&path, None).is_err());
}

#[test]
fn sizes_fit_the_canvas_with_even_sides() {
    assert_eq!(fit([1920, 1080], None), (1920, 1080));
    assert_eq!(fit([3840, 2160], Some([1920, 1080])), (1920, 1080));
    assert_eq!(fit([640, 360], Some([1920, 1080])), (640, 360));
    assert_eq!(fit([1080, 1920], Some([1000, 700])), (394, 700));
    assert_eq!(fit([3, 1], None), (4, 2));
}

#[test]
fn a_movie_stored_on_its_side_is_known_by_its_matrix() {
    fn boxed(kind: &[u8; 4], contents: &[u8]) -> Vec<u8> {
        let length = (contents.len() as u32 + 8).to_be_bytes();
        [&length, &kind[..], contents].concat()
    }
    let track = |handler: &[u8; 4], matrix: [i32; 4], version: u8| {
        let mut head = vec![version];
        head.resize(if version == 1 { 52 } else { 40 }, 0);
        let [a, b, c, d] = matrix.map(|value| (value << 16).to_be_bytes());
        for value in [a, b, [0; 4], c, d] {
            head.extend(value);
        }
        head.extend([0; 24]);
        let about = boxed(b"hdlr", &[&[0; 8], &handler[..], &[0; 12]].concat());
        let inside = [boxed(b"tkhd", &head), boxed(b"mdia", &about)].concat();
        boxed(b"trak", &inside)
    };
    let film = |tracks: &[Vec<u8>]| {
        [
            boxed(b"ftyp", b"isom"),
            boxed(
                b"moov",
                &[boxed(b"mvhd", &[0; 100]), tracks.concat()].concat(),
            ),
        ]
        .concat()
    };
    let (upright, side) = ([1, 0, 0, 1], [0, 1, -1, 0]);
    for version in [0, 1] {
        let sound = track(b"soun", side, version);
        assert!(turned(&film(&[
            sound.clone(),
            track(b"vide", side, version)
        ])));
        assert!(!turned(&film(&[sound, track(b"vide", upright, version)])));
        assert!(!turned(&film(&[track(b"vide", [-1, 0, 0, -1], version)])));
    }
    // Cut short or not a movie: no answer, no panic.
    let whole = film(&[track(b"vide", side, 0)]);
    for end in 0..whole.len() {
        assert!(!turned(&whole[..end]));
    }
    assert!(!turned(&[
        0, 0, 0, 1, b'm', b'o', b'o', b'v', 0, 0, 0, 0, 0, 0, 0, 3
    ]));
}

#[test]
fn quitting_leaves_no_copy_of_the_movie_behind() {
    let Some(path) = file("quit", SIZE, (24, 1), 8) else {
        return;
    };
    let found = read(&path, Some(SIZE)).unwrap();
    std::fs::remove_file(&path).unwrap();
    let scene = Scene::new(found, None, 0);
    let mut screen = Compositor::new(scene.page);
    assert_eq!(scene.settled(&mut screen, 3), 3);
    let copy = {
        let (_, encoded, _) = of_layer(&scene.arena, scene.layer).unwrap();
        Kept::of(encoded).path().to_path_buf()
    };
    close();
    assert!(!copy.exists());
    // Sue may go on after all.
    assert_eq!(scene.settled(&mut screen, 5), 5);
}
