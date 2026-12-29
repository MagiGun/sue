use super::*;

fn words(values: &[u32]) -> Vec<u8> {
    values.iter().flat_map(|n| n.to_be_bytes()).collect()
}

// The audio chunk starts with eight bytes of silence before a cue.
const DATA: &[u8] = b"\0\0\0\0\0\0\0\0cue!picture";

fn fixture(
    frames: u32,
    video_scale: u32,
    hz: u32,
    samples: u64,
    audio_first: bool,
    reordered: bool,
) -> Vec<u8> {
    let packets = samples.div_ceil(1024) as u32;
    let header = |scale, duration| words(&[0, 0, 0, scale, duration, 0]);
    let track = |sound| {
        let (handler, codec, count, step, scale) = if sound {
            (b"soun", b"mp4a", packets, 1024, hz)
        } else {
            (b"vide", b"avc1", frames, 1000, video_scale)
        };
        let entry = mp4_wrap(codec, &words(&[0, 1, 0, 0, 0x20010, 0, hz << 16]));
        let mut rows = vec![
            mp4_wrap(b"stsd", &[words(&[0, 1]), entry].concat()),
            mp4_wrap(b"stts", &words(&[0, 1, count, step])),
            mp4_wrap(b"stsz", &words(&[0, 1, count])),
        ];
        if sound {
            rows.push(mp4_wrap(b"ctts", &words(&[0, 1, packets, 0])));
            rows.push(mp4_wrap(b"co64", &words(&[0, 1, 0, 8])));
        } else {
            rows.push(mp4_wrap(b"stco", &words(&[0, 1, 20])));
            if reordered {
                rows.push(mp4_wrap(b"ctts", &words(&[0, 3, 1, 1000, 1, 2000, 1, 0])));
            }
        }
        let duration = count * step - 1;
        let mdia = [
            mp4_wrap(b"mdhd", &header(scale, duration)),
            mp4_wrap(b"hdlr", &words(&[0, 0, u32::from_be_bytes(*handler)])),
            mp4_wrap(b"minf", &mp4_wrap(b"stbl", &rows.concat())),
        ]
        .concat();
        let tkhd = words(&[1, 0, 0, 1 + u32::from(sound), 0, duration]);
        mp4_wrap(
            b"trak",
            &[mp4_wrap(b"tkhd", &tkhd), mp4_wrap(b"mdia", &mdia)].concat(),
        )
    };
    let index = [
        mp4_wrap(b"mvhd", &header(hz, packets * 1024 - 1)),
        track(audio_first),
        track(!audio_first),
    ]
    .concat();
    [mp4_wrap(b"mdat", DATA), mp4_wrap(b"moov", &index)].concat()
}

fn settings(rate: Rate, hz: u32) -> MovieSettings {
    let mut movie = MovieSettings::new(256, 144, 24);
    movie.rate = (rate.numerator(), rate.denominator());
    movie.sound = Some(MovieSound {
        rate: hz,
        channels: 2,
    });
    movie
}

fn child<'a>(data: &'a [u8], kind: &[u8; 4]) -> &'a [u8] {
    mp4_child(data, kind).unwrap()
}

fn track<'a>(index: &'a [u8], handler: &[u8; 4]) -> &'a [u8] {
    mp4_boxes(index)
        .unwrap()
        .into_iter()
        .filter(|b| &b.kind == b"trak")
        .map(|b| &index[b.start + 8..b.start + b.len])
        .find(|body| &child(child(body, b"mdia"), b"hdlr")[8..12] == handler)
        .unwrap()
}

fn table(body: &[u8]) -> &[u8] {
    child(child(child(body, b"mdia"), b"minf"), b"stbl")
}

fn edit(body: &[u8]) -> &[u8] {
    child(child(body, b"edts"), b"elst")
}

#[test]
fn the_movie_ends_at_the_last_picture_and_the_aac_packet_at_the_last_sample() {
    for (rate, scale, expected) in [
        (Rate::FPS_23_976, 23976, 120_120),
        (Rate::FPS_29_97, 29970, 96_096),
        (Rate::FPS_59_94, 59940, 48_048),
        (Rate::new(2997, 100), 29970, 96_096),
        (Rate::new(121, 5), 24200, 119_008),
        (Rate::FPS_24, 24000, 120_000),
    ] {
        let movie = settings(rate, 48000);
        let samples = movie.sound_frames(60);
        assert_eq!(samples, expected);
        for first in [true, false] {
            let data = fixture(60, scale, 48000, samples, first, false);
            let fast = mp4_index_first(&data).unwrap();
            let output = movie.finish_mp4(data, 60, samples).unwrap();
            assert_eq!(movie.finish_mp4(fast, 60, samples).unwrap(), output);
            assert_eq!(mp4_index_first(&output).unwrap(), output);
            assert_eq!(child(&output, b"mdat"), DATA);
            let index = child(&output, b"moov");
            let header = child(index, b"mvhd");
            let clock = u64::from(mp4_u32(header, 12).unwrap());
            let duration = u64::from(mp4_u32(header, 16).unwrap());
            assert_eq!(
                duration * u64::from(rate.numerator()),
                60 * u64::from(rate.denominator()) * clock
            );
            let video = track(index, b"vide");
            assert_eq!(mp4_u32(child(video, b"tkhd"), 20), Some(duration as u32));
            let audio = track(index, b"soun");
            let ticks = mp4_u32(child(audio, b"tkhd"), 20).unwrap();
            assert_eq!(u64::from(ticks) * 48000, samples * clock);
            assert_eq!(
                child(child(audio, b"edts"), b"elst"),
                words(&[0, 1, ticks, 0, 65536])
            );
            assert_eq!(
                mp4_u32(child(child(audio, b"mdia"), b"mdhd"), 16),
                Some(samples as u32)
            );
            assert_eq!(
                child(table(audio), b"stts"),
                words(&[0, 2, samples as u32 / 1024, 1024, 1, samples as u32 % 1024])
            );
            let cue = mp4_u32(child(table(audio), b"co64"), 12).unwrap() as usize;
            let frame = mp4_u32(child(table(video), b"stco"), 8).unwrap() as usize;
            assert_eq!(&output[cue..frame], &DATA[..12]);
            assert_eq!(&output[frame..], &DATA[12..]);
        }
    }
}

#[test]
fn a_short_sound_keeps_its_start_and_the_reordered_video_keeps_its_own_edit() {
    for hz in [44100, 48000] {
        let movie = settings(Rate::FPS_23_976, hz);
        for samples in [1, 511, 1023, 1024, 2048] {
            let data = fixture(3, 23976, hz, samples, true, true);
            let output = movie.finish_mp4(data, 3, samples).unwrap();
            let index = child(&output, b"moov");
            let video = track(index, b"vide");
            let audio = track(index, b"soun");
            assert_eq!(mp4_u32(edit(video), 12), Some(1001));
            assert_eq!(mp4_u32(edit(video), 8), mp4_u32(child(index, b"mvhd"), 16));
            assert_eq!(mp4_u32(edit(audio), 12), Some(0));
            let ticks = u64::from(mp4_u32(edit(audio), 8).unwrap());
            assert_eq!(
                ticks * u64::from(hz),
                samples * u64::from(mp4_u32(child(index, b"mvhd"), 12).unwrap())
            );
            assert_eq!(
                child(table(video), b"ctts"),
                words(&[0, 3, 1, 1001, 1, 2002, 1, 0])
            );
            assert_eq!(
                child(table(audio), b"stts"),
                words(&[
                    0,
                    1,
                    samples.div_ceil(1024) as u32,
                    samples.min(1024) as u32
                ])
            );
            assert_eq!(child(&output, b"mdat"), DATA);
        }
    }
}

#[test]
fn a_single_packet_can_have_zero_delta_but_a_multi_packet_stream_cannot() {
    for rate in [44100, 48000] {
        let movie = settings(Rate::FPS_24, rate);
        for samples in [1, 317, 1023, 1024, 1025] {
            let mut data = fixture(3, 24000, rate, samples, false, false);
            let tag = data.windows(4).rposition(|w| w == b"stts").unwrap();
            put(&mut data, tag + 16, 0).unwrap();
            let result = movie.finish_mp4(data, 3, samples);
            if samples > 1024 {
                assert!(result.is_err());
            } else {
                let output = result.unwrap();
                let audio = track(child(&output, b"moov"), b"soun");
                assert_eq!(
                    child(table(audio), b"stts"),
                    words(&[0, 1, 1, samples as u32])
                );
                assert_eq!(child(&output, b"mdat"), DATA);
            }
        }
    }
}

#[test]
fn unknown_timing_must_never_be_classed_as_aac_padding() {
    let movie = settings(Rate::FPS_24, 48000);
    let original = fixture(3, 24000, 48000, 1025, false, false);
    for tag in [b"stts", b"ctts", b"stsz", b"mp4a", b"avc1"] {
        let mut data = original.clone();
        let pos = data.windows(4).rposition(|w| w == tag).unwrap();
        if tag == b"ctts" || tag == b"stts" {
            put(&mut data, pos + 16, 1).unwrap();
        } else {
            data[pos..pos + 4].copy_from_slice(b"junk");
        }
        assert!(movie.finish_mp4(data, 3, 1025).is_err());
    }
    assert!(movie.finish_mp4(original.clone(), 3, 1024).is_err());
    assert!(movie.finish_mp4(original.clone(), 3, 6001).is_err());
    let edited = movie.finish_mp4(original, 3, 1025).unwrap();
    assert!(movie.finish_mp4(edited, 3, 1025).is_err());
}

#[test]
fn no_pcm_leaves_the_existing_silent_movie_path_unchanged() {
    let mut movie = settings(Rate::FPS_23_976, 48000);
    movie.sound = None;
    let data = fixture(3, 23976, 48000, 1, false, true);
    let index = child(&data, b"moov");
    let last = mp4_boxes(index).unwrap().pop().unwrap();
    let silent = [
        mp4_wrap(b"mdat", DATA),
        mp4_wrap(b"moov", &index[..last.start]),
    ]
    .concat();
    let mut expected = silent.clone();
    mp4_set_cadence(&mut expected, Rate::FPS_23_976, 3).unwrap();
    let output = movie.finish_mp4(silent, 3, 0).unwrap();
    assert_eq!(mp4_index_first(&expected).unwrap(), output);
}

#[test]
fn the_first_fractional_picture_includes_the_last_complete_sample() {
    let movie = settings(Rate::FPS_23_976, 48000);
    let samples = movie.sound_frames(1);
    assert_eq!(samples, 2002);
    let data = fixture(1, 23976, 48000, samples, false, false);
    let output = movie.finish_mp4(data, 1, samples).unwrap();
    let audio = track(child(&output, b"moov"), b"soun");
    assert_eq!(
        child(table(audio), b"stts"),
        words(&[0, 2, 1, 1024, 1, 978])
    );
}

#[test]
fn long_decimal_shots_use_the_reduced_clock_before_rounding_the_movie() {
    let rate = Rate::new(2997, 100);
    let movie = settings(rate, 48000);
    let samples = movie.sound_frames(100_000);
    assert_eq!(
        clock(rate, 100_000, 48000, samples),
        Some((299_700, 1_000_000_000, 999_999_999))
    );
    let samples = movie.sound_frames(97_411);
    let (scale, duration, played) = clock(rate, 97_411, 48000, samples).unwrap();
    assert_eq!((scale, played), (48000, samples));
    assert!((duration * 2997).abs_diff(97_411 * 100 * 48000) <= 2997 / 2);
}
