//! Optional artwork casting. Evaluate the same visible source texels
//! through the light as through the camera, without an intermediate image.

use std::sync::Arc;

use super::super::{Artwork, ArtworkSampler, RasterTile2D, coverage, doc, plane};
use super::{Axes, EntityId, FrameView, Layer, Map, Shot, cast::Bounds};
use crate::three::world;
use sue_core::PixelFormat;

mod footprint;
#[cfg(test)]
mod tests;

enum Ink<'a> {
    Raster(&'a RasterTile2D),
    Stack(Arc<Artwork<'a>>),
}

impl Ink<'_> {
    fn tile(&self) -> Option<&RasterTile2D> {
        match self {
            Self::Raster(tile) => Some(tile),
            Self::Stack(art) => art.raster(),
        }
    }

    fn alpha(&self, layer: &Layer<'_>, pos: [f32; 2], sampler: &mut ArtworkSampler) -> f32 {
        let hit = if let Some(tile) = self.tile() {
            tile.bytes().and_then(|rgba| {
                plane::raster_at(rgba, [tile.width(), tile.height()], layer, pos, 1.)
            })
        } else if let Self::Stack(art) = self {
            plane::artwork_at(art, layer, pos, 1., sampler)
        } else {
            None
        };
        hit.map_or(0., |hit| hit.alpha)
    }
}

pub(super) struct Sheet<'a> {
    ink: Ink<'a>,
    corners: [[f32; 3]; 4],
    uv: [[f32; 2]; 4],
}

const FACES: [[usize; 3]; 2] = [[0, 1, 2], [0, 2, 3]];

impl<'a> Sheet<'a> {
    pub(super) fn new(
        shot: &Shot<'a>,
        frame: Option<&FrameView>,
        id: EntityId,
        layer: &Layer<'_>,
        axes: Axes,
    ) -> Option<Self> {
        let ink = if shot.native(id) {
            Ink::Stack(Arc::clone(shot.art(id, frame)?))
        } else {
            let tile = doc::raster(shot.arena, id).filter(|r| r.format() == PixelFormat::Rgba8)?;
            Ink::Raster(tile)
        };
        let at = shot.place(id)?;
        let [w, h] = shot.size.map(|n| n as f32);
        let step = 3. * at.scale / h;
        let (right, down) = if world::faces_camera(shot.arena, shot.world, id) {
            (shot.camera.right, shot.camera.up.map(|v| -v))
        } else {
            let matrix = at.matrix();
            (matrix.map(|row| row[0]), matrix.map(|row| -row[1]))
        };
        let uv = corners(&ink, layer, shot.size)?;
        let corners = uv.map(|[u, v]| {
            let across = (u - w * 0.5) * step;
            let below = (v - h * 0.5) * step;
            let world = [0, 1, 2].map(|i| at.position[i] + right[i] * across + down[i] * below);
            axes.project(world)
        });
        if !corners.iter().flatten().all(|v| v.is_finite()) {
            return None;
        }
        Some(Self { ink, corners, uv })
    }

    pub(super) fn include(&self, bounds: &mut Bounds) {
        for face in FACES {
            bounds.include(face.map(|i| self.corners[i]));
        }
    }

    pub(super) fn cast(&self, map: &mut Map, layer: &Layer<'_>, source: u32) {
        let mut sampler = ArtworkSampler::default();
        if let Some(filter) = footprint::Filter::new(self, map, layer) {
            filter.cast(self, map, layer, source, |pos| {
                self.ink.alpha(layer, pos, &mut sampler)
            });
            return;
        }
        for face in FACES {
            let vertices = face.map(|i| self.corners[i]);
            let [a, b, c] = face.map(|i| self.uv[i]);
            map.rasterize(source, vertices, |[u, v, w]| {
                let pos = [0, 1].map(|i| a[i] * u + b[i] * v + c[i] * w);
                self.ink.alpha(layer, pos, &mut sampler)
            });
        }
    }
}

// Find bounds in plane coordinates. A pin warp can fold inside its source,
// so sample the whole drawing for that case. Exact masks and motion are
// evaluated by the normal plane sampler at each covered light texel.
fn corners(ink: &Ink<'_>, layer: &Layer<'_>, size: [u32; 2]) -> Option<[[f32; 2]; 4]> {
    let bent = layer.motion.is_some() && layer.affine.is_none();
    let [l, t, r, b] = if bent {
        [0, 0, size[0], size[1]]
    } else if let Some(tile) = ink.tile() {
        if layer.live.is_some() {
            [0, 0, tile.width(), tile.height()]
        } else {
            coverage::bounds(tile)?
        }
    } else {
        [0, 0, size[0], size[1]]
    }
    .map(|n| n as f32);
    let [a, bx, c, d, tx, ty] = layer.affine.unwrap_or([1., 0., 0., 1., 0., 0.]);
    let determinant = a * d - bx * c;
    if determinant.abs() < 1e-10 {
        return None;
    }
    let [ox, oy] = if bent { [0.; 2] } else { layer.offset };
    Some(
        [
            [l - 0.5, t - 0.5],
            [r + 0.5, t - 0.5],
            [r + 0.5, b + 0.5],
            [l - 0.5, b + 0.5],
        ]
        .map(|[x, y]| {
            let (u, v) = (x + ox - tx, y + oy - ty);
            [
                (u * d - bx * v) / determinant,
                (a * v - c * u) / determinant,
            ]
        }),
    )
}
