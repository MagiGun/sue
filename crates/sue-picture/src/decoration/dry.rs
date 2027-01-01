//! Physical contacts for drawing and coloring. Geometry, loading and wear
//! move with the tool. The paper under them remains independent.

use crate::brush::TipShape;
use sue_brush::texture::Paper;

#[derive(Clone, Copy)]
enum Face {
    Lead,
    Stick,
    Wax,
    Soft,
    Chalk,
    Split,
    Scratched,
    Rough,
    Felt,
    Chisel,
    Wash,
    Mop,
}

const TIPS: [(&str, Face); 12] = [
    ("Sue fine lead", Face::Lead),
    ("Sue charcoal edge", Face::Stick),
    ("Sue worn wax", Face::Wax),
    ("Sue pastel side", Face::Soft),
    ("Sue chalk block", Face::Chalk),
    ("Sue grainy nib", Face::Split),
    ("Sue etched nib", Face::Scratched),
    ("Sue ragged nib", Face::Rough),
    ("Sue felt wedge", Face::Felt),
    ("Sue chisel", Face::Chisel),
    ("Sue round tuft", Face::Wash),
    ("Sue wash mop", Face::Mop),
];

fn smooth(x: f32) -> f32 {
    let u = x.clamp(0., 1.);
    u * u * (3. - 2. * u)
}

fn bevel(x: f32, y: f32, w: f32, h: f32, cut: f32) -> f32 {
    let (a, b) = (w - x.abs(), h - y.abs());
    a.min(b)
        .min((a + b - cut) * std::f32::consts::FRAC_1_SQRT_2)
}

// For tools following the path, x faces forward and y spans the stroke.
// 'grain' is a stationary chip in the contact, 'dust' the finer damage.
fn coverage(face: Face, x: f32, y: f32, grain: f32, dust: f32) -> f32 {
    let chip = grain * 0.20 + dust * 0.10;
    let a = x.abs();
    let b = y.abs();
    let (edge, softness, load) = match face {
        Face::Lead => {
            // A hard, narrow lead worn down on one side. A small shiny
            // bevel and a fine, chipped flat at its heel create a much
            // cleaner line than a wood pencil cut with a knife.
            let along = x + 0.23 * y;
            let face = (1. - 1.29 * x * x - 1.16 * y * y)
                .min(0.60 + along)
                .min(0.74 - 0.40 * x - 0.81 * y)
                .min(0.73 - x + 0.23 * y)
                .min(0.75 + y - 0.07 * x);
            let heel = smooth((-0.19 - along) * 3.3);
            (
                face + 0.45 * chip,
                0.075,
                0.98 - 0.15 * heel - 0.08 * y + grain * 0.20 + dust * 0.14,
            )
        }
        Face::Stick => {
            let flat =
                bevel(x + 0.26 * y, y - 0.07 * x, 0.68, 0.83, 0.16).min(0.80 - 0.56 * x - 0.81 * y);
            (
                flat + chip,
                0.155,
                0.92 - 0.21 * y + grain * 0.25 + dust * 0.26,
            )
        }
        Face::Wax => {
            let round = 1. - (1.02 * x * x + 1.2 * y * y);
            let face = round
                .min(0.67 + x - 0.10 * y)
                .min(0.80 - y - 0.17 * x)
                .min(0.74 + 0.48 * x + 0.80 * y);
            let polished = smooth((0.42 - y) * 1.4);
            (
                face + chip * 0.52,
                0.065,
                0.82 + 0.16 * polished + grain * 0.24 + dust * 0.17,
            )
        }
        Face::Soft => {
            let flat = bevel(x - 0.13 * y, y + 0.085 * x, 0.75 + 0.12 * y, 0.78, 0.22);
            (
                flat + chip * 0.81,
                0.32,
                0.9 + grain * 0.25 + dust * 0.18 - 0.16 * a + 0.14 * y,
            )
        }
        Face::Chalk => {
            let flat =
                bevel(x + 0.15 * y, y - 0.045 * x, 0.78, 0.83, 0.10).min(1.14 + x + 0.69 * y);
            let notch = smooth((0.115 - (y - 0.57).abs()) * 10.) * smooth((-x - 0.15) * 3.);
            (
                flat + chip - notch * 0.29,
                0.13,
                0.95 + 0.45 * grain + 0.36 * dust,
            )
        }
        Face::Split => {
            // A slightly splayed pair of tines. Enough ink bridges the
            // central slit that a small line never separates into two.
            let cup = 0.90 - b - 0.62 * (x - 0.09).powi(2);
            let split = smooth((0.083 - (y + 0.028 * x).abs()) * 15.);
            let tip = 0.85 - x - 0.18 * b - 0.35 * split;
            let heel = 0.74 + x - 0.52 * b;
            (
                cup.min(tip).min(heel) + 0.25 * chip,
                0.043,
                0.99 - 0.09 * split + 0.09 * grain,
            )
        }
        Face::Scratched => {
            let nib = (0.91 - (y - 0.11 * x).abs() - 0.58 * (x + 0.08).powi(2))
                .min(0.91 + x - 0.76 * b)
                .min(0.88 - x - 0.32 * b);
            let edge = smooth((b - 0.48) * 3.);
            (
                nib + chip * 0.48,
                0.088,
                1.0 - 0.15 * edge + grain * 0.16 + dust * 0.17,
            )
        }
        Face::Rough => {
            let flat = bevel(1.1 * x + 0.19 * y, y, 0.63, 0.80, 0.19);
            let nick = smooth((0.065 - (y + 0.64).abs()) * 19.);
            (
                flat + chip - 0.24 * nick,
                0.105,
                0.96 + 0.32 * grain + 0.25 * dust - 0.42 * nick,
            )
        }
        Face::Felt => {
            let toe = 1. - (0.86 * x * x + 1.05 * y * y);
            let flat = toe
                .min(0.75 + x - 0.17 * y)
                .min(0.85 - x - 0.14 * y)
                .min(0.87 - b);
            (flat + chip * 0.13, 0.10, 0.95 + 0.065 * x + grain * 0.10)
        }
        Face::Chisel => {
            let cut = bevel(x + 0.095 * y, y - 0.09 * x, 0.89, 0.86, 0.12);
            (cut + 0.045 * chip, 0.057, 0.97 - 0.04 * y + 0.045 * grain)
        }
        Face::Wash => {
            let belly = (1. - (x + 0.035).powi(2) - y * y * (1.11 + 0.34 * x))
                .min(0.89 + x - 0.27 * b)
                .min(0.95 - x - 0.49 * b);
            (
                belly + 0.32 * chip,
                0.126,
                0.94 + 0.13 * x - 0.12 * b + grain * 0.12,
            )
        }
        Face::Mop => {
            let tuft = 1. - (x - 0.11 * y).powi(2) * 1.62 - y * y * (1.22 + 0.26 * x);
            (tuft + chip, 0.32, 0.84 + 0.19 * x - 0.27 * b + grain * 0.18)
        }
    };
    smooth(0.5 + 0.5 * edge / softness) * load.clamp(0., 1.)
}

/// Whether `name` is one of these tips.
pub(super) fn has(name: &str) -> bool {
    TIPS.iter().any(|(id, _)| *id == name)
}

pub(super) fn tip(name: &str) -> Option<TipShape> {
    let &(_, face) = TIPS.iter().find(|(id, _)| *id == name)?;
    let grain = Paper::builtin("grain")?;
    let mean = grain.mean();
    const SIDE: u32 = 96;
    let mut cover = Vec::with_capacity((SIDE * SIDE) as usize);
    for row in 0..SIDE {
        for col in 0..SIDE {
            let (u, v) = (col as f32 + 0.5, row as f32 + 0.5);
            let chip = grain.sample(6. + u * 0.43, 80. + v * 0.53, 1.) - mean;
            let dust = grain.sample(177. + v, 37. + u, 1.) - mean;
            let x = 2. * u / SIDE as f32 - 1.;
            let y = 2. * v / SIDE as f32 - 1.;
            let fringe = smooth((1. - x.abs().max(y.abs())) * 20.);
            cover.push(coverage(face, x, y, chip, dust) * fringe);
        }
    }
    Some(TipShape {
        name: name.to_owned(),
        side: SIDE,
        long: 1,
        cover,
        colors: None,
        opaque_rgba: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dry_and_ink_contacts_have_independent_silhouettes_without_any_paper() {
        let mut masks: Vec<Vec<f32>> = vec![];
        for (name, _) in TIPS {
            let shape = tip(name).unwrap();
            let n = shape.side as usize;
            assert!(shape.cover.iter().all(|a| (0.0..=1.).contains(a)));
            let full = shape.cover.iter().filter(|a| **a > 0.45).count();
            assert!(full > n * n / 5 && full < n * n * 9 / 10, "{name} {full}");
            assert!(shape.cover[(n / 2) * n + n / 2] > 0.4, "{name}");
            let changed = |other: &[f32]| {
                shape
                    .cover
                    .iter()
                    .zip(other)
                    .filter(|(a, b)| (**a > 0.45) != (**b > 0.45))
                    .count()
            };
            let circle: Vec<_> = (0..n * n)
                .map(|i| {
                    let x = (i % n) as f32 + 0.5 - n as f32 / 2.;
                    let y = (i / n) as f32 + 0.5 - n as f32 / 2.;
                    if x * x + y * y < full as f32 / std::f32::consts::PI {
                        1.
                    } else {
                        0.
                    }
                })
                .collect();
            assert!(changed(&circle) > n * n / 22, "{name} looks round");
            assert!(
                masks.iter().all(|m| changed(m) > n * n / 30),
                "{name} duplicates a contact"
            );
            assert_eq!(shape, tip(name).unwrap());
            masks.push(shape.cover);
        }
    }
}
