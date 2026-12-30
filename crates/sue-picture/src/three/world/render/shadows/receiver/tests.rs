use super::*;
use crate::three::{View3D, dot, normalized};

#[test]
fn smooth_receiver_uses_geometric_depth_in_a_window_with_an_off_axis_camera() {
    for shrink in [1, 3] {
        let view = View3D {
            yaw: 28.,
            pitch: -17.,
            pan: [0.4, -0.17],
            shrink,
            ..world::home()
        };
        let camera = Camera::new(&view, [719, 401], ([0.; 3], 2.));
        let axes = Axes::new(normalized([0.3, -0.15, -1.]));
        let normal =
            [0, 1, 2].map(|i| camera.forward[i] + camera.right[i] * 0.8 - camera.up[i] * 0.6);
        // A 3 by 3 source window far from both the canvas and lens origins.
        let [w, h] = camera.size;
        let point = [(0.69 * w).floor() + 0.5, (0.32 * h).floor() + 0.5];
        let depth = (0..9)
            .map(|i| {
                let x = point[0] + (i % 3) as f32 - 1.;
                let y = point[1] + (i / 3) as f32 - 1.;
                let ray = [0, 1, 2].map(|k| {
                    camera.forward[k] + camera.right[k] * (x - 0.5 * w) / camera.focal
                        - camera.up[k] * (y - 0.5 * h) / camera.focal
                });
                4. / dot(ray, normal)
            })
            .collect();
        let mut buffers = Buffers {
            size: [3; 2],
            depth,
            // Deliberately unrelated shading normals.
            normal: vec![[0., 1., 0.]; 9],
            cover: vec![1.; 9],
            faint: vec![],
            light: Vec::new(),
            fog: Vec::new(),
            guide: Vec::new(),
            floor: Vec::new(),
            color: Vec::new(),
            region: [0, 0, 3, 3],
        };
        let cell = 0.013;
        let sample = |b: &Buffers| axes.model_slope(&camera, point, b, [1, 1], cell);
        let expected = axes.slope(normal, cell);
        for (actual, wanted) in sample(&buffers).into_iter().zip(expected) {
            assert!((actual - wanted).abs() < 5e-6, "{actual} vs {wanted}");
        }
        buffers.cover[3] = 0.75;
        assert_eq!(sample(&buffers), [0.; 2]);
        buffers.cover[3] = 1.;
        buffers.depth[5] += 1.;
        assert_eq!(sample(&buffers), [0.; 2]);
        // A flat face has an exact normal, even at a silhouette.
        buffers.cover.clear();
        buffers.normal[4] = normal;
        assert_eq!(sample(&buffers), expected);
    }
}

#[test]
fn parallel_light_has_no_finite_plane_slope() {
    let axes = Axes::new([0., 0., 1.]);
    for normal in [[1., 0., 0.], [0., -1., 1e-8], [0.; 3]] {
        assert_eq!(axes.slope(normal, 0.01), [0.; 2]);
    }
    assert_eq!(axes.slope([2., 1., 1.], 0.5), [1., -0.5]);
    assert_eq!(axes.slope([-2., -1., -1.], 0.5), [1., -0.5]);
}
