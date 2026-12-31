//! Surfaces for backgrounds, in pen lines and dots: concrete, rust, bark
//! and cloth, drawn on a [`Drawing`].

use std::f32::consts::TAU;

use super::drawing::{At, Drawing, Tip, sway};
use super::scenery::chance;

/// How many texels a tip is high.
const HEIGHT: usize = 320;

/// Every tip and its drawing. Those of one surface follow each other, so
/// its brush can take a new one for every dab.
pub(super) const TIPS: [Tip; 8] = [
    ("Concrete", || concrete(0)),
    ("Concrete 2", || concrete(1)),
    ("Concrete 3", || concrete(2)),
    ("Rust", || rust(0)),
    ("Rust 2", || rust(1)),
    ("Rust 3", || rust(2)),
    ("Bark", bark),
    ("Cloth", cloth),
];

/// Noise that changes slowly from place to place, from 0 to 1.
fn cloudy(x: f32, y: f32, seed: u32) -> f32 {
    let at = |x: i32, y: i32| {
        chance((x + 512) as u32 * 131 + (y + 512) as u32 * 7919 + seed.wrapping_mul(1_000_003))
    };
    let ease = |t: f32| t * t * (3.0 - 2.0 * t);
    let (left, top) = (x.floor(), y.floor());
    let (fx, fy) = (ease(x - left), ease(y - top));
    let (left, top) = (left as i32, top as i32);
    let row = |y: i32| at(left, y) * (1.0 - fx) + at(left + 1, y) * fx;
    row(top) * (1.0 - fy) + row(top + 1) * fy
}

/// Cast concrete: grains of sand that gather and thin out, a few pits,
/// and in some places a hairline crack.
fn concrete(number: u32) -> Drawing {
    let seed = 30_000 + number * 4000;
    let mut sheet = Drawing::new(HEIGHT, 1);
    for grain in 0..900 {
        let n = seed + grain * 3;
        let away = chance(n).sqrt() * 0.49;
        let turn = chance(n + 1) * TAU;
        let at = [0.5 + away * turn.cos(), 0.5 + away * turn.sin()];
        // Fewer to the rim, so dabs run into each other.
        let dense = cloudy(at[0] * 6.0, at[1] * 6.0, seed) * (1.0 - (away / 0.49).powi(3));
        if dense > 0.36 {
            let size = 0.0022 + chance(n + 2).powi(3) * 0.0055;
            sheet.spot(at, size, true);
        }
    }
    for pit in 0..6 {
        let n = seed + 3000 + pit * 5;
        let away = chance(n).sqrt() * 0.36;
        let turn = chance(n + 1) * TAU;
        let (x, y) = (0.5 + away * turn.cos(), 0.5 + away * turn.sin());
        let size = 0.008 + chance(n + 2) * 0.017;
        // The shadow in it lies to one side.
        let rim: Vec<(At, f32)> = (0..=12)
            .map(|k| {
                let t = k as f32 / 12.0;
                let turn = 2.2 + t * 3.6;
                let wide = size * 0.55 * (t * std::f32::consts::PI).sin();
                ([x + turn.cos() * size * 1.3, y + turn.sin() * size], wide)
            })
            .collect();
        sheet.trace(&rim);
    }
    if number != 1 {
        let n = seed + 3500;
        let way = chance(n) * TAU;
        let mut at = [0.5 - way.cos() * 0.3, 0.5 - way.sin() * 0.3];
        let mut crack = vec![at];
        for k in 0..12 {
            let lean = way + sway(n + 5 + k) * 0.75;
            let step = 0.035 + chance(n + 30 + k) * 0.03;
            at = [at[0] + lean.cos() * step, at[1] + lean.sin() * step];
            crack.push(at);
        }
        let taper = |points: &[At], wide: f32| -> Vec<(At, f32)> {
            let last = (points.len() - 1) as f32;
            points
                .iter()
                .enumerate()
                .map(|(k, &at)| {
                    let t = k as f32 / last;
                    (at, wide * (0.25 + (t * std::f32::consts::PI).sin()))
                })
                .collect()
        };
        sheet.trace(&taper(&crack, 0.0055));
        let mut at = crack[5];
        let mut branch = vec![at];
        for k in 0..5 {
            let lean = way + 0.95 + sway(n + 60 + k) * 0.6;
            at = [at[0] + lean.cos() * 0.032, at[1] + lean.sin() * 0.032];
            branch.push(at);
        }
        sheet.trace(&taper(&branch, 0.004));
    }
    sheet
}

/// Rust that eats in from its spots: ragged patches full of small holes,
/// their edges breaking up into crumbs.
fn rust(number: u32) -> Drawing {
    let seed = 45_000 + number * 700;
    let scale = HEIGHT as f32;
    let noise = |x: f32, y: f32, fine: f32, n: u32| cloudy(x * fine, y * fine, seed + n);
    // How far inside a patch each texel is.
    let deep: Vec<f32> = (0..HEIGHT * HEIGHT)
        .map(|at| {
            let x = ((at % HEIGHT) as f32 + 0.5) / scale;
            let y = ((at / HEIGHT) as f32 + 0.5) / scale;
            let away = ((x - 0.5).hypot(y - 0.5) / 0.49).min(1.0);
            let rough = noise(x, y, 4.5, 0) * 0.5
                + noise(x, y, 10.0, 1) * 0.28
                + noise(x, y, 24.0, 2) * 0.22;
            // Never quite closed.
            ((rough - 0.4 - away.powi(3) * 0.3) / 0.3).min(0.72) * f32::from(away < 1.0)
        })
        .collect();
    let mut sheet = Drawing::new(HEIGHT, 1);
    sheet.lay([0.0, 0.0], [0.998, 0.998], true, |x, y| {
        let deep = deep[(y * scale) as usize * HEIGHT + (x * scale) as usize];
        deep > 0.0 && noise(x, y, 62.0, 3) * 0.65 + noise(x, y, 110.0, 4) * 0.35 > 1.0 - deep
    });
    sheet
}

/// Bark: long plates between deep furrows that part and meet, their
/// faces lined, and a knot. The stroke goes along the trunk.
fn bark() -> Drawing {
    const ROWS: u32 = 7;
    let mut sheet = Drawing::new(HEIGHT, 3);
    let long = sheet.long();
    let pitch = 1.0 / ROWS as f32;
    let knot = [1.62, 0.47];
    // How far a line gives way to the knot.
    let part = |x: f32, y: f32| {
        let near = (-((x - knot[0]) / 0.24).powi(2)).exp();
        let side = if y < knot[1] { -1.0 } else { 1.0 };
        side * near * 0.13 * (1.0 - ((y - knot[1]).abs() / 0.5)).max(0.0)
    };
    let wave = |x: f32, seed: u32| {
        let turn = TAU / long;
        (x * turn * 2.0 + chance(seed) * 6.0).sin() * 0.022
            + (x * turn * 5.0 + chance(seed + 1) * 6.0).sin() * 0.013
    };
    for row in 0..=ROWS {
        let y = row as f32 * pitch;
        // The furrow in pieces: each swells in its middle and leans over
        // to the next one.
        let pieces = 5 + row % 2;
        let each = long / pieces as f32;
        for piece in 0..pieces {
            let n = 60_000 + row * 200 + piece * 12;
            let from = (piece as f32 + sway(n) * 0.18) * each + row as f32 * 0.21;
            let run = each * (1.12 + chance(n + 1) * 0.35);
            let lean = sway(n + 2) * pitch * 0.55;
            let deep = 0.013 + chance(n + 3) * 0.02;
            let line: Vec<(At, f32)> = (0..=40)
                .map(|k| {
                    let t = k as f32 / 40.0;
                    let x = from + run * t;
                    let base = y + wave(x, 70 + row) + lean * (t - 0.5) * 2.0;
                    let ragged = sway(n * 40 + k) * 0.0035;
                    let swell = (t * std::f32::consts::PI).sin().max(0.0);
                    let wide = deep * swell * (1.0 + sway(n * 40 + k + 7) * 0.3) + 0.002;
                    ([x, (base + part(x, base) + ragged).clamp(0.01, 0.99)], wide)
                })
                .collect();
            sheet.trace(&line);
        }
        // Fine lines on the plate's face.
        if row < ROWS {
            for mark in 0..26 {
                let n = 63_000 + row * 300 + mark * 5;
                let from = chance(n) * long;
                let run = 0.08 + chance(n + 1) * 0.2;
                let at = y + pitch * (0.2 + 0.6 * chance(n + 2));
                let line: Vec<(At, f32)> = (0..=10)
                    .map(|k| {
                        let t = k as f32 / 10.0;
                        let x = from + run * t;
                        let base = at + wave(x, 70 + row);
                        let wide = 0.0055 * (t * std::f32::consts::PI).sin() + 0.0006;
                        ([x, (base + part(x, base)).clamp(0.01, 0.99)], wide)
                    })
                    .collect();
                sheet.trace(&line);
            }
            // Cracks across the plate.
            for mark in 0..5 {
                let n = 66_000 + row * 40 + mark * 4;
                let x = (mark as f32 + chance(n)) * long / 5.0;
                let top = y + pitch * 0.12 + wave(x, 70 + row);
                let line = [
                    [x, top + part(x, top)],
                    [x + sway(n + 1) * 0.03, top + pitch * 0.35 + part(x, top)],
                    [x + sway(n + 2) * 0.03, top + pitch * 0.7 + part(x, top)],
                ];
                sheet.pen(&line, 0.008, 0.2, n);
            }
        }
    }
    // The knot, rings about a dark eye.
    for ring in 0..4 {
        let n = 68_000 + ring * 30;
        let size = 0.022 + ring as f32 * 0.026;
        let line: Vec<(At, f32)> = (0..=36)
            .map(|k| {
                let turn = k as f32 / 36.0 * TAU + ring as f32 * 1.7;
                let off = 1.0 + (turn * 3.0 + ring as f32).sin() * 0.06;
                let wide = 0.007 + 0.007 * (turn * 1.5 + chance(n) * 6.0).sin().abs();
                (
                    [
                        knot[0] + turn.cos() * size * 1.7 * off,
                        knot[1] + turn.sin() * size * off,
                    ],
                    if ring == 0 { 0.022 } else { wide },
                )
            })
            .collect();
        sheet.trace(&line);
    }
    sheet
}

/// Coarse woven cloth: threads over and under each other, each with the
/// turn of its fibres on it.
fn cloth() -> Drawing {
    const ROWS: u32 = 8;
    let mut sheet = Drawing::new(HEIGHT, 2);
    let cell = 1.0 / ROWS as f32;
    // The gaps between the threads are dark.
    sheet.area(&[[0.0, 0.0], [2.0, 0.0], [2.0, 1.0], [0.0, 1.0]], true);
    for row in 0..ROWS {
        for column in 0..2 * ROWS {
            let n = 70_000 + row * 400 + column * 20;
            let middle = [
                (column as f32 + 0.5) * cell + sway(n) * cell * 0.03,
                (row as f32 + 0.5) * cell + sway(n + 1) * cell * 0.03,
            ];
            let across = (row + column) % 2 == 0;
            // A thread's visible part: a cushion longer than it is wide.
            let place = |along: f32, side: f32| {
                let (a, s) = (along * cell * 0.66, side * cell * 0.4);
                if across {
                    [middle[0] + a, middle[1] + s]
                } else {
                    [middle[0] - s, middle[1] + a]
                }
            };
            let rim: Vec<At> = (0..28)
                .map(|k| {
                    let turn = k as f32 / 28.0 * TAU;
                    let round = |v: f32| v.signum() * v.abs().powf(0.6);
                    place(round(turn.cos()), round(turn.sin()))
                })
                .collect();
            sheet.area(&rim, false);
            let mut line: Vec<(At, f32)> = rim
                .iter()
                .enumerate()
                .map(|(k, &at)| (at, 0.0095 + 0.003 * sway(n + 3 + k as u32 % 5)))
                .collect();
            line.push(line[0]);
            sheet.trace(&line);
            for fibre in 0..3 {
                let from = -0.55 + fibre as f32 * 0.42 + sway(n + 8 + fibre) * 0.06;
                sheet.pen(
                    &[place(from, 0.62), place(from + 0.26, -0.55)],
                    0.008,
                    0.25,
                    n + 12 + fibre,
                );
            }
        }
    }
    sheet
}
