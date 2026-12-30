//! Rasterize the posed mesh in the light's axes. The camera near plane
//! clips visible surfaces only. It must not clip an offscreen caster.

use super::super::model;
use super::{Axes, Block, EntityId, FrameView, Layer, Map, Shot};
use crate::three::Shape;

type Triangle = [[f32; 3]; 3];
/// How solid a triangle is where its corners have these weights.
type Solid<'a> = &'a dyn Fn([f32; 3]) -> f32;

pub(super) fn triangles(
    shot: &Shot<'_>,
    frame: Option<&FrameView>,
    layers: &[(EntityId, Layer<'_>, bool)],
    active: &[bool],
    axes: Axes,
    mut visit: impl FnMut(u32, &Layer<'_>, Triangle, Solid<'_>),
) {
    for (index, (id, layer, is_model)) in layers.iter().enumerate() {
        if !is_model || !active[index] {
            continue;
        }
        let (Ok(entity), Some(at)) = (shot.arena.get_by_id(*id), shot.place(*id)) else {
            continue;
        };
        let Some((shape, _)) = model::placed(shot.arena, entity, frame, &at) else {
            continue;
        };
        let (points, indices) = match &shape {
            Shape::Flat(mesh, _) => (mesh.positions(), mesh.indices()),
            Shape::Surface(surface, _) => {
                (surface.positions.as_slice(), surface.indices.as_slice())
            }
        };
        for (face, &[a, b, c]) in indices.as_chunks::<3>().0.iter().enumerate() {
            let [Some(&a), Some(&b), Some(&c)] = [a, b, c].map(|i| points.get(i as usize)) else {
                continue;
            };
            let triangle = [a, b, c].map(|p| axes.project(p));
            if triangle.iter().flatten().all(|x| x.is_finite()) && area(triangle) != 0. {
                // Light goes through the holes in a picture, and through
                // what is more clear than solid.
                let solid = |weights| match &shape {
                    Shape::Flat(..) => 1.,
                    Shape::Surface(surface, _) => surface.solidity(face, weights).round(),
                };
                visit(index as u32, layer, triangle, &solid);
            }
        }
    }
}

// Use the same oriented edge test for both windings. A shared edge
// can be included by both faces. Cell::put counts each model only once.
fn edge(a: [f64; 3], b: [f64; 3], p: [f64; 3]) -> f64 {
    (a[0] - p[0]) * (b[1] - p[1]) - (a[1] - p[1]) * (b[0] - p[0])
}

fn area(triangle: Triangle) -> f64 {
    let [a, b, c] = triangle.map(|point| point.map(f64::from));
    edge(a, b, c)
}

pub(super) struct Bounds {
    low: [f32; 2],
    high: [f32; 2],
}

impl Default for Bounds {
    fn default() -> Self {
        Self {
            low: [f32::INFINITY; 2],
            high: [f32::NEG_INFINITY; 2],
        }
    }
}

impl Bounds {
    pub(super) fn include(&mut self, triangle: Triangle) {
        for point in triangle {
            for (i, x) in point.into_iter().take(2).enumerate() {
                self.low[i] = self.low[i].min(x);
                self.high[i] = self.high[i].max(x);
            }
        }
    }

    pub(super) fn fit(&self, limit: usize) -> Option<([f32; 2], f32, [usize; 2])> {
        let span = [0, 1].map(|i| self.high[i] - self.low[i]);
        if !span.iter().all(|d| *d > 0. && d.is_finite()) {
            return None;
        }
        let cell = (span[0].max(span[1]) / (limit - 1) as f32).max(1e-6);
        let size = span.map(|d| ((d / cell).ceil() as usize + 1).min(limit));
        Some((self.low, cell, size))
    }
}

struct Caster<'a> {
    layer: &'a Layer<'a>,
    opacity: f32,
    masked: bool,
}

impl<'a> Caster<'a> {
    fn new(layer: &'a Layer<'a>) -> Self {
        let cel = layer.cel.as_ref();
        Self {
            layer,
            opacity: layer.opacity * cel.map_or(1., |c| c.opacity),
            masked: layer.mask.is_some()
                || !layer.outer.is_empty()
                || cel.is_some_and(|c| c.track_mask.is_some()),
        }
    }

    // Layer masks move with the projected model's source image. Parent
    // masks live in picture space, after any affine layer motion.
    fn cover(&self, shot: &Shot<'_>, position: [f32; 3]) -> f32 {
        let Some(screen) = shot.camera.project(position) else {
            // A camera mask has no coordinates behind its near plane.
            return 0.;
        };
        let layer = self.layer;
        let local = [0, 1].map(|i| screen[i] * shot.view.shrink as f32 + layer.offset[i]);
        if !local.iter().all(|n| n.is_finite()) {
            return 0.;
        }
        let mut cover = self.opacity * layer.mask.as_ref().map_or(1., |mask| mask.cover(local));
        let mut point = local;
        if let Some([a, b, c, d, u, v]) = layer.affine {
            let det = a * d - b * c;
            if det.abs() < 1e-10 {
                return 0.;
            }
            let [x, y] = [local[0] - u, local[1] - v];
            point = [(d * x - b * y) / det, (a * y - c * x) / det];
        }
        if let Some(mask) = layer.cel.as_ref().and_then(|cel| cel.track_mask.as_ref()) {
            cover *= mask.cover(point);
        }
        cover * layer.outer_cover(point)
    }
}

impl Map {
    pub(super) fn cast(
        &mut self,
        shot: &Shot<'_>,
        layer: &Layer<'_>,
        source: u32,
        triangle: Triangle,
        solid: Solid<'_>,
    ) {
        let caster = Caster::new(layer);
        let [across, up, toward] = self.axes.0;
        self.rasterize(source, triangle, |weights| {
            let solid = solid(weights);
            if !caster.masked || solid <= 0. {
                return caster.opacity * solid;
            }
            let [s, t, height] = [0, 1, 2].map(|i| {
                triangle[0][i] * weights[0]
                    + triangle[1][i] * weights[1]
                    + triangle[2][i] * weights[2]
            });
            let world = [0, 1, 2].map(|i| across[i] * s + up[i] * t + toward[i] * height);
            caster.cover(shot, world)
        });
    }

    pub(super) fn rasterize(
        &mut self,
        source: u32,
        triangle: Triangle,
        mut alpha: impl FnMut([f32; 3]) -> f32,
    ) {
        let triangle = triangle.map(|q| self.grid(q));
        let signed = area(triangle);
        if !signed.is_finite() || signed.abs() < 1e-12 {
            return;
        }
        let [a, b, c] = triangle.map(|point| point.map(f64::from));
        let size = self.size;
        let range = |i: usize| {
            let lo = a[i].min(b[i]).min(c[i]).ceil() as usize;
            let hi = (a[i].max(b[i]).max(c[i]).floor() as usize).min(size[i] - 1);
            lo..=hi
        };
        for y in range(1) {
            for x in range(0) {
                let point = [x as f64, y as f64, 0.];
                let u = edge(b, c, point) / signed;
                let v = edge(c, a, point) / signed;
                let w = edge(a, b, point) / signed;
                if u < 0. || v < 0. || w < 0. {
                    continue;
                }
                // Orthographic coordinates interpolate linearly, even
                // when this triangle crosses the camera's near plane.
                let height = (a[2] * u + b[2] * v + c[2] * w) as f32;
                let opacity = alpha([u as f32, v as f32, w as f32]).clamp(0., 1.);
                self.put(y * size[0] + x, Block::new(source, height, opacity));
            }
        }
    }
}
