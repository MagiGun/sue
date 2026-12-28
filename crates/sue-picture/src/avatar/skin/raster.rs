//! Scan-convert the posed mesh at pixel centers, in strips of the final frame.
use super::{Part, Pose, Texture, evaluate};

type Pixel = [f32; 4]; // Premultiplied RGB in 0..255 and alpha in 0..1.

#[derive(Clone, Copy)]
struct Vertex {
    x: f64,
    y: f64,
    u: f64,
    v: f64,
}

// Evaluate a shared edge from the upper end regardless of winding. Multiply
// before dividing so an exact midpoint stays on its pixel center.
fn edge_x(a: Vertex, b: Vertex, y: f64) -> f64 {
    a.x + (b.x - a.x) * (y - a.y) / (b.y - a.y)
}

// The first pixel center at or beyond this edge. Casting clips negatives to 0.
fn boundary(edge: f64) -> usize {
    (edge - 0.5).ceil() as usize
}

// Use source bytes directly for an integer translation. Allow for the original
// f32 division at grid boundaries like 1/3, where scaling back can miss by ulps.
fn aligned(vertices: &[Vertex]) -> Option<[i32; 2]> {
    let p = vertices.first()?;
    let left = (p.x - p.u).round();
    let top = (p.y - p.v).round();
    let matches = |a: f64, b: f64, origin: f64| {
        let epsilon = (a.abs() + b.abs() + 1.) * f64::from(f32::EPSILON);
        (a - b - origin).abs() <= epsilon.min(0.001)
    };
    vertices
        .iter()
        .all(|p| matches(p.x, p.u, left) && matches(p.y, p.v, top))
        .then_some([left as i32, top as i32])
}

pub(super) struct Mesh<'a> {
    vertices: Vec<Vertex>,
    triangles: &'a [[u16; 3]],
    image: Image<'a>,
    blend: Option<Blend<'a>>,
    opacity: f32,
    origin: Option<[i32; 2]>,
}

struct Image<'a> {
    pixels: &'a [[u8; 4]],
    width: usize,
    height: usize,
}

struct Blend<'a> {
    smaller: Image<'a>,
    ratio: [f64; 2],
    weight: f32,
}

impl<'a> Mesh<'a> {
    pub(super) fn new(
        part: &'a Part,
        texture: &'a Texture,
        pose: Pose,
        scale: [f64; 2],
    ) -> Result<Self, String> {
        let n = part.vertices.len();
        if !(3..=usize::from(u16::MAX) + 1).contains(&n)
            || n != part.uvs.len()
            || part.triangles.is_empty()
            || part
                .triangles
                .iter()
                .flatten()
                .any(|&i| usize::from(i) >= n)
            || !part.uvs.iter().flatten().all(|v| v.is_finite())
            || !scale.iter().all(|s| s.is_finite() && *s > 0.)
        {
            return Err(tr!("avatar-skin-mesh"));
        }
        let (positions, opacity) = evaluate(part, pose).ok_or_else(|| tr!("avatar-skin-mesh"))?;
        // Keep a single level of detail across the picture, independent
        // of the crop and the current expression. At a power of two the
        // entire strip can still use the single-image aligned fast path.
        let mut level = texture;
        let shrink = scale[0].min(scale[1]);
        let mut lod = if opacity > 0. && shrink < 1. {
            // Keep fine strands and highlights near native resolution.
            // Blend continuously into the filtered level at half size.
            let level = -shrink.log2();
            if level < 1. { level.powi(3) } else { level }
        } else {
            0.
        };
        const STEP: f64 = 1. / 256.;
        while lod >= 1. - STEP && level.size != [1, 1] {
            level = level.smaller()?;
            lod -= 1.;
        }
        let image = Image::new(level);
        let blend = if lod > STEP && level.size != [1, 1] {
            let smaller = Image::new(level.smaller()?);
            Some(Blend {
                ratio: [
                    smaller.width as f64 / image.width as f64,
                    smaller.height as f64 / image.height as f64,
                ],
                smaller,
                weight: lod as f32,
            })
        } else {
            None
        };
        let vertices: Vec<_> = positions
            .into_iter()
            .zip(&part.uvs)
            .map(|([x, y], &[u, v])| Vertex {
                x: f64::from(x) * scale[0],
                y: f64::from(y) * scale[1],
                u: f64::from(u) * image.width as f64,
                v: f64::from(v) * image.height as f64,
            })
            .collect();
        Ok(Self {
            origin: if blend.is_none() {
                aligned(&vertices)
            } else {
                None
            },
            vertices,
            triangles: &part.triangles,
            image,
            blend,
            opacity,
        })
    }
}

impl<'a> Image<'a> {
    fn new(texture: &'a Texture) -> Self {
        let [width, height] = texture.size.map(|n| n as usize);
        Self {
            pixels: texture.rgba.as_chunks::<4>().0,
            width,
            height,
        }
    }

    // Weight RGB by each tap's own alpha before interpolation. Hidden colors
    // in transparent texels must never bleed into a moving edge.
    #[inline]
    fn sample(&self, u: f64, v: f64) -> Pixel {
        let u = u.clamp(0., (self.width - 1) as f64);
        let v = v.clamp(0., (self.height - 1) as f64);
        let x = u as usize;
        let y = v as usize;
        let fx = (u - x as f64) as f32;
        let fy = (v - y as f64) as f32;
        let right = (x + 1).min(self.width - 1);
        let row = y * self.width;
        let next = (y + 1).min(self.height - 1) * self.width;
        let a = self.pixels[row + x];
        let b = self.pixels[row + right];
        let c = self.pixels[next + x];
        let d = self.pixels[next + right];
        if a[3] | b[3] | c[3] | d[3] == 0 {
            return [0.; 4];
        }
        if a == b && a == c && a == d {
            let k = f32::from(a[3]) / 255.;
            return [
                f32::from(a[0]) * k,
                f32::from(a[1]) * k,
                f32::from(a[2]) * k,
                k,
            ];
        }
        let wa = (1. - fx) * (1. - fy) * (f32::from(a[3]) / 255.);
        let wb = fx * (1. - fy) * (f32::from(b[3]) / 255.);
        let wc = (1. - fx) * fy * (f32::from(c[3]) / 255.);
        let wd = fx * fy * (f32::from(d[3]) / 255.);
        let rgb = |i: usize| {
            f32::from(a[i]) * wa
                + f32::from(b[i]) * wb
                + f32::from(c[i]) * wc
                + f32::from(d[i]) * wd
        };
        [rgb(0), rgb(1), rgb(2), wa + wb + wc + wd]
    }
}

impl Mesh<'_> {
    #[inline]
    fn sample(&self, u: f64, v: f64) -> Pixel {
        let first = self.image.sample(u, v);
        let Some(b) = &self.blend else {
            return first;
        };
        // Match the same normalized UV in both levels. For an odd side
        // the ratio is not exactly one half. Blend premultiplied colors.
        let second = b
            .smaller
            .sample((u + 0.5) * b.ratio[0] - 0.5, (v + 0.5) * b.ratio[1] - 0.5);
        std::array::from_fn(|i| first[i] + (second[i] - first[i]) * b.weight)
    }

    pub(super) fn draw(
        &self,
        width: usize,
        first: usize,
        pixels: &mut [Pixel],
        coverage: Coverage<'_>,
    ) {
        if self.opacity == 0. {
            return;
        }
        let stop = first + pixels.len();
        let first_y = first / width;
        let end_y = stop.div_ceil(width);
        let mut strip = Strip { pixels, coverage };
        for &triangle in self.triangles {
            let [mut a, mut b, mut c] = triangle.map(|i| self.vertices[usize::from(i)]);
            if a.y > b.y {
                std::mem::swap(&mut a, &mut b);
            }
            if b.y > c.y {
                std::mem::swap(&mut b, &mut c);
            }
            if a.y > b.y {
                std::mem::swap(&mut a, &mut b);
            }
            let top = boundary(a.y).max(first_y);
            let bottom = boundary(c.y).min(end_y);
            if bottom <= top {
                continue;
            }
            let mid = boundary(b.y).clamp(top, bottom);
            let (bx, by) = (b.x - a.x, b.y - a.y);
            let (cx, cy) = (c.x - a.x, c.y - a.y);
            let det = bx * cy - cx * by;
            if det == 0. {
                continue;
            }
            // Texture derivatives are constant over the triangle.
            let gradient = |b: f64, c: f64| ((b * cy - c * by) / det, (c * bx - b * cx) / det);
            let (ux, uy) = gradient(b.u - a.u, c.u - a.u);
            let (vx, vy) = gradient(b.v - a.v, c.v - a.v);
            for (start, end, rows) in [(a, b, top..mid), (b, c, mid..bottom)] {
                if rows.is_empty() {
                    continue;
                }
                for y in rows {
                    let py = y as f64 + 0.5;
                    let (p, q) = (edge_x(a, c, py), edge_x(start, end, py));
                    let row = y * width;
                    // Include the left and top edges. Exclude right and bottom.
                    let left = (row + boundary(p.min(q)).min(width)).max(first);
                    let right = (row + boundary(p.max(q)).min(width)).min(stop);
                    if left >= right {
                        continue;
                    }
                    let span = left - first..right - first;
                    if let Some([ox, oy]) = self.origin {
                        let sx = ((left - row) as i64 - i64::from(ox)) as usize;
                        let sy = (y as i64 - i64::from(oy)) as usize;
                        let img = &self.image;
                        if sy < img.height && sx < img.width && span.len() <= img.width - sx {
                            let src = sy * img.width + sx;
                            for (i, &[r, g, b, a]) in span.zip(&img.pixels[src..]) {
                                if a != 0 {
                                    let k = f32::from(a) / 255.;
                                    strip.over(
                                        i,
                                        [f32::from(r) * k, f32::from(g) * k, f32::from(b) * k, k],
                                        self.opacity,
                                    );
                                }
                            }
                            continue;
                        }
                    }
                    let dx = (left - row) as f64 + 0.5 - a.x;
                    let dy = py - a.y;
                    let mut u = a.u - 0.5 + dx * ux + dy * uy;
                    let mut v = a.v - 0.5 + dx * vx + dy * vy;
                    for i in span {
                        let sample = self.sample(u, v);
                        if sample[3] != 0. {
                            strip.over(i, sample, self.opacity);
                        }
                        u += ux;
                        v += vx;
                    }
                }
            }
        }
    }
}

pub(super) enum Coverage<'a> {
    Plain,
    Store(&'a mut [f32]),
    Read(&'a [f32]),
}

struct Strip<'a> {
    pixels: &'a mut [Pixel],
    coverage: Coverage<'a>,
}

impl Strip<'_> {
    #[inline]
    fn over(&mut self, i: usize, src: Pixel, mut factor: f32) {
        match &mut self.coverage {
            Coverage::Plain => {}
            Coverage::Store(mask) => {
                let a = src[3] * factor;
                // Accumulate the base alone, including folds that overlap it.
                mask[i] = a + mask[i] * (1. - a);
            }
            Coverage::Read(mask) => factor *= mask[i],
        }
        let alpha = src[3] * factor;
        let keep = 1. - alpha;
        let dst = &mut self.pixels[i];
        dst[0] = src[0] * factor + dst[0] * keep;
        dst[1] = src[1] * factor + dst[1] * keep;
        dst[2] = src[2] * factor + dst[2] * keep;
        dst[3] = alpha + dst[3] * keep;
    }
}

pub(super) fn finish(src: &[Pixel], rgba: &mut [u8]) {
    for (&[r, g, b, a], dst) in src.iter().zip(rgba.as_chunks_mut::<4>().0) {
        let alpha = (a * 255. + 0.5) as u8;
        if alpha != 0 {
            let scale = a.recip();
            *dst = [
                (r * scale + 0.5) as u8,
                (g * scale + 0.5) as u8,
                (b * scale + 0.5) as u8,
                alpha,
            ];
        }
    }
}
