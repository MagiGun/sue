//! The movie file read back: by a reader of its boxes here, and by
//! ffprobe and ffmpeg where they are installed.

use std::path::PathBuf;
use std::process::Command;

use super::super::prores::tests::{decode, sample, wanted};
use super::super::{MovieSound, mp4_child, mp4_u32};
use super::*;
use sue_core::PixelFormat;

fn settings(size: [u32; 2], rate: (u32, u32), channels: u16) -> MovieSettings {
    let mut settings = MovieSettings::new(size[0], size[1], 24);
    settings.rate = rate;
    settings.sound = (channels > 0).then_some(MovieSound {
        rate: 48_000,
        channels,
    });
    settings
}

/// Frame `index` of the test movie: a test picture that moves, with a
/// see-through disc for the movies that keep it.
fn picture(kind: &str, size: [u32; 2], index: u32, clear: bool) -> RasterTile2D {
    let mut pixels = Vec::new();
    for y in 0..size[1] {
        for x in 0..size[0] {
            let mut pixel = sample(kind, (x + index * 3) as usize, y as usize);
            let far = (x as f32 - 40.0).hypot(y as f32 - 30.0);
            if clear {
                pixel[3] = ((far - 18.0) * 90.0).clamp(0.0, 255.0) as u8;
            }
            pixels.extend(pixel);
        }
    }
    RasterTile2D::from_bytes(size[0], size[1], PixelFormat::Rgba8, pixels).unwrap()
}

fn tone(count: usize, channels: usize) -> Vec<f32> {
    (0..count * channels)
        .map(|at| ((at / channels) as f32 * 0.06).sin() * if at % 2 == 0 { 0.5 } else { -0.25 })
        .collect()
}

fn at<'a>(body: &'a [u8], path: &[&[u8; 4]]) -> &'a [u8] {
    path.iter()
        .fold(body, |body, kind| mp4_child(body, kind).expect("the box"))
}

#[test]
fn the_index_finds_every_frame_and_piece_of_sound() {
    let settings = settings([50, 34], (30_000, 1001), 2);
    let mut movie = ProResMov::sink(ProResProfile::P4444, settings).unwrap();
    let sound = tone(9000, 2);
    // Sound before, between and after the pictures.
    movie.push_sound(&sound[..4000]).unwrap();
    for index in 0..4 {
        let frame = picture("lines", [50, 34], index, true);
        movie.push_frame(&frame).unwrap();
        if index == 2 {
            movie.push_sound(&sound[4000..4100]).unwrap();
        }
    }
    movie.push_sound(&sound[4100..]).unwrap();
    assert_eq!(movie.push_sound(&[0.0]), Err(MovieError::BadSound));
    let wrong = picture("flat", [16, 16], 0, false);
    assert_eq!(movie.push_frame(&wrong), Err(MovieError::WrongSize));
    let frames = movie.frames.clone();
    let pieces = movie.pieces.clone();
    let bytes = Box::new(movie).finish().unwrap();
    for (from, size) in &frames {
        let frame = &bytes[*from as usize..*from as usize + *size as usize];
        assert_eq!(decode(frame).alpha.len(), 50 * 34);
    }
    let moov = mp4_child(&bytes, b"moov").unwrap();
    let table = at(moov, &[b"trak", b"mdia", b"minf", b"stbl"]);
    let places = at(table, &[b"stco"]);
    assert_eq!(mp4_u32(places, 4), Some(4));
    assert_eq!(mp4_u32(places, 8), Some(frames[0].0 as u32));
    let times = at(table, &[b"stts"]);
    let clock = at(moov, &[b"trak", b"mdia", b"mdhd"]);
    assert_eq!(mp4_u32(clock, 12), Some(30_000));
    assert_eq!(
        (mp4_u32(times, 8), mp4_u32(times, 12)),
        (Some(4), Some(1001))
    );
    // Every sample frame due, and none more: 4 * 1001 * 48000 / 30000.
    let count: u32 = pieces.iter().map(|(_, count)| *count).sum();
    assert_eq!(count, 6406);
    let mut heard = Vec::new();
    for (from, count) in pieces {
        heard.extend_from_slice(&bytes[from as usize..][..count as usize * 6]);
    }
    let first = i32::from_be_bytes([heard[6], heard[7], heard[8], 0]) >> 8;
    assert_eq!(first, (sound[2] * 8_388_607.0).round() as i32);
}

#[test]
fn a_movie_with_too_little_sound_is_filled_up_and_one_without_has_no_track() {
    let frame = picture("flat", [16, 16], 0, false);
    for (channels, tracks) in [(1, 2), (0, 1)] {
        let settings = settings([16, 16], (24, 1), channels);
        let mut movie = ProResMov::sink(ProResProfile::Hq422, settings).unwrap();
        for _ in 0..3 {
            movie.push_frame(&frame).unwrap();
        }
        if channels == 1 {
            movie.push_sound(&[0.5; 10]).unwrap();
        } else {
            assert_eq!(movie.push_sound(&[0.5]), Err(MovieError::NoSoundTrack));
        }
        let bytes = Box::new(movie).finish().unwrap();
        let found = bytes.windows(4).filter(|tag| tag == b"trak").count();
        assert_eq!(found, tracks);
        let end = &bytes[bytes.len() - 4..];
        assert!(end.len() == 4 && mp4_child(&bytes, b"mdat").is_some());
    }
    let movie = ProResMov::sink(ProResProfile::Hq422, settings([16, 16], (24, 1), 0)).unwrap();
    assert_eq!(Box::new(movie).finish(), Err(MovieError::NoFrames));
}

/// An output that keeps only its first and last bytes, for a movie longer
/// than any test should write.
#[derive(Default)]
struct Hollow {
    head: Vec<u8>,
    tail: Vec<u8>,
    at: u64,
    end: u64,
}

impl Write for Hollow {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        if self.at < 64 {
            self.head.resize(64, 0);
            let from = self.at as usize;
            let long = data.len().min(64 - from);
            self.head[from..from + long].copy_from_slice(&data[..long]);
        }
        self.tail = data.to_vec();
        self.at += data.len() as u64;
        self.end = self.end.max(self.at);
        Ok(data.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Seek for Hollow {
    fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
        if let SeekFrom::Start(at) = to {
            self.at = at;
        }
        Ok(self.at)
    }
}

#[test]
fn a_movie_past_4_gb_gets_64_bit_places() {
    let settings = settings([16, 16], (24, 1), 0);
    let mut out = Hollow::default();
    let mut movie = ProResMov::stream(ProResProfile::Hq422, settings, &mut out).unwrap();
    let frame = vec![0; 1 << 28];
    for _ in 0..17 {
        movie.write_encoded(&frame).unwrap();
    }
    let index = movie.index().unwrap();
    assert!(index.windows(4).any(|tag| tag == b"co64"));
    let size = movie.finish_stream().unwrap();
    assert_eq!(size, 36 + 17 * (1 << 28) + index.len() as u64);
    assert_eq!(&out.head[20..28], b"\0\0\0\x01mdat");
    assert_eq!(
        u64::from_be_bytes(out.head[28..36].try_into().unwrap()),
        16 + 17 * (1 << 28)
    );
}

/// Whether the program is there to ask.
fn installed(name: &str) -> bool {
    Command::new(name).arg("-version").output().is_ok()
}

fn ask(program: &str, options: &[&str]) -> (Vec<u8>, String) {
    let ran = Command::new(program).args(options).output().unwrap();
    let said = String::from_utf8_lossy(&ran.stderr).into_owned();
    assert!(ran.status.success(), "{said}");
    (ran.stdout, said)
}

/// ffprobe names the format, size, rate, pixels, colours and sound, and
/// ffmpeg decodes it without a word. The colours are measured against the
/// source, in the movie's own Y, Cb and Cr at 16 bits.
#[test]
fn ffmpeg_reads_the_movies_without_a_warning() {
    if !installed("ffmpeg") || !installed("ffprobe") {
        return;
    }
    let folder = std::env::temp_dir().join(format!("sue-prores-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    for (kind, size, rate, channels, profile) in [
        ("flat", [200, 120], (24, 1), 2, ProResProfile::Hq422),
        (
            "gradient",
            [200, 120],
            (24_000, 1001),
            2,
            ProResProfile::P4444,
        ),
        ("lines", [203, 77], (30_000, 1001), 1, ProResProfile::Hq422),
        ("lines", [203, 77], (25, 1), 0, ProResProfile::P4444),
        (
            "grain",
            [1280, 720],
            (60_000, 1001),
            2,
            ProResProfile::Hq422,
        ),
        ("grain", [1280, 720], (50, 1), 0, ProResProfile::P4444),
        ("noise", [320, 180], (12, 1), 2, ProResProfile::P4444),
    ] {
        let path: PathBuf = folder.join(format!("{kind}.mov"));
        let name = path.to_string_lossy().into_owned();
        let settings = settings(size, rate, channels);
        let clear = profile.has_alpha();
        let file = std::fs::File::create(&path).unwrap();
        let mut movie = ProResMov::stream(profile, settings, file).unwrap();
        let frames = 7;
        for index in 0..frames {
            if channels > 0 {
                let from = settings.sound_frames(index);
                let due = (settings.sound_frames(index + 1) - from) as usize;
                movie.write_sound(&tone(due, channels.into())).unwrap();
            }
            movie
                .write_frame(&picture(kind, size, index as u32, clear))
                .unwrap();
        }
        let written = movie.finish_stream().unwrap();
        assert_eq!(std::fs::metadata(&path).unwrap().len(), written);

        let (out, said) = ask(
            "ffprobe",
            &["-v", "warning", "-count_frames", "-show_streams", &name],
        );
        assert_eq!(said, "");
        let out = String::from_utf8(out).unwrap();
        let has = |line: &str| {
            assert!(out.lines().any(|found| found == line), "{line} in\n{out}");
        };
        has("codec_name=prores");
        has(match profile {
            ProResProfile::Hq422 => "profile=HQ",
            ProResProfile::P4444 => "profile=4444",
        });
        has(match profile {
            ProResProfile::Hq422 => "pix_fmt=yuv422p10le",
            ProResProfile::P4444 => "pix_fmt=yuva444p12le",
        });
        has(&format!("width={}", size[0]));
        has(&format!("height={}", size[1]));
        has(&format!("r_frame_rate={}/{}", rate.0, rate.1));
        has(&format!("avg_frame_rate={}/{}", rate.0, rate.1));
        has("sample_aspect_ratio=1:1");
        has("field_order=progressive");
        has("color_range=tv");
        has("color_space=bt709");
        has("color_transfer=bt709");
        has("color_primaries=bt709");
        has(&format!("nb_read_frames={frames}"));
        if channels > 0 {
            has("codec_name=pcm_s24be");
            has("sample_rate=48000");
            has(&format!("channels={channels}"));
            has(&format!("duration_ts={}", settings.sound_frames(frames)));
            let raw = ["-map", "0:a", "-f", "f32le", "-"];
            let (heard, said) = ask(
                "ffmpeg",
                &[&["-v", "warning", "-i", &name][..], &raw].concat(),
            );
            assert_eq!(said, "");
            let heard: Vec<f32> = heard
                .as_chunks::<4>()
                .0
                .iter()
                .map(|value| f32::from_le_bytes(*value))
                .collect();
            let stride = usize::from(channels);
            assert_eq!(
                heard.len() as u64,
                settings.sound_frames(frames) * stride as u64
            );
            let first = settings.sound_frames(1) as usize * stride;
            for (got, want) in heard[..first].iter().zip(tone(first / stride, stride)) {
                assert!((got - want).abs() < 1e-6);
            }
        }

        // The planes as they were decoded, 10 or 12 bits in 16.
        let full = profile.has_alpha();
        let layout = if full { "yuva444p12le" } else { "yuv422p10le" };
        let raw = ["-map", "0:v", "-pix_fmt", layout, "-f", "rawvideo", "-"];
        let (shown, said) = ask(
            "ffmpeg",
            &[&["-v", "warning", "-i", &name][..], &raw].concat(),
        );
        assert_eq!(said, "");
        let shown: Vec<f64> = shown
            .as_chunks::<2>()
            .0
            .iter()
            .map(|value| f64::from(u16::from_le_bytes(*value)) / if full { 16.0 } else { 4.0 })
            .collect();
        let [wide, high] = size.map(|side| side as usize);
        let half = if full { wide } else { wide.div_ceil(2) };
        let planes = [wide, half, half, if full { wide } else { 0 }];
        let one = planes.iter().sum::<usize>() * high;
        assert_eq!(shown.len(), one * frames);
        let mut errors = [0.0_f64; 3];
        for (index, frame) in shown.chunks(one).enumerate() {
            let want = picture(kind, size, index as u32, clear);
            let want = want.bytes().unwrap().as_chunks::<4>().0;
            let colour = |x: usize, y: usize| {
                let [r, g, b, _] = want[y * wide + x.min(wide - 1)];
                wanted([r, g, b].map(|value| f64::from(value) / 255.0))
            };
            let mut from = 0;
            for (plane, width) in planes.into_iter().enumerate() {
                for (at, got) in frame[from..from + width * high].iter().enumerate() {
                    let (x, y) = (at % width, at / width);
                    let value = if plane == 3 {
                        let alpha = f64::from(want[at][3]);
                        assert!((got * 255.0 / 255.9375 - alpha).abs() < 0.1, "alpha");
                        continue;
                    } else if width == wide {
                        colour(x, y)[plane]
                    } else {
                        let x = x * 2;
                        let sides = colour(x.saturating_sub(1), y)[plane] + colour(x + 1, y)[plane];
                        (sides + 2.0 * colour(x, y)[plane]) / 4.0
                    };
                    errors[plane] += (got - value).powi(2) / (width * high * frames) as f64;
                }
                from += width * high;
            }
        }
        let quality = errors.map(|error| 10.0 * (255.0_f64.powi(2) / error.max(1e-9)).log10());
        println!(
            "{kind} {profile:?} {wide}x{high}: Y {:.1} Cb {:.1} Cr {:.1} dB, {} bytes a frame",
            quality[0],
            quality[1],
            quality[2],
            written / frames as u64
        );
        let least = match kind {
            "noise" => 23.0,
            "grain" => 41.0,
            _ => 60.0,
        };
        assert!(quality.iter().all(|plane| *plane > least), "{quality:?}");
    }
    std::fs::remove_dir_all(&folder).unwrap();
}
