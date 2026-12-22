//! One immutable model, prepared once for many views. In particular a
//! new camera angle does not rebuild the drawing figure or read a glTF.

use super::{
    Body, Coats, Materials, Placement, Pose, RasterTile2D, RenderSource, View3D, figure, placed,
    render_coated, visible,
};
use crate::three::{self, Camera, Shape};

type Paint = (Materials, Vec<(usize, RasterTile2D)>);

/// A posed and placed surface, its framing bounds, and any paint layers.
/// Keep this on a worker or share it by `Arc`.
pub struct Reference {
    shape: Shape,
    corners: [[f32; 3]; 8],
    body: Option<Body>,
    paint: Option<Paint>,
}

impl RenderSource {
    /// Resolve the fixed geometry and material slots off the UI thread.
    #[must_use]
    pub fn prepare(self) -> Option<Reference> {
        let model = &self.model;
        let place = Placement::of(model);
        let body = figure::is_figure(model).then(|| Body::of(model));
        let (shape, paint) = if self.tiles.is_empty() || !visible(model) {
            (three::shape_of(model, &place)?, None)
        } else {
            let materials = Materials::of(model)?;
            let (surface, frame) = placed(model, &materials, &place)?;
            (
                Shape::Surface(Box::new(surface), frame),
                Some((materials, self.tiles)),
            )
        };
        Reference::new(shape, body, paint)
    }
}

impl Reference {
    fn new(shape: Shape, body: Option<Body>, paint: Option<Paint>) -> Option<Self> {
        let positions = match &shape {
            Shape::Surface(surface, _) => &surface.positions[..],
            Shape::Flat(mesh, _) => mesh.positions(),
        };
        let mut min = [f32::INFINITY; 3];
        let mut max = [f32::NEG_INFINITY; 3];
        for p in positions {
            for axis in 0..3 {
                min[axis] = min[axis].min(p[axis]);
                max[axis] = max[axis].max(p[axis]);
            }
        }
        if !min.into_iter().chain(max).all(f32::is_finite) {
            return None;
        }
        let corners = std::array::from_fn(|i| {
            [0, 1, 2].map(|k| if i & (1 << k) == 0 { min[k] } else { max[k] })
        });
        Some(Self {
            shape,
            corners,
            body,
            paint,
        })
    }

    /// Pose the same figure again without losing its shape, position, or
    /// painted materials. A rigid object does not have a pose.
    #[must_use]
    pub fn with_pose(&self, pose: &Pose) -> Option<Self> {
        let body = self.body?;
        if pose.0.len() != body.joints().len() {
            return None;
        }
        let shape = Shape::Surface(Box::new(figure::surface(pose, &body)), body.frame());
        Self::new(shape, self.body, self.paint.clone())
    }

    fn center(&self, view: &View3D) -> [f32; 3] {
        let frame = match &self.shape {
            Shape::Flat(_, frame) | Shape::Surface(_, frame) => *frame,
        };
        let middle = [0, 1, 2].map(|k| (self.corners[0][k] + self.corners[7][k]) * 0.5);
        Camera::new(view, [1, 1], frame).see(middle).1
    }

    /// Orbit about this model's placed center, keeping its position
    /// and depth on screen even when it is away from the scene origin.
    #[must_use]
    pub fn turn(&self, view: View3D, yaw: f32, pitch: f32) -> View3D {
        let before = self.center(&view);
        let mut next = View3D {
            yaw,
            pitch: pitch.clamp(-89., 89.),
            ..view
        };
        let after = self.center(&next);
        next.pan[0] += before[0] - after[0];
        next.pan[1] += after[1] - before[1];
        let ratio = view.lens().1 / view.distance;
        next.distance = (view.distance + (before[2] - after[2]) / ratio).max(0.5);
        next
    }

    /// The height of the canvas at the model's center in camera units.
    /// Divide by the displayed height for pixel-accurate panning.
    #[must_use]
    pub fn span(&self, view: &View3D) -> f32 {
        let z = self.center(view)[2].max(0.05);
        2. * z * (view.lens().0.to_radians() * 0.5).tan()
    }

    /// Retain the lens and direction. Center the placed model, with
    /// margin on each side, even on a portrait canvas or with Manga
    /// Perspective. Eight bounds corners suffice at every angle.
    #[must_use]
    pub fn fit(&self, view: View3D, size: [u32; 2]) -> View3D {
        let frame = match &self.shape {
            Shape::Flat(_, frame) | Shape::Surface(_, frame) => *frame,
        };
        let base = View3D {
            distance: 1.,
            pan: [0.; 2],
            shrink: 1,
            ..view
        };
        let camera = Camera::new(&base, size.map(|v| v.max(1)), frame);
        let slope = camera.size.map(|s| s * 0.44 / camera.focal);
        let mut forward = [f32::NEG_INFINITY; 2];
        let mut back = forward;
        let mut extra = f32::NEG_INFINITY;
        for point in self.corners {
            let (_, p) = camera.see(point);
            extra = extra.max(0.1 - p[2]);
            for k in 0..2 {
                // The horizontal constraints are |x + pan| <= slope * z.
                // On screen the vertical pan has the opposite sign.
                forward[k] = forward[k].max(p[k] - slope[k] * p[2]);
                back[k] = back[k].max(-p[k] - slope[k] * p[2]);
            }
        }
        for k in 0..2 {
            extra = extra.max((forward[k] + back[k]) / (2. * slope[k]));
        }
        View3D {
            distance: (1. + extra / base.lens().1).max(0.6),
            pan: [(back[0] - forward[0]) * 0.5, (forward[1] - back[1]) * 0.5],
            ..view
        }
    }

    /// Draw a reference with the model's actual surface, lights, inks
    /// and painted materials. `view.shrink` sets the output grid.
    #[must_use]
    pub fn render(&self, view: &View3D, size: [u32; 2]) -> Option<RasterTile2D> {
        if size.contains(&0) {
            return None;
        }
        let buffers = match &self.shape {
            Shape::Flat(mesh, frame) => three::render_framed(mesh, view, size, Some(*frame)),
            Shape::Surface(surface, frame) => {
                let coats = if let Some((materials, tiles)) = &self.paint {
                    let mut slots = vec![None; materials.slots().len()];
                    for (slot, tile) in tiles {
                        *slots.get_mut(*slot)? = Some(tile.bytes()?);
                    }
                    Some(Coats {
                        materials: materials.clone(),
                        slots,
                    })
                } else {
                    None
                };
                render_coated(surface, view, size, *frame, coats.as_ref())
            }
        };
        // An isolated floor shadow is not a useful view of the model.
        if !buffers.depth.iter().any(|z| z.is_finite()) {
            return None;
        }
        three::draw(&buffers, view)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc;
    use crate::model3d::{import, sample};
    use crate::three::paint::{Brush, Point, Stroke};
    use sue_core::{Arena, ReversibleTransaction};

    #[test]
    fn fit_and_orbit_keep_an_offset_shape_in_the_camera() {
        let mesh = three::shape(0).to_mesh();
        let frame = three::frame_of(&mesh);
        let place = Placement {
            position: [0.75, -0.2, 0.12],
            turn: [20., 0., 0.],
            ..Placement::default()
        };
        let reference = Reference::new(Shape::Flat(place.mesh(&mesh), frame), None, None).unwrap();
        for size in [[100, 240], [480, 200]] {
            for i in 0..6 {
                let view = View3D {
                    manga: 0.8,
                    ..View3D::default()
                }
                .preset(i);
                let fitted = reference.fit(view, size);
                let camera = Camera::new(&fitted, size, frame);
                for corner in reference.corners {
                    let point = camera.project(corner).unwrap();
                    for axis in 0..2 {
                        let fraction = point[axis] / size[axis] as f32;
                        assert!(
                            (0.059..=0.941).contains(&fraction),
                            "{size:?} {i} {point:?}"
                        );
                    }
                }
                let turned = reference.turn(fitted, 53., -32.);
                for (a, b) in reference
                    .center(&fitted)
                    .into_iter()
                    .zip(reference.center(&turned))
                {
                    assert!((a - b).abs() < 1e-4);
                }
            }
        }
    }

    #[test]
    fn prepared_figure_matches_the_painted_layer_through_a_new_pose() {
        let mut arena = Arena::new();
        let (mut create, picture) = doc::create(&doc::NewPicture {
            width: 128,
            height: 128,
            ..doc::NewPicture::default()
        })
        .unwrap();
        create.apply(&mut arena).unwrap();
        let model = import(sample::painted_gltf(true), "Square", "gltf", &|_| None).unwrap();
        let id = model.id();
        let view = View3D {
            style: 0,
            ..View3D::default()
        }
        .preset(0);
        let (mut add, layer) =
            three::new_layer_viewed(&arena, picture, None, "Square", model, Some(view)).unwrap();
        add.apply(&mut arena).unwrap();
        let brush = Brush {
            color: [0, 255, 0],
            size: 15.,
            hardness: 1.,
            ..Brush::default()
        };
        let stroke = Stroke::start(
            &arena,
            layer,
            0,
            brush,
            Point {
                pos: [64., 64.],
                pressure: 1.,
            },
        )
        .unwrap();
        stroke
            .finish(&arena)
            .unwrap()
            .unwrap()
            .apply(&mut arena)
            .unwrap();
        let model = arena.get_by_id(id).unwrap();
        assert!(RenderSource::within_budget(model, [128, 128]));
        assert!(!RenderSource::within_budget(model, [32768, 32768]));
        let source = RenderSource::capture(&arena, model)
            .unwrap()
            .prepare()
            .unwrap();
        let mut pose = Pose::of(model);
        let before = source.render(&view, [128, 128]).unwrap();
        assert!(before.bytes() == doc::raster(&arena, layer).unwrap().bytes());
        pose.0[0][2] = 12.;
        let posed = source.with_pose(&pose).unwrap();
        let preview = posed.render(&view, [128, 128]).unwrap();
        figure::set_pose(&arena, layer, &pose, "Pose")
            .unwrap()
            .apply(&mut arena)
            .unwrap();
        assert!(preview.bytes() == doc::raster(&arena, layer).unwrap().bytes());
        assert!(
            preview
                .bytes()
                .unwrap()
                .as_chunks::<4>()
                .0
                .iter()
                .any(|p| p[1] > 80 && p[0] == 0 && p[2] == 0)
        );
        pose.0.clear();
        assert!(source.with_pose(&pose).is_none());
    }
}
