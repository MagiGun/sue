//! The preview and the writer agree on the rounded output height, the
//! last file's height and the row at which each file begins.

use sue_core::{Arena, EntityId, PixelFormat, RasterTile2D};

use crate::{composite, doc};

pub(super) const WIDTH: std::ops::RangeInclusive<u32> = 100..=4000;
pub(super) const CUT: std::ops::RangeInclusive<u32> = 200..=20_000;
pub(super) const OPTIONS: composite::RenderOptions = composite::RenderOptions {
    paper: true,
    drafts: false,
};

/// Aim for 4 MiB of input per pass. A single output row and the
/// resampling filter's two neighboring rows can take more.
const BAND_PIXELS: u32 = 1 << 20;

#[derive(Clone, Copy, Debug)]
pub(crate) struct Layout {
    pub(super) from: [u32; 2],
    pub(super) size: [u32; 2],
    pub(super) cut: u32,
}

impl Layout {
    pub(crate) fn new(from: [u32; 2], cut: u32, width: u32) -> Option<Self> {
        if from.contains(&0) || !WIDTH.contains(&width) || !CUT.contains(&cut) {
            return None;
        }
        let w = u64::from(from[0]);
        let height = (u64::from(from[1]) * u64::from(width) + w / 2) / w;
        let size = [width, u32::try_from(height.max(1)).ok()?];
        Some(Self { from, size, cut })
    }

    pub(crate) fn pieces(self) -> u32 {
        self.size[1].div_ceil(self.cut)
    }

    pub(super) fn rows(self, index: u32) -> Option<std::ops::Range<u32>> {
        let top = self.cut.checked_mul(index)?;
        (top < self.size[1]).then_some(top..top.saturating_add(self.cut).min(self.size[1]))
    }

    /// Make just this piece, reading strips of the source on demand.
    /// The row origin always belongs to the full image, including on
    /// either side of a cut and in the final partial file.
    pub(crate) fn render_piece(
        self,
        arena: &Arena,
        picture: EntityId,
        index: u32,
        check: impl Fn() -> Result<(), String>,
    ) -> Result<RasterTile2D, String> {
        let rows = self
            .rows(index)
            .ok_or_else(|| tr!("webtoon-size-invalid"))?;
        let width = self.size[0];
        let height = rows.end - rows.start;
        let read = |part: std::ops::Range<u32>| {
            composite::render(
                arena,
                picture,
                [0, part.start, self.from[0], part.end],
                OPTIONS,
            )
        };
        check()?;
        let pixels = if self.from == self.size && width * height <= BAND_PIXELS {
            read(rows)
        } else {
            let stride = width as usize * 4;
            let len = stride * height as usize;
            let mut pixels = Vec::new();
            pixels
                .try_reserve_exact(len)
                .map_err(|_| tr!("webtoon-piece-memory"))?;
            pixels.resize(len, 0);
            let input_rows = self.from[1].div_ceil(self.size[1]);
            let step = (BAND_PIXELS / self.from[0] / input_rows)
                .min(BAND_PIXELS / width)
                .max(1);
            let mut top = rows.start;
            for band in pixels.chunks_mut(step as usize * stride) {
                check()?;
                if !doc::resize_rgba_rows(self.from, self.size, top, band, read) {
                    return Err(tr!("webtoon-size-invalid"));
                }
                top += (band.len() / stride) as u32;
            }
            pixels
        };
        RasterTile2D::from_bytes(width, height, PixelFormat::Rgba8, pixels)
            .map_err(|error| error.to_string())
    }
}
