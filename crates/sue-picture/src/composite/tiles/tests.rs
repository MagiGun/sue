use super::*;
use std::borrow::Cow;
use sue_core::PixelFormat;
use sue_model::{BlendMode, picture::LayerStyle};

fn raster<'a>([w, h]: [u32; 2], offset: [i64; 2], bytes: Vec<u8>) -> Layer<'a> {
    let raster = RasterTile2D::from_bytes(w, h, PixelFormat::Rgba8, bytes).unwrap();
    Layer::new(
        Source::Raster {
            raster: Cow::Owned(raster),
            offset,
        },
        LayerStyle {
            offset,
            ..LayerStyle::default()
        },
    )
}

/// Keep the old per-pixel paths as a reference, including the choice
/// between plain rows and the general sampler.
fn check(layers: &[Layer<'_>], rect: [u32; 4]) {
    let [x0, y0, x1, y1] = rect;
    let kept = picks(layers, x0, y0);
    let plain = picks_plain(layers, &kept);
    let mut expected = Vec::new();
    for y in y0..y1 {
        let rows = plain.then(|| pick_rows(layers, &kept, y));
        for x in x0..x1 {
            let color = match &rows {
                Some(rows) => fold_plain_picked(layers, &kept, rows, x),
                None => fold_picked(layers, &kept, x, y),
            };
            expected.extend_from_slice(&shown(color, x, y));
        }
    }
    assert_eq!(compose(layers, rect), expected, "piece {rect:?}");
}

#[test]
fn opaque_rows_respect_raster_offsets_and_partial_tiles() {
    let bytes = (0_u32..350)
        .flat_map(|i| [i as u8, !(i as u8), (i * 11) as u8, 255])
        .collect();
    let top = raster([70, 5], [-2, 63], bytes);
    assert!(can_cover(&top));
    assert!(opaque_span(&top, 64, 64, 16).is_some());
    assert!(opaque_span(&top, 64, 64, 20).is_none());
    assert!(opaque_span(&top, 64, 68, 16).is_none());
    let mut under = raster([70, 6], [0, 64], [80, 70, 90, 123].repeat(420));
    // Even a transformed lower layer is hidden under an opaque top row.
    under.warp = Some([1., 0., 0., 1., 0.25, 0.5]);
    let layers = [under, top];
    check(&layers, [0, 64, 64, 69]);
    check(&layers, [64, 64, 68, 68]);
    check(&layers, [64, 64, 69, 69]);
    let shifted = raster([4, 2], [66, 65], [9, 11, 13, 255].repeat(8));
    assert!(opaque_span(&shifted, 65, 65, 12).is_none());
    check(&[shifted], [65, 64, 70, 67]);
}

#[test]
fn one_translucent_texel_keeps_the_checker_and_lower_layers() {
    for x in [0, 31, 63] {
        let mut bytes = [17, 78, 243, 255].repeat(64 * 4);
        for (y, alpha) in [0, 1, 254, 255].into_iter().enumerate() {
            bytes[(y * 64 + x) * 4 + 3] = alpha;
        }
        let top = raster([64, 4], [0, 0], bytes);
        for y in 0..4 {
            assert_eq!(opaque_span(&top, 0, y, 256).is_some(), y == 3);
        }
        check(std::slice::from_ref(&top), [0, 0, 64, 4]);
        let under = (0..=255).flat_map(|alpha| [240, 7, 112, alpha]).collect();
        let mut layers = [raster([64, 4], [0, 0], under), top];
        check(&layers, [0, 0, 64, 4]);
        layers.swap(0, 1);
        check(&layers, [0, 0, 64, 4]);
    }
}

#[test]
fn clipping_masks_opacity_blends_and_transforms_require_compositing() {
    let mask = RasterTile2D::from_bytes(4, 1, PixelFormat::Gray8, vec![0, 1, 123, 255]).unwrap();
    let base = raster([4, 1], [0, 0], [20, 65, 127, 87].repeat(4));
    let top = raster([4, 1], [0, 0], [210, 222, 21, 255].repeat(4));
    let mut layers = [base, top];
    let fallback = |layers: &[Layer<'_>]| {
        assert!(!can_cover(&layers[1]));
        check(layers, [0, 0, 4, 1]);
    };
    layers[1].style.clip = true;
    fallback(&layers);
    layers[1].style.clip = false;
    layers[1].style.opacity = 0.5;
    fallback(&layers);
    layers[1].style.opacity = 1.;
    layers[1].style.blend = BlendMode::Multiply;
    fallback(&layers);
    layers[1].style.blend = BlendMode::Normal;
    layers[1].mask = Some(&mask);
    fallback(&layers);
    layers[1].mask = None;
    layers[1].outer.push((&mask, [1, 0]));
    fallback(&layers);
    layers[1].outer.clear();
    layers[1].warp = Some([1., 0., 0., 1., -0.75, 0.]);
    fallback(&layers);
    layers[1].warp = None;
    layers[1].tint = Some(([1., 0., 0.], 0.5));
    fallback(&layers);
    layers[1].tint = None;
    layers[1].style.visible = false;
    fallback(&layers);
}

#[test]
fn tile_cache_replaces_pixels_and_obeys_its_budget() {
    let mut cache = TileCache::default();
    cache.set_limit(32);
    cache.put((0, 1), vec![3; 8].into());
    assert_eq!(cache.get((0, 1)).unwrap(), &[3; 8]);
    cache.put((0, 1), vec![9; 4].into());
    assert_eq!(cache.bytes, 4);
    assert_eq!(cache.get((0, 1)).unwrap(), &[9; 4]);
    cache.set_limit(0);
    cache.put((0, 1), vec![7; 4].into());
    assert!(cache.get((0, 1)).is_none());
    assert_eq!(cache.bytes, 0);
}
