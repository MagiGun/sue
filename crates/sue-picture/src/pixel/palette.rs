//! The colors of a picture: counting them, finding the few that stand
//! for it best, and painting it with only those.

use std::collections::HashMap;

use sue_brush::pixel::dither::Dither;

use crate::depth::Depth;

/// The most colors a [`Palette`] holds.
pub const MOST: usize = 256;

/// The colors a picture is reduced to, each once.
#[derive(Clone, Copy, PartialEq)]
pub struct Palette {
    colors: [[u8; 3]; MOST],
    count: u16,
}

impl std::fmt::Debug for Palette {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Palette({} colors)", self.count)
    }
}

impl Palette {
    /// The first [`MOST`] different colors of `colors`.
    #[must_use]
    pub fn of(colors: impl IntoIterator<Item = [u8; 3]>) -> Self {
        let mut out = Self {
            colors: [[0; 3]; MOST],
            count: 0,
        };
        for color in colors {
            let count = usize::from(out.count);
            if count == MOST {
                break;
            }
            if !out.colors().contains(&color) {
                out.colors[count] = color;
                out.count += 1;
            }
        }
        out
    }

    /// Its colors, in the order given.
    #[must_use]
    pub fn colors(&self) -> &[[u8; 3]] {
        &self.colors[..usize::from(self.count)]
    }
}

/// `rgb` as the eye tells colors apart (Oklab: lightness, then green to
/// red and blue to yellow).
fn seen(rgb: [u8; 3]) -> [f32; 3] {
    let [r, g, b] = rgb.map(|v| {
        let v = f32::from(v) / 255.0;
        if v <= 0.040_45 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    });
    let l = (0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
    let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
    [
        0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
        1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
        0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s,
    ]
}

/// How far apart two colors look, squared.
fn apart(a: [f32; 3], b: [f32; 3]) -> f32 {
    (0..3).map(|i| (a[i] - b[i]) * (a[i] - b[i])).sum()
}

/// `colors` in the order people lay out a set: the grays from dark to
/// light, then hue by hue, each from dark to light.
#[must_use]
pub fn arranged(mut colors: Vec<[u8; 3]>) -> Vec<[u8; 3]> {
    /// How many hues are told apart.
    const HUES: f32 = 12.0;
    colors.sort_by_cached_key(|rgb| {
        let [light, a, b] = seen(*rgb);
        let hue = if a.hypot(b) < 0.02 {
            0
        } else {
            1 + (b.atan2(a).rem_euclid(std::f32::consts::TAU) / std::f32::consts::TAU * HUES) as u32
        };
        (hue, (light * 4096.0) as u32, *rgb)
    });
    colors
}

/// How many pixels have each color.
#[derive(Clone, Debug, Default)]
pub struct Count {
    colors: HashMap<[u8; 3], u64>,
}

impl Count {
    /// Counts straight RGBA `pixels`, the clear ones left out.
    pub fn add<S: Depth>(&mut self, pixels: &[S]) {
        // Pixels side by side are mostly alike.
        let mut run: ([u8; 3], u64) = ([0; 3], 0);
        for pixel in pixels.as_chunks::<4>().0 {
            if pixel[3].level() <= 0.0 {
                continue;
            }
            let rgb = bytes(pixel);
            if rgb == run.0 {
                run.1 += 1;
                continue;
            }
            self.take(run);
            run = (rgb, 1);
        }
        self.take(run);
    }

    fn take(&mut self, (rgb, count): ([u8; 3], u64)) {
        if count > 0 {
            *self.colors.entry(rgb).or_default() += count;
        }
    }

    /// How many different colors there are.
    #[must_use]
    pub fn len(&self) -> usize {
        self.colors.len()
    }

    /// `true` when nothing was counted.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.colors.is_empty()
    }

    /// The `most` colors that stand for the picture best, each one of its
    /// own; all of them when there are no more. [`arranged`].
    #[must_use]
    pub fn best(&self, most: usize) -> Vec<[u8; 3]> {
        let most = most.clamp(1, MOST);
        if self.colors.len() <= most {
            return arranged(self.colors.keys().copied().collect());
        }
        let mut points = self.points();
        // Cuts the group whose colors differ most in two, until there are
        // enough groups.
        let mut groups = vec![Group::of(&mut points)];
        while groups.len() < most {
            let Some(widest) = (0..groups.len())
                .filter(|index| groups[*index].points.len() > 1)
                .max_by(|a, b| groups[*a].spread.total_cmp(&groups[*b].spread))
            else {
                break;
            };
            let [low, high] = groups.swap_remove(widest).cut();
            groups.extend([low, high]);
        }
        let mut means: Vec<[f32; 3]> = groups.iter().map(|group| group.mean).collect();
        drop(groups);
        // Every color to the mean nearest to it, and the means again.
        for _ in 0..4 {
            let mut sums = vec![([0.0_f32; 3], 0.0_f32); means.len()];
            for point in &points {
                let (sum, weight) = &mut sums[nearest(&means, point.at)];
                (0..3).for_each(|i| sum[i] += point.at[i] * point.weight);
                *weight += point.weight;
            }
            for (mean, (sum, weight)) in means.iter_mut().zip(sums) {
                if weight > 0.0 {
                    *mean = sum.map(|v| v / weight);
                }
            }
        }
        // The picture's own color nearest to each mean.
        let mut own: Vec<Option<(f32, [u8; 3])>> = vec![None; means.len()];
        for point in &points {
            let index = nearest(&means, point.at);
            let far = apart(means[index], point.at);
            if own[index].is_none_or(|(least, _)| far < least) {
                own[index] = Some((far, point.rgb));
            }
        }
        arranged(own.into_iter().flatten().map(|(_, rgb)| rgb).collect())
    }

    /// The colors to choose from; of a photograph's many, the commonest
    /// of each that look the same.
    fn points(&self) -> Vec<Point> {
        /// As many as are looked at one by one.
        const ENOUGH: usize = 1 << 15;
        let mut all: Vec<([u8; 3], u64)> = self
            .colors
            .iter()
            .map(|(rgb, count)| (*rgb, *count))
            .collect();
        // The commonest first; equal ones by color, so the same picture
        // gives the same set every time.
        all.sort_unstable_by_key(|(rgb, count)| (std::cmp::Reverse(*count), *rgb));
        if all.len() > ENOUGH {
            let mut kept: Vec<([u8; 3], u64)> = Vec::new();
            let mut places: HashMap<[u8; 3], usize> = HashMap::new();
            for (rgb, count) in all {
                match places.entry(rgb.map(|v| v >> 3)) {
                    std::collections::hash_map::Entry::Occupied(at) => kept[*at.get()].1 += count,
                    std::collections::hash_map::Entry::Vacant(at) => {
                        at.insert(kept.len());
                        kept.push((rgb, count));
                    }
                }
            }
            all = kept;
        }
        all.into_iter()
            .map(|(rgb, count)| Point {
                rgb,
                at: seen(rgb),
                // A few pixels of a bright color matter as well.
                weight: (count as f32).sqrt(),
            })
            .collect()
    }
}

/// A color of a picture.
#[derive(Clone, Copy, Debug)]
struct Point {
    rgb: [u8; 3],
    at: [f32; 3],
    weight: f32,
}

/// Colors that are to become one.
struct Group<'a> {
    points: &'a mut [Point],
    mean: [f32; 3],
    /// Along which of the three they differ most, and how much in all.
    axis: usize,
    spread: f32,
}

impl<'a> Group<'a> {
    fn of(points: &'a mut [Point]) -> Self {
        let weight: f32 = points.iter().map(|point| point.weight).sum();
        let each = |f: &dyn Fn(&Point, usize) -> f32| {
            [0, 1, 2].map(|i| {
                points
                    .iter()
                    .map(|point| f(point, i) * point.weight)
                    .sum::<f32>()
            })
        };
        let mean = each(&|point, i| point.at[i]).map(|sum| sum / weight.max(1.0e-6));
        let spread = each(&|point, i| (point.at[i] - mean[i]).powi(2));
        let axis = (0..3)
            .max_by(|a, b| spread[*a].total_cmp(&spread[*b]))
            .unwrap_or(0);
        Self {
            points,
            mean,
            axis,
            spread: spread[axis],
        }
    }

    /// Two of it, cut at its mean.
    fn cut(self) -> [Self; 2] {
        let (axis, at) = (self.axis, self.mean[self.axis]);
        self.points
            .sort_unstable_by(|a, b| a.at[axis].total_cmp(&b.at[axis]).then(a.rgb.cmp(&b.rgb)));
        let low = self
            .points
            .partition_point(|point| point.at[axis] <= at)
            .clamp(1, self.points.len() - 1);
        let (low, high) = self.points.split_at_mut(low);
        [Self::of(low), Self::of(high)]
    }
}

/// Which of `colors` looks nearest to `at`.
fn nearest(colors: &[[f32; 3]], at: [f32; 3]) -> usize {
    let mut best = (f32::INFINITY, 0);
    for (index, color) in colors.iter().enumerate() {
        let far = apart(*color, at);
        if far < best.0 {
            best = (far, index);
        }
    }
    best.1
}

fn bytes<S: Depth>(pixel: &[S; 4]) -> [u8; 3] {
    [0, 1, 2].map(|i| pixel[i].level().round() as u8)
}

/// What stands between two of the colors a picture is reduced to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mixing {
    /// The nearer one: plain areas.
    #[default]
    None,
    /// A pattern of both, fixed to the picture's pixels.
    Ordered(Dither),
    /// What a pixel is off by goes on to the next ones (Floyd and
    /// Steinberg's error diffusion).
    Diffusion,
}

impl Mixing {
    /// Every way, in the order a dialog offers them.
    pub const ALL: [Self; 6] = [
        Self::None,
        Self::Ordered(Dither::Checker),
        Self::Ordered(Dither::Bayer2),
        Self::Ordered(Dither::Bayer4),
        Self::Ordered(Dither::Bayer8),
        Self::Diffusion,
    ];
}

/// Painting a picture with the colors of a palette only.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reduce {
    /// The colors.
    pub palette: Palette,
    /// What stands between two of them.
    pub mixing: Mixing,
    /// Pixels are full or clear: half transparent ones would show other
    /// colors.
    pub hard: bool,
}

impl Reduce {
    /// Gives every pixel of straight RGBA `pixels`, `width` across with
    /// its first at `offset` in the picture, one of the palette's colors.
    pub fn apply<S: Depth>(&self, pixels: &mut [S], width: u32, offset: [i64; 2]) {
        let colors = self.palette.colors();
        let stride = width as usize * 4;
        if stride == 0 {
            return;
        }
        if self.hard {
            for pixel in pixels.as_chunks_mut::<4>().0 {
                *pixel = if pixel[3].level() >= 127.5 {
                    [pixel[0], pixel[1], pixel[2], S::round(255.0)]
                } else {
                    [S::ZERO; 4]
                };
            }
        }
        if colors.is_empty() {
            return;
        }
        let finder = Finder {
            colors,
            seen: colors.iter().map(|rgb| seen(*rgb)).collect(),
        };
        match self.mixing {
            Mixing::None => finder.each(pixels, stride, |rgb| finder.nearest(rgb), |near, _| near),
            Mixing::Ordered(dither) => finder.each(
                pixels,
                stride,
                |rgb| finder.pair(rgb),
                |(low, high, share), [x, y]| {
                    let at = [x as i64 + offset[0], y as i64 + offset[1]];
                    if dither.takes(at, share) { high } else { low }
                },
            ),
            Mixing::Diffusion => finder.diffuse(pixels, stride),
        }
    }
}

/// Looks colors up in a palette.
struct Finder<'a> {
    colors: &'a [[u8; 3]],
    seen: Vec<[f32; 3]>,
}

impl Finder<'_> {
    fn nearest(&self, rgb: [u8; 3]) -> usize {
        nearest(&self.seen, seen(rgb))
    }

    /// The two colors a pattern makes `rgb` of, in the palette's order,
    /// and how much of the second it takes. A color of the palette is
    /// itself, and two that are far apart must come nearer to `rgb` than
    /// its nearest color by more.
    fn pair(&self, rgb: [u8; 3]) -> (usize, usize, f32) {
        /// How much a pattern of two colors that differ shows.
        const GRAIN: f32 = 0.05;
        let at = seen(rgb);
        let first = nearest(&self.seen, at);
        let from = self.seen[first];
        let mut best = (apart(from, at), first, 0.0);
        for (index, color) in self.seen.iter().enumerate() {
            let wide = apart(from, *color);
            if wide <= 0.0 {
                continue;
            }
            let along: f32 = (0..3)
                .map(|i| (at[i] - from[i]) * (color[i] - from[i]))
                .sum();
            let share = (along / wide).clamp(0.0, 0.5);
            let mixed = [0, 1, 2].map(|i| from[i] + (color[i] - from[i]) * share);
            let off = apart(mixed, at) + GRAIN * wide * share;
            if off < best.0 {
                best = (off, index, share);
            }
        }
        let (_, second, share) = best;
        if first <= second {
            (first, second, share)
        } else {
            (second, first, 1.0 - share)
        }
    }

    /// Gives each pixel the color `choose` says for what `find` found of
    /// its color and its place, many rows at a time.
    fn each<S: Depth, T: Copy>(
        &self,
        pixels: &mut [S],
        stride: usize,
        find: impl Fn([u8; 3]) -> T + Sync,
        choose: impl Fn(T, [usize; 2]) -> usize + Sync,
    ) {
        /// How many rows one thread does before it asks for more.
        const ROWS: usize = 64;
        sue_core::pixels::in_bands(pixels, stride * ROWS, |band, rows| {
            let mut known: HashMap<[u8; 3], T> = HashMap::new();
            let mut last: Option<([u8; 3], T)> = None;
            for (y, row) in rows.chunks_mut(stride).enumerate() {
                for (x, pixel) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                    if pixel[3].level() <= 0.0 {
                        continue;
                    }
                    let rgb = bytes(pixel);
                    let found = match last {
                        Some((same, found)) if same == rgb => found,
                        _ => *known.entry(rgb).or_insert_with(|| find(rgb)),
                    };
                    last = Some((rgb, found));
                    let color = self.colors[choose(found, [x, band * ROWS + y])];
                    for (channel, value) in pixel.iter_mut().zip(color) {
                        *channel = S::round(f32::from(value));
                    }
                }
            }
        });
    }

    /// Each pixel's nearest color, what it is off by given on to those
    /// after it, the rows there and back in turn.
    fn diffuse<S: Depth>(&self, pixels: &mut [S], stride: usize) {
        let width = stride / 4;
        let mut known: HashMap<[u8; 3], usize> = HashMap::new();
        // What this row and the next one are off by, a pixel more on
        // either side.
        let mut off = [vec![[0.0_f32; 3]; width + 2], vec![[0.0_f32; 3]; width + 2]];
        for (y, row) in pixels.chunks_mut(stride).enumerate() {
            let row = row.as_chunks_mut::<4>().0;
            let forth = y % 2 == 0;
            for step in 0..row.len() {
                let x = if forth { step } else { row.len() - 1 - step };
                let pixel = &mut row[x];
                if pixel[3].level() <= 0.0 {
                    continue;
                }
                let want =
                    [0, 1, 2].map(|i| (pixel[i].level() + off[0][x + 1][i]).clamp(0.0, 255.0));
                let rgb = want.map(|v| v.round() as u8);
                let color = self.colors[*known.entry(rgb).or_insert_with(|| self.nearest(rgb))];
                for i in 0..3 {
                    pixel[i] = S::round(f32::from(color[i]));
                    let error = (want[i] - f32::from(color[i])) / 16.0;
                    let (next, back) = if forth { (x + 2, x) } else { (x, x + 2) };
                    off[0][next][i] += error * 7.0;
                    off[1][back][i] += error * 3.0;
                    off[1][x + 1][i] += error * 5.0;
                    off[1][next][i] += error;
                }
            }
            off.swap(0, 1);
            off[1].fill([0.0; 3]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    /// A soft picture of many colors, some of it clear or half clear.
    fn soft([w, h]: [u32; 2]) -> Vec<u8> {
        (0..w * h)
            .flat_map(|i| {
                let (x, y) = (i % w, i / w);
                let alpha = match x * 8 / w {
                    0 => 0,
                    1 => 100,
                    2 => 180,
                    _ => 255,
                };
                [
                    (x * 255 / w) as u8,
                    (y * 255 / h) as u8,
                    ((x + y) * 3 % 256) as u8,
                    alpha,
                ]
            })
            .collect()
    }

    fn colors(pixels: &[u8]) -> BTreeSet<[u8; 3]> {
        let pixels = pixels.as_chunks::<4>().0.iter();
        pixels
            .filter(|pixel| pixel[3] > 0)
            .map(|pixel| [pixel[0], pixel[1], pixel[2]])
            .collect()
    }

    const SET: [[u8; 3]; 6] = [
        [20, 16, 40],
        [240, 236, 210],
        [200, 60, 50],
        [60, 120, 190],
        [90, 170, 80],
        [230, 180, 60],
    ];

    #[test]
    fn a_reduced_picture_has_colors_of_the_set_only() {
        let size = [96, 70];
        let set: BTreeSet<[u8; 3]> = SET.into_iter().collect();
        for mixing in Mixing::ALL {
            for hard in [true, false] {
                let mut pixels = soft(size);
                let reduce = Reduce {
                    palette: Palette::of(SET),
                    mixing,
                    hard,
                };
                reduce.apply(&mut pixels, size[0], [0, 0]);
                let found = colors(&pixels);
                assert!(found.is_subset(&set), "{mixing:?} {found:?}");
                assert!(found.len() > 3, "{mixing:?}");
                let alphas: BTreeSet<u8> = pixels.iter().skip(3).step_by(4).copied().collect();
                let wanted: &[u8] = if hard { &[0, 255] } else { &[0, 100, 180, 255] };
                assert_eq!(alphas, wanted.iter().copied().collect(), "{mixing:?}");
                // Done again it stays as it is.
                let once = pixels.clone();
                reduce.apply(&mut pixels, size[0], [0, 0]);
                assert!(pixels == once, "{mixing:?}");
            }
        }
    }

    #[test]
    fn a_pattern_is_fixed_to_the_picture_wherever_the_layer_starts() {
        let size = [96_u32, 70];
        let reduce = Reduce {
            palette: Palette::of(SET),
            mixing: Mixing::Ordered(Dither::Bayer4),
            hard: true,
        };
        let mut whole = soft(size);
        reduce.apply(&mut whole, size[0], [0, 0]);
        // The same pixels from the fifth column and third row on.
        let part = |from: &[u8]| -> Vec<u8> {
            (3..size[1] as usize)
                .flat_map(|y| from[(y * 96 + 5) * 4..(y + 1) * 96 * 4].to_vec())
                .collect()
        };
        let mut alone = part(&soft(size));
        reduce.apply(&mut alone, size[0] - 5, [5, 3]);
        assert!(alone == part(&whole));
    }

    #[test]
    fn a_gray_between_black_and_white_is_a_pattern_of_both() {
        for mixing in [Mixing::Ordered(Dither::Bayer8), Mixing::Diffusion] {
            let mut pixels: Vec<u8> = [118, 118, 118, 255].repeat(64 * 64);
            let reduce = Reduce {
                palette: Palette::of([[0; 3], [255; 3]]),
                mixing,
                hard: true,
            };
            reduce.apply(&mut pixels, 64, [0, 0]);
            let white = pixels.iter().step_by(4).filter(|v| **v == 255).count();
            assert!((1600..2500).contains(&white), "{mixing:?}: {white}");
        }
    }

    #[test]
    fn the_best_colors_are_the_pictures_own() {
        let size = [96, 70];
        let pixels = soft(size);
        let mut count = Count::default();
        count.add(&pixels);
        let own = colors(&pixels);
        assert_eq!(count.len(), own.len());
        for most in [2, 8, 32, 256] {
            let best = count.best(most);
            let set: BTreeSet<[u8; 3]> = best.iter().copied().collect();
            assert_eq!(set.len(), best.len(), "each once");
            assert!(
                best.len() <= most && best.len() * 5 >= most * 4,
                "{}",
                best.len()
            );
            assert!(set.is_subset(&own));
            assert_eq!(count.best(most), best, "the same every time");
        }
        // Flat colors are found one and all, however few pixels they have.
        let mut flat: Vec<u8> = Vec::new();
        for (index, [r, g, b]) in SET.into_iter().enumerate() {
            flat.extend([r, g, b, 255].repeat(1 + index * 400));
        }
        let mut count = Count::default();
        count.add(&flat);
        let all: BTreeSet<[u8; 3]> = count.best(6).into_iter().collect();
        assert_eq!(all, SET.into_iter().collect());
        assert_eq!(count.best(16).len(), 6);
    }

    #[test]
    fn a_set_runs_from_dark_to_light_hue_by_hue() {
        let set = arranged(vec![
            [255, 255, 255],
            [250, 120, 110],
            [0, 0, 0],
            [110, 20, 15],
            [128, 128, 128],
            [200, 60, 50],
        ]);
        assert_eq!(
            set,
            [
                [0, 0, 0],
                [128, 128, 128],
                [255, 255, 255],
                [110, 20, 15],
                [200, 60, 50],
                [250, 120, 110],
            ]
        );
    }

    #[test]
    fn a_palette_keeps_each_color_once_and_no_more_than_it_holds() {
        let palette = Palette::of([[1, 2, 3], [4, 5, 6], [1, 2, 3]]);
        assert_eq!(palette.colors(), [[1, 2, 3], [4, 5, 6]]);
        let many = Palette::of((0..=255).flat_map(|r| [[r, 0, 0], [r, 1, 0]]));
        assert_eq!(many.colors().len(), MOST);
    }
}
