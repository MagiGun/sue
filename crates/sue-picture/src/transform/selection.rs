//! Carry the lasso itself through the transform, including unpainted
//! areas, holes and feathered edges. Only the result needs a new mask.

use super::{Interpolation, Lattice, PieceLookup, Quad, Selection, cubic_weight, reach};
use crate::warp;

/// Map a picture-space selection from its original box through the same
/// quad or lattice as the lifted pixels. The mask stays on the canvas
/// even when the layer grows beyond it. An empty result deselects.
#[must_use]
pub fn map_selection(
    source: &Selection,
    [left, top, right, bottom]: [f32; 4],
    quad: &Quad,
    mesh: Option<&Lattice>,
    interpolation: Interpolation,
) -> Option<Selection> {
    let size @ [width, height] = source.size();
    let mut out = vec![0; source.mask().len()];
    if let Some(mesh) = mesh {
        let faces = warp::lattice_faces([mesh.columns, mesh.rows], &mesh.from, &mesh.to);
        for (from, to) in faces {
            warp::triangle_samples(size, &from, &to, |index, [x, y]| {
                // Mesh Transformation always uses smooth sampling.
                out[index] = coverage(source, x, y, Interpolation::Smooth);
            });
        }
    } else {
        let [x0, y0, x1, y1] = reach(quad, size)?;
        let w = right - left;
        let h = bottom - top;
        let lookup = PieceLookup::new(quad, [w as u32, h as u32])?;
        for y in y0..y1 {
            let row = y as usize * width as usize;
            for x in x0..x1 {
                if let Some([u, v]) = lookup.uv(f64::from(x) + 0.5, f64::from(y) + 0.5) {
                    let sx = (f64::from(left) + u * f64::from(w)) as f32;
                    let sy = (f64::from(top) + v * f64::from(h)) as f32;
                    out[row + x as usize] = coverage(source, sx, sy, interpolation);
                }
            }
        }
    }
    Selection::from_mask(width, height, out)
}

/// Sample one channel with the same centre convention and weights as
/// the RGBA interpolators. No temporary RGBA copy of the mask.
fn coverage(source: &Selection, x: f32, y: f32, interpolation: Interpolation) -> u8 {
    let read = |x: i64, y: i64| match (u32::try_from(x), u32::try_from(y)) {
        (Ok(x), Ok(y)) => source.at(x, y),
        _ => 0.0,
    };
    let (x0, y0) = ((x - 0.5).floor(), (y - 0.5).floor());
    let (fx, fy) = (x - 0.5 - x0, y - 0.5 - y0);
    let (ix, iy) = (x0 as i64, y0 as i64);
    let alpha = match interpolation {
        Interpolation::Nearest => read(x.floor() as i64, y.floor() as i64),
        Interpolation::Smooth => {
            read(ix, iy) * ((1.0 - fx) * (1.0 - fy))
                + read(ix + 1, iy) * (fx * (1.0 - fy))
                + read(ix, iy + 1) * ((1.0 - fx) * fy)
                + read(ix + 1, iy + 1) * (fx * fy)
        }
        Interpolation::Bicubic => {
            let mut sum = 0.0;
            for dy in -1..=2 {
                let wy = cubic_weight(fy - dy as f32);
                for dx in -1..=2 {
                    sum += read(ix + dx, iy + dy) * (cubic_weight(fx - dx as f32) * wy);
                }
            }
            sum
        }
    };
    (alpha.clamp(0.0, 1.0) * 255.0).round() as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn soft_mask_matches_the_rendered_alpha_for_a_perspective_quad_and_a_bent_mesh() {
        let alpha: Vec<u8> = (0..80).map(|i| ((i * 29) % 256) as u8).collect();
        let pixels: Vec<u8> = alpha.iter().flat_map(|a| [20, 40, 80, *a]).collect();
        let source = Selection::from_mask(10, 8, alpha).unwrap();
        let rect = [0., 0., 10., 8.];
        let quad = [[-1., 0.], [8.5, 1.], [10., 7.5], [1., 6.]];
        let compare = |expected: &[u8], moved: Selection| {
            for (rgba, coverage) in expected.as_chunks::<4>().0.iter().zip(moved.mask()) {
                assert!(rgba[3].abs_diff(*coverage) <= 1, "{rgba:?} vs {coverage}");
            }
        };
        for method in Interpolation::ALL {
            let rendered =
                crate::transform::place_with(&[0; 320], 10, 8, &pixels, [10, 8], &quad, method);
            compare(
                &rendered,
                map_selection(&source, rect, &quad, None, method).unwrap(),
            );
        }
        let mut mesh = Lattice::over(rect, 4, 3);
        assert!(mesh.drag(1, 1, [2.5, 2.]));
        assert!(mesh.drag(2, 2, [8., 10.]));
        compare(
            &mesh.apply(&pixels, 10, 8),
            map_selection(&source, rect, &quad, Some(&mesh), Interpolation::Nearest).unwrap(),
        );
    }

    #[test]
    fn a_layer_extended_to_the_left_can_lift_the_last_canvas_pixel() {
        let source = Selection::from_mask(3, 1, vec![0, 0, 101]).unwrap();
        let (rect, piece, rest) =
            crate::transform::lift_at(&[255; 20], 5, 1, Some(&source), [-2, 0]).unwrap();
        assert_eq!(rect, [4, 0, 5, 1]);
        assert_eq!(piece, [255, 255, 255, 101]);
        assert_eq!(rest[19], 154);
        assert!(
            crate::transform::lift_at(&[255; 20], 5, 1, Some(&source), [i64::MAX, 0]).is_none()
        );
    }
}
