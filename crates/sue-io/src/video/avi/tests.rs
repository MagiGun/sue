use super::*;

fn u32_at(data: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(data[at..at + 4].try_into().unwrap())
}

fn tag(data: &[u8], name: &[u8; 4]) -> usize {
    data.windows(4).position(|item| item == name).unwrap()
}

fn settings() -> MovieSettings {
    let mut settings = MovieSettings::new(16, 8, 30);
    settings.rate = (30_000, 1001);
    settings.sound = Some(MovieSound {
        rate: 48_000,
        channels: 2,
    });
    settings
}

fn encode(order: usize) -> Vec<u8> {
    let settings = settings();
    assert_eq!(settings.sound_frames(30_000), 48_048_000);
    let total = settings.sound_frames(5) as usize;
    let mut samples = vec![0.0; (total + 10) * 2];
    samples[..4].copy_from_slice(&[1.2, -1.2, 0.5, -0.5]);
    samples[3202..3204].copy_from_slice(&[0.5, 1.0]);
    samples[2 * total - 2..2 * total].copy_from_slice(&[-0.5, 0.5]);
    samples[2 * total..].fill(1.0);
    let mut writer = MjpegAvi::sink(settings).unwrap();
    assert_eq!(writer.write_sound(&[0.0]), Err(MovieError::BadSound));
    if order == 0 {
        writer.write_sound(&samples).unwrap();
    }
    for (i, len) in [3, 4, 5, 8, 9].into_iter().enumerate() {
        if order == 1 {
            let range =
                settings.sound_frames(i) as usize * 2..settings.sound_frames(i + 1) as usize * 2;
            writer.write_sound(&samples[range]).unwrap();
        }
        writer.push_jpeg(&[i as u8; 9][..len]).unwrap();
        if order == 2 && i == 2 {
            writer.write_sound(&samples[..5000]).unwrap();
        }
    }
    match order {
        2 => writer.write_sound(&samples[5000..]).unwrap(),
        3 => writer.write_sound(&samples).unwrap(),
        _ => {}
    }
    writer.finish()
}

#[test]
fn early_interleaved_partial_and_late_sound_make_identical_indexed_pcm() {
    let bytes = encode(0);
    for order in 1..=3 {
        assert!(bytes == encode(order), "sample order {order}");
    }
    assert_eq!(u32_at(&bytes, 4) as usize + 8, bytes.len());
    let avih = tag(&bytes, b"avih");
    assert_eq!(u32_at(&bytes, avih + 20), 0x110);
    assert_eq!(u32_at(&bytes, avih + 24), 5);
    assert_eq!(u32_at(&bytes, avih + 32), 2);
    let auds = tag(&bytes, b"auds");
    assert_eq!(u32_at(&bytes, auds + 20), 4);
    assert_eq!(u32_at(&bytes, auds + 24), 192_000);
    assert_eq!(u32_at(&bytes, auds + 32), 8008);
    assert_eq!(u32_at(&bytes, auds + 44), 4);
    let format = auds + 64;
    assert_eq!(&bytes[format..format + 4], &[1, 0, 2, 0]);
    assert_eq!(u32_at(&bytes, format + 4), 48_000);
    assert_eq!(u32_at(&bytes, format + 8), 192_000);
    assert_eq!(&bytes[format + 12..format + 16], &[4, 0, 16, 0]);
    let movi = tag(&bytes, b"movi");
    let idx = tag(&bytes, b"idx1");
    assert_eq!(movi + u32_at(&bytes, movi - 4) as usize, idx);
    assert_eq!(u32_at(&bytes, idx + 4), 5 * 32);
    let mut at = movi + 4;
    let mut pcm = Vec::new();
    for (i, length) in [1601, 1602, 1601, 1602, 1602].into_iter().enumerate() {
        for (j, name) in [b"00dc", b"01wb"].into_iter().enumerate() {
            let entry = idx + 8 + i * 32 + j * 16;
            let size = u32_at(&bytes, at + 4) as usize;
            assert_eq!(&bytes[at..at + 4], name);
            assert_eq!(&bytes[entry..entry + 4], name);
            assert_eq!(u32_at(&bytes, entry + 8) as usize, at - movi);
            assert_eq!(u32_at(&bytes, entry + 12) as usize, size);
            if j == 1 {
                assert_eq!(size, length * 4);
                pcm.extend_from_slice(&bytes[at + 8..at + 8 + size]);
            }
            at += 8 + size + size % 2;
        }
    }
    assert_eq!(at, idx);
    let samples: Vec<_> = pcm
        .as_chunks::<2>()
        .0
        .iter()
        .map(|p| i16::from_le_bytes([p[0], p[1]]))
        .collect();
    assert_eq!(samples.len(), 8008 * 2);
    assert_eq!(&samples[..4], &[32767, -32767, 16384, -16384]);
    assert_eq!(&samples[3202..3204], &[16384, 32767]);
    assert_eq!(&samples[16014..], &[-16384, 16384]);
}

#[test]
fn short_mono_track_pads_silence_and_a_seekable_stream_ends_after_the_index() {
    let mut settings = settings();
    settings.sound = Some(MovieSound {
        rate: 44_100,
        channels: 1,
    });
    let mut out = Cursor::new(Vec::new());
    let mut writer = MjpegAvi::stream(settings, &mut out).unwrap();
    writer.write_sound(&[1.0]).unwrap();
    writer.push_jpeg(&[1, 2, 3]).unwrap();
    writer.push_jpeg(&[4, 5]).unwrap();
    writer.write_sound(&[-1.0]).unwrap();
    let size = writer.finish_stream().unwrap();
    assert_eq!(out.position(), size as u64);
    let bytes = out.into_inner();
    assert_eq!(bytes.len(), size);
    let wb = tag(&bytes, b"01wb");
    assert_eq!(u32_at(&bytes, wb + 4), 1471 * 2);
    assert_eq!(&bytes[wb + 8..wb + 12], &[255, 127, 1, 128]);
    assert!(bytes[wb + 12..wb + 8 + 2942].iter().all(|v| *v == 0));
    let silent = MjpegAvi::new(4, 2, 12).finish();
    assert!(!silent.windows(4).any(|tag| tag == b"auds"));
}

#[test]
fn invalid_audio_and_size_limits_fail_before_mutating_output() {
    let mut bad = settings();
    bad.sound.as_mut().unwrap().channels = 3;
    assert_eq!(MjpegAvi::sink(bad).unwrap_err(), MovieError::BadSound);
    let mut writer = MjpegAvi::sink(settings()).unwrap();
    writer.received = MAX_LEAD;
    assert_eq!(writer.write_sound(&[0.0; 2]), Err(MovieError::SoundAhead));
    writer.body_len = u32::MAX - 1024;
    assert_eq!(writer.push_jpeg(&[255; 4]), Err(MovieError::AviFull));
    assert_eq!(writer.frames(), 0);
    assert_eq!(writer.out.position(), 0);
}

/// Set SUE_SCORE_AVI to a fresh filename for an independent player test.
#[test]
#[ignore = "writes a one-second stereo AVI to SUE_SCORE_AVI"]
fn write_stereo_avi_fixture() {
    let path = std::env::var_os("SUE_SCORE_AVI").expect("set SUE_SCORE_AVI to a new path");
    let file = std::fs::File::create_new(path).unwrap();
    let mut settings = MovieSettings::new(160, 96, 24);
    settings.sound = Some(MovieSound {
        rate: 48_000,
        channels: 2,
    });
    let mut avi = MjpegAvi::stream(settings, std::io::BufWriter::new(file)).unwrap();
    for frame in 0..24 {
        let mut pixels = [35, 48, 80, 255].repeat(160 * 96);
        for y in 32..64 {
            for x in frame * 5 + 4..frame * 5 + 36 {
                let offset = (y * 160 + x) * 4;
                pixels[offset..offset + 4].copy_from_slice(&[248, 184, 68, 255]);
            }
        }
        let tile = RasterTile2D::from_bytes(160, 96, PixelFormat::Rgba8, pixels).unwrap();
        let samples: Vec<_> = (frame * 2000..(frame + 1) * 2000)
            .flat_map(|n| {
                [440.0, 660.0]
                    .map(|hz| (std::f32::consts::TAU * hz * n as f32 / 48_000.0).sin() * 0.25)
            })
            .collect();
        avi.write_sound(&samples).unwrap();
        avi.write_frame(&tile).unwrap();
    }
    assert!(avi.finish_stream().unwrap() > 192_000);
}
