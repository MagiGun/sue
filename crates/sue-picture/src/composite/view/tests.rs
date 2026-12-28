//! Straight export pixels against the original, unpruned CPU stack.

use super::{FrameView, RenderOptions, Skin, gather_view, pixel, prepare, render_view, rows};
use crate::camera::Camera;
use crate::composite::gpu_tests::{noise, picture as scene, set};
use crate::composite::rows::{pick_rows, picks_plain, visible_picks};
use crate::doc;
use sue_core::{Arena, Color, EntityId};
use sue_model::{BlendMode, picture};

/// Keep the independent per-pixel loop, including its byte rounding and
/// row partitioning. Do not use flatten_view here, it shares render_layers.
fn reference(
    arena: &Arena,
    page: EntityId,
    rect: [u32; 4],
    options: RenderOptions,
    view: &FrameView,
) -> Vec<u8> {
    let mut layers = gather_view(arena, page, options, Some(view));
    prepare(&mut layers, rect);
    let [x0, y0, x1, y1] = rect;
    let stride = (x1 - x0) as usize * 4;
    let mut bytes = vec![0; stride * (y1 - y0) as usize];
    let count = bytes.len() / 4;
    rows(&mut bytes, stride, y0, count, |y, row| {
        for (x, slot) in (x0..x1).zip(row.as_chunks_mut::<4>().0) {
            *slot = pixel(&layers, x, y).map(|v| (v.clamp(0., 1.) * 255.).round() as u8);
        }
    });
    bytes
}

fn exact(
    arena: &Arena,
    page: EntityId,
    rect: [u32; 4],
    options: RenderOptions,
    view: &FrameView,
) -> Vec<u8> {
    let want = reference(arena, page, rect, options, view);
    let got = render_view(arena, page, rect, options, Some(view));
    assert_eq!(want.len(), got.len());
    if let Some(i) = got.iter().zip(&want).position(|(a, b)| a != b) {
        panic!("byte {i} in {rect:?} was {}, expected {}", got[i], want[i]);
    }
    got
}

#[test]
fn hidden_base_suppresses_its_clips_even_across_a_correction() {
    let (mut arena, page, mut h) = scene(37, 21, None);
    let back = noise(&mut arena, &mut h, page, 1, |x, _| x > 6);
    let base = noise(&mut arena, &mut h, page, 2, |_, _| true);
    let (edit, invert) = doc::new_correction(&arena, page, Some(base), "Invert", "invert");
    h.apply(&mut arena, edit).unwrap();
    let clip = noise(&mut arena, &mut h, page, 3, |_, _| true);
    set(&mut arena, &mut h, clip, picture::CLIP, true);
    let options = RenderOptions::default();
    let mut view = FrameView::default().hiding([base]);
    let layers = gather_view(&arena, page, options, Some(&view));
    let kept = visible_picks(&layers);
    let ids: Vec<_> = kept.iter().map(|pick| layers[pick.index].id).collect();
    assert_eq!(ids, [Some(back), Some(invert)]);
    let rect = [0, 0, 37, 21];
    let hidden = exact(&arena, page, rect, options, &view);
    assert_eq!(&hidden[..4], &[0; 4]);
    view.onion.push(Skin {
        cel: base,
        color: [0., 1., 1.],
        tint: 0.45,
        opacity: 0.6,
        place: None,
        force: false,
    });
    assert!(hidden != exact(&arena, page, rect, options, &view));
}

#[test]
fn clipped_masked_rows_match_every_blend_mode_and_keep_straight_alpha() {
    let (mut arena, page, mut h) = scene(139, 23, Some(Color::srgb8(31, 44, 85)));
    let base = noise(&mut arena, &mut h, page, 4, |x, y| x > 64 && y > 2);
    let light = noise(&mut arena, &mut h, page, 5, |x, y| (x + y) % 3 != 1);
    set(&mut arena, &mut h, light, picture::CLIP, true);
    set(&mut arena, &mut h, light, picture::X, -6_i64);
    set(&mut arena, &mut h, light, picture::Y, 3_i64);
    let (mask, _) = doc::new_mask(&arena, light, |x, y| ((x + y) % 8) as f32 / 7.).unwrap();
    h.apply(&mut arena, mask).unwrap();
    let rect = [3, 1, 137, 21];
    let mut view = FrameView {
        opacities: vec![(base, 0.8), (light, 0.61)],
        ..Default::default()
    };
    let options = RenderOptions {
        paper: false,
        drafts: false,
    };
    let layers = gather_view(&arena, page, options, Some(&view));
    assert!(picks_plain(&layers, &visible_picks(&layers)));
    for mode in BlendMode::ALL {
        view.blend_preview = Some((light, mode));
        let pixels = exact(&arena, page, rect, options, &view);
        assert_eq!(&pixels[..4], &[0; 4]);
        assert!(
            pixels
                .as_chunks::<4>()
                .0
                .iter()
                .any(|p| p[3] > 0 && p[3] < 255)
        );
    }
    exact(&arena, page, rect, RenderOptions::default(), &view);
}

#[test]
fn a_far_offscreen_drawing_cannot_alias_the_first_pixels_of_a_row() {
    let (mut arena, page, mut h) = scene(8, 4, None);
    let ink = noise(&mut arena, &mut h, page, 4, |_, _| true);
    set(&mut arena, &mut h, ink, picture::X, -(1_i64 << 62));
    let bytes = exact(
        &arena,
        page,
        [0, 0, 8, 4],
        RenderOptions::default(),
        &FrameView::default(),
    );
    assert!(bytes.iter().all(|&v| v == 0));
}

#[test]
fn nested_masks_rotation_camera_and_lighting_survive_seeks() {
    let size = [87, 71];
    let (mut arena, page, mut h) = scene(size[0], size[1], None);
    let sky = noise(&mut arena, &mut h, page, 6, |x, y| x + y > 17);
    let ink = noise(&mut arena, &mut h, page, 7, |x, y| x > 20 && y < 51);
    set(&mut arena, &mut h, ink, crate::effects::BORDER, true);
    set(&mut arena, &mut h, ink, picture::BLEND, "multiply");
    let (edit, inside) = doc::new_folder(&arena, page, Some(ink), true);
    h.apply(&mut arena, edit).unwrap();
    set(&mut arena, &mut h, inside, picture::BLEND, "normal");
    let (edit, outside) = doc::new_folder(&arena, page, Some(inside), true);
    h.apply(&mut arena, edit).unwrap();
    for layer in [ink, inside, outside] {
        let (mask, _) =
            doc::new_mask(&arena, layer, |x, y| ((x / 9 + y / 5) % 4) as f32 / 3.).unwrap();
        h.apply(&mut arena, mask).unwrap();
    }
    let options = RenderOptions::default();
    let rect = [0, 0, size[0], size[1]];
    let mut export = FrameView::export_renderer(&arena, page, options);
    let mut previous = None;
    for angle in [0., 0.33, -0.15, 0.] {
        let camera = Camera {
            center: [45.5, 34.75],
            angle,
            scale: 1.12,
        };
        let view = FrameView {
            cameras: vec![(outside, camera.map(size))],
            moves: vec![(sky, [1., 0., 0., 1., 4. * angle, -0.5])],
            opacities: vec![(inside, 0.7 + angle / 2.)],
            blend_preview: Some((
                inside,
                if angle < 0. {
                    BlendMode::Through
                } else {
                    BlendMode::Screen
                },
            )),
            ..Default::default()
        };
        let expected = exact(&arena, page, rect, options, &view);
        assert!(export(&view).unwrap().bytes().unwrap() == expected.as_slice());
        assert!(previous.as_ref() != Some(&expected));
        previous = Some(expected);
    }
}

#[test]
fn a_small_crop_of_a_long_hold_needs_only_the_exposed_rows() {
    let (mut arena, page, mut h) = scene(14, 13, None);
    let mut view = FrameView::default();
    for seed in 0..100 {
        let id = noise(&mut arena, &mut h, page, seed, |_, _| true);
        if seed != 42 {
            view.hidden.insert(id);
        }
    }
    let options = RenderOptions::default();
    let layers = gather_view(&arena, page, options, Some(&view));
    let kept = visible_picks(&layers);
    assert_eq!(kept.len(), 1);
    assert_eq!(pick_rows(&layers, &kept, 10).len(), 1);
    assert_eq!(exact(&arena, page, [3, 9, 5, 12], options, &view).len(), 24);
    assert!(render_view(&arena, page, [2, 4, 2, 12], options, Some(&view)).is_empty());
    view.hidden.insert(layers[kept[0].index].id.unwrap());
    assert_eq!(exact(&arena, page, [3, 9, 5, 12], options, &view), [0; 24]);
}

/// One second at 60 fps. Two sets of twelve drawings hold for five
/// frames each while a light changes every frame. Compare both a still
/// and a traveling backdrop. Time CPU compositing alone, without a codec.
#[test]
#[ignore = "manual CPU export benchmark, run in release with SUE_THREADS=1"]
fn straight_export_speed() {
    use sue_platform::time::Instant;

    let (mut arena, page, mut h) = scene(512, 288, None);
    let back = noise(&mut arena, &mut h, page, 1, |_, _| true);
    let cels: Vec<_> = (0..24)
        .map(|i| {
            noise(&mut arena, &mut h, page, i + 2, |x, y| {
                x.abs_diff(192 + 9 * (i % 12)) < 76 && y > 32
            })
        })
        .collect();
    let light = noise(&mut arena, &mut h, page, 29, |x, y| x + y > 310);
    set(
        &mut arena,
        &mut h,
        light,
        picture::BLEND,
        BlendMode::AddGlow.name(),
    );
    let options = RenderOptions::default();
    for pan in [false, true] {
        let mut elapsed = [0.; 2];
        for frame in 0..60 {
            let mut view = FrameView::default().hiding(
                cels.iter()
                    .enumerate()
                    .filter_map(|(i, &id)| (i % 12 != frame / 5).then_some(id)),
            );
            view.opacities.push((light, 0.2 + frame as f32 / 100.));
            if pan {
                view.moves
                    .push((back, [1., 0., 0., 1., frame as f32 * 0.75, -0.5]));
            }
            let mut images = [Vec::new(), Vec::new()];
            // Alternate order to distribute warm and cold reads.
            for path in [frame % 2, 1 - frame % 2] {
                let start = Instant::now();
                images[path] = if path == 0 {
                    reference(&arena, page, [0, 0, 512, 288], options, &view)
                } else {
                    render_view(&arena, page, [0, 0, 512, 288], options, Some(&view))
                };
                elapsed[path] += start.elapsed().as_secs_f64() * 1000.;
            }
            assert!(images[0] == images[1], "frame {frame}, pan {pan}");
        }
        eprintln!(
            "512x288 pan={pan} mean ms/frame, reference {:.3}, selected rows {:.3}",
            elapsed[0] / 60.,
            elapsed[1] / 60.
        );
    }
}
