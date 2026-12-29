//! Bound the pixels that the finished sheet can show. Preserve the full
//! sampler and both stages of filtering for every candidate camera pixel.

use super::{Artwork, Content, Cow, EntityId, Layer, PixelFormat, RasterTile2D, Source};

type Rect = [u32; 4];

impl Artwork<'_> {
    // None proves the entire sheet is transparent. The renderer can cache
    // raw alpha bounds by source id and pixel revisions. The union depends
    // on the current frame, offsets and stack and lives only for this shot.
    pub(crate) fn bounds(
        &self,
        mut scan: impl FnMut(EntityId, &RasterTile2D) -> Option<Rect>,
    ) -> Option<Rect> {
        let [w, h] = self.size;
        let full = [0, 0, w, h];
        let Content::Direct(rows) = &self.content else {
            return Some(full);
        };
        let mut ink = [w, h, 0, 0];
        if !include(rows, full, &mut ink, &mut scan) {
            return Some(full);
        }
        (ink[0] < ink[2] && ink[1] < ink[3]).then_some(ink)
    }
}

// Stop on unknown coverage or once there is nothing left to cull.
fn include(
    rows: &[Layer<'_>],
    full: Rect,
    ink: &mut Rect,
    scan: &mut impl FnMut(EntityId, &RasterTile2D) -> Option<Rect>,
) -> bool {
    for row in rows {
        // Shading and corrections change only the color of existing ink.
        if !row.style.visible || row.shade || matches!(row.source, Source::Correction(_)) {
            continue;
        }
        // Clipping, expression and color cannot create alpha. Byte masks
        // only attenuate it. A floating mask can contain nonfinite data.
        // Local motion resamples the artwork before plane projection.
        if !row.style.opacity.is_finite()
            || row.mask.is_some_and(|m| m.format() == PixelFormat::RgbaF32)
            || row
                .outer
                .iter()
                .any(|(m, _)| m.format() == PixelFormat::RgbaF32)
            || row.warp.is_some()
            || row.bend.is_some()
            || row.live.is_some()
            || row.filtered
            || row.effects.needs_area()
            || row.effects.tone.is_some()
        {
            return false;
        }
        if let Source::Group(children) = &row.source {
            if !include(children, full, ink, scan) {
                return false;
            }
            continue;
        }
        let (
            Some(id),
            Source::Raster {
                raster: Cow::Borrowed(tile),
                offset,
            },
        ) = (row.id, &row.source)
        else {
            return false;
        };
        if tile.format() != PixelFormat::Rgba8 {
            return false;
        }
        let clipped = |rect: Rect| {
            let [x, y, right, bottom] = std::array::from_fn(|i| {
                let axis = i % 2;
                offset[axis]
                    .saturating_add(i64::from(rect[i]))
                    .clamp(0, i64::from(full[axis + 2])) as u32
            });
            (x < right && y < bottom).then_some([x, y, right, bottom])
        };
        if clipped([0, 0, tile.width(), tile.height()]).is_none() {
            continue;
        }
        if let Some([x, y, r, b]) = scan(id, tile).and_then(clipped) {
            *ink = [ink[0].min(x), ink[1].min(y), ink[2].max(r), ink[3].max(b)];
            if *ink == full {
                return false;
            }
        }
    }
    true
}
