//! Packets of a movie ffmpeg encoded, pictures out of order and all, are
//! put into a file of ours, which has to play as the first one does.

use std::process::Command;

use super::*;
use crate::{MovieSettings, MovieSound};

fn run(program: &str, args: &[&str]) -> Vec<u8> {
    let out = Command::new(program).args(args).output().unwrap();
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success() && said.is_empty(), "{args:?}: {said}");
    out.stdout
}

fn text(program: &str, args: &[&str]) -> String {
    String::from_utf8(run(program, args)).unwrap()
}

/// What follows `mark` in `bytes`.
fn after<'a>(bytes: &'a [u8], mark: &[u8]) -> &'a [u8] {
    let at = bytes.windows(mark.len()).position(|part| part == mark);
    &bytes[at.unwrap() + mark.len()..]
}

#[test]
fn packets_of_another_encoder_play_from_our_file_as_from_its_own() {
    if Command::new("ffmpeg").arg("-version").output().is_err() {
        return;
    }
    let dir = std::env::temp_dir().join(format!("sue-mp4-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for (count, rate, ordered) in [
        (31, (30000, 1001), false),
        (24, (24, 1), true),
        (1, (25, 1), true),
    ] {
        let [theirs, ours] =
            ["theirs.mp4", "ours.mp4"].map(|name| dir.join(name).to_str().unwrap().to_owned());
        let mut settings = MovieSettings::new(320, 180, rate.0);
        settings.rate = rate;
        settings.sound = Some(MovieSound {
            rate: 48000,
            channels: 2,
        });
        let samples = settings.sound_frames(count);
        let pictures = format!("testsrc2=s=320x180:r={}/{}", rate.0, rate.1);
        let sound = format!("sine=440:r=48000,atrim=end_sample={samples}");
        run(
            "ffmpeg",
            &[
                "-v",
                "error",
                "-y",
                "-f",
                "lavfi",
                "-i",
                &pictures,
                "-f",
                "lavfi",
                "-i",
                &sound,
                "-frames:v",
                &count.to_string(),
                "-ac",
                "2",
                "-c:a",
                "aac",
                "-c:v",
                "libx264",
                "-pix_fmt",
                "yuv420p",
                "-g",
                "12",
                "-bf",
                if ordered { "0" } else { "3" },
                &theirs,
            ],
        );
        let bytes = std::fs::read(&theirs).unwrap();
        let mut packets = Mp4Packets::new(settings);
        let listed = text(
            "ffprobe",
            &[
                "-v",
                "error",
                "-of",
                "csv=p=0",
                "-show_entries",
                "packet=codec_type,pts_time,size,pos,flags",
                &theirs,
            ],
        );
        for line in listed.lines() {
            let [kind, time, size, at, flags, ..] = line.split(',').collect::<Vec<_>>()[..] else {
                panic!("{line}");
            };
            let (at, size): (usize, usize) = (at.parse().unwrap(), size.parse().unwrap());
            let packet = &bytes[at..at + size];
            if kind == "audio" {
                packets.push_sound(packet).unwrap();
            } else {
                let time: f64 = time.parse().unwrap();
                let frame = (time * f64::from(rate.0) / f64::from(rate.1)).round();
                packets
                    .push_picture(packet, frame as u32, flags.starts_with('K'))
                    .unwrap();
            }
        }
        let late = packets
            .pictures
            .iter()
            .enumerate()
            .any(|(at, picture)| picture.2 != at as u32);
        assert_eq!(late, !ordered, "pictures out of order");
        let avcc = after(&bytes, b"avcC");
        let end = after(&bytes[..], b"avcC").len();
        let length = &bytes[bytes.len() - end - 8..][..4];
        let length = u32::from_be_bytes(length.try_into().unwrap()) as usize - 8;
        let asc = after(after(&bytes, b"esds"), &[5, 0x80, 0x80, 0x80]);
        let made = packets
            .finish(&PacketHeads {
                picture: avcc[..length].to_vec(),
                sound: asc[1..=usize::from(asc[0])].to_vec(),
                lead: 1024,
            })
            .unwrap();
        std::fs::write(&ours, made).unwrap();
        for (what, expected) in [
            (
                "stream=codec_name,width,height,r_frame_rate,nb_read_frames",
                format!("h264,320,180,{}/{},{count}", rate.0, rate.1),
            ),
            (
                "stream=color_range,color_space,color_transfer,color_primaries",
                "tv,bt709,bt709,bt709".to_owned(),
            ),
        ] {
            let args = [
                "-v",
                "error",
                "-select_streams",
                "v",
                "-count_frames",
                "-of",
                "csv=p=0",
                "-show_entries",
                what,
                &ours,
            ];
            assert_eq!(text("ffprobe", &args).trim(), expected);
        }
        let decoded = |file: &str, kind: &str| {
            let shape: &[&str] = if kind == "v" {
                &[
                    "-f",
                    "framemd5",
                    "-pix_fmt",
                    "yuv420p",
                    "-fps_mode",
                    "passthrough",
                ]
            } else {
                &["-f", "s16le"]
            };
            let map = format!("0:{kind}");
            let mut args = vec!["-v", "warning", "-i", file, "-map", &map];
            args.extend(shape);
            args.push("-");
            run("ffmpeg", &args)
        };
        // Only the checksums: the clock of the two files differs.
        let sums = |file: &str| -> Vec<String> {
            String::from_utf8(decoded(file, "v"))
                .unwrap()
                .lines()
                .filter(|line| !line.starts_with('#'))
                .map(|line| line.rsplit(',').next().unwrap().trim().to_owned())
                .collect()
        };
        assert_eq!(sums(&ours).len(), count);
        assert!(sums(&ours) == sums(&theirs), "the same pictures in order");
        let heard = decoded(&ours, "a");
        assert!(heard == decoded(&theirs, "a")[..heard.len()], "the sound");
        let long = text(
            "ffprobe",
            &[
                "-v",
                "error",
                "-select_streams",
                "a",
                "-of",
                "csv=p=0",
                "-show_entries",
                "stream=duration_ts",
                &ours,
            ],
        );
        let long: u64 = long.trim().parse().unwrap();
        // The movie's clock has 30000 ticks a second, the sound 48000.
        assert!((samples..samples + 2).contains(&long), "{long}, {samples}");
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_file_with_something_missing_is_refused() {
    let settings = MovieSettings::new(16, 16, 24);
    let heads = PacketHeads::default();
    assert_eq!(
        Mp4Packets::new(settings).finish(&heads),
        Err(MovieError::NoFrames)
    );
    for frames in [[0, 0], [0, 2], [1, 2]] {
        let mut packets = Mp4Packets::new(settings);
        for frame in frames {
            packets.push_picture(b"x", frame, true).unwrap();
        }
        assert!(packets.finish(&heads).is_err(), "{frames:?}");
    }
    let mut packets = Mp4Packets::new(MovieSettings {
        sound: Some(MovieSound {
            rate: 48000,
            channels: 2,
        }),
        ..settings
    });
    packets.push_picture(b"x", 0, true).unwrap();
    packets.push_sound(b"one packet, two are needed").unwrap();
    assert_eq!(packets.finish(&heads), Err(MovieError::BadSound));
}
