//! Tips for comic pages and backgrounds: hatching, plants, weather, ink
//! splatter, a plait and a zipper. Each is drawn here from its geometry.

use std::f32::consts::{PI, TAU};

use super::{Inside, drawn, to_segment};
use crate::brush::TipShape;

/// The shapes with a clear edge.
const SHAPES: [(&str, Inside); 10] = [
    ("Hatching", hatching),
    ("Gauze", gauze),
    ("Rope hatching", rope_hatching),
    ("Grass", grass),
    ("Foliage", foliage),
    ("Vine", vine),
    ("Rain", rain),
    ("Splatter", splatter),
    ("Braid", braid),
    ("Zipper", zipper),
];

/// Every tip's name and how it is drawn: fine lines need more samples than
/// a star does.
pub(super) fn tips() -> impl Iterator<Item = (&'static str, impl FnOnce() -> TipShape + Send)> {
    const SIDE: u32 = 160;
    let names = SHAPES.iter().map(|&(name, inside)| (name, Some(inside)));
    names.chain([("Cloud", None)]).map(|(name, inside)| {
        let draw = move || match inside {
            Some(inside) => drawn(name, inside, SIDE),
            None => TipShape {
                name: name.to_owned(),
                side: SIDE,
                long: 1,
                cover: cloud(SIDE),
                colors: None,
                opaque_rgba: None,
            },
        };
        (name, draw)
    })
}

/// A number from 0 to 1 that is always the same for `n`.
pub(super) fn chance(n: u32) -> f32 {
    let mixed = (n + 1).wrapping_mul(0x9E37_79B9);
    let mixed = (mixed ^ (mixed >> 16)).wrapping_mul(0x85EB_CA6B);
    let mixed = (mixed ^ (mixed >> 13)).wrapping_mul(0xC2B2_AE35);
    (mixed ^ (mixed >> 16)) as f32 / u32::MAX as f32
}

/// `(u, v)` seen from `(x, y)` with its x axis turned to `angle`.
fn turned(u: f32, v: f32, (x, y): (f32, f32), angle: f32) -> (f32, f32) {
    let (sin, cos) = angle.sin_cos();
    let (dx, dy) = (u - x, v - y);
    (dx * cos + dy * sin, dy * cos - dx * sin)
}

// ----- Hatching -----------------------------------------------------------------------

/// A patch of pen lines side by side, each of its own length and thin at
/// its ends.
fn hatching(u: f32, v: f32) -> bool {
    (0..7_u32).any(|line| {
        let across = -0.78 + line as f32 * 0.26 + (chance(line) - 0.5) * 0.05;
        let middle = (chance(line + 40) - 0.5) * 0.12;
        let half = 0.84 - chance(line + 20) * 0.14;
        let along = ((u - middle) / half).abs();
        along < 1.0 && (v - across).abs() < 0.034 * (1.0 - along * along).sqrt()
    })
}

/// Two patches of lines across each other.
fn gauze(u: f32, v: f32) -> bool {
    hatching(u, v) || hatching(v, -u)
}

/// Patches that lean one way and the other along the line, as a rope's
/// strands.
fn rope_hatching(u: f32, v: f32) -> bool {
    let lean = if u < 0.0 { v } else { -v };
    let place = (u + lean * 0.32) * 5.0;
    let line = place.floor();
    let long = 0.86 - chance((line as i32 + 90) as u32) * 0.2;
    let thin = 0.17 * (1.0 - (v / long).powi(2)).max(0.0).sqrt();
    v.abs() < long && (place - line - 0.5).abs() < thin
}

// ----- Plants -------------------------------------------------------------------------

/// A tuft: blades from one root line that bend outward and end in points.
fn grass(u: f32, v: f32) -> bool {
    const ROOT: f32 = 0.95;
    (0..11_u32).any(|blade| {
        let side = blade as f32 / 5.0 - 1.0;
        let root = side * 0.42 + (chance(blade) - 0.5) * 0.12;
        let tip = root + side * 0.42 + (chance(blade + 30) - 0.5) * 0.3;
        let high = -0.92 + side.abs() * 0.7 + chance(blade + 60) * 0.4;
        let up = (v - ROOT) / (high - ROOT);
        (0.0..=1.0).contains(&up)
            && (u - root - (tip - root) * up * up).abs() < 0.052 * (1.0 - up) + 0.004
    })
}

/// A pointed leaf of half length `long` around the origin, along x.
fn blade(x: f32, y: f32, long: f32) -> bool {
    let along = x / long;
    along.abs() < 1.0 && y.abs() < long * 0.5 * (1.0 - along * along)
}

/// Leaves about a twig, for bushes and the crowns of trees.
fn foliage(u: f32, v: f32) -> bool {
    (0..17_u32).any(|leaf| {
        let angle = leaf as f32 * 2.4 + chance(leaf) * 0.6;
        let away = 0.1 + (leaf as f32 / 17.0).sqrt() * 0.6;
        let at = (angle.cos() * away, angle.sin() * away);
        let lean = angle + (chance(leaf + 20) - 0.5) * 1.6;
        let (x, y) = turned(u, v, at, lean);
        // The rib stays open, so a leaf over another one still reads.
        blade(x, y, 0.2 + chance(leaf + 50) * 0.09) && !(y.abs() < 0.009 && x.abs() < 0.15)
    })
}

/// A stem that winds along the line, with a leaf on either side.
fn vine(u: f32, v: f32) -> bool {
    let stem = |at: f32| (at * PI).sin() * 0.2;
    let slope = (u * PI).cos() * 0.2 * PI;
    if (v - stem(u)).abs() < 0.045 * (1.0 + slope * slope).sqrt() {
        return true;
    }
    [(-0.62_f32, -1.0_f32), (0.38, 1.0)]
        .iter()
        .any(|(at, side)| {
            let long = 0.3;
            let lean = side * 0.95;
            let root = (*at, stem(*at));
            let middle = (root.0 + lean.cos() * long, root.1 + lean.sin() * long);
            let (x, y) = turned(u, v, middle, lean);
            blade(x, y, long) && !(y.abs() < 0.018 && x < long * 0.4)
        })
}

// ----- Weather and ink ----------------------------------------------------------------

/// Streaks that fall a little aslant, thin at both ends.
fn rain(u: f32, v: f32) -> bool {
    (0..2_u32).any(|streak| {
        let x = streak as f32 * 0.9 - 0.45 + (chance(streak) - 0.5) * 0.5;
        let half = 0.32 + chance(streak + 10) * 0.4;
        let y = (chance(streak + 20) - 0.5) * 2.0 * (0.96 - half);
        let along = ((v - y) / half).abs();
        along < 1.0 && (u - x + (v - y) * 0.16).abs() < 0.02 * (1.0 - along * along)
    })
}

/// A blot with drops thrown out of it.
fn splatter(u: f32, v: f32) -> bool {
    let (r, angle) = (u.hypot(v), v.atan2(u));
    // The rim waves slowly, never evenly.
    let edge = 0.3 + (angle * 2.0 + 0.7).sin() * 0.035 + (angle * 3.0 + 2.0).cos() * 0.03;
    r < edge
        || (0..26_u32).any(|drop| {
            let way = chance(drop) * TAU;
            let away = 0.3 + chance(drop + 30) * 0.6;
            let size = 0.02 + chance(drop + 60).powi(3) * 0.12 * (1.15 - away);
            let at = (way.cos() * away, way.sin() * away);
            // A drop is drawn out along the way it flew.
            let from = (way.cos() * (away - size), way.sin() * (away - size));
            to_segment(u, v, from, at) < size
        })
}

/// A soft heap of vapour: round, its edge and body broken by noise.
fn cloud(side: u32) -> Vec<f32> {
    let at = |x: i32, y: i32| chance((x + 64) as u32 * 131 + (y + 64) as u32 * 7919 + 5);
    let noise = |x: f32, y: f32| {
        let (left, top) = (x.floor(), y.floor());
        let ease = |t: f32| t * t * (3.0 - 2.0 * t);
        let (fx, fy) = (ease(x - left), ease(y - top));
        let (left, top) = (left as i32, top as i32);
        let row = |y: i32| at(left, y) * (1.0 - fx) + at(left + 1, y) * fx;
        row(top) * (1.0 - fy) + row(top + 1) * fy
    };
    (0..side * side)
        .map(|index| {
            let place = |n: u32| (n as f32 + 0.5) / side as f32 * 2.0 - 1.0;
            let (u, v) = (place(index % side), place(index / side));
            let body = noise(u * 3.0, v * 3.0) * 0.6
                + noise(u * 6.0 + 9.0, v * 6.0) * 0.28
                + noise(u * 12.0, v * 12.0 + 9.0) * 0.12;
            let near = (1.0 - u.hypot(v)).max(0.0);
            let dense = (near * 1.7 + body - 0.72).clamp(0.0, 1.0) * (near * 4.0).min(1.0);
            dense * dense * (3.0 - 2.0 * dense)
        })
        .collect()
}

// ----- Clothing and hair --------------------------------------------------------------

/// A plait: locks from either side, each over the one before, drawn as
/// outlines with a few strands of hair.
fn braid(u: f32, v: f32) -> bool {
    // One repeat is two locks long, so the locks around it are counted too.
    (-3..=3_i32)
        .rev()
        .find_map(|lock| {
            let side = if lock.rem_euclid(2) == 0 { -1.0 } else { 1.0 };
            let middle = (lock as f32 - 0.5, side * 0.26);
            let (x, y) = turned(u, v, middle, -side * 0.5);
            let round = (x / 1.05).powi(2) + (y / 0.6).powi(2);
            (round < 1.0).then(|| {
                // Strands bend with the lock and stop before its ends.
                let strand = [-0.3_f32, -0.05, 0.2]
                    .iter()
                    .any(|at| (y - at * (1.0 - (x / 1.05).powi(2))).abs() < 0.014 && x.abs() < 0.6);
                round > 0.86 || strand
            })
        })
        .unwrap_or(false)
}

/// Teeth from either side that meet in the middle, between two seams.
fn zipper(u: f32, v: f32) -> bool {
    let tooth = |middle: f32, side: f32| {
        let (x, y) = ((u - middle).abs(), v * side);
        // The head of a tooth is wider than its foot.
        (-0.1..0.42).contains(&y) && x < if y < 0.14 { 0.36 } else { 0.22 }
    };
    tooth(-0.5, 1.0)
        || tooth(0.5, -1.0)
        || (0.62..0.68).contains(&v.abs())
        || ((v.abs() - 0.84).abs() < 0.03 && u.abs() < 0.6)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scenery_tips_have_a_shape_and_bands_join() {
        for (name, draw) in tips() {
            let tip = draw();
            let inked = tip.cover.iter().filter(|cover| **cover > 0.3).count();
            let share = inked as f32 / tip.cover.len() as f32;
            assert!((0.01..0.7).contains(&share), "{name}: {share}");
        }
        // A band's end meets its beginning.
        for (name, band) in [
            ("Vine", vine as Inside),
            ("Braid", braid),
            ("Zipper", zipper),
        ] {
            let edge =
                |u: f32| -> Vec<bool> { (-99..=99).map(|v| band(u, v as f32 / 100.0)).collect() };
            let (first, last) = (edge(-0.9999), edge(0.9999));
            let apart = first.iter().zip(&last).filter(|(a, b)| a != b).count();
            assert!(apart <= 6, "{name}: {apart}");
        }
    }
}
