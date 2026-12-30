//! What a World Space camera sees, one thing at a time, for compositing:
//! its colors, light, shadow and ink, and for every pixel how far away
//! it is, which layers it shows and where it goes by the next frame.
//! Everything comes from the ordinary renderer.

pub mod crypto;
mod motion;

use std::collections::HashMap;

use super::{
    Arena, ArtworkSampler, EntityId, FrameView, Layer, Pass, Rays, Sample, Shot, View3D, Window,
    coverage, in_bands, mapping,
};
use crate::three::{Finish, Shape};

/// How much of the picture is drawn. Each adds one thing to the one
/// before it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Stage {
    /// Every surface in its own colors.
    Color,
    /// Shaded, with shine and fog.
    Light,
    /// With what the light cannot reach, and the shadow on the floor.
    Shadow,
    /// With the lines: the finished picture.
    #[default]
    Ink,
}

impl Stage {
    /// All of them, in order.
    pub const ALL: [Self; 4] = [Self::Color, Self::Light, Self::Shadow, Self::Ink];

    pub(super) fn shadows(self) -> bool {
        matches!(self, Self::Shadow | Self::Ink)
    }

    /// Takes out of a model what comes later.
    pub(super) fn prepare(self, shape: &mut Shape, view: &mut View3D) {
        if self == Self::Ink {
            return;
        }
        // A model drawn as lines alone has no surface to show here either.
        if view.style != 1 {
            view.style = 0;
        }
        view.line_opacity = 0.;
        if !self.shadows() {
            view.shadows = false;
            view.floor = false;
        }
        if self == Self::Color {
            view.fog = 0.;
        }
        if let Shape::Surface(surface, _) = shape {
            surface.guides.clear();
            if self == Self::Color {
                // Without gloss, but with the holes.
                surface.finishes = if surface.finishes.iter().all(Finish::is_solid) {
                    Default::default()
                } else {
                    surface.finishes.iter().map(|f| f.matte()).collect()
                };
            }
        }
    }
}

/// The data behind every pixel of a World Space picture, on the canvas.
/// `next` is the frame its motion goes to.
#[must_use]
pub fn surfaces(
    arena: &Arena,
    picture: EntityId,
    world: EntityId,
    size: [u32; 2],
    frame: Option<&FrameView>,
    next: Option<&FrameView>,
) -> Option<Surfaces> {
    let shot = shot(arena, picture, world, size, frame)?;
    let layer = Layer::new(arena, world, frame, &[], false, 72.)?;
    let seen = Seen::of(&shot)?;
    let moves = next
        .and_then(|_| self::shot(arena, picture, world, size, next))
        .and_then(|next| motion::vectors(&shot, &next, &seen));
    let there = mapping::LayerMap::new(arena, world, next)?;
    let mut out = Surfaces::blank(size);
    let width = size[0] as usize;
    let mut rows: Vec<_> = out
        .depth
        .chunks_exact_mut(width)
        .zip(out.ids.chunks_exact_mut(width))
        .zip(out.motion.chunks_exact_mut(width))
        .collect();
    in_bands(&mut rows, 1, |first, band| {
        for (y, ((depth, ids), motion)) in band.iter_mut().enumerate() {
            for x in 0..width {
                let canvas = [x as f32 + 0.5, (first + y) as f32 + 0.5];
                let (at, cover) = layer.locate(canvas);
                if cover <= 0. || !mapping::inside(at, size) {
                    continue;
                }
                let index = at[1] as usize * width + at[0] as usize;
                depth[x] = seen.depth[index];
                ids[x] = seen.ids[index];
                for rank in ids[x].as_chunks_mut::<2>().0 {
                    rank[1] *= cover;
                }
                if let Some(moves) = &moves
                    && seen.owner[index] != 0
                    && let [dx, dy] = moves[index]
                    && let Some(end) = there.forward(there.picture([at[0] + dx, at[1] + dy]))
                {
                    motion[x] = [end[0] - canvas[0], end[1] - canvas[1]];
                }
            }
        }
    });
    Some(out)
}

fn shot<'a>(
    arena: &'a Arena,
    picture: EntityId,
    world: EntityId,
    size: [u32; 2],
    frame: Option<&'a FrameView>,
) -> Option<Shot<'a>> {
    let own = || arena.get_by_id(world).ok().map(View3D::of);
    let view = View3D {
        shrink: 1,
        fast: false,
        ..frame.and_then(|f| f.view_3d(world)).or_else(own)?
    };
    Shot::new(arena, picture, world, &view, size, frame, false)
}

/// The distance of a pixel that shows no surface: far, yet a number that
/// survives filters and blurs.
pub const FAR: f32 = 1e10;

/// The data of every pixel, row by row.
pub struct Surfaces {
    /// How far the nearest surface is along the camera's axis.
    pub depth: Vec<f32>,
    /// The layers it shows as Cryptomatte ranks: an id and how much of the
    /// pixel is its, the largest first.
    pub ids: Vec<[f32; 2 * crypto::RANKS]>,
    /// How many pixels right and down the surface is on the next frame.
    pub motion: Vec<[f32; 2]>,
}

impl Surfaces {
    /// Nothing anywhere.
    #[must_use]
    pub fn blank([width, height]: [u32; 2]) -> Self {
        let count = width as usize * height as usize;
        Self {
            depth: vec![FAR; count],
            ids: vec![[0.; _]; count],
            motion: vec![[0.; 2]; count],
        }
    }
}

/// The same for the camera's own image, before its layer moves it.
struct Seen {
    /// The nearest layer, counted from 1 in `sources`.
    owner: Vec<u32>,
    sources: Vec<EntityId>,
    depth: Vec<f32>,
    ids: Vec<[f32; 2 * crypto::RANKS]>,
}

impl Seen {
    fn of(shot: &Shot<'_>) -> Option<Self> {
        let blank = Surfaces::blank(shot.size);
        let mut seen = Self {
            owner: vec![0; blank.depth.len()],
            sources: super::super::sources(shot.arena, shot.picture, shot.world, shot.frame),
            depth: blank.depth,
            ids: blank.ids,
        };
        let names = crypto::names(shot.arena, shot.picture, shot.world);
        let codes: HashMap<_, _> = names
            .into_iter()
            .map(|(member, _, id)| (member, id))
            .collect();
        let mut planes = coverage::PlaneBounds::default();
        seen.window(shot, &codes, Window::full(shot.size), &mut planes)?;
        Some(seen)
    }

    fn window(
        &mut self,
        shot: &Shot<'_>,
        codes: &HashMap<EntityId, u32>,
        area: Window,
        planes: &mut coverage::PlaneBounds,
    ) -> Option<()> {
        let mut passes = Vec::new();
        if !shot.window_passes(None, None, area, true, |pass| passes.push(pass))? {
            for half in area.halves()? {
                self.window(shot, codes, half, planes)?;
            }
            return Some(());
        }
        let grid = coverage::Grid::for_window(&passes, shot.size, 1, true, area, Some(planes));
        if grid.empty() {
            return Some(());
        }
        // The layer and the matte each pass counts for.
        let known: Vec<(u32, u32)> = passes
            .iter()
            .map(|Pass { id, .. }| {
                let place = self.sources.iter().position(|source| source == id);
                let member = super::super::member(shot.arena, *id);
                let code = codes.get(&member).copied().unwrap_or(0);
                (place.map_or(0, |place| place as u32 + 1), code)
            })
            .collect();
        let rays = Rays::new(shot, &passes, true);
        let width = shot.size[0] as usize;
        let range = area.y * width..area.bottom * width;
        let mut rows: Vec<_> = self.owner[range.clone()]
            .chunks_exact_mut(width)
            .zip(self.depth[range.clone()].chunks_exact_mut(width))
            .zip(self.ids[range].chunks_exact_mut(width))
            .collect();
        in_bands(&mut rows, 1, |first, band| {
            let mut hits: Vec<Sample> = Vec::with_capacity(passes.len());
            let mut sampler = ArtworkSampler::default();
            let mut ranks = crypto::Ranks::default();
            for (row, ((owner, depth), ids)) in band.iter_mut().enumerate() {
                let y = area.y + first + row;
                for x in grid.span(area, y) {
                    let point = [x as f32 + 0.5, y as f32 + 0.5];
                    let candidates = grid.at(point);
                    if candidates.is_empty() {
                        continue;
                    }
                    rays.sample(point, candidates, &mut hits, &mut sampler);
                    // A shadow on the floor belongs to no surface.
                    let mut left = 1.;
                    for sample in hits.iter().filter(|s| s.hit.depth.is_finite()) {
                        let (place, code) = known[sample.order];
                        if owner[x] == 0 {
                            owner[x] = place;
                            depth[x] = sample.hit.depth;
                        }
                        let alpha = sample.hit.alpha.clamp(0., 1.);
                        ranks.add(code, left * alpha);
                        left *= 1. - alpha;
                        if left <= 0. {
                            break;
                        }
                    }
                    ids[x] = ranks.take();
                }
            }
        });
        Some(())
    }
}
