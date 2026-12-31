//! Opt-in, file-free 60 fps export probe. Run the ignored test with --nocapture.
//! SUE_SPEED67_MODE=check|retained|fresh, SUE_SPEED67_HEIGHT=180|720|1080,
//! SUE_SPEED67_FRAMES=60..180, SUE_SPEED67_FX=normal|screen|shadow, SUE_SPEED67_PNG=1.
//! Check defaults to 96x54. Shadow includes Screen and adds a held-cel effect.
//! Keep SUE_THREADS fixed between runs. Compare "speed67 cels" and "speed67 rgba".
//! Throughput and the 60 Hz budget count view + render. Wall time also includes
//! initialization, diagnostics and optional encoding, before the parity pass.

use super::movie_tests::encode_movie;
use super::{Frames, RenderOptions, Steps, composite};
use crate::anim::{
    self,
    motion::{self, Ease, fx},
    setup,
};
use crate::{camera, doc};
use sue_core::{Arena, EntityId, Rate, ReversibleTransaction, Time};
use sue_model::{BlendMode, picture};
use sue_platform::time::Instant;

const SCARVES: [[u8; 4]; 4] = [
    [255, 76, 71, 255],
    [255, 98, 66, 255],
    [252, 121, 64, 255],
    [251, 86, 94, 255],
];
const EXPORT: RenderOptions = RenderOptions {
    paper: true,
    drafts: false,
};

// Use the same 320x180 design space at each resolution, with no RNG or raster assets.
fn draw(arena: &mut Arena, id: EntityId, pixel: impl Fn(i32, i32) -> [u8; 4]) {
    let tile = doc::raster_mut(arena, id).unwrap();
    let (w, h) = (tile.width() as i32, tile.height() as i32);
    for (i, rgba) in tile
        .bytes_mut()
        .unwrap()
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .enumerate()
    {
        let i = i as i32;
        *rgba = pixel(i % w * 320 / w, i / w * 180 / h);
    }
}

fn courier(x: i32, y: i32, pose: usize) -> [u8; 4] {
    let ink = [25, 18, 52, 255];
    let step: i32 = [-18, 1, 18, -2][pose];
    let dy = (y - 90) - step.abs() / 6;
    let dx = x - 160;
    if (-67..=18).contains(&dx) && (dy + ((dx + 16).min(0) * step / 64)).abs() <= 7 {
        SCARVES[pose]
    } else if (dx - 7).pow(2) + (dy + 22).pow(2) < 19 * 19 {
        if dx > 4 && (-29..-19).contains(&dy) {
            [138, 238, 255, 255]
        } else {
            ink
        }
    } else if (6..38).contains(&dy) && (dx + dy / 4).abs() < 15 {
        if dx < -14 { [53, 170, 214, 255] } else { ink }
    } else if (35..66).contains(&dy) && (dx + 9).abs().abs_diff((step * (dy - 35) / 22).abs()) < 6 {
        ink
    } else {
        [0; 4]
    }
}

struct Shot {
    frames: Frames,
    cels: [EntityId; 4],
    // Stable identities across runs, since native entity IDs are fresh on each invocation.
    exposure: Vec<Option<usize>>,
    third: usize,
}

fn scene(size: [u32; 2], count: u32, effect: &str) -> Shot {
    let [width, height] = size;
    let mut arena = Arena::new();
    let (mut made, page) = doc::create(&doc::NewPicture {
        width,
        height,
        paper: None,
        ..Default::default()
    })
    .unwrap();
    made.apply(&mut arena).unwrap();
    let sky = doc::layers(&arena, page)[0].id;
    draw(&mut arena, sky, |x, y| {
        if (x - 244).pow(2) + (y - 42).pow(2) < 20 * 20 {
            [255, 242, 184, 255]
        } else {
            [42 + y as u8, 42 + (y / 2) as u8, 122, 255]
        }
    });

    let (mut make, lens) = camera::new_camera(&arena, page, None);
    make.apply(&mut arena).unwrap();
    let time = |f: u32| Time::from_frames(i64::from(f), Rate::new(60, 1));
    let edges = [(0, -1.0_f32), (count - 1, 1.)];
    for (frame, side) in edges {
        let at = camera::Camera {
            center: [(0.5 + 0.04 * side) * width as f32, height as f32 * 0.5],
            scale: 1.15,
            angle: 0.,
        };
        camera::key(&arena, lens, time(frame), at)
            .apply(&mut arena)
            .unwrap();
    }
    // The camera carries both skylines. Near buildings move faster. A cone of
    // translucent station light crosses behind the runner and changes intensity.
    for (name, speed, pitch, horizon) in [
        ("Towers", -0.015, 17, 43),
        ("Roofs", -0.075, 33, 89),
        ("Headlights", 0.36, 1, 0),
    ] {
        let (mut make, id) =
            doc::add_raster_layer(&arena, page, Some(lens), name.into(), None).unwrap();
        make.apply(&mut arena).unwrap();
        let light = name == "Headlights";
        draw(&mut arena, id, |x, y| {
            if light {
                let distance = (x - 182 + y / 3).abs();
                return [255, 204, 91, (180 - 6 * distance).max(0) as u8];
            }
            let roof = horizon + (x / pitch * 29) % 43;
            if y < roof {
                [0; 4]
            } else if y > roof + 4 && x % 7 < 3 && y % 9 < 5 {
                [255, 198, 117, 229]
            } else if pitch == 17 {
                [60, 68, 142, 241]
            } else {
                [24, 26, 63, 255]
            }
        });
        if light && effect != "normal" {
            doc::set(id, picture::BLEND, BlendMode::Screen.name())
                .apply(&mut arena)
                .unwrap();
        }
        for (frame, side) in edges {
            let mut pose = motion::Pose::still(size);
            pose.position[0] = width as f32 * side * speed;
            pose.opacity = light.then_some(0.7 + 0.26 * side);
            motion::key_pose(&arena, id, time(frame), &pose, Ease::Linear)
                .apply(&mut arena)
                .unwrap();
        }
    }
    setup::create_timeline(
        &arena,
        page,
        60,
        count,
        &setup::Settings::named("Night run"),
    )
    .apply(&mut arena)
    .unwrap();
    let (mut make, actor, track) = anim::add_folder(&arena, page, None);
    make.apply(&mut arena).unwrap();
    let cels: [EntityId; 4] = std::array::from_fn(|i| {
        let (mut make, cel) = anim::new_cel(&arena, page, actor, i as u32 * 5).unwrap();
        make.apply(&mut arena).unwrap();
        draw(&mut arena, cel, |x, y| courier(x, y, i));
        cel
    });

    let mut sequence = anim::timeline(&arena, page).unwrap().clone();
    let third = count / 15 * 5;
    let mut exposure = Vec::new();
    let (mut frame, mut stride) = (0_u32, 0_usize);
    while frame < count {
        let on_ones = (third..count - third).contains(&frame);
        let cel = (frame != count / 2).then_some(stride % 4);
        sequence = anim::assign(&sequence, track, frame, cel.map(|i| cels[i]), page, count);
        frame = (frame + if on_ones { 1 } else { 5 }).min(count);
        exposure.resize(frame as usize, cel);
        stride += 1;
    }
    anim::set(page, sequence.clone(), "Expose runner")
        .apply(&mut arena)
        .unwrap();
    if effect == "shadow" {
        let mut draft = fx::Draft::default();
        draft.add(fx::Kind::Shadow, Time::ZERO);
        draft
            .edit(&arena, page, actor, "Shadow".into())
            .unwrap()
            .apply(&mut arena)
            .unwrap();
    }
    Shot {
        frames: Frames {
            arena: arena.into(),
            picture: page,
            frames: 0..count,
            camera: true,
            output: None,
            sequence,
            after: Vec::new(),
        },
        cels,
        exposure,
        third: third as usize,
    }
}

// A repeatable fingerprint over all RGBA bytes (two pixels per word).
fn digest(bytes: &[u8]) -> u64 {
    let (words, tail) = bytes.as_chunks::<8>();
    assert!(tail.is_empty());
    words.iter().fold(0xcbf2_9ce4_8422_2325, |h, &p| {
        (h ^ u64::from_le_bytes(p)).wrapping_mul(0x100_0000_01b3)
    })
}

fn verify_movie(frames: &Frames, [w, h]: [u32; 2], hashes: &[u64]) {
    // Real retiming, frame reuse, scaling and delivery, without opening a codec.
    let mut i = 0;
    let total = encode_movie(
        frames,
        sue_io::MovieSettings::new(w, h, 60),
        true,
        Steps::NOW,
        |tile, _| {
            let view = frames.view(i).unwrap();
            let fresh = composite::flatten_view(&frames.arena, frames.picture, EXPORT, Some(&view))
                .unwrap();
            let actual = tile.bytes().unwrap();
            let expected = fresh.bytes().unwrap();
            assert_eq!(actual.len(), expected.len());
            if let Some(offset) = actual.iter().zip(expected).position(|(a, b)| a != b) {
                panic!(
                    "frame {i}, RGBA byte {offset}: {} expected {}",
                    actual[offset], expected[offset]
                );
            }
            assert_eq!(digest(actual), hashes[i], "frame {i}");
            i += 1;
            Ok(())
        },
    )
    .unwrap();
    assert_eq!((total, i), (hashes.len(), hashes.len()));
}

fn summary(section: &str, elapsed: &[f64]) {
    let mut times = elapsed.to_vec();
    times.sort_unstable_by(f64::total_cmp);
    let n = times.len();
    let avg = times.iter().sum::<f64>() / n as f64;
    let late = times.iter().filter(|&&ms| ms > 1000. / 60.).count();
    eprintln!(
        "speed67 {section} n={n} mean_ms={avg:.3} p50_ms={:.3} p95_ms={:.3} max_ms={:.3} over_budget={late} fps={:.2}",
        times[n / 2],
        times[(95 * n).div_ceil(100) - 1],
        times[n - 1],
        1000. / avg
    );
}

#[test]
#[ignore = "CPU animation export benchmark. Use --ignored --nocapture"]
fn night_run_60fps() {
    let option = |key: &str, fallback: &str| {
        std::env::var(format!("SUE_SPEED67_{key}")).unwrap_or_else(|_| fallback.to_owned())
    };
    let mode = option("MODE", "check");
    let effect = option("FX", "screen");
    let height: u32 = option("HEIGHT", if mode == "check" { "54" } else { "180" })
        .parse()
        .unwrap();
    let count: u32 = option("FRAMES", "60").parse().unwrap();
    let png = option("PNG", "0") == "1";
    assert!(matches!(mode.as_str(), "check" | "retained" | "fresh"));
    assert!(matches!(effect.as_str(), "normal" | "screen" | "shadow"));
    assert!(matches!(height, 54 | 180 | 720 | 1080) && (60..=180).contains(&count));
    let width = height / 9 * 16;
    let size = [width, height];
    let ms = |start: Instant| start.elapsed().as_secs_f64() * 1000.;
    let start = Instant::now();
    let shot = scene(size, count, &effect);
    let frames = &shot.frames;
    let setup = ms(start);
    let source_bytes: usize = doc::layers(&frames.arena, frames.picture)
        .iter()
        .filter_map(|l| doc::raster(&frames.arena, l.id)?.bytes().map(<[u8]>::len))
        .sum();
    let workers = composite::workers();
    eprintln!(
        "speed67 mode={mode} {width}x{height} n={count} fx={effect} png={png} worker_limit={workers} source_rgba_bytes={source_bytes} setup_ms={setup:.3}"
    );
    let start = Instant::now();
    let mut retained = (mode != "fresh").then(|| frames.renderer(None, true));
    let init_ms = ms(start);
    let mut times = Vec::with_capacity(frames.len());
    let mut hashes = Vec::with_capacity(frames.len());
    let (mut view_ms, mut render_ms, mut png_ms, mut digest_ms) = (0., 0., 0., 0.);
    let mut encoded = 0;
    let mut labels = String::new();
    for (i, &expected) in shot.exposure.iter().enumerate() {
        let t = Instant::now();
        let view = frames.view(i).unwrap();
        let prep = ms(t);
        let t = Instant::now();
        let tile = if let Some(render) = &mut retained {
            render(&view)
        } else {
            composite::flatten_view(&frames.arena, frames.picture, EXPORT, Some(&view))
        }
        .unwrap();
        let draw = ms(t);
        times.push(prep + draw);
        view_ms += prep;
        render_ms += draw;
        if png {
            let t = Instant::now();
            encoded += sue_io::encode_as(&tile, "png", 90, 7).unwrap().len();
            png_ms += ms(t);
        }
        let bytes = tile.bytes().unwrap();
        assert_eq!(bytes.len(), (width * height * 4) as usize);
        let t = Instant::now();
        let hash = digest(bytes);
        digest_ms += ms(t);
        assert_ne!(hashes.last(), Some(&hash), "background froze at {i}");
        hashes.push(hash);
        assert_eq!(view.cameras.len(), 1);
        assert_eq!(!view.fx.is_empty(), effect == "shadow");
        for (j, cel) in shot.cels.iter().enumerate() {
            assert_eq!(
                !view.hidden.contains(cel),
                expected == Some(j),
                "frame {i} cel {j}"
            );
        }
        let center = bytes.as_chunks::<4>().0[((height / 2) * width + width / 2) as usize];
        assert_eq!(
            SCARVES.iter().position(|&p| p == center),
            expected,
            "frame {i} center {center:?}"
        );
        labels.push(expected.map_or('.', |j| (b'A' + j as u8) as char));
    }
    let wall = ms(start);
    let raw = u64::from(count) * u64::from(width * height * 4);
    eprintln!(
        "speed67 wall_ms={wall:.3} init_ms={init_ms:.3} view_ms={view_ms:.3} render_ms={render_ms:.3} digest_ms={digest_ms:.3} png_ms={png_ms:.3} output_rgba_bytes={raw} png_bytes={encoded}"
    );
    let cuts = (shot.third, times.len() - shot.third);
    summary("all", &times);
    summary("entry_12", &times[..cuts.0]);
    summary("action_60", &times[cuts.0..cuts.1]);
    summary("exit_12", &times[cuts.1..]);
    eprintln!("speed67 cels={labels}");
    for (i, chunk) in hashes.chunks(10).enumerate() {
        eprintln!("speed67 rgba {:03} {chunk:016x?}", i * 10);
    }
    drop(retained);
    if mode == "check" {
        verify_movie(frames, size, &hashes);
    }
}
