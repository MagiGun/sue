use super::*;
use crate::composite::gpu_tests;
use crate::{doc, three};
use sue_core::{Color, Entity, ReversibleTransaction};

#[test]
fn exact_strips_for_every_width_and_alpha_including_odd_right_edges() {
    let mut raw = [0; STRIP];
    let mut packed = [0; STRIP];
    let mut copy = [0; STRIP];
    for kind in 0..4 {
        for (i, rgba) in raw.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let n = match kind {
                0 => 255,           // an entire solid strip
                1 => (i / 8) as u8, // maximum run count
                2 => i as u8,       // incompressible
                _ if i % 113 < 67 => (i / 113) as u8,
                _ => i as u8,
            };
            *rgba = [n, n ^ 0x4f, 99, n.rotate_left(2)];
        }
        for len in (4..=STRIP).step_by(4) {
            let encoded = packing::pack(&raw[..len], &mut packed);
            assert!(encoded.len() <= len);
            if kind == 2 {
                assert!(std::ptr::eq(encoded, &raw[..len]));
            } else if kind == 0 && len == STRIP {
                assert_eq!(encoded.len(), 7);
            }
            assert_eq!(packing::unpack(encoded, len, &mut copy), &raw[..len]);
        }
    }
}

#[test]
fn a_late_change_keeps_the_shared_prefix_and_only_charges_the_new_bytes() {
    let row = STRIP + 44;
    let mut pixels = vec![247; row * 5];
    let mut initial = usize::MAX;
    let first = strips(&pixels, row, 1, None, &mut initial).unwrap();
    let same = strips(&pixels, row, 1, Some(&first), &mut 0).unwrap();
    assert!(Arc::ptr_eq(&first, &same));
    *pixels.last_mut().unwrap() = 170;
    let mut left = usize::MAX;
    let next = strips(&pixels, row, 1, Some(&same), &mut left).unwrap();
    let cost = usize::MAX - left;
    assert!(strips(&pixels, row, 1, Some(&same), &mut (cost - 1)).is_none());
    let mut exact = cost;
    assert!(strips(&pixels, row, 1, Some(&same), &mut exact).is_some());
    assert_eq!(exact, 0);
    let last = first.len() - 1;
    for (a, b) in first[..last].iter().zip(&next[..last]) {
        assert!(Arc::ptr_eq(&a.bytes, &b.bytes));
    }
    assert!(!Arc::ptr_eq(&first[last].bytes, &next[last].bytes));
    assert_eq!(
        cost,
        size_of::<Vec<Strip>>()
            + 3 * OVERHEAD
            + size_of_val(next.as_slice())
            + next[last].bytes.len()
    );
}

// A panning skyline, two alternating drawings held for five ticks each
// and an independently moving actor. World adds a slowly turning set.
struct Shot {
    arena: Arena,
    page: EntityId,
    sky: EntityId,
    poses: [EntityId; 2],
    camera: Option<EntityId>,
}

impl Shot {
    fn new([width, height]: [u32; 2], world: bool) -> Self {
        let (mut arena, page, _) =
            gpu_tests::picture(width, height, Some(Color::srgb8(65, 104, 183)));
        let layer = |arena: &mut Arena, name: &str, pixel: &dyn Fn(u32, u32) -> [u8; 4]| {
            let (mut add, id) =
                doc::add_raster_layer(arena, page, None, name.into(), None).unwrap();
            add.apply(arena).unwrap();
            let bytes = doc::raster_mut(arena, id).unwrap().bytes_mut().unwrap();
            for (y, row) in bytes.chunks_exact_mut(width as usize * 4).enumerate() {
                for (x, rgba) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                    *rgba = pixel(x as u32, y as u32);
                }
            }
            id
        };
        let sky = layer(&mut arena, "Skyline", &|x, y| {
            let line = (y * 128 / height) as u8;
            let block = x / 93;
            if y * 10 < height * (3 + block * 7 % 5) {
                [65 + line, 104 + line, 210, 255]
            } else if x % 31 < 9 && y % 40 < 16 {
                [255, 197, 113, 255]
            } else {
                [28, 49, 70 + (block * 17 % 65) as u8, 255]
            }
        });
        let camera = world.then(|| {
            let (mut add, id) = three::world::create(&arena, page, None).unwrap();
            add.apply(&mut arena).unwrap();
            let model = Entity::empty("Set", sue_model::class::MODEL).with_ext(three::shape(0));
            let (mut add, prop) = three::new_layer(&arena, page, None, "Set", model).unwrap();
            add.apply(&mut arena).unwrap();
            three::world::attach(&arena, page, id, prop)
                .unwrap()
                .apply(&mut arena)
                .unwrap();
            id
        });
        let poses = [0, 1].map(|pose| {
            layer(&mut arena, "Actor", &|x, y| {
                let dx = (x as i32 - (width / 3) as i32).abs();
                let dy = y as i32 - (height / 2) as i32;
                let edge = (height as i32 / 7 - (dy + pose * 4).abs() / 2) - dx;
                if edge < 0 {
                    [0; 4]
                } else if edge < 3 {
                    [16, 18, 44, 255]
                } else if dy < 10 {
                    [242, 170, 144, 255]
                } else {
                    [125, 27, 65, 255]
                }
            })
        });
        Self {
            arena,
            page,
            sky,
            poses,
            camera,
        }
    }

    fn view(&self, frame: usize) -> FrameView {
        let pose = (frame / 5) % 2;
        let mut view = FrameView::default().hiding([self.poses[1 - pose]]);
        view.moves
            .push((self.sky, [1., 0., 0., 1., frame as f32 * 1.5, 0.]));
        view.moves.push((
            self.poses[pose],
            [1., 0., 0., 1., -(frame as f32) * 2.25, 0.],
        ));
        if let Some(camera) = self.camera {
            let mut lens = three::View3D::of(self.arena.get_by_id(camera).unwrap());
            lens.yaw += frame as f32 * 0.2;
            lens.fast = false;
            lens.shrink = 1;
            view.views_3d.push((camera, lens));
        }
        view
    }
}

#[test]
fn mixed_screens_seek_and_loop_without_any_preceding_frame() {
    let shot = Shot::new([1059, 69], false);
    let mut source = Compositor::new(shot.page);
    let mut frames = Vec::new();
    for tick in 0..12 {
        source.set_view(Some(shot.view(tick)));
        source.sync(&shot.arena);
        let (frame, cost) = source.prepare_frame(frames.last(), usize::MAX).unwrap();
        assert!(source.prepare_frame(frames.last(), cost - 1).is_none());
        frames.push(frame);
    }
    let mut screen = Compositor::new(shot.page);
    for tick in [11, 5, 6, 4, 4, 0, 11, 0] {
        let view = shot.view(tick);
        let mut reference = Compositor::new(shot.page);
        reference.set_view(Some(view.clone()));
        reference.sync(&shot.arena);
        screen.set_view(Some(view));
        assert!(screen.show_prepared(&shot.arena, &frames[tick]));
        assert!(screen.display().0 == reference.display().0, "tick {tick}");
    }
}

// Account for the previous uncompressed algorithm on exactly the same
// frames. Borrow the prior display so the benchmark never needs a second
// playback buffer. Each tick of this shot has a fresh view.
fn raw_cost(frame: &PreparedFrame, pixels: &[u8], previous: &[u8]) -> usize {
    let state = &frame.state;
    let mut cost = size_of::<PreparedFrame>()
        + size_of::<State>()
        + 4 * OVERHEAD
        + size_of_val(state.seen.as_slice())
        + size_of_val(state.linked.as_slice())
        + size_of_val(state.hashes())
        + view_bytes(state.view.as_ref().unwrap());
    if previous == pixels {
        return cost;
    }
    let row = frame.size[0] as usize * 4;
    let across = row.div_ceil(STRIP);
    cost += size_of::<Vec<Strip>>() + 2 * OVERHEAD + size_of_val(frame.strips.as_slice());
    let mut old = previous.chunks_exact(row).flat_map(|row| row.chunks(STRIP));
    let mut pieces = Vec::with_capacity(frame.strips.len());
    for bytes in pixels.chunks_exact(row).flat_map(|row| row.chunks(STRIP)) {
        let same = old.next() == Some(bytes)
            || [1, across, 16 * across]
                .into_iter()
                .filter_map(|back| pieces.len().checked_sub(back))
                .any(|index| pieces[index] == bytes);
        if !same {
            cost += bytes.len() + OVERHEAD;
        }
        pieces.push(bytes);
    }
    cost
}

#[test]
#[ignore = "manual full-resolution 12-on-60 playback, optionally select cases with SUE_BENCH"]
fn prepared_playback_speed() {
    use std::time::Duration;
    use sue_core::clock::Instant;

    const MIB: usize = 1 << 20;
    for [w, h] in [[1280, 720], [1920, 1080]] {
        for world in [false, true] {
            let name = format!("{}{}x{h}", if world { "world" } else { "paint" }, w);
            if std::env::var("SUE_BENCH")
                .is_ok_and(|list| !list.split(',').any(|item| item == name))
            {
                continue;
            }
            let shot = Shot::new([w, h], world);
            let mut source = Compositor::new(shot.page);
            source.set_tile_memory(0);
            let mut screen = Compositor::new(shot.page);
            let mut previous = None;
            let mut totals = [0usize; 2];
            let mut fits = [0usize; 2];
            let mut render = Duration::ZERO;
            let mut pack = Duration::ZERO;
            let mut show = Duration::ZERO;
            for tick in 0..60 {
                let view = shot.view(tick);
                let start = Instant::now();
                source.set_view(Some(view.clone()));
                loop {
                    source.sync_within(&shot.arena, [0, 0, w, h], 1, Duration::from_millis(9));
                    if !source.settling() {
                        break;
                    }
                }
                render += start.elapsed();
                let start = Instant::now();
                let (frame, cost) = source.prepare_frame(previous.as_ref(), usize::MAX).unwrap();
                pack += start.elapsed();
                let raw = raw_cost(&frame, source.display().0, screen.display().0);
                for (i, bytes) in [raw, cost].into_iter().enumerate() {
                    totals[i] += bytes;
                    if totals[i] <= 80 * MIB {
                        fits[i] += 1;
                    }
                }
                screen.set_view(Some(view));
                let start = Instant::now();
                assert!(screen.show_prepared(&shot.arena, &frame));
                show += start.elapsed();
                assert!(
                    source.display().0 == screen.display().0,
                    "{name}, tick {tick}"
                );
                previous = Some(frame);
            }
            let ms = |d: Duration| d.as_secs_f64() * 1000. / 60.;
            eprintln!(
                "{name} 60 ticks, raw {:.2} MiB ({} fit), packed {:.2} MiB ({} fit); render {:.3}, pack {:.3}, show {:.3} ms/frame",
                totals[0] as f64 / MIB as f64,
                fits[0],
                totals[1] as f64 / MIB as f64,
                fits[1],
                ms(render),
                ms(pack),
                ms(show),
            );
            assert!(totals[1] < totals[0]);
        }
    }
}

#[test]
fn packed_gradients_and_color_cuts_round_trip_without_drift() {
    let mut seed = 137u32;
    let mut bytes = [0; STRIP];
    let mut direct = [0; STRIP];
    let mut decoded = [0; STRIP];
    for n in 1..=STRIP / 4 {
        let raw = &mut bytes[..n * 4];
        let mut rgb = [0u8; 3];
        for (i, px) in raw.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            let v = seed.to_le_bytes();
            match i % 97 {
                0 => rgb = [v[0], v[1], v[2]],
                1..=68 => {}
                69..=80 => {
                    for j in 0..3 {
                        rgb[j] = rgb[j].wrapping_add(v[j] % 5).wrapping_sub(2);
                    }
                }
                _ => {
                    for j in 0..3 {
                        rgb[j] = rgb[j]
                            .wrapping_add(v[3] % 64)
                            .wrapping_add(v[j] % 16)
                            .wrapping_sub(40);
                    }
                }
            }
            px.copy_from_slice(&[rgb[0], rgb[1], rgb[2], 255]);
        }
        let encoded = packing::pack(raw, &mut direct);
        assert!(encoded.len() <= raw.len());
        assert_eq!(packing::unpack(encoded, raw.len(), &mut decoded), raw);
        raw[(n / 2) * 4 + 3] = 254;
        assert!(rgb::encode(raw, &mut direct).is_none());
        let alpha = packing::pack(raw, &mut direct);
        assert_eq!(packing::unpack(alpha, raw.len(), &mut decoded), raw);
    }
}

#[test]
fn a_tinted_drawing_can_jump_in_either_direction_after_dropping_its_first_frame() {
    let mut pixels = [0u8; STRIP];
    let mut scratch = [0; STRIP];
    let mut base = [0; STRIP];
    for (i, px) in pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let t = i as u8;
        px.copy_from_slice(&[t, t.wrapping_mul(37), t.rotate_left(2), 255]);
    }
    let mut prior = None;
    let mut samples = Vec::new();
    for i in 0..25 {
        let mut budget = usize::MAX;
        let frame = strips(&pixels, STRIP, 1, prior.as_ref(), &mut budget).unwrap();
        if i != 0 {
            assert!(frame[0].anchor.is_some());
            let held = strips(&pixels, STRIP, 1, Some(&frame), &mut 0).unwrap();
            assert!(Arc::ptr_eq(&held, &frame));
            samples.push((frame.clone(), pixels));
        }
        prior = Some(frame);
        for p in pixels.as_chunks_mut::<4>().0 {
            p[0] = p[0].wrapping_add(3);
            p[2] = p[2].wrapping_sub(1);
        }
    }
    for (item, expected) in samples.iter().rev().chain(samples.iter()) {
        assert_eq!(item[0].unpack(STRIP, &mut scratch, &mut base), expected);
    }
    pixels[STRIP - 1] = 254;
    let mut available = usize::MAX;
    let alpha = strips(&pixels, STRIP, 1, prior.as_ref(), &mut available).unwrap();
    assert!(alpha[0].anchor.is_none());
    assert_eq!(alpha[0].unpack(STRIP, &mut scratch, &mut base), &pixels);
}
