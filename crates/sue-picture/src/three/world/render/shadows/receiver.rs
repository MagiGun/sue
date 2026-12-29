//! Depth of a receiving surface under the light's filter.

use super::{Axes, Camera, EntityId, Shot};
use crate::three::{Buffers, world};

#[cfg(test)]
mod tests;

impl Axes {
    // In light coordinates a plane satisfies a*x + b*y + c*z = d.
    // Each cell moves by one world-space cell width in x or y. If the
    // light runs along the plane, no single depth exists for a given cell.
    fn slope(self, normal: [f32; 3], cell: f32) -> [f32; 2] {
        let [a, b, c] = self.project(normal);
        if c.abs() <= 1e-6 * a.abs().max(b.abs()) {
            return [0.; 2];
        }
        let slope = [-a / c * cell, -b / c * cell];
        if slope.iter().all(|z| z.is_finite()) {
            slope
        } else {
            [0.; 2]
        }
    }

    pub(super) fn plane_slope(self, shot: &Shot<'_>, id: EntityId, cell: f32) -> [f32; 2] {
        let normal = if world::faces_camera(shot.arena, shot.world, id) {
            shot.camera.forward
        } else if let Some(at) = shot.place(id) {
            at.matrix().map(|row| row[2])
        } else {
            return [0.; 2];
        };
        self.slope(normal, cell)
    }

    pub(super) fn model_slope(
        self,
        camera: &Camera,
        point: [f32; 2],
        buffers: &Buffers,
        [x, y]: [usize; 2],
        cell: f32,
    ) -> [f32; 2] {
        let [w, h] = buffers.size.map(|v| v as usize);
        let index = y * w + x;
        // Flat triangles have exact face normals. A coated surface can
        // have smooth normals and painted relief unrelated to its depth.
        if buffers.cover.is_empty() {
            return self.slope(buffers.normal[index], cell);
        }
        // Use only a fully covered, locally continuous patch. Silhouettes
        // and depth breaks keep the center comparison. The render window's
        // existing halo includes both neighbors at an internal tile edge.
        if x == 0 || y == 0 || x + 1 >= w || y + 1 >= h || buffers.cover[index] < 1. {
            return [0.; 2];
        }
        let delta = |stride: usize| {
            let (left, right) = (index - stride, index + stride);
            if buffers.cover[left] < 1. || buffers.cover[right] < 1. {
                return None;
            }
            relative_slope(
                buffers.depth[left],
                buffers.depth[index],
                buffers.depth[right],
            )
        };
        let (Some(u), Some(v)) = (delta(1), delta(w)) else {
            return [0.; 2];
        };
        self.slope(tangent(camera, point, [u, v]), cell)
    }
}

// Inverse axial depth q is linear across a projected triangle. Its
// derivative divided by q at the center is (left - right)/(left + right).
// Reject a depth step instead of continuing one face through another.
fn relative_slope(left: f32, center: f32, right: f32) -> Option<f32> {
    let slope = (left - right) / (left + right);
    let residual = (left - center - slope * left).abs();
    let tolerance = (left - right).abs() * 0.1 + center * 8. * f32::EPSILON;
    (residual <= tolerance && slope.is_finite()).then_some(slope)
}

// For the camera ray R(x,y), q is proportional to the plane normal
// dotted with R. Its x and y derivatives give the first two components.
// Use the full shot coordinates here, even in a cropped render window.
fn tangent(camera: &Camera, [x, y]: [f32; 2], [u, v]: [f32; 2]) -> [f32; 3] {
    let across = camera.focal * u;
    let up = -camera.focal * v;
    let forward = 1. - (x - camera.size[0] * 0.5) * u - (y - camera.size[1] * 0.5) * v;
    [0, 1, 2].map(|i| camera.right[i] * across + camera.up[i] * up + camera.forward[i] * forward)
}
