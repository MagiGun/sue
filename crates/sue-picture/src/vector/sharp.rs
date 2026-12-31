//! The lines of a vector layer painted larger than the layer's pixels,
//! for a view closer than 100 %: the same strokes with the same dabs,
//! grain and chance, their rims as crisp as the screen can show.
//!
//! What a layer shows is its pixels, and the lines only stand in for them
//! where they paint exactly those: not where a line was laid by the
//! legacy engine or mixes with what is under it, not where its brush
//! draws in whole pixels or is not known, and not where something else
//! was painted on the layer. No mark on the layer says the last, so the
//! part asked for is painted from the lines as large as it is too, and
//! compared with the layer.

use sue_brush::buffer::TileSet;
use sue_brush::raster::PixelRect;
use sue_core::{Arena, EntityId, PixelFormat, RasterTile2D};
use sue_model::Geometry;
use sue_model::brush::AntiAlias;

use super::index::{Found, Near, Way, in_runs};
use super::mend::{key_rect, painted, write};
use super::store::library;
use crate::doc::raster;

/// The most pixels one part is painted with.
const MOST: u64 = 1 << 24;

/// How far a channel (of 255) may be from the layer's for the lines to
/// stand in for it.
const NEAR: i32 = 2;

/// A part of a vector layer to paint larger than its pixels. It holds all
/// it needs, so it can be taken to another thread and painted there.
#[derive(Clone, Debug)]
pub struct Sharp {
    lines: Geometry,
    found: Vec<Found>,
    rect: [u32; 4],
    scale: u16,
    /// The size of the layer.
    size: [u32; 2],
    /// The layer's pixels in `rect`.
    pixels: RasterTile2D,
}

impl Sharp {
    /// The pixels `rect` (`[x0, y0, x1, y1]`) of `layer` to paint `scale`
    /// times as large, 2 to 16. `None` when it is told at once that the
    /// lines can not stand in for them: the layer is not a vector layer,
    /// `rect` is empty, not wholly on the layer or would come out larger
    /// than 16 million pixels, or a line there is of the legacy engine,
    /// mixes with what is under it or is drawn in whole pixels (a brush
    /// without anti-aliasing: its pixels are the drawing).
    ///
    /// It looks at the lines that lie there and copies the pixels of
    /// `rect`, nothing more: cheap enough for the thread that draws the
    /// interface.
    #[must_use]
    pub fn of(arena: &Arena, layer: EntityId, rect: [i64; 4], scale: u32) -> Option<Self> {
        if !super::is_vector(arena, layer) || !(2..=16).contains(&scale) {
            return None;
        }
        let raster = raster(arena, layer).filter(|raster| raster.format() == PixelFormat::Rgba8)?;
        let size = [raster.width(), raster.height()];
        let [x0, y0, x1, y1] = rect.map(|v| u32::try_from(v).ok());
        let rect = [x0?, y0?, x1?, y1?];
        let [x0, y0, x1, y1] = rect;
        if x0 >= x1 || y0 >= y1 || x1 > size[0] || y1 > size[1] {
            return None;
        }
        let area = u64::from(x1 - x0) * u64::from(y1 - y0) * u64::from(scale).pow(2);
        if area > MOST {
            return None;
        }
        let lines = in_runs(&super::geometry(arena, layer)).into_owned();
        let near = Near::new(&lines);
        let found = near.touching(&TileSet::of_rect(pixels(rect, 1)));
        let stands_in = |found: &Found| {
            found.way == Way::Dry
                && near
                    .brush(found.at)
                    .is_some_and(|known| known.brush.preset.antialias != AntiAlias::None)
        };
        if !found.iter().all(stands_in) {
            return None;
        }
        Some(Self {
            lines,
            found,
            rect,
            scale: scale as u16,
            size,
            pixels: raster.cut([x0, y0, x1 - x0, y1 - y0])?,
        })
    }

    /// Whether no line lies there. What the layer shows there then, if it
    /// shows anything, is not of its lines.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.found.is_empty()
    }

    /// The layer's pixels in the part, as they were when it was asked for.
    #[must_use]
    pub fn pixels(&self) -> &RasterTile2D {
        &self.pixels
    }

    /// Paints it: straight color, 8 bits a channel, `scale` pixels wide
    /// and high for each pixel of the part. `None` when the lines do not
    /// give the pixels the layer has there (something else was painted on
    /// it, or a brush is not known): the layer's own pixels show then.
    ///
    /// For a worker thread: it takes as long as painting the lines that
    /// touch the part twice.
    #[must_use]
    pub fn render(&self) -> Option<RasterTile2D> {
        self.render_until(&|| false)
    }

    /// [`Self::render`], given up with `None` soon after `stop` says so.
    #[must_use]
    pub fn render_until(&self, stop: &dyn Fn() -> bool) -> Option<RasterTile2D> {
        let same = self.painted(1, self.pixels.is_deep(), stop)?;
        if stop() || !alike(same.bytes()?, self.pixels.bytes()?) {
            return None;
        }
        self.painted(self.scale, false, stop).filter(|_| !stop())
    }

    /// The part painted from the lines, `by` times as large.
    fn painted(&self, by: u16, deep: bool, stop: &dyn Fn() -> bool) -> Option<RasterTile2D> {
        let [x0, y0, x1, y1] = self.rect.map(|v| v * u32::from(by));
        let mut out = RasterTile2D::new(x1 - x0, y1 - y0, PixelFormat::Rgba8).ok()?;
        out.set_deep(deep);
        if self.found.is_empty() {
            return Some(out);
        }
        let size = self.size.map(|v| v * u32::from(by));
        let tiles = TileSet::of_rect(pixels(self.rect, by));
        let library = library(&self.lines);
        let (tiles, _) = painted(
            &self.lines,
            &library,
            &self.found,
            &tiles,
            (size, deep, by),
            stop,
        );
        for (key, tile) in tiles {
            let Some([x, y, w, h]) = key_rect(key, size) else {
                continue;
            };
            // The part of the tile inside.
            let (left, top) = (x.max(x0), y.max(y0));
            let (right, bottom) = ((x + w).min(x1), (y + h).min(y1));
            if left >= right || top >= bottom {
                continue;
            }
            let (w, h) = (right - left, bottom - top);
            let cut = tile.cut([left - x, top - y, w, h])?;
            write(&mut out, [left - x0, top - y0, w, h], &cut);
        }
        Some(out)
    }
}

/// `rect` of a layer, `by` times as large.
fn pixels(rect: [u32; 4], by: u16) -> PixelRect {
    let [x0, y0, x1, y1] = rect.map(|v| (v * u32::from(by)) as i32);
    PixelRect { x0, y0, x1, y1 }
}

/// Whether two pieces of straight color show the same, but for rounding.
fn alike(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len()
        && a.as_chunks::<4>()
            .0
            .iter()
            .zip(b.as_chunks::<4>().0)
            .all(|(a, b)| {
                // Color as it shows: under little paint it counts little.
                let shown = |c: &[u8; 4], i: usize| i32::from(c[i]) * i32::from(c[3]) / 255;
                a == b
                    || (a[3].abs_diff(b[3]) as i32 <= NEAR
                        && (0..3).all(|i| (shown(a, i) - shown(b, i)).abs() <= NEAR))
            })
}
