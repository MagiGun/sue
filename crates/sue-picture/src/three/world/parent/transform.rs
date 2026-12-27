//! Uniform transforms. Compose matrices through the chain and recover
//! angles only when handing a placement back to the editor or renderer.

use super::{Placement, Point};

pub(super) type Axes = [Point; 3];

#[derive(Clone, Copy, Debug)]
pub(super) struct Transform {
    pub position: Point,
    pub axes: Axes,
    pub scale: f32,
}

fn transpose(m: Axes) -> Axes {
    [0, 1, 2].map(|i| m.map(|row| row[i]))
}

fn rotate(axes: Axes, point: Point) -> Point {
    axes.map(|row| crate::three::dot(row, point))
}

fn product(left: Axes, right: Axes) -> Axes {
    let columns = transpose(right);
    left.map(|row| rotate(columns, row))
}

impl Transform {
    pub fn of(at: Placement) -> Self {
        Self {
            position: at.position,
            axes: at.matrix(),
            scale: at.scale,
        }
    }

    pub fn valid(self) -> bool {
        self.scale > 0.
            && self.scale.is_finite()
            && self.scale.recip().is_finite()
            && self.position.into_iter().all(f32::is_finite)
            && self.axes.into_iter().flatten().all(f32::is_finite)
    }

    pub fn compose(self, local: Self) -> Option<Self> {
        let p = rotate(self.axes, local.position);
        let result = Self {
            position: [0, 1, 2].map(|i| self.position[i] + p[i] * self.scale),
            axes: product(self.axes, local.axes),
            scale: self.scale * local.scale,
        };
        result.valid().then_some(result)
    }

    pub fn relative(self, world: Self, near: Point) -> Option<Placement> {
        let back = transpose(self.axes);
        let offset = [0, 1, 2].map(|i| world.position[i] - self.position[i]);
        let scale = world.scale / self.scale;
        let range = Placement::SCALES;
        let legal = scale.clamp(*range.start(), *range.end());
        // Allow rounding at either endpoint, never change an object's
        // size just to make it fit the editable range.
        if (scale - legal).abs() > 8. * f32::EPSILON * legal {
            return None;
        }
        let local = Self {
            position: rotate(back, offset).map(|v| v / self.scale),
            axes: product(back, world.axes),
            scale: legal,
        };
        local.valid().then(|| local.placement(near))
    }

    pub fn placement(self, near: Point) -> Placement {
        Placement {
            position: self.position,
            turn: angles(self.axes, near),
            scale: self.scale,
        }
    }
}

fn nearest(angle: f32, reference: f32) -> f32 {
    angle + 360. * ((reference - angle) / 360.).round()
}

// Placement::matrix is Ry * Rx * Rz. The figure pose uses a different
// order. At either pitch pole preserve roll and solve the coupled yaw.
fn angles(m: Axes, near: Point) -> Point {
    let cos = m[1][0].hypot(m[1][1]);
    let pitch = (-m[1][2]).atan2(cos).to_degrees();
    if cos < 1e-6 {
        let yaw = (-m[2][0]).atan2(m[0][0]).to_degrees() + pitch.signum() * near[2];
        return [nearest(yaw, near[0]), nearest(pitch, near[1]), near[2]];
    }
    let yaw = m[0][2].atan2(m[2][2]).to_degrees();
    let roll = m[1][0].atan2(m[1][1]).to_degrees();
    let close = |turn: Point| [0, 1, 2].map(|i| nearest(turn[i], near[i]));
    let a = close([yaw, pitch, roll]);
    let b = close([yaw + 180., 180. - pitch, roll + 180.]);
    let error = |turn: Point| (0..3).map(|i| (turn[i] - near[i]).powi(2)).sum::<f32>();
    if error(a) <= error(b) { a } else { b }
}
