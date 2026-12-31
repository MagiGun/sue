use super::*;
use crate::doc;
use std::io::{self, Cursor, Seek, SeekFrom, Write};
use sue_core::{PCMFloat1D, Rate, ReversibleTransaction};

fn fixture([width, height]: [u32; 2], rate: Rate) -> (Arena, Board) {
    let mut arena = Arena::new();
    let (mut edit, picture) = doc::create(&doc::NewPicture {
        width,
        height,
        ..Default::default()
    })
    .unwrap();
    edit.apply(&mut arena).unwrap();
    anim::setup::create_timeline_at_rate(
        &arena,
        picture,
        rate,
        24,
        &anim::setup::Settings::named("Shot"),
    )
    .apply(&mut arena)
    .unwrap();
    let pcm = PCMFloat1D::new(48_000, 1, vec![0.25; 48_000]).unwrap();
    let (mut edit, _) = anim::add_audio(
        picture,
        anim::timeline(&arena, picture).unwrap(),
        "Voice",
        pcm,
        0,
    );
    edit.apply(&mut arena).unwrap();
    let mut board = Board::open(&arena, picture).unwrap();
    board.add(0, 0, 0, "Hold".into()).unwrap();
    board.panels[0].duration = 3;
    (arena, board)
}

#[test]
fn native_and_review_movies_share_transition_timing_seek_index_and_pcm() {
    let (arena, mut board) = fixture([720, 405], Rate::FPS_29_97);
    board.add(0, 3, 5, "Second".into()).unwrap();
    board.panels[1].overlap = 1;
    board.panels[1].sound_in = 1;
    let mut reference = Vec::new();
    for (full, size) in [(false, [640, 360]), (true, [720, 405])] {
        let mut out = Cursor::new(Vec::new());
        let (written, audio) = avi(&arena, &board, full, true, Steps::NOW, &mut out).unwrap();
        let bytes = out.into_inner();
        assert!(audio);
        assert_eq!(bytes.len(), written);
        let (frames, rate) = sue_io::decode_frames_at_rate(&bytes).unwrap();
        assert_eq!(rate, Rate::FPS_29_97);
        assert_eq!(frames.len(), 5);
        assert_eq!([frames[0].width(), frames[0].height()], size);
        let u32_at = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
        let find = |tag: &[u8; 4]| bytes.windows(4).position(|s| s == tag).unwrap();
        let movi = find(b"movi");
        let idx = movi + u32_at(movi - 4);
        assert_eq!(&bytes[idx..idx + 4], b"idx1");
        assert_eq!(u32_at(idx + 4), 5 * 32);
        assert_eq!(u32_at(find(b"auds") + 32), 8008);
        let mut pcm = Vec::new();
        for (i, samples) in [1601, 1602, 1601, 1602, 1602].into_iter().enumerate() {
            let index = idx + 8 + i * 32;
            let picture = movi + u32_at(index + 8);
            let sound = movi + u32_at(index + 24);
            assert_eq!(&bytes[picture..picture + 4], b"00dc");
            assert_eq!(u32_at(index + 4), 0x10);
            assert_eq!(u32_at(index + 12), u32_at(picture + 4));
            assert_eq!(&bytes[sound..sound + 4], b"01wb");
            assert_eq!(u32_at(sound + 4), samples * 4);
            pcm.extend_from_slice(&bytes[sound + 8..sound + 8 + samples * 4]);
        }
        if full {
            assert_eq!(pcm, reference);
        } else {
            reference = pcm;
        }
    }
}

#[test]
fn an_animatic_is_an_mp4_with_its_cuts_and_its_sound() {
    use sue_platform::movie;
    if !movie::mp4_available() || !movie::mp4_sound_available() {
        println!("skipped: this system has no MP4 encoder");
        return;
    }
    let (mut arena, mut board) = fixture([720, 405], Rate::FPS_24);
    // The second shot shows another picture: a layer comes in late.
    let picture = board.picture();
    let (mut add, late) = doc::add_raster_layer(
        &arena,
        picture,
        None,
        "Late".into(),
        Some([200, 20, 20, 255]),
    )
    .unwrap();
    add.apply(&mut arena).unwrap();
    let mut sequence = anim::timeline(&arena, picture).unwrap().clone();
    let mut track = anim::setup::layer_track("Late", late, sequence.rate, 24);
    track.clips_mut()[0].start = sue_core::Time::from_frames(12, sequence.rate);
    sequence.tracks.push(track);
    anim::set(picture, sequence, "Late")
        .apply(&mut arena)
        .unwrap();
    board.panels[0].duration = 8;
    board.add(0, 12, 12, "Second".into()).unwrap();
    board.panels[1].duration = 6;
    for (full, size) in [(false, [640, 360]), (true, [720, 406])] {
        let mut out = Cursor::new(Vec::new());
        let (written, sound) =
            movie(&arena, &board, [full, true], true, Steps::NOW, &mut out).unwrap();
        let bytes = out.into_inner();
        assert!(sound);
        assert_eq!(bytes.len(), written);
        assert_eq!(&bytes[4..8], b"ftyp");
        assert!(bytes.windows(4).any(|tag| tag == b"mp4a"));
        if !sue_platform::video::available() {
            continue;
        }
        let path = std::env::temp_dir().join(format!("sue-animatic-{}.mp4", EntityId::new()));
        std::fs::write(&path, bytes).unwrap();
        // The file is closed again before it is removed.
        {
            let mut film = sue_platform::video::VideoDecoder::open(&path, None, false).unwrap();
            assert_eq!(film.size(), size.into());
            let ticks = settings(&board, size, true);
            let mut rgba = Vec::new();
            let mut red = |at| {
                // The middle of the time a frame shows.
                let time = (ticks.frame_time(at) + ticks.frame_time(at + 1)) / 2;
                film.frame_at(time as i64, &mut rgba).unwrap().unwrap();
                let middle = (size[1] / 2 * size[0] + size[0] / 2) as usize * 4;
                rgba[middle] > 150 && rgba[middle + 1] < 80
            };
            assert!(!red(0) && !red(7), "the first shot");
            assert!(red(8) && red(13), "the second shot");
        }
        std::fs::remove_file(path).unwrap();
    }
}

// Count bytes, seeks and the largest single write without allocating the
// movie. A hold long enough to exceed the review limit costs one JPEG.
#[derive(Default)]
struct Meter {
    pos: u64,
    size: u64,
    largest: usize,
}
impl Write for Meter {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.largest = self.largest.max(bytes.len());
        self.pos += bytes.len() as u64;
        self.size = self.size.max(self.pos);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
impl Seek for Meter {
    fn seek(&mut self, at: SeekFrom) -> io::Result<u64> {
        self.pos = match at {
            SeekFrom::Start(pos) => pos,
            SeekFrom::Current(delta) => self.pos.checked_add_signed(delta).unwrap(),
            SeekFrom::End(delta) => self.size.checked_add_signed(delta).unwrap(),
        };
        Ok(self.pos)
    }
}

#[test]
fn long_delivery_streams_past_the_review_budget_in_bounded_writes() {
    let (arena, mut board) = fixture([64, 64], Rate::FPS_24);
    board.panels[0].duration = 100_000;
    let mut out = Meter::default();
    assert_eq!(
        avi(&arena, &board, false, false, Steps::NOW, &mut out),
        Err(tr!("board-movie-full"))
    );
    assert_eq!(out.size, 0);
    let (size, sound) = avi(&arena, &board, true, false, Steps::NOW, &mut out).unwrap();
    assert!(!sound);
    assert!(size > 48 * 1024 * 1024);
    assert_eq!(out.size, size as u64);
    assert_eq!(out.pos, out.size);
    assert!(out.largest <= 8192);
}

#[test]
fn dimensions_rate_and_pcm_limits_fail_before_the_first_write() {
    let mut out = Meter::default();
    let (arena, board) = fixture([8, 8], Rate::new(1, 2));
    assert_eq!(
        avi(&arena, &board, true, false, Steps::NOW, &mut out),
        Err(tr!("board-movie-rate"))
    );
    let (mut arena, mut board) = fixture([8, 8], Rate::new(1, 1));
    board.panels[0].duration = 100_000;
    assert!(avi(&arena, &board, true, true, Steps::NOW, &mut out).is_err());
    assert!(Budget::Avi.check(u64::from(u32::MAX)).is_ok());
    assert_eq!(
        Budget::Avi.check(u64::from(u32::MAX) + 1),
        Err(tr!("board-movie-avi-limit"))
    );
    assert!(Budget::Web.check(128 * 1024 * 1024).is_ok());
    assert!(Budget::Web.check(128 * 1024 * 1024 + 1).is_err());
    board.panels[0].duration = 1;
    for size in [[8192, 8192], [32768, 1]] {
        anim::setup::OutputFrame::filling(size)
            .apply(board.picture())
            .apply(&mut arena)
            .unwrap();
        assert_eq!(
            avi(&arena, &board, true, false, Steps::NOW, &mut out),
            Err(tr!("board-movie-size"))
        );
    }
    assert_eq!(out.size, 0);
}
