//! Figures made of whole pixels: the box a drag covers, the ellipse, the
//! rounded box and the polygon in it, each symmetric and with an outline
//! that never doubles a pixel. What a shape fills and the outline drawn
//! round it come from the same rows, so they always fit.

use sue_brush::pixel::ellipse_rows;

use crate::select::Run;

/// Where a drag from `from` to `to` starts and ends once it covers whole
/// pixels, those under both ends with it: two corners of a box of pixels.
/// An end that lies right between two pixels (one snapped to the grid)
/// stays where it is.
#[must_use]
pub fn box_ends(from: [f32; 2], to: [f32; 2]) -> [[f32; 2]; 2] {
    let mut ends = [[0.0; 2]; 2];
    for i in 0..2 {
        let forth = to[i] >= from[i];
        let down = |v: f32| (v + CLOSE).floor();
        let up = |v: f32| (v - CLOSE).ceil();
        let (a, b) = if forth {
            (down(from[i]), up(to[i]))
        } else {
            (up(from[i]), down(to[i]))
        };
        ends[0][i] = a;
        // One pixel at least.
        ends[1][i] = if a == b && forth {
            a + 1.0
        } else if a == b {
            a - 1.0
        } else {
            b
        };
    }
    ends
}

/// How near to the line between two pixels counts as on it.
const CLOSE: f32 = 1.0 / 64.0;

/// A shape without dents, row by row from row `top` on: each row's first
/// column and the one after its last.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block {
    top: i32,
    rows: Vec<[i32; 2]>,
}

impl Block {
    /// The ellipse that fills `[x0, y0, x1, y1]`: as high as it is wide
    /// it is the circle of a round pixel tip of that size.
    #[must_use]
    pub fn ellipse([x0, y0, x1, y1]: [i32; 4]) -> Self {
        let (w, h) = ((x1 - x0).max(1), (y1 - y0).max(1));
        Self {
            top: y0,
            rows: ellipse_rows([w, h])
                .into_iter()
                .map(|left| [x0 + left, x0 + w - left])
                .collect(),
        }
    }

    /// `[x0, y0, x1, y1]` with corners rounded by `roundness` pixels.
    #[must_use]
    pub fn rounded([x0, y0, x1, y1]: [i32; 4], roundness: f32) -> Self {
        let (w, h) = ((x1 - x0).max(1), (y1 - y0).max(1));
        let round = (roundness.max(0.0).round() as i32).min(w.min(h) / 2);
        let corner = Self::ellipse([0, 0, round * 2, round * 2]);
        let half = (0..(h + 1) / 2).map(|y| {
            let cut = if y < round {
                corner.rows[y as usize][0]
            } else {
                0
            };
            [x0 + cut, x0 + w - cut]
        });
        Self::mirrored(y0, half.collect(), h as usize)
    }

    /// The upper `half` of a shape `count` rows high, and its mirror image
    /// below it.
    fn mirrored(top: i32, half: Vec<[i32; 2]>, count: usize) -> Self {
        let mut rows = half;
        for y in rows.len()..count {
            rows.push(rows[count - 1 - y]);
        }
        Self { top, rows }
    }

    /// Its rows within a picture of `size`, for
    /// [`Selection::from_runs`](crate::select::Selection::from_runs).
    #[must_use]
    pub fn runs(&self, size: [u32; 2]) -> Vec<Run> {
        let held = |v: i32| (v.max(0) as u32).min(size[0]);
        (i64::from(self.top)..)
            .zip(&self.rows)
            .filter(|(y, _)| (0..i64::from(size[1])).contains(y))
            .map(|(y, row)| Run {
                y: y as u32,
                x0: held(row[0]),
                x1: held(row[1]),
            })
            .filter(|run| run.x0 < run.x1)
            .collect()
    }

    /// The line round it, along the sides of its pixels.
    #[must_use]
    pub fn outline(&self) -> Vec<[f32; 2]> {
        let side = |i: usize| {
            (self.top..)
                .zip(&self.rows)
                .flat_map(move |(y, row)| [[row[i], y], [row[i], y + 1]])
        };
        let round = side(1).chain(side(0).collect::<Vec<_>>().into_iter().rev());
        round.map(|at| at.map(|v| v as f32)).collect()
    }

    /// The shape inside the pixels of `path`, which goes round it, with
    /// them.
    #[must_use]
    pub fn round(path: &[[i32; 2]]) -> Self {
        let top = path.iter().map(|at| at[1]).min().unwrap_or(0);
        let low = path.iter().map(|at| at[1]).max().unwrap_or(-1);
        let mut rows = vec![[i32::MAX, i32::MIN]; (low - top + 1).max(0) as usize];
        for at in path {
            let row = &mut rows[(at[1] - top) as usize];
            *row = [row[0].min(at[0]), row[1].max(at[0] + 1)];
        }
        // A path without a gap has a pixel in every row.
        rows.iter_mut()
            .filter(|row| row[0] > row[1])
            .for_each(|row| *row = [0, 0]);
        Self { top, rows }
    }

    /// The box it lies in, `[x0, y0, x1, y1]`.
    #[must_use]
    pub fn bounds(&self) -> [i32; 4] {
        let left = self.rows.iter().map(|row| row[0]).min().unwrap_or(0);
        let right = self.rows.iter().map(|row| row[1]).max().unwrap_or(0);
        [left, self.top, right, self.top + self.rows.len() as i32]
    }

    /// Its pixels as few boxes `[x0, y0, x1, y1]`, each as high as its
    /// rows are alike.
    #[must_use]
    pub fn quads(&self) -> Vec<[i32; 4]> {
        let mut out: Vec<[i32; 4]> = Vec::new();
        for (y, row) in (self.top..).zip(&self.rows) {
            match out.last_mut() {
                Some(last) if [last[0], last[2]] == *row && last[3] == y => last[3] = y + 1,
                _ => out.push([row[0], y, row[1], y + 1]),
            }
        }
        out
    }

    /// The pixels along its edge, once round from its upper left: each of
    /// them next to the one before at a side or a corner, no corner
    /// doubled.
    #[must_use]
    pub fn edge(&self) -> Vec<[i32; 2]> {
        let mut out = Vec::new();
        let (Some(first), Some(last)) = (self.rows.first(), self.rows.last()) else {
            return out;
        };
        let y = |row: usize| self.top + row as i32;
        out.extend((first[0]..first[1]).map(|x| [x, y(0)]));
        // Down its right side: the pixels with nothing beside, over or
        // under them.
        for row in 1..self.rows.len() {
            let (from, to) = (self.rows[row - 1][1] - 1, self.rows[row][1] - 1);
            out.extend((to + 1..from).rev().map(|x| [x, y(row - 1)]));
            out.extend((from + 1..to).map(|x| [x, y(row)]));
            out.push([to, y(row)]);
        }
        out.extend(
            (last[0]..last[1] - 1)
                .rev()
                .map(|x| [x, y(self.rows.len() - 1)]),
        );
        // Up its left side.
        for row in (0..self.rows.len() - 1).rev() {
            let (from, to) = (self.rows[row + 1][0], self.rows[row][0]);
            out.extend((from + 1..to).map(|x| [x, y(row + 1)]));
            out.extend((to + 1..from).rev().map(|x| [x, y(row)]));
            out.push([to, y(row)]);
        }
        // It came round to the first one again.
        if out.len() > 1 && out.first() == out.last() {
            out.pop();
        }
        out
    }
}

/// The pixels along the closed figure with the corners `points` of a unit
/// box, laid in `[x0, y0, x1, y1]`: straight from corner to corner, the
/// mirror image of itself wherever the corners are.
#[must_use]
pub fn polygon_edge(points: &[[f32; 2]], [x0, y0, x1, y1]: [i32; 4]) -> Vec<[i32; 2]> {
    let (start, size) = ([x0, y0], [(x1 - x0).max(1), (y1 - y0).max(1)]);
    // Where a corner lies, in pixels from the box's start: `Ok` in one
    // pixel, `Err` between it and the one before.
    let place = |v: f32, size: i32| {
        let at = (v.clamp(0.0, 1.0) * size as f32 * 256.0).round() / 256.0;
        let pixel = at.floor() as i32;
        if at == at.floor() && pixel > 0 && pixel < size {
            Err(pixel)
        } else {
            Ok(pixel.min(size - 1))
        }
    };
    let middle = [0, 1].map(|i| start[i] * 2 + size[i]);
    let count = points.len();
    let mut corners: Vec<[i32; 2]> = Vec::with_capacity(count * 2 + 1);
    for (index, point) in points.iter().enumerate() {
        // A corner right between two pixels takes both, in the order the
        // figure goes round.
        let (before, after) = (
            points[(index + count - 1) % count],
            points[(index + 1) % count],
        );
        let way = [0, 1].map(|i| after[i] >= before[i]);
        let ends = [0, 1].map(|i| match place(point[i], size[i]) {
            Ok(pixel) => [pixel; 2],
            Err(pixel) if way[i] => [pixel - 1, pixel],
            Err(pixel) => [pixel, pixel - 1],
        });
        let [across, down] = ends;
        for (x, y) in across.into_iter().zip(down) {
            corners.push([start[0] + x, start[1] + y]);
        }
    }
    // Round to the first one again, which is laid only once.
    corners.extend(corners.first().copied());
    let mut path: Vec<[i32; 2]> = corners
        .windows(2)
        .flat_map(|pair| {
            let mut side = straight(pair[0], pair[1], middle);
            side.pop();
            side
        })
        .collect();
    if path.is_empty() {
        // All of it in one pixel.
        path.extend(corners.first().copied());
    }
    path
}

/// The pixels of the straight line from `from` to `to`: one for each
/// column or row, whichever it has more of. Where two are as near as each
/// other it takes the one nearer to `middle`, in half pixels.
#[must_use]
pub fn straight(from: [i32; 2], to: [i32; 2], middle: [i32; 2]) -> Vec<[i32; 2]> {
    let way = [to[0] - from[0], to[1] - from[1]];
    let down = usize::from(way[1].abs() > way[0].abs());
    let steps = i64::from(way[down].abs());
    if steps == 0 {
        return vec![from];
    }
    let side = 1 - down;
    (0..=steps)
        .map(|step| {
            let mut at = [0; 2];
            at[down] = from[down] + step as i32 * way[down].signum();
            // Twice the place, so a half is a whole number.
            let twice = 2 * step * i64::from(way[side]);
            let low = twice.div_euclid(2 * steps);
            let rest = twice.rem_euclid(2 * steps);
            let up = match rest.cmp(&steps) {
                std::cmp::Ordering::Less => false,
                std::cmp::Ordering::Greater => true,
                std::cmp::Ordering::Equal => {
                    // The middle of the two pixels, against `middle`.
                    (i64::from(from[side]) + low + 1) * 2 < i64::from(middle[side])
                }
            };
            at[side] = (i64::from(from[side]) + low + i64::from(up)) as i32;
            at
        })
        .collect()
}

/// Where a straight pixel line from `from` ends with Shift held: level,
/// upright, slanting, or two pixels along for each one over, the slopes
/// whose steps are all the same. `from` and `to` are the middles of
/// pixels, and so is the end.
#[must_use]
pub fn even_slope(from: [f32; 2], to: [f32; 2]) -> [f32; 2] {
    let way = [to[0] - from[0], to[1] - from[1]];
    let (along, over) = if way[0].abs() >= way[1].abs() {
        (0, 1)
    } else {
        (1, 0)
    };
    let (long, short) = (way[along].abs(), way[over].abs());
    let length = long.hypot(short);
    let slant = short.atan2(long).to_degrees();
    // Halfway between 0, 26.57 and 45 degrees.
    let (long, short) = if slant < 13.3 {
        (length.round(), 0.0)
    } else if slant < 35.8 {
        let over = (length / 5_f32.sqrt()).round().max(1.0);
        (over * 2.0 + 1.0, over)
    } else {
        let both = (length / 2_f32.sqrt()).round();
        (both, both)
    };
    let mut end = from;
    end[along] += long * way[along].signum();
    end[over] += short * way[over].signum();
    end
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    /// `pixels` in `w` by `h` as rows of text.
    fn drawn(pixels: impl IntoIterator<Item = [i32; 2]>, [w, h]: [i32; 2]) -> Vec<String> {
        let set: BTreeSet<[i32; 2]> = pixels.into_iter().collect();
        assert!(
            set.iter()
                .all(|p| (0..w).contains(&p[0]) && (0..h).contains(&p[1])),
            "{set:?} stays in its box"
        );
        (0..h)
            .map(|y| {
                (0..w)
                    .map(|x| if set.contains(&[x, y]) { '#' } else { '.' })
                    .collect()
            })
            .collect()
    }

    fn filled(block: &Block) -> Vec<[i32; 2]> {
        (block.top..)
            .zip(&block.rows)
            .flat_map(|(y, row)| (row[0]..row[1]).map(move |x| [x, y]))
            .collect()
    }

    /// Each pixel of the closed `path` round `inside` touches the one
    /// before, comes once (or there and back where the shape is a pixel
    /// thin), and no three of them make an L, but for `corners` (and for
    /// a shape two thin, whose sides touch).
    fn thin(path: &[[i32; 2]], inside: &[[i32; 2]], corners: usize) {
        let n = path.len();
        let thick = |at: [i32; 2]| {
            let along = |i: usize| inside.iter().filter(|other| other[i] == at[i]).count();
            along(0).min(along(1))
        };
        for at in path {
            let times = path.iter().filter(|other| *other == at).count();
            assert!(
                times == 1 || times == 2 && thick(*at) == 1,
                "{at:?} once: {path:?}"
            );
        }
        let mut found = 0;
        for i in 0..n {
            let [a, b, c] = [0, 1, 2].map(|k| path[(i + k) % n]);
            assert!(
                a[0].abs_diff(b[0]) <= 1 && a[1].abs_diff(b[1]) <= 1,
                "{a:?} {b:?}"
            );
            if a[0].abs_diff(c[0]) == 1 && a[1].abs_diff(c[1]) == 1 && thick(b) > 2 {
                found += 1;
            }
        }
        assert_eq!(found, corners, "corners doubled in {path:?}");
    }

    #[test]
    fn ellipses_are_the_expected_bitmaps() {
        for (size, rows) in [
            ([3, 3], vec![".#.", "###", ".#."]),
            ([4, 4], vec![".##.", "####", "####", ".##."]),
            ([5, 5], vec![".###.", "#####", "#####", "#####", ".###."]),
            (
                [9, 5],
                vec![
                    "..#####..",
                    ".#######.",
                    "#########",
                    ".#######.",
                    "..#####..",
                ],
            ),
            (
                [5, 8],
                vec![
                    "..#..", ".###.", "#####", "#####", "#####", "#####", ".###.", "..#..",
                ],
            ),
            ([2, 5], vec!["##", "##", "##", "##", "##"]),
            ([6, 1], vec!["######"]),
        ] {
            let block = Block::ellipse([0, 0, size[0], size[1]]);
            assert_eq!(drawn(filled(&block), size), rows, "{size:?}");
        }
        assert_eq!(
            Block::ellipse([4, 2, 7, 4]).outline(),
            [
                [7.0, 2.0],
                [7.0, 3.0],
                [7.0, 3.0],
                [7.0, 4.0],
                [4.0, 4.0],
                [4.0, 3.0],
                [4.0, 3.0],
                [4.0, 2.0],
            ]
        );
        // Its edge is its outermost pixels, and round that edge it is the
        // same ellipse.
        let ring = Block::ellipse([0, 0, 8, 8]).edge();
        assert_eq!(Block::round(&ring), Block::ellipse([0, 0, 8, 8]));
        assert_eq!(Block::ellipse([2, 1, 10, 9]).bounds(), [2, 1, 10, 9]);
        assert_eq!(
            Block::ellipse([0, 0, 8, 8]).quads(),
            [
                [2, 0, 6, 1],
                [1, 1, 7, 2],
                [0, 2, 8, 6],
                [1, 6, 7, 7],
                [2, 7, 6, 8]
            ]
        );
        assert_eq!(
            drawn(ring, [8, 8]),
            [
                "..####..", ".#....#.", "#......#", "#......#", "#......#", "#......#", ".#....#.",
                "..####..",
            ]
        );
    }

    #[test]
    fn a_circle_is_the_dab_of_a_round_pixel_tip() {
        let tip = sue_brush::pixel::PixelTip {
            shape: sue_brush::pixel::PixelShape::Round,
            perfect: false,
            ..Default::default()
        };
        for n in 1..=40 {
            let dab = tip.pixels(n as f32);
            let circle = Block::ellipse([0, 0, n, n]);
            for (y, row) in (0..).zip(&circle.rows) {
                assert_eq!(dab.row(y), Some((row[0], row[1])), "size {n} row {y}");
            }
        }
    }

    #[test]
    fn every_ellipse_is_symmetric_and_its_edge_thin() {
        for w in 3..40 {
            for h in 3..40 {
                let block = Block::ellipse([0, 0, w, h]);
                let rows = drawn(filled(&block), [w, h]);
                let edge = block.edge();
                thin(&edge, &filled(&block), 0);
                let ring = drawn(edge, [w, h]);
                for rows in [&rows, &ring] {
                    let back: Vec<String> = rows.iter().rev().cloned().collect();
                    assert_eq!(*rows, back, "{w} by {h} upside down");
                    for row in rows {
                        assert_eq!(*row, row.chars().rev().collect::<String>(), "{w} by {h}");
                    }
                }
                // It reaches all four sides.
                assert!(rows[0].contains('#') && rows.iter().any(|row| row.starts_with('#')));
            }
        }
    }

    #[test]
    fn rounded_boxes_keep_their_sides_straight() {
        let block = Block::rounded([0, 0, 9, 6], 2.0);
        assert_eq!(
            drawn(block.edge(), [9, 6]),
            [
                ".#######.",
                "#.......#",
                "#.......#",
                "#.......#",
                "#.......#",
                ".#######.",
            ]
        );
        // Without rounding it is the box, with its four corners.
        let block = Block::rounded([0, 0, 7, 4], 0.0);
        thin(&block.edge(), &filled(&block), 4);
        assert_eq!(filled(&block).len(), 28);
        // Small ones too.
        assert_eq!(Block::rounded([2, 3, 3, 4], 5.0).edge(), [[2, 3]]);
        assert_eq!(
            Block::rounded([0, 0, 4, 1], 0.0).edge()[..4],
            [[0, 0], [1, 0], [2, 0], [3, 0]]
        );
    }

    #[test]
    fn a_drag_covers_the_pixels_under_both_its_ends() {
        let ends = |a, b| box_ends(a, b);
        assert_eq!(ends([3.7, 2.2], [8.1, 2.9]), [[3.0, 2.0], [9.0, 3.0]]);
        assert_eq!(ends([8.1, 2.9], [3.7, 2.2]), [[9.0, 3.0], [3.0, 2.0]]);
        // Snapped to the grid it ends where the grid is.
        assert_eq!(ends([8.0, 8.0], [16.0, 24.0]), [[8.0, 8.0], [16.0, 24.0]]);
        assert_eq!(ends([16.0, 24.0], [8.0, 8.0]), [[16.0, 24.0], [8.0, 8.0]]);
        assert_eq!(ends([5.2, 5.2], [5.2, 5.2]), [[5.0, 5.0], [6.0, 6.0]]);
    }

    #[test]
    fn polygons_are_their_own_mirror_image() {
        for corners in 3..12 {
            let points: Vec<[f32; 2]> = (0..corners)
                .map(|index| {
                    let turn = index as f32 / corners as f32 * std::f32::consts::TAU;
                    let turn = turn - std::f32::consts::FRAC_PI_2;
                    [0.5 + 0.5 * turn.cos(), 0.5 + 0.5 * turn.sin()]
                })
                .collect();
            for size in [[15, 15], [16, 16], [31, 20], [24, 33]] {
                let path = polygon_edge(&points, [0, 0, size[0], size[1]]);
                for pair in path.windows(2) {
                    assert!(pair[0] != pair[1]);
                    assert!((0..2).all(|i| pair[0][i].abs_diff(pair[1][i]) <= 1));
                }
                for row in drawn(path, size) {
                    let back: String = row.chars().rev().collect();
                    assert_eq!(row, back, "{corners} corners in {size:?}");
                }
            }
        }
        // A triangle as wide as an even box stands on two pixels.
        let triangle = [[0.5, 0.0], [1.0, 1.0], [0.0, 1.0]];
        assert_eq!(
            drawn(polygon_edge(&triangle, [0, 0, 8, 4]), [8, 4]),
            ["...##...", "..#..#..", ".#....#.", "########"]
        );
    }

    #[test]
    fn a_straight_line_has_even_steps() {
        let line = straight([0, 0], [7, 3], [0, 0]);
        assert_eq!(
            drawn(line, [8, 4]),
            ["##......", "..##....", "....##..", "......##"]
        );
        // With Shift: two along for one over, whole slopes.
        let end = even_slope([0.5, 0.5], [7.5, 3.5]);
        assert_eq!(end, [7.5, 3.5]);
        assert_eq!(even_slope([0.5, 0.5], [9.5, 1.5]), [9.5, 0.5]);
        assert_eq!(even_slope([4.5, 4.5], [0.5, 1.5]), [0.5, 0.5]);
        assert_eq!(even_slope([4.5, 20.5], [6.5, 9.5]), [4.5, 9.5]);
        assert_eq!(even_slope([4.5, 4.5], [4.5, 4.5]), [4.5, 4.5]);
    }
}
