//! Compare the four adjacent RGBA8 reads with the scalar sampler, including
//! the bits which can round differently after another layer is composited.

use std::sync::Arc;

use super::{Cow, EntityId, Layer, LayerStyle, LiveStroke, PixelFormat, RasterTile2D, Source};
use crate::composite::rows::pixel;
use sue_model::BlendMode;

fn image(w: u32, h: u32) -> RasterTile2D {
    let mut tile = RasterTile2D::new(w, h, PixelFormat::Rgba8).unwrap();
    for (i, p) in tile
        .bytes_mut()
        .unwrap()
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .enumerate()
    {
        // Transparent pixels have color, including whole transparent quads.
        let a = [0, 0, 0, 1, 34, 126, 127, 128, 229, 254, 255, 255][i % 12];
        *p = [(i * 13) as u8, (i * 87) as u8, (i * 31 + 41) as u8, a];
    }
    tile
}

fn warped(tile: &RasterTile2D, offset: [i64; 2], matrix: [f32; 6]) -> Layer<'_> {
    let source = Source::Raster {
        raster: Cow::Borrowed(tile),
        offset,
    };
    let mut layer = Layer::new(
        source,
        LayerStyle {
            offset,
            ..Default::default()
        },
    );
    layer.warp = Some(matrix);
    layer
}

// Original scalar calculation, keeping the exact order of operations.
fn scalar(layer: &Layer<'_>, x: u32, y: u32) -> [f32; 4] {
    let [a, b, c, d, e, f] = layer.warp.unwrap();
    let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
    let (wx, wy) = (a * px + b * py + e - 0.5, c * px + d * py + f - 0.5);
    let (x0, y0) = (wx.floor(), wy.floor());
    let (tx, ty) = (wx - x0, wy - y0);
    let mut sum = [0.0_f32; 4];
    for (dx, dy, weight) in [
        (0, 0, (1.0 - tx) * (1.0 - ty)),
        (1, 0, tx * (1.0 - ty)),
        (0, 1, (1.0 - tx) * ty),
        (1, 1, tx * ty),
    ] {
        let p = layer.texel(x0 as i64 + dx, y0 as i64 + dy);
        for channel in 0..3 {
            sum[channel] += p[channel] * p[3] * weight;
        }
        sum[3] += p[3] * weight;
    }
    if sum[3] <= 0.0 {
        return [0.0; 4];
    }
    [
        sum[0] / sum[3],
        sum[1] / sum[3],
        sum[2] / sum[3],
        sum[3].min(1.0),
    ]
}

#[test]
fn warped_rgba8_matches_scalar_at_edges_and_inside() {
    for (w, h) in [(1, 1), (1, 13), (17, 1), (2, 2), (24, 17), (29, 19)] {
        let tile = image(w, h);
        for matrix in [
            [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
            [1.0, 0.0, 0.0, 1.0, -4.75, 1.375],
            [0.8695652, 0.0, 0.0, 0.8695652, 5.34, -3.6],
            [-1.0, 0.0, 0.0, 1.0, 19.5, 0.5],
            [0.825, -0.421, 0.421, 0.825, 1.12, -5.075],
        ] {
            for offset in [[0, 0], [-4, 3], [2, -1]] {
                let layer = warped(&tile, offset, matrix);
                for y in 0..24 {
                    for x in 0..38 {
                        assert_eq!(
                            layer.sample(x, y).map(f32::to_bits),
                            scalar(&layer, x, y).map(f32::to_bits),
                            "{w}x{h} {matrix:?} {offset:?} at {x},{y}"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn grayscale_and_float_keep_the_scalar_path() {
    let gray = RasterTile2D::from_bytes(2, 2, PixelFormat::Gray8, vec![255, 178, 0, 7]).unwrap();
    let hdr = RasterTile2D::from_f32(
        2,
        2,
        vec![
            1.5, -0.1, 0.2, 0.4, 0.3, 1.0, 0.1, 0.0, 0.1, 0.35, 0.18, 0.99, 0.5, 0.5, 0.5, 1.0,
        ],
    )
    .unwrap();
    for tile in [&gray, &hdr] {
        let layer = warped(tile, [0, 0], [1.0, 0.0, 0.0, 1.0, 0.27, 0.81]);
        assert_eq!(
            layer.sample(0, 0).map(f32::to_bits),
            scalar(&layer, 0, 0).map(f32::to_bits)
        );
    }
}

// An unchanged live stroke forces the ordinary texel path for the reference stack.
#[derive(Debug)]
struct Stroke(Option<[f32; 4]>);

impl LiveStroke for Stroke {
    fn layer(&self) -> EntityId {
        EntityId::NIL
    }
    fn bounds(&self) -> Option<[i64; 4]> {
        self.0.map(|_| [0, 0, 24, 17])
    }
    fn over(&self, _: i64, _: i64, under: [f32; 4]) -> [f32; 4] {
        self.0.unwrap_or(under)
    }
}

#[test]
fn live_stroke_covers_a_clear_quad() {
    let tile = image(24, 17);
    let mut layer = warped(&tile, [0, 0], [1.0, 0.0, 0.0, 1.0, 0.5, 0.5]);
    assert_eq!(layer.sample(0, 0).map(f32::to_bits), [0; 4]);
    layer.live = Some(Arc::new(Stroke(Some([1.0, 0.0, 0.0, 1.0]))));
    assert_eq!(
        layer.sample(0, 0).map(f32::to_bits),
        [1.0_f32, 0.0, 0.0, 1.0].map(f32::to_bits)
    );
}

#[test]
fn masked_clipped_blends_match_scalar() {
    let tile = image(24, 17);
    let mut mask = RasterTile2D::new(24, 17, PixelFormat::Gray8).unwrap();
    for (i, value) in mask.bytes_mut().unwrap().iter_mut().enumerate() {
        *value = (i * 59) as u8;
    }
    for mode in [BlendMode::Normal, BlendMode::Screen, BlendMode::Multiply] {
        let stack = || {
            let paper = Layer::new(Source::Paper([0.11, 0.25, 0.93]), LayerStyle::default());
            let mut base = warped(&tile, [1, -2], [0.91, 0.0, 0.0, 0.91, 0.2, -1.4]);
            base.mask = Some(&mask);
            base.style.opacity = 0.85;
            let mut clip = warped(&tile, [-2, 1], [1.0, 0.0, 0.0, 1.0, -0.75, 0.125]);
            clip.outer.push((&mask, [2, 1]));
            clip.style.blend = mode;
            clip.style.clip = true;
            clip.style.opacity = 0.74;
            [paper, base, clip]
        };
        let layers = stack();
        let mut reference = stack();
        for layer in &mut reference[1..] {
            layer.live = Some(Arc::new(Stroke(None)));
        }
        for y in 0..21 {
            for x in 0..28 {
                assert_eq!(
                    pixel(&layers, x, y).map(f32::to_bits),
                    pixel(&reference, x, y).map(f32::to_bits),
                    "{mode:?} at {x},{y}"
                );
            }
        }
    }
}
