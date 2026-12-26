//! Checks against the shipped mesh itself, before posing or projection.

use super::*;

#[test]
fn oversized_heads_clear_the_shoulders_and_keep_the_selected_ratio() {
    for build in Build::ALL {
        let plain = Body {
            build,
            ..Body::default()
        };
        let drawn = plain
            .with_slider("anime", 1.)
            .with_slider("head_length", -1.);
        for body in [plain, drawn] {
            for heads in [2., 3., 4., 5., 6., 7.5, 10.] {
                let (mut points, mut joints) = morphed(&body);
                let skin = &asset().skin;
                proportioned(&mut points, &mut joints, skin, Some(heads), 1.9);
                let top = points
                    .iter()
                    .map(|p| p[1])
                    .fold(f32::NEG_INFINITY, f32::max);
                let chin = points
                    .iter()
                    .zip(skin)
                    .filter(|(_, w)| follows(w, &HEAD_GROUP) > 0.95)
                    .map(|(p, _)| p[1])
                    .fold(f32::INFINITY, f32::min);
                let ratio = top / (top - chin);
                assert!((top - 1.9).abs() < 1e-4);
                assert!((ratio - heads).abs() < 0.05, "{build:?} {heads}: {ratio}");
                assert!(chin > joints[at::NECK][0][1], "{build:?} {heads}");
                assert_eq!(joints[at::NECK][1], joints[at::HEAD][0]);
                assert!(points.iter().flatten().all(|x| x.is_finite()));
            }
        }
    }
}
