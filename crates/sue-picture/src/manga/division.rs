//! Divide a frame along an open path, including a sampled curve.

use super::Panel;

// Work in double precision until the two sides share their final vertices.
type Point = [f64; 2];
const EPS: f64 = 1e-9;

fn sub(a: Point, b: Point) -> Point {
    [a[0] - b[0], a[1] - b[1]]
}

fn along(p: Point, v: Point, t: f64) -> Point {
    [p[0] + v[0] * t, p[1] + v[1] * t]
}

fn cross(a: Point, b: Point) -> f64 {
    a[0] * b[1] - a[1] * b[0]
}

fn dot(a: Point, b: Point) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}

fn length(v: Point) -> f64 {
    dot(v, v).sqrt()
}

fn unit(v: Point) -> Point {
    let length = length(v);
    [v[0] / length, v[1] / length]
}

fn area(ring: &[Point]) -> f64 {
    ring.windows(2)
        .map(|w| cross(sub(w[0], ring[0]), sub(w[1], ring[0])))
        .sum::<f64>()
        * 0.5
}

/// Strict containment. Starting on a border and drawing away from the
/// frame must never extend the gesture back across it.
fn inside(ring: &[Point], p: Point) -> bool {
    let mut inside = false;
    for (&a, &b) in ring.iter().zip(ring.iter().cycle().skip(1)) {
        let side = cross(sub(b, a), sub(p, a));
        if side.abs() < EPS && dot(sub(p, a), sub(p, b)) <= 0.0 {
            return false;
        }
        if (a[1] > p[1]) != (b[1] > p[1]) && (side > 0.0) == (b[1] > a[1]) {
            inside = !inside;
        }
    }
    inside
}

enum Hit {
    Miss,
    At(f64, f64),
    Overlap,
}

/// Intersection as fractions of the two segments. Snap shared endpoints
/// so the two edges meeting at a corner report the same crossing.
fn intersect(a: Point, b: Point, c: Point, d: Point) -> Hit {
    for i in 0..2 {
        if a[i].max(b[i]) < c[i].min(d[i]) || c[i].max(d[i]) < a[i].min(b[i]) {
            return Hit::Miss;
        }
    }
    let (v, w, r) = (sub(b, a), sub(d, c), sub(c, a));
    let det = cross(v, w);
    if det.abs() < EPS {
        return if cross(r, v).abs() < EPS {
            Hit::Overlap
        } else {
            Hit::Miss
        };
    }
    let (t, u) = (cross(r, w) / det, cross(r, v) / det);
    let on = -EPS..=1.0 + EPS;
    if !on.contains(&t) || !on.contains(&u) {
        return Hit::Miss;
    }
    let snap = |x: f64| {
        if (x - x.round()).abs() < EPS {
            x.round()
        } else {
            x
        }
    };
    Hit::At(snap(t), snap(u))
}

/// A consecutive pair can share its end, but cannot double back.
fn simple(points: &[Point], closed: bool) -> bool {
    let n = points.len();
    let count = if closed { n } else { n - 1 };
    for i in 0..count {
        let (a, b) = (points[i], points[(i + 1) % n]);
        let v = sub(b, a);
        if dot(v, v) < EPS {
            return false;
        }
        if closed || i > 0 {
            let prev = sub(a, points[(i + n - 1) % n]);
            if cross(prev, v).abs() < EPS && dot(prev, v) <= 0.0 {
                return false;
            }
        }
        for j in i + 2..count {
            if closed && i == 0 && j == n - 1 {
                continue;
            }
            if !matches!(intersect(a, b, points[j], points[(j + 1) % n]), Hit::Miss) {
                return false;
            }
        }
    }
    true
}

/// The part of the path inside the frame. Each end names its place
/// around the outline as an edge index plus a fraction of that edge.
struct Cut {
    path: Vec<Point>,
    start: f64,
    end: f64,
}

fn trim(ring: &[Point], line: &[Point]) -> Option<Cut> {
    let mut hits: Vec<(f64, f64, Point)> = Vec::with_capacity(2);
    let n = ring.len();
    for (i, w) in line.windows(2).enumerate() {
        for j in 0..n {
            let (a, b) = (ring[j], ring[(j + 1) % n]);
            let (t, u) = match intersect(w[0], w[1], a, b) {
                Hit::Miss => continue,
                Hit::Overlap => return None,
                Hit::At(t, u) => (t, u),
            };
            let edge = (j as f64 + u) % n as f64;
            let at = i as f64 + t;
            if !hits
                .iter()
                .any(|&(pos, index, _)| (pos - at).abs() < EPS && (index - edge).abs() < EPS)
            {
                if hits.len() == 2 {
                    return None;
                }
                hits.push((at, edge, along(a, sub(b, a), u)));
            }
        }
    }
    let [mut first, mut last] = *hits.as_slice() else {
        return None;
    };
    if last.0 < first.0 {
        std::mem::swap(&mut first, &mut last);
    }
    let mut path = vec![first.2];
    for (i, &p) in line.iter().enumerate() {
        if first.0 < i as f64 && (i as f64) < last.0 {
            path.push(p);
        }
    }
    path.push(last.2);
    // A line touching the frame twice can lie entirely outside a notch.
    if !simple(&path, false) || !inside(ring, along(path[0], sub(path[1], path[0]), 0.5)) {
        return None;
    }
    Some(Cut {
        path,
        start: first.1,
        end: last.1,
    })
}

/// Offset each straight run by half the gutter. At a bend the two
/// parallel runs meet on the angle bisector, including at spline samples.
fn offset(path: &[Point], half: f64, reach: f64) -> Option<Vec<Point>> {
    let mut side = Vec::with_capacity(path.len());
    let mut prev = [0.0; 2];
    for (i, pair) in path.windows(2).enumerate() {
        let dir = unit(sub(pair[1], pair[0]));
        let normal = [-dir[1], dir[0]];
        if i == 0 {
            side.push(along(along(pair[0], dir, -reach), normal, half));
        } else {
            let divisor = 1.0 + dot(prev, normal);
            if divisor < EPS {
                return None;
            }
            let bisector = along(prev, normal, 1.0);
            side.push(along(pair[0], bisector, half / divisor));
        }
        if i + 2 == path.len() {
            side.push(along(along(pair[1], dir, reach), normal, half));
        }
        prev = normal;
    }
    // A gutter wider than a bend can fold a run back on itself.
    if side
        .windows(2)
        .zip(path.windows(2))
        .any(|(a, b)| dot(sub(a[1], a[0]), sub(b[1], b[0])) <= 0.0)
    {
        return None;
    }
    Some(side)
}

impl Cut {
    fn reverse(&mut self) {
        self.path.reverse();
        std::mem::swap(&mut self.start, &mut self.end);
    }

    /// Follow the cut, then walk forward around the frame to its start.
    fn panel(&self, ring: &[Point], half: f64, reach: f64) -> Option<Panel> {
        let n = ring.len();
        let distance = |at: f64| (at - self.end).rem_euclid(n as f64);
        let (mut points, start, end) = if half == 0.0 {
            (self.path.clone(), self.start, self.end)
        } else {
            let side = trim(ring, &offset(&self.path, half, reach)?)?;
            // Both ends must move into this side's arc in order. The
            // shifted edge must stay on this side of the original cut.
            if distance(side.end) >= distance(side.start)
                || distance(side.start) >= distance(self.start)
                || side.path.windows(2).any(|w| {
                    self.path
                        .windows(2)
                        .any(|v| !matches!(intersect(w[0], w[1], v[0], v[1]), Hit::Miss))
                })
            {
                return None;
            }
            (side.path, side.start, side.end)
        };
        let stop = if start > end { start } else { start + n as f64 };
        for i in end as usize + 1..stop.ceil() as usize {
            points.push(ring[i % n]);
        }
        // A very narrow cut near a corner can collapse at panel precision.
        for p in &mut points {
            *p = p.map(|v| f64::from(v as f32));
        }
        if points.len() < 3 || area(&points) <= EPS || !simple(&points, true) {
            return None;
        }
        Some(points.into_iter().map(|p| p.map(|v| v as f32)).collect())
    }
}

/// Divide one simple panel along an open polyline or a curve sampled
/// with [`super::smooth_open`]. Ends inside the panel reach its border
/// along the first and last segments. The first panel is on the left
/// normal (-dy, dx) of the path, as in [`super::divide`].
///
/// Returns `None` for ambiguous crossings, a folded gutter or an empty side.
#[must_use]
pub fn divide_along(outline: &[[f32; 2]], path: &[[f32; 2]], gap: f32) -> Option<[Panel; 2]> {
    // Bound the pairwise tests and stay where f32 can resolve pixels.
    const LIMIT: f32 = 16_777_216.0;
    if outline.len().saturating_add(path.len()) > 2048
        || !(0.0..=LIMIT).contains(&gap)
        || outline
            .iter()
            .chain(path)
            .flatten()
            .any(|x| !x.is_finite() || x.abs() > LIMIT)
    {
        return None;
    }
    let clean = |points: &[[f32; 2]]| {
        let mut out: Vec<_> = points.iter().map(|p| p.map(f64::from)).collect();
        out.dedup();
        out
    };
    let mut ring = clean(outline);
    if ring.first() == ring.last() {
        ring.pop();
    }
    let mut line = clean(path);
    if ring.len() < 3 || line.len() < 2 || !simple(&ring, true) || !simple(&line, false) {
        return None;
    }
    let drawn: f64 = line.windows(2).map(|w| length(sub(w[1], w[0]))).sum();
    if drawn < 1.0 {
        return None;
    }
    let winding = area(&ring);
    if winding.abs() < EPS {
        return None;
    }
    if winding < 0.0 {
        ring.reverse();
    }
    // Every chord is at most twice the farthest vertex from ring[0].
    let radius = ring
        .iter()
        .map(|&p| length(sub(p, ring[0])))
        .fold(0.0, f64::max);
    let reach = 3.0 * radius;
    let last = line.len() - 1;
    let from = unit(sub(line[0], line[1]));
    let to = unit(sub(line[last], line[last - 1]));
    if inside(&ring, line[0]) {
        line[0] = along(line[0], from, reach);
    }
    if inside(&ring, line[last]) {
        line[last] = along(line[last], to, reach);
    }
    let mut cut = trim(&ring, &line)?;
    let half = f64::from(gap) * 0.5;
    let mut one = cut.panel(&ring, half, reach)?;
    cut.reverse();
    let mut other = cut.panel(&ring, half, reach)?;
    if winding < 0.0 {
        one.reverse();
        other.reverse();
    }
    Some([one, other])
}

#[cfg(test)]
mod tests {
    use super::super::{decode_panels, divide, encode_panels, outside, rectangle, smooth_open};
    use super::*;

    fn frame() -> Panel {
        rectangle([0.0, 0.0], [120.0, 100.0])
    }

    fn size(panel: &[[f32; 2]]) -> f64 {
        area(&panel.iter().map(|p| p.map(f64::from)).collect::<Vec<_>>())
    }

    #[test]
    fn internal_ends_extend_and_the_gutter_has_the_requested_width() {
        let line = [[60., 22.], [60., 78.]];
        let [left, right] = divide_along(&frame(), &line, 10.).unwrap();
        assert_eq!((size(&left), size(&right)), (5500., 5500.));
        assert_eq!(outside(&left, [60., 50.]), 5.);
        assert_eq!(outside(&right, [60., 50.]), 5.);
        assert!(outside(&left, [20., 50.]) < 0.);
        assert!(outside(&right, [100., 50.]) < 0.);
    }

    #[test]
    fn a_zigzag_keeps_the_area_and_each_side_can_be_divided_again() {
        let line = [[15., 40.], [45., 65.], [75., 35.], [105., 60.]];
        let [lower, upper] = divide_along(&frame(), &line, 0.).unwrap();
        assert_eq!(size(&lower) + size(&upper), size(&frame()));
        for side in [&lower, &upper] {
            assert!(side.contains(&line[1]) && side.contains(&line[2]));
        }
        for (panel, y) in [(lower, 80.), (upper, 20.)] {
            let down = [[60., y - 5.], [60., y + 5.]];
            let [a, b] = divide_along(&panel, &down, 4.).unwrap();
            assert!(size(&a) + size(&b) < size(&panel));
            assert!(outside(&a, [40., y]) < 0. && outside(&b, [80., y]) < 0.);
        }
    }

    #[test]
    fn a_curved_gutter_follows_the_sampled_path_in_either_direction() {
        let mut line = smooth_open(&[[-10., 45.], [28., 60.], [75., 35.], [130., 55.]], 12);
        let mut ring = frame();
        let [a, b] = divide_along(&ring, &line, 8.).unwrap();
        for &p in &line {
            if (10.0..110.0).contains(&p[0]) {
                assert!(outside(&a, p) > 3.99 && outside(&b, p) > 3.99);
            }
        }
        ring.reverse();
        line.reverse();
        let [c, d] = divide_along(&ring, &line, 8.).unwrap();
        assert!((size(&a) + size(&d)).abs() < 0.001);
        assert!((size(&b) + size(&c)).abs() < 0.001);
    }

    #[test]
    fn a_saved_spline_preserves_its_subpixel_edges_for_the_next_cut() {
        let line = smooth_open(&[[-10., 45.], [28., 60.], [75., 35.], [130., 55.]], 12);
        let halves = divide_along(&frame(), &line, 8.).unwrap();
        let panels = decode_panels(&encode_panels(&halves));
        assert_eq!(panels.as_slice(), &halves);
        let divided = divide(&panels, [60., 75.], [60., 90.], 4.).unwrap();
        assert_eq!(divided.len(), 3);
        assert_eq!(divided[2], panels[1]);
        assert!(outside(&divided[0], [30., 80.]) < 0.);
        assert!(outside(&divided[1], [90., 80.]) < 0.);
    }

    #[test]
    fn a_cut_can_cross_corners_or_return_to_the_same_edge() {
        for path in [
            vec![[0., 0.], [52., 27.], [120., 100.]],
            vec![[30., 110.], [45., 65.], [75., 65.], [90., 110.]],
            vec![[10., 90.], [60., 10.], [110., 90.]],
        ] {
            let [a, b] = divide_along(&frame(), &path, 0.).unwrap();
            assert!((size(&a) + size(&b) - size(&frame())).abs() < 0.001);
            let [a, b] = divide_along(&frame(), &path, 6.).unwrap();
            assert!(size(&a) + size(&b) < size(&frame()));
        }
    }

    #[test]
    fn a_gutter_that_would_fold_a_narrow_notch_is_refused() {
        let path = [
            [10., 20.],
            [58., 20.],
            [58., 70.],
            [62., 70.],
            [62., 20.],
            [110., 20.],
        ];
        let [a, b] = divide_along(&frame(), &path, 2.).unwrap();
        assert!(outside(&a, [60., 50.]) < 0. || outside(&b, [60., 50.]) < 0.);
        assert!(divide_along(&frame(), &path, 6.).is_none());
    }

    #[test]
    fn ambiguous_or_degenerate_divisions_are_rejected() {
        let ring = frame();
        for path in [
            vec![],
            vec![[10., 10.], [10., 10.]],
            vec![[10., 10.], [10.2, 10.]],
            vec![[-40., 50.], [-5., 50.]],
            vec![[0., 50.], [-20., 50.]],
            vec![[0., 0.], [120., 0.]],
            vec![[-10., 10.], [10., -10.]],
            vec![[10., 10.], [70., 10.], [50., 10.]],
            vec![[10., 10.], [80., 80.], [20., 80.], [90., 10.]],
            vec![[-10., 25.], [130., 25.], [130., 75.], [-10., 75.]],
            vec![[10., 10.], [f32::INFINITY, 80.]],
            vec![[10., f32::NAN], [10., 80.]],
            vec![[10., 10.], [f32::MAX, 80.]],
        ] {
            assert!(divide_along(&ring, &path, 0.).is_none(), "{path:?}");
        }
        let path = [[10., 50.], [110., 50.]];
        for gap in [-1., 100., f32::NAN, f32::INFINITY, f32::MAX] {
            assert!(divide_along(&ring, &path, gap).is_none(), "{gap}");
        }
        let crossed = [ring[0], ring[2], ring[3], ring[1]];
        assert!(divide_along(&crossed, &path, 0.).is_none());
        assert!(divide_along(&[], &path, 0.).is_none());
        assert!(divide_along(&ring, &[[50., 50.]; 2049], 0.).is_none());
    }
}
