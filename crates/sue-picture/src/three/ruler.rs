//! Perspective rulers aligned to the axes of the object in the 3D
//! layer. No mesh, pixels or depth buffer are needed to find them.

use super::{Camera, Placement, View3D, dot};
use crate::rulers::Perspective;

impl View3D {
    /// A snapshot of the camera's perspective, in layer pixels.
    /// Horizontal axes come first so the ruler has the correct eye
    /// level. A turned object has its own horizon.
    #[must_use]
    pub fn perspective_ruler(&self, size: [u32; 2], place: &Placement) -> Option<Perspective> {
        if size.contains(&0) {
            return None;
        }
        // Vanishing points depend on direction and lens, never on a
        // camera's position or how the object is framed. Use the same
        // effective lens (including Manga Perspective) as the renderer.
        let view = Self { shrink: 1, ..*self };
        let camera = Camera::new(&view, size, ([0.0; 3], 2.0));
        let rotation = place.matrix();
        let axes = [0, 2, 1].map(|axis| {
            let v = rotation.map(|row| row[axis]);
            [
                dot(v, camera.right),
                dot(v, camera.up),
                dot(v, camera.forward),
            ]
        });
        if !axes.iter().flatten().all(|x| x.is_finite()) || !camera.focal.is_finite() {
            return None;
        }
        // A head-on view has one vanishing point. With the vertical
        // parallel to the screen, the existing two-point ruler supplies
        // the vertical direction perpendicular to the horizon.
        let parallel = axes.map(|v| v[2].abs() < 1.0e-5);
        let center = camera.size.map(|side| side * 0.5);
        if parallel[2]
            && (parallel[0] || parallel[1])
            && (axes[2][0].abs() < 1.0e-5 || axes[2][1].abs() < 1.0e-5)
        {
            return Some(Perspective {
                points: vec![center],
            });
        }
        // A tilted, face-on view can have a horizontal point at
        // infinity. Store its direction on the same horizon as a distant
        // point so the ordinary editable ruler and saved format work.
        // Keep the nearer end first to limit cancellation in eye_level.
        let extent = camera.size[0].max(camera.size[1]);
        let across = if axes[0][2].abs() >= axes[1][2].abs() {
            [0, 1]
        } else {
            [1, 0]
        };
        let mut points = Vec::with_capacity(3);
        for i in across.into_iter().chain((!parallel[2]).then_some(2)) {
            let c = axes[i];
            let point = if parallel[i] {
                let [x, y] = if parallel[0] && parallel[1] {
                    center
                } else {
                    points[0]
                };
                // From a steep top or bottom view the horizon itself
                // may be many pages away. Base the proxy distance on
                // that offset too, or parallel edges lean toward it.
                let far = extent.max((x - center[0]).abs()).max((y - center[1]).abs()) * 8192.;
                [x + c[0] * far, y - c[1] * far]
            } else {
                let [x, y, _] = camera.screen(c);
                [x, y]
            };
            if !point.iter().all(|n| n.is_finite()) {
                return None;
            }
            points.push(point);
        }
        Some(Perspective { points })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(view: View3D, place: Placement, count: usize) {
        let size = [128, 96];
        let camera = Camera::new(&view, size, ([0.0; 3], 2.0));
        let ruler = view.perspective_ruler(size, &place).unwrap();
        assert_eq!(ruler.points.len(), count);
        assert_eq!(
            Perspective::from_text(&ruler.to_text()),
            Some(ruler.clone())
        );
        let start = [0.19, -0.12, 0.35];
        let a = camera.project(place.apply(start)).unwrap();
        for axis in 0..3 {
            let mut end = start;
            end[axis] += 0.4;
            let b = camera.project(place.apply(end)).unwrap();
            let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
            let length = dx.hypot(dy);
            assert!(
                ruler
                    .directions(a)
                    .iter()
                    .any(|[x, y]| { (x * dy - y * dx).abs() <= 0.001 * length + 1.0e-4 }),
                "axis {axis} of {view:?} should snap to the rendered edge"
            );
        }
    }

    #[test]
    fn the_ruler_matches_projected_edges_in_each_camera_preset() {
        for preset in 0..6 {
            check(
                View3D::default().preset(preset),
                Placement::default(),
                if preset < 4 { 1 } else { 3 },
            );
        }
        check(
            View3D {
                pitch: 0.0,
                ..View3D::default()
            },
            Placement::default(),
            2,
        );
        check(View3D::default(), Placement::default(), 3);
        for pitch in [-89.99, 89.99] {
            check(
                View3D {
                    pitch,
                    yaw: 0.,
                    ..View3D::default()
                },
                Placement::default(),
                3,
            );
        }
        assert!(
            View3D::default()
                .perspective_ruler([0, 96], &Placement::default())
                .is_none()
        );
    }

    #[test]
    fn the_ruler_follows_a_turned_object_and_the_manga_lens() {
        let place = Placement {
            turn: [-16.0, 12.0, 28.0],
            ..Placement::default()
        };
        let view = View3D {
            manga: 0.85,
            pan: [0.13, -0.07],
            ..View3D::default()
        };
        check(view, place, 3);
        let ruler = view.perspective_ruler([128, 96], &place);
        let base = View3D {
            pan: [0.; 2],
            shrink: 4,
            ..view
        };
        assert_eq!(ruler, base.perspective_ruler([128, 96], &place));
        assert_ne!(
            ruler,
            View3D::default().perspective_ruler([128, 96], &place)
        );
    }
}
