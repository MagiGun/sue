//! The program tests run where an ffmpeg is installed, Windows included,
//! and pass without looking where there is none.

use super::*;
use sue_io::MovieSound;

/// A box moving over a soft painting.
fn picture(size: [u32; 2], at: u32) -> RasterTile2D {
    let pixels = (0..size[1])
        .flat_map(|y| (0..size[0]).map(move |x| (x, y)))
        .flat_map(|(x, y)| {
            let inside = (at * 3..at * 3 + 16).contains(&x) && (16..32).contains(&y);
            if inside {
                [200, 30, 40, 255]
            } else {
                [40 + (x / 4) as u8, 90 + (y / 4) as u8, 150, 255]
            }
        })
        .collect();
    RasterTile2D::from_bytes(size[0], size[1], PixelFormat::Rgba8, pixels).unwrap()
}

fn tone(frames: usize) -> Vec<f32> {
    let wave = |at: usize| (at as f32 * 440.0 * std::f32::consts::TAU / 48_000.0).sin() * 0.5;
    (0..frames).flat_map(|at| [wave(at); 2]).collect()
}

fn settings(size: [u32; 2], rate: (u32, u32)) -> MovieSettings {
    let mut settings = MovieSettings::new(size[0], size[1], rate.0);
    settings.rate.1 = rate.1;
    settings.sound = Some(MovieSound {
        rate: 48_000,
        channels: 2,
    });
    settings
}

/// Runs a tool beside the ffmpeg found.
fn run(tool: &Path, args: &[&str]) -> (Vec<u8>, String) {
    let done = Command::new(tool).args(args).output().unwrap();
    let said = String::from_utf8_lossy(&done.stderr).into_owned();
    assert!(done.status.success(), "{said}");
    (done.stdout, said)
}

/// A program that says `line` and fails, as ffmpeg does.
fn broken(folder: &Path, line: &str) -> Encoder {
    let program = folder.join(if cfg!(windows) {
        "fails.cmd"
    } else {
        "fails.sh"
    });
    let text = if cfg!(windows) {
        format!("@echo first line 1>&2\r\n@echo {line} 1>&2\r\n@exit /b 1\r\n")
    } else {
        format!("#!/bin/sh\necho first line >&2\necho '{line}' >&2\nexit 1\n")
    };
    std::fs::write(&program, text).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    Encoder {
        program,
        codec: CODECS[0],
        sound: true,
    }
}

#[test]
fn the_list_of_encoders_is_read() {
    let list =
        " V....D libx264rgb  x (codec h264)\n V..... libopenh264  OpenH264\n A....D aac  AAC\n";
    let program = Path::new("/usr/bin/ffmpeg");
    let found = Encoder::of(program, list).unwrap();
    assert_eq!((found.codec, found.sound), ("libopenh264", true));
    let best = format!("{list} V....D libx264  x\n");
    assert_eq!(Encoder::of(program, &best).unwrap().codec, "libx264");
    let silent = Encoder::of(program, " V....D libx264  x\n A....D aac_mf  x\n").unwrap();
    assert!(!silent.sound);
    assert_eq!(Encoder::of(program, " V....D h264_vaapi  x\n"), None);
    assert_eq!(Encoder::of(program, "Unrecognized option\n"), None);
}

#[test]
fn a_program_is_never_taken_from_the_folder_sue_runs_in() {
    let folder = std::env::temp_dir().join(format!("sue-find-{}", sue_core::EntityId::new()));
    std::fs::create_dir_all(&folder).unwrap();
    let program = folder.join(format!("ffmpeg{}", std::env::consts::EXE_SUFFIX));
    std::fs::write(&program, b"").unwrap();
    let there = |folders: Vec<PathBuf>| programs(folders.into_iter()).collect::<Vec<_>>();
    assert!(there(vec!["".into(), ".".into(), "bin".into()]).is_empty());
    let missing = folder.join("missing");
    assert_eq!(there(vec![missing, folder.clone()]), [program]);
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_movie_has_its_frames_its_clock_its_colours_and_its_sound() {
    let Some(encoder) = Encoder::find() else {
        return;
    };
    let folder = std::env::temp_dir().join(format!("sue-mp4-{}", sue_core::EntityId::new()));
    std::fs::create_dir_all(&folder).unwrap();
    let all = Encoder::of(
        &encoder.program,
        &String::from_utf8(run(&encoder.program, &["-v", "error", "-encoders"]).0).unwrap(),
    );
    assert_eq!(all.as_ref(), Some(&encoder));
    let file = folder.join("movie.mp4");
    let path = file.to_str().unwrap();
    let probe = encoder
        .program
        .with_file_name(format!("ffprobe{}", std::env::consts::EXE_SUFFIX));
    for (size, rate, frames, quality) in [
        ([65, 49], (24_000, 1001), 12, MovieQuality::Normal),
        ([320, 180], (30_000, 1001), 61, MovieQuality::Small),
        ([320, 180], (25, 1), 50, MovieQuality::High),
    ] {
        let mut settings = settings(size, rate);
        settings.quality = quality;
        let mut sink: Box<dyn MovieSink> =
            Box::new(Sink::begin(encoder.clone(), settings).unwrap());
        assert_eq!(sink.push_sound(&[0.0]), Err(MovieError::BadSound));
        // The first movie gets half its sound, the others too much.
        let samples = settings.sound_frames(frames) as usize;
        let given = if frames == 12 {
            samples / 2
        } else {
            samples + 9000
        };
        sink.push_sound(&tone(given)).unwrap();
        for at in 0..frames as u32 {
            sink.push_frame(&picture(size, at)).unwrap();
        }
        assert_eq!(
            sink.push_frame(&picture([8, 8], 0)),
            Err(MovieError::WrongSize)
        );
        assert_eq!(sink.frames(), frames);
        let bytes = sink.finish().unwrap();
        let place = |kind: &[u8]| bytes.windows(4).position(|tag| tag == kind).unwrap();
        assert!(place(b"moov") < place(b"mdat"), "plays while it loads");
        std::fs::write(&file, &bytes).unwrap();

        // Decoded again: every frame, not one warning, and the picture.
        let (wide, high) = settings.encoded_size(MovieFormat::Mp4H264);
        let (shown, said) = run(
            &encoder.program,
            &[
                "-v", "warning", "-i", path, "-map", "0:v", "-pix_fmt", "rgb24", "-f", "rawvideo",
                "-",
            ],
        );
        assert_eq!(said, "");
        let one = (wide * high * 3) as usize;
        assert_eq!(shown.len(), one * frames);
        let mut error = 0.0;
        for (at, frame) in shown.chunks(one).enumerate() {
            let want = picture(size, at as u32);
            let want = want.bytes().unwrap();
            for y in 0..size[1] as usize {
                for x in 0..size[0] as usize {
                    for part in 0..3 {
                        let got = f64::from(frame[(y * wide as usize + x) * 3 + part]);
                        let want = f64::from(want[(y * size[0] as usize + x) * 4 + part]);
                        error += (got - want).powi(2);
                    }
                }
            }
        }
        let count = f64::from(size[0] * size[1] * 3) * frames as f64;
        let quality = 10.0 * (255.0_f64.powi(2) / (error / count)).log10();
        println!(
            "{size:?} {:?}: {quality:.1} dB, {} bytes",
            settings.quality,
            bytes.len()
        );
        assert!(quality > 28.0, "{quality:.1} dB");
        let (heard, said) = run(
            &encoder.program,
            &[
                "-v", "warning", "-i", path, "-map", "0:a", "-f", "s16le", "-",
            ],
        );
        assert_eq!(said, "");
        assert!(heard.len() / 4 >= samples && heard.len() / 4 < samples + 1024);
        let loud = |range: std::ops::Range<usize>| {
            heard[range.start * 4..range.end * 4]
                .as_chunks::<2>()
                .0
                .iter()
                .map(|value| i16::from_le_bytes(*value).unsigned_abs())
                .max()
                .unwrap()
        };
        assert!(loud(0..samples / 4) > 14_000);
        let end = loud(samples * 3 / 4..samples);
        assert!(
            if frames == 12 {
                end < 500
            } else {
                end > 14_000
            },
            "{end}"
        );
        if probe.is_file() {
            let entries = "stream=codec_name,profile,width,height,pix_fmt,color_range,color_space,\
                           color_transfer,color_primaries,r_frame_rate,avg_frame_rate,nb_frames,\
                           sample_rate,channels,start_time";
            let args = [
                "-v",
                "error",
                "-show_entries",
                entries,
                "-of",
                "default=nw=1",
                path,
            ];
            let told = String::from_utf8(run(&probe, &args).0).unwrap();
            for line in [
                "codec_name=h264".to_owned(),
                format!("width={wide}\n").trim().to_owned(),
                format!("height={high}"),
                "pix_fmt=yuv420p".into(),
                "color_range=tv".into(),
                "color_space=bt709".into(),
                "color_transfer=bt709".into(),
                "color_primaries=bt709".into(),
                format!("r_frame_rate={}/{}", rate.0, rate.1),
                format!("avg_frame_rate={}/{}", rate.0, rate.1),
                format!("nb_frames={frames}"),
                "start_time=0.000000".into(),
                "codec_name=aac".into(),
                "sample_rate=48000".into(),
                "channels=2".into(),
            ] {
                assert!(told.lines().any(|told| told == line), "{line}:\n{told}");
            }
        }
    }
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_movie_that_is_given_up_leaves_nothing() {
    let Some(encoder) = Encoder::find() else {
        return;
    };
    let mut settings = settings([64, 64], (24, 1));
    let sink: Box<dyn MovieSink> = Box::new(Sink::begin(encoder.clone(), settings).unwrap());
    assert_eq!(sink.finish(), Err(MovieError::NoFrames));
    settings.sound = None;
    let mut sink = Sink::begin(encoder, settings).unwrap();
    assert_eq!(sink.push_sound(&[0.0; 2]), Err(MovieError::NoSoundTrack));
    sink.push_frame(&picture([64, 64], 0)).unwrap();
    let folder = sink.folder.clone();
    assert!(folder.join("said").exists());
    drop(sink);
    assert!(!folder.exists());
}

#[test]
fn a_program_that_dies_or_fails_ends_the_movie_with_its_reason() {
    let folder = std::env::temp_dir().join(format!("sue-fails-{}", sue_core::EntityId::new()));
    std::fs::create_dir_all(&folder).unwrap();
    let size = [640, 480];
    let mut sinks = vec![
        Sink::begin(
            broken(&folder, "No space left on device"),
            settings(size, (24, 1)),
        )
        .unwrap(),
    ];
    if let Some(encoder) = Encoder::find() {
        let mut sink = Sink::begin(encoder, settings(size, (24, 1))).unwrap();
        sink.push_frame(&picture(size, 0)).unwrap();
        sink.child.as_mut().unwrap().kill().unwrap();
        sinks.push(sink);
    }
    for (at, mut sink) in sinks.into_iter().enumerate() {
        let work = sink.folder.clone();
        let error = (0..500)
            .find_map(|frame| sink.push_frame(&picture(size, frame)).err())
            .expect("a gone program is noticed");
        let MovieError::Encoder(why) = error else {
            panic!("{error:?}");
        };
        let wanted = ["ffmpeg: No space left on device", STOPPED][at];
        assert_eq!(why, wanted);
        // Nothing more is taken, and no movie comes out of it.
        assert!(sink.push_frame(&picture(size, 0)).is_err());
        drop(sink);
        assert!(!work.exists());
    }
    std::fs::remove_dir_all(&folder).unwrap();
}
