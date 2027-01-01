//! Contact prints of loaded and spent brushes. When the tip turns with
//! the line, hairs run along x. A break across y then stays open as the
//! dabs overlap. The flat wash alone has a fixed angle and a wide x axis.

use crate::brush::TipShape;

/// How much of each point a tip prints.
type Print = fn(f32, f32) -> f32;

const TIPS: [(&str, Print); 7] = [
    ("Sue flat wash", flat_wash),
    ("Sue gouache filbert", filbert),
    ("Sue oil bristle", oil),
    ("Sue loaded hog", hog),
    ("Sue sumi point", sumi),
    ("Sue dry ink", dry_ink),
    ("Sue wet bamboo", bamboo),
];

/// Whether `name` is one of these tips.
pub(super) fn has(name: &str) -> bool {
    TIPS.iter().any(|(id, _)| *id == name)
}

pub(super) fn tip(name: &str) -> Option<TipShape> {
    let &(_, print) = TIPS.iter().find(|(id, _)| *id == name)?;
    const SIDE: u32 = 128;
    let coord = |i| (i as f32 + 0.5) * 2.0 / SIDE as f32 - 1.0;
    let mut cover = Vec::with_capacity((SIDE * SIDE) as usize);
    for y in 0..SIDE {
        for x in 0..SIDE {
            cover.push(print(coord(x), coord(y)));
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

/// Coverage from distance inside a lip. The narrowest transition still
/// spans more than a texel, even on an axis-aligned edge.
fn edge(inside: f32, width: f32) -> f32 {
    (0.5 + inside / width).clamp(0.0, 1.0)
}

/// A small V cut where adjacent bundles part at the end of a brush.
fn nick(y: f32, at: f32, radius: f32) -> f32 {
    (1.0 - (y - at).abs() / radius).max(0.0)
}

fn flat_wash(x: f32, y: f32) -> f32 {
    // A wide chisel with eased corners and a slightly bowed cutting lip.
    // The preset compresses y and sets the slant of the whole blade.
    let v = y + 0.11 * x + 0.06 * x * x;
    let split = 0.10 * nick(x, -0.66, 0.04) + 0.07 * nick(x, 0.39, 0.05);
    let face = (0.92 + 0.04 * v - x.abs())
        .min(0.75 + v)
        .min(0.82 - v - split)
        .min(1.56 - x.abs() - v.abs());
    edge(face, 0.08) * (0.93 + 0.07 * v - 0.06 * x).min(1.0)
}

fn filbert(x: f32, y: f32) -> f32 {
    // A square heel, rounded shoulders and a domed toe. Gouache fills
    // the spaces between the hairs almost all the way to their ends.
    let v = y + 0.08 * x;
    let arch = (1.0 - (v / 0.91).powi(2)).max(0.0).sqrt();
    let split = 0.08 * nick(v, -0.54, 0.03) + 0.04 * nick(v, 0.32, 0.05);
    let heel = x + 0.36 + 0.23 * arch - 0.13 * v;
    let toe = 0.90 * arch - 0.12 - x - split;
    edge(heel.min(toe).min(0.91 - v.abs()), 0.055) * (1.0 - 0.15 * v.powi(4))
}

/// Each tuft has a position across the brush, half-width, heel, toe
/// and load. Hairs fan out a little, narrowing as they leave the paper.
/// Taking the strongest contact keeps overlapping tufts from building
/// an opaque seam.
fn tufts(x: f32, y: f32, taper: f32, hairs: &[(f32, f32, f32, f32, f32)]) -> f32 {
    let mut paint = 0.0_f32;
    for &(at, radius, heel, toe, load) in hairs {
        if x <= heel || x >= toe {
            continue;
        }
        let t = (x - heel) / (toe - heel);
        // A tuft overhanging at one end also leans to that side.
        let lean = 0.09 * at + 0.14 * (toe + heel);
        let axis = at + lean * x + 0.037 * x * x;
        let offset = (y - axis).abs();
        let width = radius * (1.0 - taper * t * t);
        let side = edge(width - offset, 0.028);
        let slant = (y - axis) * (toe + heel);
        let ends = edge(
            (x - heel - slant).min(toe - x + slant) - 0.03 - 0.46 * offset,
            0.06,
        );
        let ridge = 1.0 - 0.18 * (offset / radius).min(1.0);
        paint = paint.max(side.min(ends) * ridge * load);
    }
    paint
}

fn oil(x: f32, y: f32) -> f32 {
    // A thin film joins the middle bundles. The outer ones still drag
    // separate ribbons of pigment.
    let film = 1.0 - ((x + 0.09 * y) / 0.56).powi(2) - (y / 0.69).powi(2);
    let strands = tufts(
        x,
        y,
        0.46,
        &[
            (-0.91, 0.018, -0.32, 0.22, 0.63),
            (-0.79, 0.060, -0.59, 0.46, 0.92),
            (-0.73, 0.026, -0.42, 0.58, 0.75),
            (-0.54, 0.125, -0.69, 0.51, 1.00),
            (-0.39, 0.060, -0.38, 0.74, 0.84),
            (-0.27, 0.093, -0.75, 0.64, 0.98),
            (-0.04, 0.157, -0.68, 0.83, 1.00),
            (0.09, 0.028, -0.81, 0.51, 0.80),
            (0.24, 0.094, -0.50, 0.73, 0.97),
            (0.39, 0.061, -0.61, 0.43, 0.92),
            (0.55, 0.100, -0.57, 0.57, 1.00),
            (0.60, 0.021, -0.34, 0.74, 0.73),
            (0.74, 0.047, -0.40, 0.38, 0.81),
            (0.86, 0.024, -0.46, 0.21, 0.55),
        ],
    );
    strands.max(0.82 * edge(film, 0.53) * (1.0 - 0.56 * y * y))
}

fn hog(x: f32, y: f32) -> f32 {
    // Stiff, square-ended tufts push a much deeper bank of paint. The
    // heel prints at a bevel and only the two outside tufts split off.
    let bank = (0.48 - (x + 0.17 * y).abs()).min(0.77 - y.abs());
    let strands = tufts(
        x,
        y,
        0.21,
        &[
            (-0.89, 0.053, -0.24, 0.53, 0.82),
            (-0.69, 0.143, -0.43, 0.72, 0.96),
            (-0.47, 0.117, -0.52, 0.54, 1.00),
            (-0.19, 0.188, -0.50, 0.64, 1.00),
            (0.08, 0.101, -0.57, 0.71, 1.00),
            (0.32, 0.176, -0.74, 0.45, 1.00),
            (0.59, 0.126, -0.69, 0.53, 0.97),
            (0.75, 0.070, -0.81, 0.26, 0.85),
            (0.90, 0.028, -0.54, 0.14, 0.72),
        ],
    );
    strands.max(0.94 * edge(bank, 0.07))
}

fn sumi(x: f32, y: f32) -> f32 {
    // Ink held at the heel feeds a single sweeping point. The taper
    // starts tangent to the belly and draws out to one fine hair.
    let t = ((x + 0.27) / 1.22).max(0.0);
    let v = y + 0.04 - 0.21 * t * t;
    let heel = 1.0 - ((x + 0.27).min(0.0) / 0.56).powi(2) - (v / 0.84).powi(2);
    let width = 0.84 * (1.0 - t * t * (2.7 - 1.7 * t));
    edge((0.30 * heel).min(width - v.abs()).min(0.96 - x), 0.036)
}

fn dry_ink(x: f32, y: f32) -> f32 {
    // A narrow saturated wick and a splay of dwindling, separated ends.
    tufts(
        x,
        y,
        0.91,
        &[
            (-0.88, 0.021, -0.26, 0.34, 0.39),
            (-0.74, 0.050, -0.50, 0.32, 0.96),
            (-0.69, 0.019, -0.42, 0.63, 0.75),
            (-0.56, 0.087, -0.71, 0.58, 0.94),
            (-0.46, 0.024, -0.62, 0.48, 0.89),
            (-0.28, 0.055, -0.62, 0.79, 0.93),
            (-0.15, 0.058, -0.70, 0.64, 0.95),
            (-0.01, 0.157, -0.78, 0.95, 1.00),
            (0.11, 0.025, -0.42, 0.85, 0.88),
            (0.31, 0.074, -0.73, 0.72, 0.99),
            (0.41, 0.027, -0.37, 0.67, 0.74),
            (0.61, 0.051, -0.56, 0.51, 0.94),
            (0.67, 0.020, -0.30, 0.22, 0.59),
            (0.79, 0.011, -0.51, 0.19, 0.64),
            (0.87, 0.020, -0.38, 0.07, 0.43),
        ],
    )
}

fn bamboo(x: f32, y: f32) -> f32 {
    // The side of a leaning brush. Dilute ink fans out from a dark,
    // oblique reservoir, with a second, shorter tongue of wet hairs.
    let u = x + 0.26 * y;
    let v = y - 0.13 * x * x;
    let heel = 0.58 + u - 0.39 * v * v;
    let toe = 0.73 - u - 0.76 * (v + 0.20).powi(2) - 0.24 * nick(v, 0.24, 0.09);
    let face = heel.min(toe).min(0.79 - v.abs());
    // Keep the dilute side loaded enough that edge pooling cannot
    // widen only the last dab when the pen lifts at speed.
    let ink = 0.84 - 0.32 * v + 0.07 * u;
    edge(face, 0.28) * ink.clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use sue_brush::raster::TipImage;

    #[test]
    fn prints_are_repeatable_distinct_masks_with_clear_margins() {
        let names = [
            "Sue flat wash",
            "Sue gouache filbert",
            "Sue oil bristle",
            "Sue loaded hog",
            "Sue sumi point",
            "Sue dry ink",
            "Sue wet bamboo",
        ];
        assert!(tip("Sue graphite point").is_none());
        let masks = names.map(|name| tip(name).unwrap());
        for (index, mask) in masks.iter().enumerate() {
            let name = names[index];
            assert_eq!(mask.name, name);
            assert!(mask.colors.is_none() && mask.opaque_rgba.is_none());
            assert!(mask == &tip(name).unwrap(), "{name} changed on replay");
            let n = mask.side as usize;
            assert_eq!(mask.cover.len(), n * n);
            let mut partial = 0;
            for (at, &a) in mask.cover.iter().enumerate() {
                assert!((0.0..=1.0).contains(&a), "{name} at {at}");
                if at % n == 0 || at % n == n - 1 || at / n == 0 || at / n == n - 1 {
                    assert_eq!(a, 0.0, "{name} clipped at {at}");
                }
                if (0.1..0.9).contains(&a) {
                    partial += 1;
                }
            }
            assert!(partial > 2 * n && mask.at(0.0, 0.0) > 0.65, "{name}");
            for other in &masks[..index] {
                let changed = mask
                    .cover
                    .iter()
                    .zip(&other.cover)
                    .filter(|&(a, b)| (*a > 0.5) != (*b > 0.5))
                    .count();
                assert!(changed > n * n / 12, "{name} resembles {}", other.name);
            }
        }
    }

    // The cross-section of overlapping, non-building dabs at a diameter
    // of 40 pixels with 5% spacing. Read the same mip levels as a stroke.
    fn tracks(name: &str) -> [f32; 40] {
        let mask = tip(name).unwrap();
        let side = mask.side as usize;
        let image = TipImage::from_texels(side, side, mask.cover).unwrap();
        let scale = side as f32 / 40.0;
        std::array::from_fn(|row| {
            let y = (row as f32 + 0.5) * scale;
            (0..40)
                .step_by(2)
                .map(|x| image.sample((x as f32 + 0.5) * scale, y, scale, false))
                .fold(0.0, f32::max)
        })
    }

    #[test]
    fn bristle_gaps_and_ink_load_survive_overlapping_dabs() {
        let dry = tracks("Sue dry ink");
        let stripes = dry.windows(2).filter(|a| a[0] < 0.5 && a[1] >= 0.5).count();
        assert!(stripes >= 4 && dry[20] > 0.9, "{dry:?}");
        let oil = tracks("Sue oil bristle");
        assert!(oil[8..32].iter().all(|&a| a > 0.7));
        assert!(oil[5..35].iter().any(|&a| a < 0.6));
        for name in ["Sue loaded hog", "Sue gouache filbert"] {
            assert!(tracks(name)[5..35].iter().all(|&a| a > 0.9), "{name}");
        }
        let wet = tracks("Sue wet bamboo");
        assert!(wet[10] > wet[29] + 0.25);
    }

    #[test]
    fn sumi_has_a_full_heel_and_a_single_swept_point() {
        let ink = tip("Sue sumi point").unwrap();
        assert!(ink.at(-0.27, -0.70) > 0.95 && ink.at(-0.27, 0.70) > 0.95);
        assert!(ink.at(0.80, 0.12) > 0.95);
        assert_eq!(ink.at(0.80, 0.0), 0.0);
        assert_eq!(ink.at(0.80, 0.25), 0.0);
    }
}
