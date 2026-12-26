//! A World Space layer viewed through a single perspective camera.
//! Drawings stay in their source rasters. Only models need intermediate
//! color and depth images. Each worker reuses one list of hits per band.

use sue_core::{Arena, EntityId, PixelFormat, RasterTile2D};
use sue_model::picture::{self, LayerStyle};

use crate::composite::{FrameView, SampleMap};
use crate::three::{self, Camera, Placement, View3D, surface::in_bands};
use crate::{doc, warp};

mod model;
mod plane;
#[cfg(test)]
mod tests;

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
    if !super::is_world(arena, world)
        || picture::picture_of(arena, world) != Some(picture)
        || size != picture::size(arena.get_by_id(picture).ok()?)?
        || size.into_iter().max()? > doc::MAX_SIDE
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
    let camera = Camera::new(&view, size, FRAME);
    let facing = super::facing(arena, world);
    let guide = if let Some(id) = editing {
        let at = Placement::of(arena.get_by_id(id).ok()?);
        Some(plane::Projection::new(&camera, size, &at, facing)?)
    } else {
        None
    };

    // A folder containing the world is already applied by the compositor.
    // Leave any other folders on the source, including their animation.
    let outside = doc::folders_around(arena, world);
    let local = frame.filter(|_| !outside.is_empty()).map(|original| {
        let mut local = original.clone();
        local.moves.retain(|(id, _)| !outside.contains(id));
        local.cameras.retain(|(id, _)| !outside.contains(id));
        local
    });
    let frame = local.as_ref().or(frame);
    let dpi = arena
        .get_by_id(picture)
        .ok()?
        .property(picture::DPI)
        .and_then(sue_core::Value::as_f64)
        .unwrap_or(72.);
    let layers: Vec<_> = super::members(arena, picture, world)
        .into_iter()
        .rev()
        .filter(|&id| Some(id) != editing)
        .filter_map(|id| {
            let layer = Layer::new(arena, id, frame, &outside, drafts, dpi)?;
            Some((id, layer))
        })
        .collect();
    let models = layers
        .iter()
        .filter(|(id, _)| three::is_3d(arena, *id))
        .count();
    let step = model::shrink(size, view.shrink, models);
    let mut passes = Vec::with_capacity(layers.len());
    for (id, layer) in layers {
        let entity = arena.get_by_id(id).ok()?;
        let place = frame
            .and_then(|f| f.world_place)
            .filter(|(target, _)| *target == id)
            .map_or_else(|| Placement::of(entity), |(_, at)| at);
        let source = if three::is_3d(arena, id) {
            let Some(model) = model::Model::draw(arena, entity, &place, &view, size, step) else {
                continue;
            };
            Source::Model(model)
        } else {
            let Some(tile) = doc::raster(arena, id).filter(|r| r.format() == PixelFormat::Rgba8)
            else {
                continue;
            };
            let Some(projection) = plane::Projection::new(&camera, size, &place, facing) else {
                continue;
            };
            Source::Plane(tile, projection)
        };
        passes.push(Pass { layer, source });
    }
    if passes.is_empty() {
        return RasterTile2D::blank(size[0], size[1], PixelFormat::Rgba8).ok();
    }
    let [w, h] = view.grid(size);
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
                        *pixel = [0; 4];
                        continue;
                    };
                    if at[0] < 0. || at[1] < 0. || at[0] >= w as f32 || at[1] >= h as f32 {
                        *pixel = [0; 4];
                        continue;
                    }
                    point = at;
                }
                hits.clear();
                for pass in &passes {
                    if let Some(hit) = pass.at(point, &view) {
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
    opacity: f32,
    offset: [f32; 2],
    mask: Option<(&'a RasterTile2D, [f32; 2])>,
    motion: Option<SampleMap>,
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
            opacity,
            offset,
            mask,
            motion: frame.and_then(|f| f.sample_map(arena, id)),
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
    layer: Layer<'a>,
    source: Source<'a>,
}

impl Pass<'_> {
    fn at(&self, point: [f32; 2], view: &View3D) -> Option<Hit> {
        match &self.source {
            Source::Plane(tile, projection) => projection.at(point, tile, &self.layer, view.fast),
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
