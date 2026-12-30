//! A 3D layer drawn on the GPU while something on it is dragged: the
//! model as plain data for the compositor's mesh passes
//! ([`LayerMesh`]), drawn by [`PROGRAM`] (`mesh.wgsl`) as the software
//! renderer's quick drawing draws it, at the canvas's full size. The
//! layer's own pixels are never made this way: letting go draws them in
//! software as before.

mod atlas;
use atlas::Atlas;
use sue_core::{Entity, EntityId};

use super::{
    Camera, Placement, ShadowMap, Shape, Surface, View3D, cross, light_of, near, normalized,
    shape_of, sub,
};
use crate::composite::gpu::LayerMesh;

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
    let view = View3D {
        shrink: 1,
        fast: true,
        ..*view
    };
    Some(match shape_of(model, place)? {
        // One pass keeps the nearest surface of a pixel. Pieces laid down
        // in order need the software's quick drawing.
        Shape::Surface(surface, _)
            if surface
                .finishes
                .iter()
                .any(|f| f.clear == super::Clear::Pieces) =>
        {
            return None;
        }
        Shape::Surface(surface, frame) => of_surface(layer, &surface, &view, size, frame),
        Shape::Flat(mesh, frame) => {
            // Flat faces: each triangle its own three points, with the
            // face's normal.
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
            let mut out = of_surface(layer, &surface, &view, size, frame);
            out.params[2][3] = 0.0;
            // Flat faces have no shading in hollows. Both renderers
            // keep the requested floor shadow and its full bounds.
            out.params[15] = [0.0; 4];
            out
        }
    })
    .map(|mut out| {
        let [x0, y0, x1, y1] = out.rect;
        out.params[0] = [x0 as f32, y0 as f32, (x1 - x0) as f32, (y1 - y0) as f32];
        out
    })
}

/// `surface` framed by `frame` as `view` sees it on a `size` canvas.
#[allow(clippy::too_many_lines)]
fn of_surface(
    layer: EntityId,
    surface: &Surface,
    view: &View3D,
    size: [u32; 2],
    frame: ([f32; 3], f32),
) -> LayerMesh {
    let lens = Camera::new(view, size, frame);
    let light = light_of(view);
    let worlds: Vec<[f32; 3]> = surface.positions.iter().map(|p| lens.see(*p).0).collect();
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
    let relief = surface
        .relief
        .as_deref()
        .filter(|relief| !surface.detail.is_empty() && relief.size[0] > 0 && relief.size[1] > 0);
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
            let (a, b) = (lens.see(*a).0, lens.see(*b).0);
            [a[0], a[1], a[2], 1.0, b[0], b[1], b[2], 1.0]
        })
        .collect();
    let shadowed = view.shadows || view.floor;
    let (map, [near_light, far]) = ShadowMap::frame(&worlds, light);
    let mut params = vec![[0.0_f32; 4]; AXES];
    let with = |v: [f32; 3], w: f32| [v[0], v[1], v[2], w];
    let on = |flag: bool| if flag { 1.0 } else { 0.0 };
    params[1] = [
        lens.size[0] / 2.0,
        lens.size[1] / 2.0,
        lens.focal,
        near::NEAR,
    ];
    params[2] = with(lens.eye, 1.0);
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
    params[10] = with(map.across, map.min[0]);
    params[11] = with(map.up, map.min[1]);
    params[12] = with(map.toward, map.cell);
    params[13] = [map.bias, ShadowMap::SIZE as f32, far, near_light - far];
    // Shading in hollows and shadows looked for at four points a pixel,
    // as the fine drawing has them (not the quick).
    params[15] = [1.0, 0.05, 1.0, 0.0];
    let relief_table = relief.map(|relief| {
        params[14] = [
            1.0,
            relief.cell,
            relief.size[0] as f32,
            relief.size[1] as f32,
        ];
        for [across, up] in surface.axes.iter().take((PARAMS - AXES) / 2) {
            params.push(with(*across, 0.0));
            params.push(with(*up, 0.0));
        }
        (
            [relief.size[0] as u32, relief.size[1] as u32],
            std::sync::Arc::new(relief.heights.clone()),
        )
    });
    let relief_table = relief_table.or_else(|| {
        let atlas = atlas?;
        params[14] = [-1., atlas.size[0] as f32, 0., 0.];
        params.extend_from_slice(&atlas.maps);
        Some((atlas.size, atlas.pixels.clone()))
    });
    let mut out = LayerMesh {
        layer,
        program: (PROGRAM_KEY, PROGRAM),
        rect: [0; 4],
        stride: STRIDE,
        vertices,
        indices: surface.indices.clone(),
        guides,
        params,
        shadow: shadowed.then_some(ShadowMap::SIZE as u32),
        relief: relief_table,
    };
    out.rect = bounds(surface, &lens, view, size);
    out
}

/// The GPU clips homogeneous positions itself. Include the intersections
/// in the footprint of its render target, just as for a software window.
fn bounds(surface: &Surface, lens: &Camera, view: &View3D, size: [u32; 2]) -> [u32; 4] {
    if view.floor {
        return [0, 0, size[0], size[1]];
    }
    let (mut x0, mut y0, mut x1, mut y1) = (f32::INFINITY, f32::INFINITY, 0.0_f32, 0.0_f32);
    let mut hidden = false;
    for &p in &surface.positions {
        let Some([sx, sy]) = lens.project(p) else {
            hidden = true;
            continue;
        };
        x0 = x0.min(sx);
        y0 = y0.min(sy);
        x1 = x1.max(sx);
        y1 = y1.max(sy);
    }
    if hidden {
        for t in surface.indices.as_chunks::<3>().0 {
            let points = t.map(|i| lens.see(surface.positions[i as usize]).1);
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
        let mut surface = Surface::smooth(
            vec![[-0.25, -0.25, 1.], [0.25, -0.25, 1.], [0., 0.03125, 2.]],
            vec![0, 1, 2],
        );
        let [left, top, right, bottom] = bounds(&surface, &lens, &view, size);
        assert!(left <= 74 && right > 118 && top <= 58 && bottom > 110);
        assert!(left > 0 && top > 0 && right < size[0] && bottom < size[1]);
        for point in &mut surface.positions {
            point[2] = 2.5;
        }
        assert_eq!(bounds(&surface, &lens, &view, size), [0; 4]);
    }
}
