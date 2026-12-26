//! A selected stack of 3D layers, rendered through the active layer's
//! camera. This produces a new image. It never rewrites the models,
//! their own cameras or the cached drawing of any source layer.

use std::collections::BTreeSet;

use sue_core::txn::{SetProperty, SpawnEntity};
use sue_core::{Arena, CHILD, Entity, EntityId, PixelFormat, RasterTile2D, Relation};
use sue_model::picture::{self, LayerStyle};
use sue_model::{BlendMode, Domain, Encoded, Geometry, class};

use super::{Match, View3D, editable, is_3d, model_of};
use crate::doc::{self, Edit};
use crate::three::{self, paint::RenderSource};
use crate::{anim, effects};

#[cfg(test)]
mod tests;

const MAX_MODELS: usize = 16;
const MIB: u64 = 1024 * 1024;
const BUDGET: u64 = 320 * MIB;

/// Estimate peak allocations before capturing any buffers. A completed
/// model retains just its depth and straight RGBA, eight bytes per pixel.
/// The renderer only needs one model's channels, lit samples, outline
/// transform and mesh workspace at a time.
fn fits(size: [u32; 2], count: usize, mesh: u64) -> bool {
    let [w, h] = size.map(u64::from);
    let pixels = w * h;
    if w == 0 || h == 0 || w.max(h) > 16384 || count > MAX_MODELS {
        return false;
    }
    let workers = (crate::composite::workers() as u64).clamp(1, h);
    let rows = h.div_ceil(workers * 8).max(2);
    let samples = w * h.min(rows * workers) * 4 * 40;
    let fragments = pixels * count as u64 * 8;
    let workspace = pixels * 88 + samples + 16 * MIB;
    (workspace + fragments).saturating_add(mesh) <= BUDGET && pixels * count as u64 <= 12_000_000
}

fn mesh_cost(entity: &Entity) -> u64 {
    let geometry = entity.ext::<Geometry>().map_or(0, |geometry| {
        geometry.points().len() as u64 * 160 + geometry.count(Domain::Vertex) as u64 * 80
    });
    let source = entity
        .ext::<Encoded>()
        .map_or(0, |file| file.bytes.len() as u64 * 2);
    geometry + source
}

impl RenderSource {
    /// Check the same working-memory limit as a single scene render,
    /// before preparing a model or allocating any image buffers.
    #[must_use]
    pub fn within_budget(model: &Entity, size: [u32; 2]) -> bool {
        fits(size, 1, mesh_cost(model))
    }
}

fn too_large() -> String {
    tr!(
        "scene-snapshot-size",
        count = MAX_MODELS,
        memory = BUDGET / MIB
    )
}

struct Input {
    source: RenderSource,
    view: View3D,
    style: LayerStyle,
    mask: Option<(RasterTile2D, [i64; 2])>,
}

/// Only layer identifiers and the revision to which the result belongs.
struct Stack {
    revision: u64,
    picture: EntityId,
    camera: EntityId,
    layers: Vec<EntityId>,
}

/// Immutable render inputs. Construction only validates and takes
/// shared handles. Call [`Self::render`] on a background worker.
pub struct ScenePlan {
    stack: Stack,
    size: [u32; 2],
    inputs: Vec<Input>,
}

impl ScenePlan {
    /// Use the active layer's lens, pan and viewpoint for all the selected
    /// models. Each keeps its own lights, pose, placement and materials.
    ///
    /// # Errors
    /// Returns an explanation when a single raster cannot safely stand
    /// in for the stack or when the render would exceed the work budget.
    pub fn new(
        arena: &Arena,
        picture: EntityId,
        camera: EntityId,
        others: &[EntityId],
    ) -> Result<Self, String> {
        let missing = || tr!("scene-snapshot-pick");
        let size = arena
            .get_by_id(picture)
            .ok()
            .and_then(picture::size)
            .ok_or_else(missing)?;
        if others.len() > MAX_MODELS {
            return Err(too_large());
        }
        let selected: BTreeSet<_> = others.iter().copied().chain([camera]).collect();
        if selected.len() < 2 || selected.iter().any(|&id| !is_3d(arena, id)) {
            return Err(missing());
        }
        if !fits(size, selected.len(), 0) {
            return Err(too_large());
        }
        let all = picture::layers(arena, picture);
        let top = all
            .iter()
            .rposition(|id| selected.contains(id))
            .ok_or_else(missing)?;
        let layers = all[..=top]
            .iter()
            .rev()
            .take_while(|id| selected.contains(*id))
            .copied()
            .collect::<Vec<_>>();
        let folder = doc::folder_of(arena, camera);
        if layers.len() != selected.len()
            || layers.iter().any(|&id| doc::folder_of(arena, id) != folder)
        {
            return Err(tr!("scene-snapshot-order"));
        }
        if let Some(&above) = all.get(top + 1)
            && arena.get_by_id(above).is_ok_and(|e| LayerStyle::of(e).clip)
        {
            return Err(tr!("scene-snapshot-clipped"));
        }
        let current = View3D::of(arena.get_by_id(camera).map_err(|_| missing())?);
        let mut inputs = Vec::with_capacity(layers.len());
        for &id in &layers {
            let target = arena.get_by_id(id).map_err(|_| missing())?;
            if !editable(arena, id) {
                return Err(tr!("scene-snapshot-hidden", name = target.name()));
            }
            if anim::motion::keyframes_on(target)
                || doc::folders_around(arena, id)
                    .iter()
                    .any(|&folder| anim::is_animation_folder(arena, folder))
                || anim::timeline(arena, picture).is_some_and(|sequence| {
                    anim::setup::track_of_layer(sequence, id).is_some()
                        || anim::track_for_layer(arena, sequence, id).is_some()
                })
            {
                return Err(tr!("scene-snapshot-animated", name = target.name()));
            }
            let style = LayerStyle::of(target);
            let view = Match::Camera.apply(current, View3D::of(target));
            if style.clip
                || style.draft
                || style.blend != BlendMode::Normal
                || !effects::Effects::of(target, 72.).is_plain()
            {
                return Err(tr!("scene-snapshot-style", name = target.name()));
            }
            if view.style == 1 || (view.style == 2 && view.line_width > 20.) {
                return Err(tr!("scene-snapshot-lines", name = target.name()));
            }
            if !doc::raster(arena, id).is_some_and(|tile| [tile.width(), tile.height()] == size) {
                return Err(tr!("scene-snapshot-resize", name = target.name()));
            }
            let model = model_of(arena, id)
                .and_then(|model| arena.get_by_id(model).ok())
                .ok_or_else(missing)?;
            if !fits(size, layers.len(), mesh_cost(model)) {
                return Err(too_large());
            }
            let source =
                RenderSource::capture(arena, model).ok_or_else(|| tr!("cannot-draw-the-model"))?;
            let mask =
                if let Some(mid) = doc::mask_of(arena, id).filter(|_| doc::mask_on(arena, id)) {
                    let tile = doc::raster(arena, mid).ok_or_else(missing)?;
                    let mut offset =
                        LayerStyle::of(arena.get_by_id(mid).map_err(|_| missing())?).offset;
                    if doc::mask_linked(arena, id) {
                        for (value, shift) in offset.iter_mut().zip(style.offset) {
                            *value = value.checked_add(shift).ok_or_else(missing)?;
                        }
                    }
                    Some((tile.clone(), offset))
                } else {
                    None
                };
            inputs.push(Input {
                source,
                view,
                style,
                mask,
            });
        }
        let stack = Stack {
            revision: arena.revision(),
            picture,
            camera,
            layers,
        };
        Ok(Self {
            stack,
            size,
            inputs,
        })
    }

    /// Number of selected models, including the one carrying the camera.
    #[must_use]
    pub fn count(&self) -> usize {
        self.inputs.len()
    }

    /// Width and height of the final raster in picture pixels.
    #[must_use]
    pub fn size(&self) -> [u32; 2] {
        self.size
    }

    /// Render each model once. Retain only RGBA and camera-space depth
    /// between passes. Report progress between models and row groups.
    /// Return false from `progress` to cancel without producing an edit.
    ///
    /// # Errors
    /// Cancellation, an invalid source or a completely empty image.
    pub fn render(self, mut progress: impl FnMut(f32) -> bool) -> Result<SceneSnapshot, String> {
        let mut passes = Vec::with_capacity(self.inputs.len());
        let count = self.inputs.len() as f32;
        for (index, input) in self.inputs.into_iter().enumerate() {
            if !progress(0.8 * index as f32 / count) {
                return Err(tr!("cancel"));
            }
            let buffers = input
                .source
                .render(&input.view, self.size)
                .ok_or_else(|| tr!("cannot-draw-the-model"))?;
            if !progress(0.8 * (index as f32 + 0.5) / count) {
                return Err(tr!("cancel"));
            }
            let color =
                three::draw(&buffers, &input.view).ok_or_else(|| tr!("cannot-draw-the-model"))?;
            let depth = outline_depth(buffers, &color, &input.view);
            passes.push(Pass {
                color,
                depth,
                style: input.style,
                mask: input.mask,
            });
        }
        let [w, h] = self.size;
        let mut pixels = vec![0; w as usize * h as usize * 4];
        let mut any = false;
        let mut fragments = [Fragment::default(); MAX_MODELS];
        for (y, row) in pixels.chunks_exact_mut(w as usize * 4).enumerate() {
            if y % 16 == 0 && !progress(0.8 + 0.2 * y as f32 / h as f32) {
                return Err(tr!("cancel"));
            }
            for (x, pixel) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                *pixel = resolve(&passes, x as i64, y as i64, &mut fragments);
                any |= pixel[3] > 0;
            }
        }
        drop(passes);
        if !progress(1.) {
            return Err(tr!("cancel"));
        }
        if !any {
            return Err(tr!("scene-snapshot-empty"));
        }
        let tile = RasterTile2D::from_bytes(w, h, PixelFormat::Rgba8, pixels)
            .map_err(|error| error.to_string())?;
        Ok(SceneSnapshot {
            stack: self.stack,
            tile,
        })
    }
}

/// A wide ink contour can extend past the surface. Give those pixels
/// the nearest original surface sample's depth, without growing from
/// already extended pixels. Reuse the completed lighting channel for
/// this pass. A floor shadow alone stays behind every object.
pub(in crate::three) fn outline_depth(
    mut buffers: three::Buffers,
    color: &RasterTile2D,
    view: &View3D,
) -> Vec<f32> {
    if view.style == 0 || view.line_width <= 1. || view.line_opacity <= 0. {
        return buffers.depth;
    }
    let Some(pixels) = color.bytes() else {
        return buffers.depth;
    };
    let radius = (view.line_width * 0.5).ceil() as usize + 1;
    let [w, h] = buffers.size.map(|v| v as usize);
    let mut out = std::mem::take(&mut buffers.light);
    out.copy_from_slice(&buffers.depth);
    for (at, pixel) in pixels.as_chunks::<4>().0.iter().enumerate() {
        if pixel[3] == 0 || buffers.covered(at) {
            continue;
        }
        let floor = buffers.floor.get(at).copied().unwrap_or(0.);
        if pixel[3] <= (floor * 0.38 * 255.).round() as u8 {
            continue;
        }
        let (x, y) = (at % w, at / w);
        let mut closest = usize::MAX;
        for v in y.saturating_sub(radius)..=(y + radius).min(h - 1) {
            for u in x.saturating_sub(radius)..=(x + radius).min(w - 1) {
                let z = buffers.depth[v * w + u];
                if !z.is_finite() {
                    continue;
                }
                let distance = v.abs_diff(y).pow(2) + u.abs_diff(x).pow(2);
                if distance < closest || (distance == closest && z < out[at]) {
                    out[at] = z;
                    closest = distance;
                }
            }
        }
    }
    out
}

struct Pass {
    color: RasterTile2D,
    depth: Vec<f32>,
    style: LayerStyle,
    mask: Option<(RasterTile2D, [i64; 2])>,
}

#[derive(Clone, Copy, Default)]
struct Fragment {
    depth: f32,
    color: [u8; 3],
    alpha: f32,
}

impl Pass {
    fn at(&self, x: i64, y: i64) -> Option<Fragment> {
        let u = x.checked_sub(self.style.offset[0])?;
        let v = y.checked_sub(self.style.offset[1])?;
        if !(0..i64::from(self.color.width())).contains(&u)
            || !(0..i64::from(self.color.height())).contains(&v)
        {
            return None;
        }
        let index = v as usize * self.color.width() as usize + u as usize;
        let [r, g, b, a] = self.color.bytes()?.as_chunks::<4>().0[index];
        if a == 0 {
            return None;
        }
        let mut alpha = (f32::from(a) / 255.) * self.style.opacity;
        if let Some((tile, offset)) = &self.mask {
            alpha *= doc::cover(tile, x.checked_sub(offset[0])?, y.checked_sub(offset[1])?);
        }
        (alpha > 0.).then_some(Fragment {
            depth: self.depth[index],
            color: [r, g, b],
            alpha,
        })
    }
}

/// Front-to-back straight-alpha compositing. Insert strictly nearer
/// fragments first, so ties retain the original top-to-bottom order.
/// A fractional mask or antialiased edge reveals all farther layers.
fn resolve(passes: &[Pass], x: i64, y: i64, fragments: &mut [Fragment; MAX_MODELS]) -> [u8; 4] {
    let mut count = 0;
    for pass in passes {
        let Some(sample) = pass.at(x, y) else {
            continue;
        };
        let mut slot = count;
        while slot > 0 && fragments[slot - 1].depth > sample.depth {
            fragments[slot] = fragments[slot - 1];
            slot -= 1;
        }
        fragments[slot] = sample;
        count += 1;
    }
    if count == 0 {
        return [0; 4];
    }
    let mut rgb = [0.; 3];
    let mut alpha = 0.;
    for sample in &fragments[..count] {
        let weight = sample.alpha * (1. - alpha);
        for (channel, color) in rgb.iter_mut().zip(sample.color) {
            *channel += f32::from(color) * weight;
        }
        alpha += weight;
        if alpha >= 1. {
            break;
        }
    }
    let [r, g, b] = rgb.map(|value| (value / alpha).round() as u8);
    [r, g, b, (alpha * 255.).round() as u8]
}

/// The reviewed pixels and their source identities. The same shared
/// raster shown in the preview becomes the new layer on acceptance.
pub struct SceneSnapshot {
    stack: Stack,
    tile: RasterTile2D,
}

impl SceneSnapshot {
    /// Finished full-size image.
    #[must_use]
    pub fn raster(&self) -> &RasterTile2D {
        &self.tile
    }

    /// Insert the reviewed snapshot above its sources in the same folder.
    /// Hide the source layers together, leaving their selection alone.
    ///
    /// # Errors
    /// A change to the document, active camera or selection invalidates
    /// the result. No properties have changed at the point of rejection.
    pub fn into_edit(
        self,
        arena: &Arena,
        picture: EntityId,
        camera: EntityId,
        others: &[EntityId],
    ) -> Result<(Edit, EntityId), String> {
        let stack = self.stack;
        if stack.revision != arena.revision()
            || stack.picture != picture
            || stack.camera != camera
            || others.len() > MAX_MODELS
            || others
                .iter()
                .copied()
                .chain([camera])
                .collect::<BTreeSet<_>>()
                != stack.layers.iter().copied().collect()
        {
            return Err(tr!("scene-snapshot-stale"));
        }
        let layer = Entity::new(tr!("scene-snapshot-layer"), self.tile).with_class(class::LAYER);
        let id = layer.id();
        let (mut orders, folder) = doc::landing(arena, picture, stack.layers.first().copied(), 1);
        let order = orders.pop().ok_or_else(|| tr!("scene-snapshot-stale"))?;
        let mut add =
            SpawnEntity::new(layer).with_relation(Relation::new(picture, CHILD, id).ordered(order));
        if let Some(folder) = folder {
            add = add.with_relation(Relation::new(folder, doc::MEMBER, id));
        }
        let mut edit = Edit::new(tr!("scene-snapshot")).then(add);
        for source in stack.layers {
            edit = edit.then(SetProperty::new(source, picture::VISIBLE, false));
        }
        Ok((edit, id))
    }
}
