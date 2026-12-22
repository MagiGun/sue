//! A brush's own colors through the same dabs, buffers and wet workers
//! the canvas uses. All pictures are generated in memory.

use std::sync::Arc;

use sue_brush::buffer::Combine;
use sue_brush::input::StrokePoint;
use sue_brush::paint::color_buffer::ColorBuffer;
use sue_brush::paint::plan::Planned;
use sue_brush::paint::stamp::Tips;
use sue_brush::paint::wet::RasterBackdrop;
use sue_brush::paint::{Behaviours, Colors, PaintStroke, Resources, TipBlend};
use sue_brush::raster::{Disc, TipImage, Turn};
use sue_core::{JobPool, PixelFormat, RasterTile2D};
use sue_model::BrushPreset;
use sue_model::brush::{EngineKind, Mixing, Pick, PictureRef, Spacing, TipSource, param};

const GREEN: [f32; 3] = [0.0, 1.0, 0.0];

fn tip() -> TipImage {
    let rgb: Vec<u8> = (0..64)
        .flat_map(|at| if at % 8 < 4 { [255, 0, 0] } else { [0, 0, 255] })
        .collect();
    TipImage::from_rgb8(8, 8, &[255; 64], &rgb).unwrap()
}

#[test]
fn invisible_green_cannot_tint_a_red_edge_at_any_mip_level() {
    // One red pixel, one fully transparent pixel whose RGB is green.
    let tip = TipImage::from_rgb8(2, 1, &[255, 0], &[255, 0, 0, 0, 255, 0]).unwrap();
    assert_eq!(tip.sample_color(1.5, 0.5, 1.0, false), (0.0, None));
    for scale in [1.0, 1.25, 1.75, 2.0, 10.0] {
        for wrap in [false, true] {
            let (alpha, rgb) = tip.sample_color(1.0, 0.5, scale, wrap);
            assert!((alpha - 0.5).abs() < 1.0e-6);
            assert_eq!(rgb, Some([1.0, 0.0, 0.0]));
        }
    }
    let (alpha, color) = tip.sample_color(1.25, 0.5, 1.0, false);
    assert_eq!(alpha, 0.25);
    assert_eq!(color, Some([1.0, 0.0, 0.0]));
    assert!(TipImage::from_rgb8(2, 1, &[255, 0], &[1, 2, 3]).is_none());
    assert!(TipImage::from_rgb8(usize::MAX, 2, &[], &[]).is_none());
}

#[test]
fn flipped_and_rotated_color_dabs_follow_the_mask_and_the_tail_can_be_replaced() {
    let pictures = [tip()];
    let tips = Tips {
        pictures: &pictures,
        edge: 1.0,
    };
    let mut dab = Planned {
        disc: Disc::new([0.0, 0.0], 16.0, 1.0),
        aspect: 1.0,
        turn: Turn::NONE,
        tip: Some(0),
        flip: [false; 2],
        hardness: 1.0,
        color: GREEN,
        texture_strength: 0.0,
        wet: [1.0; 3],
        index: 0,
    };
    let mut buffer = ColorBuffer::new(Combine::Max, TipBlend::Over);
    buffer.stamp(true, &[dab], &tips, None);
    assert_eq!(buffer.pixel(-8, 0), ([1.0, 0.0, 0.0], 1.0));
    assert_eq!(buffer.pixel(8, 0), ([0.0, 0.0, 1.0], 1.0));
    buffer.clear_tail();
    assert_eq!(buffer.pixel(8, 0).1, 0.0);
    dab.flip = [true, false];
    dab.turn = Turn::new(0.0, 1.0);
    buffer.stamp(false, &[dab], &tips, None);
    assert_eq!(buffer.pixel(0, -8), ([0.0, 0.0, 1.0], 1.0));
    assert_eq!(buffer.pixel(0, 8), ([1.0, 0.0, 0.0], 1.0));
}

fn point(x: f32) -> StrokePoint {
    StrokePoint {
        pos: [x, 80.0],
        arc: x - 80.0,
        time: f64::from(x) / 100.0,
        pressure: 1.0,
        speed: 0.0,
        tilt: [0.0; 2],
        twist: 0.0,
        direction: 0.0,
        taper: 1.0,
        size: 96.0,
        opacity: 1.0,
        flow: 1.0,
        density: 1.0,
        hardness: 1.0,
        aspect: 1.0,
        angle: 0.0,
        spacing: 0.5,
        scatter: 0.0,
        texture_strength: 0.0,
        hue: 0.0,
        saturation: 0.0,
        luminosity: 0.0,
        extra: vec![],
    }
}

fn brush(keep_colors: bool) -> BrushPreset {
    let mut preset = BrushPreset::new("Color tip");
    preset.set(param::SIZE, 96.0);
    preset.engine = EngineKind::Dab;
    preset.spacing = Spacing::Ratio;
    preset.tip = TipSource::Images {
        pictures: vec![PictureRef::Hash([1; 32])],
        pick: Pick::Random,
        keep_colors,
    };
    preset
}

fn paint(
    preset: &BrushPreset,
    picture: TipImage,
    points: &[StrokePoint],
    shared: bool,
    solid: bool,
) -> RasterTile2D {
    let mut layer = RasterTile2D::new(256, 160, PixelFormat::Rgba8).unwrap();
    if solid {
        for pixel in layer.bytes_mut().unwrap().as_chunks_mut::<4>().0 {
            pixel.copy_from_slice(&[255, 255, 255, 255]);
        }
    }
    let back = RasterBackdrop {
        raster: &layer,
        origin: [0; 2],
    };
    let resources = Resources {
        pictures: vec![picture].into(),
        ..Resources::default()
    };
    let mut stroke = PaintStroke::new(
        preset,
        &Behaviours::default(),
        resources,
        Colors {
            main: GREEN,
            sub: GREEN,
        },
        7,
        &[],
    );
    if shared {
        stroke.share(Arc::new(JobPool::new(2)), 2);
    }
    stroke.tail(points);
    stroke.commit(points, Some(&back));
    stroke.finish(Some(&back));
    assert!(stroke.failure().is_none());
    stroke.merge(&mut layer, [0, 0], false).unwrap();
    layer
}

fn pixel(layer: &RasterTile2D, x: usize) -> [u8; 4] {
    let i = (80 * layer.width() as usize + x) * 4;
    layer.bytes().unwrap()[i..i + 4].try_into().unwrap()
}

#[test]
fn color_is_opt_in_and_old_mask_only_recordings_still_replay_in_ink() {
    let points = [point(80.0)];
    let colored = paint(&brush(true), tip(), &points, false, false);
    assert_eq!(pixel(&colored, 56), [255, 0, 0, 255]);
    assert_eq!(pixel(&colored, 104), [0, 0, 255, 255]);
    let plain = paint(&brush(false), tip(), &points, false, false);
    assert_eq!(pixel(&plain, 56), [0, 255, 0, 255]);
    let mask = || TipImage::from_coverage(8, 8, &[255; 64]).unwrap();
    let old = paint(&brush(true), mask(), &points, false, false);
    assert_eq!(old.bytes(), plain.bytes());
    let mut eraser = brush(true);
    eraser.erase = true;
    let erased = paint(&eraser, tip(), &points, false, true);
    assert_eq!(
        erased.bytes(),
        paint(&eraser, mask(), &points, false, true).bytes()
    );
    assert_eq!(pixel(&erased, 56)[3], 0);
}

#[test]
fn a_colored_ribbon_repeats_its_own_pixels_along_the_path() {
    let mut ribbon = brush(true);
    ribbon.engine = EngineKind::Ribbon;
    let layer = paint(&ribbon, tip(), &[point(80.0), point(208.0)], false, false);
    assert_eq!(pixel(&layer, 104), [255, 0, 0, 255]);
    assert_eq!(pixel(&layer, 152), [0, 0, 255, 255]);
    assert_eq!(pixel(&layer, 200), [255, 0, 0, 255]);
}

#[test]
fn wet_pigment_mixes_with_the_layer_and_matches_two_worker_bands() {
    let mut wet = brush(true);
    wet.mix = Some(Mixing {
        amount: 1.0,
        load: 0.5,
        pull: 0.0,
        blur: 0.0,
    });
    let dot = [point(80.0)];
    let clear = paint(&wet, tip(), &dot, false, false);
    assert_eq!(pixel(&clear, 56), [255, 0, 0, 255]);
    assert_eq!(pixel(&clear, 104), [0, 0, 255, 255]);
    let points = [point(80.0), point(136.0), point(176.0)];
    let one = paint(&wet, tip(), &points, false, true);
    let two = paint(&wet, tip(), &points, true, true);
    assert_eq!(one.bytes(), two.bytes());
    // The first dab's left side mixes red pigment with the white ground.
    let [red, green, blue, alpha] = pixel(&one, 56);
    assert_eq!((red, alpha), (255, 255));
    assert!((1..255).contains(&green));
    assert_eq!(green, blue);
}
