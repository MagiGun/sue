//! A tip picture and its mip pyramid.

use std::sync::Arc;

/// One level of the pyramid: coverage, 0 to 1, row by row.
#[derive(Clone, Debug, PartialEq)]
struct Level {
    width: usize,
    height: usize,
    texels: Vec<f32>,
}

/// How many pixels of a row are read from a picture together.
pub(crate) const RUN: usize = 16;

/// A number for each of them.
pub(crate) type Run = [f32; RUN];

/// The whole number at or below `v`. A processor without an instruction
/// for [`f32::floor`] spends more on that than on the rest of a pixel.
pub(super) fn floor(v: f32) -> i64 {
    let whole = v as i64;
    whole - i64::from(whole as f32 > v)
}

impl Level {
    /// Bilinear coverage at `(x, y)` in this level's texels (texel
    /// centers at `i + 0.5`); nothing outside the picture.
    fn sample(&self, x: f32, y: f32, wrap: bool) -> f32 {
        let (fx, fy) = (x - 0.5, y - 0.5);
        let (ix, iy) = (floor(fx), floor(fy));
        let (wx, wy) = (fx - ix as f32, fy - iy as f32);
        let (width, height) = (self.width as i64, self.height as i64);
        // Into the picture once for both columns: a division costs more
        // than everything else here.
        let ix = if wrap && !(0..width).contains(&ix) {
            ix.rem_euclid(width)
        } else {
            ix
        };
        let mix = |a: f32, b: f32| a * (1.0 - wx) + b * wx;
        // Nearly every pixel: all four texels lie side by side.
        if ix >= 0 && ix + 1 < width && iy >= 0 && iy + 1 < height {
            let at = iy as usize * self.width + ix as usize;
            let (top, bottom) = (
                &self.texels[at..at + 2],
                &self.texels[at + self.width..][..2],
            );
            return mix(top[0], top[1]) * (1.0 - wy) + mix(bottom[0], bottom[1]) * wy;
        }
        let next = if wrap && ix + 1 == width { 0 } else { ix + 1 };
        let at = |x: i64, y: i64| {
            if x < 0 || x >= width || y < 0 || y >= height {
                return 0.0;
            }
            self.texels[y as usize * self.width + x as usize]
        };
        let row = |y: i64| mix(at(ix, y), at(next, y));
        row(iy) * (1.0 - wy) + row(iy + 1) * wy
    }

    /// [`Self::sample`] at many places at once, not repeating: `x` and `y`
    /// in the whole picture's texels, of which `across` and `down` of this
    /// level's make one. Only finding the texels is done one by one.
    fn sample_row(&self, [across, down]: [f32; 2], x: &Run, y: &Run, out: &mut Run) {
        let whole = |v: f32| {
            let whole = v as i32;
            whole.wrapping_sub(i32::from(whole as f32 > v))
        };
        let (mut ix, mut iy) = ([0_i32; RUN], [0_i32; RUN]);
        let (mut wx, mut wy): (Run, Run) = ([0.0; RUN], [0.0; RUN]);
        for i in 0..RUN {
            let (fx, fy) = (x[i] * across - 0.5, y[i] * down - 0.5);
            (ix[i], iy[i]) = (whole(fx), whole(fy));
            (wx[i], wy[i]) = (fx - ix[i] as f32, fy - iy[i] as f32);
        }
        let (inner, lower) = (self.width as u32 - 1, self.height as u32 - 1);
        let mut texels = [[0.0_f32; RUN]; 4];
        let mut apart = false;
        for i in 0..RUN {
            if (ix[i] as u32) < inner && (iy[i] as u32) < lower {
                let at = iy[i] as usize * self.width + ix[i] as usize;
                let (top, bottom) = (
                    &self.texels[at..at + 2],
                    &self.texels[at + self.width..][..2],
                );
                (texels[0][i], texels[1][i]) = (top[0], top[1]);
                (texels[2][i], texels[3][i]) = (bottom[0], bottom[1]);
            } else {
                // At the edge, or so far outside that there is nothing.
                let near = |v: i32, side: u32| v >= -1 && v <= side as i32;
                apart |= near(ix[i], inner) && near(iy[i], lower);
            }
        }
        for i in 0..RUN {
            let mix = |a: f32, b: f32| a * (1.0 - wx[i]) + b * wx[i];
            out[i] = mix(texels[0][i], texels[1][i]) * (1.0 - wy[i])
                + mix(texels[2][i], texels[3][i]) * wy[i];
        }
        if apart {
            // At the picture's edge.
            for i in 0..RUN {
                if (ix[i] as u32) >= inner || (iy[i] as u32) >= lower {
                    out[i] = self.sample(x[i] * across, y[i] * down, false);
                }
            }
        }
    }

    /// The next level: half the size (rounded up), spanning exactly the
    /// same picture. Each texel is the mean of the area of this level it
    /// covers, so an odd side is shared out over the texels rather than
    /// padded with empty ones. That keeps every level's extent, and so a
    /// ribbon's period, the picture's own: a padded level would read the
    /// empty padding at every repeat and band the ribbon.
    fn halved(&self) -> Self {
        let (width, height) = (self.width.div_ceil(2), self.height.div_ceil(2));
        // Across, row by row; then down, column by column.
        let mut across = Vec::with_capacity(width * self.height);
        for row in self.texels.chunks(self.width) {
            across.extend(shrink(row.iter().copied(), self.width, width));
        }
        let mut texels = vec![0.0; width * height];
        for x in 0..width {
            let column = (0..self.height).map(|y| across[y * width + x]);
            for (y, value) in shrink(column, self.height, height).into_iter().enumerate() {
                texels[y * width + x] = value;
            }
        }
        Self {
            width,
            height,
            texels,
        }
    }
}

/// `values` (`from` of them) box-filtered down to `to` (at most `from`),
/// each output the mean of the stretch of the input it spans: output `j`
/// covers inputs `j * from / to .. (j + 1) * from / to`, parts of an
/// input counted by how much of it lies inside.
fn shrink(values: impl Iterator<Item = f32>, from: usize, to: usize) -> Vec<f32> {
    let input: Vec<f32> = values.collect();
    let ratio = from as f32 / to as f32;
    (0..to)
        .map(|j| {
            let (start, end) = (j as f32 * ratio, (j + 1) as f32 * ratio);
            let first = start.floor() as usize;
            let last = (end.ceil() as usize).min(from);
            let sum: f32 = (first..last)
                .map(|i| {
                    let lo = start.max(i as f32);
                    let hi = end.min((i + 1) as f32);
                    input[i] * (hi - lo).max(0.0)
                })
                .sum();
            sum / ratio
        })
        .collect()
}

/// A tip picture as coverage, with its mip pyramid: each level half the
/// size of the one before, down to one texel. A dab or ribbon reads the
/// level whose texels are about one screen pixel, blending the two
/// nearest, so a large picture stamped small is filtered rather than
/// point-sampled and does not alias or shimmer as the size changes.
///
/// An explicitly colored tip also holds three premultiplied color
/// channels. All pyramids are immutable and shared by stroke workers.
#[derive(Clone, Debug, PartialEq)]
pub struct TipImage {
    levels: Arc<[Level]>,
    rgb: Option<Arc<[Vec<Level>; 3]>>,
    /// How many pixels wide it is filtered over: 1, but for a stroke
    /// painted larger than it was drawn ([`Self::blunted`]).
    blunt: f32,
}

impl TipImage {
    /// The picture of `width` by `height` texels whose coverage is
    /// `coverage`, row by row, 0 for none and 255 for full. `None` for an
    /// empty size or when the bytes do not fill it.
    #[must_use]
    pub fn from_coverage(width: usize, height: usize, coverage: &[u8]) -> Option<Self> {
        let texels: Vec<f32> = coverage.iter().map(|&c| f32::from(c) / 255.0).collect();
        Self::from_texels(width, height, texels)
    }

    /// A coverage mask and its straight sRGB8 colors, three bytes per
    /// texel. Filter each channel multiplied by coverage, so a transparent
    /// neighbor cannot tint a soft edge or a smaller stamp.
    #[must_use]
    pub fn from_rgb8(width: usize, height: usize, coverage: &[u8], rgb: &[u8]) -> Option<Self> {
        if width.checked_mul(height)? != coverage.len()
            || coverage.len().checked_mul(3)? != rgb.len()
        {
            return None;
        }
        let mut tip = Self::from_coverage(width, height, coverage)?;
        let colors = std::array::from_fn(|channel| {
            let texels = rgb
                .as_chunks::<3>()
                .0
                .iter()
                .zip(&tip.levels[0].texels)
                .map(|(pixel, alpha)| (f32::from(pixel[channel]) / 255.0) * alpha)
                .collect();
            Self::pyramid(width, height, texels)
        });
        tip.rgb = Some(Arc::new(colors));
        Some(tip)
    }

    /// Whether this picture has colors of its own.
    #[must_use]
    pub fn has_color(&self) -> bool {
        self.rgb.is_some()
    }

    /// Use the picture in the current ink, without copying the mask.
    pub(crate) fn mask(&self) -> Self {
        Self {
            levels: Arc::clone(&self.levels),
            rgb: None,
            blunt: self.blunt,
        }
    }

    /// The same picture stamped as if a pixel were `pixels` wide, so it
    /// shows no more than it does on a canvas that much coarser.
    pub(crate) fn blunted(&self, pixels: f32) -> Self {
        Self {
            blunt: pixels.max(1.0),
            ..self.clone()
        }
    }

    /// How many pixels wide it is filtered over when it is stamped.
    pub(super) const fn blunt(&self) -> f32 {
        self.blunt
    }

    /// As [`Self::from_coverage`], from coverage 0 to 1 (held to that
    /// range).
    #[must_use]
    pub fn from_texels(width: usize, height: usize, texels: Vec<f32>) -> Option<Self> {
        if width == 0 || height == 0 || width.checked_mul(height)? != texels.len() {
            return None;
        }
        let texels = texels
            .into_iter()
            .map(|t| {
                if t.is_finite() {
                    t.clamp(0.0, 1.0)
                } else {
                    0.0
                }
            })
            .collect();
        Some(Self {
            levels: Self::pyramid(width, height, texels).into(),
            rgb: None,
            blunt: 1.0,
        })
    }

    fn pyramid(width: usize, height: usize, texels: Vec<f32>) -> Vec<Level> {
        let mut levels = vec![Level {
            width,
            height,
            texels,
        }];
        while let Some(last) = levels.last() {
            if last.width == 1 && last.height == 1 {
                break;
            }
            let next = last.halved();
            levels.push(next);
        }
        levels
    }

    /// The picture's width, in texels.
    #[must_use]
    pub fn width(&self) -> usize {
        self.levels[0].width
    }

    /// The picture's height, in texels.
    #[must_use]
    pub fn height(&self) -> usize {
        self.levels[0].height
    }

    /// How many levels the pyramid has, the picture itself included.
    #[must_use]
    pub fn levels(&self) -> usize {
        self.levels.len()
    }

    /// The coverage at `(x, y)` in the picture's own texels, read where
    /// one screen pixel spans `footprint` texels: the picture itself,
    /// bilinear, for a footprint up to 1, else a blend of the two levels
    /// whose texels are nearest that size. With `wrap` the picture
    /// repeats along `x` (a ribbon).
    ///
    /// The level is chosen by comparing the footprint with powers of two,
    /// not by a logarithm, so it is the same on every platform.
    #[must_use]
    pub fn sample(&self, x: f32, y: f32, footprint: f32, wrap: bool) -> f32 {
        Self::sample_channel(&self.levels, x, y, footprint, wrap)
    }

    /// Coverage and straight sRGB in the same footprint as [`Self::sample`].
    /// A clear texel has no color, even if it carried RGB bytes on disk.
    #[must_use]
    pub fn sample_color(
        &self,
        x: f32,
        y: f32,
        footprint: f32,
        wrap: bool,
    ) -> (f32, Option<[f32; 3]>) {
        let alpha = self.sample(x, y, footprint, wrap);
        let color = self.rgb.as_ref().filter(|_| alpha > 0.0).map(|channels| {
            std::array::from_fn(|index| {
                (Self::sample_channel(&channels[index], x, y, footprint, wrap) / alpha)
                    .clamp(0.0, 1.0)
            })
        });
        (alpha, color)
    }

    /// The levels a footprint of `footprint` texels is read from: the
    /// first, and the next with its share when both are.
    fn choice(levels: &[Level], footprint: f32) -> (usize, Option<f32>) {
        if footprint.is_nan() || footprint <= 1.0 {
            return (0, None);
        }
        let mut level = 0;
        let mut scale = 1.0_f32;
        while level + 1 < levels.len() && scale * 2.0 <= footprint {
            level += 1;
            scale *= 2.0;
        }
        // Between this level (texels of about `scale`) and the next
        // (about twice).
        let blend = ((footprint - scale) / scale).clamp(0.0, 1.0);
        let between = level + 1 < levels.len() && blend > 0.0;
        (level, between.then_some(blend))
    }

    fn sample_channel(levels: &[Level], x: f32, y: f32, footprint: f32, wrap: bool) -> f32 {
        let (level, blend) = Self::choice(levels, footprint);
        let here = Self::read(levels, level, x, y, wrap);
        let Some(blend) = blend else {
            return here;
        };
        let next = Self::read(levels, level + 1, x, y, wrap);
        here + (next - here) * blend
    }

    /// [`Self::sample`] at many places at once, with one footprint for
    /// all and the picture once: bit for bit the same.
    pub(super) fn sample_run(&self, x: &Run, y: &Run, footprint: f32, out: &mut Run) {
        let (level, blend) = Self::choice(&self.levels, footprint);
        let base = &self.levels[0];
        let read = |level: usize, out: &mut Run| {
            let this = &self.levels[level];
            let ratio = [
                this.width as f32 / base.width as f32,
                this.height as f32 / base.height as f32,
            ];
            this.sample_row(ratio, x, y, out);
        };
        read(level, out);
        if let Some(blend) = blend {
            let mut next = [0.0; RUN];
            read(level + 1, &mut next);
            for (here, next) in out.iter_mut().zip(next) {
                *here += (next - *here) * blend;
            }
        }
    }

    /// Level `level` read at `(x, y)` in the picture's own texels: every
    /// level spans the whole picture, so the point is scaled by how many
    /// of the level's texels fit in the picture each way.
    fn read(levels: &[Level], level: usize, x: f32, y: f32, wrap: bool) -> f32 {
        let (base, this) = (&levels[0], &levels[level]);
        let sx = this.width as f32 / base.width as f32;
        let sy = this.height as f32 / base.height as f32;
        this.sample(x * sx, y * sy, wrap)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_texel_is_read_as_the_plain_rule_says() {
        // The rule spelled out: four texels, each brought into the
        // picture by itself, mixed by how near they are.
        let at = |level: &Level, x: i64, y: i64, wrap: bool| {
            let (w, h) = (level.width as i64, level.height as i64);
            let x = if wrap { x.rem_euclid(w) } else { x };
            if x < 0 || x >= w || y < 0 || y >= h {
                return 0.0;
            }
            level.texels[(y * w + x) as usize]
        };
        for (width, height) in [(1, 1), (2, 3), (5, 4), (16, 9)] {
            let texels = (0..width * height).map(|i| (i * 37 % 11) as f32 / 10.0);
            let level = Level {
                width,
                height,
                texels: texels.collect(),
            };
            for i in 0..4000 {
                let x = (i % 80) as f32 * 0.37 - 12.0 + (i % 3) as f32 * 4096.25;
                let y = (i / 80) as f32 * 0.31 - 4.0;
                for wrap in [false, true] {
                    let (fx, fy) = (x - 0.5, y - 0.5);
                    let (x0, y0) = (fx.floor(), fy.floor());
                    let (wx, wy) = (fx - x0, fy - y0);
                    let (ix, iy) = (x0 as i64, y0 as i64);
                    let row = |y: i64| {
                        at(&level, ix, y, wrap) * (1.0 - wx) + at(&level, ix + 1, y, wrap) * wx
                    };
                    let expected: f32 = row(iy) * (1.0 - wy) + row(iy + 1) * wy;
                    assert_eq!(
                        level.sample(x, y, wrap).to_bits(),
                        expected.to_bits(),
                        "{width}x{height} at {x} {y} {wrap}"
                    );
                }
            }
        }
    }

    #[test]
    fn the_pyramid_halves_down_to_one_texel_and_keeps_the_mean() {
        let image = TipImage::from_coverage(5, 3, &[255; 15]).expect("a picture");
        let sizes: Vec<(usize, usize)> = image.levels.iter().map(|l| (l.width, l.height)).collect();
        assert_eq!(sizes, [(5, 3), (3, 2), (2, 1), (1, 1)]);
        let even = TipImage::from_coverage(
            4,
            4,
            &[
                255, 0, 255, 0, 0, 255, 0, 255, 255, 0, 255, 0, 0, 255, 0, 255,
            ],
        )
        .expect("a checkerboard");
        assert!(
            even.levels[1]
                .texels
                .iter()
                .all(|&t| (t - 0.5).abs() < 1.0e-6)
        );
        assert!((even.levels[2].texels[0] - 0.5).abs() < 1.0e-6);
    }

    #[test]
    fn every_level_spans_the_picture_so_a_repeat_has_no_seam() {
        // Full pictures of awkward widths, read wrapped along their
        // middle row at every size: full everywhere, at every repeat.
        for width in [3_usize, 5, 6, 7, 12, 20] {
            let image = TipImage::from_coverage(width, 9, &vec![255; width * 9]).expect("full");
            for footprint in [1.0_f32, 1.3, 2.0, 2.9, 4.0, 7.5, 16.0] {
                for step in 0..200 {
                    let x = step as f32 * 0.173;
                    let v = image.sample(x, 4.5, footprint, true);
                    assert!(
                        (v - 1.0).abs() < 1.0e-5,
                        "width {width}, footprint {footprint}, at {x}: {v}"
                    );
                }
            }
            // And an odd side is shared out, not padded: still full.
            assert!(
                image
                    .levels
                    .iter()
                    .all(|l| l.texels.iter().all(|&t| (t - 1.0).abs() < 1.0e-5))
            );
        }
        // A stripe pattern keeps its mean at every level.
        let stripes: Vec<u8> = (0..7 * 3)
            .map(|i| if i % 7 < 3 { 255 } else { 0 })
            .collect();
        let image = TipImage::from_coverage(7, 3, &stripes).expect("stripes");
        for level in image.levels.iter() {
            let mean = level.texels.iter().sum::<f32>() / level.texels.len() as f32;
            assert!((mean - 3.0 / 7.0).abs() < 1.0e-5, "{mean}");
        }
    }

    #[test]
    fn a_bad_size_is_no_picture() {
        assert!(TipImage::from_coverage(0, 4, &[]).is_none());
        assert!(TipImage::from_coverage(2, 2, &[0; 3]).is_none());
    }

    #[test]
    fn sampling_is_bilinear_and_empty_outside() {
        let image = TipImage::from_coverage(2, 1, &[0, 255]).expect("a picture");
        assert_eq!(image.sample(0.5, 0.5, 1.0, false), 0.0);
        assert_eq!(image.sample(1.5, 0.5, 1.0, false), 1.0);
        assert!((image.sample(1.0, 0.5, 1.0, false) - 0.5).abs() < 1.0e-6);
        assert_eq!(image.sample(-3.0, 0.5, 1.0, false), 0.0);
        // Wrapped, the left neighbour of texel 0 is texel 1.
        assert!((image.sample(0.0, 0.5, 1.0, true) - 0.5).abs() < 1.0e-6);
    }

    #[test]
    fn a_fine_pattern_read_small_is_its_mean() {
        // One-texel stripes read with a footprint of 8 texels.
        let stripes: Vec<u8> = (0..64 * 64)
            .map(|i| if i % 2 == 0 { 255 } else { 0 })
            .collect();
        let image = TipImage::from_coverage(64, 64, &stripes).expect("stripes");
        for x in 0..32 {
            let v = image.sample(20.0 + x as f32 * 0.37, 30.0, 8.0, false);
            assert!((v - 0.5).abs() < 0.02, "{v} at step {x}");
        }
    }
}
