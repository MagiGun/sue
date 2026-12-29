//! Partition each source exactly once. Warp both isolated drawings to
//! the corrected pose and keep a single contour at each depth.
use super::{Plan, Region, budget, motion, sources};
use crate::select::{Op, Selection};
use sue_core::Arena;

const HIDDEN: u8 = u8::MAX;

fn cleared(count: usize) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    bytes.try_reserve_exact(count).map_err(|_| budget())?;
    bytes.resize(count, 0);
    Ok(bytes)
}

/// A native crop, in picture coordinates.
#[derive(Default)]
pub(super) struct Image {
    pub rect: [u32; 4],
    pub pixels: Vec<u8>,
}

impl Image {
    pub fn blank(rect: [u32; 4]) -> Result<Self, String> {
        let [x, y, r, b] = rect;
        let pixels = cleared(((r - x) * (b - y) * 4) as usize)?;
        Ok(Self { rect, pixels })
    }

    pub fn size(&self) -> [u32; 2] {
        let [x, y, r, b] = self.rect;
        [r - x, b - y]
    }

    fn pixel(&self, x: u32, y: u32) -> [u8; 4] {
        let [l, top, r, b] = self.rect;
        if x < l || x >= r || y < top || y >= b {
            return [0; 4];
        }
        self.pixels.as_chunks::<4>().0[((y - top) * (r - l) + x - l) as usize]
    }
}

fn assign(plan: &Plan, side: usize, owners: &mut [u8]) -> Result<(), String> {
    let [w, h] = plan.size;
    for (i, part) in plan.regions.iter().enumerate() {
        let polygon = [&part.first_mask, &part.last_mask][side];
        let label = (i + 1) as u8;
        if polygon.is_empty() {
            owners.fill(label);
            continue;
        }
        // An eyelid can be a few pixels wide on a very large sheet.
        // Limit scan conversion and its temporary buffers to the lasso.
        let [mut left, mut top, mut right, mut bottom] = [w, h, 0, 0];
        for &[x, y] in polygon {
            left = left.min(x.floor() as u32);
            top = top.min(y.floor() as u32);
            right = right.max(x.ceil() as u32);
            bottom = bottom.max(y.ceil() as u32);
        }
        if right <= left || bottom <= top {
            return Err(tr!("between-raster-polygon"));
        }
        let local: Vec<_> = polygon
            .iter()
            .map(|&[x, y]| [x - left as f32, y - top as f32])
            .collect();
        let width = right - left;
        let mut mask = Selection::new(width, bottom - top);
        mask.polygon(&local, Op::Replace);
        let mut selected = false;
        for (j, row) in mask.mask().chunks_exact(width as usize).enumerate() {
            let start = ((top + j as u32) * w + left) as usize;
            for (owner, &value) in owners[start..].iter_mut().zip(row) {
                if value != 0 {
                    *owner = label;
                    selected = true;
                }
            }
        }
        if !selected {
            return Err(tr!("between-raster-polygon"));
        }
    }
    Ok(())
}

// Own only the partition. Pixel slices never outlive a single draw.
struct View {
    size: [u32; 2],
    // Zero is a held pixel, 1..=MAX_REGIONS are unique owners. Hidden
    // source pixels can never move into a visible part of the drawing.
    owners: Vec<u8>,
    rects: Vec<[u32; 4]>,
}

impl View {
    fn new(plan: &Plan, arena: &Arena, side: usize) -> Result<Self, String> {
        let pixels = plan.keys.pixels(arena, side)?;
        let masks = plan.keys.masks(arena);
        if plan.regions.len() == 1
            && plan.regions[0].first_mask.is_empty()
            && !masks.iter().any(|m| m.active())
        {
            return Ok(Self {
                size: plan.size,
                owners: Vec::new(),
                rects: vec![plan.keys.bounds[side]],
            });
        }
        let [w, h] = plan.size;
        let mut owners = cleared((w * h) as usize)?;
        assign(plan, side, &mut owners)?;
        let mut rects = vec![[w, h, 0, 0]; plan.regions.len()];
        for (i, (owner, pixel)) in owners.iter_mut().zip(pixels.as_chunks::<4>().0).enumerate() {
            if masks.iter().any(|mask| mask.at(i) == 0) {
                *owner = HIDDEN;
            }
            if *owner == 0 || *owner == HIDDEN || pixel[3] == 0 {
                continue;
            }
            let rect = &mut rects[usize::from(*owner) - 1];
            let x = i as u32 % w;
            let y = i as u32 / w;
            *rect = [
                rect[0].min(x),
                rect[1].min(y),
                rect[2].max(x + 1),
                rect[3].max(y + 1),
            ];
        }
        Ok(Self {
            size: plan.size,
            owners,
            rects,
        })
    }

    fn empty(&self, index: usize) -> bool {
        self.rects[index][2] == 0
    }

    fn cut(&self, index: usize, pixels: &[u8]) -> Result<Image, String> {
        let mut out = Image::blank(self.rects[index])?;
        self.copy_ink(index, &mut out, 0, pixels);
        Ok(out)
    }

    fn copy_ink(&self, index: usize, out: &mut Image, border: usize, pixels: &[u8]) {
        let [x, y, right, bottom] = self.rects[index];
        let width = (right - x) as usize;
        let stride = out.size()[0] as usize;
        let layer = pixels.as_chunks::<4>().0;
        for (j, row) in out
            .pixels
            .as_chunks_mut::<4>()
            .0
            .chunks_exact_mut(stride)
            .skip(border)
            .take((bottom - y) as usize)
            .enumerate()
        {
            let row = &mut row[border..border + width];
            let start = (((y + j as u32) * self.size[0]) + x) as usize;
            let src = &layer[start..start + width];
            if self.owners.is_empty() {
                row.copy_from_slice(src);
            } else {
                for (i, pixel) in row.iter_mut().enumerate() {
                    if usize::from(self.owners[start + i]) == index + 1 {
                        *pixel = src[i];
                    }
                }
            }
        }
    }

    fn bind(
        &mut self,
        index: usize,
        part: &Region,
        side: usize,
        pixels: &[u8],
        left: &mut usize,
    ) -> Result<motion::Warp, String> {
        if self.empty(index) || !motion::local(&part.guides, side)? {
            return Ok(motion::Warp::plain(side));
        }
        // Include guides in transparent gaps as spatial constraints.
        let rect = &mut self.rects[index];
        for guide in &part.guides {
            let p = [guide.from, guide.to][side];
            for axis in 0..2 {
                rect[axis] = rect[axis].min(p[axis].floor() as u32);
                rect[axis + 2] = rect[axis + 2].max(p[axis].ceil() as u32);
            }
        }
        // Give the silhouette a transparent border even where the cut
        // meets the original canvas. A bent edge can expose its entire
        // bilinear footprint when it moves back inside the picture.
        let [x, y, r, b] = *rect;
        let mut padded = Image::blank([0, 0, r - x + 2, b - y + 2])?;
        self.copy_ink(index, &mut padded, 1, pixels);
        motion::Warp::bind(&part.guides, side, [x, y], padded, left)
    }
}

// A lasso can split a solid stroke. Where two adjacent parts make the
// same translation, filter the union once. Drawing two half-covered cut
// edges over one another would leave a translucent seam.
fn join_translations(views: &mut [View; 2], regions: &[Region]) {
    let translation = |part: &Region| {
        let mut motions = part.guides.iter().map(|g| {
            [
                g.to[0] - g.from[0],
                g.to[1] - g.from[1],
                g.offset[0],
                g.offset[1],
            ]
        });
        let first = motions.next()?;
        motions.all(|m| m == first).then_some(first)
    };
    let mut remap = [0; super::MAX_REGIONS];
    let mut changed = false;
    for i in 1..regions.len() {
        let back = remap[i - 1];
        remap[i] = i;
        let Some(motion) = translation(&regions[i]) else {
            continue;
        };
        if regions[i].switch_at != regions[back].switch_at
            || translation(&regions[back]) != Some(motion)
            || !views.iter().any(|v| {
                let a = v.rects[i];
                let b = v.rects[back];
                !v.empty(i)
                    && !v.empty(back)
                    && (0..2).all(|k| a[k] <= b[k + 2] && b[k] <= a[k + 2])
            })
        {
            continue;
        }
        changed = true;
        remap[i] = back;
        for v in &mut *views {
            if v.empty(i) {
                continue;
            }
            let [x, y, r, b] = std::mem::take(&mut v.rects[i]);
            let [l, t, right, bottom] = v.rects[back];
            v.rects[back] = [x.min(l), y.min(t), r.max(right), b.max(bottom)];
        }
    }
    if changed {
        for v in views {
            for owner in &mut v.owners {
                if *owner != 0 && *owner != HIDDEN {
                    *owner = (remap[usize::from(*owner) - 1] + 1) as u8;
                }
            }
        }
    }
}

// An occluding contour owns the alpha. Mix only corresponding shades,
// never a second outline or a contrasting mark behind the first one.
fn shade(mut own: [u8; 4], other: [u8; 4], weight: f32) -> [u8; 4] {
    if own == other || other[3] == 0 || own[3] == 0 {
        return own;
    }
    let contrast = own
        .iter()
        .zip(other)
        .map(|(a, b)| a.abs_diff(b))
        .max()
        .unwrap_or(0);
    if contrast >= 32 {
        return own;
    }
    // Avoid speckle when an edge crosses the similarity threshold.
    let t = (f32::from(32 - contrast) / 24.).min(1.);
    let weight = weight * t * t * (3. - 2. * t);
    let a = f32::from(own[3]) * (1. - weight);
    let b = f32::from(other[3]) * weight;
    for i in 0..3 {
        own[i] = ((a * f32::from(own[i]) + b * f32::from(other[i])) / (a + b)).round() as u8;
    }
    own
}

pub(super) struct Review {
    pub(super) plan: Plan,
    views: [View; 2],
    warps: Vec<[motion::Warp; 2]>,
}

impl Review {
    pub fn new(plan: &Plan, arena: &Arena) -> Result<Self, String> {
        let mut views = [View::new(plan, arena, 0)?, View::new(plan, arena, 1)?];
        let mut guided = false;
        for (i, part) in plan.regions.iter().enumerate() {
            if !part.guides.is_empty() {
                // Explicit masks may account for the entire drawing,
                // leaving nothing for a suggested whole-cel pair.
                if views.iter().any(|v| !v.empty(i)) {
                    guided = true;
                } else if !part.first_mask.is_empty() {
                    return Err(tr!("between-raster-region-empty"));
                }
            }
        }
        if !guided {
            return Err(tr!("between-raster-region-empty"));
        }
        join_translations(&mut views, &plan.regions);
        let mut warps = Vec::with_capacity(plan.regions.len());
        let mut left = 24576;
        let pixels = [plan.keys.pixels(arena, 0)?, plan.keys.pixels(arena, 1)?];
        for (i, part) in plan.regions.iter().enumerate() {
            warps.push([
                views[0].bind(i, part, 0, pixels[0], &mut left)?,
                views[1].bind(i, part, 1, pixels[1], &mut left)?,
            ]);
        }
        Ok(Self {
            plan: plan.clone(),
            views,
            warps,
        })
    }

    pub fn frame(&self, arena: &Arena, t: f32) -> Result<Vec<u8>, String> {
        let pixels = [
            self.plan.keys.pixels(arena, 0)?,
            self.plan.keys.pixels(arena, 1)?,
        ];
        let [w, h] = self.plan.size;
        let first = &self.views[0];
        let mut out = cleared(pixels[0].len())?;
        let dst = out.as_chunks_mut::<4>().0;
        // Preserve the base layer's hidden RGB wherever no new ink
        // lands. Neither transparent nor fully masked pixels contribute
        // color to a translated edge.
        for (i, &pixel) in pixels[0].as_chunks::<4>().0.iter().enumerate() {
            if pixel[3] == 0
                || first
                    .owners
                    .get(i)
                    .is_some_and(|&owner| owner == 0 || owner == HIDDEN)
            {
                dst[i] = pixel;
            }
        }
        // Bound the sum of projected triangle boxes as well as the
        // allocations. A stretched sliver can cover a very large box.
        let mut work = 16 * u64::from(w) * u64::from(h) + 1_048_576;
        for (i, part) in self.plan.regions.iter().enumerate() {
            let active = usize::from(t >= part.switch_at);
            if self.views[active].empty(i) {
                continue;
            }
            let mut project = |side: usize| {
                let view = &self.views[side];
                if view.empty(i) {
                    return Ok(Image::default());
                }
                self.warps[i][side].project(
                    view.cut(i, pixels[side])?,
                    &part.guides,
                    t,
                    self.plan.size,
                    &mut work,
                )
            };
            let own = project(active)?;
            if own.pixels.is_empty() {
                continue;
            }
            let other = project(1 - active)?;
            let weight = if active == 0 { t } else { 1. - t };
            let [l, top, r, b] = own.rect;
            for y in top..b {
                for x in l..r {
                    let pixel = own.pixel(x, y);
                    if pixel[3] == 0 {
                        continue;
                    }
                    let index = (y * w + x) as usize;
                    if first.owners.get(index) == Some(&HIDDEN) {
                        continue;
                    }
                    let sample = shade(pixel, other.pixel(x, y), weight);
                    sources::over(&mut dst[index], sample);
                }
            }
        }
        Ok(out)
    }
}
