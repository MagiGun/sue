//! A projected stroke keeps one inverse camera for its entire contact.
//! Its input is in canvas pixels. Workers, rulers, masks, correction and
//! undo keep using the layer's native raster coordinates.

use crate::three::world::render::Drawing;
use sue_brush::input::{Kind, Sample};

#[derive(Debug)]
pub(super) struct Plane {
    drawing: Drawing,
    offset: [f32; 2],
    canvas: [f32; 2],
    local: [f32; 2],
}

impl Plane {
    pub(super) fn start(drawing: &Drawing, offset: [i64; 2], canvas: [f32; 2]) -> Option<Self> {
        let mut plane = Self {
            drawing: drawing.clone(),
            offset: offset.map(|v| v as f32),
            canvas,
            local: [0.; 2],
        };
        plane.local = plane.hit(canvas)?;
        Some(plane)
    }

    fn hit(&self, canvas: [f32; 2]) -> Option<[f32; 2]> {
        let p = self.drawing.to_plane(canvas)?;
        let local = [p[0] - self.offset[0], p[1] - self.offset[1]];
        local.iter().all(|x| x.is_finite()).then_some(local)
    }

    pub(super) fn local(&self) -> [f32; 2] {
        self.local
    }

    /// Map a direction at the current hit, keeping its length. Probe
    /// the opposite direction at an edge where the first probe misses.
    fn direction(&self, v: [f32; 2]) -> [f32; 2] {
        let length = v[0].hypot(v[1]);
        if length > 1e-6 {
            for step in [0.5, -0.5] {
                let point = [0, 1].map(|i| self.canvas[i] + step * v[i] / length);
                if let Some(p) = self.hit(point) {
                    let d = [0, 1].map(|i| (p[i] - self.local[i]) / step);
                    let norm = d[0].hypot(d[1]);
                    if norm.is_finite() && norm > 1e-6 {
                        return d.map(|axis| axis * length / norm);
                    }
                }
            }
        }
        v
    }

    /// Local screen scale for the brush's stabilization, snapping and
    /// screen-size setting. Use the area scale at the initial contact.
    pub(super) fn zoom(&self, zoom: f32) -> f32 {
        let [x, y] = [0, 1].map(|i| self.local[i] + self.offset[i]);
        let Some(right) = self.drawing.to_canvas([x + 1., y]) else {
            return zoom;
        };
        let Some(down) = self.drawing.to_canvas([x, y + 1.]) else {
            return zoom;
        };
        let [a, b] = [0, 1].map(|i| right[i] - self.canvas[i]);
        let [c, d] = [0, 1].map(|i| down[i] - self.canvas[i]);
        let projected = zoom * (a * d - b * c).abs().sqrt();
        if projected.is_finite() && projected > 0. {
            let (low, high) = crate::view::ZOOM_RANGE;
            projected.clamp(low, high)
        } else {
            zoom
        }
    }

    /// A departure ends this contact, even if a later packet lands
    /// back on the drawing. Skipping misses would join two distant
    /// points across a gap. Intersect the last segment with the actual
    /// edge, including near-plane clipping and any animated warps.
    pub(super) fn map(&mut self, mut sample: Sample) -> (Sample, bool) {
        if let Some(local) = self.hit(sample.pos) {
            self.canvas = sample.pos;
            self.local = local;
            sample.pos = local;
            sample.tilt = sample.tilt.map(|tilt| self.direction(tilt));
            sample.twist = sample.twist.map(|twist| {
                let (sin, cos) = twist.to_radians().sin_cos();
                let [x, y] = self.direction([cos, sin]);
                y.atan2(x).to_degrees().rem_euclid(360.)
            });
            return (sample, false);
        }
        let mut outside = sample.pos;
        for _ in 0..16 {
            let mid = [0, 1].map(|i| (self.canvas[i] + outside[i]) * 0.5);
            if let Some(local) = self.hit(mid) {
                self.canvas = mid;
                self.local = local;
            } else {
                outside = mid;
            }
        }
        (Sample::new(Kind::Up, self.local, sample.time), true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        composite::FrameView,
        doc,
        three::{Placement, world},
    };
    use sue_core::{Arena, ReversibleTransaction};

    #[test]
    fn plane_packets_follow_the_animated_source_and_stop_at_its_edge() {
        let mut arena = Arena::new();
        let (mut make, picture) = doc::create(&doc::NewPicture {
            width: 96,
            height: 96,
            ..Default::default()
        })
        .unwrap();
        make.apply(&mut arena).unwrap();
        let (mut make, camera) = world::create(&arena, picture, None).unwrap();
        make.apply(&mut arena).unwrap();
        let (mut make, layer) = world::add_plane(&arena, picture, camera).unwrap();
        make.apply(&mut arena).unwrap();
        let half = Placement {
            scale: 0.5,
            ..Default::default()
        };
        world::place(&arena, camera, layer, &half)
            .unwrap()
            .apply(&mut arena)
            .unwrap();
        doc::set(layer, sue_model::picture::X, 8_i64)
            .apply(&mut arena)
            .unwrap();
        let mut frame = FrameView::default();
        frame.moves.push((layer, [1., 0., 0., 1., -4., 0.]));
        frame.moves.push((camera, [1., 0., 0., 1., 0., -3.]));
        let drawing =
            world::render::drawing(&arena, camera, layer, &world::home(), Some(&frame)).unwrap();
        // Center sees source x = 48 - 4 motion - 8 offset. The
        // camera itself has moved down by three pixels.
        let mut plane = Plane::start(&drawing, [8, 0], [48., 51.]).unwrap();
        assert!((plane.local()[0] - 36.).abs() < 0.001);
        assert!((plane.local()[1] - 48.).abs() < 0.001);
        assert!((plane.zoom(3.) - 1.5).abs() < 0.001);
        let mut pen = Sample::new(Kind::Move, [52., 53.], 2.).pressing(0.27);
        pen.tilt = Some([0.3, -0.4]);
        pen.twist = Some(90.);
        let (hit, clipped) = plane.map(pen);
        assert!(!clipped);
        assert!((hit.pos[0] - 44.).abs() < 0.001);
        assert!((hit.pos[1] - 52.).abs() < 0.001);
        assert_eq!(
            (hit.kind, hit.pressure, hit.time),
            (Kind::Move, Some(0.27), 2.)
        );
        let [tx, ty] = hit.tilt.unwrap();
        assert!((tx.hypot(ty) - 0.5).abs() < 0.001);
        assert!((hit.twist.unwrap() - 90.).abs() < 0.001);
        let outside = [90., 53.];
        assert!(Plane::start(&drawing, [8, 0], outside).is_none());
        let (end, clipped) = plane.map(Sample::new(Kind::Move, outside, 2.1));
        assert!(clipped);
        assert_eq!(end.kind, Kind::Up);
        assert!((95.99..96.).contains(&end.pos[0]));
        assert!((end.pos[1] - 52.).abs() < 0.001);
    }
}
