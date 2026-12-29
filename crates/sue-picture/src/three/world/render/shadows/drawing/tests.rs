use super::super::super::Mask;
use super::super::{Cell, EMPTY, FINAL, PREVIEW};
use super::*;
use sue_model::BlendMode;

fn layer<'a>() -> Layer<'a> {
    Layer {
        live: None,
        blend: BlendMode::Normal,
        opacity: 1.,
        offset: [0.; 2],
        mask: None,
        outer: Vec::new(),
        cel: None,
        motion: None,
        affine: None,
        effects: None,
    }
}

fn sheet<'a>(tile: &'a RasterTile2D, layer: &Layer<'_>) -> Sheet<'a> {
    let ink = Ink::Raster(tile);
    let uv = corners(&ink, layer, [tile.width(), tile.height()]).unwrap();
    Sheet {
        ink,
        corners: uv.map(|[x, y]| [x, y, 1.]),
        uv,
    }
}

// A small patch at the center of a larger map with fixed distant casters.
fn patch(cell: f32, phase: f32) -> Map {
    Map {
        axes: Axes::new([0., 0., 1.]),
        origin: [128.5 - (6. + phase) * cell, 128.5 - 6. * cell],
        cell,
        size: [13; 2],
        cells: vec![Cell::CLEAR; 13 * 13],
        extra: Default::default(),
        radius: 0.,
        darken: [1.; 3],
        slopes: Vec::new(),
    }
}

#[test]
fn one_pixel_strokes_keep_their_shadow_during_subpixel_motion() {
    let layer = layer();
    for slope in [0, 1, -1] {
        let mut tile = RasterTile2D::new(256, 256, PixelFormat::Rgba8).unwrap();
        let pixels = tile.bytes_mut().unwrap().as_chunks_mut::<4>().0;
        for y in 0..256 {
            let x = match slope {
                1 => y,
                -1 => 255 - y,
                _ => 128,
            };
            pixels[y * 256 + x] = [0, 0, 0, 255];
        }
        // For the vertical stroke the whole tight quad is just two
        // source pixels wide. Its center can miss every light texel.
        let sheet = sheet(&tile, &layer);
        for side in [FINAL, PREVIEW] {
            for width in [1920., 4096.] {
                let step = width / (side - 1) as f32;
                for i in 0..=32 {
                    let mut map = patch(step, i as f32 / 32.);
                    sheet.cast(&mut map, &layer, 0);
                    // No row may drop out or bloom into a solid band.
                    // Diagonal edges cross the bilinear kernel at different
                    // phases on each row. Also check their mean thickness.
                    let mut total = 0.;
                    for row in map.cells.as_chunks::<13>().0.iter().skip(3).take(7) {
                        let coverage: f32 = row.iter().map(|c| c.blocked(EMPTY, 0.)).sum();
                        let thickness = coverage * step;
                        assert!(
                            (thickness - 1.).abs() < 0.33,
                            "slope {slope}, side {side}, width {width}, phase {i}, thickness {thickness}"
                        );
                        total += thickness;
                    }
                    assert!((total / 7. - 1.).abs() < 0.11);
                }
            }
        }
    }
}

#[test]
fn broad_ink_keeps_opacity_and_a_clear_or_masked_counter_stays_open() {
    let mut tile = RasterTile2D::new(256, 256, PixelFormat::Rgba8).unwrap();
    let mut mask = RasterTile2D::new(256, 256, PixelFormat::Gray8).unwrap();
    let coverage = mask.bytes_mut().unwrap();
    coverage.fill(255);
    for (i, p) in tile
        .bytes_mut()
        .unwrap()
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .enumerate()
    {
        let (x, y) = (i % 256, i / 256);
        let hole = (104..152).contains(&x) && (104..152).contains(&y);
        *p = [255, 0, 255, if hole { 0 } else { 128 }];
        if x >= 164 {
            coverage[i] = 0;
        }
    }
    let mut layer = layer();
    layer.opacity = 0.5;
    layer.mask = Some(Mask {
        tile: &mask,
        offset: [0.; 2],
    });
    let sheet = sheet(&tile, &layer);
    for step in [8., 16.] {
        let mut map = patch(step, 0.25);
        sheet.cast(&mut map, &layer, 0);
        let at = |x: usize| map.cells[6 * 13 + x].blocked(EMPTY, 0.);
        assert!((at(0) - 64. / 255.).abs() < 0.001);
        assert_eq!(at(6), 0.);
        assert_eq!(at(12), 0.);
        assert_eq!(map.cells[6 * 13].blocked(0, 0.), 0.);
    }
}

#[test]
fn tilted_offset_ink_matches_the_full_sampler_and_keeps_center_depth() {
    let mut tile = RasterTile2D::new(256, 256, PixelFormat::Rgba8).unwrap();
    for row in tile
        .bytes_mut()
        .unwrap()
        .as_chunks_mut::<4>()
        .0
        .as_chunks_mut::<256>()
        .0
    {
        row[124..].fill([16, 24, 40, 128]);
    }
    let mut mask = RasterTile2D::new(256, 256, PixelFormat::Gray8).unwrap();
    mask.bytes_mut().unwrap().fill(255);
    let mut layer = layer();
    layer.offset = [7., -9.];
    layer.opacity = 0.5;
    let mut sheet = sheet(&tile, &layer);
    sheet.corners = sheet.uv.map(|[u, v]| {
        let (x, y) = (u - 7. - 128.5, v + 9. - 128.5);
        [128.5 + 0.6 * y, 128.5 - x, 2. + 0.8 * y]
    });
    let mut plain = patch(3., 0.);
    sheet.cast(&mut plain, &layer, 0);
    layer.mask = Some(Mask {
        tile: &mask,
        offset: [0.; 2],
    });
    let mut masked = patch(3., 0.);
    sheet.cast(&mut masked, &layer, 0);
    for (a, b) in plain.cells.iter().zip(&masked.cells) {
        assert_eq!(a.blocked(EMPTY, -100.), b.blocked(EMPTY, -100.));
    }
    let at = |x: usize, y: usize, z| plain.cells[y * 13 + x].blocked(EMPTY, z);
    assert!((at(6, 6, 1.99) - 64. / 255.).abs() < 0.001);
    assert_eq!(at(6, 6, 2.01), 0.);
    assert_eq!(at(6, 9, -100.), 0.);
    assert!((at(7, 6, 5.99) - 64. / 255.).abs() < 0.001);
    assert_eq!(at(7, 6, 6.01), 0.);
}

#[test]
fn a_grazing_sheet_has_a_fixed_work_limit_and_full_size_art_keeps_one_sample() {
    let mut tile = RasterTile2D::new(256, 256, PixelFormat::Rgba8).unwrap();
    tile.bytes_mut().unwrap().fill(255);
    let layer = layer();
    let mut sheet = sheet(&tile, &layer);
    let mut map = patch(1., 0.);
    assert!(footprint::Filter::new(&sheet, &map, &layer).is_none());
    map.origin = [0.; 2];
    for p in &mut sheet.corners {
        p[0] *= 1e-9;
    }
    let filter = footprint::Filter::new(&sheet, &map, &layer).unwrap();
    let mut visits = 0;
    filter.cast(&sheet, &mut map, &layer, 0, |_| {
        visits += 1;
        1.
    });
    assert!(visits > 0 && visits <= 17 * map.cells.len());
}
