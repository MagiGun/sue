//! Changes to pixel art that leave every pixel whole: an outline one
//! pixel wide, pixels made larger, and a picture turned by any angle.

use crate::depth::Depth;
use crate::transform::Source;

/// An outline of what is drawn, one pixel wide.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Outline {
    /// Its color.
    pub rgb: [u8; 3],
    /// On the outermost pixels of what is drawn, not round it.
    pub inside: bool,
    /// Pixels that touch only by a corner count, so the line has no
    /// diagonal steps.
    pub corners: bool,
}

/// The pixels beside one, those that touch it only by a corner last.
const BESIDE: [[i64; 2]; 8] = [
    [0, -1],
    [-1, 0],
    [1, 0],
    [0, 1],
    [-1, -1],
    [1, -1],
    [-1, 1],
    [1, 1],
];

impl Outline {
    /// Draws it round what `pixels` (straight RGBA, `width` across) show.
    /// The sides of the layer are no edge: what runs over them goes on.
    pub fn apply<S: Depth>(&self, pixels: &mut [S], width: u32) {
        let wide = i64::from(width.max(1));
        let drawn: Vec<bool> = pixels
            .as_chunks::<4>()
            .0
            .iter()
            .map(|pixel| pixel[3].level() > 0.0)
            .collect();
        let high = drawn.len() as i64 / wide;
        let beside = &BESIDE[..if self.corners { 8 } else { 4 }];
        let [r, g, b] = self.rgb.map(|v| S::round(f32::from(v)));
        sue_core::pixels::in_bands(pixels, wide as usize * 4, |y, row| {
            let y = y as i64;
            for (x, pixel) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                let x = x as i64;
                if drawn[(y * wide + x) as usize] != self.inside {
                    continue;
                }
                let edge = beside.iter().any(|[dx, dy]| {
                    let (x, y) = (x + dx, y + dy);
                    (0..wide).contains(&x)
                        && (0..high).contains(&y)
                        && drawn[(y * wide + x) as usize] != self.inside
                });
                if edge {
                    *pixel = [r, g, b, S::FULL];
                }
            }
        });
    }
}

/// Rows of values `step` wide, `from` of them, made `to` by taking the
/// nearest one: in whole multiples every pixel becomes a block.
#[must_use]
pub fn resized<T: Copy + Default>(
    values: &[T],
    step: usize,
    from: [u32; 2],
    to: [u32; 2],
) -> Vec<T> {
    let [w, h] = from.map(|side| side.max(1) as usize);
    let [wide, high] = to.map(|side| side.max(1) as usize);
    let at = |i: usize, from: usize, to: usize| ((2 * i + 1) * from / (2 * to)).min(from - 1);
    let across: Vec<usize> = (0..wide).map(|x| at(x, w, wide) * step).collect();
    let mut out = Vec::with_capacity(wide * high * step);
    for y in 0..high {
        let row = &values[at(y, h, high) * w * step..][..w * step];
        for x in &across {
            out.extend_from_slice(&row[*x..*x + step]);
        }
    }
    out
}

/// How many times [`turned`] doubles a picture before it looks at it.
const DOUBLED: u32 = 3;

/// The pixel of `source` at `x`, `y` (pixel centres at halves), clear
/// outside it, as if the picture had first been made eight times larger
/// with its slanted edges straightened (Andrea Mazzoleni's Scale2x, three
/// times over). Turned by any angle, lines of one pixel stay whole and
/// edges even, and no color comes in that was not there.
#[must_use]
pub fn turned<S: Depth>(source: &Source<'_, S>, x: f32, y: f32) -> [S; 4] {
    let [w, h] = source.size().map(i64::from);
    let pixel = |x: i64, y: i64| {
        if x < 0 || y < 0 || x >= w || y >= h {
            return [S::ZERO; 4];
        }
        let pixel = source.pixel(x as u32, y as u32);
        // Every clear pixel is the same one.
        if pixel[3] == S::ZERO {
            [S::ZERO; 4]
        } else {
            pixel
        }
    };
    let (px, py) = (x.floor() as i64, y.floor() as i64);
    let own = pixel(px, py);
    if BESIDE.iter().all(|[dx, dy]| pixel(px + dx, py + dy) == own) {
        return own;
    }
    let by = (1 << DOUBLED) as f32;
    doubled(
        &pixel,
        DOUBLED,
        (x * by).floor() as i64,
        (y * by).floor() as i64,
    )
}

/// Pixel `x`, `y` of the picture `pixel` after `times` rounds of Scale2x:
/// a quarter of a pixel takes the color of the two pixels next to it when
/// those are alike and the ones across from them are not.
fn doubled<P: Copy + PartialEq>(pixel: &impl Fn(i64, i64) -> P, times: u32, x: i64, y: i64) -> P {
    if times == 0 {
        return pixel(x, y);
    }
    let (px, py) = (x >> 1, y >> 1);
    let at = |x: i64, y: i64| doubled(pixel, times - 1, x, y);
    let here = at(px, py);
    let toward = |v: i64| if v & 1 == 0 { -1 } else { 1 };
    let (dx, dy) = (toward(x), toward(y));
    let side = at(px + dx, py);
    if side == here || side != at(px, py + dy) {
        return here;
    }
    if side == at(px - dx, py) || side == at(px, py - dy) {
        return here;
    }
    side
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(rows: &[&str]) -> Vec<u8> {
        rows.iter()
            .flat_map(|row| row.chars())
            .flat_map(|c| match c {
                '.' => [0; 4],
                'o' => [200, 30, 40, 255],
                _ => [0, 0, 0, 255],
            })
            .collect()
    }

    fn rows(pixels: &[u8], width: usize) -> Vec<String> {
        pixels
            .as_chunks::<4>()
            .0
            .chunks(width)
            .map(|row| {
                row.iter()
                    .map(|pixel| match pixel {
                        [0, 0, 0, 255] => '#',
                        [200, 30, 40, 255] => 'o',
                        [_, _, _, 0] => '.',
                        other => panic!("a new color {other:?}"),
                    })
                    .collect()
            })
            .collect()
    }

    #[test]
    fn an_outline_lies_round_what_is_drawn_or_on_its_edge() {
        let drawn = [
            ".......", "..oo...", "..ooo..", "..ooo..", ".......", ".......",
        ];
        let line = |inside: bool, corners: bool| {
            let mut pixels = picture(&drawn);
            let outline = Outline {
                rgb: [0; 3],
                inside,
                corners,
            };
            outline.apply(&mut pixels, 7);
            rows(&pixels, 7)
        };
        assert_eq!(
            line(false, false),
            [
                "..##...", ".#oo#..", ".#ooo#.", ".#ooo#.", "..###..", ".......",
            ]
        );
        assert_eq!(
            line(false, true),
            [
                ".####..", ".#oo##.", ".#ooo#.", ".#ooo#.", ".#####.", ".......",
            ]
        );
        assert_eq!(
            line(true, false),
            [
                ".......", "..##...", "..#o#..", "..###..", ".......", ".......",
            ]
        );
        assert_eq!(
            line(true, true),
            [
                ".......", "..##...", "..###..", "..###..", ".......", ".......",
            ]
        );
        // What runs over the side has no edge there.
        let mut pixels = picture(&["ooo", "ooo"]);
        let outline = Outline {
            rgb: [0; 3],
            inside: true,
            corners: true,
        };
        outline.apply(&mut pixels, 3);
        assert_eq!(rows(&pixels, 3), ["ooo", "ooo"]);
    }

    #[test]
    fn a_whole_multiple_makes_every_pixel_a_block() {
        let pixels = picture(&["#.o", ".o#"]);
        assert_eq!(
            rows(&resized(&pixels, 4, [3, 2], [9, 6]), 9),
            [
                "###...ooo",
                "###...ooo",
                "###...ooo",
                "...ooo###",
                "...ooo###",
                "...ooo###",
            ]
        );
        assert_eq!(resized(&[1_u8, 2, 3, 4], 1, [2, 2], [2, 2]), [1, 2, 3, 4]);
        // And back.
        let large = resized(&pixels, 4, [3, 2], [12, 8]);
        assert_eq!(resized(&large, 4, [12, 8], [3, 2]), pixels);
    }

    #[test]
    fn a_doubled_slant_has_even_steps() {
        let pixels = picture(&["#...", ".#..", "..#.", "...#"]);
        let source = Source::new(&pixels, [4, 4]);
        let pixel = |x: i64, y: i64| {
            if (0..4).contains(&x) && (0..4).contains(&y) {
                source.pixel(x as u32, y as u32)
            } else {
                [0; 4]
            }
        };
        let twice: Vec<u8> = (0..64)
            .flat_map(|i| doubled(&pixel, 1, i % 8, i / 8))
            .collect();
        // Scale2x rounds the steps: each quarter between two pixels of
        // the line is filled.
        assert_eq!(
            rows(&twice, 8),
            [
                "##......", "###.....", ".###....", "..###...", "...###..", "....###.", ".....###",
                "......##",
            ]
        );
    }

    #[test]
    fn a_turned_picture_has_its_own_colors_and_whole_lines() {
        // A cross in a square, turned by steps of five degrees.
        let size = 24_usize;
        let pixels: Vec<u8> = (0..size * size)
            .flat_map(|i| {
                let (x, y) = (i % size, i / size);
                let edge = |v: usize| (4..20).contains(&v);
                let frame = edge(x) && edge(y) && (x == 4 || x == 19 || y == 4 || y == 19);
                if frame {
                    [0, 0, 0, 255]
                } else if edge(x) && edge(y) {
                    [200, 30, 40, 255]
                } else {
                    [0; 4]
                }
            })
            .collect();
        let source = Source::new(&pixels, [size as u32; 2]);
        for step in 0..18 {
            let (sin, cos) = (step as f32 * 5.0).to_radians().sin_cos();
            let out: Vec<u8> = (0..32 * 32)
                .flat_map(|i| {
                    let (x, y) = ((i % 32) as f32 - 15.5, (i / 32) as f32 - 15.5);
                    turned(&source, x * cos + y * sin + 12.0, y * cos - x * sin + 12.0)
                })
                .collect();
            let found = rows(&out, 32);
            // No red pixel touches a clear one: the frame stays closed.
            for y in 1..31 {
                for x in 1..31 {
                    if &found[y][x..=x] != "o" {
                        continue;
                    }
                    for (x, y) in [(x - 1, y), (x + 1, y), (x, y - 1), (x, y + 1)] {
                        assert_ne!(&found[y][x..=x], ".", "{} degrees {found:#?}", step * 5);
                    }
                }
            }
            if step == 0 {
                assert_eq!(out.iter().filter(|v| **v == 200).count(), 14 * 14);
            }
        }
    }
}
