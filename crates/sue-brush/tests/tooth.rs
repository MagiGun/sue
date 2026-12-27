//! Test the material independently of a studio's picture tips. Each
//! pair uses matching tips and a real recorded stroke.

use std::sync::Arc;

use sue_brush::input::{Device, Kind, Sample, Settings};
use sue_brush::paint::{Behaviours, Colors, Resources, field};
use sue_brush::replay::{self, ENGINE, Recorder, StoredStroke};
use sue_brush::texture::{DryMedium, Paper};
use sue_core::{PixelFormat, RasterTile2D};
use sue_model::BrushPreset;
use sue_model::brush::{TipSource, param};

fn stroke(seed: u64, pressure: f32) -> StoredStroke {
    let mut settings = Settings::new(Device::Pen);
    settings.seed = seed;
    let colors = Colors {
        main: [0.0; 3],
        sub: [1.0; 3],
    };
    let mut recorder = Recorder::new(ENGINE, [1; 32], &settings, colors, Vec::new());
    for i in 0..=56 {
        let kind = if i == 0 { Kind::Down } else { Kind::Move };
        let point = [16.0 + i as f32 * 4.0, 32.0];
        recorder.take(Sample {
            pressure: Some(pressure),
            ..Sample::new(kind, point, f64::from(i) / 120.0)
        });
    }
    recorder.take(Sample::new(Kind::Up, [240.0, 32.0], 0.47));
    recorder.finish()
}

fn paint(preset: &BrushPreset, stroke: &StoredStroke) -> Vec<u8> {
    let resources = Resources {
        paper: Some(Arc::new(Paper::builtin("grain").unwrap())),
        ..Resources::default()
    };
    let mut raster = RasterTile2D::new(256, 64, PixelFormat::Rgba8).unwrap();
    replay::paint(stroke, preset, resources, &mut raster, [0, 0], false).unwrap();
    raster
        .bytes()
        .unwrap()
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p| p[3])
        .collect()
}

// Keep changes in the tip rim and taper out of the measurements.
fn center(pixels: &[u8]) -> impl Iterator<Item = u8> + '_ {
    pixels
        .as_chunks::<256>()
        .0
        .iter()
        .skip(29)
        .take(6)
        .flat_map(|row| row[56..200].iter().copied())
}

fn mean(pixels: &[u8]) -> f32 {
    center(pixels).map(f32::from).sum::<f32>() / center(pixels).count() as f32
}

fn difference(a: &[u8], b: &[u8]) -> f32 {
    center(a)
        .zip(center(b))
        .map(|(x, y)| f32::from(x.abs_diff(y)))
        .sum::<f32>()
        / center(a).count() as f32
}

#[test]
fn all_six_materials_respond_to_pressure_and_replay_from_stored_bytes() {
    let firm = stroke(101, 0.94);
    let replay = StoredStroke::from_bytes(&firm.to_bytes()).unwrap();
    let light = stroke(101, 0.24);
    let other = stroke(307, 0.94);
    for (id, medium) in [
        ("pencil", DryMedium::Graphite),
        ("mechanical_pencil", DryMedium::Mechanical),
        ("charcoal", DryMedium::Charcoal),
        ("crayon", DryMedium::Crayon),
        ("pastel", DryMedium::Pastel),
        ("chalk", DryMedium::Chalk),
    ] {
        let mut preset = sue_brush::presets::find(&format!("sue.pencil.{id}")).unwrap();
        preset.set(param::SIZE, 24.0);
        preset.tip = TipSource::Round;
        let mark = paint(&preset, &firm);
        // A stored line needs no name or lookup in today's catalog.
        preset.id.clear();
        preset.name = "Renamed".into();
        let saved = BrushPreset::from_bytes(&preset.to_bytes()).unwrap();
        assert_eq!(Behaviours::from_preset(&saved).dry_medium, Some(medium));
        assert!(paint(&saved, &replay) == mark, "{id} replay");
        let faint = mean(&paint(&saved, &light));
        let solid = mean(&mark);
        let fresh = difference(&mark, &paint(&saved, &other));
        // Use the very same scale, seed, pressure and tip as the new
        // brush, with only the material tag absent.
        preset.extra.retain(|(key, _)| key != field::DRY_MEDIUM);
        let old = paint(&preset, &firm);
        let changed = difference(&mark, &old);
        eprintln!(
            "{id} alpha {faint:.1} to {solid:.1}, new stroke difference {fresh:.1}, material difference {changed:.1}"
        );
        assert!(solid > faint + 15.0, "{id} pressure");
        assert!(fresh > 4.0 && changed > 4.0, "{id} center");
    }
}

#[test]
fn a_saved_untagged_pencil_overrides_the_new_factory_default() {
    let mut base = sue_brush::presets::find("sue.pencil.pencil").unwrap();
    let mut old = base.clone();
    old.extra.retain(|(key, _)| key != field::DRY_MEDIUM);
    let saved = Behaviours::from_preset(&old);
    assert!(saved.dry_medium.is_none());
    saved.write_to(&mut base);
    assert!(base.extra(field::DRY_MEDIUM).is_none());
    let press = stroke(42, 0.65);
    assert!(paint(&base, &press) == paint(&old, &press));
    base.extra
        .push((field::DRY_MEDIUM.into(), b"unknown".to_vec()));
    Behaviours::from_preset(&base).write_to(&mut base);
    assert_eq!(base.extra(field::DRY_MEDIUM), Some(b"unknown".as_slice()));
    assert!(paint(&base, &press) == paint(&old, &press));
}
