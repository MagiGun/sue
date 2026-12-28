//! Reuse the skin behind a clipped iris for moving eyelids. VRM morphs
//! can move vertices but cannot re-evaluate Sue's clipping stencil.
use super::{
    Rig, Role, Studio,
    atlas::{Page, Tile, texture},
    bones,
    expressions::Clip,
    layers::{Sheet, Space},
    too_large,
};

const STEPS: usize = 64;

struct Ink<'a> {
    pixels: &'a [u8],
    area: [u32; 4],
}

impl Ink<'_> {
    // Follow the painted stroke, ignoring translucent shadow, highlights
    // and short accent marks. The owner's drawing decides the arc.
    fn stroke(&self, x: f32, until: f32) -> Option<f32> {
        let [l, t, r, b] = self.area;
        let x = (x as u32).clamp(l, r - 1);
        let (mut sum, mut weight) = (0., 0.);
        for row in t..b.min(until as u32) {
            let i = 4 * (((row - t) * (r - l) + x - l) as usize);
            let px = &self.pixels[i..i + 4];
            let darkness = 1. - (px[0] as f32 + 2. * px[1] as f32 + px[2] as f32) / 1020.;
            let w = (px[3] as f32 / 255. * darkness).powi(4);
            sum += (row as f32 + 0.5) * w;
            weight += w;
        }
        (weight > 0.08).then_some(sum / weight)
    }
}

pub(super) struct Lid<'a> {
    pub(super) clip: Clip,
    irises: Vec<usize>,
    eye: usize,
    lash: Option<usize>,
    closed: Option<usize>,
    face: &'a Tile,
    area: [f32; 4],
    columns: Vec<[f32; 5]>,
}

impl<'a> Lid<'a> {
    pub(super) fn plan(
        studio: &Studio,
        rig: &Rig,
        page: &'a Page,
        left: bool,
    ) -> Result<Option<Self>, String> {
        use Role::*;
        let (eye, iris, lash, closed, clip) = if left {
            (EyeL, IrisL, LashesL, BlinkL, Clip::RightEye)
        } else {
            (EyeR, IrisR, LashesR, BlinkR, Clip::LeftEye)
        };
        let index = |role| {
            page.tiles.iter().find(|t| {
                rig.part(studio.parts()[t.part].layer)
                    .is_some_and(|p| p.role == role)
            })
        };
        let Some(face) = index(Face) else {
            return Ok(None);
        };
        // Follow the binding the artist actually chose. A lower outline
        // can share the white's role, and highlights can follow the iris.
        let mut paired = page.tiles.iter().filter_map(|tile| {
            let i = tile.part;
            if rig.part(studio.parts()[i].layer)?.role != iris {
                return None;
            }
            let base = studio.mesh(i)?.clip_to?;
            (rig.part(studio.parts()[base].layer)?.role == eye).then_some((base, i))
        });
        let Some((eye, first)) = paired.next() else {
            return Ok(None);
        };
        let mut irises = vec![first];
        for (base, i) in paired {
            if base != eye {
                return Ok(None);
            }
            irises.push(i);
        }
        let iris = irises.last().copied().ok_or_else(too_large)?;
        let lash = index(lash).map(|t| t.part);
        let closed = index(closed).map(|t| t.part);
        if !(face.part < eye && eye < first)
            || lash.is_some_and(|n| n <= iris)
            || closed.is_some_and(|n| n <= iris)
            || studio.mesh(face.part).ok_or_else(too_large)?.opacity < 0.999
        {
            return Ok(None);
        }
        let [x, y, r, b] = studio.parts()[eye].bounds;
        let width = r - x;
        let height = b - y;
        let [l, t, right, bottom] = studio.parts()[face.part].bounds;
        let margin = 2 + (height / 24).min(width / 16);
        if width < 8
            || height < 8
            || x < l + margin
            || y < t + margin
            || r + margin > right
            || b + margin > bottom
        {
            return Ok(None);
        }
        let shape = texture(studio, eye)?;
        let skin = texture(studio, face.part)?;
        let lid_pixels = closed.map(|i| texture(studio, i)).transpose()?;
        let lid = closed.zip(lid_pixels.as_ref()).map(|(i, pixels)| Ink {
            pixels,
            area: studio.parts()[i].bounds,
        });
        let lash_pixels = lash.map(|i| texture(studio, i)).transpose()?;
        let lashes = lash.zip(lash_pixels.as_ref()).map(|(i, pixels)| Ink {
            pixels,
            area: studio.parts()[i].bounds,
        });
        let stride = width as usize;
        let h = height as usize;
        let mut columns = Vec::new();
        for i in 0..=STEPS {
            let pos = i as f32 / STEPS as f32;
            let cx = (x - margin) as f32 + (width + 2 * margin) as f32 * pos;
            let u = ((cx - x as f32) / width as f32).clamp(0., 1.);
            let col = ((stride as f32 * u) as usize).min(stride - 1);
            let visible = |v: &usize| shape[(v * stride + col) * 4 + 3] > 8;
            let line = y as f32 + height as f32 * (0.67 - 0.17 * (u * 2. - 1.).powi(2));
            let mid = lid
                .as_ref()
                .and_then(|p| p.stroke(cx, b as f32))
                .unwrap_or(line)
                .clamp(y as f32, b as f32);
            let seam = lashes
                .as_ref()
                .and_then(|p| p.stroke(cx, y as f32 + height as f32 * 0.63));
            let top = (0..h).find(visible).map_or(mid, |v| y as f32 + v as f32);
            let low = (0..h)
                .rfind(visible)
                .map_or(mid, |v| y as f32 + (v + 1) as f32);
            let sy = (mid as u32 - t) * (right - l) + (cx as u32 - l);
            if skin[4 * sy as usize + 3] < 252 {
                return Ok(None);
            }
            let target = seam.unwrap_or(top).clamp(top - 0.10 * height as f32, low);
            columns.push([cx, (top - 1.).min(mid), (low + 1.).max(mid), mid, target]);
        }
        for col in [3, 4] {
            let prev = columns.clone();
            for (i, c) in columns.iter_mut().enumerate() {
                let first = i.saturating_sub(2);
                let end = (i + 3).min(prev.len());
                c[col] =
                    prev[first..end].iter().map(|a| a[col]).sum::<f32>() / (end - first) as f32;
            }
        }
        Ok(Some(Self {
            clip,
            irises,
            eye,
            lash,
            closed,
            face,
            area: [l, t, right, bottom].map(|p| p as f32),
            columns,
        }))
    }

    pub(super) fn after(&self, i: usize) -> bool {
        self.irises.last() == Some(&i)
    }

    pub(super) fn target(&self, i: usize, v: &mut [[f32; 2]]) -> bool {
        if self.eye == i || self.irises.contains(&i) {
            return true;
        }
        if self.lash == Some(i) {
            for [x, y] in v {
                let (_, mid) = self.curve(*x);
                *y = mid + (*y - mid) * if self.closed.is_some() { -0.12 } else { 0.14 };
            }
            return true;
        }
        false
    }

    pub(super) fn rest(&self, i: usize, v: &mut [[f32; 2]]) {
        if self.closed == Some(i) {
            for [x, y] in v {
                let (top, _) = self.curve(*x);
                *y = top;
            }
        }
    }

    fn curve(&self, x: f32) -> (f32, f32) {
        let left = self.columns[0][0];
        let right = self.columns[STEPS][0];
        let n = ((x - left) / (right - left)).clamp(0., 1.) * STEPS as f32;
        let i = (n as usize).min(STEPS - 1);
        let a = self.columns[i];
        let b = self.columns[i + 1];
        let mix = |k: usize| a[k] + (b[k] - a[k]) * (n - i as f32);
        (mix(4), mix(3))
    }

    pub(super) fn add(&self, space: &Space, out: &mut Sheet, size: [u32; 2]) {
        let [l, t, r, b] = self.area;
        let first = out.vertices.len();
        let delta = out.shapes.entry(self.clip).or_default();
        delta.resize(first, [0.; 3]);
        let top = self.columns.iter().map(|p| p[1]).fold(b, f32::min) - 1.;
        let bottom = self.columns.iter().map(|p| p[2]).fold(t, f32::max) + 1.;
        for (n, &[x, hi, lo, mid, _]) in self.columns.iter().enumerate() {
            let i = out.vertices.len() as u32;
            for (y, to) in [(top, top), (hi, mid + 1.), (lo, mid - 1.), (bottom, bottom)] {
                let p = space.point([x, y], Role::EyeL);
                out.vertices.push(p);
                out.uvs
                    .push(self.face.uv([(x - l) / (r - l), (to - t) / (b - t)], size));
                out.weights.push([1., 0., 0., 0.]);
                out.joints.push([bones::HEAD as u8, 0, 0, 0]);
                delta.push([0., space.point([x, to], Role::EyeL)[1] - p[1], 0.]);
            }
            if n > 0 {
                for j in [i - 4, i - 2] {
                    out.triangles.push([j, j + 1, j + 4]);
                    out.triangles.push([j + 4, j + 1, j + 5]);
                }
            }
        }
    }
}
