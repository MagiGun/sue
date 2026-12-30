//! Sweep the expanded alpha mask into strips. A strip can follow a sloping
//! limb, but ends wherever ink forks, joins, or curves out of tolerance.
//! Every strip shares its horizontal edge vertices with all its neighbors.

use super::{Pin, PuppetSettings, Triangle};
use crate::depth::Depth;
use std::collections::{BTreeMap, BinaryHeap};

type Point = [f32; 2];
type Face = [usize; 3];

/// The silhouette in layer pixels. Only the selected ink is supplied when
/// the layer is partially selected.
#[derive(Clone, Debug, PartialEq)]
pub struct PuppetMesh {
    /// Approximate length of an interior edge.
    pub spacing: u32,
    vertices: Vec<Point>,
    faces: Vec<Face>,
    part: Vec<usize>,
    parts: usize,
}

#[derive(Clone, Copy)]
struct Span {
    left: u32,
    right: u32,
    // Stop at the middle of a gap. Even a narrow slit between fingers
    // must survive a coarse mesh when Expansion is zero.
    min: u32,
    max: u32,
}

struct Strip {
    y: u32,
    end: u32,
    top: [u32; 2],
    bottom: [u32; 2],
}

/// Fit supporting lines outside the ink. Split a curve before it touches
/// another outline. Test both ends of every pixel, including faint edges.
fn fit(rows: &[Span], y: u32, spacing: u32, out: &mut Vec<Strip>) {
    let n = rows.len() as u32;
    let a = rows[0];
    let b = rows[rows.len() - 1];
    let edge = |start: u32, end: u32, i: u32| {
        let f = i as f32 / n as f32;
        start as f32 + (end as f32 - start as f32) * f
    };
    let mut pad = [0_f32; 2];
    let mut room = [spacing as f32 * 0.25; 2];
    for (i, r) in rows.iter().enumerate() {
        for t in [i as u32, i as u32 + 1] {
            let l = edge(a.left, b.left, t);
            let h = edge(a.right, b.right, t);
            pad[0] = pad[0].max(l - r.left as f32);
            pad[1] = pad[1].max(r.right as f32 - h);
            room[0] = room[0].min(l - r.min as f32);
            room[1] = room[1].min(r.max as f32 - h);
        }
    }
    if n > 1
        && (pad[0].ceil() > room[0]
            || pad[1].ceil() > room[1]
            || a.left.abs_diff(b.left).max(a.right.abs_diff(b.right)) > spacing)
    {
        let (first, last) = rows.split_at(rows.len() / 2);
        fit(first, y, spacing, out);
        fit(last, y + n / 2, spacing, out);
        return;
    }
    let ends = |r: Span| {
        [
            r.left - pad[0].ceil() as u32,
            r.right + pad[1].ceil() as u32,
        ]
    };
    out.push(Strip {
        y,
        end: y + n,
        top: ends(a),
        bottom: ends(b),
    });
}

/// The most recent ink in each column provides a sliding vertical
/// maximum. Merge overlapping horizontal expansions into runs. A noisy
/// image can have millions of isolated specks. Retry at a coarser sampling
/// pitch in that case, conservatively keeping every speck.
fn strips<S: Depth>(
    source: &[S],
    [w, h]: [u32; 2],
    step: u32,
    reach: u32,
    pitch: u32,
) -> Option<Vec<Strip>> {
    let mut out = Vec::new();
    let mut last = vec![0; w as usize];
    let mut read = 0;
    let mut active: Vec<Vec<Span>> = Vec::new();
    let mut runs: Vec<Span> = Vec::new();
    let height = (step * 7 / 8).max(2);
    let mut y = 0;
    while y < h {
        let end = (y + pitch).min(h);
        let top = y.saturating_sub(reach);
        let bottom = end.saturating_add(reach).min(h);
        while read < bottom {
            let at = read as usize * w as usize * 4;
            for (col, pixel) in last.iter_mut().zip(source[at..].as_chunks::<4>().0) {
                if pixel[3] != S::ZERO {
                    *col = read + 1;
                }
            }
            read += 1;
        }
        runs.clear();
        for (i, &seen) in last.iter().enumerate() {
            if seen <= top {
                continue;
            }
            let x = i as u32;
            let left = x.saturating_sub(reach) / pitch * pitch;
            let right = ((x + 1).saturating_add(reach).min(w).div_ceil(pitch) * pitch).min(w);
            let mut min = 0;
            if let Some(prev) = runs.last_mut() {
                if prev.right >= left {
                    prev.right = right;
                    continue;
                }
                let gap = left - prev.right;
                // Keep at least one pixel between distinct outlines.
                prev.max = prev.right + (gap - 1) / 2;
                min = left - (gap - 1) / 2;
            }
            runs.push(Span {
                left,
                right,
                min,
                max: w,
            });
        }
        let mut previous = active.drain(..).peekable();
        let mut next = Vec::with_capacity(runs.len());
        let finish = |run: Vec<Span>, out: &mut Vec<Strip>| {
            fit(&run, y - run.len() as u32, step, out);
        };
        for &r in &runs {
            while previous
                .peek()
                .is_some_and(|p| p[p.len() - 1].right <= r.left)
            {
                finish(previous.next().unwrap(), &mut out);
            }
            let mut run = if previous.peek().is_some_and(|p| {
                let old = p[p.len() - 1];
                old.left < r.right
                    && old.left >= r.min
                    && old.right <= r.max
                    && r.left >= old.min
                    && r.right <= old.max
                    && p.len() as u32 + (end - y) <= height
            }) {
                previous.next().unwrap()
            } else {
                Vec::new()
            };
            run.extend(std::iter::repeat_n(r, (end - y) as usize));
            next.push(run);
        }
        for run in previous {
            finish(run, &mut out);
        }
        active = next;
        if out.len() + active.len() > 32768 {
            return None;
        }
        y = end;
    }
    for run in active {
        fit(&run, h - run.len() as u32, step, &mut out);
    }
    // A horizontally striped image can have relatively few runs but
    // many more vertices than a fully opaque image of the same size.
    let cost = out
        .iter()
        .map(|b| {
            let width = (b.top[1] - b.top[0]).max(b.bottom[1] - b.bottom[0]);
            1 + u64::from(width / step)
        })
        .sum::<u64>();
    (cost <= 65536).then_some(out)
}

#[derive(Default)]
struct Seam {
    spans: Vec<[u32; 2]>,
    xs: Vec<u32>,
    index: usize,
}

impl Seam {
    fn range(&self, [l, r]: [u32; 2]) -> (usize, usize) {
        (
            self.index + self.xs.partition_point(|&x| x < l),
            self.index + self.xs.partition_point(|&x| x < r),
        )
    }
}

impl PuppetMesh {
    /// Tessellate the nonzero alpha of an RGBA8 image. Expansion is
    /// measured in pixels before meshing, independent of vertex spacing.
    #[must_use]
    pub fn build<S: Depth>(
        source: &[S],
        width: u32,
        height: u32,
        spacing: u32,
        expansion: f32,
    ) -> Self {
        let mut spacing = spacing.clamp(2, 1 << 20);
        let mut mesh = Self {
            spacing,
            vertices: Vec::new(),
            faces: Vec::new(),
            part: Vec::new(),
            parts: 0,
        };
        if width == 0
            || height == 0
            || width
                .checked_mul(height)
                .and_then(|n| n.checked_mul(4))
                .map(|n| n as usize)
                != Some(source.len())
        {
            return mesh;
        }
        let reach = (expansion.ceil() as u32).min(width.max(height));
        let mut pitch = 1;
        let bands = loop {
            if let Some(bands) = strips(source, [width, height], spacing, reach, pitch) {
                break bands;
            }
            pitch *= 2;
            spacing = spacing.max(pitch);
        };
        mesh.spacing = spacing;
        let mut seams: BTreeMap<u32, Seam> = BTreeMap::new();
        for b in &bands {
            for (y, [left, right]) in [(b.y, b.top), (b.end, b.bottom)] {
                seams.entry(y).or_default().spans.push([left, right]);
            }
        }
        // Stagger interior points. A narrow band needs no interior
        // points at all. At a fork include the tips of both branches.
        let band_height = (spacing * 7 / 8).max(2);
        for (&y, s) in &mut seams {
            s.index = mesh.vertices.len();
            let half = spacing / 2;
            let shift = if (y / band_height).is_multiple_of(2) {
                0
            } else {
                half
            };
            for &[l, r] in &s.spans {
                s.xs.extend([l, r]);
                let mut x = (l / spacing) * spacing + shift;
                while x < r {
                    if x >= l + half / 2 && x + half / 2 < r {
                        s.xs.push(x);
                    }
                    x += spacing;
                }
            }
            s.xs.sort_unstable();
            s.xs.dedup();
            mesh.vertices
                .extend(s.xs.iter().map(|&x| [x as f32, y as f32]));
        }
        // Zip the two chains, always taking the shorter diagonal.
        for b in bands {
            let (mut a, ae) = seams[&b.y].range(b.top);
            let (mut c, ce) = seams[&b.end].range(b.bottom);
            let x = |i: usize| mesh.vertices[i][0];
            while a < ae || c < ce {
                if c == ce || (a < ae && (x(a + 1) - x(c)).abs() <= (x(c + 1) - x(a)).abs()) {
                    mesh.faces.push([a, a + 1, c]);
                    a += 1;
                } else {
                    mesh.faces.push([a, c + 1, c]);
                    c += 1;
                }
            }
        }
        mesh.label_parts();
        mesh
    }

    fn label_parts(&mut self) {
        let mut graph = vec![Vec::new(); self.vertices.len()];
        for &[a, b, c] in &self.faces {
            for (u, v) in [(a, b), (b, c), (c, a)] {
                graph[u].push(v);
            }
        }
        self.part = vec![usize::MAX; graph.len()];
        for v in 0..graph.len() {
            if self.part[v] != usize::MAX {
                continue;
            }
            let mut stack = vec![v];
            while let Some(i) = stack.pop() {
                if self.part[i] == usize::MAX {
                    self.part[i] = self.parts;
                    stack.extend(graph[i].iter().copied());
                }
            }
            self.parts += 1;
        }
    }

    /// Number of connected pieces of ink after expansion.
    #[must_use]
    pub fn parts(&self) -> usize {
        self.parts
    }

    /// Triangles before any pins move.
    #[must_use]
    pub fn triangles(&self) -> Vec<Triangle> {
        self.faces
            .iter()
            .map(|f| f.map(|i| self.vertices[i]))
            .collect()
    }

    /// Only accept pins on the mesh, including its expanded border.
    #[must_use]
    pub fn part_at(&self, p: Point) -> Option<usize> {
        self.faces
            .iter()
            .find(|f| inside(p, f.map(|i| self.vertices[i])).is_some())
            .map(|f| self.part[f[0]])
    }

    /// Project every triangle using the pins on its own part.
    #[must_use]
    pub fn bent(&self, pins: &[Pin], settings: &PuppetSettings) -> Vec<(Triangle, Triangle)> {
        self.bind(pins).bent(pins, settings)
    }
}

fn cross([ax, ay]: Point, [bx, by]: Point, [cx, cy]: Point) -> f32 {
    (bx - ax) * (cy - ay) - (by - ay) * (cx - ax)
}

fn inside(p: Point, [a, b, c]: Triangle) -> Option<[f32; 3]> {
    let area = cross(a, b, c);
    if area.abs() < 1e-6 {
        return None;
    }
    let w = [
        cross(b, c, p) / area,
        cross(c, a, p) / area,
        cross(a, b, p) / area,
    ];
    w.iter().all(|&s| s >= -1e-5).then_some(w)
}

/// A new pin belongs to the material under the cursor, including after
/// earlier pins have moved it. Check the last face drawn first.
#[must_use]
pub fn pin_on_mesh(point: Point, faces: &[(Triangle, Triangle)]) -> Option<Pin> {
    faces.iter().rev().find_map(|(from, to)| {
        let w = inside(point, *to)?;
        let at = std::array::from_fn(|k| {
            point[k] + (0..3).map(|i| w[i] * (from[i][k] - to[i][k])).sum::<f32>()
        });
        Some(Pin::at(at).dragged(point))
    })
}

/// A drag changes targets only. Cache the topology, shortest paths and
/// normalized weights until a pin is added or removed.
#[derive(Clone, Debug)]
pub struct PuppetBinding {
    vertices: Vec<Point>,
    faces: Vec<Face>,
    weights: Vec<Vec<(usize, f32)>>,
}

fn distance(a: Point, b: Point) -> f32 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

impl PuppetMesh {
    /// Insert each pin as a vertex, then find the nearest pins travelling
    /// along the surface. Pins across a hole have to go around the hole.
    #[must_use]
    pub fn bind(&self, pins: &[Pin]) -> PuppetBinding {
        let mut vertices = self.vertices.clone();
        let mut faces = self.faces.clone();
        let mut queue = BinaryHeap::new();
        for (i, pin) in pins.iter().enumerate() {
            let p = pin.from;
            if let Some(v) = vertices.iter().position(|&v| distance(p, v) < 1e-4) {
                queue.push(std::cmp::Reverse((0_u32, i, v)));
                continue;
            }
            // On an existing edge split both incident faces. Otherwise a
            // moving pin would leave a crack on the unsplit side.
            let start = vertices.len();
            let mut triangles = Vec::new();
            faces.retain(|&f| {
                let t = f.map(|v| vertices[v]);
                let Some(w) = inside(p, t) else {
                    return true;
                };
                for (j, weight) in w.into_iter().enumerate() {
                    if weight > 1e-5 {
                        triangles.push([f[(j + 1) % 3], f[(j + 2) % 3], start]);
                    }
                }
                false
            });
            if !triangles.is_empty() {
                vertices.push(p);
                faces.extend(triangles);
                queue.push(std::cmp::Reverse((0, i, start)));
            }
        }
        let mut weights = vec![Vec::new(); vertices.len()];
        if !queue.is_empty() {
            let mut graph = vec![Vec::new(); vertices.len()];
            for &[a, b, c] in &faces {
                for (u, v) in [(a, b), (b, c), (c, a)] {
                    let d = distance(vertices[u], vertices[v]);
                    graph[u].push((v, d));
                    graph[v].push((u, d));
                }
            }
            // Nonnegative float bits have the same ordering as distances.
            // At most four nearest controls are needed for a local bend.
            while let Some(std::cmp::Reverse((bits, i, v))) = queue.pop() {
                if weights[v].len() == 4 || weights[v].iter().any(|&(id, _)| id == i) {
                    continue;
                }
                let d = f32::from_bits(bits);
                weights[v].push((i, d));
                for &(u, length) in &graph[v] {
                    if weights[u].len() < 4 && !weights[u].iter().any(|&(id, _)| id == i) {
                        queue.push(std::cmp::Reverse(((d + length).to_bits(), i, u)));
                    }
                }
            }
            for nearby in &mut weights {
                let Some(&(closest, first)) = nearby.first() else {
                    continue;
                };
                let mut sum = 0.;
                for (id, d) in nearby.iter_mut() {
                    // Fade an influence to exactly zero beyond another
                    // control. The falloff also avoids a jump at pin sites.
                    let span = distance(pins[*id].from, pins[closest].from).max(0.001);
                    let f = ((*d - first) / span).clamp(0., 1.);
                    *d = (1. - f * f * (3. - 2. * f)) / d.max(0.001).powi(2);
                    sum += *d;
                }
                nearby.retain(|&(_, w)| w > 0.);
                for (_, w) in nearby {
                    *w /= sum;
                }
            }
        }
        PuppetBinding {
            vertices,
            faces,
            weights,
        }
    }
}

impl PuppetBinding {
    /// Project a new pose of the controls used to build this binding.
    #[must_use]
    pub fn bent(&self, pins: &[Pin], settings: &PuppetSettings) -> Vec<(Triangle, Triangle)> {
        let moved: Vec<_> = self
            .vertices
            .iter()
            .zip(&self.weights)
            .map(|(&v, weights)| {
                if weights
                    .iter()
                    .all(|&(i, _)| pins.get(i).is_none_or(|p| p.from == p.to && p.angle == 0.))
                {
                    return v;
                }
                let mut offset = [0.; 2];
                let mut center = [0.; 2];
                let mut cos = 0.;
                let mut sin = 0.;
                let mut angle = 0.;
                for &(i, w) in weights {
                    let Some(p) = pins.get(i) else {
                        continue;
                    };
                    for k in 0..2 {
                        offset[k] += w * (p.to[k] - p.from[k]);
                        center[k] += w * (p.from[k] - v[k]);
                    }
                    angle += p.angle * w;
                }
                if settings.correct_pin_rotation && angle == 0. && weights.len() > 1 {
                    // Fit one rigid rotation about the weighted centroid.
                    // Attenuate it at the edge of its support so a distant
                    // control cannot swing the whole torso around a fixed pin.
                    for &(i, w) in weights {
                        let Some(p) = pins.get(i) else {
                            continue;
                        };
                        let x = p.from[0] - v[0] - center[0];
                        let y = p.from[1] - v[1] - center[1];
                        let u = p.to[0] - v[0] - center[0] - offset[0];
                        let z = p.to[1] - v[1] - center[1] - offset[1];
                        cos += w * (x * u + y * z);
                        sin += w * (x * z - y * u);
                    }
                    angle = sin.atan2(cos) * (2. * (1. - weights[0].1)).min(1.);
                }
                let (s, c) = angle.sin_cos();
                let [x, y] = center;
                [
                    v[0] + offset[0] + x * (1. - c) + y * s,
                    v[1] + offset[1] + y * (1. - c) - x * s,
                ]
            })
            .collect();
        self.faces
            .iter()
            .map(|f| (f.map(|i| self.vertices[i]), f.map(|i| moved[i])))
            .collect()
    }
}
