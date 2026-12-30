//! One orthographic map for the shot. Keep three distinct casters inline
//! and expand crowded cells only where needed. Each receiver ignores itself. Models
//! handle their own surface shadows in the object renderer.

use super::{Camera, EntityId, FrameView, Hit, Layer, Shot};
use crate::three::{
    cross, dot, normalized,
    world::lighting::{self, Light},
};

mod cast;
mod drawing;
mod overlap;
mod receiver;
#[cfg(test)]
mod tests;

// Keep three different blockers in the same 24 bytes. Eleven bits give
// eight substeps per byte of alpha, including exact halves and quarters.
// The rest identify members within this shot, independent of entity IDs.
const FINAL: usize = 768;
const PREVIEW: usize = 256;
const COVER_BITS: u32 = 11;
const COVER_SCALE: f32 = 2040.;
const COVER_MASK: u32 = (1 << COVER_BITS) - 1;
const EMPTY: u32 = u32::MAX >> COVER_BITS;

#[derive(Clone, Copy)]
struct Block {
    height: f32,
    tag: u32,
}

impl Block {
    const CLEAR: Self = Self {
        height: f32::NEG_INFINITY,
        tag: EMPTY << COVER_BITS,
    };

    fn new(source: u32, height: f32, opacity: f32) -> Self {
        if source >= EMPTY || !height.is_finite() || !opacity.is_finite() || opacity <= 0. {
            return Self::CLEAR;
        }
        let amount = (opacity.min(1.) * COVER_SCALE).round() as u32;
        if amount == 0 {
            return Self::CLEAR;
        }
        Self {
            height,
            tag: (source << COVER_BITS) | amount,
        }
    }
    fn source(self) -> u32 {
        self.tag >> COVER_BITS
    }
    fn coverage(self) -> u32 {
        self.tag & COVER_MASK
    }
    fn nearer(self, other: Self) -> bool {
        self.height > other.height
            || (self.height == other.height
                && (self.coverage() > other.coverage()
                    || (self.coverage() == other.coverage() && self.source() < other.source())))
    }
}

#[derive(Clone, Copy)]
struct Cell([Block; 3]);

impl Cell {
    const CLEAR: Self = Self([Block::CLEAR; 3]);

    fn put(&mut self, mut block: Block) {
        let source = block.source();
        if source == EMPTY {
            return;
        }
        let [first, second, deep] = &mut self.0;
        // A mesh can hit one texel many times. Only count its front face.
        if first.source() == source {
            if block.nearer(*first) {
                *first = block;
            }
            return;
        }
        if second.source() == source {
            if block.nearer(*second) {
                *second = block;
                if block.nearer(*first) {
                    std::mem::swap(first, second);
                }
            }
            return;
        }
        if deep.source() == source {
            if !block.nearer(*deep) {
                return;
            }
            *deep = Block::CLEAR;
        }
        if block.nearer(*first) {
            std::mem::swap(first, &mut block);
        }
        if block.nearer(*second) {
            std::mem::swap(second, &mut block);
        }
        // Among the remaining layers, retain the strongest contribution.
        // A stack of faint cels must never evict an opaque background prop.
        if block.coverage() > deep.coverage()
            || (block.coverage() == deep.coverage() && block.nearer(*deep))
        {
            *deep = block;
        }
    }

    // Compare every depth independently, including the deeper blocker.
    fn blocked(self, receiver: u32, height: f32) -> f32 {
        let mut transmission = 1.;
        for block in self.0 {
            if block.height <= height {
                break;
            }
            if block.source() != receiver {
                transmission *= 1. - (block.coverage() as f32 / COVER_SCALE);
                if transmission == 0. {
                    return 1.;
                }
            }
        }
        1. - transmission
    }
}

#[derive(Clone, Copy)]
struct Axes([[f32; 3]; 3]);

impl Axes {
    fn new(toward: [f32; 3]) -> Self {
        let across = normalized(cross(toward, [0., 1., 0.]));
        Self([across, cross(across, toward), toward])
    }

    fn project(self, point: [f32; 3]) -> [f32; 3] {
        self.0.map(|axis| dot(point, axis))
    }
}

pub(super) struct Map {
    axes: Axes,
    origin: [f32; 2],
    cell: f32,
    size: [usize; 2],
    cells: Vec<Cell>,
    extra: overlap::Overlap,
    radius: f32,
    darken: [f32; 3],
    // The member order is fixed across windows. A drawing's depth
    // gradient in this orthographic map is constant over the whole plane.
    slopes: Vec<[f32; 2]>,
}

// Depth is the component along the camera's forward axis, not distance
// along a normalized ray. World cameras use FRAME (no recenter or scale).
fn surface(camera: &Camera, [x, y]: [f32; 2], depth: f32) -> [f32; 3] {
    let across = (x - camera.size[0] * 0.5) / camera.focal * depth;
    let up = (camera.size[1] * 0.5 - y) / camera.focal * depth;
    [0, 1, 2].map(|i| {
        camera.eye[i] + camera.right[i] * across + camera.up[i] * up + camera.forward[i] * depth
    })
}

// Evaluate each potentially shared mask at most once for this member,
// before either geometry pass. Exclude an empty mask even when its mesh
// is far off camera and would otherwise set the light map's texel scale.
fn can_cover(layer: &Layer<'_>) -> bool {
    fn visible(mask: &super::Mask<'_>) -> bool {
        let tile = mask.tile;
        match tile.format() {
            sue_core::PixelFormat::Gray8 => tile.bytes().is_none_or(|samples| {
                let (groups, rest) = samples.as_chunks::<64>();
                groups.iter().any(|group| *group != [0; 64]) || rest.iter().any(|&value| value != 0)
            }),
            sue_core::PixelFormat::Rgba8 => tile
                .bytes()
                .is_none_or(|pixels| pixels.as_chunks::<4>().0.iter().any(|p| p[3] != 0)),
            sue_core::PixelFormat::RgbaF32 => tile
                .f32_samples()
                .is_none_or(|pixels| pixels.as_chunks::<4>().0.iter().any(|p| p[3] > 0.)),
        }
    }
    layer.opacity > 0.
        && layer.mask.as_ref().is_none_or(visible)
        && layer
            .cel
            .as_ref()
            .is_none_or(|cel| cel.opacity > 0. && cel.track_mask.as_ref().is_none_or(visible))
        && layer.outer.iter().all(visible)
}

impl Map {
    pub(super) fn build(
        shot: &Shot<'_>,
        frame: Option<&FrameView>,
        layers: &[(EntityId, Layer<'_>, bool)],
        light: Light,
    ) -> Option<Self> {
        // Skip even the geometry pass when there is no possible pair.
        let mut sources = layers
            .iter()
            .filter(|(id, _, _)| lighting::casts(shot.arena, *id));
        let first = sources.next()?.0;
        let several = sources.next().is_some();
        if !layers
            .iter()
            .any(|(id, _, _)| (several || *id != first) && lighting::receives(shot.arena, *id))
        {
            return None;
        }
        if layers.len() > EMPTY as usize {
            return None;
        }
        let active: Vec<_> = layers
            .iter()
            .map(|(id, layer, _)| lighting::casts(shot.arena, *id) && can_cover(layer))
            .collect();
        if !active.iter().any(|&cast| cast) {
            return None;
        }
        let axes = Axes::new(light.direction(shot.view.yaw));
        let preview = shot.view.fast || shot.view.shrink > 1 || shot.editing.is_some();
        let side = if preview { PREVIEW } else { FINAL };
        let limit = shot.size[0].max(shot.size[1]).next_power_of_two() as usize;
        let mut bounds = cast::Bounds::default();
        cast::triangles(shot, frame, layers, &active, axes, |_, _, triangle, _| {
            bounds.include(triangle)
        });
        let mut sheets = Vec::new();
        for (index, (id, layer, model)) in layers.iter().enumerate() {
            if !model
                && active[index]
                && let Some(sheet) = drawing::Sheet::new(shot, frame, *id, layer, axes)
            {
                sheet.include(&mut bounds);
                sheets.push((index, sheet));
            }
        }
        let (origin, cell, size) = bounds.fit(limit.clamp(128, side))?;
        let count = size[0] * size[1];
        let mut cells = Vec::new();
        cells.try_reserve_exact(count).ok()?;
        cells.resize(count, Cell::CLEAR);
        let slopes = layers
            .iter()
            .map(|&(id, _, model)| {
                if model {
                    [0.; 2]
                } else {
                    axes.plane_slope(shot, id, cell)
                }
            })
            .collect();
        let mut map = Self {
            axes,
            origin,
            cell,
            size,
            cells,
            extra: overlap::Overlap::default(),
            radius: light.softness * 0.08 / cell,
            darken: light.tint.map(|tint| (1. - tint) * light.strength()),
            slopes,
        };
        // Two passes keep storage bounded even for a crowd of posed models.
        // A completely masked caster leaves no silhouette to look up.
        cast::triangles(
            shot,
            frame,
            layers,
            &active,
            axes,
            |source, layer, triangle, solid| {
                map.cast(shot, layer, source, triangle, solid);
            },
        );
        for (index, sheet) in sheets {
            sheet.cast(&mut map, &layers[index].1, index as u32);
        }
        map.cells
            .iter()
            .any(|cell| cell.0[0].source() != EMPTY)
            .then_some(map)
    }

    fn grid(&self, [x, y, z]: [f32; 3]) -> [f32; 3] {
        [
            (x - self.origin[0]) / self.cell,
            (y - self.origin[1]) / self.cell,
            z,
        ]
    }

    fn tap(&self, x: f32, y: f32, height: f32, source: u32, [du, dv]: [f32; 2]) -> f32 {
        let [w, h] = self.size;
        if x < -1. || y < -1. || x >= w as f32 || y >= h as f32 {
            return 0.;
        }
        let (u, v) = (x.floor(), y.floor());
        let (fx, fy) = (x - u, y - v);
        // Each of the four comparisons has its own receiver height.
        // Even a hard shadow filters four cells between texel centers.
        let corner = height - fx * du - fy * dv;
        let sample = |a: isize, b: isize, receiver| {
            let (a, b) = (a as usize, b as usize);
            if a >= w || b >= h {
                return 0.;
            }
            self.blocked(b * w + a, source, receiver)
        };
        let (i, j) = (u as isize, v as isize);
        let row = |b, z| (1. - fx) * sample(i, b, z) + fx * sample(i + 1, b, z + du);
        (1. - fy) * row(j, corner) + fy * row(j + 1, corner + dv)
    }

    fn shade(
        &self,
        point: [f32; 3],
        source: u32,
        color: &mut [f32; 3],
        gradient: impl FnOnce() -> [f32; 2],
    ) {
        let [x, y, z] = self.grid(self.axes.project(point));
        let r = self.radius;
        let [w, h] = self.size;
        if !(x >= -1. - r && y >= -1. - r && x < w as f32 + r && y < h as f32 + r && z.is_finite())
        {
            return;
        }
        // Keep the contact bias local. A distant model must never change
        // the bias of a nearby receiver through the shot's total depth.
        let depth = z + 0.25 * self.cell + 4. * f32::EPSILON * z.abs();
        let slope = gradient();
        let mut blocked = self.tap(x, y, depth, source, slope);
        if r > 0.25 {
            // A fixed cost in world space. Offset the diagonals to avoid
            // repeated parallel bands on horizontal and vertical edges.
            for [dx, dy] in [[0.28, 0.30], [0.85, 0.32], [0.12, 0.90], [0.60, -0.44]] {
                let (u, v) = (dx * r, dy * r);
                let dz = u * slope[0] + v * slope[1];
                blocked += self.tap(x + u, y + v, depth + dz, source, slope)
                    + self.tap(x - u, y - v, depth - dz, source, slope);
            }
            blocked /= 9.;
        }
        for (channel, amount) in color.iter_mut().zip(self.darken) {
            *channel *= 1. - amount * blocked.clamp(0., 1.);
        }
    }

    pub(super) fn shade_plane(&self, camera: &Camera, source: u32, point: [f32; 2], hit: &mut Hit) {
        self.shade(
            surface(camera, point, hit.depth),
            source,
            &mut hit.rgb,
            || self.slopes[source as usize],
        );
    }

    pub(super) fn shade_model(
        &self,
        camera: &Camera,
        source: u32,
        point: [f32; 2],
        [x, y]: [usize; 2],
        buffers: &crate::three::Buffers,
        color: &mut [f32; 3],
    ) {
        let depth = buffers.depth[y * buffers.size[0] as usize + x];
        self.shade(surface(camera, point, depth), source, color, || {
            self.axes
                .model_slope(camera, point, buffers, [x, y], self.cell)
        });
    }
}
