//! Coverage of a light cell on a minified drawing. The projection is
//! orthographic, so one inverse and one set of offsets serve the whole sheet.

use super::super::Block;
use super::{Layer, Map, Sheet};

const MAX_TAPS: usize = 17;

struct Basis {
    origin: [f32; 2],
    across: [f32; 2],
    down: [f32; 2],
}

impl Basis {
    fn new([a, b, _, d]: [[f32; 2]; 4]) -> Self {
        Self {
            origin: a,
            across: [b[0] - a[0], b[1] - a[1]],
            down: [d[0] - a[0], d[1] - a[1]],
        }
    }
    fn vector(&self, [s, t]: [f32; 2]) -> [f32; 2] {
        [0, 1].map(|i| self.across[i] * s + self.down[i] * t)
    }
}

pub(super) struct Filter {
    inverse: Basis,
    offsets: [[f32; 2]; MAX_TAPS],
    reach: [f32; 2],
    count: usize,
}

impl Filter {
    pub(super) fn new(sheet: &Sheet<'_>, map: &Map, layer: &Layer<'_>) -> Option<Self> {
        let grid = Basis::new(sheet.corners.map(|p| {
            let [x, y, _] = map.grid(p);
            [x, y]
        }));
        let [a, b] = grid.across.map(f64::from);
        let [c, d] = grid.down.map(f64::from);
        let det = a * d - b * c;
        if !det.is_finite() || det.abs() < 1e-12 {
            return None;
        }
        // A step in light texels expressed as fractions of the original
        // quad. Keep the whole quad together, including its shared diagonal.
        let inverse = Basis {
            origin: grid.origin,
            across: [d, -b].map(|v| (v / det) as f32),
            down: [-c, a].map(|v| (v / det) as f32),
        };
        let uv = Basis::new(sheet.uv);
        let span = |step| {
            let [u, v] = uv.vector(step);
            // The inverse affine is already in the corners. Measure the
            // rate in source pixels after motion, as the sampler sees it.
            let [x, y] = if let Some([a, b, c, d, ..]) = layer.affine {
                [a * u + b * v, c * u + d * v]
            } else {
                [u, v]
            };
            x * x + y * y
        };
        let span_squared = span(inverse.across).max(span(inverse.down));
        // A prime number of strata, with a different ordering on the
        // two axes, also spreads samples across both diagonal directions.
        let (count, stride) = if span_squared <= 1.25 * 1.25 {
            return None;
        } else if span_squared < 3.5 * 3.5 {
            (5, 2)
        } else if span_squared < 7. * 7. {
            (11, 3)
        } else {
            (MAX_TAPS, 5)
        };
        let mut offsets = [[0.; 2]; MAX_TAPS];
        let mut reach = [0.0_f32; 2];
        for (i, offset) in offsets[..count].iter_mut().enumerate() {
            // Start at the center. Wrap the remaining strata symmetrically.
            let p = [i, i * stride].map(|n| {
                let slot = (n + count / 2) % count;
                (slot as f32 - (count / 2) as f32) / count as f32
            });
            *offset = inverse.vector(p);
            for k in 0..2 {
                reach[k] = reach[k].max(offset[k].abs());
            }
        }
        Some(Self {
            inverse,
            offsets,
            reach,
            count,
        })
    }

    pub(super) fn cast(
        &self,
        sheet: &Sheet<'_>,
        map: &mut Map,
        layer: &Layer<'_>,
        source: u32,
        mut alpha: impl FnMut([f32; 2]) -> f32,
    ) {
        let uv = Basis::new(sheet.uv);
        let flat = Flat::new(sheet, layer, &uv, &self.offsets[..self.count]);
        let grid = sheet.corners.map(|p| map.grid(p));
        // A narrow stroke may fall entirely between cell centers. Include
        // the half-cell fringe, clipped to the existing light map.
        let range = |k: usize| {
            let values = grid.map(|p| p[k]);
            let low = values.into_iter().fold(f32::INFINITY, f32::min);
            let high = values.into_iter().fold(f32::NEG_INFINITY, f32::max);
            (low - 0.5).ceil() as usize..=((high + 0.5).floor() as usize).min(map.size[k] - 1)
        };
        let xs = range(0);
        let [ox, oy] = self.inverse.origin;
        let [a, b, _, d] = grid.map(|p| p[2]);
        for y in range(1) {
            for x in xs.clone() {
                let [s, t] = self.inverse.vector([x as f32 - ox, y as f32 - oy]);
                let [w, h] = self.reach;
                if s < -w || s > 1. + w || t < -h || t > 1. + h {
                    continue;
                }
                let coverage =
                    if let Some(value) = flat.as_ref().and_then(|f| f.at(uv.vector([s, t]))) {
                        value
                    } else {
                        let mut sum = 0.;
                        for &[ds, dt] in &self.offsets[..self.count] {
                            let (u, v) = (s + ds, t + dt);
                            if (0.0..=1.).contains(&u) && (0.0..=1.).contains(&v) {
                                let [du, dv] = uv.vector([u, v]);
                                sum += alpha([uv.origin[0] + du, uv.origin[1] + dv]);
                            }
                        }
                        sum / self.count as f32
                    };
                if coverage > 0. {
                    // Preserve center depth inside the sheet. At its fringe
                    // stop at the edge, even for a nearly edge-on drawing.
                    let z = a + (b - a) * s.clamp(0., 1.) + (d - a) * t.clamp(0., 1.);
                    map.put(y * map.size[0] + x, Block::new(source, z, coverage));
                }
            }
        }
    }
}

// On plain paper, identical alpha throughout the footprint and its
// bilinear neighbors gives an exact result without sampling any colors.
struct Flat<'a> {
    pixels: &'a [[u8; 4]],
    size: [usize; 2],
    start: [f32; 2],
    span: [usize; 2],
    opacity: f32,
}

impl<'a> Flat<'a> {
    fn new(
        sheet: &'a Sheet<'_>,
        layer: &Layer<'_>,
        uv: &Basis,
        offsets: &[[f32; 2]],
    ) -> Option<Self> {
        if layer.motion.is_some()
            || layer.affine.is_some()
            || layer.live.is_some()
            || layer.mask.is_some()
            || !layer.outer.is_empty()
            || layer.cel.is_some()
            || layer.effects.is_some()
        {
            return None;
        }
        let tile = sheet.ink.tile()?;
        let mut reach = [0.0_f32; 2];
        for &offset in offsets {
            let [u, v] = uv.vector(offset);
            reach[0] = reach[0].max(u.abs());
            reach[1] = reach[1].max(v.abs());
        }
        // Never scan a large source rectangle for a distant sheet.
        if reach.iter().any(|r| *r > 5.) {
            return None;
        }
        Some(Self {
            pixels: tile.bytes()?.as_chunks::<4>().0,
            size: [tile.width() as usize, tile.height() as usize],
            start: [0, 1].map(|i| uv.origin[i] - layer.offset[i] - reach[i] - 0.5),
            span: reach.map(|r| (r * 2.).ceil() as usize + 2),
            opacity: layer.opacity,
        })
    }

    fn at(&self, delta: [f32; 2]) -> Option<f32> {
        let [u, v] = [0, 1].map(|i| self.start[i] + delta[i]);
        let [x, y] = [u as usize, v as usize];
        let [width, height] = self.size;
        let [w, h] = self.span;
        if !(u >= 0. && v >= 0.) || x.saturating_add(w) > width || y.saturating_add(h) > height {
            return None;
        }
        let alpha = self.pixels[y * width + x][3];
        for row in y..y + h {
            let i = row * width + x;
            if self.pixels[i..i + w].iter().any(|p| p[3] != alpha) {
                return None;
            }
        }
        Some(f32::from(alpha) / 255. * self.opacity)
    }
}
