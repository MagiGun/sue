//! Look only in the chosen edge strip. Work in sheet pixels throughout,
//! with the origin at the top left corner and pixel centres at halves.

use sue_core::RasterTile2D;

use super::Margin;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Hole {
    pub at: [f64; 2],
    bounds: [u32; 4],
    seed: [u32; 2],
    width: f64,
    height: f64,
    area: f64,
    shape: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Marks {
    pub holes: Vec<Hole>,
    quality: f64,
}

impl Margin {
    fn horizontal(self) -> bool {
        matches!(self, Self::Top | Self::Bottom)
    }

    /// u runs along the edge, v inward.
    fn pixel(self, u: usize, v: usize, [w, h]: [usize; 2]) -> [usize; 2] {
        match self {
            Self::Top => [u, v],
            Self::Bottom => [u, h - 1 - v],
            Self::Left => [v, u],
            Self::Right => [w - 1 - v, u],
        }
    }

    fn point(self, [x, y]: [f64; 2]) -> [f64; 2] {
        if self.horizontal() { [x, y] } else { [y, x] }
    }
}

pub(super) fn light(pixel: &[u8]) -> u32 {
    (299 * u32::from(pixel[0]) + 587 * u32::from(pixel[1]) + 114 * u32::from(pixel[2]) + 500) / 1000
}

/// Ignore RGB hidden in clear pixels. A dark backing should show
/// through the holes and contrast strongly with the paper.
fn strip(tile: &RasterTile2D, side: Margin, depth: u32) -> Result<(Vec<u8>, usize), String> {
    let size = [tile.width() as usize, tile.height() as usize];
    let [along, across] = if side.horizontal() {
        size
    } else {
        [size[1], size[0]]
    };
    let rows = (across * depth.clamp(5, 35) as usize / 100).min(across);
    if along < 24 || rows < 5 {
        return Err(tr!("scan-no-marks"));
    }
    let pixels = tile.bytes().ok_or_else(|| tr!("scan-format"))?;
    let mut mask = Vec::with_capacity(along * rows);
    let mut levels = [0usize; 256];
    for v in 0..rows {
        for u in 0..along {
            let [x, y] = side.pixel(u, v, size);
            let i = (y * size[0] + x) * 4;
            let value = 255 - (255 - light(&pixels[i..])) * u32::from(pixels[i + 3]) / 255;
            levels[value as usize] += 1;
            mask.push(value as u8);
        }
    }
    let mut count = 0;
    let paper = levels
        .iter()
        .position(|&n| {
            count += n;
            count >= mask.len() * 3 / 4
        })
        .unwrap_or(255);
    let dark = levels.iter().position(|&n| n > 0).unwrap_or(255);
    if paper < 150 || paper.saturating_sub(dark) < 64 {
        return Err(tr!("scan-no-marks"));
    }
    let threshold = ((dark + paper) / 2).min(172) as u8;
    for value in &mut mask {
        *value = u8::from(*value <= threshold);
    }
    Ok((mask, along))
}

/// Measure each dark component in one pass over the mask. Flood runs,
/// rather than retaining a list of all pixels in a scanner border.
fn candidates(tile: &RasterTile2D, side: Margin, depth: u32) -> Result<Vec<Hole>, String> {
    let size = [tile.width() as usize, tile.height() as usize];
    let (mut mask, w) = strip(tile, side, depth)?;
    let h = mask.len() / w;
    let mut holes = Vec::new();
    let mut runs = Vec::new();
    for start in 0..mask.len() {
        if mask[start] == 0 {
            continue;
        }
        let (mut x0, mut x1, mut y0, mut y1) = (w, 0, h, 0);
        let (mut area, mut sx, mut sy) = (0.0, 0.0, 0.0);
        runs.push(start);
        while let Some(index) = runs.pop() {
            if mask[index] == 0 {
                continue;
            }
            let y = index / w;
            let mut left = index % w;
            let mut right = left + 1;
            while left > 0 && mask[y * w + left - 1] != 0 {
                left -= 1;
            }
            while right < w && mask[y * w + right] != 0 {
                right += 1;
            }
            mask[y * w + left..y * w + right].fill(0);
            let n = (right - left) as f64;
            area += n;
            sx += n * (left + right) as f64 / 2.0;
            sy += n * (y as f64 + 0.5);
            x0 = x0.min(left);
            x1 = x1.max(right);
            y0 = y0.min(y);
            y1 = y1.max(y + 1);
            for row in [y.wrapping_sub(1), y + 1] {
                if row >= h {
                    continue;
                }
                let mut dark = false;
                for x in left.saturating_sub(1)..(right + 1).min(w) {
                    let next = row * w + x;
                    if mask[next] != 0 && !dark {
                        runs.push(next);
                    }
                    dark = mask[next] != 0;
                }
            }
        }
        // A clipped mark gives a biased centre. Reject it instead of
        // silently shifting a whole drawing by that error.
        if x0 == 0 || y0 == 0 || x1 == w || y1 == h {
            continue;
        }
        let width = (x1 - x0) as f64;
        let height = (y1 - y0) as f64;
        let ratio = width / height;
        let coverage = area / (width * height);
        if width.min(height) < 3.0
            || width > w as f64 * 0.16
            || height > h as f64 * 0.75
            || height > w as f64 * 0.10
            || !(0.65..=5.8).contains(&ratio)
            || coverage < 0.50
        {
            continue;
        }
        let u = sx / area;
        let v = sy / area;
        let asymmetry = ((u - (x0 + x1) as f64 * 0.5) / width).abs()
            + ((v - (y0 + y1) as f64 * 0.5) / height).abs();
        if asymmetry > 0.15 {
            continue;
        }
        let shape = 1.0 - asymmetry - (coverage - 0.81).abs() * 0.55;
        let [l, t] = side.pixel(x0, y0, size);
        let [r, b] = side.pixel(x1 - 1, y1 - 1, size);
        let at = match side {
            Margin::Top => [u, v],
            Margin::Bottom => [u, size[1] as f64 - v],
            Margin::Left => [v, u],
            Margin::Right => [size[0] as f64 - v, u],
        };
        holes.push(Hole {
            at,
            seed: side.pixel(start % w, start / w, size).map(|v| v as u32),
            bounds: [l.min(r), t.min(b), l.max(r) + 1, t.max(b) + 1].map(|v| v as u32),
            width,
            height,
            area,
            shape,
        });
        if holes.len() > 32 {
            return Err(tr!("scan-ambiguous"));
        }
    }
    holes.sort_by(|a, b| side.point(a.at)[0].total_cmp(&side.point(b.at)[0]));
    Ok(holes)
}

fn different(a: f64, b: f64) -> f64 {
    (a - b).abs() / a.max(b)
}

fn round(hole: &Hole) -> bool {
    (0.72..=1.38).contains(&(hole.width / hole.height))
        && hole.area < hole.width * hole.height * 0.94
}

/// A centre punch between two similar slots or round punches, or a
/// distinctly separated pair of round holes on two-hole paper.
pub(super) fn detect(tile: &RasterTile2D, side: Margin, depth: u32) -> Result<Marks, String> {
    let holes = candidates(tile, side, depth)?;
    let along = if side.horizontal() {
        tile.width()
    } else {
        tile.height()
    };
    let mut best: Option<(f64, [usize; 3])> = None;
    let mut second = 0.0_f64;
    for (i, left) in holes.iter().enumerate() {
        for (j, right) in holes.iter().enumerate().skip(i + 1) {
            let [x0, y0] = side.point(left.at);
            let [x1, y1] = side.point(right.at);
            let span = x1 - x0;
            let mismatch = different(left.area, right.area)
                .max(different(left.width, right.width))
                .max(different(left.height, right.height));
            if span < f64::from(along) * 0.22
                || span < 4.0 * left.width.max(right.width)
                || (y1 - y0).abs() > span * 0.2
                || mismatch > 0.32
            {
                continue;
            }
            let outer = (left.shape + right.shape) / 2.0 - 0.40 * mismatch;
            if holes.len() == 2
                && round(left)
                && round(right)
                && outer >= 0.78
                && ((x0 + x1) / f64::from(along) - 1.0).abs() < 0.25
            {
                return Ok(Marks {
                    holes: vec![*left, *right],
                    quality: outer,
                });
            }
            for (k, mid) in holes.iter().enumerate().take(j).skip(i + 1) {
                if !round(mid) || !(0.55..=2.7).contains(&(mid.height / left.height)) {
                    continue;
                }
                let [x, y] = side.point(mid.at);
                let off_centre = ((x - x0) / span - 0.5).abs();
                let off_line = (y - (y0 + (y1 - y0) * (x - x0) / span)).abs() / mid.height;
                if off_centre > 0.045 || off_line > 0.32 {
                    continue;
                }
                let score = (2.0 * outer + mid.shape) / 3.0 - 2.0 * off_centre - 0.35 * off_line;
                if best.is_none_or(|(previous, _)| score > previous) {
                    if let Some((previous, _)) = best {
                        second = second.max(previous);
                    }
                    best = Some((score, [i, k, j]));
                } else {
                    second = second.max(score);
                }
            }
        }
    }
    let (quality, indices) = best
        .filter(|(score, _)| *score >= 0.70)
        .ok_or_else(|| tr!("scan-no-marks"))?;
    if quality - second < 0.085 {
        return Err(tr!("scan-ambiguous"));
    }
    Ok(Marks {
        holes: indices.map(|i| holes[i]).to_vec(),
        quality,
    })
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Pose {
    pub angle: f64,
    pub shift: [f64; 2],
    pub confidence: f64,
}

fn rotate([x, y]: [f64; 2], (sin, cos): (f64, f64)) -> [f64; 2] {
    [cos * x - sin * y, sin * x + cos * y]
}

impl Pose {
    pub fn map(self, at: [f64; 2]) -> [f64; 2] {
        let [x, y] = rotate(at, self.angle.sin_cos());
        [x + self.shift[0], y + self.shift[1]]
    }

    pub fn inverse(self, [x, y]: [f64; 2]) -> [f64; 2] {
        rotate(
            [x - self.shift[0], y - self.shift[1]],
            (-self.angle).sin_cos(),
        )
    }
}

impl Marks {
    /// Remove the detected component and its fringe only. For example,
    /// a disconnected pencil dot in a circular hole's bounding box stays.
    pub fn clear(&self, bytes: &mut [u8], [w, h]: [u32; 2], paper: u32) {
        let mut stack = Vec::new();
        for hole in &self.holes {
            let [x0, y0, x1, y1] = hole.bounds;
            stack.push(hole.seed);
            while let Some([x, y]) = stack.pop() {
                let i = (y as usize * w as usize + x as usize) * 4;
                let pixel = &mut bytes[i..i + 4];
                if pixel[3] == 0 || light(pixel) >= paper.max(180) {
                    continue;
                }
                pixel.fill(255);
                for yy in y.saturating_sub(1).max(y0.saturating_sub(1))..=(y + 1).min(y1).min(h - 1)
                {
                    for xx in
                        x.saturating_sub(1).max(x0.saturating_sub(1))..=(x + 1).min(x1).min(w - 1)
                    {
                        if [xx, yy] != [x, y] {
                            stack.push([xx, yy]);
                        }
                    }
                }
            }
        }
    }

    fn middle(&self) -> [f64; 2] {
        let mut sum = [0.0; 2];
        for hole in &self.holes {
            sum[0] += hole.at[0];
            sum[1] += hole.at[1];
        }
        sum.map(|value| value / self.holes.len() as f64)
    }

    /// Best rigid fit to the first drawing, with no scale or shear. A
    /// scanner setting change must not masquerade as a new camera move.
    pub fn align(&self, first: &Self, size: [u32; 2]) -> Result<Pose, String> {
        let bad = || tr!("scan-bad-match");
        if self.holes.len() != first.holes.len() {
            return Err(bad());
        }
        let (a, b) = (self.middle(), first.middle());
        let (mut cross, mut dot) = (0.0, 0.0);
        let mut mismatch = 0.0_f64;
        for (source, target) in self.holes.iter().zip(&first.holes) {
            let (x, y) = (source.at[0] - a[0], source.at[1] - a[1]);
            let (u, v) = (target.at[0] - b[0], target.at[1] - b[1]);
            cross += x * v - y * u;
            dot += x * u + y * v;
            mismatch = mismatch.max(different(source.area, target.area));
            if round(source) != round(target) {
                return Err(bad());
            }
        }
        let angle = cross.atan2(dot);
        let centre = rotate(a, angle.sin_cos());
        let mut pose = Pose {
            angle,
            shift: [b[0] - centre[0], b[1] - centre[1]],
            confidence: self.quality.min(first.quality),
        };
        let mut residual = 0.0_f64;
        for (source, target) in self.holes.iter().zip(&first.holes) {
            let [x, y] = pose.map(source.at);
            residual = residual.max((x - target.at[0]).hypot(y - target.at[1]));
        }
        let [first, .., last] = first.holes.as_slice() else {
            return Err(bad());
        };
        let span = (first.at[0] - last.at[0]).hypot(first.at[1] - last.at[1]);
        let tolerance = (span * 0.005).clamp(1.25, 6.0);
        let mid = size.map(|value| f64::from(value) * 0.5);
        let moved = pose.map(mid);
        if angle.abs() > 9.0_f64.to_radians()
            || mismatch > 0.32
            || residual > tolerance
            || (moved[0] - mid[0]).abs() > mid[0] * 0.36
            || (moved[1] - mid[1]).abs() > mid[1] * 0.36
        {
            return Err(bad());
        }
        pose.confidence -= 0.28 * mismatch + 0.16 * residual / tolerance;
        if pose.confidence < 0.64 {
            return Err(bad());
        }
        Ok(pose)
    }
}
