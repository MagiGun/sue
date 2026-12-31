//! The movie clock advances even while the same exposure is on screen.

mod world;

use super::{
    Done, Frames, MovieForm, MoviePlan, Range, Steps, fitted, movie_error, movie_frames,
    movie_sound, scaled, write_movie_output,
};
use crate::{anim, doc};
use std::sync::Arc;
use sue_core::{Arena, Color, EntityId, PCMFloat1D, Rate, ReversibleTransaction, SueFile, Time};
use sue_io::MovieSettings;
use sue_platform::time::Instant;

fn write_movie(
    target: &std::path::Path,
    frames: &Frames,
    form: &MovieForm,
    steps: Steps<'_>,
) -> Result<Done, String> {
    write_movie_output(target, frames, form.chosen(), form.settings(), None, steps)
        .map(|(done, _)| done)
}

/// Hands every frame of a movie to `send`, with the sound under it.
pub(super) fn encode_movie(
    frames: &Frames,
    settings: MovieSettings,
    paper: bool,
    steps: Steps<'_>,
    mut send: impl FnMut(&sue_core::RasterTile2D, &[f32]) -> Result<(), sue_io::MovieError>,
) -> Result<usize, String> {
    let mut settings = settings;
    let mut mix = movie_sound(frames, &mut settings);
    let mut sound = Vec::new();
    let (total, pictures) = movie_frames(frames, settings, paper, 0, steps)?;
    for picture in pictures {
        let (at, frame, _) = picture?;
        if let Some(mix) = &mut mix {
            mix.under(settings, at, &mut sound);
        }
        send(&frame, &sound).map_err(movie_error)?;
    }
    steps.go_on()?;
    Ok(total)
}

fn movie(arena: Arena, picture: EntityId) -> Frames {
    let sequence = anim::timeline(&arena, picture).unwrap().clone();
    assert!(anim::length(&arena, picture) >= 36);
    assert_eq!(sequence.rate, sue_core::Rate::new(24, 1));
    Frames {
        output: anim::setup::OutputFrame::of(&arena, picture).map(|output| output.rect()),
        arena: arena.into(),
        picture,
        frames: 0..36,
        camera: true,
        sequence,
        after: Vec::new(),
    }
}

fn two_holds(width: u32, height: u32) -> (Frames, EntityId) {
    let mut arena = Arena::new();
    let (mut made, picture) = doc::create(&doc::NewPicture {
        width,
        height,
        paper: Some(Color::srgb8(255, 255, 255)),
        ..doc::NewPicture::default()
    })
    .unwrap();
    made.apply(&mut arena).unwrap();
    anim::new_timeline(&arena, picture, 24, 36)
        .apply(&mut arena)
        .unwrap();
    let folder = anim::track_folder(&anim::timeline(&arena, picture).unwrap().tracks[0]).unwrap();
    for (frame, ink) in [(0, [0, 0, 0, 255]), (18, [255, 0, 0, 255])] {
        let (mut edit, layer) = anim::new_cel(&arena, picture, folder, frame).unwrap();
        edit.apply(&mut arena).unwrap();
        for pixel in doc::raster_mut(&mut arena, layer)
            .unwrap()
            .bytes_mut()
            .unwrap()
            .as_chunks_mut::<4>()
            .0
        {
            pixel.copy_from_slice(&ink);
        }
    }
    (movie(arena, picture), folder)
}

/// The pictures of [`two_holds`] on their own.
pub(crate) fn two_holds_arena(width: u32, height: u32) -> (Arena, EntityId) {
    let frames = two_holds(width, height).0;
    (Arc::unwrap_or_clone(frames.arena), frames.picture)
}

#[test]
fn movie_and_animated_export_default_to_the_exact_timeline_clock() {
    use crate::dialogs::{AnimDialog, Dialog};
    use crate::studio::SuePaint;

    for rate in [
        Rate::FPS_23_976,
        Rate::FPS_29_97,
        Rate::FPS_59_94,
        Rate::new(2997, 100),
        Rate::FPS_24,
    ] {
        crate::canvas::with_test_layers(vec![], |paint, cx, _| {
            let picture = paint.picture().unwrap();
            let length = rate.numerator();
            let edit = anim::new_timeline_at_rate(&cx.world.arena, picture, rate, length);
            assert!(SuePaint::apply(cx, edit));
            paint.ask_export_animation(cx, "file.export.movie");
            let Some(Dialog::Anim(dialog)) = paint.dialog.take() else {
                panic!("movie dialog")
            };
            let AnimDialog::Movie(mut form, plan) = *dialog else {
                panic!("movie form")
            };
            assert_eq!((form.source_rate, form.rate), (rate, rate));
            let shown = plan.review(&form);
            assert_eq!((shown.start, shown.end), (1, length));
            assert_eq!(shown.frames, length as usize);
            assert!(!shown.sound && !shown.needs_aac);
            form.has_sound = true;
            let settings = form.settings();
            assert_eq!(settings.rate, (rate.numerator(), rate.denominator()));
            // The numerator in frames is exactly the denominator in seconds.
            let seconds = u64::from(rate.denominator());
            assert_eq!(
                settings.frame_time(u64::from(length)),
                seconds * sue_io::TICKS_PER_SECOND
            );
            assert_eq!(settings.sound_frames(length as usize), seconds * 48_000);
            assert!(super::retimed(length, rate, form.rate).eq(0..length));
            form.rate = Rate::FPS_24;
            assert_eq!(form.settings().rate, (24, 1));
            assert_eq!(
                super::retimed(length, rate, form.rate).len(),
                seconds as usize * 24
            );

            paint.ask_export_animation(cx, "file.export.apng");
            let Some(Dialog::Anim(dialog)) = paint.dialog.take() else {
                panic!("animated dialog")
            };
            let AnimDialog::Animated(form) = *dialog else {
                panic!("animated form")
            };
            assert_eq!(form.rate, rate);
            assert_eq!(anim::timeline(&cx.world.arena, picture).unwrap().rate, rate);
        });
    }
}

#[test]
fn slow_movie_sources_keep_their_duration_with_a_bounded_output() {
    let (mut frames, _) = two_holds(8, 8);
    frames.frames = 0..1;
    let settings = MovieSettings::new(8, 8, 24);
    frames.sequence.rate = Rate::new(1, 2);
    let count = encode_movie(&frames, settings, true, Steps::NOW, |_, _| Ok(())).unwrap();
    assert_eq!(count, 48);
    frames.sequence.rate = Rate::new(1, u32::MAX);
    assert!(
        encode_movie(&frames, settings, true, Steps::NOW, |_, _| {
            panic!("an unbounded export reached the sink")
        })
        .is_err()
    );
}

#[test]
fn movie_review_follows_the_exact_edges_of_the_mix() {
    let (mut frames, _) = two_holds(64, 48);
    let pcm = PCMFloat1D::new(48_000, 1, vec![0.25; 24_000]).unwrap();
    let (mut edit, _) = anim::add_audio(frames.picture, &frames.sequence, "Line", pcm, 0);
    edit.apply(Arc::make_mut(&mut frames.arena)).unwrap();
    let sequence = anim::timeline(&frames.arena, frames.picture).unwrap();
    let plan = MoviePlan::new(
        36,
        sequence.rate,
        (12, 35),
        anim::audio::Mixer::new(&frames.arena, sequence),
        false,
    );
    assert!(plan.has_audio(Range::All));
    assert!(plan.has_audio(Range::Frames(12, 12)));
    assert!(!plan.has_audio(Range::Frames(13, 13)));
    assert!(!plan.has_audio(Range::Played));
    let formats = sue_io::MovieFormat::ALL;
    assert_eq!(plan.initial_format(Range::All, &formats), 1);
    assert_eq!(plan.initial_format(Range::Played, &formats), 0);
}

#[test]
fn fractional_movie_cuts_align_holds_and_audio_at_both_edges() {
    let (mut frames, _) = two_holds(8, 8);
    let source = Rate::FPS_29_97;
    anim::edit_timeline_at_rate(&frames.arena, frames.picture, source, 36)
        .unwrap()
        .apply(Arc::make_mut(&mut frames.arena))
        .unwrap();
    let pcm = PCMFloat1D::new(
        48_000,
        1,
        (0..60_000).map(|i| i as f32 / 60_000.0).collect(),
    )
    .unwrap();
    let sequence = anim::timeline(&frames.arena, frames.picture).unwrap();
    let (mut edit, _) = anim::add_audio(frames.picture, sequence, "Ramp", pcm, 0);
    edit.apply(Arc::make_mut(&mut frames.arena)).unwrap();
    frames.sequence = anim::timeline(&frames.arena, frames.picture)
        .unwrap()
        .clone();
    let range = Range::Frames(17, 21);
    frames.frames = range.frames(36, (0, 35));
    assert_eq!(frames.samples(), 25_625..33_633);
    let full = anim::mix(&frames.arena, &frames.sequence).unwrap();
    let selected = &full.samples()[25_625 * 2..33_633 * 2];
    for (rate, expected) in [
        (source, 5),
        (Rate::FPS_23_976, 4),
        (Rate::FPS_59_94, 10),
        (Rate::new(28, 1), 5),
    ] {
        let form = MovieForm {
            formats: vec![sue_io::MovieFormat::MjpegAvi],
            format: 0,
            size: [8, 8],
            source: [8, 8],
            keep_shape: true,
            source_rate: source,
            rate,
            quality: sue_io::MovieQuality::Normal,
            camera: true,
            sound: true,
            has_sound: true,
            range,
        };
        let plan = MoviePlan::new(
            36,
            source,
            (16, 20),
            anim::audio::Mixer::new(&frames.arena, &frames.sequence),
            false,
        );
        let summary = plan.review(&form);
        assert_eq!(
            (summary.start, summary.end, summary.frames),
            (17, 21, expected)
        );
        assert!(summary.sound && !summary.needs_aac);
        let mut video = form.clone();
        video.range = Range::Played;
        video.formats = sue_io::MovieFormat::ALL.to_vec();
        video.size = [641, 479];
        let with_voice = plan.review(&video);
        assert_eq!(with_voice.frames, expected);
        assert_eq!(with_voice.size, [642, 480]);
        assert!(with_voice.needs_aac);
        video.sound = false;
        assert!(!plan.review(&video).needs_aac);
        let settings = form.settings();
        let mut avi = sue_io::MjpegAvi::sink(settings).unwrap();
        let mut audio = Vec::new();
        let n = encode_movie(&frames, settings, true, Steps::NOW, |tile, sound| {
            audio.extend_from_slice(sound);
            avi.write_sound(sound)?;
            avi.write_frame(tile)
        })
        .unwrap();
        assert_eq!(n, expected);
        assert_eq!(audio.len(), settings.sound_frames(n) as usize * 2);
        assert_eq!(&audio[..selected.len()], selected);
        // Rounding to five frames at 28 fps extends the cut by 563 samples.
        assert!(audio[selected.len()..].iter().all(|v| *v == 0.0));
        let (decoded, back) = sue_io::decode_frames_at_rate(&avi.finish()).unwrap();
        assert_eq!((decoded.len(), back), (expected, rate));
        assert!(decoded[0].bytes().unwrap()[0] < 16);
        assert!(decoded[n - 1].bytes().unwrap()[0] > 200);
    }
}

/// Cuts of other rates and shapes follow one another in one movie: each
/// begins with its own first picture and its own sound.
#[test]
fn several_timelines_make_one_movie_in_a_row() {
    let noted = |mut frames: Frames, level: f32| {
        let pcm = PCMFloat1D::new(48_000, 1, vec![level; 96_000]).unwrap();
        let (mut edit, _) = anim::add_audio(frames.picture, &frames.sequence, "Note", pcm, 0);
        let arena = Arc::make_mut(&mut frames.arena);
        edit.apply(arena).unwrap();
        frames.sequence = anim::timeline(arena, frames.picture).unwrap().clone();
        frames
    };
    let mut first = noted(two_holds(8, 8).0, 0.25);
    first.frames = 0..12;
    // Twice as wide, at half the rate: ten frames are twenty.
    let mut wide = two_holds(16, 8).0;
    wide.sequence.rate = Rate::new(12, 1);
    wide.frames = 13..23;
    let mut last = noted(two_holds(8, 8).0, 0.5);
    last.frames = 18..24;
    let mut settings = MovieSettings::new(8, 8, 24);
    settings.sound = Some(sue_io::MovieSound {
        rate: anim::MIX_RATE,
        channels: 2,
    });
    let alone = |frames: &Frames| {
        let (mut pictures, mut sound) = (Vec::new(), Vec::new());
        encode_movie(frames, settings, true, Steps::NOW, |tile, block| {
            pictures.push(tile.clone());
            sound.extend_from_slice(block);
            Ok(())
        })
        .unwrap();
        (pictures, sound)
    };
    let (one, three) = (alone(&first), alone(&last));
    let two: Vec<_> = (0..10).map(|index| wide.render(index).unwrap()).collect();
    first.after = vec![wide, last];
    let (pictures, sound) = alone(&first);
    assert_eq!(pictures.len(), 12 + 20 + 6);
    assert_eq!(pictures[..12], one.0);
    assert_eq!(pictures[32..], three.0);
    assert_ne!(one.0[0], three.0[0]);
    for (index, tile) in pictures[12..32].iter().enumerate() {
        // It keeps its shape between two black bars.
        assert_eq!(*tile, fitted(two[index / 2].clone(), [8, 8], true));
        let (rows, _) = tile.bytes().unwrap().as_chunks::<{ 8 * 4 }>();
        for bar in [0, 1, 6, 7] {
            assert_eq!(rows[bar].to_vec(), [0, 0, 0, 255].repeat(8), "row {bar}");
        }
        let own = scaled(two[index / 2].clone(), [8, 4]);
        assert!(rows[2][..] == own.bytes().unwrap()[..32]);
    }
    let block = 2_000 * 2;
    assert_eq!(sound.len(), 38 * block);
    assert_eq!(sound[..12 * block], one.1);
    assert!(
        sound[12 * block..32 * block]
            .iter()
            .all(|level| *level == 0.0)
    );
    assert_eq!(sound[32 * block..], three.1);
    assert!(sound[33 * block] > sound[6 * block] && sound[6 * block] > 0.1);

    // Kept frames go on where they were, in the middle of a cut too.
    for from in [5, 12, 20, 35] {
        let (total, rest) = movie_frames(&first, settings, true, from, Steps::NOW).unwrap();
        let rest: Vec<_> = rest.map(|picture| picture.unwrap()).collect();
        assert_eq!((total, rest.len()), (38, 38 - from));
        for (at, tile, _) in rest {
            assert_eq!(tile, pictures[at], "{at} from {from}");
        }
    }
}

#[test]
fn held_cels_reuse_the_scaled_tile_while_audio_and_keys_advance() {
    let (mut frames, folder) = two_holds(8, 8);
    let pcm = PCMFloat1D::new(
        48_000,
        1,
        (0..72_000).map(|i| i as f32 / 72_000.0).collect(),
    )
    .unwrap();
    let (mut edit, _) = anim::add_audio(frames.picture, &frames.sequence, "Ramp", pcm, 0);
    edit.apply(Arc::make_mut(&mut frames.arena)).unwrap();
    frames.sequence = anim::timeline(&frames.arena, frames.picture)
        .unwrap()
        .clone();
    let mut sent = Vec::new();
    let mut audio = Vec::new();
    let mut settings = MovieSettings::new(4, 4, 24);
    settings.sound = Some(sue_io::MovieSound {
        rate: anim::MIX_RATE,
        channels: 2,
    });
    let n = encode_movie(&frames, settings, true, Steps::NOW, |tile, sound| {
        sent.push(tile.clone());
        audio.extend_from_slice(sound);
        Ok(())
    })
    .unwrap();
    assert_eq!(n, 36);
    assert_eq!(audio.len(), 72_000 * 2);
    assert!(
        audio
            == anim::mix(&frames.arena, &frames.sequence)
                .unwrap()
                .samples()
    );
    assert_ne!(sent[0], sent[18]);
    for (index, tile) in sent.iter().enumerate() {
        assert_eq!(tile, &scaled(frames.render(index).unwrap(), [4, 4]));
        assert!(std::ptr::eq(
            tile.bytes().unwrap(),
            sent[index / 18 * 18].bytes().unwrap()
        ));
    }
    // The same exposed cel can still change every frame.
    for (index, alpha) in [(0, 1.0), (17, 0.0)] {
        anim::motion::key(
            &frames.arena,
            folder,
            Time::from_frames(index, frames.sequence.rate),
            &[(anim::motion::OPACITY, alpha)],
            anim::motion::Ease::Linear,
        )
        .apply(Arc::make_mut(&mut frames.arena))
        .unwrap();
    }
    frames.frames = 4..12;
    sent.clear();
    encode_movie(
        &frames,
        MovieSettings::new(8, 8, 48),
        true,
        Steps::NOW,
        |tile, _| {
            sent.push(tile.clone());
            Ok(())
        },
    )
    .unwrap();
    assert_eq!(sent.len(), 16);
    assert_ne!(sent[0], sent[2]);
    for (index, tile) in sent.iter().enumerate() {
        assert_eq!(tile, &frames.render(index / 2).unwrap());
    }
}

/// Optional SUE_MOVIE_BENCH_PROJECT is opened read-only. Without one
/// this uses two 18-frame exposures. Compare just the frame preparation
/// work, then time the normal complete movie write separately.
#[test]
#[ignore = "manual 36-frame 1080p movie benchmark"]
fn movie_36_frames_1080p_24fps() {
    let frames = if let Some(path) = std::env::var_os("SUE_MOVIE_BENCH_PROJECT") {
        let file = SueFile::from_bytes(&std::fs::read(path).unwrap()).unwrap();
        let arena = file.arena(&sue_model::registry()).unwrap();
        let picture = arena
            .iter()
            .filter_map(|(_, entity)| {
                (sue_model::picture::is_picture(entity)
                    && anim::timeline(&arena, entity.id()).is_some())
                .then_some(entity.id())
            })
            .max_by_key(|id| {
                let sequence = anim::timeline(&arena, *id).unwrap();
                anim::folders(sequence)
                    .into_iter()
                    .map(|index| anim::keys(&sequence.tracks[index], sequence.rate).len())
                    .sum::<usize>()
            })
            .expect("a picture with a timeline");
        movie(arena, picture)
    } else {
        two_holds(1920, 1080).0
    };
    let form = MovieForm {
        formats: sue_platform::movie::formats(),
        format: 0,
        size: [1920, 1080],
        source: [1920, 1080],
        keep_shape: true,
        source_rate: sue_core::Rate::FPS_24,
        rate: sue_core::Rate::FPS_24,
        quality: sue_io::MovieQuality::Normal,
        camera: true,
        sound: true,
        has_sound: !anim::audio_tracks(&frames.sequence).is_empty(),
        range: Range::Frames(1, 36),
    };
    let views: Vec<_> = (0..36).map(|index| frames.view(index).unwrap()).collect();
    let renders = 1 + views.windows(2).filter(|pair| pair[0] != pair[1]).count();
    eprintln!(
        "Tracks {}, distinct consecutive views {renders}",
        frames.sequence.tracks.len()
    );
    let start = Instant::now();
    for index in 0..36 {
        std::hint::black_box(scaled(frames.render(index).unwrap(), form.size));
    }
    let uncached = start.elapsed();
    let start = Instant::now();
    let count = encode_movie(
        &frames,
        MovieSettings {
            sound: None,
            ..form.settings()
        },
        true,
        Steps::NOW,
        |tile, _| {
            assert_eq!([tile.width(), tile.height()], form.size);
            Ok(())
        },
    )
    .unwrap();
    let cached = start.elapsed();
    assert_eq!(count, 36);
    let dir = std::env::temp_dir().join(format!("sue-movie-{}", EntityId::new()));
    std::fs::create_dir(&dir).unwrap();
    let target = dir.join(format!("movie.{}", form.chosen().extension()));
    let start = Instant::now();
    let result = write_movie(&target, &frames, &form, Steps::NOW);
    let total = start.elapsed();
    let _ = std::fs::remove_file(&target);
    std::fs::remove_dir(&dir).unwrap();
    let done = result.unwrap();
    assert_eq!(done.frames, 36);
    assert!(done.bytes > 0);
    eprintln!(
        "36 x 1920x1080 at 24 fps, {renders} renders. Preparation without reuse {uncached:?}, with reuse {cached:?}. Full {:?} export with reuse {total:?}, {} bytes.",
        form.chosen(),
        done.bytes
    );
}

fn orbit_scene(size: [u32; 2]) -> Frames {
    let mut arena = Arena::new();
    let (mut canvas, picture) = doc::create(&doc::NewPicture {
        width: size[0],
        height: size[1],
        paper: Some(Color::srgb8(245, 241, 232)),
        ..doc::NewPicture::default()
    })
    .unwrap();
    canvas.apply(&mut arena).unwrap();
    let model =
        sue_core::Entity::empty("Cube", sue_model::class::MODEL).with_ext(crate::three::shape(0));
    let (mut add, layer) =
        crate::three::new_layer(&arena, picture, None, "Turntable", model).unwrap();
    add.apply(&mut arena).unwrap();
    anim::new_timeline(&arena, picture, 24, 36)
        .apply(&mut arena)
        .unwrap();
    let rate = anim::timeline(&arena, picture).unwrap().rate;
    for (frame, yaw, pitch) in [(0, -38., 6.), (18, 27., 32.)] {
        anim::motion::key(
            &arena,
            layer,
            Time::from_frames(frame, rate),
            &[(crate::three::YAW, yaw), (crate::three::PITCH, pitch)],
            anim::motion::Ease::Smooth,
        )
        .apply(&mut arena)
        .unwrap();
    }
    movie(arena, picture)
}

#[test]
fn movie_changes_with_a_3d_orbit_and_reuses_only_the_final_hold() {
    let frames = orbit_scene([112, 84]);
    let mut sent = Vec::new();
    encode_movie(
        &frames,
        MovieSettings::new(112, 84, 24),
        true,
        Steps::NOW,
        |pixels, _| {
            sent.push(pixels.clone());
            Ok(())
        },
    )
    .unwrap();
    assert_eq!(sent.len(), 36);
    assert!(sent[0] != sent[9] && sent[9] != sent[18] && sent[18] != sent[0]);
    assert!(sent[18..].iter().all(|tile| tile == &sent[18]));
    assert!(std::ptr::eq(
        sent[18].bytes().unwrap(),
        sent[35].bytes().unwrap()
    ));
    for i in [0, 9, 18, 35] {
        assert!(sent[i] == frames.render(i).unwrap());
    }
}

#[test]
#[ignore = "writes a camera animation example to SUE_CAMERA_TRIAL"]
fn write_orbit_trial() {
    let Some(folder) = std::env::var_os("SUE_CAMERA_TRIAL") else {
        return;
    };
    let dir = std::path::PathBuf::from(folder);
    std::fs::create_dir_all(&dir).unwrap();
    let size = [640, 480];
    let frames = orbit_scene(size);
    let mut file = SueFile::new();
    file.set_arena(&frames.arena);
    std::fs::write(dir.join("Turntable.sue"), file.to_bytes()).unwrap();
    let form = MovieForm {
        formats: sue_platform::movie::formats(),
        format: 0,
        size,
        source: size,
        keep_shape: true,
        source_rate: sue_core::Rate::FPS_24,
        rate: sue_core::Rate::FPS_24,
        quality: sue_io::MovieQuality::Normal,
        camera: true,
        sound: false,
        has_sound: false,
        range: Range::Frames(1, 36),
    };
    let target = dir.join(format!("Turntable.{}", form.chosen().extension()));
    let done = write_movie(&target, &frames, &form, Steps::NOW).unwrap();
    assert_eq!(done.frames, 36);
}

#[test]
fn sequence_area_and_paper_are_independent_and_leave_movie_defaults_alone() {
    let mut arena = Arena::new();
    let (mut create, picture) = doc::create(&doc::NewPicture {
        width: 24,
        height: 18,
        paper: Some(Color::srgb8(52, 84, 122)),
        ..doc::NewPicture::default()
    })
    .unwrap();
    create.apply(&mut arena).unwrap();
    anim::new_timeline(&arena, picture, 24, 36)
        .apply(&mut arena)
        .unwrap();
    let folder = anim::track_folder(&anim::timeline(&arena, picture).unwrap().tracks[0]).unwrap();
    let (mut edit, layer) = anim::new_cel(&arena, picture, folder, 0).unwrap();
    edit.apply(&mut arena).unwrap();
    let pixels = doc::raster_mut(&mut arena, layer)
        .unwrap()
        .bytes_mut()
        .unwrap()
        .as_chunks_mut::<4>()
        .0;
    pixels[0] = [211, 12, 15, 255];
    pixels[3 * 24 + 4] = [23, 171, 85, 255];
    let mut frames = movie(arena, picture);
    frames.output = Some([4, 3, 16, 12]);
    let mut form = super::SequenceForm::default();
    let original = frames.render(0).unwrap();
    assert!(form.crop && form.paper);
    for (crop, paper) in [(true, false), (false, false), (false, true), (true, true)] {
        form.crop = crop;
        form.paper = paper;
        let mut data = Vec::new();
        let mut written = 0;
        frames
            .write_sequence(&form, "png", 0, Steps::NOW, |i, bytes| {
                if i == 17 {
                    data.extend_from_slice(bytes);
                }
                written += 1;
                Ok(())
            })
            .unwrap();
        assert_eq!(written, 36);
        let actual = sue_io::decode_png(&data).unwrap().tile;
        let pixels = actual.bytes().unwrap().as_chunks::<4>().0;
        assert_eq!(
            [actual.width(), actual.height()],
            if crop { [16, 12] } else { [24, 18] }
        );
        assert_eq!(
            pixels[0],
            if crop {
                [23, 171, 85, 255]
            } else {
                [211, 12, 15, 255]
            }
        );
        assert_eq!(pixels[1][3], if paper { 255 } else { 0 });
        if paper {
            assert_eq!(pixels[1], [52, 84, 122, 255]);
        }
    }
    assert!(frames.render(0).unwrap() == original);
}

#[test]
fn sequence_writes_held_frames_and_switches_at_a_new_exposure() {
    let (frames, _) = two_holds(32, 18);
    let form = super::SequenceForm {
        scale: 50,
        first_number: 0,
        ..Default::default()
    };
    let mut written = 0;
    frames
        .write_sequence(&form, "png", 0, Steps::NOW, |index, bytes| {
            assert_eq!(index, written);
            let tile = sue_io::decode_png(bytes).unwrap().tile;
            assert_eq!([tile.width(), tile.height()], [16, 9]);
            assert_eq!(tile.bytes().unwrap()[0], if index < 18 { 0 } else { 255 });
            written += 1;
            Ok(())
        })
        .unwrap();
    assert_eq!(written, 36);
}

#[test]
fn a_cropped_or_scaled_sequence_keeps_16_bits() {
    let mut frames = two_holds(24, 18).0;
    let picture = frames.picture;
    let mut deep = crate::depth::convert(&frames.arena, picture, true).unwrap();
    deep.apply(Arc::make_mut(&mut frames.arena)).unwrap();
    let cel = doc::layers(&frames.arena, picture)
        .into_iter()
        .map(|layer| layer.id)
        .filter(|id| doc::raster(&frames.arena, *id).is_some())
        .find(|id| doc::raster(&frames.arena, *id).unwrap().bytes().unwrap()[..4] == [0, 0, 0, 255])
        .unwrap();
    let slope = |x: u32, y: u32| (20_000 + x * 30 + y * 70) as u16;
    let samples: Vec<u16> = (0..24 * 18)
        .flat_map(|at| [slope(at % 24, at / 24), 0, 0, u16::MAX])
        .collect();
    let raster = doc::raster_mut(Arc::make_mut(&mut frames.arena), cel).unwrap();
    assert!(raster.write16([0, 0, 24, 18], &samples));
    frames.output = Some([4, 3, 16, 12]);
    frames.frames = 0..1;
    for scale in [100, 50] {
        let form = super::SequenceForm {
            scale,
            ..Default::default()
        };
        let mut picture = None;
        frames
            .write_sequence(&form, "png", 0, Steps::NOW, |_, bytes| {
                picture = Some(sue_io::decode_png(bytes).unwrap().tile);
                Ok(())
            })
            .unwrap();
        let picture = picture.unwrap();
        let step = 100 / scale;
        assert_eq!([picture.width(), picture.height()], [16 / step, 12 / step]);
        let samples = picture.samples16().unwrap();
        // The middle, where a resize has a neighbour on every side.
        let (x, y) = (picture.width() / 2, picture.height() / 2);
        let found = samples[((y * picture.width() + x) * 4) as usize];
        let wanted = slope(4 + x * step, 3 + y * step) + if step == 2 { 50 } else { 0 };
        assert!(found.abs_diff(wanted) < step as u16, "{found} {wanted}");
    }
}

#[test]
fn openexr_sequence_names_every_frame_and_carries_layers_and_passes() {
    use sue_io::openexr;

    let mut frames = two_holds(24, 18).0;
    let picture = frames.picture;
    let (mut world, camera) = crate::three::world::create(&frames.arena, picture, None).unwrap();
    world.apply(Arc::make_mut(&mut frames.arena)).unwrap();
    let mut film = movie(Arc::unwrap_or_clone(frames.arena), picture);
    film.frames = 16..20;
    film.output = Some([4, 3, 16, 12]);
    let write = |form: &super::SequenceForm, from| {
        let mut files = Vec::new();
        film.write_sequence(form, "exr", from, Steps::NOW, |index, bytes| {
            assert_eq!(index, from + files.len());
            files.push(bytes.to_vec());
            Ok(())
        })
        .unwrap();
        files
    };
    let has = |file: &openexr::File, name: &str| {
        let mut channels = file.parts[0].channels.iter();
        channels.any(|channel| channel.name == name)
    };
    let layer = format!(
        "{}.R",
        film.arena
            .get_by_id(camera)
            .unwrap()
            .name()
            .replace('.', "_")
    );
    let mut form = super::SequenceForm {
        scale: 50,
        ..Default::default()
    };
    // The picture alone.
    for bytes in write(&form, 0) {
        let file = openexr::read(&bytes).unwrap();
        assert_eq!(file.parts[0].channels.len(), 4);
        assert_eq!([file.window.width, file.window.height], [8, 6]);
    }
    form.layers = true;
    form.world = Some(true);
    form.rate = Some(Rate::new(48, 1));
    let files = write(&form, 0);
    assert_eq!(files.len(), 8, "twice as many at twice the rate");
    for (index, bytes) in files.iter().enumerate() {
        let file = openexr::read(bytes).unwrap();
        // Held drawings too say which frame they are, from 1.
        assert_eq!(file.frame, Some(17 + index as i32 / 2));
        assert_eq!(file.rate, Some([48, 1]));
        assert_eq!([file.window.width, file.window.height], [8, 6]);
        for name in ["R", "color.R", "ink.A", "Z", "motion.X", &layer] {
            assert!(has(&file, name), "{name}");
        }
        // Red from frame 19 on, black before it.
        let green = file.parts[0].channels.iter().find(|c| c.name == "G");
        assert_eq!(green.unwrap().samples.get(0), 0.0);
        let red = file.parts[0].channels.iter().find(|c| c.name == "R");
        assert_eq!(red.unwrap().samples.get(0), f32::from(index >= 4));
    }
    // A queue that was closed goes on with the same pictures.
    let read = |bytes: &Vec<u8>| openexr::read(bytes).unwrap();
    let rest: Vec<_> = write(&form, 3).iter().map(read).collect();
    let whole: Vec<_> = files[3..].iter().map(read).collect();
    assert!(
        rest.iter()
            .map(|file| &file.parts)
            .eq(whole.iter().map(|file| &file.parts))
    );
}

#[test]
fn sequence_numbers_a_retimed_subrange_from_its_own_start() {
    let (mut frames, _) = two_holds(8, 8);
    let range = Range::Frames(13, 21);
    frames.frames = range.frames(36, (0, 35));
    // Black from frame 13 to 18, red from frame 19 to 21, at 24 fps.
    for (rate, total, red) in [
        (Rate::FPS_30, 11, 8),
        (Rate::new(12, 1), 5, 3),
        (Rate::FPS_23_976, 9, 6),
        (Rate::FPS_59_94, 22, 15),
    ] {
        let form = super::SequenceForm {
            range,
            rate: Some(rate),
            ..Default::default()
        };
        let mut written = 0;
        frames
            .write_sequence(&form, "png", 0, Steps::NOW, |index, bytes| {
                assert_eq!(index, written);
                let tile = sue_io::decode_png(bytes).unwrap().tile;
                assert_eq!(tile.bytes().unwrap()[0], if index < red { 0 } else { 255 });
                written += 1;
                Ok(())
            })
            .unwrap();
        assert_eq!(written, total);
    }
}

#[test]
#[ignore = "read-only full-canvas image sequence check using SUE_MOVIE_BENCH_PROJECT"]
fn transparent_sequence_trial() {
    let Some(path) = std::env::var_os("SUE_MOVIE_BENCH_PROJECT") else {
        return;
    };
    let file = SueFile::from_bytes(&std::fs::read(path).unwrap()).unwrap();
    let arena = file.arena(&sue_model::registry()).unwrap();
    let picture = arena
        .iter()
        .map(|(_, e)| e.id())
        .filter(|id| sue_model::picture::is_picture(arena.get_by_id(*id).unwrap()))
        .filter(|id| anim::timeline(&arena, *id).is_some())
        .max_by_key(|id| anim::timeline(&arena, *id).unwrap().tracks.len())
        .unwrap();
    let frames = movie(arena, picture);
    let form = super::SequenceForm {
        first_number: 0,
        prefix: "Timeline 1_".into(),
        crop: false,
        paper: false,
        ..Default::default()
    };
    let mut count = 0;
    let mut prev = Vec::new();
    let mut computed = 0;
    let canvas = sue_model::picture::size(frames.arena.get_by_id(picture).unwrap()).unwrap();
    let start = Instant::now();
    frames
        .write_sequence(&form, "png", 0, Steps::NOW, |index, bytes| {
            if bytes != prev {
                let tile = sue_io::decode_png(bytes).unwrap().tile;
                assert_eq!([tile.width(), tile.height()], canvas);
                let pixels = tile.bytes().unwrap().as_chunks::<4>().0;
                assert!(pixels.iter().any(|c| c[3] == 0));
                if index == 0 {
                    assert!(pixels.iter().any(|c| c[3] > 0));
                }
                computed += 1;
                prev.clear();
                prev.extend_from_slice(bytes);
            }
            count += 1;
            Ok(())
        })
        .unwrap();
    assert_eq!(count, 36);
    eprintln!(
        "Sequence {count} frames, {computed} changes, canvas {canvas:?}, output {:?}, elapsed {:?}, {} through {}",
        frames.output,
        start.elapsed(),
        form.file_name("", 0, "png"),
        form.file_name("", 35, "png")
    );
}
