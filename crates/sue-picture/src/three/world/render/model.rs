//! Model passes use the ordinary 3D renderer, materials, ink and pose.
//! Keep only color and camera-space depth between models.

use sue_core::{Arena, Entity, RasterTile2D};

use super::{Camera, FRAME, Hit, Placement, View3D, three, warp};
use crate::three::{Shape, Surface, dot, paint, scene, surface};

// Limit working channels to one 2.5 megapixel grid at a time. Across
// completed models keep at most 12 million RGBA + depth pairs (96 MB).
// Full HD fits unscaled for five models. Planes need neither buffer.
pub(super) fn shrink(size: [u32; 2], requested: u32, models: usize) -> u32 {
    if models == 0 {
        return requested;
    }
    let limit = (12_000_000 / models).clamp(1, 2_500_000);
    let mut step = requested;
    while size[0].div_ceil(step) as usize * size[1].div_ceil(step) as usize > limit {
        step += 1;
    }
    step
}

pub(super) struct Model {
    color: RasterTile2D,
    depth: Vec<f32>,
    step: f32,
}

impl Model {
    #[allow(
        clippy::too_many_arguments,
        reason = "a model and its camera, optionally sampled at one point"
    )]
    pub(super) fn draw(
        arena: &Arena,
        layer: &Entity,
        frame: Option<&crate::composite::FrameView>,
        at: &Placement,
        camera: &View3D,
        size: [u32; 2],
        shrink: u32,
        probe: Option<[f32; 2]>,
        cull: bool,
    ) -> Option<Self> {
        let model = arena.get_by_id(three::model_of(arena, layer.id())?).ok()?;
        let figure = frame.and_then(|f| f.figure(layer.id()));
        let own = View3D::of(layer);
        // The scene owns the lens. Each model keeps its own light and fog.
        let own = frame
            .and_then(|f| f.view_3d(layer.id()))
            .map_or(own, |view| crate::anim::motion::light::apply(view, own));
        let view = View3D {
            yaw: camera.yaw,
            pitch: camera.pitch,
            pan: camera.pan,
            distance: camera.distance,
            fov: camera.fov,
            manga: camera.manga,
            travel: camera.travel,
            fast: camera.fast,
            shrink,
            line_width: own.line_width.min(20.) / shrink as f32,
            ..own
        };
        let local = Placement::of(model);
        let coats = paint::Coats::of(arena, model);
        // Painted files need the original material triangle order, even
        // for a plain OBJ whose unpainted geometry can be drawn directly.
        let shape = if coats.is_some() && !crate::figure::is_figure(model) {
            let (surface, frame) = crate::model3d::Materials::of(model)?.surface(model, &local)?;
            Shape::Surface(Box::new(surface), frame)
        } else {
            three::shape_at(model, &local, figure)?
        };
        let visible =
            |positions: &[[f32; 3]]| !cull || view.floor || overlaps(positions, &view, size, probe);
        let buffers = match shape {
            Shape::Flat(mesh, _) => {
                let mesh = if at.is_identity() {
                    mesh
                } else {
                    at.mesh(&mesh)
                };
                if !visible(mesh.positions()) {
                    return None;
                }
                three::render_framed(&mesh, &view, size, Some(FRAME))
            }
            Shape::Surface(mut surface, _) => {
                place_surface(&mut surface, at);
                if !visible(&surface.positions) {
                    return None;
                }
                surface::render_coated(&surface, &view, size, FRAME, coats.as_ref())
            }
        };
        let color = three::draw(&buffers, &view)?;
        let depth = scene::depth::outline_depth(buffers, &color, &view);
        Some(Self {
            color,
            depth,
            step: shrink as f32,
        })
    }

    pub(super) fn coverage(&self) -> Option<[f32; 4]> {
        let [x, y, r, b] = super::coverage::bounds(&self.color)?.map(|n| n as f32);
        Some([x - 1., y - 1., r + 1., b + 1.].map(|n| n * self.step))
    }

    pub(super) fn at(&self, point: [f32; 2], opacity: f32) -> Option<Hit> {
        let (w, h) = (self.color.width(), self.color.height());
        let [x, y] = point.map(|v| v / self.step);
        if !(x >= 0. && x < w as f32 && y >= 0. && y < h as f32) {
            return None;
        }
        let index = y as usize * w as usize + x as usize;
        let bytes = self.color.bytes()?;
        let mut z = self.depth[index];
        if x.fract() == 0.5 && y.fract() == 0.5 {
            return Hit::new(z, bytes.as_chunks::<4>().0[index], opacity);
        }
        let (u, v) = (x.clamp(0.5, w as f32 - 0.5), y.clamp(0.5, h as f32 - 0.5));
        let color = warp::sample(bytes, w, h, u, v);
        // An enlarged contour can reach a clear neighbor. Take the depth
        // of a contributing texel so the contour stays on the object.
        if !z.is_finite() && color[3] > 0 {
            for row in [(v - 0.5).floor(), (v - 0.5).ceil()] {
                for col in [(u - 0.5).floor(), (u - 0.5).ceil()] {
                    let i = row as usize * w as usize + col as usize;
                    if bytes[i * 4 + 3] > 0 {
                        z = z.min(self.depth[i]);
                    }
                }
            }
        }
        Hit::new(z, color, opacity)
    }
}

// Reject a model only when every vertex is outside the same edge.
// Include filtering and the entire stroke width. Floor shadows can
// reach across the canvas, so those models bypass this test.
fn overlaps(
    positions: &[[f32; 3]],
    view: &View3D,
    size: [u32; 2],
    probe: Option<[f32; 2]>,
) -> bool {
    let camera = Camera::new(view, size, FRAME);
    let [w, h] = view.grid(size).map(|n| n as f32);
    let [l, t, r, b] = if let Some(p) = probe {
        let [x, y] = p.map(|n| n / view.shrink as f32);
        if !(0.0..w).contains(&x) || !(0.0..h).contains(&y) {
            return false;
        }
        [x, y, x, y]
    } else {
        [0., 0., w, h]
    };
    let pad = view.line_width.ceil().max(0.) + 5.;
    let mut outside = [true; 4];
    for &position in positions {
        let Some([x, y]) = camera.project(position) else {
            return true;
        };
        outside[0] &= x < l - pad;
        outside[1] &= y < t - pad;
        outside[2] &= x > r + pad;
        outside[3] &= y > b + pad;
        if !outside.contains(&true) {
            return true;
        }
    }
    false
}

// World placement follows the object's own pose, scale and local placement.
// Positions and guide endpoints translate. Normals and relief axes only turn.
fn place_surface(surface: &mut Surface, at: &Placement) {
    if at.is_identity() {
        return;
    }
    let rotation = at.matrix();
    let rotate = |v| rotation.map(|row| dot(row, v));
    for p in surface
        .positions
        .iter_mut()
        .chain(surface.guides.iter_mut().flatten())
    {
        let v = rotate(*p);
        *p = [0, 1, 2].map(|i| at.position[i] + at.scale * v[i]);
    }
    for n in surface
        .normals
        .iter_mut()
        .chain(surface.axes.iter_mut().flatten())
    {
        *n = rotate(*n);
    }
}
