//! Project Sue's brush coverage from canvas pixels to texture pixels.
//! First find the front triangle at each touched pixel, including faces
//! from other materials. Then visit texels of visible faces only. No
//! segment is drawn in UV space, even when a stroke crosses a seam.

use std::collections::BTreeMap;

use sue_brush::buffer::{AREA, TILE, TileKey};
use sue_brush::input::{Device, Kind, Pipeline, RATE, Sample, Settings};
use sue_brush::paint::finish::Field;
use sue_brush::paint::{Behaviours, Colors, PaintStroke, Resources};
use sue_brush::raster::PixelRect;
use sue_model::BrushPreset;
use sue_model::brush::{AntiAlias, Binding, input, param};

use super::{Materials, SIDE, Stroke, Surface};
use crate::three::{Camera, near};

// A visibility tile holds 4096 samples. Cap brush coverage and depth
// independently of canvas size. Badly overlapping geometry and extreme
// repeated UVs have a separate limit on their rasterization work.
const MAX_TILES: usize = 512;
const MAX_SAMPLES: usize = 16_000_000;

#[derive(Clone, Copy)]
struct Hit {
    depth: f32,
    face: u32,
}

struct Tile {
    alpha: Vec<f32>,
    front: Vec<Hit>,
}

type Tiles = BTreeMap<TileKey, Tile>;

fn coverage(stroke: &Stroke, size: [u32; 2]) -> Result<Tiles, String> {
    let mut preset = BrushPreset::default();
    preset.set(param::SIZE, stroke.brush.size);
    preset.set(param::HARDNESS, stroke.brush.hardness);
    preset.antialias = AntiAlias::Medium;
    preset
        .dynamics
        .push(Binding::new(param::SIZE, input::PRESSURE).range(0.2, 1.0));
    let mut input = Pipeline::new(
        &preset,
        &sue_brush::paint::registry(),
        Settings::new(Device::Pen),
    );
    let color = stroke.brush.color.map(|v| f32::from(v) / 255.);
    let mut brush = PaintStroke::new(
        &preset,
        &Behaviours::from_preset(&preset),
        Resources::default(),
        Colors {
            main: color,
            sub: color,
        },
        0,
        input.extra_keys(),
    );
    for (index, point) in stroke.points.iter().enumerate() {
        let kind = if index == 0 { Kind::Down } else { Kind::Move };
        input.push(Sample::new(kind, point.pos, 1. + index as f64 / RATE).pressing(point.pressure));
    }
    if let Some(last) = stroke.points.last() {
        input.push(Sample::new(
            Kind::Up,
            last.pos,
            1. + stroke.points.len() as f64 / RATE,
        ));
    }
    brush.commit(input.committed(), None);
    brush.finish(None);
    if let Some(error) = brush.failure() {
        return Err(error.to_owned());
    }
    let mut tiles = Tiles::new();
    for key in brush.take_dirty() {
        let [x0, y0] = key.origin();
        if x0 < 0 || y0 < 0 || x0 as u32 >= size[0] || y0 as u32 >= size[1] {
            continue;
        }
        let rect = PixelRect {
            x0,
            y0,
            x1: x0 + TILE,
            y1: y0 + TILE,
        };
        let Some(field) = brush.field(rect, false) else {
            continue;
        };
        if !field.alpha.iter().any(|a| *a > 0.) {
            continue;
        }
        if tiles.len() >= MAX_TILES {
            return Err(tr!("model-paint-budget"));
        }
        tiles.insert(
            key,
            Tile {
                alpha: field.alpha,
                front: vec![
                    Hit {
                        depth: f32::INFINITY,
                        face: u32::MAX
                    };
                    AREA
                ],
            },
        );
    }
    Ok(tiles)
}

#[derive(Clone, Copy)]
struct Triangle {
    corners: [[f32; 2]; 3],
    area: f32,
    min: [i32; 2],
    max: [i32; 2],
}

impl Triangle {
    fn new(corners: [[f32; 2]; 3]) -> Option<Self> {
        let [a, b, c] = corners;
        let area = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
        if !area.is_finite() || area.abs() < 1e-6 {
            return None;
        }
        Some(Self {
            corners,
            area,
            min: [0, 1].map(|k| a[k].min(b[k]).min(c[k]).floor() as i32),
            max: [0, 1].map(|k| a[k].max(b[k]).max(c[k]).ceil() as i32),
        })
    }

    fn weights(self, x: i32, y: i32) -> Option<[f32; 3]> {
        let [a, b, c] = self.corners;
        let (x, y) = (x as f32 + 0.5, y as f32 + 0.5);
        let wa = ((b[0] - x) * (c[1] - y) - (b[1] - y) * (c[0] - x)) / self.area;
        let wb = ((c[0] - x) * (a[1] - y) - (c[1] - y) * (a[0] - x)) / self.area;
        let wc = 1. - wa - wb;
        (wa >= -1e-6 && wb >= -1e-6 && wc >= -1e-6).then_some([wa, wb, wc])
    }
}

fn charge(budget: &mut usize, width: i32, height: i32) -> Result<(), String> {
    *budget = budget
        .checked_sub((width as usize).saturating_mul(height as usize))
        .ok_or_else(|| tr!("model-paint-budget"))?;
    Ok(())
}

#[derive(Clone, Copy)]
enum Projected {
    Whole(Triangle, [[f32; 3]; 3]),
    Cut(near::Cut),
}

impl Projected {
    fn new(
        tri: &[u32; 3],
        screen: &[[f32; 3]],
        surface: &Surface,
        camera: &Camera,
    ) -> Option<Self> {
        let corners = tri.map(|i| screen[i as usize]);
        if corners.iter().all(|p| p[2] >= near::NEAR) {
            let on = Triangle::new(corners.map(|[x, y, _]| [x, y]))?;
            Some(Self::Whole(on, corners))
        } else {
            let camera_points = tri.map(|i| camera.see(surface.positions[i as usize]).1);
            near::Cut::new(camera_points).map(Self::Cut)
        }
    }

    fn bounds(&self, camera: &Camera) -> ([i32; 2], [i32; 2]) {
        match self {
            Self::Whole(on, _) => (on.min, on.max),
            Self::Cut(cut) => {
                let [x, y, r, b] = cut.bounds(camera);
                (
                    [x.floor() as i32, y.floor() as i32],
                    [r.ceil() as i32, b.ceil() as i32],
                )
            }
        }
    }

    fn depth(&self, camera: &Camera, x: i32, y: i32) -> Option<f32> {
        match self {
            Self::Whole(on, corners) => {
                let w = on.weights(x, y)?;
                Some(1. / (w[0] / corners[0][2] + w[1] / corners[1][2] + w[2] / corners[2][2]))
            }
            Self::Cut(cut) => cut
                .at(camera, [x as f32 + 0.5, y as f32 + 0.5])
                .map(|hit| hit.0),
        }
    }

    fn texel(&self, camera: &Camera, weights: [f32; 3]) -> Option<[f32; 2]> {
        match self {
            Self::Whole(_, corners) => Some(screen_at(*corners, weights)),
            Self::Cut(cut) => cut.texel(camera, weights),
        }
    }
}

/// All projected faces participate in the depth test. Looking up the
/// selected material before this pass would paint through other objects.
fn visibility(
    tiles: &mut Tiles,
    surface: &Surface,
    camera: &Camera,
    screen: &[[f32; 3]],
    size: [u32; 2],
) -> Result<Vec<bool>, String> {
    let mut budget = MAX_SAMPLES;
    let faces = surface.indices.as_chunks::<3>().0;
    for (face, tri) in faces.iter().enumerate() {
        let Some(on) = Projected::new(tri, screen, surface, camera) else {
            continue;
        };
        let (min, max) = on.bounds(camera);
        let [x0, y0] = min.map(|v| v.max(0));
        let [x1, y1] = [0, 1].map(|i| max[i].min(size[i] as i32));
        if x1 <= x0 || y1 <= y0 {
            continue;
        }
        let first = TileKey::of_pixel(x0, y0);
        let last = TileKey::of_pixel(x1 - 1, y1 - 1);
        for (key, tile) in tiles.range_mut(first..=last) {
            if key.x < first.x || key.x > last.x {
                continue;
            }
            let [left, top] = key.origin();
            let (from, to) = (x0.max(left), x1.min(left + TILE));
            let (start, end) = (y0.max(top), y1.min(top + TILE));
            charge(&mut budget, to - from, end - start)?;
            for y in start..end {
                for x in from..to {
                    let i = ((y - top) * TILE + x - left) as usize;
                    if tile.alpha[i] <= 0. {
                        continue;
                    }
                    let Some(depth) = on.depth(camera, x, y) else {
                        continue;
                    };
                    if depth < tile.front[i].depth {
                        tile.front[i] = Hit {
                            face: face as u32,
                            depth,
                        };
                    }
                }
            }
        }
    }
    let mut visible = vec![false; faces.len()];
    for tile in tiles.values() {
        for hit in &tile.front {
            if hit.face != u32::MAX {
                visible[hit.face as usize] = true;
            }
        }
    }
    Ok(visible)
}

/// Bilinear lookup restricted to the visible triangle. At a boundary
/// the contributing pixels on this side are normalized together.
fn ink_at(tiles: &Tiles, face: usize, [x, y]: [f32; 2]) -> f32 {
    if !x.is_finite() || !y.is_finite() || x.abs() > 1.0e7 || y.abs() > 1.0e7 {
        return 0.;
    }
    let (x0, y0) = ((x - 0.5).floor() as i32, (y - 0.5).floor() as i32);
    let (fx, fy) = (x - 0.5 - x0 as f32, y - 0.5 - y0 as f32);
    let (mut amount, mut weight) = (0., 0.);
    for (py, wy) in [(y0, 1. - fy), (y0 + 1, fy)] {
        for (px, wx) in [(x0, 1. - fx), (x0 + 1, fx)] {
            let w = wx * wy;
            let Some(tile) = tiles.get(&TileKey::of_pixel(px, py)) else {
                weight += w;
                continue;
            };
            let i = (py.rem_euclid(TILE) * TILE + px.rem_euclid(TILE)) as usize;
            if tile.alpha[i] <= 0. || tile.front[i].face as usize == face {
                amount += tile.alpha[i] * w;
                weight += w;
            }
        }
    }
    if weight > 1e-6 { amount / weight } else { 0. }
}

/// Locate a texel in the original canvas view. Texture barycentrics are
/// in model space, so the reciprocal-depth interpolation used by the
/// renderer is inverted here, including at strongly tilted surfaces.
fn screen_at(corners: [[f32; 3]; 3], bary: [f32; 3]) -> [f32; 2] {
    let [a, b, c] = corners;
    let [u, v, w] = [0, 1, 2].map(|k| bary[k] * corners[k][2]);
    [0, 1].map(|k| (u * a[k] + v * b[k] + w * c[k]) / (u + v + w))
}

fn projected_points(surface: &Surface, camera: &Camera) -> Vec<[f32; 3]> {
    surface
        .positions
        .iter()
        .map(|&p| {
            let c = camera.see(p).1;
            if c[2] >= near::NEAR {
                camera.screen(c)
            } else {
                [f32::NAN; 3]
            }
        })
        .collect()
}

pub(super) fn mask(
    stroke: &Stroke,
    materials: &Materials,
    surface: &Surface,
    camera: &Camera,
    size: [u32; 2],
) -> Result<Option<Field>, String> {
    let mut tiles = coverage(stroke, size)?;
    if tiles.is_empty() {
        return Ok(None);
    }
    let screen = projected_points(surface, camera);
    let faces = surface.indices.as_chunks::<3>().0;
    let visible = visibility(&mut tiles, surface, camera, &screen, size)?;
    let side = SIDE as i32;
    let mut field = Field::empty(PixelRect {
        x0: 0,
        y0: 0,
        x1: side,
        y1: side,
    });
    let mut budget = MAX_SAMPLES;
    for (face, &seen) in visible.iter().enumerate() {
        if !seen || materials.slot_of(face) != Some(stroke.slot) {
            continue;
        }
        let Some(uv) = materials.uv_of(face) else {
            continue;
        };
        // Retain the triangle's span across a repeat boundary. Wrapping
        // each vertex separately would invert or collapse such a face.
        let anchor = uv[0].map(f32::floor);
        let scaled = uv.map(|p| [0, 1].map(|k| (p[k] - anchor[k]) * side as f32));
        let Some(on) = Triangle::new(scaled) else {
            continue;
        };
        let [x0, y0] = on.min;
        let [x1, y1] = on.max;
        charge(&mut budget, x1.saturating_sub(x0), y1.saturating_sub(y0))?;
        let Some(projected) = Projected::new(&faces[face], &screen, surface, camera) else {
            continue;
        };
        for y in y0..y1 {
            for x in x0..x1 {
                let Some(w) = on.weights(x, y) else { continue };
                let Some(at) = projected.texel(camera, w) else {
                    continue;
                };
                let alpha = ink_at(&tiles, face, at);
                let i = (y.rem_euclid(side) * side + x.rem_euclid(side)) as usize;
                field.alpha[i] = field.alpha[i].max(alpha);
            }
        }
    }
    Ok(field.alpha.iter().any(|v| *v > 0.).then_some(field))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cut_face_blocks_the_back_material_and_rejects_hidden_texels() {
        let size = [65, 65];
        let view = crate::three::View3D {
            yaw: 0.,
            pitch: 0.,
            distance: 2.,
            fov: 90.,
            ..Default::default()
        };
        let camera = Camera::new(&view, size, ([0.; 3], 2.));
        let surface = Surface::smooth(
            vec![
                [-0.25, -0.25, 0.],
                [0.25, -0.25, 0.],
                [0., 0.25, 0.],
                [-0.25, -0.25, 1.],
                [0.25, -0.25, 1.],
                [0., 0.03125, 2.],
            ],
            vec![0, 1, 2, 3, 4, 5],
        );
        let screen = projected_points(&surface, &camera);
        let key = TileKey::of_pixel(32, 32);
        let mut alpha = vec![0.; AREA];
        let middle = 32 * TILE as usize + 32;
        alpha[middle] = 1.;
        let mut tiles = Tiles::from([(
            key,
            Tile {
                alpha,
                front: vec![
                    Hit {
                        face: u32::MAX,
                        depth: f32::INFINITY
                    };
                    AREA
                ],
            },
        )]);
        let visible = visibility(&mut tiles, &surface, &camera, &screen, size).unwrap();
        assert_eq!(visible, [false, true]);
        assert!((tiles[&key].front[middle].depth - 1. / 9.).abs() < 1e-6);
        let p = Projected::new(&[3, 4, 5], &screen, &surface, &camera).unwrap();
        let hit = p.texel(&camera, [1. / 18., 1. / 18., 8. / 9.]).unwrap();
        assert!((ink_at(&tiles, 1, hit) - 1.).abs() < 1e-5);
        assert!(p.texel(&camera, [0.01, 0.01, 0.98]).is_none());
    }

    #[test]
    fn inverse_projection_and_render_interpolation_agree_on_a_tilted_triangle() {
        let corners = [[2., 8., 2.], [12., 5., 4.], [4., 11., 8.]];
        let bary = [0.2, 0.5, 0.3];
        let [x, y] = screen_at(corners, bary);
        let [a, b, c] = corners;
        let area = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
        let u = ((b[0] - x) * (c[1] - y) - (b[1] - y) * (c[0] - x)) / area;
        let v = ((c[0] - x) * (a[1] - y) - (c[1] - y) * (a[0] - x)) / area;
        let z = [u / a[2], v / b[2], (1. - u - v) / c[2]];
        let total = z.iter().sum::<f32>();
        for k in 0..3 {
            assert!((z[k] / total - bary[k]).abs() < 1e-5);
        }
    }
}
