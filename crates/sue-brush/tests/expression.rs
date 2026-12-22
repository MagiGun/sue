//! Stylus motion through the live brush, including its committed pixels.

use sue_brush::input::{Device, Kind, Pipeline, Sample, Settings, StrokeResponse};
use sue_brush::worker::{Brush, Stroke};
use sue_core::{EntityId, PixelFormat, RasterTile2D};
use sue_model::BrushPreset;
use sue_model::brush::{Binding, BrushRegistry, Taper, input, param};

fn line(speed: f64) -> Vec<Sample> {
    (0..=40)
        .map(|i| {
            let kind = if i == 0 { Kind::Down } else { Kind::Move };
            Sample::new(
                kind,
                [20.0 + 5.0 * i as f32, 60.0],
                f64::from(i) * 5.0 / speed,
            )
            .pressing(0.4)
        })
        .collect()
}

fn draw(preset: &BrushPreset, packets: &[Sample], frame: usize) -> (u16, RasterTile2D) {
    let brush = Brush::new(preset.clone(), [0.2, 0.4, 0.6]);
    let mut stroke = Stroke::new(&brush, Settings::new(Device::Pen), 1);
    for chunk in packets.chunks(frame) {
        let mut queue = chunk.iter().copied().collect();
        stroke.update(&mut queue, None, None).unwrap();
    }
    let preview = stroke.live().coverage(218, 60);
    let last = packets.last().unwrap();
    let up = Sample::new(Kind::Up, last.pos, last.time + 0.005);
    stroke.update(&mut [up].into(), None, None).unwrap();
    let mut raster = RasterTile2D::new(240, 120, PixelFormat::Rgba8).unwrap();
    stroke
        .commit(&mut raster, [0, 0], EntityId::new(), "Ink")
        .unwrap();
    (preview, raster)
}

fn alpha(raster: &RasterTile2D, x: usize, y: usize) -> u8 {
    raster.bytes().unwrap()[(y * 240 + x) * 4 + 3]
}

fn pen() -> BrushPreset {
    let mut preset = BrushPreset::new("Pen");
    preset.set(param::SIZE, 30.0).set(param::HARDNESS, 1.0);
    preset
        .dynamics
        .push(Binding::new(param::SIZE, input::PRESSURE));
    preset
}

#[test]
fn corrected_velocity_follows_a_reversal_without_counting_packet_jitter() {
    let last = |correct_velocity: bool, steps: usize, reach: f32| {
        let mut preset = pen();
        preset
            .dynamics
            .push(Binding::new(param::OPACITY, input::SPEED));
        StrokeResponse {
            correct_velocity,
            full_speed: 1000.0,
            ..StrokeResponse::default()
        }
        .write_to(&mut preset);
        let mut pipeline = Pipeline::new(
            &preset,
            &BrushRegistry::standard(),
            Settings::new(Device::Pen),
        );
        for i in 0..=steps {
            let t = i as f32 / steps as f32;
            let x = reach * (1.0 - (2.0 * t - 1.0).abs());
            let kind = if i == 0 { Kind::Down } else { Kind::Move };
            pipeline.push(Sample::new(kind, [x, 20.0], 0.03 * f64::from(t)).pressing(0.4));
        }
        pipeline.points().pop().unwrap().opacity
    };
    assert!(last(false, 4, 15.0) < 0.01);
    for steps in [4, 8, 16] {
        assert!(last(true, steps, 15.0) > 0.99);
        assert!(last(true, steps, 0.7) < 0.01);
    }
}

#[test]
fn speed_and_pressure_both_drive_the_width_and_ink_in_the_layer() {
    let mut preset = pen();
    preset.dynamics.extend([
        Binding::new(param::SIZE, input::SPEED).range(0.2, 1.0),
        Binding::new(param::OPACITY, input::SPEED).range(0.2, 1.0),
    ]);
    let packets = line(1000.0);
    let (_, normal) = draw(&preset, &packets, 8);
    StrokeResponse {
        full_speed: 1000.0,
        correct_velocity: true,
        ..StrokeResponse::default()
    }
    .write_to(&mut preset);
    let (_, fast) = draw(&preset, &packets, 1);
    let (_, slow) = draw(&preset, &line(250.0), 7);
    let width = |layer| (0..120).filter(|&y| alpha(layer, 120, y) > 8).count();
    assert!(width(&slow) < width(&normal) && width(&normal) < width(&fast));
    assert!(
        (11..=14).contains(&width(&fast)),
        "still limited by pressure"
    );
    assert!(alpha(&slow, 120, 60) < alpha(&normal, 120, 60));
    assert!(alpha(&normal, 120, 60) < alpha(&fast, 120, 60));
    let back = BrushPreset::from_bytes(&preset.to_bytes()).unwrap();
    let (_, restored) = draw(&back, &packets, 13);
    assert!(fast.bytes() == restored.bytes());
}

#[test]
fn lift_can_keep_the_last_contact_even_between_curve_samples() {
    let end = |hold_lift, stabilization, x| {
        let mut preset = pen();
        preset.input.stabilization = stabilization;
        StrokeResponse {
            hold_lift,
            ..StrokeResponse::default()
        }
        .write_to(&mut preset);
        let mut pipeline = Pipeline::new(
            &preset,
            &BrushRegistry::standard(),
            Settings::new(Device::Pen),
        );
        pipeline.push_all(&line(500.0));
        pipeline.push(Sample::new(Kind::Up, [x, 60.0], 0.405));
        pipeline.committed().last().unwrap().clone()
    };
    // 200 pixels is not a multiple of the brush's 1.5 pixel step.
    assert!(end(false, 0, 220.0).pressure < 0.01);
    for level in [0, 85] {
        for x in [220.0, 224.0] {
            let point = end(true, level, x);
            assert!((point.pressure - 0.4).abs() < 0.01);
            assert!((point.size - 12.0).abs() < 0.05);
        }
    }
}

#[test]
fn independent_taper_minima_keep_a_share_of_the_actual_pressure() {
    let mut preset = pen();
    preset.taper = Taper {
        start: 40.0,
        end: 40.0,
        opacity: true,
        ..Taper::default()
    };
    let packets = line(500.0);
    let (_, pointed) = draw(&preset, &packets, 4);
    let response = StrokeResponse {
        size_min: 0.5,
        opacity_min: 0.8,
        density_min: Some(0.25),
        ..StrokeResponse::default()
    };
    response.write_to(&mut preset);
    let mut pipeline = Pipeline::new(
        &preset,
        &BrushRegistry::standard(),
        Settings::new(Device::Pen),
    );
    pipeline.push_all(&packets);
    let first = &pipeline.committed()[0];
    assert!((first.size - 6.0).abs() < 0.01);
    assert!((first.opacity - 0.8).abs() < 0.01);
    assert!((first.density - 0.25).abs() < 0.01);
    let (_, retained) = draw(&preset, &packets, 3);
    assert_eq!(alpha(&pointed, 18, 60), 0);
    assert!(alpha(&retained, 18, 60) > 20);
    assert_eq!(alpha(&retained, 120, 60), alpha(&pointed, 120, 60));
    StrokeResponse::default().write_to(&mut preset);
    assert!(preset.extra.is_empty());
}

#[test]
fn stroke_preview_closes_the_gap_without_changing_a_single_final_pixel() {
    let mut preset = pen();
    preset.input.stabilization = 75;
    let packets = line(800.0);
    let (lagged, original) = draw(&preset, &packets, 11);
    StrokeResponse {
        stroke_preview: true,
        ..StrokeResponse::default()
    }
    .write_to(&mut preset);
    let (shown, with_preview) = draw(&preset, &packets, 5);
    assert_eq!(lagged, 0);
    assert!(shown > 0);
    assert!(original.bytes() == with_preview.bytes());
}
