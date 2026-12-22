//! Reverse sampling for animated raster pins. The same inverse map is
//! used by the compositor, masks and strokes drawn on a posed layer.

use super::FrameView;
use crate::warp::{Pin, deform};
use std::hash::{Hash, Hasher};
use std::sync::{Arc, OnceLock};
use sue_core::{Arena, EntityId};

const IDENTITY: [f32; 6] = [1., 0., 0., 1., 0., 0.];

/// A frame's moved pins in raster coordinates. Clones share the lazy
/// inverse grid. Neither the original image nor a warped copy lives here.
#[derive(Clone)]
pub struct PinWarp(Arc<Plan>);

struct Plan {
    size: [u32; 2],
    pins: Vec<Pin>,
    grid: OnceLock<Grid>,
}

impl std::fmt::Debug for PinWarp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("PinWarp")
            .field(&self.0.size)
            .field(&self.0.pins)
            .finish()
    }
}

impl PartialEq for PinWarp {
    fn eq(&self, other: &Self) -> bool {
        self.0.size == other.0.size && self.0.pins == other.0.pins
    }
}

impl PinWarp {
    /// An identity pose takes the ordinary unwarped path.
    #[must_use]
    pub(crate) fn new(size: [u32; 2], pins: Vec<Pin>) -> Option<Self> {
        pins.iter().any(|p| p.from != p.to).then(|| {
            Self(Arc::new(Plan {
                size,
                pins,
                grid: OnceLock::new(),
            }))
        })
    }

    pub(super) fn stamp(&self, hasher: &mut impl Hasher) {
        self.0.size.hash(hasher);
        for pin in &self.0.pins {
            pin.from.map(f32::to_bits).hash(hasher);
            pin.to.map(f32::to_bits).hash(hasher);
        }
    }

    fn at(&self, at: [f32; 2], offset: [i64; 2]) -> [f32; 2] {
        if let [pin] = self.0.pins.as_slice() {
            return std::array::from_fn(|i| at[i] + (pin.from[i] - pin.to[i]));
        }
        let [x, y] = std::array::from_fn(|i| at[i] - offset[i] as f32);
        let grid = self.0.grid.get_or_init(|| Grid::new(&self.0));
        let delta = grid.at(x, y);
        [at[0] + delta[0], at[1] + delta[1]]
    }
}

// One fixed grid in layer space. Subrectangles, cropped output, camera
// motion, painting and previews consequently agree at tile boundaries.
// At most 193 * 193 pairs of floats (291 KiB) per sampled layer.
struct Grid {
    start: [f32; 2],
    step: f32,
    cells: [usize; 2],
    delta: Vec<[f32; 2]>,
}

impl Grid {
    fn new(plan: &Plan) -> Self {
        let mut start = [-1.0_f32; 2];
        let mut end = plan.size.map(|n| n as f32 + 1.);
        let mut pairs = Vec::with_capacity(plan.pins.len());
        for pin in &plan.pins {
            pairs.push((pin.to, pin.from));
            for i in 0..2 {
                let shift = pin.to[i] - pin.from[i];
                start[i] = start[i].min(shift - 1.);
                end[i] = end[i].max(shift + plan.size[i] as f32 + 1.);
            }
        }
        let span = [end[0] - start[0], end[1] - start[1]];
        let step = (span[0].max(span[1]) / 192.).ceil().max(2.);
        let cells = span.map(|n| ((n / step).ceil() as usize).clamp(1, 192));
        let mut delta = Vec::with_capacity((cells[0] + 1) * (cells[1] + 1));
        for y in 0..=cells[1] {
            for x in 0..=cells[0] {
                let p = [start[0] + step * x as f32, start[1] + step * y as f32];
                let q = deform(p, &pairs);
                delta.push([q[0] - p[0], q[1] - p[1]]);
            }
        }
        Self {
            start,
            step,
            cells,
            delta,
        }
    }

    fn at(&self, x: f32, y: f32) -> [f32; 2] {
        let cell = |v: f32, axis: usize| {
            let t = ((v - self.start[axis]) / self.step).clamp(0., self.cells[axis] as f32);
            let i = (t as usize).min(self.cells[axis] - 1);
            (i, t - i as f32)
        };
        let (x, fx) = cell(x, 0);
        let (y, fy) = cell(y, 1);
        let stride = self.cells[0] + 1;
        let i = y * stride + x;
        std::array::from_fn(|axis| {
            let row = |i: usize| self.delta[i][axis] * (1. - fx) + self.delta[i + 1][axis] * fx;
            row(i) * (1. - fy) + row(i + stride) * fy
        })
    }
}

/// Inverse map for one layer at one instant, held stable during a stroke.
#[derive(Clone, Debug)]
pub struct SampleMap {
    affine: [f32; 6],
    offset: [i64; 2],
    bend: Option<PinWarp>,
}

impl SampleMap {
    /// Picture position on the original layer, still including its offset.
    #[must_use]
    pub fn at(&self, p: [f32; 2]) -> [f32; 2] {
        map(self.affine, self.bend.as_ref(), self.offset, p)
    }
}

pub(super) fn map(
    m: [f32; 6],
    bend: Option<&PinWarp>,
    offset: [i64; 2],
    [x, y]: [f32; 2],
) -> [f32; 2] {
    let point = [m[0] * x + m[1] * y + m[4], m[2] * x + m[3] * y + m[5]];
    bend.map_or(point, |warp| warp.at(point, offset))
}

impl FrameView {
    pub(super) fn bend(&self, layer: EntityId) -> Option<&PinWarp> {
        self.pins
            .iter()
            .find(|(id, _)| *id == layer)
            .map(|(_, pins)| pins)
    }

    /// Map through both the layer's affine ancestors and its animated pins.
    #[must_use]
    pub fn sample_map(&self, arena: &Arena, layer: EntityId) -> Option<SampleMap> {
        let bend = self.bend(layer).cloned();
        let affine = self
            .warp(arena, layer)
            .or_else(|| bend.as_ref().map(|_| IDENTITY))?;
        let offset = sue_model::picture::LayerStyle::of(arena.get_by_id(layer).ok()?).offset;
        Some(SampleMap {
            affine,
            offset,
            bend,
        })
    }
}
