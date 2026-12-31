//! A tip picture laid along a path.

use std::cell::RefCell;
use std::ops::Range;

use super::image::floor;
use super::{Disc, PixelRect, Shape, TipImage, segment_span};

/// A point of a ribbon's path: its disc, and its arc length from the
/// stroke's start in pixels, which places the picture along the line.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RibbonPoint {
    /// Where the path is, how wide the ribbon is (its radius) and how
    /// strong.
    pub disc: Disc,
    /// The arc length from the stroke's start, in pixels.
    pub arc: f32,
}

/// A tip picture laid along a piece of a path and bent with it: across
/// the line it spans the ribbon's width (its top on the left of the way
/// the line goes), along the line it repeats every `tile` pixels of arc
/// length. Each pixel reads the picture at the nearest point of the path
/// (outside a bend, at the corner itself, so the outer side of a bend is
/// filled rather than torn open). The path ends square at both ends,
/// antialiased over a pixel.
///
/// A long path is drawn in pieces (the committed points of one update,
/// then the tail), so what is final is laid only once. So that the
/// pieces meet without a seam, a piece may carry context segments before
/// and after the ones it paints ([`Self::painting`]): they take part in
/// finding the nearest point but lay nothing. With context of at least twice the ribbon's width plus
/// two pixels of arc each side, every pixel gets the value the whole path
/// gives it, unless the path comes back within that distance of itself.
#[derive(Clone, Debug)]
pub struct Ribbon<'a> {
    points: &'a [RibbonPoint],
    image: &'a TipImage,
    tile: f32,
    paint: Range<usize>,
    /// The path's segments, four by four.
    fours: Vec<Four>,
    /// Boxes around every `held` segments, whole fours of them; none for
    /// a short path.
    blocks: Vec<Block>,
    held: usize,
    /// The boxes chosen for the cells looked at last.
    cells: RefCell<Cells>,
    /// How far from the painted segments there can be paint.
    reach: f32,
}

/// How long the piece of the path in a box is, in pixels.
const PIECE: f32 = 12.0;
/// The size of a cell of pixels that share a choice of boxes, as powers
/// of two.
const CELL: [i32; 2] = [3, 3];
/// How many cells of one row are remembered.
const CELLS: usize = 128;

/// Four segments that follow each other, side by side, so that a
/// processor works out a pixel's distance to all of them at once.
#[derive(Clone, Copy, Debug)]
struct Four {
    /// Where each starts.
    x: [f32; 4],
    y: [f32; 4],
    /// Where each goes.
    dx: [f32; 4],
    dy: [f32; 4],
    /// The square of its length; not a number for one without any, whose
    /// distance is then none either and never the smallest.
    square: [f32; 4],
}

impl Four {
    /// The segments of `points` from `from` on.
    fn at(points: &[RibbonPoint], from: usize) -> Self {
        let mut four = Self {
            x: [0.0; 4],
            y: [0.0; 4],
            dx: [0.0; 4],
            dy: [0.0; 4],
            square: [f32::NAN; 4],
        };
        for (k, w) in points[from..].windows(2).take(4).enumerate() {
            let (a, b) = (w[0].disc.at, w[1].disc.at);
            let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
            let square = dx * dx + dy * dy;
            (four.x[k], four.y[k]) = (a[0], a[1]);
            (four.dx[k], four.dy[k]) = (dx, dy);
            if square >= NO_LENGTH {
                four.square[k] = square;
            }
        }
        four
    }

    /// Where along each segment `p` lies, and how far from it: the same
    /// sums as for one segment ([`Ribbon::look_at_all`]).
    fn distances(&self, p: [f32; 2]) -> ([f32; 4], [f32; 4]) {
        let (mut along, mut distance) = ([0.0; 4], [0.0; 4]);
        for k in 0..4 {
            let (x, y) = (p[0] - self.x[k], p[1] - self.y[k]);
            let (dx, dy) = (self.dx[k], self.dy[k]);
            let t = (x * dx + y * dy) / self.square[k];
            let held = t.clamp(0.0, 1.0);
            let (ex, ey) = (x - dx * held, y - dy * held);
            along[k] = t;
            distance[k] = (ex * ex + ey * ey).sqrt();
        }
        (along, distance)
    }
}

/// The square of a length too short to have a direction.
const NO_LENGTH: f32 = 1.0e-12;

/// The box around a few segments that follow each other.
#[derive(Clone, Copy, Debug)]
struct Block {
    first: [f32; 2],
    min: [f32; 2],
    max: [f32; 2],
}

impl Block {
    /// The square of the distance from the box to a box around `at` that
    /// reaches `half` to every side: no segment is nearer to a place in it.
    fn away(&self, at: [f32; 2], half: [f32; 2]) -> f32 {
        let [x, y] = std::array::from_fn(|k| {
            (self.min[k] - at[k] - half[k])
                .max(at[k] - half[k] - self.max[k])
                .max(0.0)
        });
        x * x + y * y
    }

    /// The square of the distance from the first point to `at`: the path
    /// is at least as near as that.
    fn within(&self, at: [f32; 2]) -> f32 {
        let (x, y) = (at[0] - self.first[0], at[1] - self.first[1]);
        x * x + y * y
    }
}

/// Boxes around every so many segments of `points`, and how many; none
/// when there are too few to gain by, or a point is broken: then a pixel
/// looks at every segment.
fn blocks(points: &[RibbonPoint]) -> (Vec<Block>, usize) {
    let broken = |p: &RibbonPoint| !p.disc.at.iter().all(|v| v.is_finite());
    if points.len() < 10 || points.iter().any(broken) {
        return (Vec::new(), 1);
    }
    let step = (points[points.len() - 1].arc - points[0].arc) / (points.len() - 1) as f32;
    let held = ((PIECE / step / 4.0).round() as usize).clamp(1, 4) * 4;
    let blocks = (0..points.len() - 1)
        .step_by(held)
        .map(|start| {
            let points = &points[start..=(start + held).min(points.len() - 1)];
            let first = points[0].disc.at;
            let mut block = Block {
                first,
                min: first,
                max: first,
            };
            for p in points {
                for (k, &at) in p.disc.at.iter().enumerate() {
                    block.min[k] = block.min[k].min(at);
                    block.max[k] = block.max[k].max(at);
                }
            }
            block
        })
        .collect();
    (blocks, held)
}

/// The square of a distance a little longer than `distance`: room for
/// what rounding does near `at`.
fn roomy(distance: f32, at: [f32; 2]) -> f32 {
    let far = distance * 1.0001 + 0.02 + (at[0].abs() + at[1].abs()) * 4.0e-6;
    far * far
}

/// For the cells of one row, the boxes that can hold the nearest segment
/// of a pixel in them. Pixels come row by row, so each choice serves as
/// many rows as a cell is high.
#[derive(Clone, Debug)]
struct Cells {
    row: i32,
    columns: [Column; CELLS],
    near: Vec<u32>,
    /// The cell looked at last, and a segment that is about nearest.
    last: i32,
    hint: usize,
}

/// One cell of the row.
#[derive(Clone, Copy, Debug)]
struct Column {
    at: i32,
    /// Where its boxes are in `near`.
    from: u32,
    to: u32,
    /// The first segment of the box that starts nearest to it.
    hint: u32,
}

impl Column {
    const NONE: Self = Self {
        at: i32::MIN,
        from: 0,
        to: 0,
        hint: 0,
    };
}

impl Default for Cells {
    fn default() -> Self {
        Self {
            row: i32::MIN,
            columns: [Column::NONE; CELLS],
            near: Vec::new(),
            last: i32::MIN,
            hint: 0,
        }
    }
}

impl<'a> Ribbon<'a> {
    /// The picture `image` laid along `points`, once every `tile` pixels
    /// (at least one pixel).
    #[must_use]
    pub fn new(points: &'a [RibbonPoint], image: &'a TipImage, tile: f32) -> Self {
        let tile = if tile.is_finite() { tile.max(1.0) } else { 1.0 };
        let (blocks, held) = blocks(points);
        let fours = (0..blocks.len() * held / 4).map(|k| k * 4);
        let fours = fours.filter(|&from| from + 1 < points.len());
        let fours = fours.map(|from| Four::at(points, from)).collect();
        let ribbon = Self {
            points,
            image,
            tile,
            paint: 0..points.len().saturating_sub(1),
            fours,
            blocks,
            held,
            cells: RefCell::default(),
            reach: 0.0,
        };
        let all = ribbon.paint.clone();
        ribbon.painting(all)
    }

    /// Paints only segments `segments` (segment `i` runs from point `i`
    /// to point `i + 1`); the others are context.
    #[must_use]
    pub fn painting(mut self, segments: Range<usize>) -> Self {
        let count = self.points.len().saturating_sub(1);
        self.paint = segments.start.min(count)..segments.end.min(count);
        self.cells = RefCell::default();
        let widest = self.painted().iter().map(|p| p.disc.radius);
        let widest = widest.fold(0.0, f32::max);
        self.reach = widest + self.fringe(widest) + 1.0;
        self
    }

    /// The points of the painted segments.
    fn painted(&self) -> &[RibbonPoint] {
        if self.paint.is_empty() {
            &[]
        } else {
            &self.points[self.paint.start..=self.paint.end]
        }
    }

    /// How far past its radius a ribbon of `radius` can still lay paint:
    /// half a texel of the picture across the line (where bilinear
    /// reading fades the picture's edge out), and at least a pixel.
    fn fringe(&self, radius: f32) -> f32 {
        (radius / self.image.height() as f32).max(1.0)
    }
}

/// The nearest point of a ribbon's path to a pixel.
struct Nearest {
    distance: f32,
    segment: usize,
    /// Where along the segment, 0 to 1, before holding to it.
    t: f32,
    /// The segment's length.
    length: f32,
}

/// The span over two spans.
fn join(a: (f32, f32), b: (f32, f32)) -> (f32, f32) {
    (a.0.min(b.0), a.1.max(b.1))
}

impl Shape for Ribbon<'_> {
    fn bounds(&self) -> PixelRect {
        let reach = self.reach;
        let mut min = [f32::INFINITY; 2];
        let mut max = [f32::NEG_INFINITY; 2];
        let painted = self.painted();
        for p in painted {
            for axis in 0..2 {
                min[axis] = min[axis].min(p.disc.at[axis] - reach);
                max[axis] = max[axis].max(p.disc.at[axis] + reach);
            }
        }
        // `min` and `max` pass over a coordinate that is not a number, so
        // a broken point is caught here.
        if painted.len() < 2
            || !painted
                .iter()
                .all(|p| p.disc.at.iter().all(|v| v.is_finite()))
        {
            return PixelRect::EMPTY;
        }
        PixelRect::around(min, max)
    }

    fn span(&self, y: f32) -> Option<(f32, f32)> {
        let piece = |segments: Range<usize>| {
            self.points[segments.start..=segments.end]
                .windows(2)
                .filter_map(|w| segment_span(w[0].disc.at, w[1].disc.at, self.reach, y))
                .reduce(join)
        };
        if self.paint.is_empty() {
            return None;
        }
        if self.blocks.is_empty() {
            return piece(self.paint.clone());
        }
        (0..)
            .step_by(self.held)
            .zip(&self.blocks)
            // The row passes by every segment of the others.
            .filter(|(_, block)| {
                y >= block.min[1] - self.reach - 1.0 && y <= block.max[1] + self.reach + 1.0
            })
            .filter_map(|(from, _)| {
                let start = self.paint.start.max(from);
                let end = self.paint.end.min(from + self.held);
                (start < end).then(|| piece(start..end))?
            })
            .reduce(join)
    }

    fn coverage(&self, p: [f32; 2]) -> f32 {
        self.sample_at(p, false).map_or(0.0, |sample| sample.alpha)
    }
}

/// The nearest part of the strip and its sample. Paint can interpolate
/// pen values here without a second search through the path.
pub(crate) struct RibbonSample {
    pub alpha: f32,
    pub rgb: Option<[f32; 3]>,
    pub segment: usize,
    pub t: f32,
}

impl Ribbon<'_> {
    /// The first of the segments nearest to `p`, or none when that is not
    /// a painted one, or too far away to lay paint at `p`. The boxes leave out only segments that are surely
    /// farther, so the answer is to the last bit the one that a look at
    /// every segment gives.
    fn nearest(&self, p: [f32; 2]) -> Option<Nearest> {
        if self.blocks.is_empty() {
            let near = self.look_at_all(p);
            return near.filter(|near| self.paint.contains(&near.segment));
        }
        let cells = &mut *self.cells.borrow_mut();
        let at: [i32; 2] = std::array::from_fn(|k| (floor(p[k]) as i32) >> CELL[k]);
        if cells.row != at[1] {
            cells.row = at[1];
            cells.last = i32::MIN;
            cells.columns = [Column::NONE; CELLS];
            cells.near.clear();
        }
        let column = &mut cells.columns[at[0].rem_euclid(CELLS as i32) as usize];
        if column.at != at[0] {
            *column = self.choose(at, &mut cells.near);
        }
        if column.from == column.to {
            return None;
        }
        if cells.last != at[0] {
            cells.last = at[0];
            cells.hint = column.hint as usize;
        }
        // The nearest is no farther than the one a pixel before.
        let (_, distances) = self.fours[cells.hint / 4].distances(p);
        let limit = roomy(distances.into_iter().fold(f32::INFINITY, f32::min), p);
        let near = &cells.near[column.from as usize..column.to as usize];
        let holds = |k: &u32| self.blocks[*k as usize].away(p, [0.0; 2]) <= limit;
        let painted = |k: &u32| {
            let from = *k as usize * self.held;
            from < self.paint.end && from + self.held > self.paint.start
        };
        if !near.iter().any(|k| painted(k) && holds(k)) {
            return None;
        }
        let mut best = (f32::INFINITY, 0, 0.0);
        for k in near.iter().filter(|k| holds(k)) {
            let from = *k as usize * self.held;
            let fours = self.fours[from / 4..].iter().take(self.held / 4);
            for (from, four) in (from..).step_by(4).zip(fours) {
                let (along, distances) = four.distances(p);
                for k in 0..4 {
                    if distances[k] < best.0 {
                        best = (distances[k], from + k, along[k]);
                    }
                }
            }
        }
        let (distance, segment, t) = best;
        cells.hint = segment;
        self.paint.contains(&segment).then(|| Nearest {
            distance,
            segment,
            t,
            length: self.fours[segment / 4].square[segment % 4].sqrt(),
        })
    }

    /// Adds to `near` the boxes that can hold the nearest segment of a
    /// pixel in cell `at`; none when no such segment is painted, or all
    /// that are lie too far away to lay paint in it.
    fn choose(&self, at: [i32; 2], near: &mut Vec<u32>) -> Column {
        let half = CELL.map(|side| (1 << side) as f32 / 2.0);
        let center = std::array::from_fn(|k| (at[k] << CELL[k]) as f32 + half[k]);
        let mut first = (f32::INFINITY, 0);
        for (k, block) in (0_u32..).zip(&self.blocks) {
            let square = block.within(center);
            if square < first.0 {
                first = (square, k);
            }
        }
        let limit = roomy(
            first.0.sqrt() + (half[0] * half[0] + half[1] * half[1]).sqrt(),
            center,
        );
        let reach = roomy(self.reach, center);
        let from = near.len();
        let mut painted = false;
        for (k, block) in (0_u32..).zip(&self.blocks) {
            let away = block.away(center, half);
            if away <= limit {
                near.push(k);
                let start = k as usize * self.held;
                painted |=
                    away <= reach && start < self.paint.end && start + self.held > self.paint.start;
            }
        }
        if !painted {
            near.truncate(from);
        }
        Column {
            at: at[0],
            from: from as u32,
            to: near.len() as u32,
            hint: first.1 * self.held as u32,
        }
    }

    /// The first of all the segments nearest to `p`.
    fn look_at_all(&self, p: [f32; 2]) -> Option<Nearest> {
        let mut best: Option<Nearest> = None;
        for (segment, w) in self.points.windows(2).enumerate() {
            let (a, b) = (w[0].disc.at, w[1].disc.at);
            let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
            let length_sq = dx * dx + dy * dy;
            if length_sq < NO_LENGTH {
                continue;
            }
            let t = ((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / length_sq;
            let held = t.clamp(0.0, 1.0);
            let (ex, ey) = (p[0] - a[0] - dx * held, p[1] - a[1] - dy * held);
            let distance = (ex * ex + ey * ey).sqrt();
            if best.as_ref().is_none_or(|b| distance < b.distance) {
                best = Some(Nearest {
                    distance,
                    segment,
                    t,
                    length: length_sq.sqrt(),
                });
            }
        }
        best
    }

    pub(crate) fn sample_at(&self, p: [f32; 2], color: bool) -> Option<RibbonSample> {
        let near = self.nearest(p)?;
        let last = self.points.len() - 2;
        // Square ends, antialiased like a hard rim: how far past the
        // first or the last point the pixel lies along the path, and the
        // share of a pixel-wide box around it still inside.
        let mut past = f32::NEG_INFINITY;
        if near.segment == 0 {
            past = past.max(-near.t * near.length);
        }
        if near.segment == last {
            past = past.max((near.t - 1.0) * near.length);
        }
        let end = (0.5 - past).clamp(0.0, 1.0);
        if end <= 0.0 {
            return None;
        }
        let (from, to) = (self.points[near.segment], self.points[near.segment + 1]);
        let t = near.t.clamp(0.0, 1.0);
        let radius = from.disc.radius + (to.disc.radius - from.disc.radius) * t;
        // Beyond an end, across is measured square to the path, not to
        // the end point.
        let distance = if past > 0.0 {
            (near.distance * near.distance - past * past)
                .max(0.0)
                .sqrt()
        } else {
            near.distance
        };
        if radius <= 0.0 || distance > radius + self.fringe(radius) {
            return None;
        }
        let strength = from.disc.strength + (to.disc.strength - from.disc.strength) * t;
        let along = from.arc + (to.arc - from.arc) * t;
        // Positive to the right of the way the line goes (y points down).
        let (dx, dy) = (
            to.disc.at[0] - from.disc.at[0],
            to.disc.at[1] - from.disc.at[1],
        );
        let (qx, qy) = (p[0] - from.disc.at[0], p[1] - from.disc.at[1]);
        let side = if dx * qy - dy * qx < 0.0 { -1.0 } else { 1.0 };
        let across = distance * side;
        let (width, height) = (self.image.width() as f32, self.image.height() as f32);
        let tx = along / self.tile * width;
        let ty = (across / (2.0 * radius) + 0.5) * height;
        let footprint = (width / self.tile).max(height / (2.0 * radius));
        let (alpha, rgb) = if color {
            self.image.sample_color(tx, ty, footprint, true)
        } else {
            (self.image.sample(tx, ty, footprint, true), None)
        };
        Some(RibbonSample {
            alpha: alpha * strength * end,
            rgb,
            segment: near.segment,
            t,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn point(x: f32, y: f32, arc: f32) -> RibbonPoint {
        RibbonPoint {
            disc: Disc::new([x, y], 5.0, 1.0),
            arc,
        }
    }

    #[test]
    fn a_ribbon_ends_square_and_fills_the_outside_of_a_bend() {
        let image = TipImage::from_coverage(16, 16, &[255; 256]).expect("a full picture");
        let points = [
            point(0.0, 0.0, 0.0),
            point(20.0, 0.0, 20.0),
            point(20.0, 20.0, 40.0),
        ];
        let ribbon = Ribbon::new(&points, &image, 4.0);
        assert_eq!(ribbon.coverage([-1.0, 0.0]), 0.0, "square at the start");
        assert_eq!(ribbon.coverage([20.0, 21.0]), 0.0, "square at the end");
        assert!(ribbon.coverage([10.0, 0.0]) > 0.99);
        // Outside the corner, up and to the right of it.
        assert!(ribbon.coverage([22.0, -2.0]) > 0.99, "the bend is filled");
        assert_eq!(ribbon.coverage([26.0, -6.0]), 0.0);
    }

    #[test]
    fn square_ends_are_antialiased_and_as_long_as_the_path() {
        // Along the middle of a straight ribbon the ink adds up to its
        // length, wherever its ends fall between pixel centers: the ends
        // are a ramp a pixel wide, not a step.
        let image = TipImage::from_coverage(16, 16, &[255; 256]).expect("a full picture");
        for k in 0..8 {
            let shift = k as f32 * 0.125;
            let (start, stop) = (10.0 + shift, 70.0 + shift * 1.7);
            let points = [point(start, 20.0, 0.0), point(stop, 20.0, stop - start)];
            let ribbon = Ribbon::new(&points, &image, 4.0);
            let ink: f32 = (0..90)
                .map(|x| ribbon.coverage([x as f32 + 0.5, 20.5]))
                .sum();
            assert!(
                (ink - (stop - start)).abs() < 1.0e-3,
                "{shift}: {ink} against {}",
                stop - start
            );
            let partial = (0..90)
                .map(|x| ribbon.coverage([x as f32 + 0.5, 20.5]))
                .filter(|&c| c > 0.0 && c < 1.0)
                .count();
            assert!(partial <= 2, "{shift}: {partial} pixels on the ramps");
        }
    }

    #[test]
    fn a_ribbon_wider_than_its_picture_fades_out_without_a_step() {
        // Four texels across a ribbon 20 pixels wide: each texel is five
        // pixels, and the bilinear fade past the edge is two and a half.
        let image = TipImage::from_coverage(4, 4, &[255; 16]).expect("a full picture");
        let points = [
            RibbonPoint {
                disc: Disc::new([0.0, 50.0], 10.0, 1.0),
                arc: 0.0,
            },
            RibbonPoint {
                disc: Disc::new([100.0, 50.0], 10.0, 1.0),
                arc: 100.0,
            },
        ];
        let ribbon = Ribbon::new(&points, &image, 10.0);
        let mut last = 1.0;
        for k in 0..400 {
            let c = ribbon.coverage([50.0, 50.0 + k as f32 * 0.05]);
            assert!(c <= last + 1.0e-6, "it never rises outward");
            assert!(
                last - c < 0.03,
                "a step of {} at {}",
                last - c,
                k as f32 * 0.05
            );
            last = c;
        }
        assert_eq!(last, 0.0);
        // Everything it lays lies inside its bounds.
        let bounds = ribbon.bounds();
        assert!(bounds.y1 as f32 >= 50.0 + 10.0 + 2.5 && bounds.y0 as f32 <= 50.0 - 12.5);
    }

    #[test]
    fn the_boxes_never_change_which_segment_is_nearest() {
        let image = TipImage::from_coverage(4, 4, &[255; 16]).expect("a full picture");
        // A path that winds, crosses itself, rests and may lie far out.
        for (far, step) in [(0.0_f32, 0.13_f32), (7000.0, 0.13), (30_000.0, 0.02)] {
            let points: Vec<RibbonPoint> = (0..150)
                .map(|i| {
                    let a = (i - i % 7 / 5 * (i % 7 - 4)) as f32 * step;
                    let r = 40.0 + 25.0 * (a * 0.7).sin();
                    point(far + r * a.cos(), far + r * (a * 1.3).sin(), i as f32)
                })
                .collect();
            for paint in [0..149, 40..47] {
                let quick = Ribbon::new(&points, &image, 6.0).painting(paint);
                assert!(!quick.blocks.is_empty());
                let mut slow = quick.clone();
                slow.blocks.clear();
                let bits = |near: Option<Nearest>| {
                    near.filter(|n| n.distance <= 6.5)
                        .map(|n| (n.segment, n.t.to_bits(), n.distance.to_bits()))
                };
                for y in -90..90 {
                    for x in -90..90 {
                        let p = [far + x as f32 + 0.5, far + y as f32 + 0.5];
                        assert_eq!(bits(quick.nearest(p)), bits(slow.nearest(p)), "{p:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn pieces_with_context_read_the_same_as_the_whole_path() {
        let stripes: Vec<u8> = (0..8 * 4)
            .map(|i| if (i % 8) < 4 { 255 } else { 40 })
            .collect();
        let image = TipImage::from_coverage(8, 4, &stripes).expect("stripes");
        let at = [
            [0.0, 0.0],
            [10.0, 3.0],
            [20.0, 0.0],
            [30.0, 5.0],
            [38.0, 14.0],
            [44.0, 26.0],
            [56.0, 30.0],
        ];
        let mut arc = 0.0;
        let mut points = Vec::new();
        for (i, &[x, y]) in at.iter().enumerate() {
            if i > 0 {
                let [px, py]: [f32; 2] = at[i - 1];
                arc += ((x - px) * (x - px) + (y - py) * (y - py)).sqrt();
            }
            points.push(point(x, y, arc));
        }
        let whole = Ribbon::new(&points, &image, 6.0);
        // Segments 0 to 2, then 3 to 5, each with two segments of context.
        let first = Ribbon::new(&points[..6], &image, 6.0).painting(0..3);
        let second = Ribbon::new(&points[1..], &image, 6.0).painting(2..5);
        for y in -8..40 {
            for x in -4..64 {
                let p = [x as f32 + 0.5, y as f32 + 0.5];
                let (a, b) = (first.coverage(p), second.coverage(p));
                assert!(a == 0.0 || b == 0.0, "{p:?} is painted by one piece only");
                assert!((whole.coverage(p) - a.max(b)).abs() < 1.0e-6, "{p:?}");
            }
        }
    }
}
