//! The steps between the shades of a color set: what a pen that shades
//! gives each pixel under it.

use crate::buffer::MergeError;
use crate::paint::finish::Field;
use crate::raster::kernel::Channel;
use sue_core::{PixelFormat, RasterTile2D};

/// For each color of a color set the next one of its ramp.
///
/// A ramp is a run of cells that get lighter all along, or darker; an
/// empty cell ends it. So in a set laid out from dark to light, color by
/// color, the lightest red does not go on to the darkest green.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Shades {
    /// From a color to the next one, in order.
    steps: Vec<([u8; 3], [u8; 3])>,
}

/// How light a color looks.
fn light([r, g, b]: [u8; 3]) -> u32 {
    299 * u32::from(r) + 587 * u32::from(g) + 114 * u32::from(b)
}

impl Shades {
    /// The steps through the `cells` of a color set (`None` for an empty
    /// one) to lighter colors, or to darker ones.
    #[must_use]
    pub fn of(cells: impl IntoIterator<Item = Option<[u8; 3]>>, lighter: bool) -> Self {
        let mut ramps: Vec<Vec<[u8; 3]>> = vec![Vec::new()];
        for cell in cells {
            let Some(color) = cell else {
                ramps.push(Vec::new());
                continue;
            };
            let way = |a: [u8; 3], b: [u8; 3]| light(a).cmp(&light(b));
            let ramp = ramps.last().map_or(&[][..], Vec::as_slice);
            let goes_on = match *ramp {
                [] => true,
                [only] => way(only, color).is_ne(),
                [first, second, ..] => way(first, second) == way(ramp[ramp.len() - 1], color),
            };
            if goes_on {
                if let Some(ramp) = ramps.last_mut() {
                    ramp.push(color);
                }
            } else {
                // Two that turn back at once were no ramp: the second of
                // them starts the next.
                let start = match *ramp {
                    [_, turned] if way(turned, color).is_ne() => vec![turned, color],
                    _ => vec![color],
                };
                if start.len() == 2
                    && let Some(ramp) = ramps.last_mut()
                {
                    ramp.truncate(1);
                }
                ramps.push(start);
            }
        }
        let mut steps: Vec<([u8; 3], [u8; 3])> = Vec::new();
        for pair in ramps.iter().flat_map(|ramp| ramp.windows(2)) {
            let up = light(pair[0]) < light(pair[1]);
            let (from, to) = if up == lighter {
                (pair[0], pair[1])
            } else {
                (pair[1], pair[0])
            };
            // A color in two ramps goes on in the first.
            if steps.iter().all(|(known, _)| *known != from) {
                steps.push((from, to));
            }
        }
        steps.sort_unstable();
        Self { steps }
    }

    /// `true` when no color has a next one.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.steps.is_empty()
    }

    /// The color after `rgb`, when it is one of the set's and not the last
    /// of its ramp.
    #[must_use]
    pub fn next(&self, rgb: [u8; 3]) -> Option<[u8; 3]> {
        self.steps
            .binary_search_by_key(&rgb, |step| step.0)
            .ok()
            .map(|at| self.steps[at].1)
    }

    /// Takes each pixel of `raster` (its pixel `(0, 0)` is layer pixel
    /// `origin`) that `field` covers one step on; pixels of other colors
    /// stay, and how opaque they are does too.
    ///
    /// # Errors
    /// [`MergeError::Format`] for a raster with no color.
    pub fn lay(
        &self,
        field: &Field,
        raster: &mut RasterTile2D,
        origin: [i32; 2],
    ) -> Result<(), MergeError> {
        if raster.format() != PixelFormat::Rgba8 {
            return Err(MergeError::Format(raster.format()));
        }
        let size = [raster.width() as i32, raster.height() as i32];
        if raster.is_deep() {
            let part = [0, 0, raster.width(), raster.height()];
            let mut samples = Vec::new();
            raster.read16(part, &mut samples);
            self.lay_on(field, &mut samples, size, origin);
            raster.write16(part, &samples);
            return Ok(());
        }
        let Some(bytes) = raster.bytes_mut() else {
            return Err(MergeError::Format(PixelFormat::Rgba8));
        };
        self.lay_on(field, bytes, size, origin);
        Ok(())
    }

    fn lay_on<C: Channel>(
        &self,
        field: &Field,
        samples: &mut [C],
        [width, height]: [i32; 2],
        origin: [i32; 2],
    ) {
        let r = field.rect;
        let wide = field.width();
        for y in r.y0.max(origin[1])..r.y1.min(origin[1] + height) {
            for x in r.x0.max(origin[0])..r.x1.min(origin[0] + width) {
                // Half covered counts: a shade is taken or not.
                let at = (y - r.y0) as usize * wide + (x - r.x0) as usize;
                if field.alpha[at] < 0.5 {
                    continue;
                }
                let i = (((y - origin[1]) * width + (x - origin[0])) * 4) as usize;
                let pixel = &mut samples[i..i + 4];
                if pixel[3].to_unit() <= 0.0 {
                    continue;
                }
                let rgb = [0, 1, 2].map(|i| (pixel[i].to_unit() * 255.0).round() as u8);
                if let Some(next) = self.next(rgb) {
                    for (sample, value) in pixel.iter_mut().zip(next) {
                        *sample = C::from_unit(f32::from(value) / 255.0);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DARK: [u8; 3] = [60, 10, 20];
    const MID: [u8; 3] = [150, 40, 40];
    const PALE: [u8; 3] = [240, 150, 120];
    const GREEN: [[u8; 3]; 3] = [[10, 50, 20], [40, 130, 50], [150, 220, 120]];

    #[test]
    fn a_ramp_ends_at_its_lightest_and_darkest_color() {
        let cells = [DARK, MID, PALE].into_iter().chain(GREEN).map(Some);
        let up = Shades::of(cells.clone(), true);
        assert_eq!(up.next(DARK), Some(MID));
        assert_eq!(up.next(MID), Some(PALE));
        assert_eq!(up.next(PALE), None, "not on to the dark green");
        assert_eq!(up.next(GREEN[0]), Some(GREEN[1]));
        assert_eq!(up.next([1, 2, 3]), None, "not of the set");
        let down = Shades::of(cells, false);
        assert_eq!(down.next(PALE), Some(MID));
        assert_eq!(down.next(GREEN[0]), None);
        // Laid out from light to dark it is the same.
        let back = Shades::of([PALE, MID, DARK].into_iter().map(Some), true);
        assert_eq!(back.next(DARK), Some(MID));
        assert_eq!(back.next(PALE), None);
    }

    #[test]
    fn an_empty_cell_ends_a_ramp_and_one_color_alone_is_none() {
        let shades = Shades::of([Some(DARK), None, Some(MID), Some(PALE)], true);
        assert_eq!(shades.next(DARK), None);
        assert_eq!(shades.next(MID), Some(PALE));
        assert!(Shades::of([None, Some(DARK), None], true).is_empty());
        // White first, then black to gray: black goes on to gray.
        let cells = [[255; 3], [0; 3], [90; 3], [180; 3]].map(Some);
        let shades = Shades::of(cells, true);
        assert_eq!(shades.next([0; 3]), Some([90; 3]));
        assert_eq!(shades.next([90; 3]), Some([180; 3]));
    }
}
