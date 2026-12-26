//! Paint on the visible surface of an imported model. The original file
//! stays intact. Each painted material owns a transparent RGBA raster,
//! attached by a reference from its model. Pose and camera edits see the
//! same raster as ordinary redraws, and edits touch only changed pixels.

use sue_brush::paint::lay::{Lay, lay_field};
use sue_core::txn::{RasterEdit, SpawnEntity};
use sue_core::{Arena, Entity, EntityId, PixelFormat, REF, RasterTile2D, Relation, Value};
use sue_model::BlendMode;

use super::surface::render_coated;
use super::{Buffers, Placement, Surface, View3D};
use crate::doc::{self, Edit};
use crate::figure::{self, Body, Pose};
use crate::model3d::{COLORS, Materials};

mod project;
mod reference;
#[cfg(test)]
mod tests;
mod textures;

pub use reference::Reference;

/// The non-destructive texture painted onto one material of a model.
pub const CLASS: &str = "sue.model.texture";
/// Material slot on the model that refers to this texture.
pub const SLOT: &str = "model.texture.slot";
/// One MiB of RGBA8 pixels for each material that actually received paint.
pub const SIDE: u32 = 512;

fn visible(model: &Entity) -> bool {
    model
        .property(COLORS)
        .and_then(Value::as_bool)
        .unwrap_or(true)
}

fn textures(arena: &Arena, model: EntityId) -> impl Iterator<Item = (usize, EntityId)> + '_ {
    arena
        .relations()
        .targets(model, REF)
        .into_iter()
        .filter_map(move |id| {
            let entity = arena.get_by_id(id).ok()?;
            if entity.class() != CLASS {
                return None;
            }
            let slot = usize::try_from(entity.property(SLOT)?.as_i64()?).ok()?;
            Some((slot, id))
        })
}

/// The paint texture of a material, if it has received paint.
#[must_use]
pub fn texture_of(arena: &Arena, model: EntityId, slot: usize) -> Option<EntityId> {
    textures(arena, model).find_map(|(i, id)| (i == slot).then_some(id))
}

/// Whether drawing this model requires per-pixel paint sampling.
#[must_use]
pub fn has_paint(arena: &Arena, model: EntityId) -> bool {
    textures(arena, model).next().is_some()
}

fn valid(tile: &RasterTile2D) -> bool {
    tile.format() == PixelFormat::Rgba8 && tile.width() == SIDE && tile.height() == SIDE
}

/// Only references are passed to the rasterizer. One texture can be
/// substituted while a transaction is being prepared.
pub(super) struct Coats<'a> {
    materials: Materials,
    slots: Vec<Option<&'a [u8]>>,
}

impl<'a> Coats<'a> {
    pub(super) fn of(arena: &'a Arena, model: &Entity) -> Option<Self> {
        if !visible(model) || !has_paint(arena, model.id()) {
            return None;
        }
        let materials = Materials::of(model)?;
        Some(Self::new(arena, model.id(), materials))
    }

    fn new(arena: &'a Arena, model: EntityId, materials: Materials) -> Self {
        let mut slots = vec![None; materials.slots().len()];
        for (index, id) in textures(arena, model) {
            if let Some(slot) = slots.get_mut(index)
                && let Some(texture) = doc::raster(arena, id).filter(|r| valid(r))
            {
                *slot = texture.bytes();
            }
        }
        Self { materials, slots }
    }

    /// Sample four premultiplied texels and place them over the base
    /// material before lighting. Empty texels keep the original color.
    pub(super) fn over(&self, face: usize, weights: [f32; 3], base: [f32; 3]) -> [f32; 3] {
        let Some(Some(bytes)) = self
            .materials
            .slot_of(face)
            .and_then(|slot| self.slots.get(slot))
        else {
            return base;
        };
        let Some([a, b, c]) = self.materials.uv_of(face) else {
            return base;
        };
        let [u, v] = [0, 1].map(|k| {
            let coord = weights[0] * a[k] + weights[1] * b[k] + weights[2] * c[k];
            (coord - coord.floor()) * SIDE as f32 - 0.5
        });
        let (x, y) = (u.floor() as i32, v.floor() as i32);
        let (fx, fy) = (u - x as f32, v - y as f32);
        let wrap = |n: i32| n.rem_euclid(SIDE as i32) as usize;
        let mut rgba = [0.0; 4];
        for (row, wy) in [(y, 1.0 - fy), (y + 1, fy)] {
            for (col, wx) in [(x, 1.0 - fx), (x + 1, fx)] {
                let at = (wrap(row) * SIDE as usize + wrap(col)) * 4;
                let alpha = f32::from(bytes[at + 3]) * (wx * wy / 255.0);
                for k in 0..3 {
                    rgba[k] += alpha * f32::from(bytes[at + k]) / 255.0;
                }
                rgba[3] += alpha;
            }
        }
        [0, 1, 2].map(|k| rgba[k] + base[k] * (1.0 - rgba[3]))
    }
}

fn placed(
    model: &Entity,
    materials: &Materials,
    place: &Placement,
) -> Option<(Surface, ([f32; 3], f32))> {
    if figure::is_figure(model) {
        let body = Body {
            place: *place,
            ..Body::of(model)
        };
        Some((figure::surface(&Pose::of(model), &body), body.frame()))
    } else {
        materials.surface(model, place)
    }
}

pub(super) fn render_placed(
    arena: &Arena,
    model: &Entity,
    view: &View3D,
    size: [u32; 2],
    place: &Placement,
) -> Option<Buffers> {
    let Some(coats) = Coats::of(arena, model) else {
        return super::render_model(model, view, size, place);
    };
    let (surface, frame) = placed(model, &coats.materials, place)?;
    Some(render_coated(&surface, view, size, frame, Some(&coats)))
}

/// Immutable inputs for a background scene render. Geometry, retained
/// files and painted tiles all use their existing shared storage. Decode
/// and project the materials on the worker, never while opening a dialog.
pub struct RenderSource {
    model: Entity,
    tiles: Vec<(usize, RasterTile2D)>,
}

impl RenderSource {
    /// Capture the model and painted textures by shared handle before
    /// handing them to [`Self::prepare`] on a worker.
    #[must_use]
    pub fn capture(arena: &Arena, model: &Entity) -> Option<Self> {
        let tiles = textures(arena, model.id())
            .map(|(index, id)| {
                let tile = doc::raster(arena, id).filter(|tile| valid(tile))?;
                Some((index, tile.clone()))
            })
            .collect::<Option<Vec<_>>>()?;
        Some(Self {
            model: model.clone(),
            tiles,
        })
    }

    pub(super) fn render(&self, view: &View3D, size: [u32; 2]) -> Option<Buffers> {
        let model = &self.model;
        let place = Placement::of(model);
        if self.tiles.is_empty() || !visible(model) {
            return super::render_model(model, view, size, &place);
        }
        let materials = Materials::of(model)?;
        let mut slots = vec![None; materials.slots().len()];
        for (index, tile) in &self.tiles {
            *slots.get_mut(*index)? = Some(tile.bytes()?);
        }
        let coats = Coats { materials, slots };
        let (surface, frame) = placed(model, &coats.materials, &place)?;
        Some(render_coated(&surface, view, size, frame, Some(&coats)))
    }
}

pub(crate) fn render_posed(
    arena: &Arena,
    model: EntityId,
    pose: &Pose,
    body: &Body,
    view: &View3D,
    size: [u32; 2],
) -> Buffers {
    let coats = arena
        .get_by_id(model)
        .ok()
        .and_then(|m| Coats::of(arena, m));
    render_coated(
        &figure::surface(pose, body),
        view,
        size,
        body.frame(),
        coats.as_ref(),
    )
}

/// A pressure-sensitive round brush, measured on the canvas. Erasing
/// reveals the material's original color and texture again.
#[derive(Clone, Copy, Debug)]
pub struct Brush {
    /// Full-pressure diameter in canvas pixels.
    pub size: f32,
    /// Strength of the opaque center, 0 to 1.
    pub hardness: f32,
    /// Opacity for the whole stroke, 0 to 1.
    pub opacity: f32,
    /// Straight sRGB drawing color.
    pub color: [u8; 3],
    /// Erase the added paint.
    pub erase: bool,
}

impl Default for Brush {
    fn default() -> Self {
        Self {
            size: 18.,
            hardness: 0.85,
            opacity: 1.,
            color: [0; 3],
            erase: false,
        }
    }
}

/// A sample in the local canvas pixels of the 3D layer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    /// Position in pixels.
    pub pos: [f32; 2],
    /// Pressure, or 1 for a mouse.
    pub pressure: f32,
}

impl Point {
    /// Diameter as shown by the stroke guide.
    #[must_use]
    pub fn diameter(self, brush: Brush) -> f32 {
        brush.size * (0.2 + 0.8 * self.pressure)
    }
}

/// While a stroke is down only its guide and samples are kept. Cancel
/// drops these and the arena never sees a partial paint or preview.
#[derive(Debug)]
pub struct Stroke {
    layer: EntityId,
    model: EntityId,
    time: Option<sue_core::Time>,
    slot: usize,
    revision: [u64; 2],
    brush: Brush,
    points: Vec<Point>,
    length: f32,
    too_long: bool,
}

impl Stroke {
    /// Begin on an imported, visible material with texture coordinates.
    #[must_use]
    pub fn start(
        arena: &Arena,
        layer: EntityId,
        slot: usize,
        brush: Brush,
        point: Point,
    ) -> Option<Self> {
        Self::start_at(arena, layer, slot, brush, point, None)
    }

    /// Keep the playhead time for projecting this stroke onto the model.
    #[must_use]
    pub fn start_at(
        arena: &Arena,
        layer: EntityId,
        slot: usize,
        brush: Brush,
        point: Point,
        time: Option<sue_core::Time>,
    ) -> Option<Self> {
        let model = arena.get_by_id(super::model_of(arena, layer)?).ok()?;
        let target = arena.get_by_id(layer).ok()?;
        if !super::is_3d(arena, layer)
            || !visible(model)
            || sue_model::picture::is_locked(target)
            || View3D::of(target).style == 1
            || !brush.size.is_finite()
            || !brush.opacity.is_finite()
            || !brush.hardness.is_finite()
            || Materials::of(model)?.slots().get(slot)?.mapped == 0
        {
            return None;
        }
        let mut stroke = Self {
            layer,
            model: model.id(),
            time,
            slot,
            revision: [target.revision(), model.revision()],
            brush: Brush {
                size: brush.size.clamp(1., 256.),
                hardness: brush.hardness.clamp(0., 1.),
                opacity: brush.opacity.clamp(0., 1.),
                ..brush
            },
            points: Vec::new(),
            length: 0.,
            too_long: false,
        };
        stroke.push(point);
        (!stroke.points.is_empty()).then_some(stroke)
    }

    /// Add a sample, ignoring duplicate or malformed events. Cap stroke
    /// work before asking the brush engine to allocate any coverage tiles.
    pub fn push(&mut self, mut point: Point) {
        if self.too_long
            || !point.pressure.is_finite()
            || point.pos.iter().any(|v| !v.is_finite() || v.abs() > 1.0e6)
        {
            return;
        }
        point.pressure = point.pressure.clamp(0., 1.);
        if let Some(last) = self.points.last() {
            let d = (point.pos[0] - last.pos[0]).hypot(point.pos[1] - last.pos[1]);
            if d < 0.125 {
                return;
            }
            self.length += d;
        }
        if self.points.len() >= 16_384 || self.length * (self.brush.size + 64.) > 2_000_000. {
            self.too_long = true;
            return;
        }
        self.points.push(point);
    }

    /// Brush and points for the live guide.
    #[must_use]
    pub fn guide(&self) -> (Brush, &[Point]) {
        (self.brush, &self.points)
    }

    /// Prepare one reversible edit of the attached texture and the
    /// rendered layer. A missed surface or an unchanged stroke is a no-op.
    ///
    /// # Errors
    /// Fails without editing if the target changed during the drag, the
    /// projection exceeds the work budget or a texture cannot be drawn.
    pub fn finish(self, arena: &Arena) -> Result<Option<Edit>, String> {
        if self.too_long {
            return Err(tr!("model-paint-budget"));
        }
        let missing = || tr!("model-paint-target");
        let layer = arena.get_by_id(self.layer).ok().ok_or_else(missing)?;
        let model = arena.get_by_id(self.model).ok().ok_or_else(missing)?;
        if [layer.revision(), model.revision()] != self.revision
            || super::model_of(arena, self.layer) != Some(self.model)
        {
            return Err(missing());
        }
        let old = texture_of(arena, self.model, self.slot);
        if self.brush.opacity <= 0. || (self.brush.erase && old.is_none()) {
            return Ok(None);
        }
        let raster = doc::raster(arena, self.layer)
            .filter(|r| r.format() == PixelFormat::Rgba8)
            .ok_or_else(missing)?;
        let size = [raster.width(), raster.height()];
        let view = View3D::of(layer);
        let materials = Materials::of(model).ok_or_else(missing)?;
        let (surface, frame) =
            placed(model, &materials, &Placement::of(model)).ok_or_else(missing)?;
        // Project through the displayed camera. The texture belongs to the
        // whole model, so its stored raster still uses the static camera.
        let shown = self
            .time
            .and_then(|time| crate::anim::motion::camera_at(arena, self.layer, time))
            .unwrap_or(view);
        let camera = super::Camera::new(&shown, size, frame);
        let Some(field) = project::mask(&self, &materials, &surface, &camera, size)? else {
            return Ok(None);
        };
        let original = match old {
            Some(id) => doc::raster(arena, id)
                .filter(|t| valid(t))
                .ok_or_else(missing)?
                .clone(),
            None => {
                RasterTile2D::blank(SIDE, SIDE, PixelFormat::Rgba8).map_err(|e| e.to_string())?
            }
        };
        let mut texture = original.clone();
        let opacity = self.brush.opacity;
        let lay = if self.brush.erase {
            Lay::Erase { opacity }
        } else {
            Lay::Paint {
                color: self.brush.color.map(|v| f32::from(v) / 255.),
                opacity,
                mode: BlendMode::Normal,
            }
        };
        lay_field(&field, &mut texture, [0, 0], lay, false).map_err(|e| e.to_string())?;
        drop(field);
        let before = original.bytes().ok_or_else(missing)?;
        let after = texture.bytes().ok_or_else(missing)?;
        if before == after {
            return Ok(None);
        }
        let mut coats = Coats::new(arena, self.model, materials);
        *coats.slots.get_mut(self.slot).ok_or_else(missing)? = Some(after);
        let buffers = render_coated(&surface, &view, size, frame, Some(&coats));
        let drawn = super::draw(&buffers, &view).ok_or_else(missing)?;
        drop(buffers);
        let label = if self.brush.erase {
            tr!("model-paint-erase")
        } else {
            tr!("model-paint-stroke")
        };
        let mut edit = Edit::new(&label);
        if let Some(id) = old {
            let patch = doc::diff_patch(before, after, SIDE, SIDE).ok_or_else(missing)?;
            edit = edit.then(RasterEdit::new(id, &label, vec![patch]));
        } else {
            let name = tr!("model-paint-name", number = self.slot + 1);
            let entity = Entity::new(name, texture)
                .with_class(CLASS)
                .with_property(SLOT, Value::Int(self.slot as i64));
            let relation = Relation::new(self.model, REF, entity.id());
            edit = edit.then(SpawnEntity::new(entity).with_relation(relation));
        }
        if let Some(patch) = doc::diff_patch(
            raster.bytes().ok_or_else(missing)?,
            drawn.bytes().ok_or_else(missing)?,
            size[0],
            size[1],
        ) {
            edit = edit.then(RasterEdit::new(self.layer, &label, vec![patch]));
        }
        Ok(Some(edit))
    }
}
