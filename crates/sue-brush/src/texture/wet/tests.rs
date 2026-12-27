use crate::paint::{PaperChoice, TextureChoice};
use crate::texture::{DryMedium, Paper, StrokeTexture, TextureMode, TextureSettings};
use std::sync::Arc;

fn choice(name: &str, scale: f32) -> TextureChoice {
    TextureChoice {
        paper: PaperChoice::Builtin(name.to_owned()),
        settings: TextureSettings {
            mode: TextureMode::Subtract,
            vary_stroke: true,
            wet_deposit: true,
            follow_size: true,
            scale,
            ..Default::default()
        },
    }
}

/// Sample widely across the sheet, on both sides of the layer origin.
fn sample(f: impl Fn(f32, f32) -> f32) -> Vec<f32> {
    (0..4096)
        .map(|i| {
            f(
                (i * 173 % 1907) as f32 - 951.5,
                (i * 12323 % 521) as f32 - 260.5,
            )
        })
        .collect()
}

fn correlation(a: &[f32], b: &[f32]) -> f32 {
    let mean = |v: &[f32]| v.iter().sum::<f32>() / v.len() as f32;
    let (ma, mb) = (mean(a), mean(b));
    let (mut aa, mut ab, mut bb) = (0., 0., 0.);
    for (&x, &y) in a.iter().zip(b) {
        let (x, y) = (x - ma, y - mb);
        aa += x * x;
        ab += x * y;
        bb += y * y;
    }
    ab / (aa * bb).sqrt()
}

fn difference(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| (x - y).abs()).sum::<f32>() / a.len() as f32
}

#[test]
fn changing_the_wash_preserves_the_sheet_without_repeating_its_tile() {
    for (name, scale) in [("cold-press", 1.5), ("canvas", 1.), ("canvas", 1.5)] {
        let paper = Arc::new(Paper::builtin(name).unwrap());
        let choice = choice(name, scale);
        let mut fine = 0.;
        for diameter in [3., 14., 60., 384.] {
            let prepare = |seed| StrokeTexture::new(Arc::clone(&paper), &choice, diameter, seed);
            let (first, other, replay) = (prepare(101), prepare(307), prepare(101));
            let (a, b, again) = (first.texture(), other.texture(), replay.texture());
            let at = |dx: f32, dy: f32| sample(|x, y| a.height([x + dx, y + dy]));
            let reference = at(0., 0.);
            assert!(reference == sample(|x, y| again.height([x, y])));
            let second = sample(|x, y| b.height([x, y]));
            let fresh = difference(&reference, &second);
            let common = correlation(&reference, &second);
            // A field of unrelated pixels has little adjacent correlation.
            let adjacent = correlation(&reference, &at(1., 0.));
            let mut repeat = 0.0_f32;
            for lag in [256., 384., 256. * choice.settings.scale_at(diameter)] {
                for shifted in [at(lag, 0.), at(0., lag)] {
                    repeat = repeat.max(correlation(&reference, &shifted).abs());
                }
            }
            // Merely rotating a single tiled field would hide its repeat
            // from the axis-aligned probes above. Check the transformed
            // period of each band in its own two directions as well.
            let wash = a.wash.unwrap();
            for band in [&wash.relief, &wash.body, &wash.fine] {
                for [x, y] in [band.u, band.v] {
                    let period = 256. * scale / (x * x + y * y);
                    let shifted = at(period * x, period * y);
                    assert!(correlation(&reference, &shifted).abs() < 0.65);
                }
            }
            // Subtracting two strokes removes the fixed relief. Normalize
            // by their difference so increased opacity alone cannot pass.
            let pigment = |dx: f32| sample(|x, y| a.height([x + dx, y]) - b.height([x + dx, y]));
            let change = difference(&pigment(0.), &pigment(8.)) / fresh;
            eprintln!(
                "{name} scale {scale} at {diameter}px, deposit {fresh:.3}, sheet {common:.3}, adjacent {adjacent:.3}, repeat {repeat:.3}, change {change:.3}"
            );
            assert!(fresh > 0.055 && (0.08..0.68).contains(&common));
            assert!(adjacent > 0.72 && repeat < 0.30);
            if diameter == 3. {
                fine = change;
            } else if diameter == 384. {
                assert!(change < 0.80 * fine);
            }
        }
    }
}

#[test]
fn rotation_density_and_dab_controls_apply_to_the_same_deposit() {
    for name in ["cold-press", "canvas"] {
        let paper = Arc::new(Paper::builtin(name).unwrap());
        let mut choice = choice(name, 1.5);
        choice.settings.follow_size = false;
        let plain = StrokeTexture::new(Arc::clone(&paper), &choice, 3., 29);
        choice.settings.rotation = 90.;
        choice.settings.per_dab = true;
        let turned = StrokeTexture::new(Arc::clone(&paper), &choice, 384., 29);
        assert!(!plain.per_dab() && turned.per_dab());
        choice.settings.invert = true;
        let inverse = StrokeTexture::new(paper, &choice, 384., 29);
        for i in -384..384 {
            let x = i as f32 + 0.5;
            let p = [x, 17.5];
            let t = turned.texture();
            let h = plain.texture().height([17.5, -x]);
            assert_eq!(h, t.height(p));
            assert!((h + inverse.texture().height(p) - 1.).abs() < 1.0e-5);
            assert_eq!(t.apply_with(0.8, p, 0.), 0.8);
            assert_eq!(t.apply(0., p), 0.);
            assert!((t.apply_with(1., p, 0.5) - (0.5 + 0.5 * h)).abs() < 1.0e-5);
        }
    }
}

#[test]
fn fixed_sheets_dry_media_and_picture_papers_keep_their_previous_coordinates() {
    for name in ["cold-press", "canvas"] {
        let paper = Arc::new(Paper::builtin(name).unwrap());
        for (vary, wet, picture, dry) in [
            (false, true, false, None),
            (true, false, false, None),
            (false, true, true, None),
            (true, true, true, None),
            (true, true, false, Some(DryMedium::Pastel)),
        ] {
            let mut choice = choice(name, 1.);
            choice.settings.vary_stroke = vary;
            choice.settings.wet_deposit = wet;
            if picture {
                choice.paper = PaperChoice::Picture([37; 32]);
            }
            let seed = 137;
            let stroke = StrokeTexture::for_medium(Arc::clone(&paper), &choice, 17., seed, dry);
            let inverse = 1. / choice.settings.scale_at(17.);
            let offset = |stream| {
                if vary {
                    crate::math::chance(seed, 0, stream) * 256.
                } else {
                    0.
                }
            };
            let (ox, oy) = (offset(0x6772_6169_6e78), offset(0x6772_6169_6e79));
            for x in -400..400 {
                let x = x as f32 + 0.5;
                let expected = paper.sample(x * inverse + ox, -12.5 * inverse + oy, inverse);
                assert_eq!(stroke.texture().height([x, -12.5]), (expected - 0.5) + 0.5);
            }
        }
    }
}
