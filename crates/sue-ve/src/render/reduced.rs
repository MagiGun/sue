//! Compare video picture sources to the previous full-frame path.

use super::{picture, rgba_of};
use sue_core::{Arena, EntityId, PixelFormat, RasterTile2D, ReversibleTransaction, SueFile, Time};
use sue_picture::{
    anim, composite, doc,
    three::{View3D, world},
};

fn page([width, height]: [u32; 2]) -> (Arena, EntityId, EntityId) {
    let mut arena = Arena::new();
    let (mut make, picture) = doc::create(&doc::NewPicture {
        width,
        height,
        paper: None,
        ..Default::default()
    })
    .unwrap();
    make.apply(&mut arena).unwrap();
    let layer = doc::layers(&arena, picture)[0].id;
    (arena, picture, layer)
}

fn reference(arena: &Arena, id: EntityId, frame: u32, max: u32) -> (Vec<u8>, [u32; 2]) {
    let view = anim::frame_view(arena, id, frame, None, None);
    let tile = composite::flatten_view(
        arena,
        id,
        composite::RenderOptions::default(),
        view.as_ref(),
    )
    .unwrap();
    let rgba = rgba_of(&tile).unwrap();
    let (width, height) = (tile.width(), tile.height());
    if width.max(height) <= max {
        return (rgba, [width, height]);
    }
    let step = width.max(height).div_ceil(max.max(1));
    let (w, h) = (width.div_ceil(step), height.div_ceil(step));
    let mut small = vec![0; (w * h * 4) as usize];
    for y in 0..h {
        for x in 0..w {
            let mut sum = [0_u32; 4];
            let mut count = 0;
            for sy in y * step..((y + 1) * step).min(height) {
                for sx in x * step..((x + 1) * step).min(width) {
                    let at = ((sy * width + sx) * 4) as usize;
                    for channel in 0..4 {
                        sum[channel] += u32::from(rgba[at + channel]);
                    }
                    count += 1;
                }
            }
            let at = ((y * w + x) * 4) as usize;
            for channel in 0..4 {
                small[at + channel] = (sum[channel] / count) as u8;
            }
        }
    }
    (small, [w, h])
}

fn check(arena: &Arena, id: EntityId, frame: u32, max: u32) {
    let time = anim::timeline(arena, id).map_or(Time::ZERO, |sequence| {
        Time::from_frames(i64::from(frame), sequence.rate)
    });
    let got = picture(arena, id, time, max).unwrap();
    let (expected, size) = reference(arena, id, frame, max);
    assert_eq!(got.index, i64::from(frame));
    assert_eq!([got.width, got.height], size);
    assert!(got.rgba() == expected, "Frame {frame}, max {max}");
}

#[test]
fn sparse_tiles_and_hidden_rgb_round_trip_at_odd_sizes() {
    let (mut arena, id, layer) = page([517, 261]);
    let pixels = doc::raster_mut(&mut arena, layer)
        .unwrap()
        .bytes_mut()
        .unwrap()
        .as_chunks_mut::<4>()
        .0;
    pixels[..9].fill([221, 137, 5, 0]);
    for y in 251..261 {
        for x in 254..264 {
            pixels[y * 517 + x] = [37, x as u8, y as u8, ((y * 17 + x) * 3) as u8];
        }
    }
    *pixels.last_mut().unwrap() = [255, 0, 0, 255];
    let mut file = SueFile::new();
    file.set_arena(&arena);
    assert!(file.pixel_store().unwrap().is_some());
    let unpacked = SueFile::from_bytes(&file.to_bytes())
        .unwrap()
        .arena(&sue_model::registry())
        .unwrap();
    for source in [&arena, &unpacked] {
        for max in [0, 49, 257, 517] {
            check(source, id, 0, max);
        }
    }
}

#[test]
fn offset_top_rows_masks_and_non_byte_sources_match_flatten() {
    use sue_core::txn::ReplaceComponent;
    let (mut arena, id, base) = page([29, 19]);
    let (mut make, top) =
        doc::add_raster_layer(&arena, id, Some(base), "Card".into(), None).unwrap();
    make.apply(&mut arena).unwrap();
    doc::raster_mut(&mut arena, base)
        .unwrap()
        .bytes_mut()
        .unwrap()
        .fill(128);
    let bytes = (0..37 * 23)
        .flat_map(|i| [i as u8, 180, 108, 255])
        .collect();
    let tile = RasterTile2D::from_bytes(37, 23, PixelFormat::Rgba8, bytes).unwrap();
    ReplaceComponent::new(top, tile, "Card")
        .apply(&mut arena)
        .unwrap();
    doc::set(top, sue_model::picture::X, -3_i64)
        .apply(&mut arena)
        .unwrap();
    check(&arena, id, 0, 7);
    doc::raster_mut(&mut arena, top)
        .unwrap()
        .bytes_mut()
        .unwrap()[7 * 4 + 3] = 0;
    check(&arena, id, 0, 7);
    doc::set(top, sue_model::picture::Y, 3_i64)
        .apply(&mut arena)
        .unwrap();
    doc::new_mask(
        &arena,
        top,
        |x, _| if x.rem_euclid(3) == 0 { 0. } else { 0.57 },
    )
    .unwrap()
    .0
    .apply(&mut arena)
    .unwrap();
    check(&arena, id, 0, 11);
    let gray = RasterTile2D::from_bytes(29, 19, PixelFormat::Gray8, vec![146; 29 * 19]).unwrap();
    ReplaceComponent::new(base, gray, "Gray")
        .apply(&mut arena)
        .unwrap();
    check(&arena, id, 0, 5);
    let values = (0..29 * 19)
        .flat_map(|i| [1.5, -0.5, i as f32 / 600., 0.35])
        .collect();
    let float = RasterTile2D::from_f32(29, 19, values).unwrap();
    ReplaceComponent::new(base, float, "Float")
        .apply(&mut arena)
        .unwrap();
    check(&arena, id, 0, 8);
}

fn shot(size: [u32; 2]) -> (Arena, EntityId) {
    let (mut arena, id, first) = page(size);
    let (mut make, camera) = world::create(&arena, id, Some(first)).unwrap();
    make.apply(&mut arena).unwrap();
    world::attach(&arena, id, camera, first)
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    let (mut wrap, folder, _) = world::cels::convert(&arena, id, camera, first).unwrap();
    wrap.apply(&mut arena).unwrap();
    let (mut add, second, _) = world::cels::new_cel(&arena, id, camera, folder, 4).unwrap();
    add.apply(&mut arena).unwrap();
    for (layer, red) in [(first, 231), (second, 17)] {
        let bytes = doc::raster_mut(&mut arena, layer)
            .unwrap()
            .bytes_mut()
            .unwrap();
        for (i, pixel) in bytes.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            *pixel = [
                red,
                i as u8,
                (i >> 8) as u8,
                if i % 17 < 2 { 72 } else { 255 },
            ];
        }
    }
    let rate = anim::timeline(&arena, id).unwrap().rate;
    for (frame, yaw) in [(0, 0.), (8, -18.)] {
        let view = View3D {
            yaw,
            ..world::home()
        };
        anim::motion::key_camera(
            &arena,
            camera,
            Time::from_frames(frame, rate),
            &view,
            anim::motion::Ease::Linear,
        )
        .apply(&mut arena)
        .unwrap();
    }
    (arena, id)
}

#[test]
fn a_moving_camera_sees_both_world_cels_at_video_and_thumbnail_sizes() {
    let (arena, id) = shot([103, 71]);
    let rate = anim::timeline(&arena, id).unwrap().rate;
    let center_red = |frame| {
        let tile = picture(&arena, id, Time::from_frames(frame, rate), 30).unwrap();
        let center = (tile.height / 2 * tile.width + tile.width / 2) as usize;
        tile.rgba()[center * 4]
    };
    assert!(center_red(3) > center_red(4));
    for frame in [0, 3, 4, 8] {
        for max in [1, 30, 128] {
            check(&arena, id, frame, max);
        }
    }
}

#[test]
#[ignore = "compares full-frame and streaming picture reduction at 1080p"]
fn measure_picture_reduction() {
    use std::hint::black_box;
    use sue_platform::time::Instant;
    let size = [1920, 1080];
    let (mut flat, layer_id, raster) = page(size);
    doc::raster_mut(&mut flat, raster)
        .unwrap()
        .bytes_mut()
        .unwrap()
        .fill(91);
    let (arena, id) = shot(size);
    for (name, src, source, frame) in [("flat", &flat, layer_id, 0), ("world", &arena, id, 6)] {
        let time = anim::timeline(src, source).map_or(Time::ZERO, |seq| {
            Time::from_frames(i64::from(frame), seq.rate)
        });
        for max in [320, 960, 1920] {
            check(src, source, frame, max);
            let mut elapsed = [0.; 2];
            for variant in [0, 1, 1, 0, 1, 0, 0, 1] {
                let start = Instant::now();
                let bytes = if variant == 0 {
                    reference(src, source, frame, max).0
                } else {
                    picture(src, source, time, max).unwrap().rgba().to_vec()
                };
                elapsed[variant] += start.elapsed().as_secs_f64() * 250.;
                black_box(bytes);
            }
            eprintln!(
                "{name} max {max}, reference {:.3} ms, streaming {:.3} ms",
                elapsed[0], elapsed[1]
            );
        }
    }
}
