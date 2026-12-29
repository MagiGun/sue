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
        let (written, audio) = movie(&arena, &board, full, true, Steps::NOW, &mut out).unwrap();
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
        movie(&arena, &board, false, false, Steps::NOW, &mut out),
        Err(tr!("board-movie-full"))
    );
    assert_eq!(out.size, 0);
    let (size, sound) = movie(&arena, &board, true, false, Steps::NOW, &mut out).unwrap();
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
        movie(&arena, &board, true, false, Steps::NOW, &mut out),
        Err(tr!("board-movie-rate"))
    );
    let (mut arena, mut board) = fixture([8, 8], Rate::new(1, 1));
    board.panels[0].duration = 100_000;
    assert!(movie(&arena, &board, true, true, Steps::NOW, &mut out).is_err());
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
            movie(&arena, &board, true, false, Steps::NOW, &mut out),
            Err(tr!("board-movie-size"))
        );
    }
    assert_eq!(out.size, 0);
}
