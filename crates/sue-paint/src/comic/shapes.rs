//! Frame geometry in picture pixels, shared by the canvas preview,
//! the editable outline, the border and the folder mask.

use std::f32::consts::{FRAC_PI_2, PI, TAU};

use egui::Pos2;

use crate::manga::{self, Panel};
use crate::tools::SubTool;

const STEPS: usize = 32;

/// The drag already accounts for border snapping, Aspect and Shift.
/// Keep a point on each ellipse axis and limit the chord error to
/// 1/16 pixel at the longest radius, including on high-resolution pages.
pub(crate) fn figure(sub: &SubTool, from: Pos2, to: Pos2, angle: f32) -> Panel {
    let center = from + (to - from) / 2.0;
    let (rx, ry) = ((to.x - from.x).abs() * 0.5, (to.y - from.y).abs() * 0.5);
    let mut points = match sub.kind {
        1 | 2 => {
            let (count, start) = if sub.kind == 1 {
                // r * (1 - cos(pi/n)) <= r * (pi/n)^2 / 2
                let quarters = (PI * (rx.max(ry) * 8.0).sqrt() / 4.0).ceil();
                (4 * quarters.clamp(9.0, 512.0) as usize, 0.0)
            } else {
                (sub.corners.clamp(3, 32) as usize, -FRAC_PI_2)
            };
            (0..count)
                .map(|i| {
                    let (sin, cos) = (start + TAU * i as f32 / count as f32).sin_cos();
                    [center.x + rx * cos, center.y + ry * sin]
                })
                .collect()
        }
        _ => manga::rectangle(from.into(), to.into()),
    };
    if angle != 0.0 {
        let (sin, cos) = angle.sin_cos();
        for p in &mut points {
            let (x, y) = (p[0] - center.x, p[1] - center.y);
            *p = [center.x + x * cos - y * sin, center.y + x * sin + y * cos];
        }
    }
    points
}

/// The smooth path is closed through the artist's original clicks.
pub(crate) fn polyline(sub: &SubTool, points: Panel) -> Panel {
    if sub.kind == 1 && points.len() >= 3 {
        manga::smooth_closed(&points, STEPS)
    } else {
        points
    }
}

// A panel stores just its outline so existing files and cutters can
// use it directly. Recover handles only if the *whole* contour matches,
// tolerating subpixel roundoff from moving and resizing the panel.
fn matches_point(a: [f32; 2], b: [f32; 2]) -> bool {
    (a[0] - b[0]).abs() < 0.025 && (a[1] - b[1]).abs() < 0.025
}

/// A regular polygon, stretched and turned in any way.
fn regular(points: &Panel) -> bool {
    let n = points.len();
    if n < 3 {
        return false;
    }
    let center =
        [0, 1].map(|k| (points.iter().map(|p| f64::from(p[k])).sum::<f64>() / n as f64) as f32);
    // The first point and the one nearest a quarter on give the two basis
    // vectors, even after rotating the figure.
    let quarter = (n / 4).max(1);
    let angle = |i: usize| (TAU * i as f32 / n as f32).sin_cos();
    let (sin, cos) = angle(quarter);
    let base = [0, 1].map(|k| {
        let first = points[0][k] - center[k];
        (first, (points[quarter][k] - center[k] - first * cos) / sin)
    });
    points.iter().enumerate().all(|(i, p)| {
        let (sin, cos) = angle(i);
        let q = [0, 1].map(|k| center[k] + base[k].0 * cos + base[k].1 * sin);
        matches_point(*p, q)
    })
}

fn ellipse(points: &Panel) -> bool {
    points.len() > 32 && points.len().is_multiple_of(4) && regular(points)
}

fn anchors(points: &Panel) -> Option<Panel> {
    if points.len() < 3 * STEPS || !points.len().is_multiple_of(STEPS) {
        return None;
    }
    let knots: Panel = points.iter().step_by(STEPS).copied().collect();
    manga::smooth_closed(&knots, STEPS)
        .into_iter()
        .zip(points)
        .all(|(a, b)| matches_point(a, *b))
        .then_some(knots)
}

/// Whether the whole outline is an ellipse or one smooth curve.
pub(super) fn is_smooth(panel: &Panel) -> bool {
    ellipse(panel) || anchors(panel).is_some()
}

/// Which points are steps of a curve the panel was cut along: eight or
/// more short sides in a row whose turning changes little by little.
fn steps_of_curves(panel: &Panel) -> Vec<bool> {
    let n = panel.len();
    let [l, t, r, b] = super::bounds(panel);
    let short = (r - l).max(b - t) / 7.0;
    let side = |i: usize| Pos2::from(panel[(i + 1) % n]) - Pos2::from(panel[i % n]);
    let is_short = |i: usize| side(i).length() < short;
    let mut run = vec![false; n];
    let first = (0..n).find(|&i| !is_short(i)).unwrap_or(0);
    let mut from = first;
    for i in first..=first + n {
        if i < first + n && is_short(i) {
            continue;
        }
        if i - from >= 8 {
            (from..i).for_each(|i| run[i % n] = true);
        }
        from = i + 1;
    }
    let turn = |i: usize| {
        let (back, on) = (side(i + n - 1), side(i));
        (back.x * on.y - back.y * on.x)
            .atan2(back.dot(on))
            .to_degrees()
    };
    let sides = |i: usize| (run[(i + n - 1) % n], run[i % n]);
    // The corner at the end of a run says nothing about the points in it.
    let goes_on = |i: usize, j: usize| {
        let inside = sides(j) == (true, true);
        inside && (turn(i) - turn(j)).abs() < 65.0
    };
    (0..n)
        .map(|i| match sides(i) {
            (true, true) => goes_on(i, i + n - 1) || goes_on(i, i + 1),
            // Where a curve goes on as a straight line.
            (true, false) | (false, true) => turn(i).abs() < 20.0,
            (false, false) => false,
        })
        .collect()
}

/// Editable corner indices. Never offer individual samples of an ellipse
/// or a curve as handles, since dragging one would leave a spike.
pub(crate) fn corners(panel: &Panel) -> impl Iterator<Item = usize> {
    let (end, step) = if ellipse(panel) {
        (0, 1)
    } else if anchors(panel).is_some() {
        (panel.len(), STEPS)
    } else {
        (panel.len(), 1)
    };
    let cut = if step == 1 && end > 8 && !regular(panel) {
        steps_of_curves(panel)
    } else {
        Vec::new()
    };
    (0..end)
        .step_by(step)
        .filter(move |&i| !cut.get(i).is_some_and(|step| *step))
}

/// Deform a smooth path through its anchors or move one straight corner.
pub(super) fn move_corner(panel: &mut Panel, corner: usize, by: [f32; 2]) {
    let shift = |point: &mut [f32; 2]| {
        point[0] += by[0];
        point[1] += by[1];
    };
    if let Some(mut knots) = anchors(panel) {
        shift(&mut knots[corner / STEPS]);
        *panel = manga::smooth_closed(&knots, STEPS);
    } else if let Some(point) = panel.get_mut(corner) {
        shift(point);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::Tool;
    use egui::pos2;

    #[test]
    fn box_shapes_keep_the_drag_center_and_turn_together() {
        let mut sub = SubTool::new(Tool::Frame, "", 0, crate::brush::Tip::default());
        let (from, to) = (pos2(160.5, 100.25), pos2(20.5, 40.25));
        let rect = figure(&sub, from, to, 0.0);
        assert_eq!(rect, manga::rectangle(to.into(), from.into()));
        sub.kind = 1;
        let circle = figure(&sub, from, to, FRAC_PI_2);
        assert!(matches_point(circle[0], [90.5, 140.25]));
        assert!(matches_point(circle[circle.len() / 4], [60.5, 70.25]));
        assert_eq!(corners(&circle).count(), 0);
        for pair in circle.windows(2) {
            let x = ((pair[0][0] + pair[1][0]) * 0.5 - 90.5) / 30.0;
            let y = ((pair[0][1] + pair[1][1]) * 0.5 - 70.25) / 70.0;
            assert!((1.0 - x.hypot(y)).abs() * 70.0 < 0.063);
        }
        sub.kind = 2;
        for sides in [2, 3, 5, 12, 32, 99] {
            sub.corners = sides;
            let polygon = figure(&sub, from, to, FRAC_PI_2);
            assert_eq!(polygon.len(), sides.clamp(3, 32) as usize);
            assert_eq!(corners(&polygon).count(), polygon.len());
            assert!(matches_point(polygon[0], [120.5, 70.25]));
        }
    }

    #[test]
    fn smooth_frame_edits_regenerate_the_curve_through_the_original_handles() {
        let mut sub = SubTool::new(
            Tool::Frame,
            "",
            crate::tools::POLYLINE_FRAME,
            crate::brush::Tip::default(),
        );
        let clicks = vec![
            [9.0, 10.0],
            [50.5, 5.75],
            [41.0, 19.0],
            [42.0, 45.5],
            [7.5, 38.25],
        ];
        assert_eq!(polyline(&sub, clicks.clone()), clicks);
        sub.kind = 1;
        let mut curve = polyline(&sub, clicks.clone());
        assert_eq!(corners(&curve).map(|i| curve[i]).collect::<Panel>(), clicks);
        let handle = corners(&curve).nth(2).unwrap();
        move_corner(&mut curve, handle, [1.5, -0.25]);
        let mut changed = clicks;
        changed[2] = [42.5, 18.75];
        assert_eq!(curve, polyline(&sub, changed));
        assert_eq!(corners(&curve).count(), 5);
    }
}
