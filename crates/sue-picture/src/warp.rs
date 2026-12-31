//! Puppet warp: pins on a layer bend its pixels around them while keeping
//! shapes as rigid as they can be, as Clip Studio Paint's Puppet warp does.
//! Pins that stay put hold their part of the picture still.
//!
//! The whole-layer bend uses rigid moving least squares (Schaefer, McPhail
//! and Warren, "Image Deformation Using Moving Least Squares", 2006): every
//! point moves by the rotation and translation that best carries the pins
//! near it, nearer pins counting more. Pixels are found backwards, from
//! where they land to where they came from, on a coarse grid that is
//! filled in between, and sampled with premultiplied bilinear filtering.
//!
//! [`warp`] bends the whole layer as one piece, as Mesh Transformation's
//! points should. [`puppet`] is Puppet warp proper: it lays a triangle
//! mesh on the layer's silhouette ([`PuppetMesh`]), and each separate
//! part of the drawing bends only by the pins on it. Distances follow
//! mesh edges around gaps, with a local rotation fit among nearby pins.
//! Dragging an arm leaves a separate figure in place. Pins also turn
//! ([`Pin::angle`]) and are picked one by one or several at once.

use crate::depth::Depth;
use crate::transform::Source;

#[cfg(test)]
mod puppet_tests;
mod silhouette;
pub use silhouette::{PuppetBinding, PuppetMesh, pin_on_mesh};

/// A pin: where it was put and where it has been dragged (layer pixels).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pin {
    /// Where it was put.
    pub from: [f32; 2],
    /// Where it is now.
    pub to: [f32; 2],
    /// How far the part under it is turned, in radians (clockwise on the
    /// screen, as y runs down).
    pub angle: f32,
    /// Picked, to move or turn with the others picked (Shift and click).
    pub picked: bool,
}

impl Pin {
    /// A pin put at `at`.
    #[must_use]
    pub const fn at(at: [f32; 2]) -> Self {
        Self {
            from: at,
            to: at,
            angle: 0.0,
            picked: false,
        }
    }

    /// The same pin dragged to `to`.
    #[must_use]
    pub const fn dragged(mut self, to: [f32; 2]) -> Self {
        self.to = to;
        self
    }
}

/// Picks pin `index`: alone, or (`add`, Shift and click) in or out of the
/// pins picked already.
pub fn pick(pins: &mut [Pin], index: usize, add: bool) {
    if index >= pins.len() {
        return;
    }
    if add {
        pins[index].picked = !pins[index].picked;
    } else {
        for (at, pin) in pins.iter_mut().enumerate() {
            pin.picked = at == index;
        }
    }
}

/// Picks the pins inside `[x0, y0, x1, y1]` (where they are now), adding
/// to those picked when `add`.
pub fn pick_inside(pins: &mut [Pin], [x0, y0, x1, y1]: [f32; 4], add: bool) {
    for pin in pins {
        let inside = (x0.min(x1)..=x0.max(x1)).contains(&pin.to[0])
            && (y0.min(y1)..=y0.max(y1)).contains(&pin.to[1]);
        pin.picked = inside || (add && pin.picked);
    }
}

/// Moves the picked pins by `by`.
pub fn move_picked(pins: &mut [Pin], by: [f32; 2]) {
    for pin in pins.iter_mut().filter(|pin| pin.picked) {
        pin.to = [pin.to[0] + by[0], pin.to[1] + by[1]];
    }
}

/// Turns the picked pins by `angle` radians around `about`: where each
/// is and the part under it.
pub fn turn_picked(pins: &mut [Pin], about: [f32; 2], angle: f32) {
    let (sin, cos) = angle.sin_cos();
    for pin in pins.iter_mut().filter(|pin| pin.picked) {
        let (dx, dy) = (pin.to[0] - about[0], pin.to[1] - about[1]);
        pin.to = [
            about[0] + dx * cos - dy * sin,
            about[1] + dx * sin + dy * cos,
        ];
        pin.angle += angle;
    }
}

/// How Puppet warp samples the picture it bends.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Interpolation {
    /// Smooth: between pixels (bilinear).
    #[default]
    Smooth,
    /// Hard: the nearest pixel, for pixel art.
    Nearest,
}

impl Interpolation {
    /// Its stable name in saved settings.
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::Smooth => "smooth",
            Self::Nearest => "nearest",
        }
    }
}

/// Puppet warp's Tool Property settings.
#[derive(Clone, Copy, Debug, PartialEq)]
#[allow(clippy::struct_excessive_bools, reason = "one switch each, as shown")]
pub struct PuppetSettings {
    /// The original stays under what is bent (Keep original image).
    pub keep_original: bool,
    /// How far, in pixels, the mesh reaches past the drawing's edge
    /// (Expansion).
    pub expansion: f32,
    /// The mesh shows over the canvas (Show mesh).
    pub show_mesh: bool,
    /// A click off the pins puts a new pin (Click pin); off, it picks.
    pub click_adds_pins: bool,
    /// Several pins can be picked at once to move or turn together
    /// (Select pins).
    pub select_pins: bool,
    /// Each part turns as the bend around it turns (Correct pin
    /// rotation); off, a pin holds its part at its own angle.
    pub correct_pin_rotation: bool,
    /// How it samples the picture.
    pub interpolation: Interpolation,
    /// The mesh's spacing, in pixels.
    pub spacing: u32,
}

impl Default for PuppetSettings {
    fn default() -> Self {
        Self {
            keep_original: false,
            expansion: 4.0,
            show_mesh: true,
            click_adds_pins: true,
            select_pins: true,
            correct_pin_rotation: true,
            interpolation: Interpolation::Smooth,
            spacing: 8,
        }
    }
}

/// A triangle, its corners in layer pixels.
pub type Triangle = [[f32; 2]; 3];

/// Puppet warp: `source` (RGBA8, `width` by `height`) bent by `pins` on a
/// triangle mesh of its silhouette, as `settings` say; the same size.
#[must_use]
pub fn puppet<S: Depth>(
    source: &[S],
    width: u32,
    height: u32,
    pins: &[Pin],
    settings: &PuppetSettings,
) -> Vec<S> {
    let still = pins
        .iter()
        .all(|pin| pin.from == pin.to && pin.angle == 0.0);
    if still || width == 0 || height == 0 {
        return source.to_vec();
    }
    let mesh = PuppetMesh::build(source, width, height, settings.spacing, settings.expansion);
    let mut out = if settings.keep_original {
        source.to_vec()
    } else {
        vec![S::ZERO; source.len()]
    };
    draw_bend(
        (&mut out, [width, height]),
        (source, [width, height]),
        &mesh.bent(pins, settings),
        settings.interpolation,
        true,
    );
    out
}

/// Draws the part of `source` under triangle `from` onto `out` where
/// triangle `to` lies, sampling backwards; laid over what is there when
/// `over`, else in its place.
fn draw_triangle<S: Depth>(
    out: &mut [S],
    [width, height]: [u32; 2],
    from: &Triangle,
    to: &Triangle,
    read: &impl Fn(f32, f32) -> [S; 4],
    over: bool,
) {
    let [a, b, c] = *to;
    let area = (b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1]);
    if area.abs() < 1e-6 {
        return;
    }
    let (x0, x1) = (
        a[0].min(b[0]).min(c[0]).floor().max(0.0) as u32,
        (a[0].max(b[0]).max(c[0]).ceil() as i64).clamp(0, i64::from(width)) as u32,
    );
    let (y0, y1) = (
        a[1].min(b[1]).min(c[1]).floor().max(0.0) as u32,
        (a[1].max(b[1]).max(c[1]).ceil() as i64).clamp(0, i64::from(height)) as u32,
    );
    // The top-left rule assigns an edge to just one triangle, including
    // when laying translucent ink over a selection or the original. Use
    // the same origin on both sides to avoid roundoff cracks.
    let edges = [(b, c), (c, a), (a, b)].map(|(a, b)| {
        let forward = a[1] < b[1] || (a[1] == b[1] && a[0] > b[0]);
        let (u, v) = if forward { (a, b) } else { (b, a) };
        let include = forward != (area > 0.);
        let sign = if include { -1. } else { 1. };
        (u, (v[0] - u[0]) * sign, (v[1] - u[1]) * sign, include)
    });
    for y in y0..y1 {
        for x in x0..x1 {
            let p = [x as f32 + 0.5, y as f32 + 0.5];
            let weights = edges.map(|(u, dx, dy, include)| {
                let d = dx * (p[1] - u[1]) - dy * (p[0] - u[0]);
                if d == 0. && !include { -1. } else { d }
            });
            if weights.iter().any(|&w| w < 0.) {
                continue;
            }
            let [_, l1, l2] = weights.map(|w| w / area.abs());
            let source_at = |i: usize| {
                let d = from[0][i] - a[i];
                p[i] + d + l1 * (from[1][i] - b[i] - d) + l2 * (from[2][i] - c[i] - d)
            };
            let [sx, sy] = [0, 1].map(source_at);
            let pixel = read(sx, sy);
            let at = ((y * width + x) * 4) as usize;
            if !over {
                out[at..at + 4].copy_from_slice(&pixel);
                continue;
            }
            let cover = pixel[3].level() / 255.0;
            if cover <= 0.0 {
                continue;
            }
            let under = out[at + 3].level() / 255.0;
            let alpha = cover + under * (1.0 - cover);
            for channel in 0..3 {
                let mixed = pixel[channel].level() * cover
                    + out[at + channel].level() * under * (1.0 - cover);
                out[at + channel] = S::round(mixed / alpha);
            }
            out[at + 3] = S::round(alpha * 255.0);
        }
    }
}

/// `source` bent by a lattice: the grid of points `from` (`columns` by
/// `rows`, row by row) carried to `to`, each square of the grid as two
/// triangles (Mesh Transformation with a chosen grid). What lies outside
/// the grid stays clear.
#[must_use]
pub fn lattice<S: Depth>(
    source: &[S],
    width: u32,
    height: u32,
    [columns, rows]: [usize; 2],
    from: &[[f32; 2]],
    to: &[[f32; 2]],
    interpolation: Interpolation,
) -> Vec<S> {
    let faces = lattice_faces([columns, rows], from, to);
    if faces.is_empty() {
        return source.to_vec();
    }
    let mut out = vec![S::ZERO; source.len()];
    draw_bend(
        (&mut out, [width, height]),
        (source, [width, height]),
        &faces,
        interpolation,
        false,
    );
    out
}

/// The two triangles in each cell of a lattice paired with their destinations.
/// A malformed grid has no faces.
#[must_use]
pub fn lattice_faces(
    [columns, rows]: [usize; 2],
    from: &[[f32; 2]],
    to: &[[f32; 2]],
) -> Vec<(Triangle, Triangle)> {
    if columns < 2
        || rows < 2
        || columns.checked_mul(rows) != Some(from.len())
        || to.len() != from.len()
    {
        return Vec::new();
    }
    let mut faces = Vec::with_capacity((rows - 1) * (columns - 1) * 2);
    for row in 0..rows - 1 {
        for column in 0..columns - 1 {
            let corner = |points: &[[f32; 2]], dx: usize, dy: usize| {
                points[(row + dy) * columns + column + dx]
            };
            for [p, q, r] in [[(0, 0), (1, 0), (1, 1)], [(0, 0), (1, 1), (0, 1)]] {
                let pick = |points: &[[f32; 2]]| {
                    [
                        corner(points, p.0, p.1),
                        corner(points, q.0, q.1),
                        corner(points, r.0, r.1),
                    ]
                };
                faces.push((pick(from), pick(to)));
            }
        }
    }
    faces
}

/// Rasterize each triangle in source pixels onto the corresponding
/// triangle in a possibly larger destination. No padding of the source
/// is needed. Invalid buffer dimensions leave the destination intact.
pub fn draw_bend<S: Depth>(
    (pixels, target): (&mut [S], [u32; 2]),
    (source, size): (&[S], [u32; 2]),
    faces: &[(Triangle, Triangle)],
    interpolation: Interpolation,
    over: bool,
) {
    let valid = |[w, h]: [u32; 2], len| {
        w.checked_mul(h)
            .and_then(|n| n.checked_mul(4))
            .is_some_and(|n| n as usize == len && n > 0)
    };
    if !valid(size, source.len()) || !valid(target, pixels.len()) {
        return;
    }
    let [sw, sh] = size;
    draw_bend_with(
        (pixels, target),
        faces,
        over,
        |sx, sy| match interpolation {
            Interpolation::Smooth => sample(source, sw, sh, sx, sy),
            Interpolation::Nearest => {
                let (nx, ny) = (sx.floor(), sy.floor());
                if nx < 0.0 || ny < 0.0 || nx >= sw as f32 || ny >= sh as f32 {
                    [S::ZERO; 4]
                } else {
                    let at = ((ny as u32 * sw + nx as u32) * 4) as usize;
                    [source[at], source[at + 1], source[at + 2], source[at + 3]]
                }
            }
        },
    );
}

/// Rasterize already checked target storage using the selected pixel
/// filter. All samplers share one top-left rule for seam ownership.
pub(crate) fn draw_bend_with<S: Depth>(
    (pixels, target): (&mut [S], [u32; 2]),
    faces: &[(Triangle, Triangle)],
    over: bool,
    read: impl Fn(f32, f32) -> [S; 4],
) {
    debug_assert_eq!(pixels.len(), target[0] as usize * target[1] as usize * 4);
    for (from, to) in faces {
        draw_triangle(pixels, target, from, to, &read, over);
    }
}

/// Where `v` goes under the rigid moving least squares bend that carries
/// each pair's first point to its second.
#[must_use]
pub fn deform(v: [f32; 2], pairs: &[([f32; 2], [f32; 2])]) -> [f32; 2] {
    match pairs {
        [] => v,
        [(p, q)] => [v[0] + q[0] - p[0], v[1] + q[1] - p[1]],
        _ => {
            let v = [f64::from(v[0]), f64::from(v[1])];
            let wide = |point: [f32; 2]| [f64::from(point[0]), f64::from(point[1])];
            let mut total = 0.0;
            let (mut p_star, mut q_star) = ([0.0; 2], [0.0; 2]);
            for (p, q) in pairs {
                let (p, q) = (wide(*p), wide(*q));
                let d2 = (p[0] - v[0]).powi(2) + (p[1] - v[1]).powi(2);
                if d2 < 1e-10 {
                    return [q[0] as f32, q[1] as f32];
                }
                let w = 1.0 / d2;
                total += w;
                for axis in 0..2 {
                    p_star[axis] += w * p[axis];
                    q_star[axis] += w * q[axis];
                }
            }
            for axis in 0..2 {
                p_star[axis] /= total;
                q_star[axis] /= total;
            }
            let d = [v[0] - p_star[0], v[1] - p_star[1]];
            // With (x, y) perpendicular as (-y, x).
            let d_perp = [-d[1], d[0]];
            let mut f = [0.0; 2];
            for (p, q) in pairs {
                let (p, q) = (wide(*p), wide(*q));
                let w = 1.0 / ((p[0] - v[0]).powi(2) + (p[1] - v[1]).powi(2));
                let ph = [p[0] - p_star[0], p[1] - p_star[1]];
                let qh = [q[0] - q_star[0], q[1] - q_star[1]];
                let ph_perp = [-ph[1], ph[0]];
                let dot = |a: [f64; 2], b: [f64; 2]| a[0] * b[0] + a[1] * b[1];
                let a00 = dot(ph, d);
                let a01 = -dot(ph, d_perp);
                let a10 = -dot(ph_perp, d);
                let a11 = dot(ph_perp, d_perp);
                f[0] += w * (qh[0] * a00 + qh[1] * a10);
                f[1] += w * (qh[0] * a01 + qh[1] * a11);
            }
            let length = f[0].hypot(f[1]);
            let reach = d[0].hypot(d[1]);
            if length < 1e-12 {
                return [(q_star[0] + d[0]) as f32, (q_star[1] + d[1]) as f32];
            }
            [
                (q_star[0] + f[0] / length * reach) as f32,
                (q_star[1] + f[1] / length * reach) as f32,
            ]
        }
    }
}

/// Where a point of the picture lands once the pins have moved.
#[must_use]
pub fn forward(v: [f32; 2], pins: &[Pin]) -> [f32; 2] {
    let pairs: Vec<_> = pins.iter().map(|pin| (pin.from, pin.to)).collect();
    deform(v, &pairs)
}

/// `source` (RGBA8, `width` by `height`) bent by `pins`, the same size.
/// The bend is worked out every `step` pixels and filled in between.
#[must_use]
pub fn warp<S: Depth>(source: &[S], width: u32, height: u32, pins: &[Pin], step: u32) -> Vec<S> {
    if pins.iter().all(|pin| pin.from == pin.to) || width == 0 || height == 0 {
        return source.to_vec();
    }
    let back: Vec<_> = pins.iter().map(|pin| (pin.to, pin.from)).collect();
    let step = step.max(1);
    let columns = width.div_ceil(step) + 1;
    let rows = height.div_ceil(step) + 1;
    let grid: Vec<[f32; 2]> = (0..rows)
        .flat_map(|row| (0..columns).map(move |column| (column, row)))
        .map(|(column, row)| deform([(column * step) as f32, (row * step) as f32], &back))
        .collect();
    let at = |column: u32, row: u32| grid[(row * columns + column) as usize];
    let mut out = vec![S::ZERO; source.len()];
    for y in 0..height {
        let (row, fy) = (y / step, (y % step) as f32 / step as f32);
        for x in 0..width {
            let (column, fx) = (x / step, (x % step) as f32 / step as f32);
            let mix = |a: [f32; 2], b: [f32; 2], t: f32| {
                [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
            };
            let top = mix(at(column, row), at(column + 1, row), fx);
            let bottom = mix(at(column, row + 1), at(column + 1, row + 1), fx);
            let [sx, sy] = mix(top, bottom, fy);
            let pixel = sample(source, width, height, sx, sy);
            let index = ((y * width + x) * 4) as usize;
            out[index..index + 4].copy_from_slice(&pixel);
        }
    }
    out
}

/// The color at `[x, y]` of an RGBA8 picture (pixel corners at whole
/// numbers), bilinear over premultiplied alpha so edges stay clean.
#[inline]
pub(crate) fn sample<S: Depth>(source: &[S], width: u32, height: u32, x: f32, y: f32) -> [S; 4] {
    sample_in(&Source::new(source, [width, height]), x, y)
}

/// [`sample`] of a part of a buffer.
pub(crate) fn sample_in<S: Depth>(source: &Source<'_, S>, x: f32, y: f32) -> [S; 4] {
    let (x, y) = (x - 0.5, y - 0.5);
    let [width, height] = source.size();
    let (x0, y0) = (x.floor(), y.floor());
    let (fx, fy) = (x - x0, y - y0);
    // A moving camera resamples large spans of flat ink and transparent
    // paper. Four adjacent texels in the interior need no per-tap clipping.
    // Preserve the edge path and order of premultiplied accumulation.
    if x0 >= 0. && y0 >= 0. && x0 + 1. < width as f32 && y0 + 1. < height as f32 {
        let [a, b, c, d] = source.four(x0 as u32, y0 as u32);
        if [a, b, c, d].iter().all(|tap| tap[3] == S::ZERO) {
            return [S::ZERO; 4];
        }
        if a == b && a == c && a == d {
            return a;
        }
        let mut sum = [0.0_f32; 3];
        let mut alpha = 0.;
        for (color, weight) in [
            (a, (1. - fx) * (1. - fy)),
            (b, fx * (1. - fy)),
            (c, (1. - fx) * fy),
            (d, fx * fy),
        ] {
            let opacity = color[3].level() / 255. * weight;
            for (value, channel) in sum.iter_mut().zip(color) {
                *value += channel.level() * opacity;
            }
            alpha += opacity;
        }
        return straight(sum, alpha);
    }
    clipped_sample(source, [x0, y0], [fx, fy])
}

fn clipped_sample<S: Depth>(
    source: &Source<'_, S>,
    [x0, y0]: [f32; 2],
    [fx, fy]: [f32; 2],
) -> [S; 4] {
    let [width, height] = source.size();
    let mut sum = [0.0_f32; 3];
    let mut alpha = 0.0_f32;
    for (dx, dy, weight) in [
        (0, 0, (1.0 - fx) * (1.0 - fy)),
        (1, 0, fx * (1.0 - fy)),
        (0, 1, (1.0 - fx) * fy),
        (1, 1, fx * fy),
    ] {
        let (px, py) = (x0 as i64 + dx, y0 as i64 + dy);
        if weight <= 0.0 || px < 0 || py < 0 || px >= i64::from(width) || py >= i64::from(height) {
            continue;
        }
        let pixel = source.pixel(px as u32, py as u32);
        let a = pixel[3].level() / 255.0 * weight;
        for (channel, value) in sum.iter_mut().zip(pixel) {
            *channel += value.level() * a;
        }
        alpha += a;
    }
    straight(sum, alpha)
}

fn straight<S: Depth>(sum: [f32; 3], alpha: f32) -> [S; 4] {
    if alpha <= 1e-6 {
        return [S::ZERO; 4];
    }
    [
        S::round(sum[0] / alpha),
        S::round(sum[1] / alpha),
        S::round(sum[2] / alpha),
        S::round(alpha * 255.0),
    ]
}

/// The pixels of an RGBA8 picture that are not clear, as `[x0, y0, x1,
/// y1]` (exclusive), or `None` if it is all clear.
#[must_use]
pub fn bounds<S: Depth>(source: &[S], width: u32, height: u32) -> Option<[u32; 4]> {
    let mut found: Option<[u32; 4]> = None;
    for y in 0..height {
        for x in 0..width {
            if source[((y * width + x) * 4 + 3) as usize] == S::ZERO {
                continue;
            }
            found = Some(match found {
                None => [x, y, x + 1, y + 1],
                Some([x0, y0, x1, y1]) => [x0.min(x), y0.min(y), x1.max(x + 1), y1.max(y + 1)],
            });
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: [f32; 2], b: [f32; 2]) -> bool {
        (a[0] - b[0]).abs() < 1e-3 && (a[1] - b[1]).abs() < 1e-3
    }

    #[test]
    fn interior_sampler_matches_clipped_filter_for_flat_and_mixed_ink() {
        let mut state = 0x5a081b42_u32;
        let mut next = || {
            state = state.wrapping_mul(1664525).wrapping_add(1013904223);
            (state >> 24) as u8
        };
        for i in 0..32768 {
            let mut texels: [u8; 16] = std::array::from_fn(|_| next());
            if i % 4 == 0 {
                texels[3] = (i / 4) as u8;
                for at in [4, 8, 12] {
                    texels.copy_within(..4, at);
                }
            } else if i % 4 == 1 {
                for at in [3, 7, 11, 15] {
                    texels[at] = 0;
                }
            }
            let [x, y] = [next(), next()].map(|n| f32::from(n) / 256.);
            assert_eq!(
                sample(&texels, 2, 2, x + 0.5, y + 0.5),
                clipped_sample(&Source::new(&texels, [2, 2]), [0., 0.], [x, y])
            );
        }
    }

    #[test]
    fn pins_carry_the_picture_rigidly() {
        // No pins and unmoved pins change nothing; one pin translates.
        assert_eq!(deform([3.0, 4.0], &[]), [3.0, 4.0]);
        assert!(close(
            forward([3.0, 4.0], &[Pin::at([0.0, 0.0])]),
            [3.0, 4.0]
        ));
        let moved = Pin::at([0.0, 0.0]).dragged([5.0, -2.0]);
        assert!(close(forward([3.0, 4.0], &[moved]), [8.0, 2.0]));
        // Two pins turned a quarter around the first: everything turns.
        let turn = [
            Pin::at([0.0, 0.0]),
            Pin::at([10.0, 0.0]).dragged([0.0, 10.0]),
        ];
        assert!(close(forward([5.0, 5.0], &turn), [-5.0, 5.0]));
        assert!(
            close(forward([10.0, 0.0], &turn), [0.0, 10.0]),
            "a pin lands where it was dragged"
        );
        // A point between still and dragged pins moves part way, smoothly.
        let bend = [
            Pin::at([0.0, 0.0]),
            Pin::at([100.0, 0.0]),
            Pin::at([50.0, 0.0]).dragged([50.0, 30.0]),
        ];
        let near = forward([45.0, 0.0], &bend);
        let far = forward([5.0, 0.0], &bend);
        assert!(
            near[1] > far[1] && near[1] > 10.0 && far[1] < 5.0,
            "{near:?} {far:?}"
        );
    }

    #[test]
    fn a_warped_layer_moves_its_pixels_and_keeps_pinned_ones() {
        let (width, height) = (64, 64);
        let mut source = vec![0; (width * height * 4) as usize];
        // A red square at 8..16, a blue one at 44..52.
        for y in 8..16 {
            for x in 8..16 {
                source[((y * width + x) * 4) as usize..][..4].copy_from_slice(&[255, 0, 0, 255]);
            }
        }
        for y in 44..52 {
            for x in 44..52 {
                source[((y * width + x) * 4) as usize..][..4].copy_from_slice(&[0, 0, 255, 255]);
            }
        }
        let still = [Pin::at([12.0, 12.0]), Pin::at([48.0, 48.0])];
        assert_eq!(warp(&source, width, height, &still, 8), source);
        // Hold the red square, drag the blue one up by 20.
        let pins = [
            Pin::at([12.0, 12.0]),
            Pin::at([48.0, 48.0]).dragged([48.0, 28.0]),
        ];
        let bent = warp(&source, width, height, &pins, 4);
        let pixel = |buffer: &[u8], x: u32, y: u32| {
            let index = ((y * width + x) * 4) as usize;
            [
                buffer[index],
                buffer[index + 1],
                buffer[index + 2],
                buffer[index + 3],
            ]
        };
        assert_eq!(
            pixel(&bent, 12, 12),
            [255, 0, 0, 255],
            "the held square stays"
        );
        assert_eq!(
            pixel(&bent, 48, 28)[2],
            255,
            "the dragged square came along"
        );
        assert!(pixel(&bent, 48, 48)[3] < 128, "and left its old place");
        assert_eq!(bounds(&source, width, height), Some([8, 8, 52, 52]));
    }

    /// A 64 by 64 clear picture with a red square at 8..16 and a blue
    /// one at 44..52, apart.
    fn two_squares() -> Vec<u8> {
        let width = 64;
        let mut source = vec![0; 64 * 64 * 4];
        for y in 8..16 {
            for x in 8..16 {
                source[(y * width + x) * 4..][..4].copy_from_slice(&[255, 0, 0, 255]);
            }
        }
        for y in 44..52 {
            for x in 44..52 {
                source[(y * width + x) * 4..][..4].copy_from_slice(&[0, 0, 255, 255]);
            }
        }
        source
    }

    fn pixel(buffer: &[u8], x: u32, y: u32) -> [u8; 4] {
        let index = ((y * 64 + x) * 4) as usize;
        [
            buffer[index],
            buffer[index + 1],
            buffer[index + 2],
            buffer[index + 3],
        ]
    }

    #[test]
    fn the_puppet_mesh_lies_on_the_silhouette_in_separate_parts() {
        let source = two_squares();
        let mesh = PuppetMesh::build(&source, 64, 64, 8, 0.0);
        assert_eq!(mesh.parts(), 2, "the two squares are apart");
        let area: f32 = mesh
            .triangles()
            .into_iter()
            .map(|[a, b, c]| ((b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])) * 0.5)
            .sum();
        assert_eq!(area, 128., "two 8 by 8 outlines regardless of alignment");
        assert!(mesh.part_at([12.0, 12.0]).is_some());
        assert_ne!(mesh.part_at([12.0, 12.0]), mesh.part_at([48.0, 48.0]));
        assert_eq!(mesh.part_at([28.0, 28.0]), None, "nothing drawn near");
        // Expansion reaches further, and joins what comes close.
        let wide = PuppetMesh::build(&source, 64, 64, 8, 4.0);
        assert!(wide.triangles().len() > 4);
        let joined = PuppetMesh::build(&source, 64, 64, 8, 20.0);
        assert_eq!(joined.parts(), 1);
    }

    #[test]
    fn puppet_warp_moves_only_the_part_a_pin_is_on() {
        let source = two_squares();
        let settings = PuppetSettings::default();
        // Unmoved pins change nothing.
        let still = [Pin::at([12.0, 12.0]), Pin::at([48.0, 48.0])];
        assert_eq!(puppet(&source, 64, 64, &still, &settings), source);
        // One pin on the blue square, dragged up by 20: the red square,
        // with no pin of its own, stays where it is. (The one-piece bend
        // carries everything along with a single pin.)
        let pins = [Pin::at([48.0, 48.0]).dragged([48.0, 28.0])];
        let bent = puppet(&source, 64, 64, &pins, &settings);
        assert_eq!(pixel(&bent, 12, 12), [255, 0, 0, 255], "the red stays");
        assert_eq!(pixel(&bent, 48, 28), [0, 0, 255, 255], "the blue came");
        assert_eq!(pixel(&bent, 48, 48)[3], 0, "and left its old place");
        let whole = warp(&source, 64, 64, &pins, 4);
        assert_eq!(pixel(&whole, 12, 12)[3], 0, "the one-piece bend moves red");
        // Keep original image: the old place keeps the picture.
        let kept = puppet(
            &source,
            64,
            64,
            &pins,
            &PuppetSettings {
                keep_original: true,
                ..settings
            },
        );
        assert_eq!(pixel(&kept, 48, 48), [0, 0, 255, 255]);
        assert_eq!(pixel(&kept, 48, 28), [0, 0, 255, 255]);
    }

    #[test]
    fn a_pin_turns_its_part() {
        // A long bar across the picture, one pin in its middle turned a
        // quarter: the bar stands up.
        let mut source = vec![0_u8; 64 * 64 * 4];
        for y in 30..34 {
            for x in 8..56 {
                source[(y * 64 + x) * 4..][..4].copy_from_slice(&[0, 0, 0, 255]);
            }
        }
        let mut pin = Pin::at([32.0, 32.0]);
        pin.angle = std::f32::consts::FRAC_PI_2;
        let settings = PuppetSettings::default();
        let turned = puppet(&source, 64, 64, &[pin], &settings);
        assert_eq!(pixel(&turned, 32, 12)[3], 255, "the bar stands up");
        assert_eq!(pixel(&turned, 12, 32)[3], 0, "and left across");
        // With Correct pin rotation off, an unturned pin holds its angle;
        // still it changes nothing on its own.
        let held = puppet(
            &source,
            64,
            64,
            &[Pin::at([32.0, 32.0])],
            &PuppetSettings {
                correct_pin_rotation: false,
                ..settings
            },
        );
        assert_eq!(held, source);
        // Nearest pixel sampling keeps hard colors.
        let hard = puppet(
            &two_squares(),
            64,
            64,
            &[Pin::at([48.0, 48.0]).dragged([48.5, 28.3])],
            &PuppetSettings {
                interpolation: Interpolation::Nearest,
                ..settings
            },
        );
        assert!(hard.chunks(4).all(|pixel| pixel[3] == 0 || pixel[3] == 255));
    }

    #[test]
    fn pins_are_picked_one_by_one_or_together() {
        let mut pins = vec![
            Pin::at([0.0, 0.0]),
            Pin::at([10.0, 0.0]),
            Pin::at([20.0, 0.0]),
        ];
        pick(&mut pins, 0, false);
        pick(&mut pins, 2, true);
        let picked: Vec<bool> = pins.iter().map(|pin| pin.picked).collect();
        assert_eq!(picked, [true, false, true], "Shift adds");
        pick(&mut pins, 2, true);
        assert!(!pins[2].picked, "Shift on a picked one takes it out");
        pick(&mut pins, 1, false);
        assert_eq!(
            pins.iter().filter(|pin| pin.picked).count(),
            1,
            "a plain click picks one"
        );
        pick_inside(&mut pins, [5.0, -1.0, 25.0, 1.0], false);
        let picked: Vec<bool> = pins.iter().map(|pin| pin.picked).collect();
        assert_eq!(picked, [false, true, true]);
        move_picked(&mut pins, [0.0, 5.0]);
        assert_eq!(pins[0].to, [0.0, 0.0]);
        assert_eq!(pins[1].to, [10.0, 5.0]);
        turn_picked(&mut pins, [10.0, 5.0], std::f32::consts::FRAC_PI_2);
        assert!(close(pins[1].to, [10.0, 5.0]));
        assert!(close(pins[2].to, [10.0, 15.0]));
        assert!((pins[2].angle - std::f32::consts::FRAC_PI_2).abs() < 1e-6);
        assert_eq!(pins[0].angle, 0.0, "only the picked turn");
    }
}
