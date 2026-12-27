//! A World Space layer viewed through a single perspective camera.
//! Drawings stay in their source rasters. Only models need intermediate
//! color and depth images. Each worker reuses one list of hits per band.

use sue_core::{Arena, EntityId, PixelFormat, RasterTile2D};
use sue_model::picture::{self, LayerStyle};

use crate::composite::{FrameView, LiveStroke, SampleMap};
use crate::three::{self, Camera, Placement, View3D, surface::in_bands};
use crate::{doc, warp};

#[cfg(test)]
mod actors;
mod coverage;
mod mapping;
mod model;
mod plane;
#[cfg(test)]
mod tests;

pub use mapping::{Drawing, Pick, drawing, pick};

const FRAME: ([f32; 3], f32) = ([0.; 3], 2.);

/// Draw the visible members of a world into a transparent picture-sized
/// raster. The caller composites the camera layer's own style and folders.
/// A fast view or an explicit shrink requests a preview, still returned at
/// the full canvas size. No model or drawing is changed by the projection.
#[must_use]
pub fn render(
    arena: &Arena,
    picture: EntityId,
    world: EntityId,
    view: &View3D,
    size: [u32; 2],
    frame: Option<&FrameView>,
    drafts: bool,
) -> Option<RasterTile2D> {
    render_live(arena, picture, world, view, size, frame, drafts, None)
}

/// As [`render`], including unpublished brush pixels on the working plane.
#[allow(
    clippy::too_many_arguments,
    reason = "same camera and frame, with a live stroke"
)]
#[must_use]
pub fn render_live(
    arena: &Arena,
    picture: EntityId,
    world: EntityId,
    view: &View3D,
    size: [u32; 2],
    frame: Option<&FrameView>,
    drafts: bool,
    live: Option<&dyn LiveStroke>,
) -> Option<RasterTile2D> {
    let shot = Shot::new(arena, picture, world, view, size, frame, drafts)?;
    paint(&shot, live, true)
}

struct Shot<'a> {
    arena: &'a Arena,
    picture: EntityId,
    world: EntityId,
    size: [u32; 2],
    frame: Option<&'a FrameView>,
    drafts: bool,
    view: View3D,
    camera: Camera,
    editing: Option<EntityId>,
    placements: std::cell::RefCell<super::parent::Resolver<'a>>,
}

impl<'a> Shot<'a> {
    fn new(
        arena: &'a Arena,
        picture: EntityId,
        world: EntityId,
        view: &View3D,
        size: [u32; 2],
        frame: Option<&'a FrameView>,
        drafts: bool,
    ) -> Option<Self> {
        if !super::is_world(arena, world)
            || picture::picture_of(arena, world) != Some(picture)
            || size != picture::size(arena.get_by_id(picture).ok()?)?
            || size.into_iter().max()? > doc::MAX_SIDE
            || size.contains(&0)
        {
            return None;
        }
        let longest = size[0].max(size[1]);
        let editing = frame
            .filter(|f| f.world_guide)
            .and_then(|f| f.world_edit)
            .filter(|id| super::owner(arena, *id) == Some(world) && !three::is_3d(arena, *id));
        let preview = if editing.is_some() {
            longest.div_ceil(960)
        } else if view.fast {
            longest.div_ceil(1024)
        } else {
            1
        };
        let view = View3D {
            shrink: view.shrink.clamp(preview, longest),
            ..*view
        };
        Some(Self {
            arena,
            picture,
            world,
            size,
            frame,
            drafts,
            view,
            editing,
            camera: Camera::new(&view, size, FRAME),
            placements: std::cell::RefCell::new(super::parent::Resolver::new(arena, world, frame)),
        })
    }

    fn place(&self, id: EntityId) -> Option<Placement> {
        self.placements.borrow_mut().placement(id)
    }

    fn plane(&self, id: EntityId) -> Option<plane::Projection> {
        let facing = super::faces_camera(self.arena, self.world, id);
        plane::Projection::new(&self.camera, self.size, &self.place(id)?, facing)
    }

    // The compositor already applies motion around the camera. A folder
    // outside the world must not move a source for a second time.
    fn local_frame(&self, outside: &[EntityId]) -> Option<FrameView> {
        let mut local = self.frame.filter(|_| !outside.is_empty())?.clone();
        local.moves.retain(|(id, _)| !outside.contains(id));
        local.cameras.retain(|(id, _)| !outside.contains(id));
        Some(local)
    }

    // Picking consumes each model immediately so only one set of color
    // and depth buffers is live. Drawing keeps the passes for all rays.
    fn passes(
        &self,
        live: Option<&'a dyn LiveStroke>,
        probe: Option<[f32; 2]>,
        cull: bool,
        mut visit: impl FnMut(Pass<'a>),
    ) -> Option<()> {
        let arena = self.arena;
        let outside = doc::folders_around(arena, self.world);
        let local = self.local_frame(&outside);
        let frame = local.as_ref().or(self.frame);
        let dpi = arena
            .get_by_id(self.picture)
            .ok()?
            .property(picture::DPI)
            .and_then(sue_core::Value::as_f64)
            .unwrap_or(72.);
        let layers: Vec<_> = super::sources(arena, self.picture, self.world, frame)
            .into_iter()
            .rev()
            .filter(|&id| Some(id) != self.editing)
            .filter_map(|id| {
                let layer = Layer::new(arena, id, frame, &outside, self.drafts, dpi)?;
                Some((id, layer, three::is_3d(arena, id)))
            })
            .collect();
        let models = layers.iter().filter(|(_, _, model)| *model).count();
        let step = model::shrink(self.size, self.view.shrink, models);
        for (id, mut layer, model) in layers {
            let source = if model {
                let target = if let Some(at) = probe {
                    let (p, opacity) = layer.locate(at.map(|n| n * self.view.shrink as f32));
                    if opacity <= 0. {
                        continue;
                    }
                    Some(p)
                } else {
                    None
                };
                let Some(model) = model::Model::draw(
                    arena,
                    arena.get_by_id(id).ok()?,
                    frame.and_then(|f| f.figure(id)),
                    &self.place(id)?,
                    &self.view,
                    self.size,
                    step,
                    target,
                    cull,
                ) else {
                    continue;
                };
                Source::Model(model)
            } else {
                let Some(tile) =
                    doc::raster(arena, id).filter(|r| r.format() == PixelFormat::Rgba8)
                else {
                    continue;
                };
                let Some(projection) = self.plane(id) else {
                    continue;
                };
                layer.live = live.filter(|ink| ink.layer() == id).and_then(|ink| {
                    Some(plane::Live {
                        ink,
                        bounds: ink.bounds()?,
                    })
                });
                Source::Plane(tile, projection)
            };
            visit(Pass { id, layer, source });
        }
        Some(())
    }
}

fn paint<'a>(
    shot: &Shot<'a>,
    live: Option<&'a dyn LiveStroke>,
    cull: bool,
) -> Option<RasterTile2D> {
    let size = shot.size;
    let view = &shot.view;
    let guide = if let Some(id) = shot.editing {
        Some(shot.plane(id)?)
    } else {
        None
    };
    let mut passes = Vec::new();
    shot.passes(live, None, cull, |pass| passes.push(pass))?;
    let [w, h] = view.grid(size);
    let grid = coverage::Grid::new(&passes, [w, h], view.shrink, cull);
    if grid.empty() {
        return RasterTile2D::blank(size[0], size[1], PixelFormat::Rgba8).ok();
    }
    let mut output = RasterTile2D::new(w, h, PixelFormat::Rgba8).ok()?;
    let stride = w as usize * 4;
    // A partial preview pixel at the right or bottom edge still samples
    // the picture. Its nominal center can fall outside the drawing.
    let last = size.map(|n| (n as f32 - 0.5) / view.shrink as f32);
    in_bands(output.bytes_mut()?, stride, |first, band| {
        let mut hits = Vec::with_capacity(passes.len());
        for (row, line) in band.chunks_exact_mut(stride).enumerate() {
            let y = ((first + row) as f32 + 0.5).min(last[1]);
            for (x, pixel) in line.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                let mut point = [(x as f32 + 0.5).min(last[0]), y];
                if let Some(plane) = &guide {
                    let Some(at) = plane.screen(point.map(|n| n * view.shrink as f32)) else {
                        continue;
                    };
                    if !(at[0] >= 0. && at[1] >= 0. && at[0] < w as f32 && at[1] < h as f32) {
                        continue;
                    }
                    point = at;
                }
                let candidates = grid.at(point);
                if candidates.is_empty() {
                    continue;
                }
                hits.clear();
                // Only a fully covered hit after filtering, style, mask
                // and opacity can hide another plane. Picture order is
                // stable for ties, but a later plane can cross in front.
                let mut opaque = f32::INFINITY;
                for &index in candidates {
                    if let Some(hit) = passes[index].before(point, view, opaque) {
                        if cull && hit.alpha == 1. && hit.depth < opaque {
                            opaque = hit.depth;
                        }
                        hits.push(hit);
                    }
                }
                *pixel = resolve(&mut hits);
                if guide.is_some() {
                    pixel[3] = (f32::from(pixel[3]) * 0.32).round() as u8;
                }
            }
        }
    });
    drop(passes);
    if view.shrink == 1 {
        return Some(output);
    }
    enlarge(&output, size, view.shrink)
}

fn enlarge(tile: &RasterTile2D, [w, h]: [u32; 2], step: u32) -> Option<RasterTile2D> {
    let pixels = tile.bytes()?;
    let mut out = RasterTile2D::new(w, h, PixelFormat::Rgba8).ok()?;
    let stride = w as usize * 4;
    let source =
        |n: usize, count: u32| ((n as f32 + 0.5) / step as f32).clamp(0.5, count as f32 - 0.5);
    in_bands(out.bytes_mut()?, stride, |first, band| {
        for (row, line) in band.chunks_exact_mut(stride).enumerate() {
            let y = source(first + row, tile.height());
            for (x, pixel) in line.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                *pixel = warp::sample(
                    pixels,
                    tile.width(),
                    tile.height(),
                    source(x, tile.width()),
                    y,
                );
            }
        }
    });
    Some(out)
}

struct Layer<'a> {
    live: Option<plane::Live<'a>>,
    opacity: f32,
    offset: [f32; 2],
    mask: Option<(&'a RasterTile2D, [f32; 2])>,
    motion: Option<SampleMap>,
    affine: Option<[f32; 6]>,
    effects: Option<crate::effects::Effects>,
}

impl<'a> Layer<'a> {
    fn new(
        arena: &'a Arena,
        id: EntityId,
        frame: Option<&FrameView>,
        outside: &[EntityId],
        drafts: bool,
        dpi: f64,
    ) -> Option<Self> {
        let mut opacity = 1.;
        let mut effects = crate::effects::Effects::of(arena.get_by_id(id).ok()?, dpi);
        let offset = LayerStyle::of(arena.get_by_id(id).ok()?)
            .offset
            .map(|n| n as f32);
        for target in std::iter::once(id).chain(doc::folders_around(arena, id)) {
            let style = LayerStyle::of(arena.get_by_id(target).ok()?);
            if !style.visible
                || (!drafts && style.draft)
                || frame.is_some_and(|f| f.hidden.contains(&target))
            {
                return None;
            }
            if !outside.contains(&target) {
                if target != id && effects.color.is_none() {
                    let parent = crate::effects::Effects::of(arena.get_by_id(target).ok()?, dpi);
                    effects.color = parent.color;
                    effects.sub_color = parent.sub_color;
                }
                let amount = frame
                    .and_then(|f| f.opacity_of(target))
                    .unwrap_or(style.opacity)
                    .clamp(0., 1.);
                opacity *= if target == id {
                    effects.laid_opacity(amount)
                } else {
                    amount
                };
            }
        }
        if opacity <= 0. {
            return None;
        }
        let mask = doc::mask_of(arena, id)
            .filter(|_| doc::mask_on(arena, id))
            .and_then(|mask| {
                let own = LayerStyle::of(arena.get_by_id(mask).ok()?)
                    .offset
                    .map(|n| n as f32);
                let at = if doc::mask_linked(arena, id) {
                    [own[0] + offset[0], own[1] + offset[1]]
                } else {
                    own
                };
                Some((doc::raster(arena, mask)?, at))
            });
        Some(Self {
            live: None,
            opacity,
            offset,
            mask,
            motion: frame.and_then(|f| f.sample_map(arena, id)),
            affine: frame
                .filter(|f| !f.pins.iter().any(|(target, _)| *target == id))
                .and_then(|f| f.warp(arena, id)),
            effects: (!effects.is_plain()).then_some(effects),
        })
    }

    // Evaluate local color and tones in source coordinates, before
    // filtering a tilted plane. Effects which need a neighborhood can
    // instead be applied to the whole camera in the ordinary stack.
    fn style(&self, mut hit: Hit, [u, v]: [f32; 2]) -> Option<Hit> {
        if let Some(effect) = &self.effects {
            let [r, g, b] = hit.rgb.map(|n| n / 255.);
            let [r, g, b, a] = effect.apply([r, g, b, hit.alpha], u as u32, v as u32);
            hit.rgb = [r, g, b].map(|n| n * 255.);
            hit.alpha = a;
        }
        (hit.alpha > 0.).then_some(hit)
    }

    // Both masks and motion are defined on the unprojected picture.
    fn locate(&self, point: [f32; 2]) -> ([f32; 2], f32) {
        let [x, y] = self.motion.as_ref().map_or(point, |m| m.at(point));
        let cover = self.mask.map_or(1., |(mask, [mx, my])| {
            doc::cover(mask, (x - mx).floor() as i64, (y - my).floor() as i64)
        });
        (
            [x - self.offset[0], y - self.offset[1]],
            self.opacity * cover,
        )
    }
}

enum Source<'a> {
    Plane(&'a RasterTile2D, plane::Projection),
    Model(model::Model),
}

struct Pass<'a> {
    id: EntityId,
    layer: Layer<'a>,
    source: Source<'a>,
}

impl Pass<'_> {
    // Picking examines each candidate independently.
    fn at(&self, point: [f32; 2], view: &View3D) -> Option<Hit> {
        self.before(point, view, f32::INFINITY)
    }

    fn before(&self, point: [f32; 2], view: &View3D, opaque: f32) -> Option<Hit> {
        match &self.source {
            Source::Plane(tile, projection) => {
                projection.at(point, tile, &self.layer, view.fast, opaque)
            }
            Source::Model(model) => {
                let (p, opacity) = self.layer.locate(point.map(|a| a * view.shrink as f32));
                let hit = self.layer.style(model.at(p, 1.)?, p)?;
                hit.cover(opacity)
            }
        }
    }
}

struct Hit {
    depth: f32,
    rgb: [f32; 3],
    alpha: f32,
}

impl Hit {
    fn cover(mut self, opacity: f32) -> Option<Self> {
        self.alpha *= opacity;
        (self.alpha > 0.).then_some(self)
    }

    fn new(depth: f32, [r, g, b, a]: [u8; 4], opacity: f32) -> Option<Self> {
        let alpha = (f32::from(a) / 255.) * opacity;
        (alpha > 0.).then(|| Self {
            depth,
            rgb: [r, g, b].map(f32::from),
            alpha,
        })
    }
}

// Front to back. Stable sorting retains the upper layer at equal depth.
// A transparent texel contributes neither color nor occlusion.
fn resolve(hits: &mut [Hit]) -> [u8; 4] {
    hits.sort_by(|a, b| a.depth.total_cmp(&b.depth));
    let mut rgb = [0.; 3];
    let mut alpha = 0.;
    for hit in hits {
        let weight = (1. - alpha) * hit.alpha;
        for (sum, channel) in rgb.iter_mut().zip(hit.rgb) {
            *sum += weight * channel;
        }
        alpha += weight;
        if alpha >= 1. {
            break;
        }
    }
    if alpha <= 0. {
        return [0; 4];
    }
    let [r, g, b] = rgb.map(|value| (value / alpha).round() as u8);
    [r, g, b, (alpha * 255.).round() as u8]
}
