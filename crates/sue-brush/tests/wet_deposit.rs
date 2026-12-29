//! A recorded stroke crosses the old paper tile boundaries more than
//! twice. Exercise both watercolor finishing and the wet canvas merge.

use std::sync::Arc;
use sue_brush::input::{Device, Kind, Sample, Settings};
use sue_brush::paint::{Behaviours, Colors, PaperChoice, Resources};
use sue_brush::replay::{self, ENGINE, Recorder, StoredStroke};
use sue_brush::texture::Paper;
use sue_core::{PixelFormat, RasterTile2D};
use sue_model::{BrushPreset, brush::param};

fn line(seed: u64) -> StoredStroke {
    let mut pen = Settings::new(Device::Pen);
    pen.seed = seed;
    let colors = Colors {
        main: [0.12, 0.25, 0.4],
        sub: [1.; 3],
    };
    let mut recorder = Recorder::new(ENGINE, [1; 32], &pen, colors, Vec::new());
    for i in 0..=112 {
        let kind = if i == 0 { Kind::Down } else { Kind::Move };
        let p = [16. + 8. * i as f32, 32.];
        recorder.take(Sample::new(kind, p, f64::from(i) / 120.).pressing(0.94));
    }
    recorder.take(Sample::new(Kind::Up, [912., 32.], 0.94));
    recorder.finish()
}

fn draw(preset: &BrushPreset, stroke: &StoredStroke) -> RasterTile2D {
    let texture = Behaviours::from_preset(preset).texture.unwrap();
    let PaperChoice::Builtin(name) = texture.paper else {
        panic!("expected a built-in sheet")
    };
    let resources = Resources {
        paper: Some(Arc::new(Paper::builtin(&name).unwrap())),
        ..Default::default()
    };
    let mut raster = RasterTile2D::new(928, 64, PixelFormat::Rgba8).unwrap();
    replay::paint(stroke, preset, resources, &mut raster, [0, 0], false).unwrap();
    raster
}

fn center(pixels: &RasterTile2D) -> impl Iterator<Item = u8> + '_ {
    pixels
        .bytes()
        .unwrap()
        .as_chunks::<4>()
        .0
        .iter()
        .enumerate()
        .filter(|(i, _)| (30..34).contains(&(i / 928)) && (80..848).contains(&(i % 928)))
        .map(|(_, pixel)| pixel[3])
}

#[test]
fn the_same_paint_varies_on_the_next_press_and_replays_from_bytes() {
    let first = line(101);
    let replay = StoredStroke::from_bytes(&first.to_bytes()).unwrap();
    let other = line(307);
    for (id, diameter) in [
        ("round_watercolor", 24.),
        ("flat_watercolor", 52.),
        ("wet_wash", 40.),
        ("oil_paint", 24.),
        ("thick_oil_paint", 52.),
    ] {
        let mut preset = sue_brush::presets::find(&format!("sue.brush.{id}")).unwrap();
        let mut brush = Behaviours::from_preset(&preset);
        let settings = &mut brush.texture.as_mut().unwrap().settings;
        settings.follow_size = true;
        settings.vary_stroke = true;
        brush.write_to(&mut preset);
        preset.set(param::SIZE, diameter);
        let a = draw(&preset, &first);
        preset.id.clear();
        preset.name = "Saved paint".into();
        let saved = BrushPreset::from_bytes(&preset.to_bytes()).unwrap();
        assert!(a.bytes() == draw(&saved, &replay).bytes(), "{id} replay");
        let b = draw(&saved, &other);
        let difference = center(&a)
            .zip(center(&b))
            .map(|(x, y)| f32::from(x.abs_diff(y)))
            .sum::<f32>()
            / center(&a).count() as f32;
        eprintln!("{id} {diameter}px, mean alpha change on a new stroke {difference:.2}");
        assert!(difference > 1., "{id} did not visibly change");
    }
}
