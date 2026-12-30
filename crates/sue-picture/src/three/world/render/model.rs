//! Model passes use the ordinary 3D renderer, materials, ink and pose.
//! Keep only color and camera-space depth between models.

use sue_core::{Arena, Entity, RasterTile2D};

use super::passes::Stage;
use super::{Camera, FRAME, Hit, Placement, View3D, three, warp};
use crate::three::{Shape, Surface, Window, dot, paint, scene, surface};

pub(super) const WORKING: usize = 2_500_000;
pub(super) const RETAINED: usize = 12_000_000;

// Limit working channels to one 2.5 megapixel grid at a time. Across
// completed models keep at most 12 million RGBA + depth pairs (96 MB).
// Full HD fits unscaled for five models. Planes need neither buffer.
pub(super) fn shrink(size: [u32; 2], requested: u32, models: usize) -> u32 {
    if models == 0 {
        return requested;
    }
    let limit = (RETAINED / models).clamp(1, WORKING);
    let mut step = requested;
    while size[0].div_ceil(step) as usize * size[1].div_ceil(step) as usize > limit {
        step += 1;
    }
    step
}

pub(super) type Placed<'a> = (Shape, Option<paint::Coats<'a>>);

#[cfg(test)]
thread_local! {
    pub(super) static PLACED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

// Projection and rasterization must use the same pose, material
// triangles and composed placement.
pub(super) fn placed<'a>(
    arena: &'a Arena,
    layer: &Entity,
    frame: Option<&crate::composite::FrameView>,
    at: &Placement,
) -> Option<Placed<'a>> {
    #[cfg(test)]
    PLACED.with(|n| n.set(n.get() + 1));
    let model = arena.get_by_id(three::model_of(arena, layer.id())?).ok()?;
    let figure = frame.and_then(|f| f.figure(layer.id()));
    let local = Placement::of(model);
    let coats = paint::Coats::of(arena, model);
    // Painted files need the original material triangle order, even
    // for a plain OBJ whose unpainted geometry can be drawn directly.
    let mut shape = if coats.is_some() && !crate::figure::is_figure(model) {
        let (surface, frame) = crate::model3d::Materials::of(model)?.surface(model, &local)?;
        Shape::Surface(Box::new(surface), frame)
    } else {
        three::shape_at(model, &local, figure)?
    };
    match &mut shape {
        Shape::Flat(mesh, _) => {
            if !at.is_identity() {
                *mesh = at.mesh(mesh);
            }
        }
        Shape::Surface(surface, _) => place_surface(surface, at),
    }
    Some((shape, coats))
}

pub(super) fn view(
    layer: &Entity,
    frame: Option<&crate::composite::FrameView>,
    camera: &View3D,
    shrink: u32,
) -> View3D {
    let own = View3D::of(layer);
    // The scene owns the lens. Each model keeps its own light and fog.
    let own = frame
        .and_then(|f| f.view_3d(layer.id()))
        .map_or(own, |view| crate::anim::motion::light::apply(view, own));
    View3D {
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
    }
}

pub(super) fn crop(
    shape: &Shape,
    view: &View3D,
    size: [u32; 2],
    keep: Window,
    probe: Option<[f32; 2]>,
) -> Option<Window> {
    let positions: &[[f32; 3]] = match shape {
        Shape::Flat(mesh, _) => mesh.positions(),
        Shape::Surface(surface, _) => &surface.positions,
    };
    object_window(positions, view, size, keep, probe)
}

pub(super) struct Model {
    color: RasterTile2D,
    depth: Vec<f32>,
    step: f32,
    origin: [f32; 2],
}

impl Model {
    #[allow(
        clippy::too_many_arguments,
        reason = "camera, window, source and what of it to draw"
    )]
    pub(super) fn draw(
        (mut shape, coats): Placed<'_>,
        mut view: View3D,
        size: [u32; 2],
        keep: Window,
        probe: Option<[f32; 2]>,
        cull: bool,
        shadows: Option<(&super::shadows::Map, u32)>,
        stage: Stage,
    ) -> Option<Self> {
        let keep = if cull {
            crop(&shape, &view, size, keep, probe)?
        } else {
            keep
        };
        let window = keep.padded(view.grid(size));
        // After the crop, which has to fit the finished picture.
        stage.prepare(&mut shape, &mut view);
        let mut buffers = match shape {
            Shape::Flat(mesh, _) => three::framed_window(&mesh, &view, size, Some(FRAME), window),
            Shape::Surface(surface, _) => {
                surface::coated_window(&surface, &view, size, FRAME, coats.as_ref(), window)
            }
        };
        if stage == Stage::Color {
            buffers.light.fill(1.);
        }
        let color = if let Some((map, source)) = shadows {
            let camera = Camera::new(&view, size, FRAME);
            three::draw_with(&buffers, &view, |[x, y], _, color| {
                let point = [(window.x + x) as f32 + 0.5, (window.y + y) as f32 + 0.5];
                map.shade_model(&camera, source, point, [x, y], &buffers, color);
            })?
        } else {
            three::draw(&buffers, &view)?
        };
        let depth = scene::depth::outline_depth(buffers, &color, &view);
        // Release the overlap before rendering the next model. The color
        // and depth handed to the compositor cover the same source window.
        let (color, depth) = if keep == window {
            (color, depth)
        } else {
            let [w, h] = keep.grid();
            let mut rgba = RasterTile2D::new(w, h, color.format()).ok()?;
            let stride = color.width() as usize;
            let pixels = color.bytes()?;
            let mut z = Vec::with_capacity(keep.pixels());
            for (row, bytes) in rgba
                .bytes_mut()?
                .chunks_exact_mut(w as usize * 4)
                .enumerate()
            {
                let src = (row + keep.y - window.y) * stride + (keep.x - window.x);
                bytes.copy_from_slice(&pixels[src * 4..(src + w as usize) * 4]);
                z.extend_from_slice(&depth[src..src + w as usize]);
            }
            (rgba, z)
        };
        Some(Self {
            color,
            depth,
            step: view.shrink as f32,
            origin: [keep.x as f32, keep.y as f32],
        })
    }

    pub(super) fn coverage(&self) -> Option<[f32; 4]> {
        let [x, y, r, b] = super::coverage::bounds(&self.color)?.map(|n| n as f32);
        let [ox, oy] = self.origin;
        Some([x + ox - 1., y + oy - 1., r + ox + 1., b + oy + 1.].map(|n| n * self.step))
    }

    pub(super) fn at(&self, point: [f32; 2], opacity: f32) -> Option<Hit> {
        let (w, h) = (self.color.width(), self.color.height());
        let [x, y] = [0, 1].map(|i| point[i] / self.step - self.origin[i]);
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

// A small prop may occupy just a corner of a 4K image. Bound it by
// its projected vertices before allocating the working channels. Mesh
// triangles stay inside this box when all points are in front of the
// near plane. Keep the whole requested window for clipped faces and
// floor shadows, which can extend past the visible geometry.
fn object_window(
    positions: &[[f32; 3]],
    view: &View3D,
    size: [u32; 2],
    keep: Window,
    probe: Option<[f32; 2]>,
) -> Option<Window> {
    if view.floor {
        return Some(keep);
    }
    let camera = Camera::new(view, size, FRAME);
    let (mut left, mut top) = (f32::INFINITY, f32::INFINITY);
    let (mut right, mut bottom) = (f32::NEG_INFINITY, f32::NEG_INFINITY);
    for &position in positions {
        let Some([x, y]) = camera.project(position) else {
            return Some(keep);
        };
        if !x.is_finite() || !y.is_finite() {
            return Some(keep);
        }
        left = left.min(x);
        top = top.min(y);
        right = right.max(x);
        bottom = bottom.max(y);
    }
    // Stroke ends and bilinear neighbors count toward saving and picking.
    // Expand again for the renderer's filters after this intersection.
    let pad = view.line_width.ceil().max(0.) + 5.;
    let crop = Window {
        x: keep.x.max((left - pad).floor() as usize),
        y: keep.y.max((top - pad).floor() as usize),
        right: keep.right.min((right + pad).ceil() as usize),
        bottom: keep.bottom.min((bottom + pad).ceil() as usize),
    };
    if crop.x >= crop.right || crop.y >= crop.bottom {
        return None;
    }
    if let Some(point) = probe {
        let [x, y] = point.map(|n| n / view.shrink as f32);
        if !(crop.x as f32..crop.right as f32).contains(&x)
            || !(crop.y as f32..crop.bottom as f32).contains(&y)
        {
            return None;
        }
    }
    Some(crop)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_small_prop_keeps_its_outline_and_only_its_part_of_the_frame() {
        let size = [3840, 2160];
        let full = Window::full(size);
        let mut view = View3D {
            line_width: 20.,
            floor: false,
            ..crate::three::world::home()
        };
        let points = [[0., 0., 0.], [0.04, 0.05, 0.], [-0.02, 0.03, 0.]];
        let crop = object_window(&points, &view, size, full, None).unwrap();
        assert!(crop.padded(size).pixels() < full.pixels() / 40);
        let camera = Camera::new(&view, size, FRAME);
        for point in points {
            let [x, y] = camera.project(point).unwrap();
            assert!(
                crop.x as f32 <= x - view.line_width && crop.right as f32 >= x + view.line_width
            );
            assert!(
                crop.y as f32 <= y - view.line_width && crop.bottom as f32 >= y + view.line_width
            );
            assert!(object_window(&points, &view, size, full, Some([x, y])).is_some());
        }
        assert!(object_window(&points, &view, size, full, Some([1., 9.])).is_none());
        assert!(
            object_window(
                &points,
                &view,
                size,
                Window {
                    x: 0,
                    y: 0,
                    right: 30,
                    bottom: 600
                },
                None
            )
            .is_none()
        );
        view.floor = true;
        assert_eq!(
            object_window(&points, &view, size, full, None)
                .unwrap()
                .pixels(),
            full.pixels()
        );
        view.floor = false;
        view.travel = 2. * view.distance;
        assert_eq!(
            object_window(&points, &view, size, full, None)
                .unwrap()
                .pixels(),
            full.pixels()
        );
    }
}
