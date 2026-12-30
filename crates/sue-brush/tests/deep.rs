//! Strokes on a layer of 16 bits a channel: every kind of brush lays the
//! same paint it lays on 8 bits, to the rounding, with the steps between
//! kept, and the edit undoes exactly.

use std::collections::{BTreeSet, VecDeque};

use sue_brush::input::{Device, Kind, Sample, Settings};
use sue_brush::worker::{Brush, Canvas, Stroke};
use sue_core::{
    Arena, ComponentData, ComponentKind, EntityId, PixelFormat, RasterTile2D, ReversibleTransaction,
};
use sue_model::brush::param;

const W: u32 = 700;
const H: u32 = 300;

/// Paper gray over the left, a soft slope of color over the right, clear
/// at the bottom.
fn layer(deep: bool) -> RasterTile2D {
    let mut samples = Vec::new();
    for y in 0..H {
        for x in 0..W {
            let level = 20_000 + x * 11;
            samples.extend(if y > 220 {
                [0, 0, 0, 0]
            } else if x < 200 {
                [40_000, 40_000, 40_000, 65_535]
            } else {
                [level as u16, 30_000, (60_000 - level) as u16, 60_000]
            });
        }
    }
    let mut raster = RasterTile2D::from_samples16(W, H, PixelFormat::Rgba8, &samples).unwrap();
    raster.set_deep(deep);
    raster
}

fn stroke(id: &str, size: f32, snapshot: &RasterTile2D) -> Stroke {
    let mut preset = sue_brush::presets::find(id).expect(id);
    preset.set(param::SIZE, size);
    let brush = Brush::new(preset, [0.8, 0.35, 0.1]);
    let mut settings = Settings::new(Device::Pen);
    settings.seed = 11;
    let canvas = Canvas {
        snapshot: Some(snapshot.clone()),
        ..Canvas::default()
    };
    let mut stroke = Stroke::on(&brush, settings, 2, canvas);
    let mut queue: VecDeque<Sample> = (0..=90)
        .map(|i| {
            let t = f64::from(i) / 90.0;
            let at = [80.0 + 540.0 * t, 150.0 + 70.0 * (t * 7.0).sin()];
            let kind = if i == 0 { Kind::Down } else { Kind::Move };
            Sample::new(kind, [at[0] as f32, at[1] as f32], 1.0 + t).pressing(0.6)
        })
        .collect();
    let last = queue[queue.len() - 1];
    queue.push_back(Sample::new(Kind::Up, last.pos, last.time + 0.005));
    stroke.update(&mut queue, None, None).unwrap();
    stroke
}

fn raster(arena: &Arena, id: EntityId) -> &RasterTile2D {
    arena
        .get_by_id(id)
        .unwrap()
        .component(ComponentKind::RasterTile2D)
        .and_then(ComponentData::as_raster)
        .unwrap()
}

/// The layer after a stroke, and the most any byte differs from it when
/// the same stroke is merged straight into the raster.
fn painted(id: &str, size: f32, deep: bool) -> RasterTile2D {
    let source = layer(deep);
    let mut arena = Arena::new();
    let handle = arena.spawn("layer", source.clone());
    let layer = arena.get(handle).unwrap().id();
    let mut stroke = stroke(id, size, &source);
    let mut direct = source.clone();
    stroke.commit(&mut direct, [0, 0], layer, "Stroke").unwrap();
    stroke.prepare(&source, layer, "Stroke");
    let mut edit = stroke.take_edit().unwrap().unwrap();
    assert!(!edit.is_empty(), "{id} laid nothing");
    assert!(
        edit.patches()
            .iter()
            .all(|patch| patch.fine.is_some() == deep)
    );
    edit.apply(&mut arena).unwrap();
    let after = raster(&arena, layer).clone();
    assert_eq!(after, direct, "{id}: prepared as merged");
    edit.revert(&mut arena).unwrap();
    assert_eq!(raster(&arena, layer), &source, "{id}: undo");
    edit.apply(&mut arena).unwrap();
    assert_eq!(raster(&arena, layer), &after, "{id}: redo");
    after
}

#[test]
fn every_kind_of_brush_paints_16_bits() {
    for (id, size) in [
        ("sue.pen.g_pen", 30.0),
        ("sue.airbrush.soft", 160.0),
        ("sue.airbrush.spray", 160.0),
        ("sue.pencil.pencil", 40.0),
        ("sue.brush.round_watercolor", 60.0),
        ("sue.brush.gouache", 60.0),
        ("sue.brush.oil_paint", 60.0),
        ("sue.blend.blend", 80.0),
        ("sue.eraser.soft", 120.0),
        ("sue.eraser.kneaded", 120.0),
    ] {
        let eight = painted(id, size, false);
        let deep = painted(id, size, true);
        assert!(eight.fine().is_none());
        // The same paint: a mixing brush reads its 8-bit layer rounded at
        // each dab, so it may land a step or two away.
        let (a, b) = (eight.bytes().unwrap(), deep.bytes().unwrap());
        let mut off = 0;
        for (pixel, (x, y)) in a.iter().zip(b).enumerate() {
            // Where next to nothing is laid the color is mostly rounding.
            if a[pixel / 4 * 4 + 3] > 40 {
                off = off.max(x.abs_diff(*y));
            }
        }
        assert!(off <= 3, "{id} is {off} levels away from its 8-bit look");
        assert!(deep.fine().unwrap().iter().any(|part| *part != 0), "{id}");
    }
}

#[test]
fn a_soft_airbrush_has_no_steps_on_16_bits() {
    // One wide faint dab on white, along the row through its center.
    let count = |deep: bool| {
        let mut source =
            RasterTile2D::from_bytes(W, H, PixelFormat::Rgba8, vec![255; (W * H * 4) as usize])
                .unwrap();
        source.set_deep(deep);
        let id = EntityId::from_u128(4);
        let mut edit = stroke("sue.airbrush.soft", 280.0, &source);
        let mut after = source.clone();
        edit.commit(&mut after, [0, 0], id, "Stroke").unwrap();
        edit.let_go_of_layer();
        let samples = after.samples16().unwrap();
        let levels: BTreeSet<u16> = (0..W * H)
            .map(|pixel| samples[pixel as usize * 4 + 2])
            .collect();
        levels.len()
    };
    let (eight, deep) = (count(false), count(true));
    println!("levels of blue in a soft airbrush stroke: {eight} on 8 bits, {deep} on 16");
    assert!(eight <= 256);
    assert!(deep > eight * 20, "{deep} levels against {eight}");
}
