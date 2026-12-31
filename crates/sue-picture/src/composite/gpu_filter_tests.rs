//! A filter's preview drawn by the GPU against the filter's result kept
//! by the CPU: the picture composited with the preview on the GPU, and
//! the picture composited on the CPU after `Filter::apply` ran on the
//! layer; and the preview's own pixels against `Filter::apply`'s, with
//! and without a selection. Pixels are compared as they show (colors
//! times alpha), so the color of a pixel all but clear does not count.
//! Each test passes when this machine has no GPU.

use std::sync::Arc;

use sue_core::{Arena, EntityId, PixelFormat, RasterTile2D};
use sue_platform::CanvasGpu;

use super::gpu::{GpuCompositor, LayerFilter};
use super::gpu_tests::{noise, picture, with_quick_canvas};
use super::{RenderOptions, render_view};
use crate::doc;
use crate::filters::Filter;

/// How the preview differs from the kept result: the mean and largest
/// difference of a channel as it shows (a color's difference times the
/// larger alpha, of 255, rounded up; alpha's as it is), and the share of
/// pixels off by more than 1.
#[derive(Debug)]
struct Found {
    mean: f64,
    worst: u8,
    over: f64,
}

fn found(a: &[u8], b: &[u8]) -> Found {
    let (mut sum, mut worst, mut over) = (0_u64, 0_u8, 0_usize);
    for (p, q) in a.chunks(4).zip(b.chunks(4)) {
        let alpha = u32::from(p[3].max(q[3]));
        let shows = |c: usize| (u32::from(p[c].abs_diff(q[c])) * alpha).div_ceil(255) as u8;
        let d = shows(0)
            .max(shows(1))
            .max(shows(2))
            .max(p[3].abs_diff(q[3]));
        sum += u64::from(d);
        worst = worst.max(d);
        if d > 1 {
            over += 1;
        }
    }
    let pixels = (a.len() / 4).max(1) as f64;
    Found {
        mean: sum as f64 / pixels,
        worst,
        over: over as f64 / pixels,
    }
}

/// The picture with `layer` filtered by `filter`, composited on the CPU.
fn kept(
    arena: &Arena,
    picture: EntityId,
    layer: EntityId,
    filter: Filter,
    size: [u32; 2],
) -> Vec<u8> {
    let mut arena = arena.clone();
    let raster = doc::raster_mut(&mut arena, layer).expect("a raster");
    let (w, h) = (raster.width(), raster.height());
    filter.apply(raster.bytes_mut().expect("bytes"), w, h, None, [0, 0]);
    render_view(
        &arena,
        picture,
        [0, 0, size[0], size[1]],
        RenderOptions::default(),
        None,
    )
}

/// The previews of `filters` against what they keep, each held to its
/// bound: (mean, worst, share over 1).
fn check(filters: &[(Filter, f64, u8, f64)]) {
    let size = [700, 500];
    let (mut arena, picture, mut history) = picture(size[0], size[1], None);
    // A layer of noise with a clear band, under a second one.
    let layer = noise(&mut arena, &mut history, picture, 7, |x, _| {
        !(300..340).contains(&x)
    });
    let _above = noise(&mut arena, &mut history, picture, 9, |x, y| {
        x < 120 && y < 90
    });
    let mut compositor = GpuCompositor::new(11);
    with_quick_canvas(|canvas| {
        let mut render = |compositor: &mut GpuCompositor| {
            compositor
                .render(canvas, &arena, picture, RenderOptions::default(), None)
                .expect("the GPU draws it");
            canvas.read(11, [0, 0, size[0], size[1]]).expect("read")
        };
        let plain = render(&mut compositor);
        for &(filter, mean, worst, over) in filters {
            assert!(GpuCompositor::previews_filter(&filter), "{filter:?}");
            compositor.set_filter_preview(Some(LayerFilter::new(layer, filter)));
            let mut shown = render(&mut compositor);
            for _ in 0..2000 {
                if compositor.filter_preview_shown() {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
                compositor.invalidate();
                shown = render(&mut compositor);
            }
            assert!(compositor.filter_preview_shown(), "{filter:?} shown");
            let want = kept(&arena, picture, layer, filter, size);
            let got = found(&shown, &want);
            println!("{filter:?}: {got:?}");
            assert!(
                got.mean <= mean && got.worst <= worst && got.over <= over,
                "{filter:?}: {got:?}"
            );
        }
        compositor.set_filter_preview(None);
        let again = render(&mut compositor);
        assert!(!compositor.filter_preview_shown());
        assert!(again == plain, "the layer shows itself again");
        compositor.release(canvas);
        assert_eq!(canvas.pages_used(sue_platform::PageKind::Color), 0);
    });
}

#[test]
fn tonal_corrections_previewed_on_the_gpu_are_what_they_keep() {
    check(&[
        (
            Filter::HueSaturation {
                hue: 35.0,
                saturation: 0.4,
                luminosity: -0.2,
            },
            0.05,
            1,
            0.0,
        ),
        (
            Filter::BrightnessContrast {
                brightness: 0.15,
                contrast: 0.3,
            },
            0.05,
            1,
            0.0,
        ),
        (
            Filter::Levels {
                black: 0.1,
                white: 0.85,
                gamma: 1.4,
                out_black: 0.05,
                out_white: 0.95,
            },
            0.05,
            1,
            0.0,
        ),
        (Filter::Invert, 0.05, 1, 0.0),
        (Filter::Posterize { levels: 5 }, 0.05, 1, 0.0),
    ]);
}

/// The blurs sum their floats in another order than the CPU's running
/// sums: a byte apart now and then where a value lies right on a half.
/// Sharpening multiplies such a byte by its amount, and Unsharp Mask's
/// threshold may tip over on it (a few pixels in 100000, by the
/// threshold times the amount).
#[test]
fn blurs_and_sharpening_previewed_on_the_gpu_are_near_what_they_keep() {
    let blur = |filter| (filter, 0.01, 1, 0.0);
    let sharp = |filter| (filter, 0.01, 8, 0.00005);
    check(&[
        blur(Filter::GaussianBlur { radius: 2.0 }),
        blur(Filter::GaussianBlur { radius: 12.0 }),
        blur(Filter::GaussianBlur { radius: 40.0 }),
        blur(Filter::Smooth),
        sharp(Filter::Sharpen { amount: 1.5 }),
        sharp(Filter::Unsharp {
            radius: 5.0,
            amount: 1.2,
            threshold: 0.02,
        }),
    ]);
}

/// A layer of `size` from `pixel(x, y)`, straight RGBA, added to the
/// picture.
fn painted(
    arena: &mut Arena,
    history: &mut sue_core::UndoStack<Arena>,
    picture: EntityId,
    size: [u32; 2],
    pixel: impl Fn(u32, u32) -> [u8; 4],
) -> EntityId {
    let mut pixels = Vec::with_capacity((size[0] * size[1] * 4) as usize);
    for y in 0..size[1] {
        for x in 0..size[0] {
            pixels.extend_from_slice(&pixel(x, y));
        }
    }
    let raster = RasterTile2D::from_bytes(size[0], size[1], PixelFormat::Rgba8, pixels).unwrap();
    let (spawn, id) =
        doc::add_layer_pixels(arena, picture, None, "Painted".to_owned(), raster).unwrap();
    history
        .apply(arena, doc::Edit::new("Add").then(spawn))
        .unwrap();
    id
}

/// A drawing: smooth color with speckles, hard edges to clear pixels
/// (whose colors are left bright, as erasing leaves them), a half clear
/// band and a clear hole.
fn drawing(x: u32, y: u32) -> [u8; 4] {
    let mut hash = x.wrapping_mul(0x9E37_79B9) ^ y.wrapping_mul(0x85EB_CA6B);
    hash ^= hash >> 13;
    hash = hash.wrapping_mul(0x5BD1_E995);
    hash ^= hash >> 15;
    let (dx, dy) = (x as i32 - 400, y as i32 - 250);
    if x >= 560 || dx * dx + dy * dy < 60 * 60 || (100..104).contains(&y) {
        return [255, 255, 255, 0];
    }
    let speck = hash.is_multiple_of(13);
    let alpha = if (200..260).contains(&x) {
        (hash >> 8) as u8 | 1
    } else {
        255
    };
    if speck {
        [20, 20, 30, alpha]
    } else {
        [(x * 255 / 700) as u8, (y * 255 / 500) as u8, 200, alpha]
    }
}

/// Each preview's own pixels against `Filter::apply` on the layer, with
/// `selection` (made for a picture of 700 by 500) or none, each held to
/// its bound: (mean, worst, share over 1).
fn check_layer(
    pixel: fn(u32, u32) -> [u8; 4],
    selection: Option<&crate::select::Selection>,
    filters: &[(Filter, f64, u8, f64)],
) {
    let size = [700, 500];
    let (mut arena, picture, mut history) = picture(size[0], size[1], None);
    let layer = painted(&mut arena, &mut history, picture, size, pixel);
    let before = doc::raster(&arena, layer)
        .unwrap()
        .bytes()
        .unwrap()
        .to_vec();
    let mask =
        selection.map(|selection| Arc::new(crate::filter_preview::cover(selection, size, [0, 0])));
    let lent = mask.as_ref().map(LayerFilter::lend_mask);
    let mut compositor = GpuCompositor::new(12);
    with_quick_canvas(|canvas| {
        for &(filter, mean, worst, over) in filters {
            assert!(
                GpuCompositor::previews_filter_on(&filter, size, selection.is_some()),
                "{filter:?}"
            );
            let wanted = LayerFilter {
                mask: lent,
                ..LayerFilter::new(layer, filter)
            };
            compositor.set_filter_preview(Some(wanted));
            for _ in 0..2000 {
                compositor.invalidate();
                compositor
                    .render(canvas, &arena, picture, RenderOptions::default(), None)
                    .expect("the GPU draws it");
                if compositor.filter_preview_shown() {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            assert!(compositor.filter_preview_shown(), "{filter:?} shown");
            let shown = canvas.read_filter().expect("the preview's pixels");
            let mut want = before.clone();
            filter.apply(&mut want, size[0], size[1], selection, [0, 0]);
            let got = found(&shown, &want);
            println!("{filter:?}, selected {}: {got:?}", selection.is_some());
            assert!(
                got.mean <= mean && got.worst <= worst && got.over <= over,
                "{filter:?}, selected {}: {got:?}",
                selection.is_some()
            );
        }
        compositor.set_filter_preview(None);
        compositor
            .render(canvas, &arena, picture, RenderOptions::default(), None)
            .expect("the GPU draws it");
        compositor.release(canvas);
        assert_eq!(canvas.pages_used(sue_platform::PageKind::Color), 0);
    });
}

/// The filters that sample between pixels (the directional blurs, the
/// distortions) and Noise, which works in floats: a byte apart where the
/// GPU's floats land a hair from the CPU's on a half. Mosaic and Lens
/// Blur add whole bytes on both and give the same bytes.
fn more_filters() -> Vec<(Filter, f64, u8, f64)> {
    let near = |filter| (filter, 0.05, 2, 0.001);
    let same = |filter| (filter, 0.0, 0, 0.0);
    vec![
        near(Filter::MotionBlur {
            angle: 30.0,
            distance: 25.0,
        }),
        near(Filter::MotionBlur {
            angle: 0.0,
            distance: 200.0,
        }),
        near(Filter::RadialBlur {
            angle: 15.0,
            center: [0.4, 0.6],
        }),
        near(Filter::ZoomBlur {
            amount: 0.5,
            center: [0.5, 0.45],
        }),
        same(Filter::LensBlur { radius: 7 }),
        same(Filter::LensBlur { radius: 64 }),
        same(Filter::Mosaic { size: 9 }),
        same(Filter::Mosaic { size: 200 }),
        near(Filter::Noise { amount: 0.3 }),
        near(Filter::Wave {
            amplitude: 12.0,
            wavelength: 70.0,
        }),
        near(Filter::Twirl { angle: 250.0 }),
        near(Filter::ZigZag {
            amplitude: 30.0,
            folds: 5.0,
        }),
        near(Filter::Pinch { amount: 0.6 }),
        near(Filter::Pinch { amount: -0.6 }),
        near(Filter::Polar { inverse: false }),
        near(Filter::Polar { inverse: true }),
        near(Filter::Ripple {
            amplitude: 10.0,
            wavelength: 40.0,
        }),
        near(Filter::Fisheye { amount: 0.7 }),
        near(Filter::CurvedSurface {
            amount: 0.5,
            axis: 0,
        }),
        near(Filter::CurvedSurface {
            amount: -0.4,
            axis: 1,
        }),
        near(Filter::CurvedSurface {
            amount: 0.7,
            axis: 2,
        }),
    ]
}

#[test]
fn more_filters_previewed_on_the_gpu_are_near_what_they_keep() {
    check_layer(drawing, None, &more_filters());
}

/// Sharpen and Unsharp Mask beside a hard edge to clear pixels (bright
/// colors left in them): what shows is what the CPU keeps there too.
/// (The blur's floats were once kept as 16 bit fractions: where its
/// alpha was a hair above nothing, the colors it gave were far off.)
#[test]
fn sharpening_beside_clear_pixels_on_the_gpu_is_what_it_keeps() {
    check_layer(
        drawing,
        None,
        &[
            (Filter::Sharpen { amount: 1.5 }, 0.01, 2, 0.00005),
            (Filter::Sharpen { amount: 3.0 }, 0.01, 3, 0.0001),
            (
                Filter::Unsharp {
                    radius: 3.0,
                    amount: 1.2,
                    threshold: 0.02,
                },
                0.01,
                8,
                0.00005,
            ),
            (Filter::GaussianBlur { radius: 5.0 }, 0.01, 1, 0.0),
        ],
    );
}

/// With a selection the GPU mixes the result with the layer by it as the
/// CPU does, for the filter program's filters and for the corrections
/// that change each channel alone (shown as a table, so exactly).
#[test]
fn filters_previewed_on_the_gpu_keep_to_the_selection() {
    let mut selection = crate::select::Selection::new(700, 500);
    selection.ellipse([80.0, 60.0, 520.0, 420.0], crate::select::Op::Replace);
    selection.dab([500.0, 300.0], 90.0, 0.2, 1.0, true);
    let mut filters = more_filters();
    filters.retain(|(filter, ..)| {
        matches!(
            filter,
            Filter::MotionBlur { .. }
                | Filter::LensBlur { radius: 7 }
                | Filter::Mosaic { size: 9 }
                | Filter::Noise { .. }
                | Filter::Twirl { .. }
        )
    });
    filters.extend([
        (Filter::GaussianBlur { radius: 6.0 }, 0.01, 1, 0.0),
        (Filter::Sharpen { amount: 1.5 }, 0.01, 2, 0.00005),
        (Filter::Invert, 0.0, 0, 0.0),
        (Filter::Posterize { levels: 4 }, 0.0, 0, 0.0),
        (
            Filter::Levels {
                black: 0.1,
                white: 0.85,
                gamma: 1.4,
                out_black: 0.05,
                out_white: 0.95,
            },
            0.0,
            0,
            0.0,
        ),
        (
            Filter::BrightnessContrast {
                brightness: 0.15,
                contrast: 0.3,
            },
            0.0,
            0,
            0.0,
        ),
    ]);
    check_layer(drawing, Some(&selection), &filters);
}

/// The corrections that mix the channels, limited by a selection: drawn
/// by the filter program (without one the composite program does them).
#[test]
fn corrections_that_mix_channels_keep_to_the_selection_on_the_gpu() {
    let mut selection = crate::select::Selection::new(700, 500);
    selection.ellipse([80.0, 60.0, 520.0, 420.0], crate::select::Op::Replace);
    selection.dab([500.0, 300.0], 90.0, 0.2, 1.0, true);
    let near = |filter| (filter, 0.01, 1, 0.0);
    check_layer(
        drawing,
        Some(&selection),
        &[
            near(Filter::HueSaturation {
                hue: 35.0,
                saturation: 0.4,
                luminosity: -0.2,
            }),
            near(Filter::HueSaturation {
                hue: -120.0,
                saturation: -0.5,
                luminosity: 0.3,
            }),
            near(Filter::ColorBalance {
                shifts: [[0.2, -0.1, 0.05], [-0.1, 0.15, 0.0], [0.05, 0.0, -0.2]],
                range: 1,
            }),
            (Filter::Binarize { threshold: 0.45 }, 0.01, 255, 0.0001),
            near(Filter::GradientMap {
                from: [20, 40, 200],
                to: [250, 200, 30],
            }),
            near(Filter::Gradient {
                map: crate::gradient_map::GradientMap::two([30, 10, 90], [240, 230, 120]),
            }),
        ],
    );
}

/// A filter drawn in parts over several frames whose settings change
/// before it is done: what shows at the end is the new one, whole.
#[test]
fn a_filter_changed_while_drawn_in_parts_shows_the_new_one() {
    let size = [700, 500];
    let (mut arena, picture, mut history) = picture(size[0], size[1], None);
    let layer = painted(&mut arena, &mut history, picture, size, drawing);
    let before = doc::raster(&arena, layer)
        .unwrap()
        .bytes()
        .unwrap()
        .to_vec();
    let mut compositor = GpuCompositor::new(13);
    with_quick_canvas(|canvas| {
        let first = Filter::MotionBlur {
            angle: 0.0,
            distance: 200.0,
        };
        let then = Filter::MotionBlur {
            angle: 90.0,
            distance: 150.0,
        };
        let render = |compositor: &mut GpuCompositor, canvas: &mut sue_platform::GpuCanvas| {
            compositor.invalidate();
            compositor
                .render(canvas, &arena, picture, RenderOptions::default(), None)
                .expect("the GPU draws it");
        };
        compositor.set_filter_preview(Some(LayerFilter::new(layer, first)));
        // The filter program, made beside the test.
        for _ in 0..2000 {
            render(&mut compositor, &mut *canvas);
            if compositor.filter_drawing() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(
            !compositor.filter_preview_shown(),
            "a long blur takes more than one part"
        );
        compositor.set_filter_preview(Some(LayerFilter::new(layer, then)));
        let mut frames = 0;
        for _ in 0..2000 {
            render(&mut compositor, &mut *canvas);
            frames += 1;
            if compositor.filter_preview_shown() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        assert!(compositor.filter_preview_shown(), "the new one shows");
        assert!(frames > 1, "drawn in parts");
        let shown = canvas.read_filter().expect("the preview's pixels");
        let mut want = before.clone();
        then.apply(&mut want, size[0], size[1], None, [0, 0]);
        let got = found(&shown, &want);
        println!("{then:?} after {first:?}, {frames} frames: {got:?}");
        assert!(
            got.mean <= 0.05 && got.worst <= 2 && got.over <= 0.001,
            "{got:?}"
        );
        compositor.set_filter_preview(None);
        render(&mut compositor, &mut *canvas);
        compositor.release(canvas);
        assert_eq!(canvas.pages_used(sue_platform::PageKind::Color), 0);
    });
}

/// Unsharp Mask's threshold on the GPU is decided as `apply` decides it:
/// on the difference of two bytes, the pixel's and its blur's. Wherever
/// the GPU's blur gives the CPU's byte the preview is what OK keeps; the
/// pixels it misses are all where the blur itself is a byte off (its
/// floats summed in another order than the CPU's running sums).
#[test]
fn unsharp_mask_on_the_gpu_misses_only_where_its_blur_does() {
    let size = [700, 500];
    let (mut arena, picture, mut history) = picture(size[0], size[1], None);
    let layer = painted(&mut arena, &mut history, picture, size, drawing);
    let before = doc::raster(&arena, layer)
        .unwrap()
        .bytes()
        .unwrap()
        .to_vec();
    let mut compositor = GpuCompositor::new(15);
    with_quick_canvas(|canvas| {
        let mut drawn = |filter: Filter| {
            compositor.set_filter_preview(Some(LayerFilter::new(layer, filter)));
            for _ in 0..4000 {
                compositor
                    .render(canvas, &arena, picture, RenderOptions::default(), None)
                    .expect("the GPU draws it");
                if compositor.filter_preview_shown() {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
            assert!(compositor.filter_preview_shown(), "{filter:?} shown");
            canvas.read_filter().expect("the preview's pixels")
        };
        for (radius, amount, threshold) in [(5.0, 1.2, 0.02), (3.0, 2.0, 0.05), (12.0, 0.8, 0.01)] {
            let unsharp = Filter::Unsharp {
                radius,
                amount,
                threshold,
            };
            let gpu = drawn(unsharp);
            let gpu_blur = drawn(Filter::GaussianBlur { radius });
            let mut cpu_blur = before.clone();
            Filter::GaussianBlur { radius }.apply(&mut cpu_blur, size[0], size[1], None, [0, 0]);
            let mut kept = before.clone();
            unsharp.apply(&mut kept, size[0], size[1], None, [0, 0]);
            // `apply`'s threshold and push on the GPU's blur.
            let limit = threshold * 255.0;
            let mut on_gpu_blur = before.clone();
            for (index, value) in on_gpu_blur.iter_mut().enumerate() {
                if index % 4 == 3 {
                    continue;
                }
                let difference = f32::from(*value) - f32::from(gpu_blur[index]);
                if difference.abs() >= limit {
                    *value = (f32::from(*value) + difference * amount)
                        .round()
                        .clamp(0.0, 255.0) as u8;
                }
            }
            let (mut missed, mut blur_off) = (0, 0);
            for index in 0..gpu.len() {
                assert_eq!(
                    gpu[index], on_gpu_blur[index],
                    "{unsharp:?} at byte {index}"
                );
                if gpu[index] != kept[index] {
                    missed += 1;
                    assert_ne!(
                        gpu_blur[index], cpu_blur[index],
                        "{unsharp:?}: missed where the blur agrees, byte {index}"
                    );
                }
                if gpu_blur[index] != cpu_blur[index] {
                    blur_off += 1;
                }
            }
            println!(
                "{unsharp:?}: {missed} bytes missed of {}, the blur a byte off in {blur_off}",
                gpu.len()
            );
        }
        compositor.set_filter_preview(None);
        compositor.release(canvas);
    });
}

/// The previews drawn strip by strip (each strip's textures kept to
/// `strip` bytes) over the part of the layer `view` shows (`None`: all
/// of it): the area drawn, the page squares round the view, is what
/// `Filter::apply` keeps there, within the same bounds as a whole layer.
fn check_area(view: Option<[u32; 4]>, strip: u64, filters: &[(Filter, f64, u8, f64)]) {
    let size = [700, 500];
    let (mut arena, picture, mut history) = picture(size[0], size[1], None);
    let layer = painted(&mut arena, &mut history, picture, size, drawing);
    let before = doc::raster(&arena, layer)
        .unwrap()
        .bytes()
        .unwrap()
        .to_vec();
    let page = sue_platform::PAGE;
    let area = view.map_or([0, 0, size[0], size[1]], |[x0, y0, x1, y1]| {
        [
            x0 / page * page,
            y0 / page * page,
            (x1.div_ceil(page) * page).min(size[0]),
            (y1.div_ceil(page) * page).min(size[1]),
        ]
    });
    let mut compositor = GpuCompositor::new(14);
    with_quick_canvas(|canvas| {
        canvas.set_filter_strip_bytes(Some(strip));
        for &(filter, mean, worst, over) in filters {
            compositor.set_filter_preview(Some(LayerFilter {
                view,
                ..LayerFilter::new(layer, filter)
            }));
            for _ in 0..4000 {
                compositor
                    .render(canvas, &arena, picture, RenderOptions::default(), None)
                    .expect("the GPU draws it");
                if compositor.filter_preview_shown() {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
            assert!(compositor.filter_preview_shown(), "{filter:?} shown");
            let shown = canvas.read_filter().expect("the preview's pixels");
            let mut want = before.clone();
            filter.apply(&mut want, size[0], size[1], None, [0, 0]);
            let row = (area[2] - area[0]) as usize * 4;
            let want: Vec<u8> = (area[1]..area[3])
                .flat_map(|y| {
                    let at = (y * size[0] + area[0]) as usize * 4;
                    want[at..at + row].to_vec()
                })
                .collect();
            assert_eq!(shown.len(), want.len(), "{filter:?}: the area drawn");
            let got = found(&shown, &want);
            println!(
                "{filter:?} over {area:?}, strips of {strip} bytes: {got:?}, {} bytes on the GPU",
                canvas.filter_bytes()
            );
            assert!(
                got.mean <= mean && got.worst <= worst && got.over <= over,
                "{filter:?}: {got:?}"
            );
            assert!(
                canvas.filter_bytes() <= strip * 2 + u64::from(size[0] * size[1]) * 4,
                "{filter:?}: {} bytes",
                canvas.filter_bytes()
            );
        }
        compositor.set_filter_preview(None);
        compositor
            .render(canvas, &arena, picture, RenderOptions::default(), None)
            .expect("the GPU draws it");
        compositor.release(canvas);
        assert_eq!(canvas.pages_used(sue_platform::PageKind::Color), 0);
    });
}

fn strip_filters() -> Vec<(Filter, f64, u8, f64)> {
    let blur = |filter| (filter, 0.01, 1, 0.0);
    let sharp = |filter| (filter, 0.01, 8, 0.0001);
    let near = |filter| (filter, 0.05, 2, 0.001);
    let same = |filter| (filter, 0.0, 0, 0.0);
    vec![
        blur(Filter::GaussianBlur { radius: 12.0 }),
        blur(Filter::GaussianBlur { radius: 40.0 }),
        sharp(Filter::Sharpen { amount: 1.5 }),
        sharp(Filter::Unsharp {
            radius: 5.0,
            amount: 1.2,
            threshold: 0.02,
        }),
        near(Filter::MotionBlur {
            angle: 30.0,
            distance: 60.0,
        }),
        same(Filter::LensBlur { radius: 20 }),
        same(Filter::Mosaic { size: 9 }),
        same(Filter::Mosaic { size: 120 }),
        near(Filter::Noise { amount: 0.3 }),
        near(Filter::Twirl { angle: 250.0 }),
        near(Filter::ZoomBlur {
            amount: 0.5,
            center: [0.5, 0.45],
        }),
    ]
}

/// A whole layer drawn in many strips is what one strip draws.
#[test]
fn filters_drawn_in_strips_are_what_they_keep() {
    check_area(None, 3 << 20, &strip_filters());
}

/// Zoomed in, only the page squares round the view are drawn, in strips,
/// and they are what the whole layer's filter keeps there.
#[test]
fn filters_drawn_where_the_view_is_are_what_they_keep() {
    check_area(Some([300, 270, 470, 380]), 3 << 20, &strip_filters());
}

/// Long directional blurs over large layers stay on the GPU too (drawn
/// in parts); only a layer past what every GPU takes is left to the
/// worker.
#[test]
fn large_layers_are_previewed_on_the_gpu() {
    for filter in [
        Filter::MotionBlur {
            angle: 10.0,
            distance: 200.0,
        },
        Filter::RadialBlur {
            angle: 20.0,
            center: [0.5, 0.5],
        },
        Filter::MotionBlur {
            angle: 10.0,
            distance: 30.0,
        },
        Filter::GaussianBlur { radius: 100.0 },
        Filter::Twirl { angle: 90.0 },
        Filter::LensBlur { radius: 64 },
        Filter::HueSaturation {
            hue: 10.0,
            saturation: 0.0,
            luminosity: 0.0,
        },
    ] {
        assert!(
            GpuCompositor::previews_filter_on(&filter, [4000, 3000], true),
            "{filter:?}"
        );
    }
    assert!(!GpuCompositor::previews_filter_on(
        &Filter::Wave {
            amplitude: 5.0,
            wavelength: 40.0
        },
        [8000, 3000],
        false
    ));
}
