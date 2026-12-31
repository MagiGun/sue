//! Shading Assist for a transparent cel or selected silhouette. A rounded
//! relief rises from its contours. Sweep from the light to find both the
//! slopes that face away and the surfaces hidden behind higher ground.
//! The result is straight RGBA for a separate layer: one shadow color to
//! multiply with, or every flat color's own shadows (see [`crate::ramp`]).

use sue_model::BlendMode;

use crate::ramp::Look;

mod own;

/// Poster-sized images. Apart from the input and output, the main pass
/// needs one 16-bit field per pixel and two scanlines, independent of reach.
pub const MAX_PIXELS: usize = 32 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    /// Direction **to** the light in degrees clockwise from right.
    pub angle: f32,
    /// Degrees above the paper, from grazing (0) to overhead (90).
    pub elevation: f32,
    /// Contour radius and maximum shadow reach in image pixels, 1..2048.
    pub reach: f32,
    /// Maximum opacity, 0..1.
    pub strength: f32,
    /// Straight sRGB shadow color, while [`Self::ramp`] is not used.
    pub color: [u8; 3],
    /// Work out each flat color's own shadows from it, instead of one
    /// shadow color for all.
    pub ramp: Option<Look>,
    /// Extra relief from the image's luminance, 0..1.
    pub detail: f32,
    /// Zero for soft transitions, 1 for hard cel shadows, up to 8 steps.
    pub bands: u8,
    /// Separate flat colors at strong edges. Turn off for photographs.
    pub regions: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            angle: 225.0,
            elevation: 35.0,
            reach: 56.0,
            strength: 0.72,
            color: [92, 77, 133],
            ramp: None,
            detail: 0.0,
            bands: 2,
            regions: true,
        }
    }
}

impl Settings {
    /// How the shadow layer goes over the drawing: one shadow color
    /// darkens it, each color's own shadows cover it.
    #[must_use]
    pub const fn blend(self) -> BlendMode {
        if self.ramp.is_some() {
            BlendMode::Normal
        } else {
            BlendMode::Multiply
        }
    }

    fn detail_height(self) -> f32 {
        self.detail * (self.reach * 0.35).min(32.0)
    }
}

type Pixel = [u8; 4];

fn contrast(a: Pixel, b: Pixel) -> u8 {
    a[0].abs_diff(b[0])
        .max(a[1].abs_diff(b[1]))
        .max(a[2].abs_diff(b[2]))
}

/// Only infer paper when all four corners agree on an opaque, unselected
/// image. Flood from the border, so enclosed shapes of the same color stay.
/// Drop the work list before allocating the output.
fn remove_paper(src: &[Pixel], width: usize, field: &mut [u16]) -> Option<()> {
    let n = src.len();
    let paper = src[0];
    let matches = |i: usize| contrast(src[i], paper) <= 8;
    if ![width - 1, n - width, n - 1].into_iter().all(matches) {
        return Some(());
    }
    let mut stack = Vec::new();
    stack.try_reserve_exact(n).ok()?;
    let mut visit = |i: usize, stack: &mut Vec<u32>| {
        if field[i] != 0 && matches(i) {
            field[i] = 0;
            stack.push(i as u32);
        }
    };
    for i in 0..width {
        visit(i, &mut stack);
        visit(n - width + i, &mut stack);
    }
    for i in (0..n).step_by(width) {
        visit(i, &mut stack);
        visit(i + width - 1, &mut stack);
    }
    while let Some(i) = stack.pop() {
        let i = i as usize;
        if !i.is_multiple_of(width) {
            visit(i - 1, &mut stack);
        }
        if i % width + 1 < width {
            visit(i + 1, &mut stack);
        }
        if i >= width {
            visit(i - width, &mut stack);
        }
        if i + width < n {
            visit(i + width, &mut stack);
        }
    }
    Some(())
}

const COLOR_EDGE: u8 = 48;
const RIM: u16 = 4;

/// Distance in eighths of a pixel, with zero reserved for excluded
/// pixels. A contour lies halfway between two pixel centers. Use Euclidean
/// distances to avoid facets where the light crosses a curved stroke.
fn distances(src: &[Pixel], width: usize, field: &mut [u16], frame: bool, regions: bool) {
    let n = field.len();
    let bound = field.iter().copied().max().unwrap_or(RIM);
    for i in 0..n {
        let x = i % width;
        if frame && (x == 0 || x + 1 == width || i < width || i + width >= n) {
            field[i] = field[i].min(RIM);
        }
        let mut edge = |j: usize| {
            if (field[i] == 0) != (field[j] == 0)
                || (regions && contrast(src[i], src[j]) >= COLOR_EDGE)
            {
                field[i] = field[i].min(RIM);
                field[j] = field[j].min(RIM);
            }
        };
        if x != 0 {
            edge(i - 1);
        }
        if i >= width {
            edge(i - width);
        }
    }
    // Horizontal distances to the nearest contour center.
    for row in field.chunks_exact_mut(width) {
        let mut nearest = u16::MAX;
        for cell in &mut *row {
            nearest = nearest.saturating_add(8).min(*cell);
            *cell = nearest;
        }
        nearest = u16::MAX;
        for cell in row.iter_mut().rev() {
            nearest = nearest.saturating_add(8).min(*cell);
            *cell = nearest;
        }
    }
    // Squared distance to a row's closest contour is a parabola.
    // Walk the lower envelope once per column, storing only the
    // candidates that win at least one row. Positions use pixel centers.
    let rows = n / width;
    let mut hull: Vec<(i32, i32, i32)> = Vec::with_capacity(rows);
    for x in 0..width {
        hull.clear();
        for y in 0..rows {
            let v = field[y * width + x];
            let q = y as i32;
            let d = if v >= bound {
                i32::from(bound / 8) + 1
            } else {
                i32::from(v.saturating_sub(RIM) / 8)
            };
            let base = q * q + d * d;
            let mut start = 0;
            while let Some(&(p, prev, first)) = hull.last() {
                let denom = 2 * (q - p);
                let cut = (base - prev + denom - 1).div_euclid(denom);
                if cut > first {
                    start = cut;
                    break;
                }
                hull.pop();
            }
            if start < rows as i32 {
                hull.push((q, base, start));
            }
        }
        let mut chosen = 0;
        for y in 0..rows {
            let cell = &mut field[y * width + x];
            if *cell <= RIM {
                continue;
            }
            let q = y as i32;
            while chosen + 1 < hull.len() && hull[chosen + 1].2 <= q {
                chosen += 1;
            }
            let (p, base, _) = hull[chosen];
            let squared = q * q + base - 2 * q * p;
            *cell = (*cell).min(RIM.saturating_add(((squared as f32).sqrt() * 8.).round() as u16));
        }
    }
}

/// Replace distances with heights in sixteenths of a pixel. The slope
/// tapers from one at the contour to zero where the plateau begins.
fn relief(src: &[Pixel], field: &mut [u16], radius: f32, detail: f32) {
    for (&[r, g, b, _], value) in src.iter().zip(field) {
        if *value == 0 {
            continue;
        }
        let d = (f32::from(*value) / 8.0).min(radius);
        let shape = d * (1.0 - 0.5 * d / radius);
        let light = (0.299 * f32::from(r) + 0.587 * f32::from(g) + 0.114 * f32::from(b)) / 255.0;
        *value = ((shape + light * detail) * 16.0).round() as u16;
    }
}

#[derive(Clone, Copy, Default)]
struct Ray {
    /// Height at the last sample, for local slope.
    surface: f32,
    /// Highest obstruction still above the ray, for cast shadows.
    horizon: f32,
}

/// If the two colors on either side of an antialiased pixel have
/// the same lighting, the mixed color should keep it. Check that the
/// center lies on the RGB segment, so a third ink stays independent.
fn between(a: Pixel, b: Pixel, c: Pixel) -> bool {
    let span = contrast(a, c);
    if span < COLOR_EDGE {
        return false;
    }
    let offset = contrast(a, b);
    if offset == 0 || offset >= span {
        return false;
    }
    let span = i32::from(span);
    let offset = i32::from(offset);
    (0..3).all(|k| {
        let u = i32::from(b[k]) - i32::from(a[k]);
        let v = i32::from(c[k]) - i32::from(a[k]);
        (u * span - v * offset).abs() <= 2 * span
    })
}

/// Remove spikes caused by small stairs in a smooth contour. Vote
/// within one connected patch only. Keep ties, single-pixel strokes
/// and free gradients. Slots two and three are free until tinting.
fn refine_bands(src: &[Pixel], field: &[u16], width: usize, out: &mut [Pixel], levels: f32) {
    debug_assert!(width >= 3 && out.len() >= width * 3 && levels > 0.);
    for pixel in &mut *out {
        let band =
            (f32::from(u16::from_le_bytes([pixel[0], pixel[1]])) / 65532. * levels).round() as u8;
        pixel[2..4].fill(band);
    }
    for (read, write) in [(2, 3), (3, 2)] {
        for i in width + 1..out.len() - width - 1 {
            let here = out[i][read];
            out[i][write] = here;
            if field[i] == 0 || i.is_multiple_of(width) || i % width + 1 == width {
                continue;
            }
            if [i - 1, i + 1, i - width, i + width]
                .into_iter()
                .all(|j| out[j][read] == here)
            {
                continue;
            }
            let near = |j| field[j] != 0 && contrast(src[i], src[j]) < COLOR_EDGE;
            let (u, d, l, r) = (near(i - width), near(i + width), near(i - 1), near(i + 1));
            let mut low = 0;
            let mut high = 0;
            let mut count = 0_u8;
            for (j, ok) in [
                (i - width, u),
                (i + width, d),
                (i - 1, l),
                (i + 1, r),
                (i - width - 1, (u || l) && near(i - width - 1)),
                (i - width + 1, (u || r) && near(i - width + 1)),
                (i + width - 1, (d || l) && near(i + width - 1)),
                (i + width + 1, (d || r) && near(i + width + 1)),
            ] {
                if ok {
                    low += u8::from(out[j][read] < here);
                    high += u8::from(out[j][read] > here);
                    count += 1;
                }
            }
            // Near a cut or the edge of a small shape, keep the end of
            // a shadow unless at least two more neighbors disagree.
            let threshold = count.div_ceil(2).max(2);
            if low > threshold {
                out[i][write] = here - 1;
            } else if high > threshold {
                out[i][write] = here + 1;
            }
        }
    }
    for i in 0..out.len() {
        let mut band = out[i][2];
        if field[i] != 0
            && i >= width
            && i + width < out.len()
            && !i.is_multiple_of(width)
            && i % width + 1 < width
        {
            for step in [1, width] {
                let (a, c) = (i - step, i + step);
                let edge = out[a][2];
                if edge != band
                    && out[c][2] == edge
                    && field[a] != 0
                    && field[c] != 0
                    && between(src[a], src[i], src[c])
                {
                    band = edge;
                    break;
                }
            }
        }
        out[i][3] = band;
    }
}

/// Walk away from the light in both coordinates. At each step along its
/// dominant axis the incoming ray lies between the axial and diagonal
/// samples. Neither can bring a shadow across a cut in the silhouette.
fn illuminate(
    src: &[Pixel],
    width: usize,
    selection: Option<&[u8]>,
    heights: &[u16],
    settings: Settings,
    out: &mut [Pixel],
) {
    let (dy, dx) = settings.angle.rem_euclid(360.0).to_radians().sin_cos();
    let major = dx.abs().max(dy.abs());
    let minor = dx.abs().min(dy.abs());
    let fraction = if minor < 1e-6 { 0.0 } else { minor / major };
    let horizontal = dx.abs() >= dy.abs();
    let (vertical, flat) = settings.elevation.to_radians().sin_cos();
    let detail = settings.detail_height();
    // Even at grazing incidence the highest possible ridge loses all
    // its height within reach. A rising sun shortens the cast shadow.
    let fall = (0.5 + detail / settings.reach + 0.5 * vertical / flat.max(0.001)) / major;
    let softness = 1.0 + settings.reach * 0.04;
    let levels = f32::from(settings.bands.min(8));
    let rows = src.len() / width;
    let mut previous = vec![Ray::default(); width];
    let mut current = previous.clone();
    for row in 0..rows {
        let y = if dy > 0.0 { rows - 1 - row } else { row };
        for col in 0..width {
            let x = if dx > 0.0 { width - 1 - col } else { col };
            let i = y * width + x;
            if heights[i] == 0 {
                current[col] = Ray::default();
                continue;
            }
            let h = f32::from(heights[i]) / 16.0;
            let clear = Ray {
                surface: h,
                horizon: 0.0,
            };
            let same = |j: usize| {
                heights[j] > 0 && (!settings.regions || contrast(src[i], src[j]) < COLOR_EDGE)
            };
            let side = if dx > 0.0 { i + 1 } else { i.saturating_sub(1) };
            let above = if dy > 0.0 {
                i + width
            } else {
                i.saturating_sub(width)
            };
            let along_x = col > 0 && same(side);
            let along_y = row > 0 && same(above);
            let axis = if horizontal && along_x {
                current[col - 1]
            } else if !horizontal && along_y {
                previous[col]
            } else {
                clear
            };
            let diagonal = if row > 0
                && col > 0
                && (along_x || along_y)
                && same(if dy > 0.0 { side + width } else { side - width })
            {
                previous[col - 1]
            } else {
                clear
            };
            let mix = |a: f32, b: f32| a + fraction * (b - a);
            let incoming = mix(axis.horizon, diagonal.horizon) - fall;
            current[col] = Ray {
                surface: h,
                horizon: incoming.max(h),
            };
            let slope = (mix(axis.surface, diagonal.surface) - h).max(0.0) * major;
            let cast = ((incoming - h) / softness).clamp(0.0, 1.0);
            let shade = ((1.6 * slope + cast).min(1.3) * flat).clamp(0., 1.);
            let intensity = (shade * 65532.).round() as u16;
            out[i][..2].copy_from_slice(&intensity.to_le_bytes());
        }
        std::mem::swap(&mut current, &mut previous);
    }
    let radius = if settings.regions {
        (settings.reach / 10.).round().min(12.) as usize
    } else {
        0
    };
    if radius > 0 {
        if radius >= 2 {
            feather(src, [width, rows], heights, radius - 1, out);
        }
        feather(src, [width, rows], heights, radius, out);
    }
    let refine = levels > 0. && radius >= 2 && width >= 3 && rows >= 3;
    if refine {
        if radius >= 3 {
            feather(src, [width, rows], heights, radius - 2, out);
        }
        refine_bands(src, heights, width, out, levels);
    }
    let mut own = settings
        .ramp
        .map(|look| own::Shadows::new(look, settings.bands.min(8)));
    for (i, pixel) in out.iter_mut().enumerate() {
        let shade = if refine {
            f32::from(pixel[3]) / levels
        } else {
            let shade = f32::from(u16::from_le_bytes([pixel[0], pixel[1]])) / 65532.;
            if levels > 0. {
                (shade * levels).round() / levels
            } else {
                shade
            }
        };
        let coverage = f32::from(src[i][3]) * selection.map_or(1., |s| f32::from(s[i]) / 255.);
        // One color darkens by its opacity. Each color's own shadow is
        // the color to see, so it covers the drawing all the way.
        let ([r, g, b], shade) = match &mut own {
            Some(own) if shade > 0.0 => {
                let [r, g, b, _] = src[i];
                (own.of([r, g, b], shade), 1.0)
            }
            _ => (settings.color, shade),
        };
        let alpha = (coverage * settings.strength * shade).round() as u8;
        *pixel = if alpha > 0 { [r, g, b, alpha] } else { [0; 4] };
    }
}

/// Average the continuous amount of shade before choosing a hard cel
/// step. Otherwise a one-pixel stair in a curve becomes a long stripe.
/// The two u16 slots reuse the final RGBA buffer. No weight passes
/// across a gap, a selection edge or a boundary between flat colors.
fn feather(src: &[Pixel], dims: [usize; 2], field: &[u16], radius: usize, out: &mut [Pixel]) {
    let [width, rows] = dims;
    for (lines, len, line, step, slot) in [(rows, width, width, 1, 0), (width, rows, 1, width, 2)] {
        let read = |pixel: Pixel| u32::from(u16::from_le_bytes([pixel[slot], pixel[slot + 1]]));
        for y in 0..lines {
            let at = |x: usize| y * line + x * step;
            let mut start = 0;
            while start < len {
                if field[at(start)] == 0 {
                    start += 1;
                    continue;
                }
                let mut end = start + 1;
                while end < len
                    && field[at(end)] > 0
                    && contrast(src[at(end - 1)], src[at(end)]) < COLOR_EDGE
                {
                    end += 1;
                }
                // Keep the two sides of narrow details distinct even
                // when the light reaches across a much larger page.
                let radius = radius.min((end - start) / 4);
                let mut sum = 0;
                let mut left = start;
                let mut right = start;
                for x in start..end {
                    if x - left > radius {
                        sum -= read(out[at(left)]);
                        left += 1;
                    }
                    while right < end && right <= x + radius {
                        sum += read(out[at(right)]);
                        right += 1;
                    }
                    let count = (right - left) as u32;
                    let tone = ((sum + count / 2) / count) as u16;
                    out[at(x)][2 - slot..4 - slot].copy_from_slice(&tone.to_le_bytes());
                }
                start = end;
            }
        }
    }
}

/// Make a shadow layer from straight RGBA8. The optional selection holds
/// one coverage byte per source pixel. Use the same settings for previews,
/// scaling reach by the preview scale. Empty artwork yields clear pixels.
///
/// Returns `None` on invalid input, more than [`MAX_PIXELS`], a side beyond
/// [`crate::doc::MAX_SIDE`], or failure to reserve the image buffers.
#[must_use]
pub fn render(
    source: &[u8],
    size: [u32; 2],
    selection: Option<&[u8]>,
    mut settings: Settings,
) -> Option<Vec<u8>> {
    if size
        .iter()
        .any(|&side| side == 0 || side > crate::doc::MAX_SIDE)
        || ![
            settings.angle,
            settings.elevation,
            settings.reach,
            settings.strength,
            settings.detail,
        ]
        .iter()
        .all(|value| value.is_finite())
    {
        return None;
    }
    let width = size[0] as usize;
    let n = width * size[1] as usize;
    if n > MAX_PIXELS || source.len() != n * 4 || selection.is_some_and(|s| s.len() != n) {
        return None;
    }
    settings.reach = settings.reach.clamp(1.0, 2048.0);
    settings.strength = settings.strength.clamp(0.0, 1.0);
    settings.detail = settings.detail.clamp(0.0, 1.0);
    settings.elevation = settings.elevation.clamp(0.0, 90.0);
    let mut out = Vec::new();
    let src = source.as_chunks::<4>().0;
    if settings.strength == 0.0 || settings.elevation >= 90.0 {
        out.try_reserve_exact(n * 4).ok()?;
        out.resize(n * 4, 0);
        return Some(out);
    }
    let mut field = Vec::new();
    field.try_reserve_exact(n).ok()?;
    let cap = (settings.reach * 8.0).ceil() as u16;
    let mut opaque = true;
    for (i, pixel) in src.iter().enumerate() {
        opaque &= pixel[3] == 255;
        let active = pixel[3] > 0 && selection.is_none_or(|mask| mask[i] > 0);
        field.push(if active { cap } else { 0 });
    }
    if opaque && selection.is_none() && settings.regions {
        remove_paper(src, width, &mut field)?;
    }
    out.try_reserve_exact(n * 4).ok()?;
    out.resize(n * 4, 0);
    if field.iter().all(|&v| v == 0) {
        return Some(out);
    }
    let frame = !opaque || selection.is_some();
    if frame || settings.regions {
        distances(src, width, &mut field, frame, settings.regions);
    }
    relief(src, &mut field, settings.reach, settings.detail_height());
    illuminate(
        src,
        width,
        selection,
        &field,
        settings,
        out.as_chunks_mut::<4>().0,
    );
    Some(out)
}

pub mod layer;
pub(crate) mod timing;

#[cfg(test)]
mod tests {
    use super::*;

    const SIDE: usize = 25;
    const SIZE: [u32; 2] = [SIDE as u32; 2];
    const INK: Pixel = [209, 54, 22, 255];

    fn index(x: usize, y: usize) -> usize {
        y * SIDE + x
    }

    fn at(bytes: &[u8], x: usize, y: usize) -> u8 {
        bytes[4 * index(x, y) + 3]
    }

    fn square(outside: Pixel) -> Vec<Pixel> {
        let mut pixels = vec![outside; SIDE * SIDE];
        for y in 3..22 {
            pixels[index(3, y)..index(22, y)].fill(INK);
        }
        pixels
    }

    fn from_left() -> Settings {
        Settings {
            angle: 180.0,
            elevation: 25.0,
            reach: 8.0,
            strength: 1.0,
            bands: 0,
            ..Settings::default()
        }
    }

    #[test]
    fn turning_the_light_rotates_the_shadow_and_reach_controls_its_width() {
        let art = square([0; 4]);
        let shade = |s| render(art.as_flattened(), SIZE, None, s).unwrap();
        let s = from_left();
        let left = shade(s);
        let right = shade(Settings { angle: 0.0, ..s });
        let top = shade(Settings { angle: 270.0, ..s });
        let bottom = shade(Settings { angle: 90.0, ..s });
        for y in 0..SIDE {
            for x in 0..SIDE {
                let value = at(&left, x, y);
                assert_eq!(value, at(&right, SIDE - 1 - x, y));
                assert_eq!(value, at(&top, y, x));
                assert_eq!(value, at(&bottom, y, SIDE - 1 - x));
            }
        }
        assert_eq!(at(&left, 3, 12), 0);
        assert_eq!(at(&left, 21, 12), 255);
        assert_eq!(at(&left, 22, 12), 0);
        let narrow = shade(Settings { reach: 3.0, ..s });
        assert_eq!(at(&narrow, 17, 12), 0);
        assert!((1..255).contains(&at(&left, 17, 12)));
        let high = shade(Settings {
            elevation: 80.0,
            ..s
        });
        assert!(at(&high, 21, 12) < at(&left, 21, 12));
        let overhead = shade(Settings {
            elevation: 90.0,
            ..s
        });
        assert!(overhead.iter().all(|&v| v == 0));
        let default = shade(Settings::default());
        assert!(at(&default, 19, 19) > at(&default, 5, 5));
    }

    #[test]
    fn cel_steps_precede_strength_alpha_and_selection_coverage() {
        let art = square([37, 22, 11, 0]);
        let mut mask: Vec<_> = art.iter().map(|p| p[3]).collect();
        let mut photo = vec![INK; SIDE * SIDE];
        let s = Settings {
            bands: 2,
            ..from_left()
        };
        let cel = render(art.as_flattened(), SIZE, None, s).unwrap();
        let selected = render(photo.as_flattened(), SIZE, Some(&mask), s).unwrap();
        assert_eq!(cel, selected);
        assert!(
            cel.as_chunks::<4>()
                .0
                .iter()
                .all(|p| matches!(p[3], 0 | 128 | 255))
        );
        assert_eq!(at(&cel, 17, 12), 128);
        let id = index(21, 12);
        mask[id] = 128;
        photo[id][3] = 128;
        let hard = Settings {
            bands: 1,
            strength: 0.5,
            color: [7, 13, 29],
            ..s
        };
        let out = render(photo.as_flattened(), SIZE, Some(&mask), hard).unwrap();
        assert_eq!(out.as_chunks::<4>().0[id], [7, 13, 29, 32]);
        assert_eq!(at(&out, 22, 12), 0);
        assert_eq!(photo[id], [209, 54, 22, 128]);
        mask.fill(0);
        assert!(
            render(photo.as_flattened(), SIZE, Some(&mask), s)
                .unwrap()
                .iter()
                .all(|&v| v == 0)
        );
    }

    #[test]
    fn photo_ridge_casts_beyond_its_local_slope_until_a_gap_or_color_edge() {
        let mut photo = vec![[0, 0, 0, 255]; SIDE * SIDE];
        for y in 0..SIDE {
            photo[index(8, y)] = [255; 4];
        }
        let s = Settings {
            elevation: 0.0,
            reach: 12.0,
            regions: false,
            detail: 1.0,
            ..from_left()
        };
        let shade = |s| render(photo.as_flattened(), SIZE, None, s).unwrap();
        let smooth = shade(s);
        // Both pixels next to this sample have identical black luma.
        // Only the propagated light obstruction can darken it.
        assert!(at(&smooth, 11, 12) > 0);
        assert_eq!(at(&smooth, 7, 12), 0);
        assert_eq!(at(&smooth, 20, 12), 0);
        assert_eq!(at(&shade(Settings { detail: 0.0, ..s }), 11, 12), 0);
        assert_eq!(
            at(
                &shade(Settings {
                    elevation: 60.0,
                    ..s
                }),
                11,
                12
            ),
            0
        );
        let mut mask = vec![255; SIDE * SIDE];
        let split = render(
            photo.as_flattened(),
            SIZE,
            Some(&mask),
            Settings { regions: true, ..s },
        )
        .unwrap();
        assert_eq!(at(&split, 9, 12), 0);
        for y in 0..SIDE {
            mask[index(9, y)] = 0;
        }
        let sliced = render(photo.as_flattened(), SIZE, Some(&mask), s).unwrap();
        assert_eq!(at(&sliced, 9, 12), 0);
        assert_eq!(at(&sliced, 10, 12), 0);
        assert_eq!(at(&sliced, 11, 12), 0);
    }

    #[test]
    fn paper_stays_clear_but_an_enclosed_region_of_the_same_color_is_shaded() {
        let mut art = square([255; 4]);
        for y in 7..18 {
            art[index(7, y)..index(18, y)].fill([255; 4]);
        }
        let out = render(art.as_flattened(), SIZE, None, from_left()).unwrap();
        assert_eq!(at(&out, 2, 12), 0);
        assert_eq!(at(&out, 22, 12), 0);
        assert_eq!(at(&out, 7, 12), 0);
        assert!(at(&out, 17, 12) > 0);
        assert_eq!(at(&out, 18, 12), 0);
        assert!(at(&out, 21, 12) > 0);
    }

    #[test]
    fn two_islands_touching_at_a_corner_do_not_cast_on_each_other() {
        let settings = Settings {
            detail: 1.0,
            regions: false,
            bands: 0,
            ..Settings::default()
        };
        let art = [[255_u8; 4], [0; 4], [0; 4], [0, 0, 0, 255]];
        let out = render(art.as_flattened(), [2, 2], None, settings).unwrap();
        assert!(out.iter().all(|&v| v == 0));
    }

    #[test]
    fn small_islands_keep_shadows_inside_large_pages() {
        let mut art = vec![[0; 4]; 96 * 72];
        for len in [7usize, 11, 18, 32] {
            art.fill([0; 4]);
            for y in 4..4 + len {
                for x in 1..=len {
                    art[96 * y + x] = INK;
                }
            }
            let s = Settings {
                angle: 180.,
                strength: 1.,
                bands: 1,
                reach: 1024.,
                ..Settings::default()
            };
            let result = render(art.as_flattened(), [96, 72], None, s).unwrap();
            let at = |x| result[4 * ((4 + len / 2) * 96 + x) + 3];
            assert_eq!(at(len), 255, "length {len}");
            assert_eq!(at(1), 0);
        }
    }

    #[test]
    fn curved_flats_do_not_produce_repeated_teeth_in_a_cel_shadow() {
        let n = 192_usize;
        let mut disc = vec![[0; 4]; n * n];
        for (i, pixel) in disc.iter_mut().enumerate() {
            let x = (i % n) as i32 - 96;
            let y = (i / n) as i32 - 96;
            if x * x + y * y <= 80 * 80 {
                *pixel = INK;
            }
        }
        let pixels = render(
            disc.as_flattened(),
            [192, 192],
            None,
            Settings {
                reach: 38.,
                angle: 223.,
                bands: 2,
                ..Settings::default()
            },
        )
        .unwrap();
        // Cross the lower-right curve from its lit center to the rim.
        // A shadow can gain two bands, but should not flash back and forth.
        let mut jumps = 0;
        for x in 112..160 {
            let mut last = 0;
            for y in 96..176 {
                let i = y * n + x;
                if disc[i][3] == 0 {
                    break;
                }
                let v = pixels[i * 4 + 3];
                jumps += usize::from(v != last);
                last = v;
            }
        }
        assert!(jumps <= 120, "{jumps} transitions in 48 scanlines");
    }

    fn full_shade() -> Pixel {
        let [lo, hi] = 65532_u16.to_le_bytes();
        [lo, hi, 0, 0]
    }

    #[test]
    fn cel_cleanup_repairs_antialiased_glints_but_keeps_real_ink_and_selection_cuts() {
        let amber = [240, 116, 32, 255];
        let gold = [240, 220, 112, 255];
        let mix = [240, 168, 72, 255];
        let middle = |color: Pixel, connected: bool| {
            let mut colors = [amber; 9];
            colors[4] = color;
            colors[5] = gold;
            let mut field = [16; 9];
            if !connected {
                field[5] = 0;
            }
            let mut out = [full_shade(); 9];
            out[4] = [0; 4];
            refine_bands(&colors, &field, 3, &mut out, 2.);
            out[4][3]
        };
        assert_eq!(middle(mix, true), 2);
        assert_eq!(middle([110, 100, 80, 255], true), 0);
        assert_eq!(middle(mix, false), 0);
    }

    #[test]
    fn isolated_stairs_disappear_without_crossing_diagonal_gaps_or_thin_lines() {
        let mut field = [1; 25];
        let band = |mask: &[u16], thread: bool| {
            let mut out = [full_shade(); 25];
            out[12] = [0; 4];
            if thread {
                out[11] = [0; 4];
                out[13] = [0; 4];
            }
            refine_bands(&[INK; 25], mask, 5, &mut out, 2.);
            out[12][3]
        };
        assert_eq!(band(&field, false), 2);
        for i in [7, 11, 13, 17] {
            field[i] = 0;
        }
        assert_eq!(band(&field, false), 0);
        let mut line = [0; 25];
        line[10..15].fill(16);
        assert_eq!(band(&line, true), 0);
    }

    #[test]
    fn validates_layout_before_allocating_and_handles_thin_inputs() {
        let s = Settings::default();
        for size in [[0, 1], [1, 0], [u32::MAX; 2], [8192; 2]] {
            assert!(render(&[], size, None, s).is_none());
        }
        assert!(render(&[0; 3], [1, 1], None, s).is_none());
        assert!(render(&[0; 4], [1, 1], Some(&[]), s).is_none());
        assert!(
            render(
                &[0; 4],
                [1, 1],
                None,
                Settings {
                    angle: f32::NAN,
                    ..s
                }
            )
            .is_none()
        );
        for size in [[1, 13], [13, 1]] {
            for angle in [-60.0, 22.0, 101.0, 225.0, 731.0] {
                let out =
                    render(&[255; 52], size, Some(&[255; 13]), Settings { angle, ..s }).unwrap();
                assert_eq!(out, [0; 52]);
            }
        }
    }
}
