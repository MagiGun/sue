//! A filter's preview drawn by the GPU against the filter's result kept
//! by the CPU: the picture composited with the preview on the GPU, and
//! the picture composited on the CPU after `Filter::apply` ran on the
//! layer. Each test passes when this machine has no GPU.

use sue_core::{Arena, EntityId};
use sue_platform::CanvasGpu;

use super::gpu::{GpuCompositor, LayerFilter};
use super::gpu_tests::{noise, picture, with_own_canvas};
use super::{RenderOptions, render_view};
use crate::doc;
use crate::filters::Filter;

/// How the preview differs from the kept result: the mean and largest
/// difference of a channel, and the share of pixels off by more than 1.
#[derive(Debug)]
struct Found {
    mean: f64,
    worst: u8,
    over: f64,
}

fn found(a: &[u8], b: &[u8]) -> Found {
    let (mut sum, mut worst, mut over) = (0_u64, 0_u8, 0_usize);
    for (p, q) in a.chunks(4).zip(b.chunks(4)) {
        let d = p
            .iter()
            .zip(q)
            .map(|(x, y)| x.abs_diff(*y))
            .max()
            .unwrap_or(0);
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
    with_own_canvas(|canvas| {
        let mut render = |compositor: &mut GpuCompositor| {
            compositor
                .render(canvas, &arena, picture, RenderOptions::default(), None)
                .expect("the GPU draws it");
            canvas.read(11, [0, 0, size[0], size[1]]).expect("read")
        };
        let plain = render(&mut compositor);
        for &(filter, mean, worst, over) in filters {
            assert!(GpuCompositor::previews_filter(&filter), "{filter:?}");
            compositor.set_filter_preview(Some(LayerFilter { layer, filter }));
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

/// The blurs keep 16 bits a channel between their passes, where the CPU
/// keeps floats: a byte apart now and then, two where the layer above
/// lays on them. Sharpening pushes a pixel away from its blur, and next
/// to clear pixels, where the blur's alpha is a hair above nothing, its
/// color stands on that hair: one pixel in a thousand there may be far
/// off (on noise; on drawn layers, fewer).
#[test]
fn blurs_and_sharpening_previewed_on_the_gpu_are_near_what_they_keep() {
    let blur = |filter| (filter, 0.05, 2, 0.0001);
    let sharp = |filter| (filter, 0.05, 255, 0.002);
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
