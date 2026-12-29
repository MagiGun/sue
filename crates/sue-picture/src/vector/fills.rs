//! The filled areas of an SVG drawing as pixels. A vector layer holds
//! lines only, so File, Import, Vector puts the fills on a raster layer of
//! their own right under the lines.

use sue_core::{PixelFormat, RasterTile2D};
use sue_io::svg::{SvgDrawing, SvgShape};

/// Rows sampled in one pixel; along a row the coverage is exact.
const ROWS: usize = 5;

/// How much smaller `drawing` is drawn to fit `size`; never larger.
pub(super) fn fit(drawing: &SvgDrawing, size: [u32; 2]) -> f32 {
    if drawing.width > 0.0 && drawing.height > 0.0 {
        (size[0] as f32 / drawing.width)
            .min(size[1] as f32 / drawing.height)
            .min(1.0)
    } else {
        1.0
    }
}

/// The fills of `drawing`, in drawing order and with smooth edges, as a
/// picture of `size`; `None` when nothing in it is filled. The outlines of
/// one element fill together, so a hole stays open.
#[must_use]
pub fn from_svg(drawing: &SvgDrawing, size: [u32; 2]) -> Option<RasterTile2D> {
    let [width, height] = size.map(|side| side as usize);
    let scale = fit(drawing, size);
    let mut pixels = vec![0_u8; width * height * 4];
    let mut drew = false;
    let mut rest = drawing.shapes.as_slice();
    while let Some(first) = rest.first() {
        let count = 1 + rest[1..].iter().take_while(|shape| shape.joined).count();
        let (element, after) = rest.split_at(count);
        rest = after;
        if let Some(color) = first.fill {
            drew |= fill(&mut pixels, [width, height], element, scale, color);
        }
    }
    drew.then(|| RasterTile2D::from_bytes(size[0], size[1], PixelFormat::Rgba8, pixels).ok())?
}

/// Fills one element's outlines with `color`; `false` when they cover
/// nothing of the picture.
fn fill(
    pixels: &mut [u8],
    [width, height]: [usize; 2],
    outlines: &[SvgShape],
    scale: f32,
    color: [u8; 3],
) -> bool {
    let even_odd = outlines[0].even_odd;
    // Every edge, downward, with the way it was drawn.
    let mut edges: Vec<([f32; 2], [f32; 2], i32)> = Vec::new();
    for outline in outlines.iter().filter(|outline| outline.points.len() > 2) {
        for (index, a) in outline.points.iter().enumerate() {
            let b = outline.points[(index + 1) % outline.points.len()];
            let (a, b) = (a.map(|v| v * scale), b.map(|v| v * scale));
            let finite = a.iter().chain(&b).all(|value| value.is_finite());
            if finite && a[1] < b[1] {
                edges.push((a, b, 1));
            } else if finite && b[1] < a[1] {
                edges.push((b, a, -1));
            }
        }
    }
    let top = edges.iter().map(|edge| edge.0[1]).fold(f32::MAX, f32::min);
    let bottom = edges.iter().map(|edge| edge.1[1]).fold(f32::MIN, f32::max);
    if edges.is_empty() || bottom <= 0.0 || top >= height as f32 {
        return false;
    }
    edges.sort_by(|a, b| a.0[1].total_cmp(&b.0[1]));
    let mut covered = vec![0.0_f32; width];
    let mut crossings: Vec<(f32, i32)> = Vec::new();
    let mut drew = false;
    // The edges a row can meet: those begun and not yet passed.
    let (mut next, mut live) = (0, Vec::new());
    for y in top.max(0.0) as usize..(bottom.ceil() as usize).min(height) {
        while next < edges.len() && edges[next].0[1] < (y + 1) as f32 {
            live.push(edges[next]);
            next += 1;
        }
        live.retain(|edge| edge.1[1] > y as f32);
        covered.fill(0.0);
        for row in 0..ROWS {
            let at = y as f32 + (row as f32 + 0.5) / ROWS as f32;
            crossings.clear();
            crossings.extend(
                live.iter()
                    .filter(|(a, b, _)| a[1] <= at && at < b[1])
                    .map(|(a, b, way)| (a[0] + (b[0] - a[0]) * (at - a[1]) / (b[1] - a[1]), *way)),
            );
            crossings.sort_by(|a, b| a.0.total_cmp(&b.0));
            let mut winding = 0;
            for pair in crossings.windows(2) {
                winding += pair[0].1;
                let inside = if even_odd {
                    winding & 1 != 0
                } else {
                    winding != 0
                };
                if inside {
                    span(&mut covered, pair[0].0, pair[1].0);
                }
            }
        }
        for (x, cover) in covered.iter().enumerate() {
            let alpha = (cover / ROWS as f32).min(1.0);
            if alpha > 0.0 {
                drew = true;
                over(&mut pixels[(y * width + x) * 4..][..4], color, alpha);
            }
        }
    }
    drew
}

/// Adds the part of each pixel between `from` and `to` along one row.
fn span(covered: &mut [f32], from: f32, to: f32) {
    let end = covered.len() as f32;
    let (from, to) = (from.clamp(0.0, end), to.clamp(0.0, end));
    let mut x = from as usize;
    while (x as f32) < to {
        covered[x] += to.min((x + 1) as f32) - from.max(x as f32);
        x += 1;
    }
}

/// `color` at `alpha` over one straight RGBA8 pixel.
fn over(pixel: &mut [u8], color: [u8; 3], alpha: f32) {
    let below = f32::from(pixel[3]) / 255.0 * (1.0 - alpha);
    let whole = alpha + below;
    for (channel, color) in pixel.iter_mut().zip(color) {
        let mixed = (f32::from(color) * alpha + f32::from(*channel) * below) / whole;
        *channel = mixed.round() as u8;
    }
    pixel[3] = (whole * 255.0).round() as u8;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn drawing(body: &str) -> SvgDrawing {
        sue_io::svg::parse_svg(&format!("<svg width=\"40\" height=\"20\">{body}</svg>")).unwrap()
    }

    fn at(raster: &RasterTile2D, x: usize, y: usize) -> [u8; 4] {
        let bytes = raster.bytes().unwrap();
        let start = (y * raster.width() as usize + x) * 4;
        bytes[start..start + 4].try_into().unwrap()
    }

    #[test]
    fn a_fill_covers_its_shape_with_smooth_edges_and_keeps_its_holes() {
        let ring = "M2 2 H18 V18 H2 Z M6 6 V14 H14 V6 Z";
        let raster = from_svg(
            &drawing(&format!(
                "<path d=\"{ring}\" fill=\"#c83020\"/>\
                 <rect x=\"20.5\" y=\"4\" width=\"10\" height=\"6\" fill=\"#2040f0\"/>"
            )),
            [40, 20],
        )
        .unwrap();
        assert_eq!(at(&raster, 3, 3), [200, 48, 32, 255]);
        assert_eq!(at(&raster, 10, 10), [0; 4], "the hole stays open");
        assert_eq!(at(&raster, 25, 6), [32, 64, 240, 255]);
        assert_eq!(at(&raster, 20, 6), [32, 64, 240, 128], "half covered");
        assert_eq!(at(&raster, 35, 15), [0; 4]);
        // The same outline drawn twice the same way: nonzero fills it all,
        // even-odd leaves it empty.
        let twice = "M2 2 H18 V18 H2 Z M6 6 H14 V14 H6 Z";
        let rule = |rule: &str| {
            let body = format!("<path d=\"{twice}\" fill-rule=\"{rule}\"/>");
            at(&from_svg(&drawing(&body), [40, 20]).unwrap(), 10, 10)[3]
        };
        assert_eq!((rule("nonzero"), rule("evenodd")), (255, 0));
    }

    #[test]
    fn a_drawing_shrinks_to_fit_and_one_of_lines_has_no_fills() {
        let half = from_svg(
            &drawing("<rect width=\"40\" height=\"20\" fill=\"red\"/>"),
            [20, 20],
        )
        .unwrap();
        assert_eq!(at(&half, 19, 9)[3], 255);
        assert_eq!(at(&half, 5, 11)[3], 0);
        let lines = drawing("<rect width=\"9\" height=\"9\" fill=\"none\" stroke=\"red\"/>");
        assert!(from_svg(&lines, [40, 20]).is_none());
        let away = drawing("<rect x=\"90\" y=\"90\" width=\"9\" height=\"9\"/>");
        assert!(from_svg(&away, [40, 20]).is_none());
    }
}
