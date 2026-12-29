//! Register both contours in the same pose. Common translation and
//! foreshortening need no mesh. Bind additional local corrections once
//! per source so that preview and every scheduled drawing use the same
//! correspondence.
mod filter;
mod fit;
mod grid;

use super::{Guide, Point, budget, render::Image};
use crate::warp::{self, Pin, PuppetBinding, PuppetMesh, PuppetSettings, Triangle};
use fit::Fit;

fn folded() -> String {
    tr!("between-raster-fold")
}

pub(super) fn check(guides: &[Guide]) -> Result<(), String> {
    for side in 0..2 {
        for t in [0., 0.25, 0.5, 0.75, 1.] {
            Fit::new(guides, side, t)?;
        }
    }
    Ok(())
}

// Both the fitted destination and the guide arcs are quadratic in t.
// Three samples suffice to identify an affine run.
pub(super) fn local(guides: &[Guide], side: usize) -> Result<bool, String> {
    if guides.len() < 3 {
        return Ok(false);
    }
    for t in [0., 0.5, 1.] {
        if Fit::new(guides, side, t)?.residual(guides, side, t) {
            return Ok(true);
        }
    }
    Ok(false)
}

fn charge(work: &mut u64, n: u64) -> Result<(), String> {
    *work = work.checked_sub(n).ok_or_else(budget)?;
    Ok(())
}

// A clipped half-open box of destination pixels.
fn bounds(points: impl IntoIterator<Item = Point>, [w, h]: [u32; 2]) -> [u32; 4] {
    let mut rect = [w, h, 0, 0];
    for [x, y] in points {
        rect[0] = rect[0].min(x.floor() as u32);
        rect[1] = rect[1].min(y.floor() as u32);
        rect[2] = rect[2].max((x.ceil() as u32).min(w));
        rect[3] = rect[3].max((y.ceil() as u32).min(h));
    }
    rect
}

fn area([x, y, r, b]: [u32; 4]) -> u64 {
    u64::from(r - x) * u64::from(b - y)
}

fn filtered(source: &Image, fit: Fit, [x, y]: Point, [nx, ny]: [u32; 2]) -> [u8; 4] {
    let [sw, sh] = source.size();
    let [l, top, _, _] = source.rect.map(|n| n as f32);
    let sample = |p| {
        let [u, v] = fit.back(p);
        if fit.translated() || nx > 1 || ny > 1 {
            warp::sample(&source.pixels, sw, sh, u - l, v - top)
        } else {
            filter::ink(&source.pixels, sw, sh, u - l, v - top)
        }
    };
    filter::average([nx, ny], |i, j| {
        sample([
            x + (i as f32 + 0.5) / nx as f32,
            y + (j as f32 + 0.5) / ny as f32,
        ])
    })
}

fn planar(source: Image, fit: Fit, canvas: [u32; 2], work: &mut u64) -> Result<Image, String> {
    let [l, top, r, b] = source.rect.map(|n| n as f32);
    if let Some([dx, dy]) = fit.shift() {
        // A whole-pixel translation needs no filter, even at the crop.
        let [x, y, right, bottom] = source.rect.map(|n| n as i32);
        let clip = |n: i32, axis: usize| n.clamp(0, canvas[axis] as i32) as u32;
        let rect = [
            clip(x + dx, 0),
            clip(y + dy, 1),
            clip(right + dx, 0),
            clip(bottom + dy, 1),
        ];
        charge(work, area(rect))?;
        if area(rect) == 0 {
            return Ok(Image::default());
        }
        if area(rect) == area(source.rect) {
            return Ok(Image {
                rect,
                pixels: source.pixels,
            });
        }
        let mut out = Image::blank(rect)?;
        let left = (rect[0] as i32 - x - dx) as u32;
        let first = (rect[1] as i32 - y - dy) as u32;
        let stride = (out.size()[0] * 4) as usize;
        for (j, row) in out.pixels.chunks_exact_mut(stride).enumerate() {
            let at = (((first + j as u32) * source.size()[0] + left) * 4) as usize;
            row.copy_from_slice(&source.pixels[at..at + stride]);
        }
        return Ok(out);
    }

    // The bilinear footprint can extend half a source pixel beyond its
    // edge, including when that edge was on the boundary of the picture.
    let corners = [
        [l - 0.5, top - 0.5],
        [r + 0.5, top - 0.5],
        [r + 0.5, b + 0.5],
        [l - 0.5, b + 0.5],
    ];
    let rect = bounds(corners.map(|p| fit.forward(p)), canvas);
    let taps = fit.samples();
    charge(work, area(rect) * u64::from(taps[0] * taps[1]))?;
    if area(rect) == 0 {
        return Ok(Image::default());
    }
    let mut out = Image::blank(rect)?;
    let [x0, y0, _, _] = rect;
    let width = out.size()[0] as usize;
    for (j, row) in out
        .pixels
        .as_chunks_mut::<4>()
        .0
        .chunks_exact_mut(width)
        .enumerate()
    {
        let y = y0 as f32 + j as f32;
        for (i, pixel) in row.iter_mut().enumerate() {
            *pixel = filtered(&source, fit, [x0 as f32 + i as f32, y], taps);
        }
    }
    Ok(out)
}

fn area2([a, b, c]: Triangle) -> f32 {
    (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
}

enum Binding {
    Islands(PuppetBinding),
    Connected(grid::Grid),
}

pub(super) struct Warp {
    side: usize,
    mesh: Option<Binding>,
}

impl Warp {
    pub fn plain(side: usize) -> Self {
        Self { side, mesh: None }
    }

    pub fn bind(
        guides: &[Guide],
        side: usize,
        [x, y]: [u32; 2],
        mut source: Image,
        left: &mut usize,
    ) -> Result<Self, String> {
        let [w, h] = source.size();
        let pins: Vec<_> = guides
            .iter()
            .map(|g| {
                let p = [g.from, g.to][side];
                Pin::at([p[0] - x as f32 + 1., p[1] - y as f32 + 1.])
            })
            .collect();
        // One pixel of expansion keeps the full premultiplied sample
        // footprint around every tuft and translucent edge.
        let step = w.max(h).div_ceil(48).max(4);
        let mut mesh = PuppetMesh::build(&source.pixels, w, h, step, 1.);
        if mesh.triangles().len() > 8192 || pins.iter().any(|p| mesh.part_at(p.from).is_none()) {
            // A guide in a gap still controls space. Fit a continuous
            // mesh for this part only. The actual sample keeps its
            // original alpha, including every slit and isolated island.
            source.pixels.fill(255);
            mesh = PuppetMesh::build(&source.pixels, w, h, step.saturating_mul(2), 0.);
        }
        let faces = mesh.triangles().len();
        if faces == 0 || pins.iter().any(|p| mesh.part_at(p.from).is_none()) {
            return Err(folded());
        }
        // Keep neighboring islands independent. On one continuous
        // shape all of the guides can act together without a handoff
        // at the fourth nearest pin.
        if pins.len() >= 4
            && let Some(component) = mesh.part_at(pins[0].from)
            && pins[1..]
                .iter()
                .all(|p| mesh.part_at(p.from) == Some(component))
        {
            return Ok(Self {
                side,
                mesh: Some(Binding::Connected(grid::Grid::bind(
                    guides,
                    side,
                    [x, y],
                    [w, h],
                    left,
                )?)),
            });
        }
        *left = left
            .checked_sub(faces + 4 * pins.len())
            .ok_or_else(budget)?;
        Ok(Self {
            side,
            mesh: Some(Binding::Islands(mesh.bind(&pins))),
        })
    }

    pub fn project(
        &self,
        source: Image,
        guides: &[Guide],
        t: f32,
        canvas: [u32; 2],
        work: &mut u64,
    ) -> Result<Image, String> {
        let fit = Fit::new(guides, self.side, t)?;
        let Some(mesh) = &self.mesh else {
            return planar(source, fit, canvas, work);
        };
        let mut faces = match mesh {
            Binding::Connected(grid) => grid.project(t),
            Binding::Islands(mesh) => {
                let [x, y, _, _] = source.rect.map(|n| n as f32);
                let relative = |p: Point| [p[0] - x + 1., p[1] - y + 1.];
                let pins: Vec<_> = guides
                    .iter()
                    .map(|g| {
                        let start = relative([g.from, g.to][self.side]);
                        Pin::at(start).dragged(relative(fit.back(g.point(t))))
                    })
                    .collect();
                let mut faces = mesh.bent(&pins, &PuppetSettings::default());
                for (from, to) in &mut faces {
                    // Binding includes the one-pixel border. The actual image
                    // is a tight crop and the sampler handles its transparent exterior.
                    *from = from.map(|[u, v]| [u - 1., v - 1.]);
                    *to = to.map(|[u, v]| fit.forward([x + (u - 1.), y + (v - 1.)]));
                }
                faces
            }
        };
        for (from, to) in &faces {
            let a = area2(*from);
            let b = area2(*to);
            if !b.is_finite() || (a.abs() >= 1e-6 && (b.abs() < 1e-6 || a * b <= 0.)) {
                return Err(folded());
            }
            charge(work, area(bounds(*to, canvas)))?;
        }
        let rect = bounds(faces.iter().flat_map(|pair| pair.1), canvas);
        if area(rect) == 0 {
            return Ok(Image::default());
        }
        charge(work, area(rect))?;
        let mut out = Image::blank(rect)?;
        for (_, to) in &mut faces {
            *to = to.map(|[u, v]| [u - rect[0] as f32, v - rect[1] as f32]);
        }
        filter::bent(&mut out, &source, &faces, work)?;
        Ok(out)
    }
}
