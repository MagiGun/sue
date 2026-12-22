//! Broad tips through the same input pipeline and dabs used by the canvas.

use sue_brush::input::{Device, Kind, Sample, Settings};
use sue_brush::paint::{Colors, Resources};
use sue_brush::replay::{self, StoredStroke};
use sue_core::{PixelFormat, RasterTile2D};
use sue_io::brushes;
use sue_model::BrushPreset;
use sue_model::brush::{Binding, Spacing, input, param};
use sue_picture::tools::brush_rows::{PresetRows, ThicknessSource};

fn nib(source: ThicknessSource) -> BrushPreset {
    let (name, base, end) = match source {
        ThicknessSource::Tilt => ("Side of the pencil", 1.0, 0.2),
        ThicknessSource::Pressure => ("Flexible marker", 0.15, 1.0),
        ThicknessSource::Speed => ("Mouse chisel", 1.0, 0.2),
        _ => unreachable!(),
    };
    let mut preset = BrushPreset::new(name);
    preset.spacing = Spacing::Ratio;
    preset.set(param::SIZE, 42.0).set(param::SPACING, 0.04);
    if source == ThicknessSource::Tilt {
        preset.dynamics.push(
            Binding::new(param::ANGLE, input::TILT_DIRECTION)
                .range(0.0, 360.0)
                .added(),
        );
    }
    let mut rows = PresetRows::of_preset(&preset);
    rows.thickness = base;
    assert!(rows.thickness_by.set(source, base, end));
    rows.apply(&mut preset, 0.04);
    preset
}

fn trace(
    device: Device,
    duration: f64,
    motion: impl Fn(f32) -> ([f32; 2], f32, [f32; 2]),
) -> StoredStroke {
    let colors = Colors {
        main: [0.12, 0.21, 0.36],
        sub: [1.0; 3],
    };
    let mut stroke = StoredStroke::new(
        replay::ENGINE,
        [0; 32],
        &Settings::new(device),
        colors,
        Vec::new(),
    );
    for i in 0..=120 {
        let t = i as f32 / 120.0;
        let (pos, pressure, tilt) = motion(t);
        let kind = if i == 0 { Kind::Down } else { Kind::Move };
        let mut sample = Sample::new(kind, pos, f64::from(t) * duration);
        if matches!(device, Device::Pen) {
            sample.pressure = Some(pressure);
            sample.tilt = Some(tilt);
        }
        stroke.samples.push(sample);
    }
    let last = stroke.samples.last().unwrap();
    stroke
        .samples
        .push(Sample::new(Kind::Up, last.pos, duration + 0.004));
    stroke
}

fn draw(preset: &BrushPreset, stroke: &StoredStroke, canvas: &mut RasterTile2D) {
    replay::paint(stroke, preset, Resources::default(), canvas, [0; 2], false).unwrap();
}

fn straight(device: Device, duration: f64, pressure: f32, tilt: [f32; 2]) -> StoredStroke {
    trace(device, duration, |t| {
        ([32.0 + t * 192.0, 40.0], pressure, tilt)
    })
}

fn pixels(preset: &BrushPreset, stroke: &StoredStroke) -> Vec<u8> {
    let mut canvas = RasterTile2D::new(256, 80, PixelFormat::Rgba8).unwrap();
    draw(preset, stroke, &mut canvas);
    canvas.bytes().unwrap().to_vec()
}

/// The transverse width of the painted line once the input has settled.
fn width(preset: &BrushPreset, stroke: &StoredStroke) -> usize {
    pixels(preset, stroke)
        .as_chunks::<{ 256 * 4 }>()
        .0
        .iter()
        .filter(|row| row[128 * 4 + 3] > 64)
        .count()
}

#[test]
fn nib_lean_flattens_a_round_tip_and_rotates_its_long_axis() {
    let brush = nib(ThicknessSource::Tilt);
    let transverse = |tilt| width(&brush, &straight(Device::Pen, 0.4, 1.0, tilt));
    let upright = transverse([0.0, 0.0]);
    let thin = transverse([1.0, 0.0]);
    let turned = transverse([0.0, 1.0]);
    assert!(
        upright > 32 && (5..=14).contains(&thin) && turned > 32,
        "upright {upright}, leaning across {thin}, turned {turned}"
    );
    let mouse = straight(Device::MOUSE, 0.08, 0.0, [0.0; 2]);
    assert_eq!(width(&brush, &mouse), upright, "no implicit mouse tilt");
}

#[test]
fn nib_pressure_can_widen_and_mouse_speed_can_narrow_a_stroke() {
    let pressure = nib(ThicknessSource::Pressure);
    let force = |p| width(&pressure, &straight(Device::Pen, 0.4, p, [0.0; 2]));
    assert!(force(1.0) > 2 * force(0.1));
    let speed = nib(ThicknessSource::Speed);
    let mouse = |seconds| width(&speed, &straight(Device::MOUSE, seconds, 0.0, [0.0; 2]));
    assert!(mouse(1.2) > 2 * mouse(0.08));
}

#[test]
fn nib_saved_strokes_replay_exactly_and_fixed_brushes_ignore_tilt() {
    let sweep = trace(Device::Pen, 0.38, |t| {
        ([32.0 + t * 192.0, 40.0], 0.9, [t, 0.0])
    });
    let brush = nib(ThicknessSource::Tilt);
    let loaded = BrushPreset::from_bytes(&brush.to_bytes()).unwrap();
    let restored = StoredStroke::from_bytes(&sweep.to_bytes()).unwrap();
    assert!(pixels(&brush, &sweep) == pixels(&loaded, &restored));
    let mut fixed = BrushPreset::new("Unmodified round pen");
    fixed.set(param::SIZE, 42.0);
    let old = pixels(&fixed, &sweep);
    let rows = PresetRows::of_preset(&fixed);
    assert!(!rows.directional());
    rows.apply(&mut fixed, 0.04);
    assert!(pixels(&fixed, &sweep) == old);
    assert!(pixels(&fixed, &straight(Device::Pen, 0.38, 0.9, [0.0; 2])) == old);
}

#[test]
fn nib_samples_return_from_sues_sub_tool_import_with_their_bindings() {
    for source in [
        ThicknessSource::Tilt,
        ThicknessSource::Pressure,
        ThicknessSource::Speed,
    ] {
        let original = nib(source);
        let bytes = brushes::sut::export(&original, &|_| None).unwrap();
        let imported = brushes::read("Sample.sut", &bytes)
            .unwrap()
            .remove(0)
            .preset
            .unwrap();
        assert_eq!(
            PresetRows::of_preset(&imported).thickness_by.source(),
            source
        );
        assert!(
            original
                .bindings(param::ASPECT)
                .eq(imported.bindings(param::ASPECT))
        );
        assert!(
            original
                .bindings(param::ANGLE)
                .eq(imported.bindings(param::ANGLE))
        );
    }
}

/// Set SUE_NIB_DIR to a temporary output directory. The four rows show
/// leaning, turning, varying pressure and accelerating with a mouse.
#[test]
#[ignore = "writes a PNG and three .sut examples to SUE_NIB_DIR"]
fn nib_sheet() {
    let dir = std::path::PathBuf::from(std::env::var_os("SUE_NIB_DIR").expect("set SUE_NIB_DIR"));
    let mut canvas = RasterTile2D::new(900, 384, PixelFormat::Rgba8).unwrap();
    canvas.bytes_mut().unwrap().fill(255);
    let tilt = nib(ThicknessSource::Tilt);
    let pressure = nib(ThicknessSource::Pressure);
    let speed = nib(ThicknessSource::Speed);
    for (row, preset) in [&tilt, &tilt, &pressure, &speed].into_iter().enumerate() {
        let device = if row == 3 { Device::MOUSE } else { Device::Pen };
        let mut stroke = trace(device, 0.64, |t| {
            let wave = sue_brush::math::sin(t * std::f32::consts::PI);
            let s = if row == 3 { t * t } else { t };
            let y =
                48.0 + row as f32 * 96.0 + 12.0 * sue_brush::math::sin(s * std::f32::consts::TAU);
            let (sin, cos) = sue_brush::math::sin_cos(t * std::f32::consts::PI);
            let lean = if row == 1 { [cos, sin] } else { [wave, 0.0] };
            ([40.0 + 820.0 * s, y], 0.06 + 0.94 * wave, lean)
        });
        stroke.colors.main = [
            [0.12, 0.21, 0.36],
            [0.08, 0.46, 0.43],
            [0.69, 0.22, 0.12],
            [0.39, 0.19, 0.55],
        ][row];
        draw(preset, &stroke, &mut canvas);
    }
    let png =
        sue_io::encode_png_rgba(canvas.width(), canvas.height(), canvas.bytes().unwrap()).unwrap();
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("nib-sheet.png"), png).unwrap();
    for preset in [tilt, pressure, speed] {
        let bytes = brushes::sut::export(&preset, &|_| None).unwrap();
        std::fs::write(dir.join(format!("{}.sut", preset.name)), bytes).unwrap();
    }
}
