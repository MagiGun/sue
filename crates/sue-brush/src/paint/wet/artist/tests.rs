use super::*;
use crate::buffer::{TILE, TileKey};
use crate::paint::plan::Planned;
use crate::paint::stamp::Tips;
use crate::paint::wet::{Backdrop, SharedTips, SplitLoad, Wet, WetCanvas};
use crate::raster::{Disc, Turn};
use sue_core::{JobPool, PixelFormat, RasterTile2D};
use sue_model::brush::Mixing;

const YELLOW: [f32; 3] = [1.0, 1.0, 0.0];
const BLUE: [f32; 3] = [0.0, 0.0, 1.0];
const RED: [f32; 3] = [1.0, 0.0, 0.0];

fn close<const N: usize>(actual: [f32; N], expected: [f32; N]) {
    for (a, e) in actual.into_iter().zip(expected) {
        assert!((a - e).abs() < 2e-6, "{actual:?} vs {expected:?}");
    }
}

#[test]
fn pigment_wheel_round_trips_primaries_secondaries_and_the_neutral_axis() {
    for n in 0..=255 {
        let gray = [n as f32 / 255.0; 3];
        assert_eq!(encode(gray), gray);
        assert_eq!(decode(gray), gray);
    }
    for r in 0..=16 {
        for g in 0..=16 {
            for b in 0..=16 {
                let rgb = [r, g, b].map(|c| c as f32 / 16.0);
                close(decode(encode(rgb)), rgb);
            }
        }
    }
    let blend = |a, b| {
        let (a, b) = (encode(a), encode(b));
        decode(std::array::from_fn(|i| (a[i] + b[i]) * 0.5))
    };
    close(blend(YELLOW, BLUE), [0.0, 0.5 / GREEN, 0.0]);
    close(blend(RED, YELLOW), [1.0, 0.5, 0.0]);
    close(blend(RED, BLUE), [0.5 / VIOLET, 0.0, 0.5 / VIOLET]);
    for color in [RED, BLUE, YELLOW, [0.0, 1.0, 1.0], [0.03, 0.64, 0.48]] {
        close(blend(color, [0.0; 3]), color.map(|c| 0.5 * c));
        close(blend(color, [1.0; 3]), color.map(|c| 0.5 * (c + 1.0)));
    }
}

#[test]
fn pigment_boundaries_reject_nonfinite_values_and_leave_classic_untouched() {
    let dirty = [f32::NAN, f32::INFINITY, f32::NEG_INFINITY];
    assert!(encode(dirty).into_iter().all(|v| (0.0..=1.0).contains(&v)));
    for alpha in [0.0, f32::MIN_POSITIVE, 1.0, f32::NAN, f32::INFINITY] {
        let wet = [f32::MAX, f32::INFINITY, f32::NAN, alpha];
        let back = MixingSpace::Pigment.to_display(wet);
        assert!(back.into_iter().all(|v| (0.0..=1.0).contains(&v)));
        assert_eq!(back[3], unit(alpha));
        assert_eq!(
            MixingSpace::Classic.to_display(wet).map(f32::to_bits),
            wet.map(f32::to_bits)
        );
    }
    assert_eq!(
        MixingSpace::Pigment.to_display([1.0, 0.0, 1.0, 0.0]),
        [0.0; 4]
    );
}

struct Stripe;

impl Backdrop for Stripe {
    fn pixel(&self, x: i32, _: i32) -> [f32; 4] {
        if (0..32).contains(&x) {
            [0.0, 0.0, 1.0, 1.0]
        } else {
            // Hidden RGB from a previous stroke must never reach the brush.
            [1.0, 0.0, 0.0, 0.0]
        }
    }
}

fn dab(x: f32, radius: f32) -> Planned {
    Planned {
        disc: Disc::new([x, 24.5], radius, 1.0),
        aspect: 1.0,
        turn: Turn::NONE,
        tip: None,
        flip: [false; 2],
        hardness: 1.0,
        color: YELLOW,
        texture_strength: 1.0,
        wet: [1.0; 3],
        bristles: None,
        index: 0,
    }
}

fn wet(amount: f32) -> Wet {
    Wet::new(
        Mixing {
            load: amount,
            pull: 0.5,
            blur: 0.0,
            ..Mixing::new(1.0)
        },
        1.0,
    )
}

#[test]
fn pigment_mixes_on_contact_and_carries_the_mixture_across_clear_pixels() {
    for capped in [false, true] {
        let stroke = |space| {
            let mut paint = WetCanvas::with_space(wet(0.18), YELLOW, space).capped(capped);
            paint.stamp(
                &Stripe,
                &[dab(8.5, 6.0), dab(23.5, 6.0), dab(39.5, 6.0)],
                &Tips::round(1.0),
                None,
            );
            paint
        };
        let classic = stroke(MixingSpace::Classic);
        let pigment = stroke(MixingSpace::Pigment);
        for x in [8, 39] {
            let [r, g, b, a] = pigment.pixel(&Stripe, x, 24);
            let rgb = classic.pixel(&Stripe, x, 24);
            assert!(g > r + 0.45 && g > b + 0.45, "at {x}: {r}, {g}, {b}");
            assert_eq!(rgb[0], rgb[1]);
            assert_eq!(a, rgb[3]);
            assert!(a > 0.99);
        }
        assert_eq!(
            pigment.laid(&Stripe, 39, 24, None, None, true),
            Stripe.pixel(39, 24)
        );
    }
}

#[test]
fn pigment_split_seam_keeps_straight_color_at_low_alpha_in_preview_and_merge() {
    for density in [1.0, 0.01, 0.00001] {
        let mut paint = WetCanvas::with_space(
            Wet {
                density,
                ..wet(1.0)
            },
            YELLOW,
            MixingSpace::Pigment,
        )
        .loaded(
            Some(SplitLoad {
                softness: 0.5,
                angle: 0.0,
            }),
            BLUE,
        )
        .capped(true);
        let dabs = [dab(48.5, 12.0)];
        let tips = Tips::round(1.0);
        let expected = [0.0, 0.5 / GREEN, 0.0, density];
        paint.preview(&Stripe, &dabs, &tips, None);
        close(paint.pixel(&Stripe, 48, 24), expected);
        close(paint.pixel(&Stripe, 48, 16), [1.0, 1.0, 0.0, density]);
        close(paint.pixel(&Stripe, 48, 32), [0.0, 0.0, 1.0, density]);
        paint.clear_preview();
        paint.stamp(&Stripe, &dabs, &tips, None);
        let mut seen = None;
        assert!(paint.laid_tile(
            &Stripe,
            TileKey { x: 0, y: 0 },
            None,
            None,
            false,
            |i, pixel| {
                if i == 24 * TILE as usize + 48 {
                    seen = Some(pixel);
                }
            }
        ));
        close(seen.unwrap(), expected);
        let mut raster = RasterTile2D::new(64, 48, PixelFormat::RgbaF32).unwrap();
        paint.merge(&mut raster, [0, 0], None, None, false).unwrap();
        let i = (24 * 64 + 48) * 4;
        close(
            raster.f32_samples().unwrap()[i..i + 4].try_into().unwrap(),
            expected,
        );
    }
}

#[test]
fn pigment_split_blur_and_pickup_match_on_one_or_two_workers_and_provisional_tail() {
    let make = || {
        WetCanvas::with_space(
            Wet {
                blur: 0.28,
                ..wet(0.42)
            },
            [0.92, 0.67, 0.14],
            MixingSpace::Pigment,
        )
        .loaded(
            Some(SplitLoad {
                softness: 0.72,
                angle: 19.0,
            }),
            [0.12, 0.21, 0.78],
        )
        .capped(true)
    };
    let dabs = [dab(-13.0, 53.0), dab(26.0, 53.0), dab(62.0, 53.0)];
    let tips = Tips::round(1.0);
    let mut expected = make();
    expected.stamp(&Stripe, &dabs, &tips, None);
    let mut other = make();
    other.sharing(2);
    let shared = SharedTips {
        pictures: std::sync::Arc::from([]),
        edge: 1.0,
        texture: None,
    };
    let pool = JobPool::new(2);
    other
        .stamp_shared(&Stripe, &dabs[..2], &shared, &pool)
        .unwrap();
    other.preview(&Stripe, &dabs[2..], &tips, None);
    let compare = |other: &WetCanvas| {
        for y in -29..78 {
            for x in -66..116 {
                assert_eq!(other.pixel(&Stripe, x, y), expected.pixel(&Stripe, x, y));
            }
        }
    };
    compare(&other);
    other.clear_preview();
    other
        .stamp_shared(&Stripe, &dabs[2..], &shared, &pool)
        .unwrap();
    compare(&other);
}

#[test]
fn pigment_image_tip_keeps_its_own_yellow_and_mixes_with_blue_underpaint() {
    let picture =
        crate::raster::TipImage::from_rgb8(2, 2, &[255; 4], &[255, 255, 0].repeat(4)).unwrap();
    let tips = Tips {
        pictures: &[picture],
        edge: 1.0,
    };
    let touch = |x| {
        let mut canvas = WetCanvas::with_space(wet(0.18), RED, MixingSpace::Pigment)
            .loaded(Some(SplitLoad::default()), BLUE);
        let dab = Planned {
            tip: Some(0),
            ..dab(x, 8.0)
        };
        canvas.stamp(&Stripe, &[dab], &tips, None);
        canvas.pixel(&Stripe, x as i32, 24)
    };
    close(touch(48.5), [1.0, 1.0, 0.0, 1.0]);
    let [r, g, b, a] = touch(16.5);
    assert!(r < 0.01 && g > 0.65 && b < 0.01 && a > 0.99);
}
