//! Inverse perspective mapping from a canvas pixel to a drawing.
//! The plane is two-sided. Rays hitting its back see the reverse of the art.

use super::{Artwork, ArtworkSampler, Camera, Hit, Layer, Placement, RasterTile2D, warp};
use crate::three::{cross, dot};

/// The three linear functions u/z, v/z and 1/z. Computing them once per
/// drawing avoids splitting a plane into triangles or losing the whole
/// drawing when a corner crosses the camera.
#[derive(Clone, Debug)]
pub(super) struct Projection {
    pub(super) x: [f32; 3],
    pub(super) y: [f32; 3],
    pub(super) origin: [f32; 3],
}

impl Projection {
    pub(super) fn new(
        camera: &Camera,
        size: [u32; 2],
        at: &Placement,
        facing: bool,
    ) -> Option<Self> {
        let center = camera.see(at.position).1;
        let [right, down] = if facing {
            // Align with the screen, even away from the optical axis.
            [[1., 0., 0.], [0., -1., 0.]]
        } else {
            let matrix = at.matrix();
            let axes = |v| {
                [
                    dot(v, camera.right),
                    dot(v, camera.up),
                    dot(v, camera.forward),
                ]
            };
            [
                axes(matrix.map(|row| row[0])),
                axes(matrix.map(|row| -row[1])),
            ]
        };
        let n = cross(right, down);
        let d = dot(n, center);
        if d.abs() < 1e-6 {
            return None;
        }
        let [w, h] = size.map(|s| s as f32);
        let scale = h / (3. * at.scale);
        // Intersect a ray whose camera Z is one with the plane. The
        // reciprocal of its depth is linear in screen X and Y.
        let map = |ray| {
            let q = dot(ray, n) / d;
            [
                (w * 0.5 - dot(center, right) * scale) * q + dot(ray, right) * scale,
                (h * 0.5 - dot(center, down) * scale) * q + dot(ray, down) * scale,
                q,
            ]
        };
        let mut x = map([1. / camera.focal, 0., 0.]);
        let mut y = map([0., -1. / camera.focal, 0.]);
        let mid = map([0., 0., 1.]);
        // At home a texel is exactly a pixel. Remove lens round-off
        // before it can spread a hairline into its transparent neighbors.
        if camera.size == [w, h]
            && right == [1., 0., 0.]
            && down == [0., -1., 0.]
            && (x[0] / mid[2] - 1.).abs() < 1e-6
        {
            x[0] = mid[2];
            y[1] = mid[2];
        }
        let [cx, cy] = camera.size.map(|n| n * 0.5);
        let origin = [0, 1, 2].map(|k| mid[k] - x[k] * cx - y[k] * cy);
        Some(Self { x, y, origin })
    }

    // Inverse of project. While editing a plane face-on, sample the
    // remaining scene along the same camera ray that will show this
    // texel in the finished shot.
    pub(super) fn screen(&self, [u, v]: [f32; 2]) -> Option<[f32; 2]> {
        let eq = |p: [f32; 3]| [p[0] - u * p[2], p[1] - v * p[2]];
        let [a, c] = eq(self.x);
        let [b, d] = eq(self.y);
        let [s, t] = eq(self.origin);
        let det = a * d - b * c;
        if det.abs() < 1e-12 {
            return None;
        }
        let point = [(b * t - d * s) / det, (c * s - a * t) / det];
        self.project(point).map(|_| point)
    }

    pub(super) fn project(&self, [x, y]: [f32; 2]) -> Option<([f32; 2], f32)> {
        let [u, v, q] = [0, 1, 2].map(|k| self.origin[k] + x * self.x[k] + y * self.y[k]);
        let z = 1. / q;
        (z > 0.05 && z.is_finite()).then_some(([u * z, v * z], z))
    }

    pub(super) fn at(
        &self,
        point: [f32; 2],
        tile: &RasterTile2D,
        layer: &Layer<'_>,
        fast: bool,
        opaque: f32,
    ) -> Option<Hit> {
        let (w, h) = (tile.width(), tile.height());
        let bytes = tile.bytes()?;
        self.filtered(point, [w, h], layer, fast, opaque, |pos, depth| {
            raster_at(bytes, [w, h], layer, pos, depth)
        })
    }

    pub(super) fn artwork(
        &self,
        point: [f32; 2],
        artwork: &Artwork<'_>,
        layer: &Layer<'_>,
        fast: bool,
        opaque: f32,
        local: &mut ArtworkSampler,
    ) -> Option<Hit> {
        self.filtered(point, artwork.size, layer, fast, opaque, |pos, depth| {
            artwork_at(artwork, layer, pos, depth, local)
        })
    }

    fn filtered(
        &self,
        point: [f32; 2],
        [w, h]: [u32; 2],
        layer: &Layer<'_>,
        fast: bool,
        opaque: f32,
        mut sample: impl FnMut([f32; 2], f32) -> Option<Hit>,
    ) -> Option<Hit> {
        let (uv, depth) = self.project(point)?;
        // Even for many antialiasing taps the hit sorts at this
        // center depth. Skip the texel reads if none can contribute.
        if depth >= opaque {
            return None;
        }
        if fast {
            return sample(uv, depth);
        }

        // A receding drawing may cover several source texels per pixel.
        // Estimate the footprint from the local derivatives, then average
        // on each compressed axis in premultiplied color. Bound the work
        // even at grazing angles, without making a mipmap per layer.
        let taps = |delta: [f32; 3]| {
            let [du, dv] = [0, 1].map(|k| (delta[k] - uv[k] * delta[2]) * depth);
            let area = du * du + dv * dv;
            if area < 2.25 {
                1
            } else if area < 6.25 {
                2
            } else if area < 12.25 {
                3
            } else {
                4
            }
        };
        let (nx, ny) = (taps(self.x), taps(self.y));
        if nx == 1 && ny == 1 {
            return sample(uv, depth);
        }
        // Reject an entire pixel outside the source before taking up to
        // sixteen samples. Each boundary is linear in homogeneous space.
        if layer.motion.is_none() {
            for (k, length) in [w, h].into_iter().enumerate() {
                let low = layer.offset[k] - 0.5;
                let high = layer.offset[k] + length as f32 + 0.5;
                let edge = uv[k].clamp(low, high);
                if uv[k] != edge {
                    let extent =
                        (self.x[k] - edge * self.x[2]).abs() + (self.y[k] - edge * self.y[2]).abs();
                    if (uv[k] - edge).abs() > extent * depth * 0.5 {
                        return None;
                    }
                }
            }
        }
        let offset = |i, n| (i as f32 + 0.5) / n as f32 - 0.5;
        let mut rgb = [0.; 3];
        let mut alpha = 0.;
        for j in 0..ny {
            for i in 0..nx {
                let p = [point[0] + offset(i, nx), point[1] + offset(j, ny)];
                if let Some(hit) = self.project(p).and_then(|(uv, _)| sample(uv, depth)) {
                    alpha += hit.alpha;
                    for (v, c) in rgb.iter_mut().zip(hit.rgb) {
                        *v += c * hit.alpha;
                    }
                }
            }
        }
        (alpha > 0.).then(|| Hit {
            depth,
            rgb: rgb.map(|c| c / alpha),
            alpha: alpha / (nx * ny) as f32,
        })
    }
}

pub(super) fn raster_at(
    bytes: &[u8],
    [w, h]: [u32; 2],
    layer: &Layer<'_>,
    pos: [f32; 2],
    depth: f32,
) -> Option<Hit> {
    let ([u, v], cover) = layer.texel(pos);
    if !(u > -0.5 && v > -0.5 && u < w as f32 + 0.5 && v < h as f32 + 0.5) {
        return None;
    }
    let color = if let Some(live) = &layer.live
        && live.near([u, v])
    {
        live.sample(bytes, w, h, [u, v])
    } else if u.fract() == 0.5 && v.fract() == 0.5 {
        bytes.as_chunks::<4>().0[v as usize * w as usize + u as usize]
    } else {
        warp::sample(bytes, w, h, u, v)
    };
    layer.style(Hit::new(depth, color, cover)?, [u, v], pos)
}

pub(super) fn artwork_at(
    artwork: &Artwork<'_>,
    layer: &Layer<'_>,
    pos: [f32; 2],
    depth: f32,
    local: &mut ArtworkSampler,
) -> Option<Hit> {
    let [w, h] = artwork.size;
    let [u, v] = pos;
    if !(u > -0.5 && v > -0.5 && u < w as f32 + 0.5 && v < h as f32 + 0.5) {
        return None;
    }
    let color = bilinear(pos, |x, y| artwork.texel(x, y, local));
    layer.style(Hit::new(depth, color, 1.)?, pos, pos)
}

pub(super) struct Live<'a> {
    pub(super) ink: &'a dyn super::LiveStroke,
    pub(super) bounds: [i64; 4],
}

impl Live<'_> {
    fn near(&self, [u, v]: [f32; 2]) -> bool {
        let [l, t, r, b] = self.bounds.map(|n| n as f32);
        u > l - 0.5 && u < r + 0.5 && v > t - 0.5 && v < b + 0.5
    }

    // Compose the pending edit on the original texels. A tiny local
    // neighborhood lets the normal premultiplied sampler do the filtering.
    fn sample(&self, bytes: &[u8], w: u32, h: u32, [u, v]: [f32; 2]) -> [u8; 4] {
        let [l, t, r, b] = self.bounds;
        let pixel = |x: i64, y: i64| {
            if x < 0 || x >= i64::from(w) || y < 0 || y >= i64::from(h) {
                return [0; 4];
            }
            let color = bytes.as_chunks::<4>().0[y as usize * w as usize + x as usize];
            if x < l || y < t || x >= r || y >= b {
                return color;
            }
            self.ink
                .over(x, y, color.map(|n| f32::from(n) / 255.))
                .map(|n| (n.clamp(0., 1.) * 255.).round() as u8)
        };
        bilinear([u, v], pixel)
    }
}

fn bilinear([u, v]: [f32; 2], mut pixel: impl FnMut(i64, i64) -> [u8; 4]) -> [u8; 4] {
    let [x, y] = [u, v].map(|p| (p - 0.5).floor() as i64);
    if u.fract() == 0.5 && v.fract() == 0.5 {
        return pixel(x, y);
    }
    let texels = [
        pixel(x, y),
        pixel(x + 1, y),
        pixel(x, y + 1),
        pixel(x + 1, y + 1),
    ];
    warp::sample(texels.as_flattened(), 2, 2, u - x as f32, v - y as f32)
}
