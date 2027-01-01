//! Proportional edges, including local tapers, preview tiles and replay.

use super::*;
use crate::input::{Device, Kind, Pipeline, Sample, Settings, StrokePoint};
use crate::paint::wet::RasterBackdrop;
use crate::paint::{Behaviours, Colors, PaintStroke, Resources, field, registry};
use sue_core::{PixelFormat, RasterTile2D};
use sue_model::BrushPreset;
use sue_model::brush::{Mixing, param};

fn wash() -> Behaviours {
    Behaviours {
        watercolor: Some(WatercolorEdge {
            range: 10.0,
            opacity: 0.6,
            darkness: 0.5,
            blur: 1.5,
            after_stroke: false,
        }),
        edge_follows_size: true,
        ..Behaviours::default()
    }
}

#[test]
fn proportional_range_and_blur_keep_the_reference_and_bound_large_tips() {
    let mut b = wash();
    let original = b.watercolor.unwrap();
    assert_eq!(b.effective_watercolor(60.0), Some(original));
    let mut previous = (0.0, 0.0);
    for size in [3.0, 6.0, 12.0, 60.0, 128.0, 300.0] {
        let edge = b.effective_watercolor(size).unwrap();
        assert!(edge.range > previous.0 && edge.blur > previous.1);
        assert!(edge.range <= size * 0.25 && edge.blur <= size * 0.0625);
        assert_eq!(edge.opacity, original.opacity);
        assert_eq!(edge.darkness, original.darkness);
        previous = (edge.range, edge.blur);
    }
    assert_eq!(b.watercolor, Some(original));
    for size in [f32::NAN, -1.0, 0.0, f32::MAX, f32::INFINITY] {
        let edge = b.effective_watercolor(size).unwrap();
        assert!((0.0..=48.0).contains(&edge.range) && (0.0..=12.0).contains(&edge.blur));
        assert!(edge.pooling_apron(true, 1.0) < TILE);
    }
    b.edge_follows_size = false;
    assert_eq!(b.effective_watercolor(3.0), Some(original));
    assert_eq!(b.effective_watercolor(300.0), Some(original));
}

#[test]
fn missing_and_unrecognized_flags_stay_fixed_and_a_saved_brush_clears_the_factory_flag() {
    let mut preset = BrushPreset::new("Wash");
    let mut fixed = wash();
    fixed.edge_follows_size = false;
    fixed.write_to(&mut preset);
    let key = field::WATERCOLOR_FOLLOW_SIZE;
    assert!(preset.extra(key).is_none());
    let old = preset.to_bytes();
    let loaded = Behaviours::from_preset(&BrushPreset::from_bytes(&old).unwrap());
    assert_eq!(loaded, fixed);
    wash().write_to(&mut preset);
    assert_eq!(preset.extra(key), Some(&[1][..]));
    assert_eq!(Behaviours::from_preset(&preset), wash());
    loaded.write_to(&mut preset);
    assert_eq!(preset.to_bytes(), old);
    for future in [vec![2], vec![1, 4]] {
        let mut later = preset.clone();
        later.extra.push((key.into(), future.clone()));
        let read = Behaviours::from_preset(&later);
        assert_eq!(read, fixed);
        read.write_to(&mut later);
        assert_eq!(later.extra(key), Some(future.as_slice()));
    }
    wash().write_to(&mut preset);
    Behaviours::default().write_to(&mut preset);
    assert!(preset.extra(key).is_none());
}

// A pale band of paint with a known physical width. The selected tip can
// be much larger than the mark, as it is at the light end of a taper.
fn band(finish: Finish<'_>, thickness: usize) -> (f32, f32, f32) {
    let pad = finish.apron() as usize + 2;
    let width = pad * 2 + 1;
    let mut field = Field::empty(PixelRect {
        x0: 0,
        y0: 0,
        x1: width as i32,
        y1: (2 * pad + thickness) as i32,
    });
    let density = 0.12;
    field.alpha[pad * width..(pad + thickness) * width].fill(density);
    finish.shape(&mut field);
    let rim = pad * width + pad;
    let middle = rim + thickness / 2 * width;
    assert_eq!(field.alpha[rim - width], 0.0);
    assert_eq!(field.dark[rim - width], 0.0);
    (
        field.dark[rim],
        field.dark[middle],
        field.alpha[middle] / density,
    )
}

#[test]
fn tiny_and_broad_washes_keep_a_pale_middle_and_a_distinct_rim() {
    for diameter in [3, 6, 12, 60, 128, 300] {
        let finish = Finish {
            watercolor: wash().effective_watercolor(diameter as f32),
            edge_follows_size: true,
            ..Finish::default()
        };
        let (rim, middle, opacity) = band(finish, diameter);
        assert!(rim > 0.1 && middle < 0.01, "{diameter}: {rim}, {middle}");
        assert!((opacity - 0.6).abs() < 0.001, "{diameter}: {opacity}");
    }
}

#[test]
fn pressure_can_narrow_even_a_broad_wash_to_three_pixels() {
    for (pooling, vivid) in [(0.0, None), (1.0, None), (0.0, Some(VividEdge::default()))] {
        let finish = Finish {
            watercolor: wash().effective_watercolor(60.0),
            edge_follows_size: true,
            pooling,
            vivid,
            ..Finish::default()
        };
        let (rim, middle, opacity) = band(finish, 3);
        assert!(rim > 0.05 && middle < 0.01, "{rim}, {middle}");
        let expected = if vivid.is_some() { 1.0 } else { 0.6 };
        assert!((opacity - expected).abs() < 0.001);
    }
}

const RECT: PixelRect = PixelRect {
    x0: 0,
    y0: 0,
    x1: 128,
    y1: 64,
};

fn stroke(preset: &BrushPreset, b: &Behaviours) -> (PaintStroke, Vec<StrokePoint>) {
    let mut input = Settings::new(Device::MOUSE);
    input.scale = 2.0;
    let mut pipeline = Pipeline::new(preset, &registry(), input);
    pipeline.push_all(&[
        Sample::new(Kind::Down, [24.0, 32.0], 0.0),
        Sample::new(Kind::Move, [104.0, 32.0], 0.5),
        Sample::new(Kind::Up, [104.0, 32.0], 0.51),
    ]);
    let stroke = PaintStroke::new_scaled(
        preset,
        b,
        Resources::default(),
        Colors {
            main: [0.2, 0.4, 0.8],
            sub: [1.0; 3],
        },
        input.seed,
        pipeline.extra_keys(),
        input.scale,
    );
    (stroke, pipeline.take_committed())
}

#[test]
fn flat_screen_size_preview_commit_and_replay_share_the_canvas_edge() {
    let mut preset = BrushPreset::new("Flat wash");
    preset
        .set(param::SIZE, 60.0)
        .set(param::ASPECT, 0.4)
        .set(param::HARDNESS, 1.0);
    preset.size_on_screen = true;
    wash().write_to(&mut preset);
    let (mut stroke_live, points) = stroke(&preset, &wash());
    stroke_live.tail(&points);
    let live = stroke_live.field(RECT, true).unwrap();
    let right = stroke_live
        .field(PixelRect { x0: 64, ..RECT }, true)
        .unwrap();
    assert_eq!(live.cropped(right.rect), right);
    stroke_live.commit(&points, None);
    stroke_live.finish(None);
    assert_eq!(stroke_live.field(RECT, false).unwrap(), live);

    // 60 screen pixels at 2x zoom, then 40 percent of that on the short axis.
    let (mut plain, _) = stroke(&preset, &Behaviours::default());
    plain.commit(&points, None);
    plain.finish(None);
    let mut expected = plain.field(RECT, false).unwrap();
    assert!(expected.at(64, 32) > 0.9);
    Finish {
        watercolor: wash().effective_watercolor(12.0),
        edge_follows_size: true,
        ..Finish::default()
    }
    .shape(&mut expected);
    assert_eq!(live, expected);

    let read = BrushPreset::from_bytes(&preset.to_bytes()).unwrap();
    let (mut replay, points) = stroke(&read, &Behaviours::from_preset(&read));
    replay.commit(&points, None);
    replay.finish(None);
    assert_eq!(replay.field(RECT, false).unwrap(), live);
    let mut raster = RasterTile2D::new(128, 64, PixelFormat::RgbaF32).unwrap();
    replay.merge(&mut raster, [0, 0], false).unwrap();
    for (pixel, alpha) in raster
        .f32_samples()
        .unwrap()
        .as_chunks::<4>()
        .0
        .iter()
        .zip(live.alpha)
    {
        assert!((pixel[3] - alpha).abs() < 1e-6);
    }
}

#[test]
fn an_edge_deferred_to_lift_refreshes_every_covered_tile() {
    let mut preset = BrushPreset::new("Deferred wash");
    preset.set(param::SIZE, 12.0).set(param::HARDNESS, 1.0);
    let mut b = wash();
    b.watercolor.as_mut().unwrap().after_stroke = true;
    b.write_to(&mut preset);
    let (mut paint, points) = stroke(&preset, &b);
    paint.commit(&points, None);
    let live = paint.field(RECT, true).unwrap();
    assert!(live.dark.iter().all(|&d| d == 0.0));
    let _ = paint.take_dirty();
    paint.finish(None);
    let changed = paint.take_dirty();
    for x in [63, 64] {
        assert!(changed.contains(&TileKey::of_pixel(x, 32)));
    }
    let laid = paint.field(RECT, false).unwrap();
    assert!(laid.at(64, 32) < live.at(64, 32) * 0.7);
    assert!(laid.dark.iter().any(|&d| d > 0.1));
}

#[test]
fn wet_pooling_preview_matches_the_merged_mark_on_each_side_of_a_tile() {
    let mut preset = BrushPreset::new("Pooled wash");
    preset.set(param::SIZE, 6.0).set(param::HARDNESS, 1.0);
    preset.mix = Some(Mixing::new(0.7));
    let b = Behaviours {
        pooling: 1.0,
        ..wash()
    };
    b.write_to(&mut preset);
    let (mut wet, points) = stroke(&preset, &b);
    let blank = RasterTile2D::new(128, 64, PixelFormat::RgbaF32).unwrap();
    let ground = RasterBackdrop {
        raster: &blank,
        origin: [0, 0],
    };
    wet.preview(&points, &ground);
    let samples = [(63, 29), (64, 29), (63, 32), (64, 32)];
    let live = samples.map(|(x, y)| wet.wet_pixel(&ground, x, y, false).unwrap());
    assert!(live[2][3] > 0.0 && live[0][3] > live[2][3]);
    wet.commit(&points, Some(&ground));
    wet.finish(Some(&ground));
    let mut result = blank.clone();
    wet.merge(&mut result, [0, 0], false).unwrap();
    for ((x, y), color) in samples.into_iter().zip(live) {
        let i = ((y * 128 + x) * 4) as usize;
        assert_eq!(color, result.f32_samples().unwrap()[i..i + 4]);
    }
}

#[test]
fn scaled_standard_wet_edge_works_without_pooling_and_keeps_fixed_replay() {
    let blank = RasterTile2D::new(128, 64, PixelFormat::RgbaF32).unwrap();
    let ground = RasterBackdrop {
        raster: &blank,
        origin: [0, 0],
    };
    let samples = [(63, 26), (64, 26), (63, 32), (64, 32)];
    for build_up in [false, true] {
        let paint = |settings: &Behaviours| {
            let mut preset = BrushPreset::new("Custom mixing wash");
            preset.set(param::SIZE, 12.0).set(param::HARDNESS, 1.0);
            preset.mix = Some(Mixing::new(0.7));
            preset.build_up = build_up;
            settings.write_to(&mut preset);
            let saved = BrushPreset::from_bytes(&preset.to_bytes()).unwrap();
            let (mut wet, points) = stroke(&saved, &Behaviours::from_preset(&saved));
            wet.preview(&points, &ground);
            let live = samples.map(|(x, y)| wet.wet_pixel(&ground, x, y, false).unwrap());
            wet.commit(&points, Some(&ground));
            let _ = wet.take_dirty();
            wet.finish(Some(&ground));
            let changed = wet.take_dirty();
            let mut result = blank.clone();
            wet.merge(&mut result, [0, 0], false).unwrap();
            (result, live, changed)
        };
        let (plain, raw, _) = paint(&Behaviours::default());
        let (fixed, old, _) = paint(&Behaviours {
            edge_follows_size: false,
            ..wash()
        });
        assert_eq!(raw, old);
        assert!(plain.f32_samples() == fixed.f32_samples());

        let mut settings = wash();
        let (result, live, _) = paint(&settings);
        // On clear paper at full paint load the original alpha is the
        // coverage. Shape it as one field, with no tile boundary.
        let mut expected = Field::empty(RECT);
        let before = plain.f32_samples().unwrap().as_chunks::<4>().0;
        for (alpha, pixel) in expected.alpha.iter_mut().zip(before) {
            *alpha = pixel[3];
        }
        Finish {
            watercolor: settings.effective_watercolor(12.0),
            edge_follows_size: true,
            ..Finish::default()
        }
        .shape(&mut expected);
        let pixels = result.f32_samples().unwrap().as_chunks::<4>().0;
        for (i, &(x, y)) in samples.iter().enumerate() {
            assert_eq!(live[i], pixels[(y * 128 + x) as usize]);
        }
        for (i, pixel) in pixels.iter().enumerate() {
            assert!((pixel[3] - expected.alpha[i]).abs() < 1.0e-5, "pixel {i}");
        }
        for x in 0..2 {
            assert!(live[x][0] < raw[x][0], "edge should darken");
            assert!(live[x][3] > live[x + 2][3], "middle should lighten");
            assert!(live[x + 2][3] > 0.0);
        }

        settings.watercolor.as_mut().unwrap().after_stroke = true;
        let (deferred, preview, changed) = paint(&settings);
        assert_eq!(preview, raw);
        assert!(result.f32_samples() == deferred.f32_samples());
        for x in [63, 64] {
            assert!(changed.contains(&TileKey::of_pixel(x, 32)));
        }
    }
}
