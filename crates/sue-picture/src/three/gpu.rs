//! A 3D layer drawn on the GPU while something on it is dragged: the
//! model as plain data for the compositor's mesh passes
//! ([`LayerMesh`]), drawn by [`PROGRAM`] (`mesh.wgsl`) as the software
//! renderer's quick drawing draws it, at the canvas's full size. The
//! layer's own pixels are never made this way: letting go draws them in
//! software as before.

mod atlas;
use atlas::Atlas;
use std::sync::Arc;

use sue_core::{Arena, Entity, EntityId};

use super::{
    Buffers, Camera, Placement, ShadowMap, Shape, Surface, View3D, cross, light_of, near,
    normalized, shape_of, sub,
};
use crate::composite::gpu::{LayerMesh, Solid};

/// The mesh program (after [`sue_platform::MESH_PRELUDE`]).
pub const PROGRAM: &str = include_str!("mesh.wgsl");

/// The mesh program's number.
pub const PROGRAM_KEY: u64 = 0x5375_655f_3364_6d73;

/// Floats a vertex takes: the point, its normal and relief amount, its
/// color and relief axes, where it lies on the relief.
const STRIDE: u32 = 16;

/// The first parameter of the relief axes.
const AXES: usize = 16;

/// How many parameters the program reads.
const PARAMS: usize = sue_platform::MESH_PARAMS;

/// Model `model` of 3D layer `layer`, placed as `place`, as `view` sees
/// it on a `size` canvas, ready for the GPU; `None` when the model has
/// no shape.
#[must_use]
pub fn layer_mesh(
    layer: EntityId,
    model: &Entity,
    view: &View3D,
    size: [u32; 2],
    place: &Placement,
) -> Option<LayerMesh> {
    Kept::default().layer_mesh(layer, model, view, size, place)
}

/// The model a drag draws again and again, made ready for each renderer
/// once while only the view of it changes.
#[derive(Default)]
pub struct Kept {
    /// The model, as it was and where it stood.
    of: Option<(EntityId, u64, Placement)>,
    /// For the processor.
    shape: Option<Shape>,
    /// For the GPU.
    ready: Option<Ready>,
}

impl std::fmt::Debug for Kept {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.debug_struct("Kept")
            .field("of", &self.of)
            .finish_non_exhaustive()
    }
}

impl Kept {
    /// Keeps nothing made of another model, or of this one before it was
    /// changed or moved.
    fn turn_to(&mut self, model: &Entity, place: &Placement) {
        let of = Some((model.id(), model.revision(), *place));
        if self.of != of {
            *self = Self {
                of,
                ..Self::default()
            };
        }
    }

    /// Tells of a change that only put `model` elsewhere, made when its
    /// revision was `before`: what is kept moves along. A figure, whose
    /// place is part of its pose, is made ready again.
    pub fn moved(&mut self, model: &Entity, before: u64) {
        let Some((id, revision, place)) = &mut self.of else {
            return;
        };
        let now = Placement::of(model);
        let only_moved = Placement {
            position: now.position,
            ..*place
        };
        if (*id, *revision) != (model.id(), before)
            || now != only_moved
            || crate::figure::is_figure(model)
        {
            return;
        }
        let by = sub(now.position, place.position);
        (*revision, *place) = (model.revision(), now);
        if let Some(Shape::Surface(surface, _)) = &mut self.shape {
            let ends = surface.guides.as_flattened_mut();
            for p in surface.positions.iter_mut().chain(ends) {
                *p = [0, 1, 2].map(|axis| p[axis] + by[axis]);
            }
        } else {
            self.shape = None;
        }
        if let Some(ready) = &mut self.ready {
            ready.by = [0, 1, 2].map(|axis| ready.by[axis] + by[axis]);
        }
    }

    /// As [`layer_mesh`].
    pub fn layer_mesh(
        &mut self,
        layer: EntityId,
        model: &Entity,
        view: &View3D,
        size: [u32; 2],
        place: &Placement,
    ) -> Option<LayerMesh> {
        let view = View3D {
            shrink: 1,
            fast: true,
            ..*view
        };
        self.turn_to(model, place);
        if self.ready.is_none() {
            // The processor draws no more once the GPU does.
            let shape = self.shape.take().or_else(|| shape_of(model, place))?;
            match Ready::new(&shape) {
                Some(ready) => self.ready = Some(ready),
                None => self.shape = Some(shape),
            }
        }
        Some(self.ready.as_mut()?.seen(layer, &view, size))
    }

    /// As [`super::render_placed`], from what is kept.
    pub fn render(
        &mut self,
        arena: &Arena,
        model: &Entity,
        view: &View3D,
        size: [u32; 2],
        place: &Placement,
    ) -> Option<Buffers> {
        if super::paint::has_paint(arena, model.id()) {
            return super::paint::render_placed(arena, model, view, size, place);
        }
        self.turn_to(model, place);
        if self.shape.is_none() {
            self.shape = shape_of(model, place);
        }
        Some(super::render_shape(self.shape.as_ref()?, view, size))
    }
}

/// A model as the GPU draws it, whatever the view.
struct Ready {
    solid: Arc<Solid>,
    /// Its points in the world the camera orbits.
    worlds: Vec<[f32; 3]>,
    /// The middle and size a camera frames it by.
    frame: ([f32; 3], f32),
    /// How far it has moved since, in the model's units.
    by: [f32; 3],
    /// The lowest and the highest of its points.
    heights: [f32; 2],
    /// Flat faces.
    flat: bool,
    /// The program's parameters from 14 on, 15 left out: its table.
    table: Vec<[f32; 4]>,
    /// The shadow map's frame from the light last asked for.
    lit: Option<([f32; 3], Lit)>,
}

/// A shadow map's frame, and the nearest and farthest the model lies
/// toward the light.
type Lit = (ShadowMap, [f32; 2]);

impl Ready {
    /// `None` for what one pass cannot draw.
    fn new(shape: &Shape) -> Option<Self> {
        match shape {
            // One pass keeps the nearest surface of a pixel. Pieces laid
            // down in order need the software's quick drawing.
            Shape::Surface(surface, _)
                if surface
                    .finishes
                    .iter()
                    .any(|f| f.clear == super::Clear::Pieces) =>
            {
                None
            }
            Shape::Surface(surface, frame) => Some(Self::of_surface(surface, *frame)),
            Shape::Flat(mesh, frame) => {
                // Flat faces: each triangle its own three points, with
                // the face's normal.
                let positions = mesh.positions();
                let mut surface = Surface::default();
                for t in mesh.indices().as_chunks::<3>().0 {
                    let [a, b, c] = t.map(|i| positions[i as usize]);
                    let normal = normalized(cross(sub(b, a), sub(c, a)));
                    for p in [a, b, c] {
                        surface.indices.push(surface.positions.len() as u32);
                        surface.positions.push(p);
                        surface.normals.push(normal);
                    }
                }
                Some(Self {
                    flat: true,
                    ..Self::of_surface(&surface, *frame)
                })
            }
        }
    }

    /// `surface` framed by `frame`.
    #[allow(clippy::too_many_lines)]
    fn of_surface(surface: &Surface, frame: ([f32; 3], f32)) -> Self {
        let worlds: Vec<[f32; 3]> = surface.positions.iter().map(|p| world(*p, frame)).collect();
        let (low, high) = worlds
            .iter()
            .fold((f32::INFINITY, f32::NEG_INFINITY), |(low, high), p| {
                (low.min(p[1]), high.max(p[1]))
            });
        let tinted = surface.colors.len() == surface.positions.len();
        let pictured = surface.uvs.len() == surface.positions.len() && !surface.textures.is_empty();
        // Imported primitives own their vertex ranges. A rigid accessory
        // and a skinned part can share an image and still use different
        // material factors. Keep the original 16-float vertex layout.
        let mut face_of = vec![
            usize::MAX;
            if pictured || !surface.finishes.is_empty() {
                worlds.len()
            } else {
                0
            }
        ];
        if !face_of.is_empty() {
            for (face, triangle) in surface.indices.as_chunks::<3>().0.iter().enumerate() {
                for &vertex in triangle {
                    face_of[vertex as usize] = face;
                }
            }
        }
        let relief = surface.relief.as_deref().filter(|relief| {
            !surface.detail.is_empty() && relief.size[0] > 0 && relief.size[1] > 0
        });
        let atlas = if pictured && relief.is_none() {
            Atlas::of(&surface.textures)
        } else {
            None
        };
        let mut vertices = Vec::with_capacity(worlds.len() * STRIDE as usize);
        for (i, world) in worlds.iter().enumerate() {
            let normal = surface.normals.get(i).copied().unwrap_or([0.0, 0.0, 1.0]);
            let mut color = if tinted { surface.colors[i] } else { [1.0; 3] };
            let face = face_of.get(i).copied().unwrap_or(usize::MAX);
            let skin = surface
                .skins
                .get(face)
                .copied()
                .unwrap_or(if surface.skins.is_empty() {
                    0
                } else {
                    u32::MAX
                });
            let finish = surface.finishes.get(face).copied().unwrap_or_default();
            let [u, v] = surface.uvs.get(i).copied().unwrap_or_default();
            let (maps, detail, metal, gloss) = if let Some(atlas) = &atlas {
                let maps = atlas.indices(skin, finish.metal_rough, finish.occlusion);
                (
                    maps,
                    [u, v, finish.strength, 0.],
                    finish.metallic,
                    1. - finish.roughness,
                )
            } else {
                // More maps than descriptor slots: sample at vertices so
                // the oversized preview is still bounded. The final render
                // always samples the source textures at pixel resolution.
                if pictured && let Some(texture) = surface.textures.get(skin as usize) {
                    let seen = texture.at(u, v);
                    color = [0, 1, 2].map(|k| color[k] * seen[k]);
                }
                let [metal, gloss, visibility] = finish.sample(&surface.textures, [u, v]);
                let detail = if relief.is_some() {
                    surface.detail.get(i).copied().unwrap_or_default()
                } else {
                    [0., 0., 1. - visibility, 0.]
                };
                (0, detail, metal, gloss)
            };
            // With where its picture gets too clear to show: 24 bits in all,
            // which a float holds exactly.
            let maps = (maps | (finish.preview_limit() << 18)) as f32;
            vertices.extend_from_slice(&[
                world[0], world[1], world[2], maps, normal[0], normal[1], normal[2], detail[2],
                color[0], color[1], color[2], detail[3], detail[0], detail[1], metal, gloss,
            ]);
        }
        let guides: Vec<[f32; 8]> = surface
            .guides
            .iter()
            .map(|[a, b]| {
                let (a, b) = (world(*a, frame), world(*b, frame));
                [a[0], a[1], a[2], 1.0, b[0], b[1], b[2], 1.0]
            })
            .collect();
        let mut table = vec![[0.0_f32; 4]];
        let relief = if let Some(relief) = relief {
            let [across, up] = relief.size;
            table[0] = [1.0, relief.cell, across as f32, up as f32];
            for [across, up] in surface.axes.iter().take((PARAMS - AXES) / 2) {
                table.push(with(*across, 0.0));
                table.push(with(*up, 0.0));
            }
            let heights = Arc::new(relief.heights.clone());
            Some(([across as u32, up as u32], heights))
        } else {
            atlas.map(|atlas| {
                table[0] = [-1., atlas.size[0] as f32, 0., 0.];
                table.extend_from_slice(&atlas.maps);
                (atlas.size, atlas.pixels.clone())
            })
        };
        Self {
            solid: Arc::new(Solid {
                stride: STRIDE,
                vertices,
                indices: surface.indices.clone(),
                guides,
                relief,
                ..Solid::default()
            }),
            worlds,
            frame,
            by: [0.0; 3],
            heights: [low, high],
            flat: false,
            table,
            lit: None,
        }
    }

    /// The layer as `view` sees it on a `size` canvas.
    fn seen(&mut self, layer: EntityId, view: &View3D, size: [u32; 2]) -> LayerMesh {
        // A model that moved is the same one seen from as far the other
        // way.
        let mut lens = Camera::new(view, size, self.frame);
        lens.eye = sub(lens.eye, self.by.map(|v| v * lens.scale));
        let light = light_of(view);
        if self.lit.as_ref().is_none_or(|(from, _)| *from != light) {
            self.lit = Some((light, ShadowMap::frame(&self.worlds, light)));
        }
        let [low, high] = self.heights;
        let mut params = vec![[0.0_f32; 4]; AXES];
        let on = |flag: bool| if flag { 1.0 } else { 0.0 };
        let rect = bounds(&self.worlds, &self.solid.indices, &lens, view, size);
        let [x0, y0, x1, y1] = rect;
        params[0] = [x0 as f32, y0 as f32, (x1 - x0) as f32, (y1 - y0) as f32];
        params[1] = [
            lens.size[0] / 2.0,
            lens.size[1] / 2.0,
            lens.focal,
            near::NEAR,
        ];
        params[2] = with(lens.eye, on(!self.flat));
        params[3] = with(lens.right, view.ambient);
        params[4] = with(lens.up, view.intensity);
        params[5] = with(lens.forward, on(view.shadows));
        params[6] = with(light, f32::from(view.style));
        params[7] = [
            view.fog,
            low,
            low + (high - low) * view.fog_height,
            on(view.floor),
        ];
        params[8] = with(
            view.line_color.map(|c| f32::from(c) / 255.0),
            view.line_opacity,
        );
        params[9] = [view.line_width, view.crease.to_radians().cos(), 0.55, low];
        if let Some((_, (map, [near_light, far]))) = &self.lit {
            params[10] = with(map.across, map.min[0]);
            params[11] = with(map.up, map.min[1]);
            params[12] = with(map.toward, map.cell);
            params[13] = [map.bias, ShadowMap::SIZE as f32, *far, near_light - far];
        }
        params[14] = self.table[0];
        // Shading in hollows and shadows looked for at four points a
        // pixel, as the fine drawing has them (not the quick). Flat faces
        // have none in hollows. Both renderers keep the requested floor
        // shadow and its full bounds.
        params[15] = if self.flat {
            [0.0; 4]
        } else {
            [1.0, 0.05, 1.0, 0.0]
        };
        params.extend_from_slice(&self.table[1..]);
        LayerMesh {
            layer,
            program: (PROGRAM_KEY, PROGRAM),
            rect,
            solid: self.solid.clone(),
            params,
            shadow: (view.shadows || view.floor).then_some(ShadowMap::SIZE as u32),
        }
    }
}

/// Model point `p` in the world the camera orbits round a model framed by
/// `frame` (as [`Camera::see`]).
fn world(p: [f32; 3], (middle, extent): ([f32; 3], f32)) -> [f32; 3] {
    let scale = 2.0 / extent.max(1e-6);
    [0, 1, 2].map(|axis| (p[axis] - middle[axis]) * scale)
}

fn with(v: [f32; 3], w: f32) -> [f32; 4] {
    [v[0], v[1], v[2], w]
}

/// The GPU clips homogeneous positions itself. Include the intersections
/// in the footprint of its render target, just as for a software window.
fn bounds(
    worlds: &[[f32; 3]],
    indices: &[u32],
    lens: &Camera,
    view: &View3D,
    size: [u32; 2],
) -> [u32; 4] {
    if view.floor {
        return [0, 0, size[0], size[1]];
    }
    let (mut x0, mut y0, mut x1, mut y1) = (f32::INFINITY, f32::INFINITY, 0.0_f32, 0.0_f32);
    let mut hidden = false;
    for &p in worlds {
        let c = lens.axes(p);
        if c[2] < near::NEAR {
            hidden = true;
            continue;
        }
        let [sx, sy, _] = lens.screen(c);
        x0 = x0.min(sx);
        y0 = y0.min(sy);
        x1 = x1.max(sx);
        y1 = y1.max(sy);
    }
    if hidden {
        for t in indices.as_chunks::<3>().0 {
            let points = t.map(|i| lens.axes(worlds[i as usize]));
            if let Some(cut) = near::Cut::new(points) {
                let [l, t, r, b] = cut.bounds(lens);
                x0 = x0.min(l);
                y0 = y0.min(t);
                x1 = x1.max(r);
                y1 = y1.max(b);
            }
        }
    }
    if !x0.is_finite() {
        return [0; 4];
    }
    let reach = if view.style > 0 {
        view.line_width.ceil().max(0.0) + 3.0
    } else {
        2.0
    };
    let clamp = |v: f32, side: u32| (v.max(0.0) as u32).min(side);
    [
        clamp((x0 - reach).floor(), size[0]),
        clamp((y0 - reach).floor(), size[1]),
        clamp((x1 + reach).ceil() + 1.0, size[0]),
        clamp((y1 + reach).ceil() + 1.0, size[1]),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_target_includes_the_intersections_even_without_a_floor() {
        let view = View3D {
            yaw: 0.,
            pitch: 0.,
            distance: 2.,
            fov: 90.,
            style: 0,
            ..View3D::default()
        };
        let size = [193, 177];
        let lens = Camera::new(&view, size, ([0.; 3], 2.));
        let mut worlds = [[-0.25, -0.25, 1.], [0.25, -0.25, 1.], [0., 0.03125, 2.]];
        let [left, top, right, bottom] = bounds(&worlds, &[0, 1, 2], &lens, &view, size);
        assert!(left <= 74 && right > 118 && top <= 58 && bottom > 110);
        assert!(left > 0 && top > 0 && right < size[0] && bottom < size[1]);
        for point in &mut worlds {
            point[2] = 2.5;
        }
        assert_eq!(bounds(&worlds, &[0, 1, 2], &lens, &view, size), [0; 4]);
    }

    #[test]
    fn a_moved_model_is_the_same_one_seen_from_elsewhere() {
        use crate::three::{OBJECT_X, OBJECT_Y, OBJECT_YAW, OBJECT_Z};
        use sue_core::Arena;
        let mut arena = Arena::new();
        let text = "v 0 0 0\nv 1 0 0\nv 0 1 0\nv 0 0 1\nf 1 3 2\nf 1 2 4\nf 1 4 3\nf 2 3 4\n";
        let model =
            crate::model3d::import(text.as_bytes().to_vec(), "Corner", "obj", &|_| None).unwrap();
        let id = model.id();
        arena.insert(model);
        let size = [320, 240];
        let layer = EntityId::default();
        let view = View3D {
            floor: false,
            ..View3D::default()
        };
        let quick = crate::three::Quick::view(&view, size);
        let (mut kept, mut slow) = (Kept::default(), Kept::default());
        let model = arena.get_by_id(id).unwrap();
        let start = Placement::of(model);
        let first = kept.layer_mesh(layer, model, &view, size, &start).unwrap();
        slow.render(&arena, model, &quick, size, &start).unwrap();
        for (x, y, z) in [(0.25, 0.0, 0.0), (0.5, -0.25, 0.0), (-0.125, 0.5, 0.75)] {
            let before = arena.get_by_id(id).unwrap().revision();
            let entity = arena.get_by_id_mut(id).unwrap();
            for (key, value) in [(OBJECT_X, x), (OBJECT_Y, y), (OBJECT_Z, z)] {
                entity.properties_mut().set(key, value);
            }
            let model = arena.get_by_id(id).unwrap();
            kept.moved(model, before);
            slow.moved(model, before);
            let place = Placement::of(model);
            let found = kept.layer_mesh(layer, model, &view, size, &place).unwrap();
            assert!(Arc::ptr_eq(&first.solid, &found.solid), "nothing made");
            let fresh = layer_mesh(layer, model, &view, size, &place).unwrap();
            assert!(!Arc::ptr_eq(&first.solid, &fresh.solid));
            assert_eq!(found.rect, fresh.rect);
            // Each point lies as far from the camera as one made there.
            let (eye, new_eye) = (found.params[2], fresh.params[2]);
            for (a, b) in (found.solid.vertices.as_chunks::<16>().0.iter())
                .zip(fresh.solid.vertices.as_chunks::<16>().0)
            {
                for axis in 0..3 {
                    let (old, new) = (a[axis] - eye[axis], b[axis] - new_eye[axis]);
                    assert!((old - new).abs() < 1e-4, "{old} {new}");
                }
                assert_eq!(a[4..7], b[4..7], "its normals");
            }
            let drawn = slow.render(&arena, model, &quick, size, &place).unwrap();
            let fresh = crate::three::render_model(model, &quick, size, &place).unwrap();
            let far = (drawn.depth.iter().zip(&fresh.depth))
                .filter(|(a, b)| a != b && (**a - **b).abs() > 1e-4)
                .count();
            assert!(far < 20, "{far} pixels lie elsewhere");
        }
        // Turned as well: made again.
        let before = arena.get_by_id(id).unwrap().revision();
        let entity = arena.get_by_id_mut(id).unwrap();
        entity.properties_mut().set(OBJECT_YAW, 30.0);
        let model = arena.get_by_id(id).unwrap();
        kept.moved(model, before);
        let place = Placement::of(model);
        let turned = kept.layer_mesh(layer, model, &view, size, &place).unwrap();
        assert!(!Arc::ptr_eq(&first.solid, &turned.solid));
    }

    #[test]
    fn a_model_is_made_ready_again_only_when_it_changed() {
        use sue_core::{Arena, Value};
        let mut arena = Arena::new();
        let figure = crate::figure::new_model("Figure");
        let id = figure.id();
        arena.insert(figure);
        let size = [320, 240];
        let mut kept = Kept::default();
        let mut mesh = |arena: &Arena, view: &View3D, place: &Placement| {
            let model = arena.get_by_id(id).unwrap();
            let layer = EntityId::default();
            let found = kept.layer_mesh(layer, model, view, size, place).unwrap();
            // What a mesh made for this view alone is.
            let fresh = layer_mesh(layer, model, view, size, place).unwrap();
            assert_eq!(found.params, fresh.params);
            assert_eq!(found.rect, fresh.rect);
            assert_eq!(found.solid.vertices, fresh.solid.vertices);
            let quick = crate::three::Quick::view(view, size);
            let kept = Kept::default().render(arena, model, &quick, size, place);
            let drawn = crate::three::render_model(model, &quick, size, place).unwrap();
            assert_eq!(kept.unwrap().depth, drawn.depth);
            found.solid
        };
        let (view, place) = (View3D::default(), Placement::default());
        let first = mesh(&arena, &view, &place);
        let turned = View3D {
            yaw: 70.,
            light: 10.,
            ..view
        };
        assert!(Arc::ptr_eq(&first, &mesh(&arena, &turned, &place)));
        let aside = Placement {
            position: [0.5, 0., 0.],
            ..place
        };
        let moved = mesh(&arena, &turned, &aside);
        assert!(!Arc::ptr_eq(&first, &moved));
        let entity = arena.get_by_id_mut(id).unwrap();
        entity.properties_mut().set("test.seen", Value::from(1.0));
        assert!(!Arc::ptr_eq(&moved, &mesh(&arena, &turned, &aside)));
    }
}
