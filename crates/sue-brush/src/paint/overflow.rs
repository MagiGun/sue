//! Anti-overflow: the paint stays inside the shape the stroke starts in,
//! as a reference layer's lines enclose it. The region is found once, at
//! the stroke's first point, from a snapshot of the reference layer
//! (D21), and each pixel of the stroke is laid by how much of it lies in
//! the region.

use std::collections::VecDeque;
use std::sync::Arc;

use sue_core::{PixelFormat, RasterTile2D};

use crate::raster::PixelRect;

/// Where anti-overflow lets paint land: 1 inside the region, 0 outside,
/// over a rectangle of layer pixels.
#[derive(Clone, Debug, PartialEq)]
pub struct Region {
    rect: PixelRect,
    cover: Cover,
}

/// How much of each pixel of a region's rectangle lies in it.
#[derive(Clone)]
enum Cover {
    /// A number for each pixel, row by row.
    Kept(Vec<f32>),
    /// Asked each time.
    Asked(Arc<Ask>),
}

type Ask = dyn Fn(i32, i32) -> f32 + Send + Sync;

impl std::fmt::Debug for Cover {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Kept(mask) => write!(f, "Kept({} pixels)", mask.len()),
            Self::Asked(_) => f.write_str("Asked"),
        }
    }
}

impl PartialEq for Cover {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Kept(a), Self::Kept(b)) => a == b,
            (Self::Asked(a), Self::Asked(b)) => Arc::ptr_eq(a, b),
            _ => false,
        }
    }
}

/// `cover` as a share, 0 to 1.
fn share(cover: f32) -> f32 {
    if cover.is_finite() {
        cover.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

impl Region {
    /// The region around layer pixel `start` that the lines of
    /// `reference` (whose pixel `(0, 0)` is layer pixel `origin`)
    /// enclose: every pixel reachable from `start`, side by side, without
    /// crossing a pixel whose alpha reaches `threshold` (0 to 1), and
    /// then one pixel more into the lines, so the paint meets each line
    /// without a gap. A start on a line or outside the reference gives an
    /// empty region (nothing is laid); a reference that is not a picture
    /// with alpha gives `None`.
    #[must_use]
    pub fn enclosing(
        reference: &RasterTile2D,
        origin: [i32; 2],
        start: [i32; 2],
        threshold: f32,
    ) -> Option<Self> {
        let (w, h) = (reference.width() as i32, reference.height() as i32);
        let alpha: Box<dyn Fn(usize) -> f32> = match reference.format() {
            PixelFormat::Rgba8 => {
                let bytes = reference.bytes()?;
                Box::new(move |i| f32::from(bytes[i * 4 + 3]) / 255.0)
            }
            PixelFormat::RgbaF32 => {
                let samples = reference.f32_samples()?;
                Box::new(move |i| samples[i * 4 + 3])
            }
            _ => return None,
        };
        let rect = PixelRect {
            x0: origin[0],
            y0: origin[1],
            x1: origin[0] + w,
            y1: origin[1] + h,
        };
        let mut mask = vec![0.0_f32; (w.max(0) * h.max(0)) as usize];
        let threshold = if threshold.is_finite() {
            threshold.clamp(0.0, 1.0)
        } else {
            0.5
        };
        let (sx, sy) = (start[0] - origin[0], start[1] - origin[1]);
        let open = |x: i32, y: i32| alpha((y * w + x) as usize) < threshold;
        if sx < 0 || sy < 0 || sx >= w || sy >= h || !open(sx, sy) {
            return Some(Self::kept(rect, mask));
        }
        // Spans of open pixels, filled row by row.
        let mut queue = VecDeque::from([(sx, sy)]);
        while let Some((x, y)) = queue.pop_front() {
            let row = (y * w) as usize;
            if mask[row + x as usize] > 0.0 {
                continue;
            }
            let mut lo = x;
            while lo > 0 && open(lo - 1, y) && mask[row + (lo - 1) as usize] == 0.0 {
                lo -= 1;
            }
            let mut hi = x;
            while hi + 1 < w && open(hi + 1, y) && mask[row + (hi + 1) as usize] == 0.0 {
                hi += 1;
            }
            for px in lo..=hi {
                mask[row + px as usize] = 1.0;
            }
            for ny in [y - 1, y + 1] {
                if ny < 0 || ny >= h {
                    continue;
                }
                let nrow = (ny * w) as usize;
                let mut px = lo;
                while px <= hi {
                    if open(px, ny) && mask[nrow + px as usize] == 0.0 {
                        queue.push_back((px, ny));
                        // One seed for each run of open pixels.
                        while px <= hi && open(px, ny) {
                            px += 1;
                        }
                    } else {
                        px += 1;
                    }
                }
            }
        }
        // One pixel into the lines.
        let inside = mask.clone();
        for y in 0..h {
            for x in 0..w {
                let i = (y * w + x) as usize;
                if inside[i] > 0.0 {
                    continue;
                }
                let near = [(-1, 0), (1, 0), (0, -1), (0, 1)].iter().any(|&(dx, dy)| {
                    let (nx, ny) = (x + dx, y + dy);
                    nx >= 0 && ny >= 0 && nx < w && ny < h && inside[(ny * w + nx) as usize] > 0.0
                });
                if near {
                    mask[i] = 1.0;
                }
            }
        }
        Some(Self::kept(rect, mask))
    }

    fn kept(rect: PixelRect, mask: Vec<f32>) -> Self {
        Self {
            rect,
            cover: Cover::Kept(mask),
        }
    }

    /// A region over `rect` that asks `cover` how much of a pixel lies in
    /// it, 0 to 1, whenever a brush gets there: for one that is large and
    /// quick to ask (a selection). Outside `rect` nothing lies in it.
    #[must_use]
    pub fn asking(
        rect: PixelRect,
        cover: impl Fn(i32, i32) -> f32 + Send + Sync + 'static,
    ) -> Self {
        Self {
            rect,
            cover: Cover::Asked(Arc::new(cover)),
        }
    }

    /// A region over `rect` read from `cover`, how much of each pixel
    /// lies in it, 0 to 1: `cover(x, y)` is asked once for every layer
    /// pixel of `rect`. Outside `rect` nothing lies in it.
    #[must_use]
    pub fn from_cover(rect: PixelRect, cover: impl Fn(i32, i32) -> f32) -> Self {
        let (w, h) = ((rect.x1 - rect.x0).max(0), (rect.y1 - rect.y0).max(0));
        let mut mask = Vec::with_capacity((w * h) as usize);
        for y in rect.y0..rect.y0 + h {
            for x in rect.x0..rect.x0 + w {
                mask.push(share(cover(x, y)));
            }
        }
        Self::kept(rect, mask)
    }

    /// Where both regions let paint land, each pixel as much as the
    /// smaller of the two.
    #[must_use]
    pub fn and(&self, other: &Self) -> Self {
        let rect = PixelRect {
            x0: self.rect.x0.max(other.rect.x0),
            y0: self.rect.y0.max(other.rect.y0),
            x1: self.rect.x1.min(other.rect.x1),
            y1: self.rect.y1.min(other.rect.y1),
        };
        let (a, b) = (self.clone(), other.clone());
        Self::asking(rect, move |x, y| a.at(x, y).min(b.at(x, y)))
    }

    /// The region grown by `pixels` past its edge, or, below 0, drawn
    /// back from it by as many (anti-overflow's Area scaling), one pixel
    /// in each of the eight directions a step, at most 32 steps.
    #[must_use]
    pub fn scaled(&self, pixels: i32) -> Self {
        let r = self.rect;
        let (w, h) = ((r.x1 - r.x0).max(0), (r.y1 - r.y0).max(0));
        let mut mask = match &self.cover {
            Cover::Kept(mask) => mask.clone(),
            Cover::Asked(_) => (r.y0..r.y0 + h)
                .flat_map(|y| (r.x0..r.x0 + w).map(move |x| (x, y)))
                .map(|(x, y)| self.at(x, y))
                .collect(),
        };
        let grow = pixels > 0;
        for _ in 0..pixels.unsigned_abs().min(32) {
            let was = mask.clone();
            for y in 0..h {
                for x in 0..w {
                    let mut pick = was[(y * w + x) as usize];
                    for dy in -1..=1 {
                        for dx in -1..=1 {
                            let (nx, ny) = (x + dx, y + dy);
                            // Past the rectangle nothing lies in it.
                            let near = if nx >= 0 && ny >= 0 && nx < w && ny < h {
                                was[(ny * w + nx) as usize]
                            } else {
                                0.0
                            };
                            pick = if grow { pick.max(near) } else { pick.min(near) };
                        }
                    }
                    mask[(y * w + x) as usize] = pick;
                }
            }
        }
        Self::kept(r, mask)
    }

    /// How much of layer pixel `(x, y)` lies in the region, 0 to 1.
    #[must_use]
    pub fn at(&self, x: i32, y: i32) -> f32 {
        let r = self.rect;
        if x < r.x0 || y < r.y0 || x >= r.x1 || y >= r.y1 {
            return 0.0;
        }
        match &self.cover {
            Cover::Kept(mask) => {
                let row = (y - r.y0) as usize * (r.x1 - r.x0) as usize;
                mask[row + (x - r.x0) as usize]
            }
            Cover::Asked(cover) => share(cover(x, y)),
        }
    }

    /// The pixels in the region.
    #[must_use]
    pub fn count(&self) -> usize {
        let r = self.rect;
        (r.y0..r.y1)
            .flat_map(|y| (r.x0..r.x1).map(move |x| (x, y)))
            .filter(|&(x, y)| self.at(x, y) > 0.0)
            .count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 40 by 30 clear reference with a ring of lines from 10 to 29 in
    /// x and 5 to 24 in y, two pixels thick.
    fn ring() -> RasterTile2D {
        let mut raster = RasterTile2D::new(40, 30, PixelFormat::Rgba8).expect("a raster");
        let bytes = raster.bytes_mut().expect("bytes");
        for y in 5..25 {
            for x in 10..30 {
                let edge = !(12..=27).contains(&x) || !(7..=22).contains(&y);
                if edge {
                    bytes[((y * 40 + x) * 4 + 3) as usize] = 255;
                }
            }
        }
        raster
    }

    #[test]
    fn area_scaling_grows_and_draws_back_the_region() {
        let region = Region::enclosing(&ring(), [100, 50], [120, 65], 0.5).expect("a region");
        let grown = region.scaled(2);
        assert_eq!(grown.at(109, 65), 1.0, "two past the line's inner pixel");
        assert_eq!(grown.at(108, 65), 0.0);
        let back = region.scaled(-3);
        assert_eq!(back.at(114, 65), 1.0);
        assert_eq!(back.at(113, 65), 0.0, "three back from the reached pixel");
        assert!(back.count() < region.count() && region.count() < grown.count());
        assert_eq!(region.scaled(0), region);
    }

    #[test]
    fn the_region_is_what_the_lines_enclose_and_reaches_into_them() {
        let region = Region::enclosing(&ring(), [100, 50], [120, 65], 0.5).expect("a region");
        assert_eq!(region.at(120, 65), 1.0);
        // Into the line by one pixel, not across it.
        assert_eq!(region.at(111, 65), 1.0);
        assert_eq!(region.at(110, 65), 0.0);
        assert_eq!(region.at(105, 65), 0.0);
        // The inside is 16 by 16, plus a pixel of line all round.
        assert_eq!(region.count(), 16 * 16 + 4 * 16);
        // Starting outside the ring gives the outside.
        let outside = Region::enclosing(&ring(), [100, 50], [101, 51], 0.5).expect("a region");
        assert_eq!(outside.at(120, 65), 0.0);
        assert_eq!(outside.at(139, 79), 1.0);
        // A soft region from a cover, and two regions together.
        let rect = PixelRect {
            x0: 100,
            y0: 50,
            x1: 140,
            y1: 80,
        };
        let soft = Region::from_cover(rect, |x, _| if x < 120 { 0.5 } else { 1.0 });
        assert_eq!(soft.at(105, 65), 0.5);
        assert_eq!(soft.at(99, 65), 0.0);
        let both = soft.and(&region);
        assert_eq!(both.at(115, 65), 0.5);
        assert_eq!(both.at(125, 65), 1.0);
        assert_eq!(both.at(105, 65), 0.0);
        // On a line: nothing.
        let none = Region::enclosing(&ring(), [100, 50], [110, 65], 0.5).expect("a region");
        assert_eq!(none.count(), 0);
        let gray = RasterTile2D::new(4, 4, PixelFormat::Gray8).expect("a mask");
        assert!(Region::enclosing(&gray, [0, 0], [1, 1], 0.5).is_none());
    }
}
