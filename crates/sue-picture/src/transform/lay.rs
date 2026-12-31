//! Laying pixels onto a part of a layer: straight from where they were
//! lifted, through any quadrilateral or bent through a mesh.

use super::{Interpolation, Quad, apply, homogeneous_w, invert, middle, reach, square_to_quad};
use crate::depth::Depth;
use crate::warp::{self, Triangle};

/// Pixels to read, straight RGBA: a part of a buffer, so a piece of a
/// layer is read where it lies.
#[derive(Clone, Copy, Debug)]
pub struct Source<'a, S> {
    pixels: &'a [[S; 4]],
    /// How many pixels a row of the buffer has, and where the part starts.
    stride: usize,
    first: usize,
    size: [u32; 2],
}

impl<'a, S: Depth> Source<'a, S> {
    /// All of `pixels`, `size` of them.
    #[must_use]
    pub fn new(pixels: &'a [S], size: [u32; 2]) -> Self {
        Self {
            pixels: pixels.as_chunks::<4>().0,
            stride: size[0] as usize,
            first: 0,
            size,
        }
    }

    /// The part `[x0, y0, x1, y1]` of `pixels`, `size` of them. `None`
    /// when they do not hold it.
    #[must_use]
    pub fn part(pixels: &'a [S], size: [u32; 2], [x0, y0, x1, y1]: [u32; 4]) -> Option<Self> {
        let whole = Self::new(pixels, size);
        let holds = x0 <= x1 && y0 <= y1 && x1 <= size[0] && y1 <= size[1];
        (holds && whole.pixels.len() >= whole.stride * size[1] as usize).then(|| Self {
            first: y0 as usize * whole.stride + x0 as usize,
            size: [x1 - x0, y1 - y0],
            ..whole
        })
    }

    /// How wide and how tall it is.
    #[must_use]
    pub fn size(&self) -> [u32; 2] {
        self.size
    }

    /// The pixel at `x`, `y`, which must lie in it.
    #[inline]
    #[must_use]
    pub fn pixel(&self, x: u32, y: u32) -> [S; 4] {
        self.pixels[self.first + y as usize * self.stride + x as usize]
    }

    /// The pixels from `x0` to `x1` of row `y`.
    #[must_use]
    pub fn row(&self, y: u32, [x0, x1]: [u32; 2]) -> &'a [[S; 4]] {
        let start = self.first + y as usize * self.stride;
        &self.pixels[start + x0 as usize..start + x1 as usize]
    }

    /// The four pixels from `x`, `y` on, as the row and the one below it.
    #[inline]
    pub(crate) fn four(&self, x: u32, y: u32) -> [[S; 4]; 4] {
        let at = self.first + y as usize * self.stride + x as usize;
        let below = at + self.stride;
        let pixels = self.pixels;
        [pixels[at], pixels[at + 1], pixels[below], pixels[below + 1]]
    }
}

/// Where a piece goes.
#[derive(Clone, Debug, PartialEq)]
pub enum Placement {
    /// Its corners onto these four points.
    Quad(Quad),
    /// Each first triangle, in the piece, onto the second.
    Bend(Vec<(Triangle, Triangle)>),
}

impl Placement {
    /// The pixels of a layer of `size` it can change; `None` when none.
    #[must_use]
    pub fn reach(&self, size: [u32; 2]) -> Option<[u32; 4]> {
        match self {
            Self::Quad(quad) => reach(quad, size),
            Self::Bend(faces) => {
                let mut points = faces.iter().flat_map(|(_, to)| to);
                let [x, y] = *points.next()?;
                let [x0, y0, x1, y1] = points.fold([x, y, x, y], |[x0, y0, x1, y1], [x, y]| {
                    [x0.min(*x), y0.min(*y), x1.max(*x), y1.max(*y)]
                });
                reach(&[[x0, y0], [x1, y0], [x1, y1], [x0, y1]], size)
            }
        }
    }

    /// The same `by` further right and down.
    #[must_use]
    pub fn moved(mut self, by: [f32; 2]) -> Self {
        let step = |point: &mut [f32; 2]| *point = [point[0] + by[0], point[1] + by[1]];
        match &mut self {
            Self::Quad(quad) => quad.iter_mut().for_each(step),
            Self::Bend(faces) => faces.iter_mut().flat_map(|(_, to)| to).for_each(step),
        }
        self
    }
}

/// Lays `piece` over `out`, the pixels `area` (`[x0, y0, x1, y1]`) of a
/// layer. `true` when that touched any.
pub fn lay<S: Depth>(
    out: &mut [S],
    area: [u32; 4],
    piece: &Source<'_, S>,
    placement: &Placement,
    interpolation: Interpolation,
) -> bool {
    match placement {
        Placement::Quad(quad) => match straight_move(quad, piece.size) {
            Some(at) => lay_moved(out, area, piece, at),
            None => lay_quad(out, area, piece, quad, interpolation),
        },
        Placement::Bend(faces) => lay_bent(out, area, piece, faces),
    }
}

/// Where the piece's corner goes when `quad` only moves it by whole
/// pixels: each pixel is then taken as it is.
pub(crate) fn straight_move(quad: &Quad, size: [u32; 2]) -> Option<[i64; 2]> {
    // As near as the corners of a box on a large canvas come to it.
    const NEAR: f32 = 1.0 / 128.0;
    let [w, h] = size.map(|side| side as f32);
    let [x, y] = quad[0].map(f32::round);
    let there = [[x, y], [x + w, y], [x + w, y + h], [x, y + h]];
    let near =
        |(a, b): (&[f32; 2], &[f32; 2])| (a[0] - b[0]).abs() < NEAR && (a[1] - b[1]).abs() < NEAR;
    quad.iter()
        .zip(&there)
        .all(near)
        .then_some([x as i64, y as i64])
}

/// Lays `piece` with its corner at `at`.
fn lay_moved<S: Depth>(
    out: &mut [S],
    [x0, y0, x1, y1]: [u32; 4],
    piece: &Source<'_, S>,
    at: [i64; 2],
) -> bool {
    // The part of the piece that lies in the area.
    let clip = |from: u32, to: u32, at: i64, side: u32| {
        let held = |v: u32| (i64::from(v) - at).clamp(0, i64::from(side)) as u32;
        [held(from), held(to)]
    };
    let across = clip(x0, x1, at[0], piece.size[0]);
    let down = clip(y0, y1, at[1], piece.size[1]);
    if across[0] >= across[1] {
        return false;
    }
    let stride = (x1 - x0) as usize;
    let left = (i64::from(across[0]) + at[0] - i64::from(x0)) as usize;
    let out = out.as_chunks_mut::<4>().0;
    let mut any = false;
    for y in down[0]..down[1] {
        let row = (i64::from(y) + at[1] - i64::from(y0)) as usize * stride + left;
        for (pixel, top) in out[row..].iter_mut().zip(piece.row(y, across)) {
            if top[3] != S::ZERO {
                lay_over(pixel, *top);
                any = true;
            }
        }
    }
    any
}

fn lay_quad<S: Depth>(
    out: &mut [S],
    [x0, y0, x1, y1]: [u32; 4],
    piece: &Source<'_, S>,
    quad: &Quad,
    interpolation: Interpolation,
) -> bool {
    let size = piece.size;
    let Some(lookup) = PieceLookup::new(quad, size) else {
        return false;
    };
    let Some(bounds) = reach(quad, [x1, y1]) else {
        return false;
    };
    let (left, right) = (bounds[0].max(x0), bounds[2]);
    let stride = (x1 - x0) as usize;
    let out = out.as_chunks_mut::<4>().0;
    let mut any = false;
    for y in bounds[1].max(y0)..bounds[3] {
        let cy = f64::from(y) + 0.5;
        let row = &mut out[(y - y0) as usize * stride..][..stride];
        let [from, to] = lookup.span(cy, [left, right]);
        for x in from..to {
            let Some([u, v]) = lookup.uv(f64::from(x) + 0.5, cy) else {
                continue;
            };
            let top = interpolation.sample(
                piece,
                (u * f64::from(size[0])) as f32,
                (v * f64::from(size[1])) as f32,
            );
            if top[3] != S::ZERO {
                lay_over(&mut row[(x - x0) as usize], top);
                any = true;
            }
        }
    }
    any
}

/// The faces that can reach `area`, their second triangles seen from its
/// corner.
pub(crate) fn faces_over(
    faces: &[(Triangle, Triangle)],
    [x0, y0, x1, y1]: [u32; 4],
) -> Vec<(Triangle, Triangle)> {
    let corner = [x0, y0].map(|v| v as f32);
    let size = [x1 - x0, y1 - y0].map(|v| v as f32);
    let near = |(_, to): &(Triangle, Triangle)| {
        (0..2).all(|axis| {
            to.iter().any(|point| point[axis] >= 0.0)
                && to.iter().any(|point| point[axis] <= size[axis])
        })
    };
    let seen = |[x, y]: [f32; 2]| [x - corner[0], y - corner[1]];
    faces
        .iter()
        .map(|(from, to)| (*from, to.map(seen)))
        .filter(near)
        .collect()
}

fn lay_bent<S: Depth>(
    out: &mut [S],
    [x0, y0, x1, y1]: [u32; 4],
    piece: &Source<'_, S>,
    faces: &[(Triangle, Triangle)],
) -> bool {
    let here = faces_over(faces, [x0, y0, x1, y1]);
    let size = [x1 - x0, y1 - y0];
    if here.is_empty() {
        return false;
    }
    // Bent apart first: where the mesh folds over itself, the piece hides
    // itself and does not show through.
    let mut bent = vec![S::ZERO; out.len()];
    warp::draw_bend_with((&mut bent, size), &here, false, |x, y| {
        warp::sample_in(piece, x, y)
    });
    let mut any = false;
    let pixels = out.as_chunks_mut::<4>().0;
    for (pixel, top) in pixels.iter_mut().zip(bent.as_chunks::<4>().0) {
        if top[3] != S::ZERO {
            lay_over(pixel, *top);
            any = true;
        }
    }
    any
}

/// Source-over: `top` (straight alpha) composited onto the pixel `dst`.
#[inline]
fn lay_over<S: Depth>(dst: &mut [S; 4], top: [S; 4]) {
    if top[3] == S::FULL || dst[3] == S::ZERO {
        *dst = top;
        return;
    }
    let cover = top[3].level() / 255.0;
    let below = dst[3].level() / 255.0;
    let through = 1.0 - cover;
    let result = cover + below * through;
    for (value, fresh) in dst.iter_mut().zip(top).take(3) {
        let blend = fresh.level() * cover + value.level() * below * through;
        *value = S::round(blend / result);
    }
    dst[3] = S::round(result * 255.0);
}

/// Maps layer positions back onto the piece's unit square for one quad.
pub(crate) struct PieceLookup {
    /// The layer-to-square projective matrix.
    back: super::Matrix,
    /// The sign the homogeneous w takes on the quad's own side of its
    /// horizon. Points where w has the other sign are the quad's mirror
    /// image under the projection and are never drawn.
    facing: f64,
    /// How far outside the unit square still samples, one source pixel
    /// along each axis, so the edge feathers out rather than clipping.
    slack: [f64; 2],
    size: [f64; 2],
}

impl PieceLookup {
    pub(crate) fn new(quad: &Quad, size: [u32; 2]) -> Option<Self> {
        let back = invert(&square_to_quad(quad))?;
        let centre = middle(quad);
        let facing = homogeneous_w(&back, f64::from(centre[0]), f64::from(centre[1])).signum();
        let slack = [
            f64::from(size[0].max(1)).recip(),
            f64::from(size[1].max(1)).recip(),
        ];
        Some(Self {
            back,
            facing,
            slack,
            size: size.map(f64::from),
        })
    }

    /// Where the layer point comes from in the plane of the piece, in its
    /// pixels: on it or off it. `None` past the horizon.
    pub(crate) fn from(&self, x: f32, y: f32) -> Option<[f32; 2]> {
        let (x, y) = (f64::from(x), f64::from(y));
        if homogeneous_w(&self.back, x, y) * self.facing <= 0.0 {
            return None;
        }
        let [u, v] = apply(&self.back, [x, y]);
        Some([(u * self.size[0]) as f32, (v * self.size[1]) as f32])
    }

    /// The square coordinates for the layer point, or `None` when it lies
    /// past the horizon or outside the square plus its slack.
    fn uv(&self, x: f64, y: f64) -> Option<[f64; 2]> {
        if homogeneous_w(&self.back, x, y) * self.facing <= 0.0 {
            return None;
        }
        let [u, v] = apply(&self.back, [x, y]);
        let inside = |t: f64, pad: f64| t >= -pad && t <= 1.0 + pad;
        (inside(u, self.slack[0]) && inside(v, self.slack[1])).then_some([u, v])
    }

    /// The columns of `[from, to]` that can lie on the piece in the row
    /// at `y`: all of them on a quad seen in perspective.
    fn span(&self, y: f64, [from, to]: [u32; 2]) -> [u32; 2] {
        let m = &self.back;
        if m[6] != 0.0 || m[7] != 0.0 {
            return [from, to];
        }
        let (mut low, mut high) = (f64::from(from), f64::from(to));
        for (axis, pad) in self.slack.into_iter().enumerate() {
            let [a, b, c] = [0, 1, 2].map(|i| m[axis * 3 + i] / m[8]);
            let at = b * y + c;
            if a.abs() < 1e-12 {
                continue;
            }
            let [one, other] = [(-pad - at) / a, (1.0 + pad - at) / a];
            // A pixel to spare: `uv` decides.
            low = low.max(one.min(other) - 1.5);
            high = high.min(one.max(other) + 1.5);
        }
        if low >= high {
            return [from, from];
        }
        [low.floor() as u32, (high.ceil() as u32).min(to)]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A picture whose pixels are all different, clear here and there.
    fn picture(size: [u32; 2]) -> Vec<u8> {
        (0..size[0] * size[1])
            .flat_map(|i| {
                let n = i.wrapping_mul(2_654_435_761) >> 8;
                let alpha = if n % 5 == 0 { 0 } else { (n >> 3) as u8 };
                [n as u8, (n >> 5) as u8, (n >> 11) as u8, alpha]
            })
            .collect()
    }

    /// A layer laid on in blocks is the layer laid on at once.
    #[test]
    fn blocks_join_without_a_seam() {
        let (size, piece_size) = ([90, 70], [31, 22]);
        let (layer, piece) = (picture(size), picture(piece_size));
        let source = Source::new(&piece, piece_size);
        let turned = super::super::rotated([44.0, 36.0], 31.0, 22.0, [2.2, -1.7], 0.7);
        let (from, to) = (
            [[0.0, 0.0], [31.0, 0.0], [0.0, 22.0], [31.0, 22.0]],
            [[5.5, 9.0], [80.0, 3.0], [12.0, 66.0], [70.0, 41.0]],
        );
        let placements = [
            Placement::Quad(turned),
            Placement::Quad([[3.0, 8.0], [80.0, -9.0], [60.0, 61.0], [14.0, 40.0]]),
            Placement::Quad([[-6.0, 50.0], [25.0, 50.0], [25.0, 72.0], [-6.0, 72.0]]),
            Placement::Bend(warp::lattice_faces([2, 2], &from, &to)),
        ];
        for placement in &placements {
            for way in Interpolation::ALL {
                let mut whole = layer.clone();
                let touched = lay(&mut whole, [0, 0, 90, 70], &source, placement, way);
                assert!(touched && whole != layer, "{placement:?}");
                let held = placement.reach(size).unwrap();
                for (at, (new, old)) in whole.chunks(4).zip(layer.chunks(4)).enumerate() {
                    let (x, y) = (at as u32 % 90, at as u32 / 90);
                    let inside = x >= held[0] && x < held[2] && y >= held[1] && y < held[3];
                    assert!(inside || new == old, "{x} {y} lies past the reach");
                }
                for area in [
                    [0, 0, 33, 40],
                    [33, 0, 90, 40],
                    [0, 40, 33, 70],
                    [33, 40, 90, 70],
                ] {
                    let part = |pixels: &[u8]| -> Vec<u8> {
                        Source::part(pixels, size, area)
                            .map(|part| {
                                (0..part.size[1])
                                    .flat_map(|y| part.row(y, [0, part.size[0]]))
                                    .flatten()
                                    .copied()
                                    .collect()
                            })
                            .unwrap()
                    };
                    let mut block = part(&layer);
                    lay(&mut block, area, &source, placement, way);
                    assert!(block == part(&whole), "{placement:?} {way:?} {area:?}");
                }
            }
        }
    }

    /// Moving by whole pixels keeps every pixel, whichever way it is
    /// sampled.
    #[test]
    fn a_whole_step_keeps_the_pixels() {
        let piece = picture([31, 22]);
        let source = Source::new(&piece, [31, 22]);
        let quad = [[7.001, 4.0], [38.0, 4.001], [38.0, 26.0], [7.0, 25.999]];
        assert_eq!(straight_move(&quad, [31, 22]), Some([7, 4]));
        for way in Interpolation::ALL {
            let mut out = vec![0_u8; 50 * 40 * 4];
            lay(
                &mut out,
                [0, 0, 50, 40],
                &source,
                &Placement::Quad(quad),
                way,
            );
            let laid = Source::part(&out, [50, 40], [7, 4, 38, 26]).unwrap();
            for y in 0..22 {
                for (new, old) in laid.row(y, [0, 31]).iter().zip(source.row(y, [0, 31])) {
                    assert_eq!(new, if old[3] == 0 { &[0; 4] } else { old });
                }
            }
        }
        let half = quad.map(|[x, y]| [x + 0.5, y]);
        assert_eq!(straight_move(&half, [31, 22]), None);
        assert_eq!(straight_move(&quad, [32, 22]), None);
    }
}
