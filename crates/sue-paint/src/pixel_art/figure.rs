//! The Figure tool in whole pixels: what its shapes and lines are with
//! anti-aliasing off. Every pixel is full or clear, ellipses and polygons
//! are symmetric and no corner is doubled; the preview under the drag is
//! the very pixels the release lays.

use sue_brush::pixel::{PixelShape, PixelTip};

use crate::brush::AntiAlias;
use crate::canvas::shape::{Guides, box_shape, constrained, filled, outline, rounded_box};
use crate::pixel::shape::{Block, box_ends, even_slope, polygon_edge};
use crate::tools::{BEZIER_CURVE, CONTINUOUS_CURVE, CURVE, POLYGON, POLYLINE, SubTool, Tool};

/// `true` when the sub tool draws its figures in whole pixels: its
/// anti-aliasing is off and nothing else softens its line.
pub(crate) fn whole(sub: &SubTool) -> bool {
    sub.tool == Tool::Figure
        && sub.tip.aa == AntiAlias::None
        && sub.tip.hardness > 0.99
        && matches!(
            sub.mode,
            0..=4 | POLYGON | POLYLINE | CURVE | CONTINUOUS_CURVE | BEZIER_CURVE
        )
}

/// The tip such a figure's line is drawn with. A line that bends leaves
/// out the corner pixels a hand-placed one would not have; the line of a
/// [`Figure`] has none, but its `knots` do.
pub(crate) fn tip(sub: &SubTool, knots: bool) -> PixelTip {
    PixelTip {
        shape: PixelShape::Round,
        perfect: matches!(sub.mode, CURVE | CONTINUOUS_CURVE | BEZIER_CURVE)
            || knots && (matches!(sub.mode, 2 | 4) || box_shape(sub.mode) && sub.roundness >= 0.5),
        ..PixelTip::default()
    }
}

/// `at` in the middle of its pixel, where a line of this sub tool starts,
/// turns and ends.
pub(crate) fn corner(sub: &SubTool, at: [f32; 2]) -> [f32; 2] {
    PixelTip::middle(sub.tip.size, at)
}

/// A figure dragged out, in whole pixels.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Figure {
    /// The way its line goes, from pixel to pixel; a closed one ends
    /// where it starts.
    pub line: Vec<[f32; 2]>,
    /// The same line by its corners only, as a vector layer keeps it.
    pub knots: Vec<[f32; 2]>,
    /// The pixels in it, its line with them, of a closed one.
    pub inside: Option<Block>,
}

/// What a drag of `sub` from `from` to `to` draws (picture pixels), with
/// Shift held or not, following `guides`.
pub(crate) fn drag(
    sub: &SubTool,
    from: [f32; 2],
    to: [f32; 2],
    shift: bool,
    guides: &Guides,
) -> Figure {
    let (size, tip) = (sub.tip.size, tip(sub, true));
    let middle = |at| PixelTip::middle(size, at);
    if matches!(sub.mode, 0 | CURVE) {
        let (from, to) = (middle(from), middle(to));
        let end = guides.line_end(from, to).unwrap_or_else(|| {
            if shift && sub.angle_step <= 0.0 {
                even_slope(from, to)
            } else {
                constrained(sub, from, to, shift)
            }
        });
        let line = vec![from, middle(end)];
        return Figure {
            knots: line.clone(),
            line,
            inside: None,
        };
    }
    let [a, b] = box_ends(from, to);
    let b = constrained(sub, a, b, shift).map(f32::round);
    if guides.perspective_box(a, b).is_some() {
        // In a perspective ruler's plane: its corners in whole pixels.
        let mut line = outline(sub, a, b, false, guides).points;
        if sub.roundness < 0.5 && !matches!(sub.mode, 2 | 4) {
            line = line.into_iter().map(middle).collect();
        }
        line.extend(line.first().copied());
        let path = tip.trace(1.0, &line);
        return Figure {
            inside: Some(Block::round(&path)),
            line: through(&path, size),
            knots: line,
        };
    }
    // At least a pixel each way.
    let whole = [0, 1].map(|i| {
        let (low, high) = (a[i].min(b[i]) as i32, a[i].max(b[i]) as i32);
        (low, high.max(low + 1))
    });
    let area = [whole[0].0, whole[1].0, whole[0].1, whole[1].1];
    let wide = [0, 1].map(|i| (area[i + 2] - area[i]) as f32);
    // The corners of a unit box's shape, through the middles of the
    // area's outermost pixels.
    let laid = |points: Vec<[f32; 2]>| -> Vec<[f32; 2]> {
        let mut knots: Vec<[f32; 2]> = points
            .iter()
            .map(|p| {
                let at = [0, 1].map(|i| area[i] as f32 + 0.5 + p[i] * (wide[i] - 1.0));
                at.map(|v| v + place(size))
            })
            .collect();
        knots.extend(knots.first().copied());
        knots
    };
    let round = || {
        (0..=96)
            .map(|step| {
                let t = step as f32 / 96.0 * std::f32::consts::TAU;
                [0.5 + 0.5 * t.cos(), 0.5 + 0.5 * t.sin()]
            })
            .collect::<Vec<_>>()
    };
    let (edge, inside, knots) = match sub.mode {
        2 | 4 => {
            let block = Block::ellipse(area);
            (block.edge(), block, laid(round()))
        }
        POLYGON => {
            let points = crate::canvas::shape::polygon_points(sub.corners, sub.roundness, wide);
            let edge = if sub.roundness < 0.5 {
                polygon_edge(&points, area)
            } else {
                let way: Vec<[f32; 2]> = points
                    .iter()
                    .chain(points.first())
                    .map(|p| [0, 1].map(|i| area[i] as f32 + 0.5 + p[i] * (wide[i] - 1.0)))
                    .collect();
                let mut path = tip.trace(1.0, &way);
                path.pop();
                path
            };
            let block = Block::round(&edge);
            (edge, block, laid(points))
        }
        _ => {
            let block = Block::rounded(area, sub.roundness);
            (block.edge(), block, laid(rounded_box(sub.roundness, wide)))
        }
    };
    Figure {
        line: through(&edge, size),
        knots,
        inside: Some(inside),
    }
}

/// The closed line of `size` through the pixels `path`.
fn through(path: &[[i32; 2]], size: f32) -> Vec<[f32; 2]> {
    path.iter()
        .chain(path.first())
        .map(|pixel| pixel.map(|v| v as f32 + 0.5 + place(size)))
        .collect()
}

/// How far from the middle of its pixel a tip of `size` sits right.
fn place(size: f32) -> f32 {
    PixelTip::middle(size, [0.25; 2])[0].abs() - 0.5
}

/// The pixels of `figure` as sub tool `sub` lays it, for its preview:
/// quads `[x0, y0, x1, y1]` of its inside, then of its line; `None` when
/// they are too many to draw every frame.
pub(crate) fn preview(sub: &SubTool, figure: &Figure) -> Option<[Vec<[i32; 4]>; 2]> {
    let inside = figure
        .inside
        .as_ref()
        .filter(|_| filled(sub))
        .map(Block::quads)
        .unwrap_or_default();
    let line = if crate::canvas::shape::outlined(sub) {
        line_quads(sub, &figure.line)?
    } else {
        Vec::new()
    };
    (inside.len() <= MOST).then_some([inside, line])
}

/// The pixels the line `line` of sub tool `sub` lays, as [`preview`]
/// gives them.
pub(crate) fn line_quads(sub: &SubTool, line: &[[f32; 2]]) -> Option<Vec<[i32; 4]>> {
    let (tip, size) = (tip(sub, false), sub.tip.size);
    let mask = tip.pixels(size);
    let long: f32 = line
        .windows(2)
        .map(|pair| (pair[1][0] - pair[0][0]).hypot(pair[1][1] - pair[0][1]))
        .sum();
    if long * mask.size() as f32 > MOST as f32 {
        return None;
    }
    let mut out: Vec<[i32; 4]> = Vec::new();
    for [x, y] in tip.trace(size, line) {
        for row in 0..mask.size() {
            let Some((from, to)) = mask.row(row) else {
                continue;
            };
            out.push([x + from, y + row, x + to, y + row + 1]);
        }
    }
    Some(out)
}

/// The most quads a preview draws each frame.
const MOST: usize = 16_384;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::brush::Tip;
    use crate::tools::{FIGURE_FILL, FIGURE_LINE_AND_FILL};
    use std::collections::BTreeSet;

    fn sub(mode: u8, size: f32) -> SubTool {
        let tip = Tip {
            size,
            aa: AntiAlias::None,
            ..Tip::default()
        };
        SubTool::new(Tool::Figure, "", mode, tip)
    }

    fn drawn(sub: &SubTool, from: [f32; 2], to: [f32; 2], shift: bool) -> Vec<String> {
        let figure = drag(sub, from, to, shift, &Guides::default());
        let [inside, line] = preview(sub, &figure).unwrap();
        let mut rows = vec![vec!['.'; 12]; 9];
        for (quads, mark) in [(inside, 'o'), (line, '#')] {
            for [x0, y0, x1, y1] in quads {
                for y in y0..y1 {
                    for x in x0..x1 {
                        rows[y as usize][x as usize] = mark;
                    }
                }
            }
        }
        rows.into_iter()
            .map(|row| row.into_iter().collect())
            .collect()
    }

    #[test]
    fn boxes_run_through_the_pixels_dragged_between() {
        assert_eq!(
            drawn(&sub(1, 1.0), [1.2, 1.9], [7.7, 5.1], false)[..7],
            [
                "............",
                ".#######....",
                ".#.....#....",
                ".#.....#....",
                ".#.....#....",
                ".#######....",
                "............",
            ]
        );
        let mut both = sub(2, 1.0);
        both.line_fill = FIGURE_LINE_AND_FILL;
        assert_eq!(
            drawn(&both, [8.9, 7.1], [1.5, 1.5], false),
            [
                "............",
                "...####.....",
                "..#oooo#....",
                ".#oooooo#...",
                ".#oooooo#...",
                ".#oooooo#...",
                "..#oooo#....",
                "...####.....",
                "............",
            ]
        );
        let mut inside = sub(2, 1.0);
        inside.line_fill = FIGURE_FILL;
        let full: Vec<String> = drawn(&both, [8.9, 7.1], [1.5, 1.5], false)
            .iter()
            .map(|row| row.replace('#', "o"))
            .collect();
        assert_eq!(drawn(&inside, [8.9, 7.1], [1.5, 1.5], false), full);
    }

    #[test]
    fn shift_keeps_boxes_square_and_lines_to_even_slopes() {
        let rows = drawn(&sub(1, 1.0), [1.9, 1.1], [6.2, 3.8], true);
        let wide = rows.iter().filter(|row| row.contains('#')).count();
        assert_eq!(wide, 6, "as high as it is wide: {rows:#?}");
        assert_eq!(
            drawn(&sub(0, 1.0), [0.3, 1.2], [8.8, 5.9], true)[..6],
            [
                "............",
                "##..........",
                "..##........",
                "....##......",
                "......##....",
                "........##..",
            ]
        );
    }

    #[test]
    fn a_polygon_stands_even() {
        let mut three = sub(POLYGON, 1.0);
        three.corners = 3;
        for row in drawn(&three, [1.5, 0.5], [9.5, 8.5], false) {
            let back: String = row[1..10].chars().rev().collect();
            assert_eq!(row[1..10], back);
        }
    }

    #[test]
    fn the_corners_kept_on_a_vector_layer_draw_the_same_box() {
        for size in [1.0, 2.0, 3.0] {
            let sub = sub(1, size);
            let figure = drag(&sub, [1.2, 1.9], [7.7, 5.1], false, &Guides::default());
            let set = |line: &[[f32; 2]]| -> BTreeSet<[i32; 4]> {
                line_quads(&sub, line).unwrap().into_iter().collect()
            };
            assert_eq!(set(&figure.line), set(&figure.knots), "size {size}");
            assert_eq!(figure.knots.len(), 5);
        }
    }
}
