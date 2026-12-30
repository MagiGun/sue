//! Smooth surfaces for the 3D renderer: a mesh with a normal at every
//! point, drawn with soft light, soft edges, guide lines lying on it, fine
//! relief (the veins and tendons of a hand) and a shadow on the floor.
//! Drawing figures and imported models are drawn this way; Sue Paint's
//! plain shapes keep the flat renderer in the parent module.

mod finish;
pub use finish::{Clear, Finish};

#[cfg(test)]
mod clear_tests;

use std::sync::{Arc, Mutex, PoisonError};

#[cfg(test)]
mod normals;

use super::{Buffers, Camera, ShadowMap, View3D, cross, dot, near, normalized, sub};

/// Fine relief over part of a surface: heights over a rectangle of its
/// own two axes, in the surface's units.
#[derive(Clone, Debug, PartialEq)]
pub struct Relief {
    /// Cells across and up.
    pub size: [usize; 2],
    /// How large one cell is, in the surface's units.
    pub cell: f32,
    /// The height of each cell, rows from the bottom.
    pub heights: Vec<f32>,
}

impl Relief {
    /// The slope at `(u, v)` (0 to 1 across and up): how fast the height
    /// rises along each axis.
    #[must_use]
    pub fn slope(&self, u: f32, v: f32) -> [f32; 2] {
        let [w, h] = self.size;
        if w < 3 || h < 3 {
            return [0.0; 2];
        }
        let x = (u * (w - 1) as f32).clamp(1.0, (w - 2) as f32);
        let y = (v * (h - 1) as f32).clamp(1.0, (h - 2) as f32);
        let (x0, y0) = (x.floor() as usize, y.floor() as usize);
        let (fx, fy) = (x - x0 as f32, y - y0 as f32);
        let at = |x: usize, y: usize| self.heights[y.min(h - 1) * w + x.min(w - 1)];
        let grad = |x: usize, y: usize| {
            [
                (at(x + 1, y) - at(x.saturating_sub(1), y)) / (2.0 * self.cell),
                (at(x, y + 1) - at(x, y.saturating_sub(1))) / (2.0 * self.cell),
            ]
        };
        let (a, b, c, d) = (
            grad(x0, y0),
            grad(x0 + 1, y0),
            grad(x0, y0 + 1),
            grad(x0 + 1, y0 + 1),
        );
        [0, 1].map(|k| {
            (a[k] * (1.0 - fx) + b[k] * fx) * (1.0 - fy) + (c[k] * (1.0 - fx) + d[k] * fx) * fy
        })
    }
}

/// A mesh the smooth renderer draws.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Surface {
    /// Its points.
    pub positions: Vec<[f32; 3]>,
    /// The normal at each point.
    pub normals: Vec<[f32; 3]>,
    /// Its triangles.
    pub indices: Vec<u32>,
    /// Lines lying on the surface, each from one point to another.
    pub guides: Vec<[[f32; 3]; 2]>,
    /// Where each point is on the relief: across and up (0 to 1), how
    /// much of the relief it takes (0 to 1) and which of [`Self::axes`]
    /// it lies along. Empty without relief.
    pub detail: Vec<[f32; 4]>,
    /// The relief's two axes on the posed surface, one pair for each
    /// part that carries it (the left hand, the right hand).
    pub axes: Vec<[[f32; 3]; 2]>,
    /// The relief itself.
    pub relief: Option<Arc<Relief>>,
    /// Each point's own color, red, green and blue from 0 to 1 (empty
    /// for plain clay).
    pub colors: Vec<[f32; 3]>,
    /// Where each point is on the picture laid over the surface, across
    /// and down from 0 to 1 (empty without one).
    pub uvs: Vec<[f32; 2]>,
    /// For each triangle, which of [`Self::textures`] is laid over it
    /// (`u32::MAX` for none; empty when no triangle has one).
    pub skins: Vec<u32>,
    /// The pictures laid over the surface.
    pub textures: Vec<Arc<Texture>>,
    /// Reflective materials by triangle. Empty for plain matte surfaces.
    pub finishes: Arc<[Finish]>,
}

/// A picture laid over a surface.
#[derive(Clone, Debug, PartialEq)]
pub struct Texture {
    /// Width and height.
    pub size: [u32; 2],
    /// Red, green, blue and alpha for each pixel, rows from the top.
    pub rgba: Vec<u8>,
}

impl Texture {
    /// The color at `(u, v)` (across and down; the picture repeats
    /// beyond 0 to 1), blended between its nearest pixels.
    #[must_use]
    pub fn at(&self, u: f32, v: f32) -> [f32; 3] {
        let Some((near, [fx, fy])) = self.around(u, v) else {
            return [1.0; 3];
        };
        let [a, b, c, d] = near.map(|at| [0, 1, 2].map(|k| f32::from(self.rgba[at + k]) / 255.0));
        [0, 1, 2].map(|k| {
            (a[k] * (1.0 - fx) + b[k] * fx) * (1.0 - fy) + (c[k] * (1.0 - fx) + d[k] * fx) * fy
        })
    }

    /// How solid the picture is at `(u, v)`, from 0 for clear to 1.
    #[must_use]
    pub fn alpha(&self, u: f32, v: f32) -> f32 {
        let Some((near, [fx, fy])) = self.around(u, v) else {
            return 1.0;
        };
        let [a, b, c, d] = near.map(|at| f32::from(self.rgba[at + 3]) / 255.0);
        (a * (1.0 - fx) + b * fx) * (1.0 - fy) + (c * (1.0 - fx) + d * fx) * fy
    }

    /// The color at `(u, v)` with the clear pixels left out, whatever
    /// color they hide: the edge of cut-out hair has no dark rim.
    #[must_use]
    pub fn solid(&self, u: f32, v: f32) -> [f32; 3] {
        let Some((near, [fx, fy])) = self.around(u, v) else {
            return [1.0; 3];
        };
        let shares = [
            (1.0 - fx) * (1.0 - fy),
            fx * (1.0 - fy),
            (1.0 - fx) * fy,
            fx * fy,
        ];
        let (mut color, mut sum) = ([0.0_f32; 3], 0.0_f32);
        for (at, share) in near.into_iter().zip(shares) {
            let share = share * f32::from(self.rgba[at + 3]);
            for (color, value) in color.iter_mut().zip(&self.rgba[at..at + 3]) {
                *color += share * f32::from(*value) / 255.0;
            }
            sum += share;
        }
        if sum <= 0.0 {
            return self.at(u, v);
        }
        color.map(|value| value / sum)
    }

    /// Where the four pixels round `(u, v)` are kept, and how far it lies
    /// between them across and down.
    fn around(&self, u: f32, v: f32) -> Option<([usize; 4], [f32; 2])> {
        let [w, h] = self.size.map(|value| value as usize);
        if w == 0 || h == 0 || self.rgba.len() < w * h * 4 {
            return None;
        }
        let x = (u - u.floor()) * w as f32 - 0.5;
        let y = (v - v.floor()) * h as f32 - 0.5;
        let (x0, y0) = (x.floor(), y.floor());
        let pixel = |x: f32, y: f32| {
            let x = (x as i64).rem_euclid(w as i64) as usize;
            let y = (y as i64).rem_euclid(h as i64) as usize;
            (y * w + x) * 4
        };
        Some((
            [
                pixel(x0, y0),
                pixel(x0 + 1.0, y0),
                pixel(x0, y0 + 1.0),
                pixel(x0 + 1.0, y0 + 1.0),
            ],
            [x - x0, y - y0],
        ))
    }
}

impl Surface {
    /// How solid triangle `face` is where its corners weigh `weights`: 0
    /// in a hole of its picture, 1 where nothing shows through.
    pub(crate) fn solidity(&self, face: usize, [ka, kb, kc]: [f32; 3]) -> f32 {
        let Some(finish) = self.finishes.get(face).filter(|f| !f.is_solid()) else {
            return 1.0;
        };
        let alpha = self.texture_of(face).map_or(1.0, |texture| {
            let corners = &self.indices[face * 3..face * 3 + 3];
            let [ua, ub, uc] = [0, 1, 2].map(|k| self.uvs[corners[k] as usize]);
            let [u, v] = [0, 1].map(|k| ka * ua[k] + kb * ub[k] + kc * uc[k]);
            texture.alpha(u, v)
        });
        finish.solidity(alpha)
    }

    /// The picture laid over triangle `face`.
    fn texture_of(&self, face: usize) -> Option<&Texture> {
        if self.uvs.len() != self.positions.len() {
            return None;
        }
        let skin = self
            .skins
            .get(face)
            .or(self.skins.is_empty().then_some(&0))?;
        self.textures.get(*skin as usize).map(Arc::as_ref)
    }

    /// The light's view of the surface over `worlds`. Holes and what is
    /// more clear than solid let the light through.
    fn shadow(&self, worlds: &[[f32; 3]], light: [f32; 3]) -> ShadowMap {
        if self.finishes.iter().all(Finish::is_solid) {
            return ShadowMap::from_points(worlds, &self.indices, light);
        }
        ShadowMap::from_solid(worlds, &self.indices, light, |face, weights| {
            self.solidity(face, weights) >= 0.5
        })
    }

    /// A surface of `positions` and `indices` with smooth normals: each
    /// point's is the mean of its triangles', larger triangles counting
    /// more.
    #[must_use]
    pub fn smooth(positions: Vec<[f32; 3]>, indices: Vec<u32>) -> Self {
        let normals = smooth_normals(&positions, &indices);
        Self {
            positions,
            normals,
            indices,
            ..Self::default()
        }
    }

    /// A surface with a fold kept wherever two faces meet at more than
    /// `crease` degrees: points are split there, so a box keeps its
    /// edges and a ball is round.
    #[must_use]
    pub fn creased(positions: &[[f32; 3]], indices: &[u32], crease: f32) -> Self {
        let normals = Self::crease_normals(positions, indices, crease);
        Self::with_corners(positions, indices, normals)
    }

    /// Face order matters: keep the area weighted sums bit identical
    /// to a per-point list. A packed list avoids one allocation for
    /// every vertex in a new mesh.
    pub(crate) fn crease_normals(
        positions: &[[f32; 3]],
        indices: &[u32],
        crease: f32,
    ) -> Vec<[f32; 3]> {
        let fold = crease.to_radians().cos();
        let tris = indices.as_chunks::<3>().0;
        let corners = tris.as_flattened();
        let mut starts = vec![0usize; positions.len() + 1];
        let mut faces = Vec::with_capacity(tris.len());
        for tri in tris {
            let [a, b, c] = tri.map(|i| {
                starts[i as usize] += 1;
                positions[i as usize]
            });
            let vector = cross(sub(b, a), sub(c, a));
            faces.push((vector, normalized(vector)));
        }
        let mut count = 0;
        for offset in &mut starts {
            count += *offset;
            *offset = count;
        }
        let mut around = vec![0u32; corners.len()];
        for (corner, &index) in corners.iter().enumerate().rev() {
            let end = &mut starts[index as usize];
            *end -= 1;
            around[*end] = (corner / 3) as u32;
        }
        let mut normals = Vec::with_capacity(corners.len());
        for (face, tri) in tris.iter().enumerate() {
            let mine = faces[face].1;
            for &index in tri {
                let at = index as usize;
                let mut sum = [0.0f32; 3];
                for &neighbor in &around[starts[at]..starts[at + 1]] {
                    let (area, unit) = faces[neighbor as usize];
                    if dot(mine, unit) >= fold {
                        for axis in 0..3 {
                            sum[axis] += area[axis];
                        }
                    }
                }
                normals.push(normalized(sum));
            }
        }
        normals
    }

    pub(crate) fn with_corners(
        points: &[[f32; 3]],
        corners: &[u32],
        normals: Vec<[f32; 3]>,
    ) -> Self {
        let count = normals.len();
        Self {
            positions: corners[..count]
                .iter()
                .map(|&at| points[at as usize])
                .collect(),
            normals,
            indices: (0..count as u32).collect(),
            ..Self::default()
        }
    }

    /// The middle and largest extent of the surface.
    #[must_use]
    pub fn frame(&self) -> ([f32; 3], f32) {
        frame_of_points(&self.positions)
    }
}

/// The middle and largest extent of `points` (a box 2 wide when empty).
#[must_use]
pub fn frame_of_points(points: &[[f32; 3]]) -> ([f32; 3], f32) {
    let (mut min, mut max) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
    for p in points {
        for axis in 0..3 {
            min[axis] = min[axis].min(p[axis]);
            max[axis] = max[axis].max(p[axis]);
        }
    }
    if !min[0].is_finite() {
        return ([0.0; 3], 2.0);
    }
    let middle = [0, 1, 2].map(|axis| (min[axis] + max[axis]) / 2.0);
    let extent = (0..3)
        .map(|axis| max[axis] - min[axis])
        .fold(0.0_f32, f32::max);
    (middle, extent)
}

/// The normal at each of `positions`: the mean of its triangles', larger
/// triangles counting more.
#[must_use]
pub fn smooth_normals(positions: &[[f32; 3]], indices: &[u32]) -> Vec<[f32; 3]> {
    let mut normals = vec![[0.0_f32; 3]; positions.len()];
    for t in indices.as_chunks::<3>().0 {
        let [a, b, c] = t.map(|i| positions[i as usize]);
        let face = cross(sub(b, a), sub(c, a));
        for &i in t {
            for axis in 0..3 {
                normals[i as usize][axis] += face[axis];
            }
        }
    }
    for normal in &mut normals {
        *normal = normalized(*normal);
    }
    normals
}

/// The direction the light of `view` comes from.
#[must_use]
pub fn light_of(view: &View3D) -> [f32; 3] {
    let angle = (view.light + if view.follow_light { view.yaw } else { 0.0 }).to_radians();
    let height = view.light_height.to_radians();
    normalized([
        angle.sin() * height.cos(),
        height.sin(),
        angle.cos() * height.cos(),
    ])
}

/// Runs `work(first_row, band)` on `data` (`width` values a row) cut
/// into bands of rows, on the shared workers (the compositor's), each
/// worker taking the next band not yet begun so uneven bands even out.
pub(crate) fn in_bands<T: Send>(
    data: &mut [T],
    width: usize,
    work: impl Fn(usize, &mut [T]) + Sync,
) {
    if data.is_empty() || width == 0 {
        return;
    }
    let height = data.len() / width;
    // Enough bands that every worker has several to take.
    let rows = height
        .div_ceil(crate::composite::workers().max(1) * 8)
        .max(4);
    let bands: Vec<Mutex<&mut [T]>> = data.chunks_mut(width * rows).map(Mutex::new).collect();
    let _ = crate::composite::each_index(bands.len(), |index| {
        let mut band = bands[index].lock().unwrap_or_else(PoisonError::into_inner);
        work(index * rows, &mut band);
    });
}

/// A 5 by 5 box blur of `values` (`width` across), each value the mean
/// of those round it that lie inside, worked as a pass across and a pass
/// down, both in bands on the shared workers.
fn box_blur(mut values: Vec<f32>, width: usize) -> Vec<f32> {
    if values.is_empty() || width == 0 {
        return values;
    }
    let height = values.len() / width;
    let mut across = vec![0.0_f32; values.len()];
    in_bands(&mut across, width, |first, band| {
        for (row, line) in band.chunks_mut(width).enumerate() {
            let source = &values[(first + row) * width..(first + row + 1) * width];
            for (x, out) in line.iter_mut().enumerate() {
                let (from, to) = (x.saturating_sub(2), (x + 3).min(width));
                *out = source[from..to].iter().sum::<f32>();
            }
        }
    });
    // The across pass has finished reading the source. The pass down
    // writes into its storage, saving one whole page of floats.
    in_bands(&mut values, width, |first, band| {
        for (row, line) in band.chunks_mut(width).enumerate() {
            let y = first + row;
            let (from, to) = (y.saturating_sub(2), (y + 3).min(height));
            for (x, value) in line.iter_mut().enumerate() {
                let count = ((x + 3).min(width) - x.saturating_sub(2)) * (to - from);
                let sum: f32 = (from..to).map(|sy| across[sy * width + x]).sum();
                *value = sum / count as f32;
            }
        }
    });
    values
}

// Keep one entry per original triangle, even when the near plane cuts
// it into a quadrilateral. A visible triangle keeps its projected data.
#[derive(Clone, Copy)]
enum Face {
    Whole { corners: [[f32; 3]; 3], area: f32 },
    Cut(near::Cut),
}

#[derive(Clone, Copy)]
struct Placed {
    face: Face,
    rows: [usize; 2],
    columns: [usize; 2],
}

/// One band of the canvas's rows of [`Buffers`], for one worker to fill.
struct Rows<'a> {
    first: usize,
    depth: &'a mut [f32],
    normal: &'a mut [[f32; 3]],
    light: &'a mut [f32],
    fog: &'a mut [f32],
    cover: &'a mut [f32],
    faint: &'a mut [bool],
    color: &'a mut [[f32; 3]],
    guide: &'a mut [f32],
}

/// One sample of the finer picture the surface is drawn into before it
/// is brought down to the canvas.
#[derive(Clone, Copy)]
struct Sample {
    depth: f32,
    normal: [f32; 3],
    light: f32,
    fog: f32,
    color: [f32; 3],
    /// How much of the sample the surface fills.
    cover: f32,
}

impl Sample {
    /// `veil`, part of a see-through surface, in front of this. Depth
    /// and normal stay with what is mostly seen.
    fn behind(self, veil: Self) -> Self {
        let under = self.cover * (1.0 - veil.cover);
        let cover = veil.cover + under;
        if cover <= 0.0 {
            return self;
        }
        let (a, b) = (veil.cover / cover, under / cover);
        let light = a * veil.light + b * self.light;
        let seen = if self.cover <= 0.0 || veil.cover >= 0.5 {
            veil
        } else {
            self
        };
        Self {
            depth: seen.depth,
            normal: seen.normal,
            light,
            fog: a * veil.fog + b * self.fog,
            // The light each color sends back is what adds up.
            color: [0, 1, 2].map(|k| {
                if light > 1e-6 {
                    (a * veil.color[k] * veil.light + b * self.color[k] * self.light) / light
                } else {
                    a * veil.color[k] + b * self.color[k]
                }
            }),
            cover,
        }
    }
}

/// `surface` as `view` sees it on a `size` canvas, framed by `frame`:
/// every pixel's depth, normal and light, how much of the pixel the
/// surface covers (so its edge is soft), its guide lines and its shadow
/// on the floor. `view.fast` draws without the finer picture, for while
/// something is dragged.
#[must_use]
pub fn render_surface(
    surface: &Surface,
    view: &View3D,
    size: [u32; 2],
    frame: ([f32; 3], f32),
) -> Buffers {
    render_coated(surface, view, size, frame, None)
}

pub(super) fn render_coated(
    surface: &Surface,
    view: &View3D,
    size: [u32; 2],
    frame: ([f32; 3], f32),
    coats: Option<&super::paint::Coats<'_>>,
) -> Buffers {
    coated_window(
        surface,
        view,
        size,
        frame,
        coats,
        super::Window::full(view.grid(size)),
    )
}

#[allow(clippy::needless_range_loop)]
pub(super) fn coated_window(
    surface: &Surface,
    view: &View3D,
    size: [u32; 2],
    frame: ([f32; 3], f32),
    coats: Option<&super::paint::Coats<'_>>,
    window: super::Window,
) -> Buffers {
    let grid = window.grid();
    let (w, h) = (grid[0] as usize, grid[1] as usize);
    let mut buffers = Buffers {
        size: grid,
        depth: vec![f32::INFINITY; w * h],
        normal: vec![[0.0; 3]; w * h],
        light: vec![0.0; w * h],
        fog: vec![0.0; w * h],
        cover: vec![0.0; w * h],
        faint: Vec::new(),
        guide: Vec::new(),
        floor: Vec::new(),
        color: Vec::new(),
        region: [0; 4],
    };
    if surface.positions.is_empty() || w == 0 || h == 0 {
        return buffers;
    }
    let lens = Camera::new(view, size, frame);
    let light = light_of(view);
    let seen: Vec<([f32; 3], [f32; 3])> = surface.positions.iter().map(|p| lens.see(*p)).collect();
    let screen: Vec<[f32; 3]> = seen
        .iter()
        .map(|(_, c)| {
            if c[2] >= near::NEAR {
                lens.screen(*c)
            } else {
                [f32::NAN; 3]
            }
        })
        .collect();
    // The part of the canvas the surface can show on.
    let [cols, rows] = view.grid(size).map(|n| n as usize);
    let (mut x0, mut y0, mut x1, mut y1) = (cols as f32, rows as f32, 0.0_f32, 0.0_f32);
    let triangles = surface.indices.as_chunks::<3>().0;
    let crossing = |t: &[u32; 3]| near::Cut::new(t.map(|i| seen[i as usize].1));
    let mut hidden = false;
    for s in &screen {
        if s[0].is_finite() {
            x0 = x0.min(s[0]);
            y0 = y0.min(s[1]);
            x1 = x1.max(s[0]);
            y1 = y1.max(s[1]);
        } else {
            hidden = true;
        }
    }
    // The near-plane intersections may reach a window that contains
    // none of the original visible vertices. Keep these bounds global.
    if hidden {
        for cut in triangles.iter().filter_map(crossing) {
            let [l, t, r, b] = cut.bounds(&lens);
            x0 = x0.min(l);
            y0 = y0.min(t);
            x1 = x1.max(r);
            y1 = y1.max(b);
        }
    }
    let left = (x0.floor().max(0.0) as usize).min(cols);
    let top = (y0.floor().max(0.0) as usize).min(rows);
    let right = ((x1.ceil() + 1.0).max(0.0) as usize).min(cols);
    let bottom = ((y1.ceil() + 1.0).max(0.0) as usize).min(rows);
    if right <= left || bottom <= top {
        return buffers;
    }
    let x0 = left.saturating_sub(window.x);
    let y0 = top.saturating_sub(window.y);
    let x1 = right.saturating_sub(window.x).min(w);
    let y1 = bottom.saturating_sub(window.y).min(h);
    if x1 <= x0 || y1 <= y0 {
        // A floor shadow can enter a tile even when the model does not.
        if view.floor {
            let worlds: Vec<_> = seen.iter().map(|(p, _)| *p).collect();
            let low = worlds.iter().map(|p| p[1]).fold(f32::INFINITY, f32::min);
            let shadow = surface.shadow(&worlds, light);
            buffers.floor = floor_shadow(&lens, &shadow, low, window, &buffers);
            buffers.region = [0, 0, grid[0], grid[1]];
        }
        return buffers;
    }
    let finished = !surface.finishes.is_empty();
    if coats.is_some()
        || finished
        || surface.colors.len() == surface.positions.len()
        || (surface.uvs.len() == surface.positions.len() && !surface.textures.is_empty())
    {
        // Only covered pixels have a color, each one written below, so
        // the rest is left as the system hands it out (zero, and not
        // written over the whole canvas).
        buffers.color = vec![[0.0; 3]; w * h];
    }
    let veiled = surface
        .finishes
        .iter()
        .any(|f| matches!(f.clear, Clear::Through | Clear::Pieces));
    let piece = |face: usize| {
        surface
            .finishes
            .get(face)
            .is_some_and(|f| f.clear == Clear::Pieces)
    };
    // As good as solid, a step of a picture's 255 being the least seen.
    let whole = 254.5 / 255.0;
    if veiled {
        buffers.faint = vec![false; w * h];
    }
    let fine = if view.fast { 1 } else { 2 };
    let (tw, th) = ((x1 - x0) * fine, (y1 - y0) * fine);
    // Its own colors, when it has any: a color at each point, pictures
    // laid over its triangles, or both.
    let tinted = surface.colors.len() == surface.positions.len();
    let pictured = surface.uvs.len() == surface.positions.len() && !surface.textures.is_empty();
    let colored = tinted || pictured || finished || coats.is_some();
    let (low, high) = seen
        .iter()
        .fold((f32::INFINITY, f32::NEG_INFINITY), |(low, high), (p, _)| {
            (low.min(p[1]), high.max(p[1]))
        });
    let fog_top = low + (high - low) * view.fog_height;
    let fog_at = |y: f32| {
        if view.fog <= 0.0 || fog_top <= low {
            return 0.0;
        }
        (view.fog * ((fog_top - y) / (fog_top - low)).clamp(0.0, 1.0)).clamp(0.0, 1.0)
    };
    let worlds: Vec<[f32; 3]> = seen.iter().map(|(p, _)| *p).collect();
    let shadow = (view.shadows || view.floor).then(|| surface.shadow(&worlds, light));
    let f = fine as f32;
    // Keep barycentric and guide math relative to the original model
    // bounds. Subtracting a different tile origin in f32 changes edges.
    let dx0 = (window.x + x0 - left) * fine;
    let dy0 = (window.y + y0 - top) * fine;
    let to_tile = |s: [f32; 3]| [(s[0] - left as f32) * f, (s[1] - top as f32) * f, s[2]];
    let relief = surface
        .relief
        .as_deref()
        .filter(|_| !surface.detail.is_empty());
    // Where each triangle lies on the finer picture.
    let placed: Vec<Option<Placed>> = triangles
        .iter()
        .map(|t| {
            let points = t.map(|i| screen[i as usize]);
            let (face, [l, t, r, b]) = if points.iter().all(|s| s[0].is_finite()) {
                let [pa, pb, pc] = points.map(to_tile);
                let area = (pb[0] - pa[0]) * (pc[1] - pa[1]) - (pb[1] - pa[1]) * (pc[0] - pa[0]);
                if !area.is_finite() || area.abs() < 1e-6 {
                    return None;
                }
                let bounds = [
                    pa[0].min(pb[0]).min(pc[0]),
                    pa[1].min(pb[1]).min(pc[1]),
                    pa[0].max(pb[0]).max(pc[0]),
                    pa[1].max(pb[1]).max(pc[1]),
                ];
                (
                    Face::Whole {
                        corners: [pa, pb, pc],
                        area,
                    },
                    bounds,
                )
            } else {
                let cut = crossing(t)?;
                let [l, t, r, b] = cut.bounds(&lens);
                let [l, t, _] = to_tile([l, t, 0.]);
                let [r, b, _] = to_tile([r, b, 0.]);
                (Face::Cut(cut), [l, t, r, b])
            };
            let bx0 = (l.floor() as usize).saturating_sub(dx0);
            let bx1 = (r.ceil() as usize).saturating_sub(dx0).min(tw);
            let by0 = (t.floor() as usize).saturating_sub(dy0);
            let by1 = (b.ceil() as usize).saturating_sub(dy0).min(th);
            (bx0 < bx1 && by0 < by1).then_some(Placed {
                face,
                rows: [by0, by1],
                columns: [bx0, bx1],
            })
        })
        .collect();
    // Return depth and perspective-correct weights of the original
    // corners. Only cut faces need to reconstruct the full camera ray.
    let sample = |on: &Placed, x: usize, y: usize| {
        let (px, py) = ((x + dx0) as f32 + 0.5, (y + dy0) as f32 + 0.5);
        match on.face {
            Face::Cut(cut) => cut.at(&lens, [left as f32 + px / f, top as f32 + py / f]),
            Face::Whole {
                corners: [pa, pb, pc],
                area,
            } => {
                let wa = ((pb[0] - px) * (pc[1] - py) - (pb[1] - py) * (pc[0] - px)) / area;
                let wb = ((pc[0] - px) * (pa[1] - py) - (pc[1] - py) * (pa[0] - px)) / area;
                // Two triangles find the same value with the other sign
                // for the edge they share, so no point falls between
                // them, as it would by the rounding of what is left.
                let edge = ((pa[0] - px) * (pb[1] - py) - (pa[1] - py) * (pb[0] - px)) / area;
                if !(wa >= 0.0 && wb >= 0.0 && edge >= 0.0) {
                    return None;
                }
                let wc = (1.0 - wa - wb).max(0.0);
                let (ka, kb, kc) = (wa / pa[2], wb / pb[2], wc / pc[2]);
                let depth = 1.0 / (ka + kb + kc);
                Some((depth, [ka * depth, kb * depth, kc * depth]))
            }
        }
    };
    // Guide lines on the finer picture, each from end to end with its
    // depth at both.
    let half = 0.55 * f;
    let segments: Vec<([f32; 3], [f32; 3])> = surface
        .guides
        .iter()
        .filter_map(|[a, b]| {
            let [ca, cb] = near::segment(lens.see(*a).1, lens.see(*b).1)?;
            Some((to_tile(lens.screen(ca)), to_tile(lens.screen(cb))))
        })
        .collect();
    let guided = !surface.guides.is_empty();
    if guided {
        buffers.guide = vec![0.0; w * h];
    }
    // Band by band of the canvas's rows on the shared workers, each band
    // its own rows of the finer picture: first which triangle is
    // nearest at each sample (every triangle in order, as one pass
    // would), then that one sample shaded once, the guide lines laid on
    // it, and each canvas pixel the mean of its samples.
    let share = 1.0 / (fine * fine) as f32;
    let (from, to) = (y0 * w, y1 * w);
    let mut rows: Vec<Mutex<Rows<'_>>> = Vec::new();
    {
        let per = (y1 - y0)
            .div_ceil(crate::composite::workers().max(1) * 8)
            .max(2)
            * w;
        let mut colors = buffers.color.get_mut(from..to).map(|c| c.chunks_mut(per));
        let mut guides = buffers.guide.get_mut(from..to).map(|g| g.chunks_mut(per));
        let mut faints = buffers.faint.get_mut(from..to).map(|f| f.chunks_mut(per));
        for (index, ((((depth, normal), light), fog), cover)) in buffers.depth[from..to]
            .chunks_mut(per)
            .zip(buffers.normal[from..to].chunks_mut(per))
            .zip(buffers.light[from..to].chunks_mut(per))
            .zip(buffers.fog[from..to].chunks_mut(per))
            .zip(buffers.cover[from..to].chunks_mut(per))
            .enumerate()
        {
            rows.push(Mutex::new(Rows {
                first: y0 + index * (per / w),
                depth,
                normal,
                light,
                fog,
                cover,
                color: colors.as_mut().and_then(Iterator::next).unwrap_or_default(),
                guide: guides.as_mut().and_then(Iterator::next).unwrap_or_default(),
                faint: faints.as_mut().and_then(Iterator::next).unwrap_or_default(),
            }));
        }
    }
    let _ = crate::composite::each_index(rows.len(), |index| {
        let mut out = rows[index].lock().unwrap_or_else(PoisonError::into_inner);
        let out = &mut *out;
        let count = out.depth.len() / w;
        // This band's rows of the finer picture.
        let top = (out.first - y0) * fine;
        let last = top + count * fine;
        let empty = Sample {
            depth: f32::INFINITY,
            normal: [0.0; 3],
            light: 0.0,
            fog: 0.0,
            color: [1.0; 3],
            cover: 0.0,
        };
        let mut samples = vec![empty; count * fine * tw];
        let mut nearest = vec![u32::MAX; samples.len()];
        // Half clear points: where, how far, which triangle, how solid.
        let mut veils: Vec<(u32, f32, u32, f32)> = Vec::new();
        for (face, on) in placed.iter().enumerate() {
            let Some(on) = on else { continue };
            if on.rows[1] <= top || on.rows[0] >= last {
                continue;
            }
            let solid = surface.finishes.get(face).is_none_or(Finish::is_solid);
            for y in on.rows[0].max(top)..on.rows[1].min(last) {
                for x in on.columns[0]..on.columns[1] {
                    let Some((depth, weights)) = sample(on, x, y) else {
                        continue;
                    };
                    let at = (y - top) * tw + x;
                    if depth >= samples[at].depth {
                        continue;
                    }
                    if !solid {
                        let amount = surface.solidity(face, weights);
                        if amount < whole || piece(face) {
                            if amount > 1.0 - whole {
                                veils.push((at as u32, depth, face as u32, amount));
                            }
                            continue;
                        }
                    }
                    samples[at].depth = depth;
                    nearest[at] = face as u32;
                }
            }
        }
        let shaded = |at: usize, face: u32, cover: f32| {
            let face = face as usize;
            let on = placed.get(face)?.as_ref()?;
            let (x, y) = (at % tw, top + at / tw);
            let (depth, [ka, kb, kc]) = sample(on, x, y)?;
            let [ia, ib, ic] = triangles[face].map(|i| i as usize);
            let mix = |a: [f32; 3], b: [f32; 3], c: [f32; 3]| {
                [0, 1, 2].map(|axis| ka * a[axis] + kb * b[axis] + kc * c[axis])
            };
            let world = mix(worlds[ia], worlds[ib], worlds[ic]);
            let [na, nb, nc] = [ia, ib, ic].map(|i| surface.normals[i]);
            let mut normal = normalized(mix(na, nb, nc));
            if let Some(relief) = relief {
                let [da, db, dc] = [ia, ib, ic].map(|i| surface.detail[i]);
                let amount = ka * da[2] + kb * db[2] + kc * dc[2];
                if amount > 0.01
                    && let Some([across, up]) = surface.axes.get(da[3] as usize)
                {
                    let u = ka * da[0] + kb * db[0] + kc * dc[0];
                    let v = ka * da[1] + kb * db[1] + kc * dc[1];
                    let [su, sv] = relief.slope(u, v);
                    normal =
                        normalized([0, 1, 2].map(|axis| {
                            normal[axis] - amount * (su * across[axis] + sv * up[axis])
                        }));
                }
            }
            // Toward the camera, whichever way the face winds.
            let toward = normalized(sub(lens.eye, world));
            let mut facing_eye = dot(normal, toward);
            if facing_eye < 0.0 {
                normal = normal.map(|value| -value);
                facing_eye = -facing_eye;
            }
            let sunlit = if view.shadows && !piece(face) {
                shadow.as_ref().map_or(1.0, |shadow| shadow.lit(world))
            } else {
                1.0
            };
            // A soft key light that wraps a little round the form, a
            // faint fill from the camera, and edges that turn away a
            // touch darker, as a clay figure under a studio lamp.
            let wrap = 0.25;
            let key = ((dot(normal, light) + wrap) / (1.0 + wrap)).max(0.0);
            let fill = 0.12 * facing_eye;
            let rim = 0.86 + 0.14 * facing_eye.sqrt();
            let mut lit = (view.ambient
                + (1.0 - view.ambient) * view.intensity * (key * sunlit * 0.92 + fill))
                * rim;
            let mut color = if tinted {
                mix(surface.colors[ia], surface.colors[ib], surface.colors[ic])
            } else {
                [1.0; 3]
            };
            let uv = if pictured {
                let [ua, ub, uc] = [ia, ib, ic].map(|i| surface.uvs[i]);
                [0, 1].map(|k| ka * ua[k] + kb * ub[k] + kc * uc[k])
            } else {
                [0.; 2]
            };
            if pictured && let Some(texture) = surface.texture_of(face) {
                let seen = if surface.finishes.get(face).is_none_or(Finish::is_solid) {
                    texture.at(uv[0], uv[1])
                } else {
                    texture.solid(uv[0], uv[1])
                };
                color = [0, 1, 2].map(|k| color[k] * seen[k]);
            }
            if let Some(coats) = coats {
                color = coats.over(face, [ka, kb, kc], color);
            }
            // Paint and textures supply the pigment under the finish.
            // Leave matte clay and the original comic shading untouched.
            if let Some(finish) = surface.finishes.get(face) {
                let material = finish.sample(&surface.textures, uv);
                (color, lit) = finish::shade(
                    color,
                    material,
                    lit,
                    finish::Lighting {
                        normal,
                        toward,
                        light,
                        sunlit,
                        ambient: view.ambient,
                        intensity: view.intensity,
                    },
                );
            }
            Some(Sample {
                depth,
                normal,
                light: lit.clamp(0., 1.),
                fog: fog_at(world[1]),
                color,
                cover,
            })
        };
        for (at, face) in nearest.iter().enumerate() {
            if let Some(seen) = shaded(at, *face, 1.0) {
                samples[at] = seen;
            }
        }
        // What is half clear and in front, laid over from far to near.
        veils.retain(|(at, depth, ..)| *depth < samples[*at as usize].depth);
        veils.sort_unstable_by(|a, b| {
            let far_first = b.1.total_cmp(&a.1);
            a.0.cmp(&b.0).then(far_first).then(a.2.cmp(&b.2))
        });
        for pile in veils.chunk_by_mut(|a, b| a.0 == b.0) {
            for pieces in pile.chunk_by_mut(|a, b| piece(a.2 as usize) && piece(b.2 as usize)) {
                if pieces.len() > 1 {
                    pieces.sort_unstable_by_key(|veil| veil.2);
                }
            }
            // Nothing shows from behind the last solid one.
            let first = pile.iter().rposition(|veil| veil.3 >= whole).unwrap_or(0);
            for &(at, _, face, amount) in &pile[first..] {
                if let Some(veil) = shaded(at as usize, face, amount) {
                    let under = &mut samples[at as usize];
                    *under = under.behind(veil);
                }
            }
        }
        // Guide lines, lying on the surface: drawn where nothing nearer
        // hides them.
        let mut guide = vec![0.0_f32; if guided { samples.len() } else { 0 }];
        for (sa, sb) in &segments {
            let (sa, sb) = (*sa, *sb);
            let gx0 =
                ((sa[0].min(sb[0]) - half - 1.0).floor().max(0.0) as usize).saturating_sub(dx0);
            let gx1 = ((sa[0].max(sb[0]) + half + 2.0).max(0.0) as usize)
                .saturating_sub(dx0)
                .min(tw);
            let gy0 =
                ((sa[1].min(sb[1]) - half - 1.0).floor().max(0.0) as usize).saturating_sub(dy0);
            let gy1 = ((sa[1].max(sb[1]) + half + 2.0).max(0.0) as usize)
                .saturating_sub(dy0)
                .min(th);
            let (gy0, gy1) = (gy0.max(top), gy1.min(last));
            if gy0 >= gy1 {
                continue;
            }
            let (dx, dy) = (sb[0] - sa[0], sb[1] - sa[1]);
            let length = (dx * dx + dy * dy).max(1e-6);
            for y in gy0..gy1 {
                for x in gx0..gx1 {
                    let (px, py) = ((x + dx0) as f32 + 0.5, (y + dy0) as f32 + 0.5);
                    let along = (((px - sa[0]) * dx + (py - sa[1]) * dy) / length).clamp(0.0, 1.0);
                    let (qx, qy) = (sa[0] + dx * along, sa[1] + dy * along);
                    let distance = ((px - qx).powi(2) + (py - qy).powi(2)).sqrt();
                    let ink = (half + 0.5 - distance).clamp(0.0, 1.0);
                    if ink <= 0.0 {
                        continue;
                    }
                    let depth = 1.0 / ((1.0 - along) / sa[2] + along / sb[2]);
                    let at = (y - top) * tw + x;
                    if depth <= samples[at].depth * 1.012 + 0.004 && samples[at].depth.is_finite() {
                        guide[at] = guide[at].max(ink);
                    }
                }
            }
        }
        // Down to the canvas: each pixel the mean of its samples.
        for row in 0..count {
            for x in x0..x1 {
                let (mut depth, mut normal, mut lit, mut fog, mut hits, mut line) =
                    (f32::INFINITY, [0.0_f32; 3], 0.0, 0.0, 0.0_f32, 0.0);
                let mut color = [0.0_f32; 3];
                let mut firm = false;
                for sy in 0..fine {
                    for sx in 0..fine {
                        let at = (row * fine + sy) * tw + (x - x0) * fine + sx;
                        let sample = &samples[at];
                        if sample.depth.is_finite() {
                            let part = sample.cover;
                            depth = depth.min(sample.depth);
                            for axis in 0..3 {
                                normal[axis] += sample.normal[axis] * part;
                            }
                            lit += sample.light * part;
                            fog += sample.fog * part;
                            for k in 0..3 {
                                // Average the reflected light, including across
                                // edges between different finishes.
                                color[k] += sample.color[k]
                                    * if finished { sample.light } else { 1. }
                                    * part;
                            }
                            hits += part;
                            firm |= part >= 0.5;
                        }
                        if guided {
                            line += guide[at];
                        }
                    }
                }
                if hits > 0.0 {
                    let to = row * w + x;
                    out.depth[to] = depth;
                    out.normal[to] = normalized(normal);
                    out.light[to] = lit / hits;
                    out.fog[to] = fog / hits;
                    out.cover[to] = hits * share;
                    if veiled {
                        out.faint[to] = !firm;
                    }
                    if colored {
                        let divisor = if finished { lit.max(1e-8) } else { hits };
                        out.color[to] = color.map(|value| value / divisor);
                    }
                    if guided {
                        out.guide[to] = line * share;
                    }
                }
            }
        }
    });
    drop(rows);
    if !view.fast {
        occlude(&mut buffers, &lens, [x0, y0, x1, y1], window);
    }
    buffers.region = [x0, y0, x1, y1].map(|value| value as u32);
    if view.floor
        && let Some(shadow) = &shadow
    {
        buffers.floor = floor_shadow(&lens, shadow, low, window, &buffers);
        buffers.region = [0, 0, grid[0], grid[1]];
    }
    buffers
}

/// Darkens what sits in a hollow: where the surface round a pixel comes
/// nearer the camera than the pixel itself (between the fingers, under
/// the chin, where an arm lies against the body).
fn occlude(
    buffers: &mut Buffers,
    lens: &Camera,
    [x0, y0, x1, y1]: [usize; 4],
    window: super::Window,
) {
    let w = buffers.size[0] as usize;
    let h = buffers.size[1] as usize;
    // The 24 samples round each pixel: eight directions, three rings
    // out, each ring turned a little so the samples do not line up into
    // bands. Their turns (before each pixel's own) are worked once.
    let turns: Vec<([f32; 2], f32)> = (0..8)
        .flat_map(|k| {
            [0.3_f32, 0.65, 1.0]
                .into_iter()
                .enumerate()
                .map(move |(ring, step)| {
                    let (sin, cos) = ((k as f32 + ring as f32 * 0.37) * 0.785).sin_cos();
                    ([cos, sin], step)
                })
        })
        .collect();
    let reach = 0.05_f32;
    let span = x1 - x0;
    let mut shade = vec![1.0_f32; span * (y1 - y0)];
    let depths = &buffers.depth;
    in_bands(&mut shade, span, |first, band| {
        for (at, value) in band.iter_mut().enumerate() {
            let (x, y) = (x0 + at % span, y0 + first + at / span);
            let depth = depths[y * w + x];
            if !depth.is_finite() {
                continue;
            }
            let radius = (reach * lens.focal / depth).clamp(2.0, 48.0);
            let mut hidden = 0.0;
            // The pixel's own turn, added to each sample's.
            let (gx, gy) = (window.x + x, window.y + y);
            let (sin, cos) = ((gx + gy * 3) as f32 * 0.61 * 0.785).sin_cos();
            for &([c, s], step) in &turns {
                {
                    let (tc, ts) = (c * cos - s * sin, s * cos + c * sin);
                    let sx = (gx as f32 + tc * radius * step).round() - window.x as f32;
                    let sy = (gy as f32 + ts * radius * step).round() - window.y as f32;
                    if sx < 0.0 || sy < 0.0 || sx >= w as f32 || sy >= h as f32 {
                        continue;
                    }
                    let other = depths[sy as usize * w + sx as usize];
                    if !other.is_finite() {
                        continue;
                    }
                    let nearer = depth - other;
                    // Nearer, but not so much nearer that it is another
                    // thing altogether in front.
                    let rises = ((nearer - reach * 0.08 * step) / (reach * 0.5)).clamp(0.0, 1.0);
                    hidden += rises * (1.0 - (nearer / (reach * 3.0)).min(1.0)) / 24.0;
                }
            }
            *value = 1.0 - 0.9 * hidden.min(1.0);
        }
    });
    // Smoothed, so the shade lies soft and shows no grain.
    let shade = box_blur(box_blur(shade, span), span);
    for y in y0..y1 {
        for x in x0..x1 {
            buffers.light[y * w + x] *= shade[(y - y0) * span + (x - x0)];
        }
    }
}

/// How dark the model's shadow lies on the floor (the height of its
/// lowest point) at each pixel the model does not cover, softened.
pub(super) fn floor_shadow(
    lens: &Camera,
    shadow: &ShadowMap,
    floor: f32,
    window: super::Window,
    buffers: &Buffers,
) -> Vec<f32> {
    let [w, h] = window.grid().map(|n| n as usize);
    let mut dark = vec![0.0_f32; w * h];
    in_bands(&mut dark, w, |first, band| {
        for (at, value) in band.iter_mut().enumerate() {
            let (x, y) = (at % w, first + at / w);
            // The ray through the pixel, to the floor.
            let (cx, cy) = (
                ((x + window.x) as f32 + 0.5 - lens.size[0] / 2.0) / lens.focal,
                -((y + window.y) as f32 + 0.5 - lens.size[1] / 2.0) / lens.focal,
            );
            let ray = [0, 1, 2]
                .map(|axis| lens.forward[axis] + lens.right[axis] * cx + lens.up[axis] * cy);
            if ray[1].abs() < 1e-6 {
                continue;
            }
            let t = (floor - lens.eye[1]) / ray[1];
            if t <= 0.0 {
                continue;
            }
            let hit = [0, 1, 2].map(|axis| lens.eye[axis] + ray[axis] * t);
            let depth = t * dot(ray, lens.forward);
            if depth < buffers.depth[y * w + x] {
                *value = 1.0 - shadow.lit([hit[0], hit[1] + 0.002, hit[2]]);
            }
        }
    });
    // Softened a little, so the shadow's edge is not a stair.
    box_blur(dark, w)
}
