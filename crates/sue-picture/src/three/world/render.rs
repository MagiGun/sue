//! A World Space layer viewed through a single perspective camera.
//! Artwork stays in its native layers. Models need intermediate color
//! and depth images. Each worker reuses one list of hits per band.

use std::cell::OnceCell;
use std::collections::HashMap;
use std::sync::Arc;

use sue_core::{Arena, EntityId, PixelFormat, RasterTile2D};
use sue_model::BlendMode;
use sue_model::picture::{self, LayerStyle};

use crate::composite::{Artwork, ArtworkSampler, FrameView, LiveStroke, SampleMap};
use crate::three::{self, Camera, Placement, View3D, Window, surface::in_bands};
use crate::{doc, warp};

#[cfg(test)]
mod actors;
mod coverage;
mod mapping;
mod model;
mod plane;
#[cfg(test)]
mod tests;
mod upscale;
mod window;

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
    // Allow a single full-size reference image in the isolated regression.
    #[cfg(test)]
    reference: bool,
    arena: &'a Arena,
    picture: EntityId,
    world: EntityId,
    size: [u32; 2],
    frame: Option<&'a FrameView>,
    drafts: bool,
    view: View3D,
    camera: Camera,
    editing: Option<EntityId>,
    artwork: OnceCell<HashMap<EntityId, Arc<Artwork<'a>>>>,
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
            .filter(|id| super::owner(arena, *id) == Some(world) && !three::is_3d(arena, *id))
            .map(|id| super::edit_source(arena, id));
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
            #[cfg(test)]
            reference: false,
            arena,
            picture,
            world,
            size,
            frame,
            drafts,
            view,
            editing,
            artwork: OnceCell::new(),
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
        visit: impl FnMut(Pass<'a>),
    ) -> Option<()> {
        let full = Window::full(self.view.grid(self.size));
        self.window_passes(live, probe, full, cull, visit)?
            .then_some(())
    }

    // False requests a smaller output window. Preflight every source
    // before invoking the visitor so an interrupted plan owns no rasters.
    fn window_passes(
        &self,
        live: Option<&'a dyn LiveStroke>,
        probe: Option<[f32; 2]>,
        area: Window,
        cull: bool,
        mut visit: impl FnMut(Pass<'a>),
    ) -> Option<bool> {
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
        // Keep the fast path for gestures, guides and reduced playback.
        // A final image has one sample per pixel regardless of scene size.
        let exact = self.view.shrink == 1 && !self.view.fast && self.editing.is_none();
        let step = if exact {
            1
        } else {
            model::shrink(self.size, self.view.shrink, models)
        };
        let full = Window::full(self.size.map(|n| n.div_ceil(step)));
        let tiled = exact && (probe.is_some() || area != full);
        if exact && probe.is_none() && models > 0 {
            let limit = (model::RETAINED / models).min(model::WORKING);
            #[cfg(test)]
            let limit = if self.reference { usize::MAX } else { limit };
            if area.pixels() > limit {
                return Some(false);
            }
        }
        let mut windows = Vec::new();
        if tiled {
            let mut remaining = model::RETAINED;
            for (_, layer, _) in layers.iter().filter(|(_, _, is_model)| *is_model) {
                let keep = area.source(layer, self.size, probe);
                if let Some(keep) = keep {
                    if keep.padded(self.size).pixels() > model::WORKING || keep.pixels() > remaining
                    {
                        return Some(false);
                    }
                    remaining -= keep.pixels();
                }
                windows.push(keep);
            }
        }
        let mut windows = windows.into_iter();
        for (id, mut layer, model) in layers {
            let source = if model {
                let keep = if tiled {
                    let Some(window) = windows.next()? else {
                        continue;
                    };
                    window
                } else {
                    full
                };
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
                    frame,
                    &self.place(id)?,
                    &self.view,
                    self.size,
                    step,
                    keep,
                    target,
                    cull,
                ) else {
                    continue;
                };
                Source::Model(model)
            } else if arena
                .get_by_id(id)
                .is_ok_and(|entity| super::live::native(arena, entity))
                && super::direct_owner(arena, id) == Some(self.world)
            {
                let Some(projection) = self.plane(id) else {
                    continue;
                };
                // All destination windows and the pick path read the same
                // unprojected picture coordinates. Gather just once per shot.
                let artwork = self.artwork.get_or_init(|| {
                    Artwork::gather(arena, self.picture, self.world, frame, self.drafts)
                });
                let art = artwork.get(&id)?;
                if let Some(tile) = art.raster() {
                    Source::Plane(tile, projection)
                } else {
                    Source::Artwork(Arc::clone(art), projection)
                }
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
        Some(true)
    }
}

fn paint<'a>(
    shot: &Shot<'a>,
    live: Option<&'a dyn LiveStroke>,
    cull: bool,
) -> Option<RasterTile2D> {
    let size = shot.size;
    let area = Window::full(shot.view.grid(size));
    let mut result = None;
    let mut planes = coverage::PlaneBounds::default();
    paint_window(shot, live, cull, area, &mut result, &mut planes)?;
    let Some(output) = result else {
        return RasterTile2D::blank(size[0], size[1], PixelFormat::Rgba8).ok();
    };
    if shot.view.shrink == 1 {
        return Some(output);
    }
    upscale::enlarge(&output, size, shot.view.shrink)
}

fn paint_window<'a>(
    shot: &Shot<'a>,
    live: Option<&'a dyn LiveStroke>,
    cull: bool,
    area: Window,
    output: &mut Option<RasterTile2D>,
    planes: &mut coverage::PlaneBounds,
) -> Option<()> {
    let size = shot.size;
    let view = &shot.view;
    let guide = if let Some(id) = shot.editing {
        Some(shot.plane(id)?)
    } else {
        None
    };
    let mut passes = Vec::new();
    if !shot.window_passes(live, None, area, cull, |pass| passes.push(pass))? {
        for half in area.halves()? {
            paint_window(shot, live, cull, half, output, planes)?;
        }
        return Some(());
    }
    let [w, h] = view.grid(size);
    let grid = if area == Window::full([w, h]) {
        coverage::Grid::new(&passes, [w, h], view.shrink, cull)
    } else {
        coverage::Grid::for_window(&passes, [w, h], view.shrink, cull, area, Some(planes))
    };
    if grid.empty() {
        return Some(());
    }
    if output.is_none() {
        *output = Some(RasterTile2D::new(w, h, PixelFormat::Rgba8).ok()?);
    }
    let output = output.as_mut()?.bytes_mut()?;
    let stride = w as usize * 4;
    // A partial preview pixel at the right or bottom edge still samples
    // the picture. Its nominal center can fall outside the drawing.
    let last = size.map(|n| (n as f32 - 0.5) / view.shrink as f32);
    let rows = &mut output[area.y * stride..area.bottom * stride];
    in_bands(rows, stride, |first, band| {
        let mut hits = Vec::with_capacity(passes.len());
        let mut sampler = ArtworkSampler::default();
        for (row, line) in band.chunks_exact_mut(stride).enumerate() {
            let y = ((area.y + first + row) as f32 + 0.5).min(last[1]);
            let row = &mut line.as_chunks_mut::<4>().0[area.x..area.right];
            for (col, pixel) in row.iter_mut().enumerate() {
                let x = area.x + col;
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
                // Even an opaque Multiply or Screen needs its backdrop.
                // A later candidate can still cross in front of a solid.
                let mut opaque = f32::INFINITY;
                for &index in candidates {
                    let pass = &passes[index];
                    if let Some(hit) = pass.before(point, view, opaque, &mut sampler) {
                        let sample = Sample {
                            hit,
                            blend: pass.layer.blend,
                            order: index,
                        };
                        if cull && sample.solid() {
                            opaque = opaque.min(sample.hit.depth);
                        }
                        hits.push(sample);
                    }
                }
                *pixel = resolve(&mut hits);
                if guide.is_some() {
                    pixel[3] = (f32::from(pixel[3]) * 0.32).round() as u8;
                }
            }
        }
    });
    Some(())
}

struct Mask<'a> {
    tile: &'a RasterTile2D,
    offset: [f32; 2],
}

impl<'a> Mask<'a> {
    fn of(arena: &'a Arena, target: EntityId) -> Option<Self> {
        let id = doc::mask_of(arena, target).filter(|_| doc::mask_on(arena, target))?;
        Some(Self {
            tile: doc::raster(arena, id)?,
            offset: doc::mask_offset(arena, target)?.map(|n| n as f32),
        })
    }

    fn cover(&self, [x, y]: [f32; 2]) -> f32 {
        let [mx, my] = self.offset;
        doc::cover(self.tile, (x - mx).floor() as i64, (y - my).floor() as i64)
    }
}

// An isolated animation track has exactly one visible child. Its mode
// and opacity apply to that child before the track's own mask and style.
struct Cel<'a> {
    blend: BlendMode,
    opacity: f32,
    track_mask: Option<Mask<'a>>,
}

struct Layer<'a> {
    live: Option<plane::Live<'a>>,
    blend: BlendMode,
    opacity: f32,
    offset: [f32; 2],
    mask: Option<Mask<'a>>,
    outer: Vec<Mask<'a>>,
    cel: Option<Cel<'a>>,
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
        let entity = arena.get_by_id(id).ok()?;
        let artwork =
            super::live::native(arena, entity) && super::direct_owner(arena, id).is_some();
        let mut effects = crate::effects::Effects::of(entity, dpi);
        let own = LayerStyle::of(entity);
        let preview = |id| {
            let (target, mode) = frame?.blend_preview?;
            (target == id).then_some(mode)
        };
        let mut blend = preview(id).unwrap_or(own.blend);
        let mut opacity = 1.;
        let mut outer = Vec::new();
        let mut cel = None;
        for target in std::iter::once(id).chain(doc::folders_around(arena, id)) {
            let style = LayerStyle::of(arena.get_by_id(target).ok()?);
            if !style.visible
                || (!drafts && style.draft)
                || frame.is_some_and(|f| f.hidden.contains(&target))
            {
                return None;
            }
            if outside.contains(&target) {
                continue;
            }
            let amount = frame
                .and_then(|f| f.opacity_of(target))
                .unwrap_or(style.opacity)
                .clamp(0., 1.);
            if target == id {
                // A live stack has already applied its own style. Only
                // enclosing folders outside that stack still contribute.
                if !artwork {
                    opacity = effects.laid_opacity(amount);
                }
                continue;
            }
            if !artwork && effects.color.is_none() {
                let parent = crate::effects::Effects::of(arena.get_by_id(target).ok()?, dpi);
                effects.color = parent.color;
                effects.sub_color = parent.sub_color;
            }
            let mask = Mask::of(arena, target);
            if crate::anim::is_animation_folder(arena, target)
                && super::direct_owner(arena, target).is_some()
            {
                let mode = preview(target).unwrap_or_else(|| doc::folder_blend(arena, target));
                if mode != BlendMode::Through {
                    cel = Some(Cel {
                        blend,
                        opacity,
                        track_mask: mask,
                    });
                    blend = mode;
                    opacity = amount;
                    continue;
                }
            }
            outer.extend(mask);
            opacity *= amount;
        }
        if opacity <= 0. || cel.as_ref().is_some_and(|c| c.opacity <= 0.) {
            return None;
        }
        if artwork {
            return Some(Self {
                live: None,
                blend,
                opacity,
                offset: [0.; 2],
                mask: None,
                outer,
                cel,
                motion: None,
                affine: None,
                effects: None,
            });
        }
        Some(Self {
            live: None,
            blend,
            opacity,
            offset: own.offset.map(|n| n as f32),
            mask: Mask::of(arena, id),
            outer,
            cel,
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
    fn style(&self, mut hit: Hit, [u, v]: [f32; 2], point: [f32; 2]) -> Option<Hit> {
        let outer = self.outer_cover(point);
        if self.cel.is_none() {
            hit.alpha *= outer;
        }
        if let Some(effect) = &self.effects {
            let [r, g, b] = hit.rgb.map(|n| n / 255.);
            let [r, g, b, a] = effect.apply([r, g, b, hit.alpha], u as u32, v as u32);
            hit.rgb = [r, g, b].map(|n| n * 255.);
            hit.alpha = a;
        }
        if let Some(cel) = &self.cel {
            let [r, g, b] = hit.rgb.map(|n| n / 255.);
            let [r, g, b, a] = cel
                .blend
                .composite([0.; 4], [r, g, b, hit.alpha * cel.opacity]);
            hit.rgb = [r, g, b].map(|n| n * 255.);
            hit.alpha = a * cel.track_mask.as_ref().map_or(1., |m| m.cover(point)) * outer;
        }
        hit.cover(self.opacity)
    }

    // The layer mask follows the same motion as its source. Through masks
    // stay in picture coordinates and follow the layer mask in the stack.
    fn texel(&self, point: [f32; 2]) -> ([f32; 2], f32) {
        let [x, y] = self.motion.as_ref().map_or(point, |m| m.at(point));
        let cover = self.mask.as_ref().map_or(1., |mask| mask.cover([x, y]));
        ([x - self.offset[0], y - self.offset[1]], cover)
    }

    fn outer_cover(&self, point: [f32; 2]) -> f32 {
        self.outer.iter().fold(1., |a, mask| a * mask.cover(point))
    }

    // Picking and window planning need the combined coverage before they
    // know whether the source contains a drawing or a model at this point.
    fn locate(&self, point: [f32; 2]) -> ([f32; 2], f32) {
        let (p, mut cover) = self.texel(point);
        if let Some(cel) = &self.cel {
            cover *= cel.opacity * cel.track_mask.as_ref().map_or(1., |m| m.cover(point));
        }
        (p, cover * self.outer_cover(point) * self.opacity)
    }
}

enum Source<'a> {
    Plane(&'a RasterTile2D, plane::Projection),
    Artwork(Arc<Artwork<'a>>, plane::Projection),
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
        self.before(point, view, f32::INFINITY, &mut ArtworkSampler::default())
    }

    fn before(
        &self,
        point: [f32; 2],
        view: &View3D,
        opaque: f32,
        sampler: &mut ArtworkSampler,
    ) -> Option<Hit> {
        match &self.source {
            Source::Plane(tile, projection) => {
                projection.at(point, tile, &self.layer, view.fast, opaque)
            }
            Source::Artwork(artwork, projection) => {
                projection.artwork(point, artwork, &self.layer, view.fast, opaque, sampler)
            }
            Source::Model(model) => {
                let point = point.map(|a| a * view.shrink as f32);
                let (p, cover) = self.layer.texel(point);
                self.layer.style(model.at(p, cover)?, p, point)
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

struct Sample {
    hit: Hit,
    blend: BlendMode,
    order: usize,
}

impl Sample {
    fn normal(&self) -> bool {
        matches!(self.blend, BlendMode::Normal | BlendMode::Through)
    }

    fn solid(&self) -> bool {
        self.normal() && self.hit.alpha == 1.
    }
}

// The pass index counts from the top of the layer stack. Break ties
// explicitly so even a long list sorts in place without a scratch image.
fn resolve(hits: &mut [Sample]) -> [u8; 4] {
    hits.sort_unstable_by(|a, b| {
        a.hit
            .depth
            .total_cmp(&b.hit.depth)
            .then(a.order.cmp(&b.order))
    });
    // Preserve the front-to-back path on Normal rays. A hidden blend
    // pass must never change the rounding of a visible Normal stack.
    let mut rgb = [0.; 3];
    let mut alpha = 0.;
    for sample in hits.iter() {
        if !sample.normal() {
            return blended(hits);
        }
        let hit = &sample.hit;
        let weight = (1. - alpha) * hit.alpha;
        for (sum, channel) in rgb.iter_mut().zip(hit.rgb) {
            *sum += weight * channel;
        }
        alpha += weight;
        if hit.alpha == 1. {
            break;
        }
    }
    if alpha <= 0. {
        return [0; 4];
    }
    let [r, g, b] = rgb.map(|value| (value / alpha).round() as u8);
    [r, g, b, (alpha * 255.).round() as u8]
}

// Resolve the visible stack from far to near, including the first solid
// Normal sample. Round only the finished camera pixel to straight RGBA8.
fn blended(hits: &[Sample]) -> [u8; 4] {
    let end = hits
        .iter()
        .position(Sample::solid)
        .map_or(hits.len(), |i| i + 1);
    let mut color = [0.; 4];
    for sample in hits[..end].iter().rev() {
        let [r, g, b] = sample.hit.rgb.map(|v| v / 255.);
        color = sample.blend.composite(color, [r, g, b, sample.hit.alpha]);
    }
    color.map(|v| (v.clamp(0., 1.) * 255.).round() as u8)
}
