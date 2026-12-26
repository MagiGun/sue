//! The movie clock advances even while the same exposure is on screen.

use super::{Frames, MovieForm, Range, Steps, encode_movie, scaled, write_movie};
use crate::{anim, doc};
use sue_core::{Arena, Color, EntityId, PCMFloat1D, ReversibleTransaction, SueFile, Time};
use sue_io::MovieSettings;
use sue_platform::time::Instant;

fn movie(arena: Arena, picture: EntityId) -> Frames {
    let sequence = anim::timeline(&arena, picture).unwrap().clone();
    assert!(anim::length(&arena, picture) >= 36);
    assert_eq!(sequence.rate, sue_core::Rate::new(24, 1));
    Frames {
        output: anim::setup::OutputFrame::of(&arena, picture).map(|output| output.rect()),
        arena,
        picture,
        frames: 0..36,
        camera: true,
        fps: 24.0,
        sequence,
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
    edit.apply(&mut frames.arena).unwrap();
    frames.sequence = anim::timeline(&frames.arena, frames.picture)
        .unwrap()
        .clone();
    let mixer = anim::audio::Mixer::new(&frames.arena, &frames.sequence);
    let mut sent = Vec::new();
    let mut audio = Vec::new();
    let mut settings = MovieSettings::new(4, 4, 24);
    settings.sound = Some(sue_io::MovieSound {
        rate: anim::MIX_RATE,
        channels: 2,
    });
    let n = encode_movie(
        &frames,
        settings,
        Some(&mixer),
        Steps::NOW,
        |tile, sound| {
            sent.push(tile.clone());
            audio.extend_from_slice(sound);
            Ok(())
        },
    )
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
        .apply(&mut frames.arena)
        .unwrap();
    }
    frames.frames = 4..12;
    sent.clear();
    encode_movie(
        &frames,
        MovieSettings::new(8, 8, 48),
        None,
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
        fps: 24,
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
    let count = encode_movie(&frames, form.settings(), None, Steps::NOW, |tile, _| {
        assert_eq!([tile.width(), tile.height()], form.size);
        Ok(())
    })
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
        None,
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
        fps: 24,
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
