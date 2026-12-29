use super::super::{mp4_index_first, mp4_wrap};
use super::*;

fn words(input: &[u32]) -> Vec<u8> {
    input.iter().flat_map(|n| n.to_be_bytes()).collect()
}

fn fixture(frames: u32, scale: u32, audio: bool, offsets: Option<&[u32]>) -> Vec<u8> {
    let mut rows = vec![
        mp4_wrap(b"stts", &words(&[0, 1, frames, 1000])),
        mp4_wrap(b"stsz", &words(&[0, 123, frames])),
    ];
    if let Some(table) = offsets {
        rows.push(mp4_wrap(b"ctts", &words(table)));
    }
    let size = frames * 1000 - 1;
    let header = |time, count| words(&[0, 0, 0, time, count, 0]);
    let movie = mp4_wrap(b"mvhd", &header(if audio { 48000 } else { scale }, size));
    let media = [
        mp4_wrap(b"mdhd", &header(scale, size)),
        mp4_wrap(b"hdlr", &words(&[0, 0, u32::from_be_bytes(*b"vide")])),
        mp4_wrap(b"minf", &mp4_wrap(b"stbl", &rows.concat())),
    ]
    .concat();
    let track = mp4_wrap(
        b"trak",
        &[
            mp4_wrap(b"tkhd", &words(&[1, 0, 0, 1, 0, size])),
            mp4_wrap(b"mdia", &media),
        ]
        .concat(),
    );
    let mut tracks = vec![movie, track];
    if audio {
        let sound = [
            mp4_wrap(b"mdhd", &header(48000, 96255)),
            mp4_wrap(b"hdlr", &words(&[0, 0, u32::from_be_bytes(*b"soun")])),
        ]
        .concat();
        tracks.push(mp4_wrap(
            b"trak",
            &[
                mp4_wrap(b"tkhd", &words(&[1, 0, 0, 2, 0, 96255])),
                mp4_wrap(b"mdia", &sound),
            ]
            .concat(),
        ));
    }
    [
        mp4_wrap(b"mdat", b"unchanged"),
        mp4_wrap(b"moov", &tracks.concat()),
    ]
    .concat()
}

fn body<'a>(mut a: &'a [u8], path: &[&[u8; 4]]) -> &'a [u8] {
    for tag in path {
        a = mp4_child(a, tag).unwrap();
    }
    a
}

#[test]
fn broadcast_and_true_decimal_exports_have_different_stream_clocks() {
    for (rate, scale, delta) in [
        (Rate::FPS_29_97, 30_000, 1001),
        (Rate::new(2997, 100), 29_970, 1000),
    ] {
        let mut data = fixture(60, 29970, true, None);
        let before = data.clone();
        mp4_set_cadence(&mut data, rate, 60).unwrap();
        assert_eq!(data.len(), before.len());
        assert_eq!(body(&data, &[b"mdat"]), b"unchanged");
        let index = body(&data, &[b"moov"]);
        let sound = mp4_boxes(index).unwrap().into_iter().last().unwrap();
        let audio = &index[sound.start..];
        assert_eq!(audio, &before[before.len() - audio.len()..]);
        assert_eq!(mp4_u32(body(index, &[b"mvhd"]), 16), Some(96255));
        let video = body(index, &[b"trak"]);
        assert_eq!(track_duration(video), Some(96096));
        let media = body(video, &[b"mdia"]);
        assert_eq!(mp4_u32(body(media, &[b"mdhd"]), 12), Some(scale));
        assert_eq!(mp4_u32(body(media, &[b"mdhd"]), 16), Some(delta * 60));
        assert_eq!(
            mp4_u32(body(media, &[b"minf", b"stbl", b"stts"]), 12),
            Some(delta)
        );
    }
}

#[test]
fn silent_cut_and_reordered_frames_keep_every_display_time() {
    let mut data = fixture(3, 23976, false, Some(&[0, 3, 1, 1000, 1, 2000, 1, 0]));
    mp4_set_cadence(&mut data, Rate::FPS_23_976, 3).unwrap();
    let moved = mp4_index_first(&data).unwrap();
    let movie = body(&moved, &[b"moov", b"mvhd"]);
    assert_eq!(mp4_u32(movie, 12), Some(24000));
    assert_eq!(mp4_u32(movie, 16), Some(3003));
    let t = body(&moved, &[b"moov", b"trak"]);
    let edit = body(t, &[b"edts", b"elst"]);
    assert_eq!(mp4_u32(edit, 8), Some(3003));
    assert_eq!(mp4_u32(edit, 12), Some(1001));
    let table = body(t, &[b"mdia", b"minf", b"stbl", b"ctts"]);
    assert_eq!(table, words(&[0, 3, 1, 1001, 1, 2002, 1, 0]));
    let mut signed = fixture(
        3,
        59940,
        false,
        Some(&[1 << 24, 3, 1, 0, 1, 1000, 1, (-1000i32).cast_unsigned()]),
    );
    mp4_set_cadence(&mut signed, Rate::FPS_59_94, 3).unwrap();
    let table = body(
        &signed,
        &[b"moov", b"trak", b"mdia", b"minf", b"stbl", b"ctts"],
    );
    assert_eq!(mp4_u32(table, 28), Some((-1001i32).cast_unsigned()));
}

#[test]
fn long_shots_keep_duration_and_large_headers() {
    let mut data = fixture(100_000, 23976, false, None);
    mp4_set_cadence(&mut data, Rate::FPS_23_976, 100_000).unwrap();
    let media = body(&data, &[b"moov", b"trak", b"mdia", b"mdhd"]);
    assert_eq!(mp4_u32(media, 16), Some(100_100_000));
    for track in [false, true] {
        let mut v1 = [0u8; 36];
        v1[0] = 1;
        let n = 5_234_678_910;
        set_duration(&mut v1, track, n).unwrap();
        let at = if track { 28 } else { 24 };
        assert_eq!(&v1[at..at + 8], &n.to_be_bytes());
    }
}

#[test]
fn malformed_counts_and_unrepresentable_rates_are_atomic() {
    for (mut bytes, rate) in [
        (fixture(4, 29970, true, None), Rate::FPS_29_97),
        (
            fixture(3, 29970, true, Some(&[0, 1, 2, 1000])),
            Rate::FPS_29_97,
        ),
        (
            fixture(3, 29970, true, Some(&[0, 1, 3, 500])),
            Rate::FPS_29_97,
        ),
        (
            fixture(3, 29970, false, None),
            Rate::new(u32::MAX, u32::MAX - 1),
        ),
        (vec![0_u8; 12], Rate::FPS_24),
    ] {
        let before = bytes.clone();
        assert_eq!(
            mp4_set_cadence(&mut bytes, rate, 3),
            Err(MovieError::BadRate)
        );
        assert_eq!(bytes, before);
    }
}
