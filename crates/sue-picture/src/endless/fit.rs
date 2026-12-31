//! From the many points of a drawn line to the few curves it is kept as.

use super::line::{Knot, along};

/// How far a kept line may be from the drawn one, in units: less than a
/// pixel's rim shows at the zoom it was drawn at.
const NEAR: f64 = 0.06;

/// The turn from which on a path has a corner there, in radians.
const CORNER: f64 = 0.9;

/// The most a single curve turns, in radians.
const TURN: f64 = 0.8;

/// The knots of the curves through `points` (dense, as the pen's way
/// comes from the brush): curves that meet without a kink but for the
/// corners the path has.
#[must_use]
pub fn fitted(points: &[Knot]) -> Vec<Knot> {
    let mut path: Vec<Knot> = Vec::with_capacity(points.len());
    for point in points {
        // Points in one place say nothing about the way; the widest one
        // stands for them.
        match path.last_mut() {
            Some(last) if apart(last, point) < 1e-3 => {
                last.radius = last.radius.max(point.radius);
                last.strength = last.strength.max(point.strength);
            }
            _ => path.push(*point),
        }
    }
    let Some(first) = path.first() else {
        return Vec::new();
    };
    let mut out = vec![first.kept()];
    if path.len() == 1 {
        out.extend([first.kept(); 2]);
        return out;
    }
    let mut from = 0;
    for corner in corners_of(&path).into_iter().chain([path.len() - 1]) {
        let run = &path[from..=corner];
        let last = run.len() - 1;
        curve(run, way(run, 0), way(run, last), &mut out);
        from = corner;
    }
    out
}

/// The knots of the straight lines through `points`, each a corner.
#[must_use]
pub fn corners(points: &[Knot]) -> Vec<Knot> {
    let Some(first) = points.first() else {
        return Vec::new();
    };
    let mut out = vec![first.kept()];
    for pair in points.windows(2) {
        out.extend([pair[0].mix(&pair[1], 0.5).kept(), pair[1].kept()]);
    }
    if out.len() == 1 {
        out.extend([first.kept(); 2]);
    }
    out
}

/// The knots of the outline through `points`, drawn freehand and closed
/// by a straight way back; empty for less than a triangle.
#[must_use]
pub fn outline(points: &[[f64; 2]]) -> Vec<Knot> {
    let path: Vec<Knot> = points.iter().map(|at| Knot::new(*at, 0.0)).collect();
    let mut out = fitted(&path);
    if out.len() < 5 {
        return Vec::new();
    }
    let (first, last) = (out[0], out[out.len() - 1]);
    if first.at != last.at {
        out.extend([last.mix(&first, 0.5).kept(), first]);
    }
    out
}

fn apart(a: &Knot, b: &Knot) -> f64 {
    (a.at[0] - b.at[0]).hypot(a.at[1] - b.at[1])
}

/// The way (a unit vector) a path without corners runs at `at`, from the
/// points around it.
fn way(path: &[Knot], at: usize) -> [f64; 2] {
    // Far enough to see past the rounding of the points.
    const REACH: f64 = 1.5;
    let back = (0..at)
        .rev()
        .find(|i| apart(&path[*i], &path[at]) >= REACH)
        .unwrap_or(0);
    let on = (at + 1..path.len())
        .find(|i| apart(&path[*i], &path[at]) >= REACH)
        .unwrap_or(path.len() - 1);
    if at == 0 || at == path.len() - 1 {
        // At an end the path only says which way the chord went: carry
        // its bend on to the end.
        let (near, far) = if at == 0 {
            (on, 2 * on)
        } else {
            (back, back.saturating_sub(at - back))
        };
        let far = far.min(path.len() - 1);
        let to = |i: usize| unit(&path[at], &path[i], at != 0);
        let first = to(near);
        if far == near || far == at {
            return first;
        }
        let whole = to(far);
        return normal([2.0 * first[0] - whole[0], 2.0 * first[1] - whole[1]]).unwrap_or(first);
    }
    unit(&path[back], &path[on], false)
}

fn unit(a: &Knot, b: &Knot, back: bool) -> [f64; 2] {
    let sign = if back { -1.0 } else { 1.0 };
    normal([(b.at[0] - a.at[0]) * sign, (b.at[1] - a.at[1]) * sign]).unwrap_or([1.0, 0.0])
}

fn normal(v: [f64; 2]) -> Option<[f64; 2]> {
    let length = v[0].hypot(v[1]);
    (length > 1e-9).then(|| [v[0] / length, v[1] / length])
}

/// How far one way turns into the other, in radians.
fn turn(a: [f64; 2], b: [f64; 2]) -> f64 {
    (a[0] * b[1] - a[1] * b[0])
        .atan2(a[0] * b[0] + a[1] * b[1])
        .abs()
}

/// The points of `path` where it turns sharply.
fn corners_of(path: &[Knot]) -> Vec<usize> {
    const REACH: f64 = 2.0;
    let mut found: Vec<(usize, f64)> = Vec::new();
    for at in 1..path.len() - 1 {
        let ways = |i: usize| {
            [
                path[i].at[0] - path[at].at[0],
                path[i].at[1] - path[at].at[1],
            ]
        };
        let is_far = |i: &usize| {
            let [x, y] = ways(*i);
            x * x + y * y >= REACH * REACH
        };
        let back = (0..at).rev().find(is_far).unwrap_or(0);
        let on = (at + 1..path.len()).find(is_far).unwrap_or(path.len() - 1);
        // Straight on, as nearly everywhere: less than 45 degrees.
        let ([bx, by], [ox, oy]) = (ways(back), ways(on));
        let on_by = -(bx * ox + by * oy);
        if on_by > 0.0 && (bx * oy - by * ox).abs() < on_by {
            continue;
        }
        let turned = turn(
            unit(&path[back], &path[at], false),
            unit(&path[at], &path[on], false),
        );
        if turned < CORNER {
            continue;
        }
        match found.last_mut() {
            // One corner is seen from every point near it: the sharpest.
            Some(last) if apart(&path[last.0], &path[at]) < 2.0 * REACH => {
                if turned > last.1 {
                    *last = (at, turned);
                }
            }
            _ => found.push((at, turned)),
        }
    }
    found.into_iter().map(|(at, _)| at).collect()
}

/// Puts the curves along `path` onto `out`, which ends at its first
/// point. `from` and `to` are the ways it leaves and arrives.
fn curve(path: &[Knot], from: [f64; 2], to: [f64; 2], out: &mut Vec<Knot>) {
    let (first, last) = (path[0], path[path.len() - 1]);
    let middle = path[path.len() / 2];
    if path.len() <= 2 {
        out.extend([first.mix(&last, 0.5).kept(), last.kept()]);
        return;
    }
    if let Some(at) = bent_to(&first, &last, from, to) {
        // Width and strength pass through what they are half way.
        let half = |a: f64, m: f64, b: f64| (2.0 * m - 0.5 * (a + b)).max(0.0);
        let control = Knot {
            at,
            radius: half(first.radius, middle.radius, last.radius),
            strength: half(
                f64::from(first.strength),
                f64::from(middle.strength),
                f64::from(last.strength),
            )
            .min(1.0) as f32,
        };
        if follows(path, &[first, control, last]) {
            out.extend([control.kept(), last.kept()]);
            return;
        }
    }
    let at = path.len() / 2;
    let through = way(path, at);
    curve(&path[..=at], from, through, out);
    curve(&path[at..], through, to, out);
}

/// Where a curve from `a` leaving along `from` to `b` arriving along `to`
/// bends towards, if one curve can do it.
fn bent_to(a: &Knot, b: &Knot, from: [f64; 2], to: [f64; 2]) -> Option<[f64; 2]> {
    let turned = turn(from, to);
    if turned > TURN {
        return None;
    }
    let chord = [b.at[0] - a.at[0], b.at[1] - a.at[1]];
    let length = chord[0].hypot(chord[1]);
    let middle = [a.at[0] + chord[0] * 0.5, a.at[1] + chord[1] * 0.5];
    let across = from[0] * to[1] - from[1] * to[0];
    if across.abs() < 1e-6 {
        return Some(middle);
    }
    let along = (chord[0] * to[1] - chord[1] * to[0]) / across;
    let at = [a.at[0] + from[0] * along, a.at[1] + from[1] * along];
    // Between the ends, not behind either.
    let on = ((at[0] - a.at[0]) * chord[0] + (at[1] - a.at[1]) * chord[1]) / (length * length);
    ((0.1..=0.9).contains(&on)).then_some(at)
}

/// Whether the curve stays near every point of `path`.
fn follows(path: &[Knot], piece: &[Knot; 3]) -> bool {
    let whole: f64 = path.windows(2).map(|pair| apart(&pair[0], &pair[1])).sum();
    let mut gone = 0.0;
    path.windows(2).all(|pair| {
        gone += apart(&pair[0], &pair[1]);
        let point = &pair[1];
        let mut t = gone / whole;
        // The place on the curve nearest the point, from where the way
        // along the path puts it.
        for _ in 0..2 {
            let here = along(piece, t);
            let u = 1.0 - t;
            let speed = [0, 1].map(|axis| {
                2.0 * (u * (piece[1].at[axis] - piece[0].at[axis])
                    + t * (piece[2].at[axis] - piece[1].at[axis]))
            });
            let square = speed[0] * speed[0] + speed[1] * speed[1];
            if square > 1e-12 {
                let off = [point.at[0] - here.at[0], point.at[1] - here.at[1]];
                t = (t + (off[0] * speed[0] + off[1] * speed[1]) / square).clamp(0.0, 1.0);
            }
        }
        let here = along(piece, t);
        apart(&here, point) <= NEAR
            && (here.radius - point.radius).abs() <= NEAR + point.radius * 0.01
            && (here.strength - point.strength).abs() <= 0.03
    })
}
