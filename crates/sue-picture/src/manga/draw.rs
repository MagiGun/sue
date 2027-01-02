//! Draws frame borders, the masks of frame folders and balloons, a part
//! at a time. What lies off every edge is one value, known without going
//! through its pixels, so a part of a huge page costs what is in it.

use sue_core::{Depth, Entity, Value};

use super::style::Style;
use super::{FILL_COLOR, LINE_COLOR, Panel, Shape, ellipse_distance, outside, puffs, spikes};
use crate::color::{hex, parse_hex};

/// The pixels `[x0, y0, x1, y1]`.
type Rect = [u32; 4];

/// What a layer drawn from shapes shows, in the layer's own pixels.
pub(crate) trait Drawing: Sync {
    /// The one pixel all of `rect` is, where that is known without going
    /// through it.
    fn even<S: Depth>(&self, rect: Rect) -> Option<Vec<S>>;

    /// The samples of each pixel of `rect`, straight and row by row.
    fn each<S: Depth>(&self, rect: Rect) -> Vec<S>;
}

/// The RGBA8 pixels of `drawing` on a page of `size`.
pub(crate) fn whole(drawing: &impl Drawing, [width, height]: [u32; 2]) -> Vec<u8> {
    drawing.each([0, 0, width, height])
}

// ----- Distances -----------------------------------------------------------------

/// The edges of `points`, closed.
fn edges(points: &[[f32; 2]]) -> impl Iterator<Item = ([f32; 2], [f32; 2])> {
    let ends = points.iter().cycle().skip(1);
    points.iter().copied().zip(ends.copied())
}

/// Whether no edge of `points` comes within `reach` of the pixels `rect`.
fn off_edges(points: &[[f32; 2]], rect: Rect, reach: f32) -> bool {
    let [x0, y0, x1, y1] = rect.map(|value| value as f32);
    let middle = [(x0 + x1) / 2.0, (y0 + y1) / 2.0];
    let round = (x1 - x0).hypot(y1 - y0) / 2.0 + reach;
    edges(points).all(|(a, b)| {
        let beside = a[0].max(b[0]) < x0 - reach
            || a[0].min(b[0]) > x1 + reach
            || a[1].max(b[1]) < y0 - reach
            || a[1].min(b[1]) > y1 + reach;
        beside || {
            let (ex, ey) = (b[0] - a[0], b[1] - a[1]);
            let (wx, wy) = (middle[0] - a[0], middle[1] - a[1]);
            let t = ((wx * ex + wy * ey) / (ex * ex + ey * ey).max(1e-12)).clamp(0.0, 1.0);
            (wx - ex * t).hypot(wy - ey * t) > round
        }
    })
}

/// For each pixel of `rect`, how far it is outside the panel it is deepest
/// in (negative inside), and which panel that is. Farther than `reach`
/// from every edge the distance is only known to be that much.
///
/// Each outline is gone along once a row: testing every sample of a curve
/// at every pixel would take long on a large page. Within `reach` of an
/// edge the distances are those of [`outside`], past it the even-odd rule
/// alone tells the sides apart.
pub(super) fn distances(panels: &[Panel], rect: Rect, reach: f32) -> Vec<(f32, usize)> {
    let [x0, y0, x1, y1] = rect.map(|value| value as usize);
    let width = x1 - x0;
    let mut out = vec![(reach, 0); width * (y1 - y0)];
    let mut nearest = vec![reach; width];
    let mut crossings = Vec::new();
    let held = |value: f32| (value as usize).clamp(x0, x1);
    for (number, panel) in panels.iter().enumerate() {
        if panel.len() < 3 {
            continue;
        }
        // An edge left of the part, or above or below it, tells nothing.
        let near: Vec<_> = edges(panel)
            .filter(|(a, b)| {
                a[0].max(b[0]) >= x0 as f32 - reach
                    && a[1].max(b[1]) >= y0 as f32 - reach
                    && a[1].min(b[1]) <= y1 as f32 + reach
            })
            .collect();
        for y in y0..y1 {
            let cy = y as f32 + 0.5;
            nearest.fill(reach);
            crossings.clear();
            for (a, b) in &near {
                if cy < a[1].min(b[1]) - reach || cy > a[1].max(b[1]) + reach {
                    continue;
                }
                let (ex, ey) = (b[0] - a[0], b[1] - a[1]);
                let wy = cy - a[1];
                if (a[1] > cy) != (b[1] > cy) {
                    crossings.push(a[0] + ex * wy / ey);
                }
                // Of a long slanted edge, only what is near this row.
                let [left, right] = if ey == 0.0 {
                    [a[0], b[0]]
                } else {
                    [wy - reach, wy + reach].map(|v| a[0] + ex * (v / ey).clamp(0.0, 1.0))
                };
                let first = held(left.min(right) - reach);
                let last = held(left.max(right) + reach + 1.0);
                let length_sq = (ex * ex + ey * ey).max(1e-12);
                for (x, d) in (first..last).zip(&mut nearest[first - x0..]) {
                    let wx = x as f32 + 0.5 - a[0];
                    let t = ((wx * ex + wy * ey) / length_sq).clamp(0.0, 1.0);
                    *d = d.min((wx - ex * t).hypot(wy - ey * t));
                }
            }
            // The edges right of a pixel, as `polygon_distance` counts.
            crossings.sort_unstable_by(|a, b| b.total_cmp(a));
            let row = (y - y0) * width;
            for (x, (to, d)) in (x0..x1).zip(out[row..row + width].iter_mut().zip(&nearest)) {
                while crossings.last().is_some_and(|at| *at <= x as f32 + 0.5) {
                    crossings.pop();
                }
                let d = if crossings.len() % 2 == 1 { -d } else { *d };
                if d < to.0 {
                    *to = (d, number);
                }
            }
        }
    }
    out
}

// ----- Frame borders -------------------------------------------------------------

/// How much of a pixel `inside` pixels inside an edge is covered, with the
/// edge softened over `edge` pixels.
fn coverage(inside: f32, edge: f32) -> f32 {
    if edge == 0.0 {
        if inside >= 0.0 { 1.0 } else { 0.0 }
    } else {
        (inside / edge + 0.5).clamp(0.0, 1.0)
    }
}

/// The lines of a frame border layer: clear inside each panel, and its
/// line along the inner side of its edge.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Frames<'a> {
    pub panels: &'a [Panel],
    /// The line of each panel.
    pub styles: &'a [Style],
    /// The color of everything outside the panels; `None` in a frame
    /// folder, whose mask ([`Cover`]) hides that.
    pub paper: Option<[u8; 3]>,
}

impl Frames<'_> {
    /// From how far on an edge changes nothing.
    pub(crate) fn reach(&self) -> f32 {
        let reach = |style: &Style| style.width + style.edge.max(2.0);
        self.styles.iter().map(reach).fold(2.0, f32::max)
    }

    fn style(&self, panel: usize) -> Style {
        self.styles.get(panel).copied().unwrap_or(Style {
            width: 0.0,
            color: [0; 3],
            edge: 1.0,
        })
    }

    /// Far from every edge: how far outside all of `rect` is, and which
    /// panel's line counts there.
    fn far(&self, rect: Rect) -> Option<(f32, Style)> {
        let reach = self.reach();
        if !(self.panels.iter()).all(|panel| off_edges(panel, rect, reach)) {
            return None;
        }
        let at = [rect[0], rect[1]].map(|value| value as f32 + 0.5);
        let inside = (self.panels.iter()).position(|panel| outside(panel, at) < 0.0);
        let d = if inside.is_some() { -reach } else { reach };
        Some((d, self.style(inside.unwrap_or(0))))
    }

    /// `pixel` of each pixel of `rect`, told how far it is outside the
    /// panel it is deepest in, and that one's line.
    fn measured<S, const N: usize>(
        &self,
        rect: Rect,
        pixel: impl Fn(f32, Style) -> [S; N],
    ) -> Vec<S> {
        let at = distances(self.panels, rect, self.reach());
        (at.iter())
            .flat_map(|(d, panel)| pixel(*d, self.style(*panel)))
            .collect()
    }

    /// The pixel `d` outside a panel with this line.
    fn pixel<S: Depth>(&self, d: f32, Style { width, color, edge }: Style) -> [S; 4] {
        let Some(paper) = self.paper else {
            // The mask smooths the outer side of the line.
            let shown = coverage(-d, edge) * 255.0 >= 0.5;
            let alpha = if shown && width > 0.0 {
                S::round(coverage(d + width, edge) * 255.0)
            } else {
                S::ZERO
            };
            if alpha == S::ZERO {
                return [S::ZERO; 4];
            }
            let [r, g, b] = color.map(S::of_byte);
            return [r, g, b, alpha];
        };
        let half = width / 2.0;
        let ink = if width > 0.0 {
            coverage(half - (d + half).abs(), edge)
        } else {
            0.0
        };
        let gutter = coverage(d, edge) * (1.0 - ink);
        let alpha = ink + gutter;
        if alpha == 0.0 {
            return [S::ZERO; 4];
        }
        let [r, g, b] = [0, 1, 2].map(|channel| {
            let line = f32::from(color[channel]) * (ink / alpha);
            S::round(line + f32::from(paper[channel]) * (gutter / alpha))
        });
        [r, g, b, S::round(alpha * 255.0)]
    }
}

impl Drawing for Frames<'_> {
    fn even<S: Depth>(&self, rect: Rect) -> Option<Vec<S>> {
        let (d, style) = self.far(rect)?;
        Some(self.pixel(d, style).to_vec())
    }

    fn each<S: Depth>(&self, rect: Rect) -> Vec<S> {
        self.measured(rect, |d, style| self.pixel(d, style))
    }
}

/// The mask of a frame folder: what the panels of its [`Frames`] cover.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Cover<'a>(pub Frames<'a>);

fn cover<S: Depth>(d: f32, style: Style) -> [S; 1] {
    [S::round(coverage(-d, style.edge) * 255.0)]
}

impl Drawing for Cover<'_> {
    fn even<S: Depth>(&self, rect: Rect) -> Option<Vec<S>> {
        let (d, style) = self.0.far(rect)?;
        Some(cover(d, style).to_vec())
    }

    fn each<S: Depth>(&self, rect: Rect) -> Vec<S> {
        self.0.measured(rect, cover)
    }
}

// ----- Balloons ------------------------------------------------------------------

/// The colors a balloon layer draws its balloons in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BalloonStyle {
    /// The line round them.
    pub line: [u8; 3],
    /// What is in them.
    pub fill: [u8; 3],
}

impl BalloonStyle {
    /// Black lines on white.
    pub const PLAIN: Self = Self {
        line: [0; 3],
        fill: [255; 3],
    };

    /// The colors of balloon layer `layer`: [`Self::PLAIN`] where it names
    /// none, as balloons were before they had colors.
    #[must_use]
    pub fn of(layer: &Entity) -> Self {
        let color = |key: &str| (layer.property(key).and_then(Value::as_str)).and_then(parse_hex);
        Self {
            line: color(LINE_COLOR).unwrap_or(Self::PLAIN.line),
            fill: color(FILL_COLOR).unwrap_or(Self::PLAIN.fill),
        }
    }

    /// What a balloon layer of these colors keeps of them.
    #[must_use]
    pub fn properties(self) -> [(&'static str, Value); 2] {
        [
            (LINE_COLOR, Value::from(hex(self.line))),
            (FILL_COLOR, Value::from(hex(self.fill))),
        ]
    }
}

/// The balloons of a layer: filled as one, with one line round them all.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Balloons<'a> {
    pub shapes: &'a [Shape],
    /// How wide the line is, in pixels.
    pub line: f32,
    pub style: BalloonStyle,
}

/// A shape made ready to be measured at many pixels.
enum Solid {
    /// Measured pixel by pixel.
    Each(Box<dyn Fn([f32; 2]) -> f32>),
    /// A closed outline.
    Outline(Panel),
}

impl Balloons<'_> {
    /// From how far on a shape changes nothing.
    pub(crate) fn reach(&self) -> f32 {
        self.line + 2.0
    }

    /// The shapes that can reach `rect`, each with the pixels of it that it
    /// can.
    fn near(&self, [x0, y0, x1, y1]: Rect) -> Vec<(&Shape, Rect)> {
        let reach = self.reach();
        let inside = |value: f32, [low, high]: [u32; 2]| (value.max(0.0) as u32).clamp(low, high);
        (self.shapes.iter())
            .map(|shape| {
                let [left, top, right, bottom] = shape.bounds();
                let area = [
                    inside(left - reach, [x0, x1]),
                    inside(top - reach, [y0, y1]),
                    inside(right + reach + 1.0, [x0, x1]),
                    inside(bottom + reach + 1.0, [y0, y1]),
                ];
                (shape, area)
            })
            .filter(|(_, area)| area[0] < area[2] && area[1] < area[3])
            .collect()
    }

    /// A pixel the balloons fill and, with their line, cover this much of.
    fn pixel<S: Depth>(&self, fill: f32, cover: f32) -> [S; 4] {
        let alpha = cover.max(fill);
        if alpha <= 0.0 {
            return [S::ZERO; 4];
        }
        let white = S::round(255.0 * fill / alpha).unit();
        let [r, g, b] = [0, 1, 2].map(|channel| {
            let [from, to] = [self.style.line, self.style.fill].map(|rgb| f32::from(rgb[channel]));
            S::round(from + (to - from) * white)
        });
        [r, g, b, S::round(alpha * 255.0)]
    }

    fn solid(shape: &Shape) -> Solid {
        match shape {
            Shape::Flash(rect) => Solid::Outline(spikes(*rect)),
            Shape::Drawn(points) => Solid::Outline(points.clone()),
            Shape::Cloud(rect) => {
                let (body, puffs) = (cloud_body(*rect), puffs(*rect));
                Solid::Each(Box::new(move |p| cloud_distance(body, &puffs, p)))
            }
            shape => {
                let shape = shape.clone();
                Solid::Each(Box::new(move |p| shape.distance(p)))
            }
        }
    }

    /// Whether `shape` holds all of the pixels `rect`.
    fn holds(shape: &Shape, rect: Rect) -> bool {
        let [x0, y0, x1, y1] = rect.map(|value| value as f32);
        let corners = [[x0, y0], [x1, y0], [x1, y1], [x0, y1]];
        let all = |far: &dyn Fn([f32; 2]) -> f32| corners.iter().all(|p| far(*p) < -1.0);
        match shape {
            // What holds the corners of a box holds the box, when it
            // bends nowhere inwards.
            Shape::Ellipse(_) | Shape::Rounded(_) | Shape::Tail(_) => all(&|p| shape.distance(p)),
            Shape::Cloud(area) => all(&|p| ellipse_distance(cloud_body(*area), p)),
            Shape::Flash(area) => holds_all(&spikes(*area), rect),
            Shape::Drawn(points) => holds_all(points, rect),
        }
    }
}

fn holds_all(points: &[[f32; 2]], rect: Rect) -> bool {
    let at = [rect[0], rect[1]].map(|value| value as f32 + 0.5);
    off_edges(points, rect, 1.0) && outside(points, at) < 0.0
}

/// The ellipse the puffs of the cloud balloon in `rect` lie round.
pub(super) fn cloud_body(rect @ [x0, y0, x1, y1]: [f32; 4]) -> [f32; 4] {
    let r = puffs(rect).first().map_or(0.0, |puff| puff[2]);
    [x0 + r, y0 + r, x1 - r, y1 - r]
}

/// How far `p` is outside a cloud balloon of this body and these puffs.
pub(super) fn cloud_distance(body: [f32; 4], puffs: &[[f32; 3]], p: [f32; 2]) -> f32 {
    puffs
        .iter()
        .map(|[x, y, r]| (p[0] - x).hypot(p[1] - y) - r)
        .fold(ellipse_distance(body, p), f32::min)
}

impl Drawing for Balloons<'_> {
    fn even<S: Depth>(&self, rect: Rect) -> Option<Vec<S>> {
        let near = self.near(rect);
        if near.is_empty() {
            return Some(vec![S::ZERO; 4]);
        }
        let held = near.iter().any(|(shape, _)| Self::holds(shape, rect));
        held.then(|| self.pixel(1.0, 1.0).to_vec())
    }

    fn each<S: Depth>(&self, rect: Rect) -> Vec<S> {
        let [x0, y0, x1, y1] = rect;
        let width = (x1 - x0) as usize;
        let mut cover = vec![[0.0_f32; 2]; width * (y1 - y0) as usize];
        for (shape, area) in self.near(rect) {
            let add = |to: &mut [f32; 2], d: f32| {
                to[0] = to[0].max((0.5 - d).clamp(0.0, 1.0));
                to[1] = to[1].max((0.5 - (d - self.line)).clamp(0.0, 1.0));
            };
            let row = |y: u32| {
                let start = (y - y0) as usize * width;
                start + (area[0] - x0) as usize..start + (area[2] - x0) as usize
            };
            match Self::solid(shape) {
                Solid::Each(distance) => {
                    for y in area[1]..area[3] {
                        for (x, to) in (area[0]..).zip(&mut cover[row(y)]) {
                            add(to, distance([x as f32 + 0.5, y as f32 + 0.5]));
                        }
                    }
                }
                Solid::Outline(points) => {
                    let far = distances(&[points], area, self.reach());
                    let across = (area[2] - area[0]) as usize;
                    for (y, far) in (area[1]..).zip(far.chunks(across)) {
                        for ((d, _), to) in far.iter().zip(&mut cover[row(y)]) {
                            add(to, *d);
                        }
                    }
                }
            }
        }
        (cover.iter())
            .flat_map(|[fill, edge]| self.pixel(*fill, *edge))
            .collect()
    }
}

#[cfg(test)]
mod tests;
