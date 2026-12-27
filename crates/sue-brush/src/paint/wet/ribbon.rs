//! Mix consecutive pieces of a ribbon in the regular wet reservoir.
//! The picture is sampled along the path, never as a sequence of stamps.

use super::{DabPigment, Ground, PixelRect, WetCanvas};
use crate::raster::Disc;

impl WetCanvas {
    /// Pass the entire section to the solver for normal widths. Bound the
    /// temporary pigment and coverage buffers for very large brushes.
    pub(in crate::paint) fn ribbon_section(
        &mut self,
        ground: Ground<'_>,
        bounds: PixelRect,
        end: Disc,
        driven: [f32; 3],
        budget: &mut u64,
        sample: impl Fn([f32; 2]) -> (f32, Option<[f32; 3]>),
    ) {
        const BLOCK: usize = 512;
        for y0 in (bounds.y0..bounds.y1).step_by(BLOCK) {
            for x0 in (bounds.x0..bounds.x1).step_by(BLOCK) {
                let rect = PixelRect {
                    x0,
                    y0,
                    x1: bounds.x1.min(x0.saturating_add(BLOCK as i32)),
                    y1: bounds.y1.min(y0.saturating_add(BLOCK as i32)),
                };
                let area = ((rect.x1 - x0) * (rect.y1 - y0)) as usize;
                if area as u64 > *budget {
                    *budget = 0;
                    return;
                }
                *budget -= area as u64;
                let mut cover = Vec::with_capacity(area);
                let mut colors = Vec::with_capacity(area);
                let mut any = false;
                for y in y0..rect.y1 {
                    for x in x0..rect.x1 {
                        let (alpha, color) = sample([x as f32 + 0.5, y as f32 + 0.5]);
                        any |= alpha > 0.0;
                        cover.push(alpha);
                        colors.push(color.unwrap_or_default());
                    }
                }
                if any {
                    // No pool is dispatched here, so no job can fail.
                    let _ = self.dab_with(
                        ground,
                        rect,
                        |out| out.copy_from_slice(&cover),
                        end.at,
                        end.radius,
                        driven,
                        Some(DabPigment::Strip(colors)),
                        None,
                    );
                }
            }
        }
    }
}
