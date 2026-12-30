//! Buildings for the backgrounds of comics and anime: walls, roofs,
//! fences, windows, a skyline, paving and power lines, drawn in pen
//! lines on a [`Drawing`].
//!
//! Every band is longer than it is high: the brush engine then keeps its
//! ends square whatever the pen does as it lands and lifts.

use std::f32::consts::{PI, TAU};

use super::drawing::{At, Drawing, sway};
use super::scenery::chance;

/// How many texels a tip is high: enough for a thin pen line at the size
/// of a wall in the foreground.
const HEIGHT: usize = 320;

/// Every tip and its drawing. The groups of the distant city follow each
/// other, so one brush can take a new one for every dab.
pub(super) const TIPS: [(&str, fn() -> Drawing); 13] = [
    ("Brick wall", brick_wall),
    ("Cobbles", cobbles),
    ("Roof tiles", roof_tiles),
    ("Wooden fence", wooden_fence),
    ("Chain-link fence", chain_link_fence),
    ("Railing", railing),
    ("Windows", windows),
    ("Power lines", power_lines),
    ("Distant city", || skyline(0)),
    ("Distant city 2", || skyline(1)),
    ("Distant city 3", || skyline(2)),
    ("Distant city 4", || skyline(3)),
    ("Distant city 5", || skyline(4)),
];

/// A rectangle's corners.
fn slab(left: f32, top: f32, right: f32, bottom: f32) -> [At; 4] {
    [[left, top], [right, top], [right, bottom], [left, bottom]]
}

/// Short strokes side by side that shade a corner: `count` of them from
/// `at`, each `step` after the last.
fn shade(sheet: &mut Drawing, at: At, step: At, way: At, count: u32, wide: f32, seed: u32) {
    for line in 0..count {
        let n = line as f32;
        let from = [at[0] + step[0] * n, at[1] + step[1] * n];
        let long = 1.0 - n / count as f32 * 0.45 - chance(seed + line) * 0.2;
        let to = [from[0] + way[0] * long, from[1] + way[1] * long];
        sheet.pen(&[from, to], wide, 0.35, seed + line * 5);
    }
}

// ----- Walls and paving ---------------------------------------------------------------

/// Courses of bricks, each laid half a brick on from the one below.
fn brick_wall() -> Drawing {
    const COURSES: u32 = 6;
    const BRICKS: u32 = 5;
    let mut sheet = Drawing::new(HEIGHT, 2);
    let (tall, wide) = (1.0 / COURSES as f32, sheet.long() / BRICKS as f32);
    sheet.course(0.008, 0.013, 900);
    for course in 0..COURSES {
        let (top, bottom) = (course as f32 * tall, (course + 1) as f32 * tall);
        for brick in 0..BRICKS {
            let n = course * BRICKS + brick;
            let seed = n * 31;
            let edge = |n: u32| sway(n * 31 + 7) * 0.012;
            let left = (brick as f32 + (course % 2) as f32 * 0.5) * wide;
            let next = if brick + 1 == BRICKS {
                n + 1 - BRICKS
            } else {
                n + 1
            };
            let (from, to) = (left + edge(n), left + wide + edge(next));
            let floor = bottom.min(1.0 - 0.009) + sway(seed + 1) * 0.002;
            // The joint under the brick, heavier than the one beside it.
            sheet.pen(
                &[[from, floor], [to, floor]],
                0.013 + chance(seed + 2) * 0.008,
                0.62,
                seed + 3,
            );
            sheet.pen(
                &[
                    [from, bottom],
                    [from + sway(seed + 5) * 0.003, bottom - tall],
                ],
                0.011 + chance(seed + 6) * 0.004,
                0.7,
                seed + 8,
            );
            match (chance(seed + 9) * 10.0) as u32 {
                // Shaded in a corner, chipped, or cracked.
                0 | 1 => shade(
                    &mut sheet,
                    [from + 0.03, bottom - 0.022],
                    [0.024, 0.0],
                    [0.055, -tall * 0.72],
                    6 + (chance(seed + 10) * 5.0) as u32,
                    0.0065,
                    seed + 11,
                ),
                2 => shade(
                    &mut sheet,
                    [to - 0.03, top + 0.03],
                    [-0.022, 0.0],
                    [-0.03, tall * 0.42],
                    4,
                    0.006,
                    seed + 12,
                ),
                3 => {
                    let x = from + wide * (0.35 + chance(seed + 13) * 0.3);
                    sheet.pen(
                        &[
                            [x, top + 0.014],
                            [x + 0.016, top + tall * 0.34],
                            [x - 0.006, top + tall * 0.52],
                            [x + 0.012, top + tall * 0.72],
                        ],
                        0.007,
                        0.3,
                        seed + 14,
                    );
                }
                4 | 5 => {
                    for speck in 0..3 {
                        let place = |k: u32| chance(seed + 15 + speck * 2 + k);
                        sheet.spot(
                            [
                                from + wide * (0.2 + place(0) * 0.6),
                                top + tall * (0.3 + place(1) * 0.4),
                            ],
                            0.004 + place(1) * 0.003,
                            true,
                        );
                    }
                }
                _ => {}
            }
        }
    }
    sheet
}

/// `corners` with every corner cut off twice, so it is round.
fn rounded(corners: &[At]) -> Vec<At> {
    let mut points = corners.to_vec();
    for _ in 0..3 {
        points = (0..points.len())
            .flat_map(|at| {
                let (a, b) = (points[at], points[(at + 1) % points.len()]);
                let mix = |t: f32| [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
                [mix(0.25), mix(0.75)]
            })
            .collect();
    }
    points
}

/// Round paving stones in rows.
fn cobbles() -> Drawing {
    const ROWS: u32 = 5;
    const STONES: u32 = 7;
    let mut sheet = Drawing::new(HEIGHT, 2);
    let tall = 1.0 / ROWS as f32;
    let wide = sheet.long() / STONES as f32;
    for row in 0..ROWS {
        // Where the stones of the row part, and how high it runs there.
        let joint = |stone: u32| {
            let nudge = sway(row * 40 + stone % STONES + 500) * 0.2;
            (stone as f32 + (row % 2) as f32 * 0.5 + nudge) * wide
        };
        let rise = |row: u32, x: f32| {
            if row == 0 {
                return 0.006;
            }
            if row == ROWS {
                return 0.994;
            }
            row as f32 * tall
                + (x * TAU + row as f32 * 2.1).sin() * 0.011
                + (x * PI * 5.0 + row as f32 * 1.3).sin() * 0.006
        };
        for stone in 0..STONES {
            let seed = row * 400 + stone * 17 + 3000;
            let (left, right) = (joint(stone) + 0.011, joint(stone + 1) - 0.011);
            let off = |k: u32| sway(seed + k) * 0.009;
            let middle = (left + right) * 0.5;
            let corners = [
                [left + off(0) + 0.006, rise(row, left) + 0.016 + off(1)],
                [middle + off(2), rise(row, middle) + 0.007],
                [right + off(3) - 0.006, rise(row, right) + 0.016 + off(4)],
                [right, (rise(row, right) + rise(row + 1, right)) * 0.5],
                [
                    right + off(5) - 0.006,
                    rise(row + 1, right) - 0.016 + off(6),
                ],
                [middle + off(7), rise(row + 1, middle) - 0.009],
                [left + off(8) + 0.006, rise(row + 1, left) - 0.016 + off(9)],
                [left, (rise(row, left) + rise(row + 1, left)) * 0.5],
            ];
            let stone_line = rounded(&corners);
            let heart = [middle, rise(row, middle) + tall * 0.5];
            // Light falls from the upper left: the line swells below.
            let count = stone_line.len();
            let line: Vec<(At, f32)> = (0..=count)
                .map(|at| {
                    let point = stone_line[at % count];
                    let away = [point[0] - heart[0], point[1] - heart[1]];
                    let size = away[0].hypot(away[1]).max(1e-6);
                    let under = ((away[0] * 0.45 + away[1] * 0.9) / size).max(-0.4);
                    (point, 0.0095 + 0.008 * under)
                })
                .collect();
            sheet.trace(&line);
            if chance(seed + 20) < 0.45 {
                shade(
                    &mut sheet,
                    [right - 0.032, rise(row + 1, right) - 0.052],
                    [-0.02, 0.008],
                    [-0.012, -tall * 0.3],
                    3 + (chance(seed + 21) * 3.0) as u32,
                    0.0055,
                    seed + 22,
                );
            } else {
                for speck in 0..2 {
                    let place = |k: u32| chance(seed + 30 + speck * 2 + k);
                    sheet.spot(
                        [
                            left + (right - left) * (0.3 + place(0) * 0.4),
                            heart[1] + (place(1) - 0.5) * tall * 0.4,
                        ],
                        0.0035 + place(0) * 0.002,
                        true,
                    );
                }
            }
        }
    }
    sheet
}

// ----- Roofs --------------------------------------------------------------------------

/// Rows of round-ended tiles, each over the row below it.
fn roof_tiles() -> Drawing {
    const ROWS: i32 = 4;
    const TILES: u32 = 8;
    let mut sheet = Drawing::new(HEIGHT, 2);
    let (tall, wide) = (1.0 / ROWS as f32, sheet.long() / TILES as f32);
    for row in (0..=ROWS).rev() {
        let head = row as f32 * tall - 0.062;
        let start = |tile: u32| (tile as f32 + if row % 2 == 0 { 0.0 } else { 0.5 }) * wide;
        let half = wide * 0.5 - 0.005;
        // A tile's round end, from its left side to its right one.
        let end = |tile: u32| -> Vec<At> {
            let seed = row as u32 * 300 + tile * 23 + 6000;
            let shoulder = head + tall * 0.62 + sway(seed) * 0.006;
            (0..=20)
                .map(|k| {
                    let turn = k as f32 / 20.0 * PI;
                    [
                        start(tile) + wide * 0.5 - half * turn.cos(),
                        shoulder + tall * 0.6 * turn.sin().max(0.0).powf(0.85),
                    ]
                })
                .collect()
        };
        for tile in 0..TILES {
            let mut body = end(tile);
            body.extend([[start(tile) + wide, head], [start(tile), head]]);
            sheet.area(&body, false);
        }
        for tile in 0..TILES {
            let seed = row as u32 * 300 + tile * 29 + 9000;
            let round = end(tile);
            let line: Vec<(At, f32)> = round
                .iter()
                .enumerate()
                .map(|(k, &point)| {
                    let turn = k as f32 / 20.0;
                    let under = (turn * PI).sin();
                    (point, 0.011 + 0.014 * under * (0.7 + turn * 0.4))
                })
                .collect();
            sheet.trace(&line);
            // The joint to the next tile.
            let last = round[round.len() - 1];
            sheet.trace(&[
                ([last[0] + 0.005, last[1] + 0.004], 0.013),
                ([last[0] + 0.005, head], 0.012),
            ]);
            // The shadow the row above throws on this one.
            if row < ROWS && chance(seed) < 0.72 {
                shade(
                    &mut sheet,
                    [start(tile) + wide * 0.86, head + 0.05],
                    [-0.021, 0.0],
                    [0.0, tall * (0.42 + chance(seed + 1) * 0.25)],
                    3 + (chance(seed + 2) * 4.0) as u32,
                    0.006,
                    seed + 3,
                );
            }
        }
    }
    sheet
}

// ----- Fences -------------------------------------------------------------------------

/// Pointed boards nailed on two rails.
fn wooden_fence() -> Drawing {
    const BOARDS: u32 = 10;
    let mut sheet = Drawing::new(HEIGHT, 2);
    let wide = sheet.long() / BOARDS as f32;
    for (rail, y) in [0.3_f32, 0.74].into_iter().enumerate() {
        let seed = 12000 + rail as u32 * 50;
        sheet.course(y - 0.032, 0.012, seed);
        sheet.course(y + 0.032, 0.018, seed + 9);
        sheet.course(y + 0.006, 0.005, seed + 18);
    }
    for board in 0..BOARDS {
        let seed = board * 61 + 13000;
        let left = board as f32 * wide + 0.016 + sway(seed) * 0.005;
        let right = (board + 1) as f32 * wide - 0.016 + sway(seed + 1) * 0.005;
        let middle = (left + right) * 0.5 + sway(seed + 2) * 0.006;
        let lift = chance(seed + 3) * 0.035;
        let lean = sway(seed + 4) * 0.006;
        let corners = [
            [left + lean, 0.115 + lift],
            [middle + lean, 0.018 + lift],
            [right + lean, 0.115 + lift + sway(seed + 5) * 0.008],
            [right, 0.985],
            [left, 0.985 - chance(seed + 6) * 0.01],
        ];
        sheet.block(&corners, 0.0145, seed + 7);
        // The far side of the board is in its own shadow.
        sheet.pen(
            &[[right + lean - 0.004, 0.13 + lift], [right - 0.004, 0.98]],
            0.018,
            0.6,
            seed + 8,
        );
        for grain in 0..3 {
            let n = seed + 20 + grain * 7;
            let x = left + (right - left) * (0.24 + grain as f32 * 0.25 + sway(n) * 0.06);
            let from = 0.16 + lift + chance(n + 1) * 0.3;
            let to = (from + 0.18 + chance(n + 2) * 0.42).min(0.95);
            let bend = sway(n + 3) * 0.01;
            sheet.pen(
                &[[x, from], [x + bend, (from + to) * 0.5], [x, to]],
                0.0055,
                0.25,
                n + 4,
            );
        }
        if chance(seed + 50) < 0.35 {
            // A knot in the wood.
            let at = [
                middle + sway(seed + 51) * 0.02,
                0.42 + chance(seed + 52) * 0.2,
            ];
            sheet.spot(at, 0.021, false);
            let ring = |r: f32| -> Vec<(At, f32)> {
                (0..=14)
                    .map(|k| {
                        let turn = k as f32 / 14.0 * TAU;
                        (
                            [at[0] + turn.cos() * r * 0.6, at[1] + turn.sin() * r],
                            0.006,
                        )
                    })
                    .collect()
            };
            sheet.trace(&ring(0.02));
            sheet.spot(at, 0.006, true);
        }
        for y in [0.3, 0.74] {
            sheet.spot([middle - 0.024, y + sway(seed + 53) * 0.006], 0.0075, true);
            sheet.spot([middle + 0.024, y + sway(seed + 54) * 0.006], 0.0075, true);
        }
    }
    sheet
}

/// Wire mesh between a rail and a wire, on a post now and then.
fn chain_link_fence() -> Drawing {
    const WIRES: u32 = 20;
    const TURNS: u32 = 7;
    let mut sheet = Drawing::new(HEIGHT, 2);
    let pitch = sheet.long() / WIRES as f32;
    let (top, bottom) = (0.07, 0.965);
    let tall = (bottom - top) / TURNS as f32;
    for wire in 0..WIRES {
        let x = (wire as f32 + 0.5) * pitch;
        // Each wire bends over to hook into the ones beside it.
        let line: Vec<(At, f32)> = (0..=TURNS * 2)
            .map(|turn| {
                let side = if (turn + wire) % 2 == 0 { -0.5 } else { 0.5 };
                (
                    [x + side * pitch * 1.06, top + turn as f32 * tall * 0.5],
                    0.0085,
                )
            })
            .collect();
        sheet.trace(&line);
    }
    sheet.course(0.962, 0.014, 15000);
    sheet.area(&slab(0.0, 0.028, 2.0, 0.078), false);
    sheet.course(0.03, 0.012, 15010);
    sheet.course(0.076, 0.017, 15020);
    sheet.course(0.06, 0.005, 15030);
    let post = 0.12;
    sheet.block(&slab(post - 0.036, 0.03, post + 0.036, 0.995), 0.013, 15040);
    sheet.pen(
        &[[post + 0.026, 0.04], [post + 0.026, 0.99]],
        0.012,
        0.8,
        15050,
    );
    sheet.pen(
        &[[post + 0.008, 0.06], [post + 0.008, 0.9]],
        0.0045,
        0.4,
        15060,
    );
    // The cap, and the bands that hold the mesh.
    sheet.block(
        &rounded(&slab(post - 0.05, 0.002, post + 0.05, 0.046)),
        0.012,
        15070,
    );
    for y in [0.2, 0.5, 0.8] {
        sheet.block(
            &slab(post - 0.043, y, post + 0.043, y + 0.026),
            0.009,
            15100,
        );
    }
    sheet
}

/// An iron railing: bars with points, a row of rings under the top rail.
fn railing() -> Drawing {
    /// From one post to the next.
    const BARS: u32 = 8;
    let mut sheet = Drawing::new(HEIGHT, 2);
    let pitch = 1.0 / BARS as f32;
    let bar = |sheet: &mut Drawing, y: f32, thick: f32| {
        sheet.area(&slab(-0.01, y, 2.01, y + thick), true);
    };
    bar(&mut sheet, 0.13, 0.034);
    bar(&mut sheet, 0.285, 0.02);
    bar(&mut sheet, 0.875, 0.034);
    for n in 0..2 * BARS {
        let x = (n as f32 + 0.5) * pitch;
        if n % BARS == 0 {
            // A post, with a ball on it.
            sheet.area(&slab(x - 0.027, 0.1, x + 0.027, 1.0), true);
            sheet.area(&slab(x - 0.042, 0.095, x + 0.042, 0.118), true);
            sheet.spot([x, 0.05], 0.042, true);
            sheet.spot([x - 0.014, 0.036], 0.009, false);
            sheet.area(&slab(x - 0.04, 0.955, x + 0.04, 1.0), true);
            continue;
        }
        sheet.area(&slab(x - 0.0115, 0.1, x + 0.0115, 0.94), true);
        // The point: a spear on a small collar.
        sheet.area(
            &[
                [x, 0.012],
                [x + 0.025, 0.072],
                [x, 0.112],
                [x - 0.025, 0.072],
            ],
            true,
        );
        // A ball half way down.
        sheet.spot([x, 0.58], 0.021, true);
    }
    for n in 0..2 * BARS {
        let x = (n + 1) as f32 * pitch;
        let ring: Vec<(At, f32)> = (0..=28)
            .map(|k| {
                let turn = k as f32 / 28.0 * TAU;
                ([x + turn.cos() * 0.05, 0.225 + turn.sin() * 0.055], 0.013)
            })
            .collect();
        sheet.trace(&ring);
    }
    sheet
}

// ----- Houses -------------------------------------------------------------------------

/// A storey of a house: windows between two ledges.
fn windows() -> Drawing {
    const COUNT: u32 = 3;
    let mut sheet = Drawing::new(HEIGHT, 2);
    let pitch = sheet.long() / COUNT as f32;
    // The ledge over the windows, and the floor's line.
    sheet.course(0.012, 0.015, 17000);
    sheet.course(0.055, 0.008, 17010);
    sheet.course(0.082, 0.014, 17020);
    sheet.course(0.985, 0.015, 17030);
    for window in 0..COUNT {
        let seed = window * 200 + 17100;
        let x = (window as f32 + 0.5) * pitch;
        let (left, right, top, bottom) = (x - 0.185, x + 0.185, 0.23, 0.8);
        sheet.block(
            &slab(left - 0.045, 0.165, right + 0.045, top - 0.008),
            0.012,
            seed,
        );
        sheet.block(
            &slab(left - 0.028, top - 0.008, right + 0.028, bottom),
            0.013,
            seed + 20,
        );
        // The panes: dark, the sky's light across them.
        let bar = 0.013;
        let sash = top + 0.17;
        let panes = [
            slab(left, top + 0.012, x - bar, sash - bar),
            slab(x + bar, top + 0.012, right, sash - bar),
            slab(left, sash + bar, x - bar, bottom - 0.02),
            slab(x + bar, sash + bar, right, bottom - 0.02),
        ];
        for pane in &panes {
            sheet.area(pane, true);
        }
        let light = |sheet: &mut Drawing, at: f32, wide: f32| {
            for pane in &panes {
                sheet.lay(pane[0], pane[2], false, |px, py| {
                    let streak = x + at - (py - top) * 0.42;
                    (pane[0][0]..pane[2][0]).contains(&px)
                        && (pane[0][1]..pane[2][1]).contains(&py)
                        && (streak..streak + wide).contains(&px)
                });
            }
        };
        match window {
            0 => {
                light(&mut sheet, 0.02, 0.055);
                light(&mut sheet, 0.1, 0.018);
            }
            1 => {
                // Curtains drawn to the sides.
                for side in [-1.0_f32, 1.0] {
                    let edge = x + side * 0.185;
                    let inner = |y: f32| {
                        let t = (y - top) / (bottom - top);
                        x + side * (0.055 + 0.07 * (t * PI).sin() + 0.03 * t)
                    };
                    let mut cloth: Vec<At> = (0..=12)
                        .map(|k| {
                            let y = top + 0.012 + (bottom - 0.032 - top) * k as f32 / 12.0;
                            [inner(y), y]
                        })
                        .collect();
                    let fold_ends = cloth.clone();
                    cloth.extend([[edge, bottom - 0.02], [edge, top + 0.012]]);
                    sheet.area(&cloth, false);
                    for fold in 1..=3 {
                        let t = fold as f32 / 4.0;
                        let line: Vec<At> = fold_ends
                            .iter()
                            .step_by(3)
                            .map(|p| [p[0] + (edge - p[0]) * t, p[1]])
                            .collect();
                        sheet.pen(&line, 0.007, 0.4, seed + 40 + fold * 3);
                    }
                }
                // The bars run in front of the cloth.
                sheet.area(&slab(left, sash - bar, right, sash + bar), false);
                sheet.trace(&[([left, sash - bar], 0.007), ([right, sash - bar], 0.007)]);
                sheet.trace(&[([left, sash + bar], 0.007), ([right, sash + bar], 0.007)]);
            }
            _ => {
                light(&mut sheet, -0.06, 0.02);
                light(&mut sheet, 0.0, 0.075);
            }
        }
        sheet.block(
            &slab(left - 0.06, bottom, right + 0.06, bottom + 0.045),
            0.014,
            seed + 80,
        );
        shade(
            &mut sheet,
            [left - 0.03, bottom + 0.06],
            [0.0235, 0.0],
            [-0.012, 0.05],
            18,
            0.006,
            seed + 90,
        );
    }
    sheet
}

/// The part of a skyline's picture, on both sides, that the next one may
/// cover: no window is there to be cut in half.
const OVERLAP: f32 = 0.05;

/// One group of houses of a skyline, all dark, some windows lit.
fn skyline(group: u32) -> Drawing {
    let mut sheet = Drawing::new(HEIGHT, 1);
    let mut house = |left: f32, right: f32, top: f32, roof: u32, seed: u32| {
        sheet.area(&slab(left, top, right, 1.0), true);
        let wide = right - left;
        match roof {
            // A stair house and a mast.
            0 => {
                sheet.area(
                    &slab(left + wide * 0.2, top - 0.04, left + wide * 0.55, top),
                    true,
                );
                sheet.area(
                    &slab(
                        left + wide * 0.4,
                        top - 0.13,
                        left + wide * 0.4 + 0.007,
                        top,
                    ),
                    true,
                );
            }
            // Set back twice.
            1 => {
                sheet.area(
                    &slab(left + wide * 0.16, top - 0.05, right - wide * 0.16, top),
                    true,
                );
                sheet.area(
                    &slab(left + wide * 0.34, top - 0.09, right - wide * 0.34, top),
                    true,
                );
            }
            // A pitched roof.
            2 => sheet.area(
                &[
                    [left - 0.01, top],
                    [(left + right) * 0.5, top - wide * 0.42],
                    [right + 0.01, top],
                ],
                true,
            ),
            // A water tank on legs.
            3 => {
                let x = left + wide * 0.62;
                sheet.area(&slab(x, top - 0.075, x + 0.055, top - 0.022), true);
                sheet.area(
                    &[
                        [x - 0.006, top - 0.075],
                        [x + 0.0275, top - 0.1],
                        [x + 0.061, top - 0.075],
                    ],
                    true,
                );
                sheet.area(&slab(x + 0.005, top - 0.03, x + 0.013, top), true);
                sheet.area(&slab(x + 0.042, top - 0.03, x + 0.05, top), true);
            }
            // A slanted top.
            4 => sheet.area(
                &[[left, top], [right, top - wide * 0.3], [right, top]],
                true,
            ),
            _ => {}
        }
        // Lit windows in columns, whole floors dark now and then.
        let (step_x, step_y) = (0.034, 0.04);
        let (left, right) = (left.max(OVERLAP), right.min(1.0 - OVERLAP));
        let wide = right - left;
        let columns = ((wide - 0.03) / step_x) as u32;
        let rows = ((0.93 - top) / step_y) as u32;
        let start = left + (wide - (columns as f32 - 1.0) * step_x) * 0.5;
        for row in 0..rows {
            let dark = chance(seed + row * 3) < 0.3;
            for column in 0..columns {
                if dark || chance(seed + 100 + row * 37 + column * 11) < 0.55 {
                    continue;
                }
                let (x, y) = (
                    start + column as f32 * step_x,
                    top + 0.035 + row as f32 * step_y,
                );
                sheet.area(&slab(x - 0.0065, y, x + 0.0065, y + 0.017), false);
            }
        }
    };
    let seed = 20000 + group * 1000;
    match group {
        0 => {
            house(0.0, 0.2, 0.72, 5, seed);
            house(0.66, 1.0, 0.68, 3, seed + 200);
            house(0.17, 0.42, 0.42, 1, seed + 400);
            house(0.4, 0.68, 0.58, 0, seed + 600);
        }
        1 => {
            house(0.0, 0.3, 0.64, 3, seed);
            house(0.52, 0.76, 0.24, 4, seed + 200);
            house(0.28, 0.54, 0.56, 5, seed + 400);
            house(0.74, 1.0, 0.7, 0, seed + 600);
        }
        2 => {
            house(0.0, 0.24, 0.76, 2, seed);
            house(0.22, 0.5, 0.62, 5, seed + 200);
            house(0.48, 0.62, 0.36, 0, seed + 400);
            house(0.6, 0.8, 0.7, 2, seed + 600);
            house(0.78, 1.0, 0.6, 1, seed + 800);
        }
        3 => {
            house(0.0, 0.36, 0.66, 0, seed);
            house(0.34, 0.6, 0.74, 3, seed + 200);
            house(0.58, 0.82, 0.48, 5, seed + 400);
            house(0.8, 1.0, 0.76, 2, seed + 600);
        }
        _ => {
            house(0.0, 0.26, 0.7, 4, seed);
            house(0.24, 0.46, 0.14, 1, seed + 200);
            house(0.44, 0.74, 0.66, 3, seed + 400);
            house(0.72, 1.0, 0.54, 5, seed + 600);
        }
    }
    sheet
}

/// A pole now and then, its cables hanging to the next one.
fn power_lines() -> Drawing {
    let mut sheet = Drawing::new(HEIGHT, 3);
    let long = sheet.long();
    // A stroke begins with a pole.
    let x = 0.3;
    // From an insulator on this pole to the same one on the next.
    let mut cable = |from: At, sag: f32, wide: f32| {
        let line: Vec<(At, f32)> = (0..=60)
            .map(|k| {
                let t = k as f32 / 60.0;
                let hang = 4.0 * t * (1.0 - t) * sag;
                ([from[0] + long * t, from[1] + hang], wide)
            })
            .collect();
        sheet.trace(&line);
    };
    // The arms are seen aslant: their far ends are a little higher.
    let arm = |y: f32, reach: f32, t: f32| [x + reach * t, y - 0.05 * t * (reach / 0.2)];
    for (n, t) in [-1.0_f32, -0.55, 0.55, 1.0].into_iter().enumerate() {
        let [px, py] = arm(0.12, 0.2, t);
        cable([px, py - 0.045], 0.12 + n as f32 * 0.012, 0.0075);
    }
    for t in [-1.0_f32, 1.0] {
        let [px, py] = arm(0.235, 0.15, t);
        cable([px, py - 0.04], 0.15, 0.0075);
    }
    cable([x, 0.4], 0.16, 0.012);
    cable([x, 0.46], 0.13, 0.009);
    cable([x, 0.47], 0.17, 0.014);
    // The pole, thicker at its foot, a light down one side.
    sheet.area(
        &[
            [x - 0.017, 0.03],
            [x + 0.017, 0.03],
            [x + 0.029, 1.0],
            [x - 0.029, 1.0],
        ],
        true,
    );
    sheet.area(
        &[
            [x - 0.009, 0.07],
            [x - 0.004, 0.07],
            [x - 0.008, 0.96],
            [x - 0.016, 0.96],
        ],
        false,
    );
    for (y, reach) in [(0.12_f32, 0.2_f32), (0.235, 0.15)] {
        let (a, b) = (arm(y, reach, -1.12), arm(y, reach, 1.12));
        sheet.trace(&[(a, 0.024), (b, 0.024)]);
        let stay = arm(y, reach, 0.6);
        sheet.trace(&[(stay, 0.009), ([x, y + 0.075], 0.009)]);
        let stay = arm(y, reach, -0.6);
        sheet.trace(&[(stay, 0.009), ([x, y + 0.075], 0.009)]);
    }
    for t in [-1.0_f32, -0.55, 0.55, 1.0] {
        let [px, py] = arm(0.12, 0.2, t);
        sheet.trace(&[([px, py], 0.012), ([px, py - 0.04], 0.022)]);
    }
    for t in [-1.0_f32, 1.0] {
        let [px, py] = arm(0.235, 0.15, t);
        sheet.trace(&[([px, py], 0.012), ([px, py - 0.036], 0.022)]);
    }
    // The transformer on its bracket.
    let (left, right) = (x + 0.036, x + 0.126);
    sheet.trace(&[([x, 0.35], 0.012), ([right, 0.35], 0.012)]);
    sheet.trace(&[([x, 0.475], 0.012), ([right, 0.475], 0.012)]);
    sheet.block(&slab(left, 0.325, right, 0.49), 0.012, 29000);
    sheet.area(&slab(left + 0.055, 0.325, right, 0.49), true);
    sheet.block(
        &slab(left - 0.006, 0.312, right + 0.006, 0.332),
        0.01,
        29010,
    );
    for dx in [0.022_f32, 0.066] {
        sheet.trace(&[([left + dx, 0.31], 0.018), ([left + dx, 0.285], 0.012)]);
        sheet.trace(&[([left + dx, 0.285], 0.005), ([x + 0.06, 0.225], 0.005)]);
    }
    // Pegs to climb by.
    for peg in 0..9 {
        let y = 0.52 + peg as f32 * 0.04;
        let side = if peg % 2 == 0 { 1.0 } else { -1.0 };
        sheet.trace(&[([x, y], 0.007), ([x + side * 0.05, y], 0.007)]);
    }
    sheet
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn building_tips_have_a_shape_and_bands_join() {
        for (name, draw) in TIPS {
            let tip = draw().tip(name);
            let (width, side) = (tip.width() as usize, tip.side as usize);
            assert_eq!(tip.cover.len(), width * side, "{name}");
            let inked = tip.cover.iter().filter(|cover| **cover > 0.3).count();
            let share = inked as f32 / tip.cover.len() as f32;
            assert!((0.02..0.8).contains(&share), "{name}: {share}");
            if name.starts_with("Distant city") {
                // It stands on the ground, and nothing lit is where the
                // next group covers it.
                let ground = &tip.cover[width * (side - 1)..];
                assert!(ground.iter().all(|cover| *cover == 1.0), "{name}");
                for x in [2, width - 3] {
                    let column: Vec<f32> = (0..side).map(|y| tip.cover[y * width + x]).collect();
                    let top = column.iter().position(|cover| *cover == 1.0).unwrap();
                    assert!(column[top..].iter().all(|cover| *cover == 1.0), "{name}");
                }
                continue;
            }
            // The first column goes on where the last one ends, as any two
            // columns beside each other do.
            let apart = |a: usize, b: usize| -> f32 {
                (0..side)
                    .map(|y| (tip.cover[y * width + a] - tip.cover[y * width + b]).abs())
                    .sum()
            };
            let most = (1..width).map(|x| apart(x - 1, x)).fold(0.0, f32::max);
            let seam = apart(width - 1, 0);
            assert!(seam <= most, "{name}: {seam} against {most}");
        }
    }
}
