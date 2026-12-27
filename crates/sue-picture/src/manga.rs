//! Manga and comics, as Clip Studio Paint makes them: frame borders (panel
//! layouts with gutters, divided by dragging a line), speech balloons with
//! tails, focus lines, speed lines and screentone.
//!
//! A frame border layer is a raster layer of class [`FRAME`] that keeps its
//! panels in [`PANELS`] and draws them: clear inside, the border inked along
//! each panel's edge, the gutters between panels in the paper's color, so
//! the layers under it show only inside the panels. A balloon layer
//! ([`BALLOON`]) keeps its balloons (ellipse, rounded, cloud, flash or drawn
//! by hand) and tails in [`SHAPES`] and draws them as one white shape with
//! one outline. Both draw again from their shapes after
//! every edit, so edits stay sharp.

use sue_core::{Arena, EntityId, PixelFormat, RasterTile2D};

use crate::doc;

mod division;
pub use division::divide_along;

/// The class of a frame border layer.
pub const FRAME: &str = "sue.paint.frame";
/// A frame layer's panels (`Text`, see [`encode_panels`]).
pub const PANELS: &str = "frame.panels";
/// A frame layer's border width in pixels (`Float`).
pub const BORDER: &str = "frame.border";
/// A frame layer's gap between panels when divided, in pixels (`Float`).
pub const GUTTER: &str = "frame.gutter";

pub mod style;

/// The class of a balloon layer.
pub const BALLOON: &str = "sue.paint.balloon";
/// A balloon layer's shapes (`Text`, see [`encode_shapes`]).
pub const SHAPES: &str = "balloon.shapes";
/// A balloon layer's outline width in pixels (`Float`).
pub const LINE: &str = "balloon.line";
/// The class of an effect line layer (saturated or speed lines that stay
/// editable).
pub const EFFECT: &str = "sue.paint.effect";
/// An effect line layer's settings (`Text`, see [`EffectLines::encode`]).
pub const EFFECT_SPEC: &str = "effect.spec";

/// A panel is a simple polygon in picture pixels. A bent cut can leave a
/// concave side, so use [`outside`] for panel hit testing.
pub type Panel = Vec<[f32; 2]>;

// ----- Frame borders ------------------------------------------------------------

/// Ready-made panel layouts: a name and the panels in each row, top first.
pub const LAYOUTS: [(&str, &[usize]); 7] = [
    ("One panel", &[1]),
    ("Two rows", &[1, 1]),
    ("Three rows", &[1, 1, 1]),
    ("Four rows (4-koma)", &[1, 1, 1, 1]),
    ("Two by two", &[2, 2]),
    ("Manga page (2, 1, 2)", &[2, 1, 2]),
    ("Two by three", &[2, 2, 2]),
];

/// The panels of layout `rows` (panels per row) inside a `width` by
/// `height` page, `margin` from its edges, `gap` apart across and `gap_y`
/// apart down.
#[must_use]
pub fn layout(
    rows: &[usize],
    width: f32,
    height: f32,
    margin: f32,
    gap: f32,
    gap_y: f32,
) -> Vec<Panel> {
    let (x0, y0) = (margin, margin);
    let (inner_w, inner_h) = (
        (width - 2.0 * margin).max(1.0),
        (height - 2.0 * margin).max(1.0),
    );
    let count = rows.len().max(1) as f32;
    let row_h = ((inner_h - gap_y * (count - 1.0)) / count).max(1.0);
    let mut panels = Vec::new();
    for (row, &columns) in rows.iter().enumerate() {
        let columns = columns.max(1) as f32;
        let column_w = ((inner_w - gap * (columns - 1.0)) / columns).max(1.0);
        let top = y0 + row as f32 * (row_h + gap_y);
        for column in 0..columns as usize {
            let left = x0 + column as f32 * (column_w + gap);
            panels.push(vec![
                [left, top],
                [left + column_w, top],
                [left + column_w, top + row_h],
                [left, top + row_h],
            ]);
        }
    }
    panels
}

/// A rectangle panel from two corners.
#[must_use]
pub fn rectangle(a: [f32; 2], b: [f32; 2]) -> Panel {
    let (x0, x1) = (a[0].min(b[0]), a[0].max(b[0]));
    let (y0, y1) = (a[1].min(b[1]), a[1].max(b[1]));
    vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1]]
}

/// How far `p` is outside a convex polygon (negative inside: how far from
/// its nearest edge).
#[must_use]
pub fn signed_distance(polygon: &[[f32; 2]], p: [f32; 2]) -> f32 {
    if polygon.len() < 3 {
        return f32::INFINITY;
    }
    let area: f32 = polygon
        .iter()
        .zip(polygon.iter().cycle().skip(1))
        .map(|(a, b)| a[0] * b[1] - b[0] * a[1])
        .sum();
    let turn = if area >= 0.0 { 1.0 } else { -1.0 };
    let mut out = f32::NEG_INFINITY;
    for (a, b) in polygon.iter().zip(polygon.iter().cycle().skip(1)) {
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let length = dx.hypot(dy);
        if length < 1e-6 {
            continue;
        }
        // The outward normal of an edge of a polygon turning `turn` ways.
        let (nx, ny) = (dy * turn / length, -dx * turn / length);
        out = out.max((p[0] - a[0]) * nx + (p[1] - a[1]) * ny);
    }
    out
}

/// How far `p` is outside panel `polygon`, convex or not (negative
/// inside), as [`render_frames`] measures it.
#[must_use]
pub fn outside(polygon: &[[f32; 2]], p: [f32; 2]) -> f32 {
    polygon_distance(polygon, p)
}

/// How far `p` is outside any simple polygon, convex or not (negative
/// inside): the distance to its nearest edge, signed by the even-odd rule.
fn polygon_distance(polygon: &[[f32; 2]], p: [f32; 2]) -> f32 {
    if polygon.len() < 3 {
        return f32::INFINITY;
    }
    let mut nearest = f32::INFINITY;
    let mut inside = false;
    for (a, b) in polygon.iter().zip(polygon.iter().cycle().skip(1)) {
        let (ex, ey) = (b[0] - a[0], b[1] - a[1]);
        let (wx, wy) = (p[0] - a[0], p[1] - a[1]);
        let t = ((wx * ex + wy * ey) / (ex * ex + ey * ey).max(1e-12)).clamp(0.0, 1.0);
        nearest = nearest.min((wx - ex * t).hypot(wy - ey * t));
        if (a[1] > p[1]) != (b[1] > p[1]) && p[0] < a[0] + ex * (p[1] - a[1]) / ey {
            inside = !inside;
        }
    }
    if inside { -nearest } else { nearest }
}

/// The panels with the one under the middle of the line from `a` to `b`
/// cut in two along it, `gap` apart (Clip Studio Paint's frame border
/// division). `None` if the line cuts no panel.
#[must_use]
pub fn divide(panels: &[Panel], a: [f32; 2], b: [f32; 2], gap: f32) -> Option<Vec<Panel>> {
    let middle = [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
    let index = panels
        .iter()
        .position(|panel| outside(panel, middle) < 0.0)?;
    let halves = divide_along(&panels[index], &[a, b], gap)?;
    let mut out = panels.to_vec();
    out.splice(index..=index, halves);
    Some(out)
}

/// The second folder of a cut, beside the first. Returns the edit and
/// the new frame line and mask ids, so resizing both halves can be part
/// of the same undo step. Copying a block remaps nested layers and masks.
///
/// # Errors
/// The frame is missing its folder or mask, or copying would separate
/// linked artwork from its animation or camera.
pub fn copy_frame_folder(
    arena: &Arena,
    picture: EntityId,
    layer: EntityId,
    name: String,
    contents: bool,
) -> Result<(doc::Edit, EntityId, EntityId), String> {
    let missing = || tr!("layer-not-picture");
    let folder = doc::folder_of(arena, layer).ok_or_else(missing)?;
    let mask = doc::mask_of(arena, folder).ok_or_else(missing)?;
    let block = if contents {
        let block = doc::with_members(arena, picture, &[folder]);
        doc::check_world_selection(arena, picture, &block)?;
        if let Some(sequence) = crate::anim::timeline(arena, picture)
            && block
                .iter()
                .any(|id| crate::anim::track_of(sequence, *id).is_some())
        {
            return Err(tr!("frame-cut-animated"));
        }
        block
    } else {
        vec![layer, folder]
    };
    let keys = doc::keys_above(arena, picture, Some(folder), block.len());
    let roots = std::collections::HashMap::from([(folder, (doc::folder_of(arena, folder), name))]);
    let (edit, copies) = doc::duplicate_block(arena, picture, &block, keys, &roots)?;
    Ok((
        edit,
        *copies.get(&layer).ok_or_else(missing)?,
        *copies.get(&mask).ok_or_else(missing)?,
    ))
}

fn frame_distances(panels: &[Panel], size: [u32; 2], border: f32) -> Vec<f32> {
    frame_samples(panels, size, border, |_, _, _| {})
}

/// Scan each outline once per row. For a curved frame, testing every
/// sample of the curve at every pixel would make large pages expensive.
/// Only the band within the widest border and its soft edge needs exact
/// distances. Beyond it, the even-odd rule alone decides coverage.
/// `win` receives the pixel, panel and distance whenever a panel wins.
fn frame_samples(
    panels: &[Panel],
    [width, height]: [u32; 2],
    border: f32,
    mut win: impl FnMut(usize, usize, f32),
) -> Vec<f32> {
    let mut distance = vec![f32::INFINITY; (width * height) as usize];
    let reach = border.max(0.0) + 2.0;
    let mut nearest = vec![reach; width as usize];
    let mut crossings = Vec::new();
    for (number, panel) in panels.iter().enumerate() {
        if panel.len() < 3 {
            continue;
        }
        let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for p in panel {
            (x0, y0, x1, y1) = (x0.min(p[0]), y0.min(p[1]), x1.max(p[0]), y1.max(p[1]));
        }
        let clamp = |value: f32, top: u32| (value as usize).min(top as usize);
        let span = clamp(x0 - reach, width)..clamp(x1 + reach + 1.0, width);
        for y in clamp(y0 - reach, height)..clamp(y1 + reach + 1.0, height) {
            let cy = y as f32 + 0.5;
            nearest[span.clone()].fill(reach);
            crossings.clear();
            for (a, b) in panel.iter().zip(panel.iter().cycle().skip(1)) {
                if cy < a[1].min(b[1]) - reach || cy > a[1].max(b[1]) + reach {
                    continue;
                }
                let (ex, ey) = (b[0] - a[0], b[1] - a[1]);
                let wy = cy - a[1];
                if (a[1] > cy) != (b[1] > cy) {
                    crossings.push(a[0] + ex * wy / ey);
                }
                // Restrict long slanted edges to the part near this row.
                let [left, right] = if ey == 0.0 {
                    [a[0], b[0]]
                } else {
                    [wy - reach, wy + reach].map(|v| a[0] + ex * (v / ey).clamp(0.0, 1.0))
                };
                let first = clamp(left.min(right) - reach, width);
                let last = clamp(left.max(right) + reach + 1.0, width);
                let length_sq = (ex * ex + ey * ey).max(1e-12);
                for (offset, d) in nearest[first..last].iter_mut().enumerate() {
                    let wx = (offset + first) as f32 + 0.5 - a[0];
                    let t = ((wx * ex + wy * ey) / length_sq).clamp(0.0, 1.0);
                    *d = d.min((wx - ex * t).hypot(wy - ey * t));
                }
            }
            // Count intersections strictly to the right of the pixel,
            // exactly as polygon_distance does for Object hit testing.
            crossings.sort_unstable_by(|a, b| b.total_cmp(a));
            for x in span.clone() {
                while crossings.last().is_some_and(|v| *v <= x as f32 + 0.5) {
                    crossings.pop();
                }
                let index = y * width as usize + x;
                let d = if crossings.len() % 2 == 1 {
                    -nearest[x]
                } else {
                    nearest[x]
                };
                if d < distance[index] {
                    distance[index] = d;
                    win(index, number, d);
                }
            }
        }
    }
    distance
}

/// A folder's black frame lines (RGBA8) and mask (Gray8). Both use
/// the same distance field and anti-aliasing width, in pixels.
#[must_use]
pub fn render_frame_folder(
    panels: &[Panel],
    size: [u32; 2],
    border: f32,
    edge: f32,
) -> (Vec<u8>, Vec<u8>) {
    let coverage = |distance: f32| {
        if edge <= 0.0 {
            if distance >= 0.0 { 255 } else { 0 }
        } else {
            ((distance / edge + 0.5).clamp(0.0, 1.0) * 255.0).round() as u8
        }
    };
    let distance = frame_distances(panels, size, border);
    let mut mask = vec![0; distance.len()];
    let mut ink = vec![0; distance.len() * 4];
    for (index, d) in distance.into_iter().enumerate() {
        mask[index] = coverage(-d);
        // The mask already smooths the outer edge. Only smooth the
        // inner edge of the line here.
        if mask[index] > 0 && border > 0.0 {
            ink[index * 4 + 3] = coverage(d + border);
        }
    }
    (ink, mask)
}

/// Frame borders drawn into RGBA8 pixels: clear inside the panels, the
/// border (`border` pixels, black) along each panel's inner edge, and
/// `gutter` (the paper's color) everywhere else.
#[must_use]
pub fn render_frames(
    panels: &[Panel],
    width: u32,
    height: u32,
    border: f32,
    gutter: [u8; 3],
) -> Vec<u8> {
    let distance = frame_distances(panels, [width, height], border);
    let half = border.max(0.0) / 2.0;
    let mut out = vec![0; (width * height * 4) as usize];
    for (index, d) in distance.into_iter().enumerate() {
        let ink = if border > 0.0 {
            (half - (d + half).abs() + 0.5).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let outside = (d + 0.5).clamp(0.0, 1.0);
        let alpha = ink + (1.0 - ink) * outside;
        if alpha <= 0.0 {
            continue;
        }
        let paper = outside * (1.0 - ink) / alpha;
        let pixel = &mut out[index * 4..index * 4 + 4];
        for (channel, value) in pixel.iter_mut().zip(gutter) {
            *channel = (f32::from(value) * paper).round() as u8;
        }
        pixel[3] = (alpha * 255.0).round() as u8;
    }
    out
}

/// Panels as text: each panel's points as `x,y`, panels apart by `;`.
/// Keep subpixel joins so a later cut follows the existing mask exactly.
#[must_use]
pub fn encode_panels(panels: &[Panel]) -> String {
    panels
        .iter()
        .map(|panel| {
            panel
                .iter()
                .map(|[x, y]| format!("{x},{y}"))
                .collect::<Vec<_>>()
                .join(" ")
        })
        .collect::<Vec<_>>()
        .join(";")
}

/// Panels read back from [`encode_panels`]; what does not read is left out.
#[must_use]
pub fn decode_panels(text: &str) -> Vec<Panel> {
    text.split(';')
        .map(|panel| {
            panel
                .split_whitespace()
                .filter_map(|pair| {
                    let (x, y) = pair.split_once(',')?;
                    Some([x.parse().ok()?, y.parse().ok()?])
                })
                .collect::<Panel>()
        })
        .filter(|panel| panel.len() >= 3)
        .collect()
}

// ----- Balloons -----------------------------------------------------------------

/// A part of a balloon layer.
#[derive(Clone, Debug, PartialEq)]
pub enum Shape {
    /// An ellipse balloon in its box `[x0, y0, x1, y1]`.
    Ellipse([f32; 4]),
    /// A tail: a triangle from a balloon to its point.
    Tail([[f32; 2]; 3]),
    /// A rounded rectangle balloon in its box.
    Rounded([f32; 4]),
    /// A cloud (thought) balloon in its box: puffs around an ellipse.
    Cloud([f32; 4]),
    /// A flash (shout) balloon in its box: spikes around an ellipse.
    Flash([f32; 4]),
    /// A balloon drawn by hand: its outline, closed.
    Drawn(Vec<[f32; 2]>),
}

/// Distance from `p` to the ellipse in `rect` (negative inside).
fn ellipse_distance([x0, y0, x1, y1]: [f32; 4], p: [f32; 2]) -> f32 {
    let (cx, cy) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
    let (rx, ry) = (((x1 - x0) / 2.0).max(0.5), ((y1 - y0) / 2.0).max(0.5));
    let (dx, dy) = (p[0] - cx, p[1] - cy);
    let k = ((dx / rx).powi(2) + (dy / ry).powi(2)).sqrt();
    if k < 1e-6 {
        return -rx.min(ry);
    }
    // The distance to the rim, from the gradient of k.
    let gradient = ((dx / (rx * rx)).powi(2) + (dy / (ry * ry)).powi(2)).sqrt() / k;
    (k - 1.0) / gradient.max(1e-6)
}

/// The puffs of a cloud balloon in `rect`: circles `[x, y, r]` along an
/// ellipse a little inside it, so they reach its edge.
fn puffs([x0, y0, x1, y1]: [f32; 4]) -> Vec<[f32; 3]> {
    let (cx, cy) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
    let (w, h) = ((x1 - x0).max(1.0), (y1 - y0).max(1.0));
    let r = (w.min(h) * 0.16).max(3.0);
    let (rx, ry) = ((w / 2.0 - r).max(1.0), (h / 2.0 - r).max(1.0));
    // About one puff per 1.5 radii of rim.
    let rim = std::f32::consts::PI * (1.5 * (rx + ry) - (rx * ry).sqrt());
    let count = ((rim / (r * 1.5)).round() as usize).clamp(6, 64);
    (0..count)
        .map(|index| {
            let angle = index as f32 / count as f32 * std::f32::consts::TAU;
            // Every other puff a little smaller, as drawn by hand.
            let size = if index % 2 == 0 { 1.0 } else { 0.82 };
            [cx + rx * angle.cos(), cy + ry * angle.sin(), r * size]
        })
        .collect()
}

/// The outline of a flash balloon in `rect`: spikes from an ellipse out
/// to the box, uneven as Clip Studio Paint's.
fn spikes([x0, y0, x1, y1]: [f32; 4]) -> Vec<[f32; 2]> {
    let (cx, cy) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
    let (rx, ry) = (((x1 - x0) / 2.0).max(1.0), ((y1 - y0) / 2.0).max(1.0));
    let count = (((rx + ry) / 9.0).round() as u32).clamp(12, 48);
    let mut points = Vec::new();
    for index in 0..count {
        let angle = |part: f32| (index as f32 + part) / count as f32 * std::f32::consts::TAU;
        let reach = 0.82 + 0.18 * chance(count, index, 7);
        let a = angle(0.0);
        points.push([cx + rx * reach * a.cos(), cy + ry * reach * a.sin()]);
        let b = angle(0.5);
        points.push([cx + rx * 0.66 * b.cos(), cy + ry * 0.66 * b.sin()]);
    }
    points
}

impl Shape {
    /// How far `p` is outside the shape (negative inside).
    #[must_use]
    pub fn distance(&self, p: [f32; 2]) -> f32 {
        match self {
            Self::Ellipse(rect) => ellipse_distance(*rect, p),
            Self::Tail(points) => signed_distance(points, p),
            Self::Rounded([x0, y0, x1, y1]) => {
                let (cx, cy) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
                let (hw, hh) = ((x1 - x0) / 2.0, (y1 - y0) / 2.0);
                let r = (hw.min(hh) * 0.45).max(0.0);
                let (qx, qy) = ((p[0] - cx).abs() - hw + r, (p[1] - cy).abs() - hh + r);
                qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - r
            }
            Self::Cloud(rect) => {
                let puffs = puffs(*rect);
                let r = puffs.first().map_or(0.0, |puff| puff[2]);
                let [x0, y0, x1, y1] = *rect;
                let body = ellipse_distance([x0 + r, y0 + r, x1 - r, y1 - r], p);
                puffs
                    .iter()
                    .map(|[x, y, r]| (p[0] - x).hypot(p[1] - y) - r)
                    .fold(body, f32::min)
            }
            Self::Flash(rect) => polygon_distance(&spikes(*rect), p),
            Self::Drawn(points) => polygon_distance(points, p),
        }
    }

    /// The box a balloon's words go in, `[x0, y0, x1, y1]`; `None` for a
    /// tail.
    #[must_use]
    pub fn balloon(&self) -> Option<[f32; 4]> {
        match self {
            Self::Tail(_) => None,
            _ => Some(self.bounds()),
        }
    }

    /// Its box, `[x0, y0, x1, y1]`.
    #[must_use]
    pub fn bounds(&self) -> [f32; 4] {
        let around = |points: &[[f32; 2]]| {
            points.iter().fold(
                [f32::MAX, f32::MAX, f32::MIN, f32::MIN],
                |[x0, y0, x1, y1], p| [x0.min(p[0]), y0.min(p[1]), x1.max(p[0]), y1.max(p[1])],
            )
        };
        match self {
            Self::Ellipse(rect) | Self::Rounded(rect) | Self::Cloud(rect) | Self::Flash(rect) => {
                *rect
            }
            Self::Tail(points) => around(points),
            Self::Drawn(points) => around(points),
        }
    }
}

/// A tail from inside a balloon at `from` to its point at `to`, `width`
/// pixels wide where it leaves the balloon.
#[must_use]
pub fn tail(from: [f32; 2], to: [f32; 2], width: f32) -> Shape {
    let (dx, dy) = (to[0] - from[0], to[1] - from[1]);
    let length = dx.hypot(dy).max(1e-3);
    let (nx, ny) = (-dy / length * width / 2.0, dx / length * width / 2.0);
    Shape::Tail([
        [from[0] + nx, from[1] + ny],
        [from[0] - nx, from[1] - ny],
        to,
    ])
}

/// A thought balloon's tail: bubbles growing smaller from the balloon in
/// `rect` toward `to`.
#[must_use]
pub fn bubbles(rect: [f32; 4], to: [f32; 2]) -> Vec<Shape> {
    let [x0, y0, x1, y1] = rect;
    let middle = [(x0 + x1) / 2.0, (y0 + y1) / 2.0];
    // From where the line to the point leaves the balloon.
    let (dx, dy) = (to[0] - middle[0], to[1] - middle[1]);
    let mut t = 0.0;
    while t < 1.0 && ellipse_distance(rect, [middle[0] + dx * t, middle[1] + dy * t]) < 0.0 {
        t += 0.01;
    }
    let start = [middle[0] + dx * t, middle[1] + dy * t];
    let size = ((x1 - x0).min(y1 - y0) * 0.16).max(4.0);
    let length = (to[0] - start[0]).hypot(to[1] - start[1]);
    if length < size {
        return Vec::new();
    }
    let count = 3;
    (0..count)
        .map(|index| {
            let along = (index as f32 + 0.6) / count as f32;
            let r = size * (1.0 - 0.28 * index as f32) / 2.0;
            let c = [
                start[0] + (to[0] - start[0]) * along,
                start[1] + (to[1] - start[1]) * along,
            ];
            Shape::Ellipse([c[0] - r, c[1] - r * 0.8, c[0] + r, c[1] + r * 0.8])
        })
        .collect()
}

/// Balloons drawn into RGBA8 pixels: every shape filled white as one, and
/// one black outline `line` pixels wide around them all.
#[must_use]
pub fn render_balloons(shapes: &[Shape], width: u32, height: u32, line: f32) -> Vec<u8> {
    let count = (width * height) as usize;
    let (mut fill, mut edge) = (vec![0.0_f32; count], vec![0.0_f32; count]);
    for shape in shapes {
        let [x0, y0, x1, y1] = shape.bounds();
        let reach = line + 2.0;
        let clamp = |value: f32, top: u32| (value.max(0.0) as u32).min(top);
        for y in clamp(y0 - reach, height)..clamp(y1 + reach + 1.0, height) {
            for x in clamp(x0 - reach, width)..clamp(x1 + reach + 1.0, width) {
                let index = (y * width + x) as usize;
                let d = shape.distance([x as f32 + 0.5, y as f32 + 0.5]);
                fill[index] = fill[index].max((0.5 - d).clamp(0.0, 1.0));
                edge[index] = edge[index].max((0.5 - (d - line)).clamp(0.0, 1.0));
            }
        }
    }
    let mut out = vec![0; count * 4];
    for index in 0..count {
        let (white, alpha) = (fill[index], edge[index].max(fill[index]));
        if alpha <= 0.0 {
            continue;
        }
        let shade = (255.0 * white / alpha).round() as u8;
        out[index * 4..index * 4 + 4].copy_from_slice(&[
            shade,
            shade,
            shade,
            (alpha * 255.0).round() as u8,
        ]);
    }
    out
}

/// Balloon shapes as text, apart by `;`: `e:x0,y0,x1,y1` (ellipse),
/// `r:`, `c:` and `f:` (rounded, cloud and flash, by their boxes),
/// `t:x,y,x,y,x,y` (a tail) and `d:x,y,...` (drawn by hand).
#[must_use]
pub fn encode_shapes(shapes: &[Shape]) -> String {
    let numbers = |values: &[f32]| {
        values
            .iter()
            .map(|value| value.round().to_string())
            .collect::<Vec<_>>()
            .join(",")
    };
    shapes
        .iter()
        .map(|shape| match shape {
            Shape::Ellipse(rect) => format!("e:{}", numbers(rect)),
            Shape::Tail(points) => format!("t:{}", numbers(&points.concat())),
            Shape::Rounded(rect) => format!("r:{}", numbers(rect)),
            Shape::Cloud(rect) => format!("c:{}", numbers(rect)),
            Shape::Flash(rect) => format!("f:{}", numbers(rect)),
            Shape::Drawn(points) => format!("d:{}", numbers(&points.concat())),
        })
        .collect::<Vec<_>>()
        .join(";")
}

/// Balloon shapes read back from [`encode_shapes`].
#[must_use]
pub fn decode_shapes(text: &str) -> Vec<Shape> {
    text.split(';')
        .filter_map(|part| {
            let (kind, values) = part.trim().split_once(':')?;
            let values: Vec<f32> = values
                .split(',')
                .filter_map(|value| value.parse().ok())
                .collect();
            match (kind, values.as_slice()) {
                ("e", &[x0, y0, x1, y1]) => Some(Shape::Ellipse([x0, y0, x1, y1])),
                ("t", &[ax, ay, bx, by, cx, cy]) => {
                    Some(Shape::Tail([[ax, ay], [bx, by], [cx, cy]]))
                }
                ("r", &[x0, y0, x1, y1]) => Some(Shape::Rounded([x0, y0, x1, y1])),
                ("c", &[x0, y0, x1, y1]) => Some(Shape::Cloud([x0, y0, x1, y1])),
                ("f", &[x0, y0, x1, y1]) => Some(Shape::Flash([x0, y0, x1, y1])),
                ("d", values) if values.len() >= 6 && values.len() % 2 == 0 => {
                    Some(Shape::Drawn(values.as_chunks::<2>().0.to_vec()))
                }
                _ => None,
            }
        })
        .collect()
}

// ----- Lines and tone, as filters -------------------------------------------------

/// A steady chance from 0 to 1.
fn chance(seed: u32, index: u32, salt: u32) -> f32 {
    let mut h = seed ^ index.wrapping_mul(0x9E37_79B1) ^ salt.wrapping_mul(0x85EB_CA6B);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 12;
    h = h.wrapping_mul(0x297A_2D39);
    h ^= h >> 15;
    (h & 0xFFFF) as f32 / 65_535.0
}

/// Draws a line from `from` (full width) to `to` (a point) with Sue's pen,
/// thinning as pressure falls, `profile` giving the pressure along it.
fn ink_line(
    raster: &mut RasterTile2D,
    from: [f32; 2],
    to: [f32; 2],
    width: f32,
    rgb: [u8; 3],
    profile: impl Fn(f32) -> f32,
) {
    ink_path(raster, [from, to], 0.0, width, rgb, profile);
}

/// [`ink_line`] bowed to one side by `bend` times its length (a
/// quadratic curve whose middle sits that far off the straight line;
/// 0 is straight).
fn ink_path(
    raster: &mut RasterTile2D,
    [from, to]: [[f32; 2]; 2],
    bend: f32,
    width: f32,
    rgb: [u8; 3],
    profile: impl Fn(f32) -> f32,
) {
    use sue_brush::input::{Device, Kind, Sample, Settings};
    use sue_model::brush::{Binding, input, param};
    let mut preset = sue_model::BrushPreset::new("Pen");
    preset.set(param::SIZE, width.max(0.5));
    preset
        .dynamics
        .push(Binding::new(param::SIZE, input::PRESSURE).range(0.0, 1.0));
    let color = rgb.map(|value| f32::from(value) / 255.0);
    let colors = sue_brush::paint::Colors {
        main: color,
        sub: color,
    };
    let mut stroke = sue_brush::replay::StoredStroke::new(
        sue_brush::replay::ENGINE,
        [0; 32],
        &Settings::new(Device::Pen),
        colors,
        Vec::new(),
    );
    let length = (to[0] - from[0]).hypot(to[1] - from[1]);
    let steps = (length / 6.0).ceil().max(2.0) as u32;
    for step in 0..=steps {
        let t = step as f32 / steps as f32;
        // The control point twice the bend off the middle puts the
        // curve's middle one bend off it.
        let off = 2.0 * bend * t * (1.0 - t) * 2.0;
        let at = [
            from[0] + (to[0] - from[0]) * t - (to[1] - from[1]) * off,
            from[1] + (to[1] - from[1]) * t + (to[0] - from[0]) * off,
        ];
        let kind = if step == 0 { Kind::Down } else { Kind::Move };
        stroke.samples.push(
            Sample::new(kind, at, f64::from(step) / 200.0).pressing(profile(t).clamp(0.0, 1.0)),
        );
    }
    stroke
        .samples
        .push(Sample::new(Kind::Up, to, f64::from(steps + 1) / 200.0));
    let _ = sue_brush::replay::paint(
        &stroke,
        &preset,
        sue_brush::paint::Resources::default(),
        raster,
        [0, 0],
        false,
    );
}

/// Paints with lines on an RGBA8 buffer through a raster.
fn with_raster(pixels: &mut [u8], width: u32, height: u32, paint: impl FnOnce(&mut RasterTile2D)) {
    let Ok(mut raster) =
        RasterTile2D::from_bytes(width, height, PixelFormat::Rgba8, pixels.to_vec())
    else {
        return;
    };
    paint(&mut raster);
    if let Some(bytes) = raster.bytes() {
        pixels.copy_from_slice(bytes);
    }
}

/// Focus lines (Clip Studio Paint's saturated lines): `count` lines from
/// beyond the edges toward `center`, stopping short of a clear middle
/// `gap` of the way out (0 to 1), `width` pixels at their base, their
/// lengths varying by `jitter` (0 to 1).
#[allow(clippy::too_many_arguments, reason = "a filter's settings")]
pub fn focus_lines(
    pixels: &mut [u8],
    width: u32,
    height: u32,
    center: [f32; 2],
    count: u32,
    gap: f32,
    line: f32,
    jitter: f32,
    seed: u32,
    rgb: [u8; 3],
) {
    let far = (width as f32).hypot(height as f32);
    let near = gap.clamp(0.0, 1.0) * (width.min(height) as f32) / 2.0;
    with_raster(pixels, width, height, |raster| {
        for index in 0..count {
            let angle = (index as f32 + (chance(seed, index, 1) - 0.5) * 0.8) / count.max(1) as f32
                * std::f32::consts::TAU;
            let reach = near * (1.0 + jitter.clamp(0.0, 1.0) * chance(seed, index, 2) * 1.5);
            let (dx, dy) = (angle.cos(), angle.sin());
            let from = [center[0] + dx * far, center[1] + dy * far];
            let to = [center[0] + dx * reach, center[1] + dy * reach];
            let thick = line * (0.5 + chance(seed, index, 3));
            ink_line(raster, from, to, thick, rgb, |t| 1.0 - t);
        }
    });
}

/// How effect lines are laid, beyond where and how many: the settings
/// of the Figure tool's saturated and speed line sub tools, kept with
/// the lines they made so Tool Property changes them later.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EffectStyle {
    /// How many lines.
    pub count: u32,
    /// Each line bowed to one side by this much of its length (Make
    /// curve; 0 straight).
    pub curve: f32,
    /// How long the lines are, 0.05 to 1: saturated lines start this far
    /// out from the rim toward beyond the edges, speed lines run this
    /// much of the way across.
    pub length: f32,
    /// How much the lengths differ from line to line, 0 to 1.
    pub jitter: f32,
    /// Lines come in bunches of this many with room between the bunches
    /// (Grouping; 1 for none).
    pub group: u32,
    /// How far past the reference ellipse saturated lines end, or how
    /// much of the picture across speed lines cover, 0 to 1 (Gap from
    /// reference position).
    pub spread: f32,
}

impl Default for EffectStyle {
    /// Saturated lines as they were drawn before these settings.
    fn default() -> Self {
        Self {
            count: 120,
            curve: 0.0,
            length: 1.0,
            jitter: 0.0,
            group: 1,
            spread: 0.35,
        }
    }
}

impl EffectStyle {
    /// Speed lines as they were drawn before these settings.
    #[must_use]
    pub fn speed() -> Self {
        Self {
            count: 90,
            length: 0.6,
            jitter: 0.6,
            spread: 1.0,
            ..Self::default()
        }
    }

    /// The same with every value in its range.
    #[must_use]
    pub fn clamped(self) -> Self {
        Self {
            count: self.count.clamp(1, 2000),
            curve: self.curve.clamp(-1.0, 1.0),
            length: self.length.clamp(0.05, 1.0),
            jitter: self.jitter.clamp(0.0, 1.0),
            group: self.group.clamp(1, 50),
            spread: self.spread.clamp(0.0, 1.0),
        }
    }

    /// Where line `index` lies (0 to 1 round, or across): evenly apart,
    /// scattered a little, bunched by [`Self::group`].
    fn place(&self, index: u32, seed: u32) -> f32 {
        let wobble = chance(seed, index, 1) - 0.5;
        if self.group <= 1 {
            return (index as f32 + wobble * 0.9) / self.count.max(1) as f32;
        }
        // Bunches spread evenly, the lines of one close together.
        let bunches = self.count.div_ceil(self.group).max(1) as f32;
        let (bunch, within) = (index / self.group, index % self.group);
        let tight = 0.4 / self.group as f32;
        (bunch as f32 + wobble * 0.1 + within as f32 * tight) / bunches
    }
}

/// Effect lines that stay editable (Clip Studio Paint's saturated and
/// speed line layers): what they are, where, and how many.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EffectLines {
    /// Speed lines along `a` to `b`; else saturated lines round the
    /// ellipse in the box from `a` to `b`.
    pub speed: bool,
    /// One end or corner.
    pub a: [f32; 2],
    /// The other.
    pub b: [f32; 2],
    /// How many lines.
    pub count: u32,
    /// Their width at the base, in pixels.
    pub line: f32,
    /// Which of the many ways to scatter them.
    pub seed: u32,
    /// Their ink, sRGB.
    pub rgb: [u8; 3],
    /// How they are laid (its count is not read: [`Self::count`] is).
    pub style: EffectStyle,
}

impl EffectLines {
    /// The lines drawn on a clear `width` by `height` layer.
    #[must_use]
    pub fn draw(&self, width: u32, height: u32) -> Vec<u8> {
        let mut pixels = vec![0; (width * height * 4) as usize];
        let (a, b) = (self.a, self.b);
        let style = EffectStyle {
            count: self.count,
            ..self.style
        }
        .clamped();
        if self.speed {
            let angle = (b[1] - a[1]).atan2(b[0] - a[0]).to_degrees();
            laid_speed_lines(
                &mut pixels,
                [width, height],
                angle,
                self.line,
                &style,
                self.seed,
                self.rgb,
            );
        } else {
            let rect = [
                a[0].min(b[0]),
                a[1].min(b[1]),
                a[0].max(b[0]),
                a[1].max(b[1]),
            ];
            laid_saturated_lines(
                &mut pixels,
                [width, height],
                rect,
                self.line,
                &style,
                self.seed,
                self.rgb,
            );
        }
        pixels
    }

    /// The style a kind of lines had before the style was kept.
    fn plain(speed: bool) -> EffectStyle {
        if speed {
            EffectStyle::speed()
        } else {
            EffectStyle::default()
        }
    }

    /// As text: `kind;ax,ay,bx,by;count;line;seed;r,g,b`, the kind `s`
    /// (saturated) or `v` (speed), then `;curve,length,jitter,group,spread`
    /// when the style is not the one lines had before it was kept.
    #[must_use]
    pub fn encode(&self) -> String {
        let [r, g, b] = self.rgb;
        let mut text = format!(
            "{};{},{},{},{};{};{};{};{r},{g},{b}",
            if self.speed { "v" } else { "s" },
            self.a[0],
            self.a[1],
            self.b[0],
            self.b[1],
            self.count,
            self.line,
            self.seed,
        );
        let style = self.style;
        let plain = Self::plain(self.speed);
        if (EffectStyle {
            count: plain.count,
            ..style
        }) != plain
        {
            text.push_str(&format!(
                ";{},{},{},{},{}",
                style.curve, style.length, style.jitter, style.group, style.spread
            ));
        }
        text
    }

    /// Read back from [`EffectLines::encode`].
    #[must_use]
    pub fn decode(text: &str) -> Option<Self> {
        let parts: Vec<&str> = text.split(';').collect();
        let (head, extra) = match parts.len() {
            6 => (&parts[..], None),
            7 => (&parts[..6], Some(parts[6])),
            _ => return None,
        };
        let [kind, at, count, line, seed, rgb] = head else {
            return None;
        };
        let numbers = |text: &str| -> Vec<f32> {
            text.split(',')
                .filter_map(|value| value.parse().ok())
                .collect()
        };
        let (&[ax, ay, bx, by], &[r, g, b]) = (numbers(at).as_slice(), numbers(rgb).as_slice())
        else {
            return None;
        };
        let speed = *kind == "v";
        let count: u32 = count.parse().ok()?;
        let mut style = Self::plain(speed);
        if let Some(extra) = extra {
            let &[curve, length, jitter, group, spread] = numbers(extra).as_slice() else {
                return None;
            };
            style = EffectStyle {
                count,
                curve,
                length,
                jitter,
                group: group.max(1.0) as u32,
                spread,
            };
        }
        style.count = count;
        Some(Self {
            speed,
            a: [ax, ay],
            b: [bx, by],
            count,
            line: line.parse().ok()?,
            seed: seed.parse().ok()?,
            rgb: [r, g, b].map(|value| value.clamp(0.0, 255.0) as u8),
            style,
        })
    }
}

/// Saturated lines with their style: from `style.length` of the way
/// toward beyond the picture's edges in to the ellipse in `rect`, each
/// ending up to `style.spread` past its rim, tapering to a point, bowed
/// by `style.curve` and bunched by `style.group`.
fn laid_saturated_lines(
    pixels: &mut [u8],
    [width, height]: [u32; 2],
    rect: [f32; 4],
    line: f32,
    style: &EffectStyle,
    seed: u32,
    rgb: [u8; 3],
) {
    let [x0, y0, x1, y1] = rect;
    let center = [(x0 + x1) / 2.0, (y0 + y1) / 2.0];
    let (rx, ry) = (((x1 - x0) / 2.0).max(1.0), ((y1 - y0) / 2.0).max(1.0));
    let far = (width as f32).hypot(height as f32) + rx.max(ry);
    with_raster(pixels, width, height, |raster| {
        for index in 0..style.count {
            let angle = style.place(index, seed) * std::f32::consts::TAU;
            let (dx, dy) = (angle.cos(), angle.sin());
            // Where the ray meets the ellipse, then a little either side.
            let rim = 1.0 / ((dx / rx).powi(2) + (dy / ry).powi(2)).sqrt();
            let reach = rim * (0.92 + style.spread * chance(seed, index, 2));
            // How far out it starts: beyond the edges at full length.
            let out = style.length * (1.0 - style.jitter * chance(seed, index, 5));
            let start = reach + (far - reach) * out.max(0.02);
            let from = [center[0] + dx * start, center[1] + dy * start];
            let to = [center[0] + dx * reach, center[1] + dy * reach];
            let thick = line * (0.5 + chance(seed, index, 3));
            // Full width most of the way in, coming to a point near the
            // rim (Clip Studio Paint's In of about a third).
            let length = (start - reach).max(1.0);
            let taper = (rim * 1.2 / length).clamp(0.1, 0.6);
            ink_path(raster, [from, to], style.curve, thick, rgb, |t| {
                ((1.0 - t) / taper).min(1.0)
            });
        }
    });
}

/// Speed lines with their style: parallel lines at `angle` degrees,
/// `style.length` of the way across give or take `style.jitter`, over
/// `style.spread` of the picture across, tapering at both ends.
fn laid_speed_lines(
    pixels: &mut [u8],
    [width, height]: [u32; 2],
    angle: f32,
    line: f32,
    style: &EffectStyle,
    seed: u32,
    rgb: [u8; 3],
) {
    let (w, h) = (width as f32, height as f32);
    let radians = angle.to_radians();
    let (dx, dy) = (radians.cos(), radians.sin());
    let (nx, ny) = (-dy, dx);
    let span = w.hypot(h);
    let center = [w / 2.0, h / 2.0];
    with_raster(pixels, width, height, |raster| {
        for index in 0..style.count {
            let place = if style.group <= 1 {
                chance(seed, index, 1)
            } else {
                style.place(index, seed)
            };
            let across = (place - 0.5) * span * style.spread.max(0.05);
            let along = (chance(seed, index, 2) - 0.5) * span * 0.6;
            // Before the style, lengths ran 0.6 less up to 0.45 of the span.
            let length = span * style.length * (1.0 - 0.75 * style.jitter * chance(seed, index, 3));
            let middle = [
                center[0] + nx * across + dx * along,
                center[1] + ny * across + dy * along,
            ];
            let from = [middle[0] - dx * length / 2.0, middle[1] - dy * length / 2.0];
            let to = [middle[0] + dx * length / 2.0, middle[1] + dy * length / 2.0];
            let thick = line * (0.4 + chance(seed, index, 4));
            ink_path(raster, [from, to], style.curve, thick, rgb, |t| {
                (t * std::f32::consts::PI).sin()
            });
        }
    });
}

/// A closed curve through `points` (Catmull-Rom), `steps` points between
/// each two: the Curve balloon's outline.
#[must_use]
pub fn smooth_closed(points: &[[f32; 2]], steps: usize) -> Vec<[f32; 2]> {
    let n = points.len();
    if n < 3 {
        return points.to_vec();
    }
    let mut out = Vec::with_capacity(n * steps);
    for index in 0..n {
        let [p0, p1, p2, p3] = [n - 1, 0, 1, 2].map(|k| points[(index + k) % n]);
        for step in 0..steps {
            let t = step as f32 / steps as f32;
            let (t2, t3) = (t * t, t * t * t);
            let at = |c: usize| {
                0.5 * (2.0 * p1[c]
                    + (p2[c] - p0[c]) * t
                    + (2.0 * p0[c] - 5.0 * p1[c] + 4.0 * p2[c] - p3[c]) * t2
                    + (3.0 * p1[c] - p0[c] - 3.0 * p2[c] + p3[c]) * t3)
            };
            out.push([at(0), at(1)]);
        }
    }
    out
}

/// An open curve through `points` (Catmull-Rom, its ends held), `steps`
/// points between each two: the Figure tool's Curve.
#[must_use]
pub fn smooth_open(points: &[[f32; 2]], steps: usize) -> Vec<[f32; 2]> {
    let n = points.len();
    if n < 3 {
        return points.to_vec();
    }
    let get = |index: isize| points[index.clamp(0, n as isize - 1) as usize];
    let mut out = Vec::with_capacity(n * steps + 1);
    for index in 0..n as isize - 1 {
        let [p0, p1, p2, p3] = [index - 1, index, index + 1, index + 2].map(get);
        for step in 0..steps {
            let t = step as f32 / steps as f32;
            let (t2, t3) = (t * t, t * t * t);
            let at = |c: usize| {
                0.5 * (2.0 * p1[c]
                    + (p2[c] - p0[c]) * t
                    + (2.0 * p0[c] - 5.0 * p1[c] + 4.0 * p2[c] - p3[c]) * t2
                    + (3.0 * p1[c] - p0[c] - 3.0 * p2[c] + p3[c]) * t3)
            };
            out.push([at(0), at(1)]);
        }
    }
    out.push(points[n - 1]);
    out
}

/// Saturated lines as Clip Studio Paint's tool draws them: `count` lines
/// from beyond the picture's edges in toward the ellipse in `rect`,
/// stopping at its rim a little in or out, `line` pixels at their base and
/// tapering to a point.
#[allow(clippy::too_many_arguments, reason = "a tool's settings")]
pub fn saturated_lines(
    pixels: &mut [u8],
    width: u32,
    height: u32,
    rect: [f32; 4],
    count: u32,
    line: f32,
    seed: u32,
    rgb: [u8; 3],
) {
    let [x0, y0, x1, y1] = rect;
    let center = [(x0 + x1) / 2.0, (y0 + y1) / 2.0];
    let (rx, ry) = (((x1 - x0) / 2.0).max(1.0), ((y1 - y0) / 2.0).max(1.0));
    let far = (width as f32).hypot(height as f32) + rx.max(ry);
    with_raster(pixels, width, height, |raster| {
        for index in 0..count {
            let angle = (index as f32 + (chance(seed, index, 1) - 0.5) * 0.9) / count.max(1) as f32
                * std::f32::consts::TAU;
            let (dx, dy) = (angle.cos(), angle.sin());
            // Where the ray meets the ellipse, then a little either side.
            let rim = 1.0 / ((dx / rx).powi(2) + (dy / ry).powi(2)).sqrt();
            let reach = rim * (0.92 + 0.35 * chance(seed, index, 2));
            let from = [center[0] + dx * far, center[1] + dy * far];
            let to = [center[0] + dx * reach, center[1] + dy * reach];
            let thick = line * (0.5 + chance(seed, index, 3));
            // Full width most of the way in, coming to a point near the
            // rim (Clip Studio Paint's In of about a third).
            let length = (far - reach).max(1.0);
            let taper = (rim * 1.2 / length).clamp(0.1, 0.6);
            ink_line(raster, from, to, thick, rgb, |t| {
                ((1.0 - t) / taper).min(1.0)
            });
        }
    });
}

/// Speed lines (Clip Studio Paint's streamlines): `count` parallel lines at
/// `angle` degrees across the picture, tapering at both ends, their
/// lengths varying by `jitter` (0 to 1).
#[allow(clippy::too_many_arguments, reason = "a filter's settings")]
pub fn speed_lines(
    pixels: &mut [u8],
    width: u32,
    height: u32,
    count: u32,
    angle: f32,
    line: f32,
    jitter: f32,
    seed: u32,
    rgb: [u8; 3],
) {
    let (w, h) = (width as f32, height as f32);
    let radians = angle.to_radians();
    let (dx, dy) = (radians.cos(), radians.sin());
    let (nx, ny) = (-dy, dx);
    let span = w.hypot(h);
    let center = [w / 2.0, h / 2.0];
    with_raster(pixels, width, height, |raster| {
        for index in 0..count {
            let across = (chance(seed, index, 1) - 0.5) * span;
            let along = (chance(seed, index, 2) - 0.5) * span * 0.6;
            let length = span * (0.6 - 0.45 * jitter.clamp(0.0, 1.0) * chance(seed, index, 3));
            let middle = [
                center[0] + nx * across + dx * along,
                center[1] + ny * across + dy * along,
            ];
            let from = [middle[0] - dx * length / 2.0, middle[1] - dy * length / 2.0];
            let to = [middle[0] + dx * length / 2.0, middle[1] + dy * length / 2.0];
            let thick = line * (0.4 + chance(seed, index, 4));
            ink_line(raster, from, to, thick, rgb, |t| {
                (t * std::f32::consts::PI).sin()
            });
        }
    });
}

/// Screentone: dots on a grid `cell` pixels apart turned `angle` degrees,
/// covering `density` (0 to 1) of the area, laid over the pixels in `rgb`.
pub fn tone(
    pixels: &mut [u8],
    width: u32,
    height: u32,
    density: f32,
    cell: f32,
    angle: f32,
    rgb: [u8; 3],
) {
    let cell = cell.max(2.0);
    let radius = cell * (density.clamp(0.0, 1.0) / std::f32::consts::PI).sqrt();
    let (sin, cos) = angle.to_radians().sin_cos();
    for y in 0..height {
        for x in 0..width {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            // Into the grid's turned frame, then to the nearest dot.
            let (u, v) = (px * cos + py * sin, -px * sin + py * cos);
            let (du, dv) = (u - (u / cell).round() * cell, v - (v / cell).round() * cell);
            let cover = (radius - du.hypot(dv) + 0.5).clamp(0.0, 1.0);
            if cover <= 0.0 {
                continue;
            }
            let at = ((y * width + x) * 4) as usize;
            let pixel = &mut pixels[at..at + 4];
            let under = f32::from(pixel[3]) / 255.0;
            let alpha = cover + under * (1.0 - cover);
            for (channel, value) in pixel.iter_mut().zip(rgb) {
                let mixed = f32::from(value) * cover + f32::from(*channel) * under * (1.0 - cover);
                *channel = (mixed / alpha.max(1e-6)).round().clamp(0.0, 255.0) as u8;
            }
            pixel[3] = (alpha * 255.0).round() as u8;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_open_curve_passes_through_its_points_and_keeps_its_ends() {
        let points = [[0.0, 0.0], [10.0, 10.0], [20.0, 0.0]];
        let curve = smooth_open(&points, 8);
        assert_eq!(curve.first(), Some(&[0.0, 0.0]));
        assert_eq!(curve.last(), Some(&[20.0, 0.0]));
        assert!(curve.contains(&[10.0, 10.0]), "through the middle point");
        assert_eq!(smooth_open(&points[..2], 8), points[..2].to_vec());
    }

    fn alpha(pixels: &[u8], width: u32, x: u32, y: u32) -> u8 {
        pixels[((y * width + x) * 4 + 3) as usize]
    }

    #[test]
    fn curved_frame_scanlines_match_point_distances_at_every_edge() {
        let panels = [
            smooth_closed(
                &[
                    [-4.75, 5.5],
                    [30.5, 1.5],
                    [8.75, 15.0],
                    [35.0, 37.4],
                    [4.0, 25.0],
                ],
                16,
            ),
            vec![
                [7.5, 1.5],
                [34.5, 1.5],
                [34.5, 30.0],
                [24.0, 8.0],
                [11.0, 23.0],
            ],
            rectangle([2.0, 16.5], [5.0, 21.5]),
        ];
        for border in [0.0, 1.5, 8.0] {
            let radius = border + 2.0;
            let mut owner = vec![usize::MAX; 40 * 32];
            let actual = frame_samples(&panels, [40, 32], border, |i, panel, _| owner[i] = panel);
            for (i, &d) in actual.iter().enumerate() {
                let p = [(i % 40) as f32 + 0.5, (i / 40) as f32 + 0.5];
                let (panel, expected) = panels
                    .iter()
                    .map(|panel| outside(panel, p))
                    .enumerate()
                    .min_by(|a, b| a.1.total_cmp(&b.1))
                    .unwrap();
                assert_eq!(d.min(radius), expected.clamp(-radius, radius), "{p:?}");
                if d.abs() < radius && d != 0.0 {
                    assert_eq!(owner[i], panel, "{p:?}");
                }
            }
        }
    }

    #[test]
    fn frame_folder_ink_and_mask_follow_the_same_diagonal() {
        let panels = vec![vec![[1.0, 1.0], [19.0, 1.0], [1.0, 19.0]]];
        let (ink, hard) = render_frame_folder(&panels, [20, 20], 2.0, 0.0);
        assert!(hard.iter().all(|&v| v == 0 || v == 255));
        assert!(ink.iter().all(|&v| v == 0 || v == 255));
        assert_eq!(alpha(&ink, 20, 1, 5), 255);
        assert_eq!(alpha(&ink, 20, 5, 5), 0);
        assert_eq!(hard[5 * 20 + 5], 255);
        assert_eq!(hard[15 * 20 + 15], 0);
        let (ink, soft) = render_frame_folder(&panels, [20, 20], 2.0, 1.5);
        assert!(soft.iter().any(|&v| (1..255).contains(&v)));
        assert!(ink.iter().any(|&v| (1..255).contains(&v)));
        let (clear, same_mask) = render_frame_folder(&panels, [20, 20], 0.0, 1.5);
        assert_eq!(same_mask, soft);
        assert!(clear.iter().all(|&v| v == 0));
    }

    #[test]
    fn frames_lay_out_divide_and_draw_with_gutters() {
        let panels = layout(&[2, 1], 200.0, 300.0, 10.0, 8.0, 12.0);
        assert_eq!(panels.len(), 3);
        assert_eq!(panels[0][0], [10.0, 10.0]);
        // Divide the bottom panel down the middle with a 10 pixel gutter.
        let divided = divide(&panels, [100.0, 150.0], [100.0, 295.0], 10.0).unwrap();
        assert_eq!(divided.len(), 4);
        assert!(signed_distance(&divided[2], [90.0, 250.0]) < 0.0);
        assert!(signed_distance(&divided[3], [110.0, 250.0]) < 0.0);
        assert!(
            signed_distance(&divided[2], [100.0, 250.0]) > 0.0,
            "the gutter is open"
        );
        assert!(divide(&panels, [-50.0, -50.0], [-40.0, -40.0], 10.0).is_none());
        // Clear inside, inked edges, paper in the gutters.
        let pixels = render_frames(&divided, 200, 300, 3.0, [255, 255, 255]);
        assert_eq!(alpha(&pixels, 200, 50, 60), 0, "inside a panel");
        assert_eq!(
            &pixels[((60 * 200 + 11) * 4) as usize..][..4],
            &[0, 0, 0, 255],
            "the border"
        );
        assert_eq!(
            &pixels[((60 * 200 + 100) * 4) as usize..][..4],
            &[255, 255, 255, 255],
            "a gutter"
        );
        assert_eq!(decode_panels(&encode_panels(&divided)).len(), 4);
    }

    #[test]
    fn balloons_merge_into_one_outlined_shape() {
        let shapes = vec![
            Shape::Ellipse([20.0, 20.0, 120.0, 80.0]),
            tail([70.0, 70.0], [100.0, 130.0], 20.0),
        ];
        let pixels = render_balloons(&shapes, 160, 160, 3.0);
        let pixel = |x: u32, y: u32| &pixels[((y * 160 + x) * 4) as usize..][..4];
        assert_eq!(pixel(70, 50), &[255, 255, 255, 255], "white inside");
        assert_eq!(pixel(70, 18)[0], 0, "a black outline just outside");
        assert_eq!(
            pixel(70, 81),
            &[255, 255, 255, 255],
            "no line where the tail joins"
        );
        assert_eq!(pixel(5, 5)[3], 0, "clear outside");
        assert_eq!(decode_shapes(&encode_shapes(&shapes)).len(), 2);
    }

    #[test]
    fn focus_and_speed_lines_and_tone_paint() {
        let (width, height) = (120, 90);
        let mut pixels = vec![0; (width * height * 4) as usize];
        focus_lines(
            &mut pixels,
            width,
            height,
            [60.0, 45.0],
            40,
            0.5,
            4.0,
            0.3,
            7,
            [0, 0, 0],
        );
        assert_eq!(alpha(&pixels, width, 60, 45), 0, "the middle stays clear");
        let inked = (0..width)
            .filter(|&x| alpha(&pixels, width, x, 2) > 128)
            .count();
        assert!(inked > 5, "lines reach the edges: {inked}");
        let mut lines = vec![0; (width * height * 4) as usize];
        speed_lines(&mut lines, width, height, 30, 0.0, 3.0, 0.2, 3, [0, 0, 0]);
        assert!(
            lines
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|pixel| pixel[3] > 128)
                .count()
                > 100
        );
        let mut toned = vec![0; (width * height * 4) as usize];
        tone(&mut toned, width, height, 0.3, 8.0, 45.0, [0, 0, 0]);
        let covered = toned
            .as_chunks::<4>()
            .0
            .iter()
            .map(|pixel| f32::from(pixel[3]) / 255.0)
            .sum::<f32>()
            / (width * height) as f32;
        assert!((covered - 0.3).abs() < 0.06, "about 30% covered: {covered}");
    }

    #[test]
    fn every_balloon_shape_fills_white_outlines_and_keeps_in_text() {
        let (w, h) = (900_u32, 600_u32);
        let rect = |x: f32, y: f32| [x, y, x + 240.0, y + 150.0];
        let mut shapes = vec![
            Shape::Ellipse(rect(20.0, 20.0)),
            Shape::Rounded(rect(320.0, 20.0)),
            Shape::Cloud(rect(620.0, 20.0)),
            Shape::Flash(rect(20.0, 250.0)),
            Shape::Drawn(vec![
                [340.0, 260.0],
                [560.0, 250.0],
                [450.0, 330.0],
                [540.0, 380.0],
                [360.0, 400.0],
            ]),
        ];
        let thought = bubbles(rect(620.0, 20.0), [760.0, 300.0]);
        assert_eq!(thought.len(), 3, "three bubbles");
        shapes.extend(thought);
        let pixels = render_balloons(&shapes, w, h, 3.0);
        let at = |x: u32, y: u32| {
            let index = ((y * w + x) * 4) as usize;
            [pixels[index], pixels[index + 3]]
        };
        for shape in &shapes[..4] {
            let [x0, y0, x1, y1] = shape.balloon().unwrap();
            let middle = at(((x0 + x1) / 2.0) as u32, ((y0 + y1) / 2.0) as u32);
            assert_eq!(middle, [255, 255], "white inside {shape:?}");
        }
        // The rounded balloon's corner is cut off; the box's middle edge is
        // outlined.
        assert_eq!(at(322, 22)[1], 0, "a round corner");
        assert_eq!(at(440, 18), [0, 255], "an outline just outside");
        // A flash balloon's spikes leave gaps; a drawn balloon may bend in.
        assert!(shapes[3].distance([22.0, 252.0]) > 0.0);
        assert!(
            shapes[4].distance([520.0, 320.0]) > 0.0,
            "the notch is outside"
        );
        assert!(shapes[4].distance([400.0, 350.0]) < 0.0);
        // Every shape comes back from its text (to the whole pixel).
        let kept = decode_shapes(&encode_shapes(&shapes));
        assert_eq!(kept.len(), shapes.len());
        assert_eq!(kept[..5], shapes[..5]);
        assert_eq!(decode_shapes(&encode_shapes(&kept)), kept);
        // Saturated lines leave the ellipse clear and ink the corners.
        let mut lines = vec![0; (w * h * 4) as usize];
        saturated_lines(
            &mut lines,
            w,
            h,
            [300.0, 200.0, 600.0, 400.0],
            120,
            4.0,
            7,
            [0, 0, 0],
        );
        let alpha = |x: u32, y: u32| lines[((y * w + x) * 4 + 3) as usize];
        assert_eq!(alpha(450, 300), 0, "a clear middle");
        let inked = (0..w)
            .filter(|x| alpha(*x, 2) > 128 || alpha(*x, h - 3) > 128)
            .count();
        assert!(inked > 60, "lines reach the edges: {inked}");
    }

    #[test]
    fn effect_lines_keep_their_settings_and_curves_pass_their_corners() {
        let lines = EffectLines {
            speed: false,
            a: [10.5, 20.0],
            b: [300.0, 200.25],
            count: 77,
            line: 3.5,
            seed: 12_345,
            rgb: [10, 20, 30],
            style: EffectStyle {
                count: 77,
                ..EffectStyle::default()
            },
        };
        assert_eq!(EffectLines::decode(&lines.encode()), Some(lines));
        let speed = EffectLines {
            speed: true,
            style: EffectStyle {
                count: 77,
                ..EffectStyle::speed()
            },
            ..lines
        };
        assert_eq!(EffectLines::decode(&speed.encode()), Some(speed));
        assert_eq!(EffectLines::decode("s;1,2;3"), None);
        let drawn = lines.draw(320, 240);
        assert!(drawn.as_chunks::<4>().0.iter().any(|pixel| pixel[3] > 200));
        let corners = [[0.0, 0.0], [100.0, 0.0], [100.0, 80.0], [0.0, 80.0]];
        let curve = smooth_closed(&corners, 10);
        assert_eq!(curve.len(), 40);
        for (index, corner) in corners.iter().enumerate() {
            assert_eq!(curve[index * 10], *corner, "through every corner");
        }
    }
}
