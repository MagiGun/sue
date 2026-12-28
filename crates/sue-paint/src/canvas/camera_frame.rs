//! The camera maps canvas coordinates to the artwork. Export takes only
//! the output rectangle of that canvas, which may be far from its middle.

use crate::anim::setup::OutputFrame;
use crate::camera::Camera;
use crate::transform::{self, Quad};
use crate::transform_ui::{FrameGrip, constrained, grip_points, scale_ratio};
use egui::{Modifiers, emath::Rot2, vec2};
use sue_core::{Arena, EntityId};

pub(super) struct CameraFrame {
    pub canvas: [u32; 2],
    pub output: Quad,
}

impl CameraFrame {
    pub(super) fn of(arena: &Arena, picture: EntityId, canvas: [u32; 2]) -> Self {
        let output =
            OutputFrame::of(arena, picture).unwrap_or_else(|| OutputFrame::filling(canvas));
        Self::new(canvas, output)
    }

    fn new(canvas: [u32; 2], frame: OutputFrame) -> Self {
        let [x, y, w, h] = frame.rect().map(|value| value as f32);
        Self {
            canvas,
            output: [[x, y], [x + w, y], [x + w, y + h], [x, y + h]],
        }
    }

    /// The area sampled by the exported picture, in artwork pixels.
    pub(super) fn quad(&self, camera: Camera) -> Quad {
        let [a, b, c, d, tx, ty] = camera.map(self.canvas);
        self.output
            .map(|[x, y]| [a * x + b * y + tx, c * x + d * y + ty])
    }

    /// The stored center maps the full canvas midpoint. Scale or turn it
    /// around the same anchor as the visible frame, preserving the crop.
    pub(super) fn dragged(
        &self,
        base: Camera,
        grip: FrameGrip,
        start: [f32; 2],
        to: [f32; 2],
        modifiers: Modifiers,
    ) -> Camera {
        let mut camera = base;
        let [x, y] = base.center;
        match grip {
            FrameGrip::Inside | FrameGrip::Centre => {
                let by = constrained([to[0] - start[0], to[1] - start[1]], modifiers.shift);
                camera.center = [x + by[0], y + by[1]];
            }
            FrameGrip::Turn => {
                let pivot = transform::middle(&self.quad(base));
                let step = if modifiers.shift {
                    15_f32.to_radians()
                } else {
                    0.0
                };
                let turn = transform::drag_angle(pivot, start, to, step);
                let arm = Rot2::from_angle(turn) * vec2(x - pivot[0], y - pivot[1]);
                camera.angle += turn;
                camera.center = [pivot[0] + arm.x, pivot[1] + arm.y];
            }
            FrameGrip::Corner(_) | FrameGrip::Edge(_) => {
                let Some((held, anchor)) = grip_points(&self.quad(base), grip, modifiers.alt)
                else {
                    return base;
                };
                let ratio = scale_ratio(anchor, held, to);
                camera.scale = (base.scale / ratio).clamp(0.01, 20.0);
                let k = base.scale / camera.scale;
                camera.center = [
                    anchor[0] + (x - anchor[0]) * k,
                    anchor[1] + (y - anchor[1]) * k,
                ];
            }
        }
        camera
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::anim::setup::Overflow;

    fn close(a: [f32; 2], b: [f32; 2]) {
        assert!(
            (a[0] - b[0]).abs() < 0.001 && (a[1] - b[1]).abs() < 0.001,
            "{a:?} != {b:?}"
        );
    }

    #[test]
    fn top_anchored_zoom_and_rotation_hold_the_exported_midpoint() {
        let canvas = [320, 540];
        let output = OutputFrame {
            overflow: Some(Overflow {
                size: canvas,
                anchor: 1,
                offset: [0, 0],
            }),
            ..OutputFrame::filling([320, 180])
        };
        let frame = CameraFrame::new(canvas, output);
        let still = Camera::still(canvas);
        assert_eq!(frame.quad(still)[2], [320., 180.]);
        let zoom = frame.dragged(
            still,
            FrameGrip::Corner(2),
            [320., 180.],
            [240., 135.],
            Modifiers::ALT,
        );
        assert_eq!(zoom.scale, 2.);
        close(frame.quad(zoom)[0], [80., 45.]);
        close(frame.quad(zoom)[2], [240., 135.]);
        let pivot = [160., 90.];
        close(transform::middle(&frame.quad(zoom)), pivot);
        let turned = frame.dragged(
            zoom,
            FrameGrip::Turn,
            [160., 40.],
            [210., 90.],
            Modifiers::SHIFT,
        );
        close(transform::middle(&frame.quad(turned)), pivot);
        close(frame.quad(turned)[2], [115., 170.]);
    }

    #[test]
    fn scaling_a_turned_crop_keeps_the_opposite_edge_fixed() {
        let output = OutputFrame {
            blank: [8, 62, 56, 14],
            ..OutputFrame::filling([200, 110])
        };
        let size = output.canvas_size();
        let frame = CameraFrame::new(size, output);
        let base = Camera {
            center: [90., 75.],
            scale: 1.25,
            angle: 0.4,
        };
        let grip = FrameGrip::Edge(1);
        let (held, anchor) = grip_points(&frame.quad(base), grip, false).unwrap();
        let to = [(held[0] + anchor[0]) * 0.5, (held[1] + anchor[1]) * 0.5];
        let zoom = frame.dragged(base, grip, held, to, Modifiers::NONE);
        let (moved, fixed) = grip_points(&frame.quad(zoom), grip, false).unwrap();
        close(moved, to);
        close(fixed, anchor);
        assert!((zoom.scale - 2.5).abs() < 0.001);
        assert_eq!(
            CameraFrame::new(size, OutputFrame::filling(size)).quad(base),
            base.frame(size)
        );
    }
}
