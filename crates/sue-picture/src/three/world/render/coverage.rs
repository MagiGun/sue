//! Conservative per-block visibility in camera coordinates. A guide
//! samples the same blocks through another projection. Their lists keep
//! picture order, including ties in depth.

use std::cell::RefCell;
use std::collections::HashMap;

use super::{EntityId, Pass, RasterTile2D, Source, Window, plane};

type Rect = [u32; 4];

// Tight nontransparent bounds. Dense pictures often finish after looking
// at the two outermost rows. Hidden RGB in a clear texel never counts.
pub(super) fn bounds(tile: &RasterTile2D) -> Option<Rect> {
    let width = tile.width() as usize;
    let rows = tile.bytes()?.as_chunks::<4>().0.chunks_exact(width);
    let marked = |p: &[u8; 4]| p[3] != 0;
    let y = rows.clone().position(|row| row.iter().any(marked))?;
    let b = rows.clone().rposition(|row| row.iter().any(marked))? + 1;
    let mut left = width;
    let mut right = 0;
    for row in rows.skip(y).take(b - y) {
        if let Some(x) = row[..left].iter().position(marked) {
            left = x;
        }
        if let Some(x) = row[right..].iter().rposition(marked) {
            right += x + 1;
        }
        if left == 0 && right == width {
            break;
        }
    }
    Some([left as u32, y as u32, right as u32, b as u32])
}

struct Known {
    size: [u32; 2],
    revisions: Vec<u64>,
    rect: Option<Rect>,
}

thread_local! {
    // Camera movement changes no source pixels. Remember metadata only,
    // bounded to 128 * 4096 revisions at worst, never a raster or arena.
    static KNOWN: RefCell<HashMap<EntityId, Known>> = RefCell::new(HashMap::new());
}

// One render borrows an immutable arena. Remember only contributing
// planes' bounds (including an empty result) across sibling windows.
// Large rasters can be too big for KNOWN and must still be scanned once.
#[derive(Default)]
pub(super) struct PlaneBounds(HashMap<EntityId, Option<Rect>>);

impl PlaneBounds {
    fn get(
        cache: Option<&mut Self>,
        id: EntityId,
        scan: impl FnOnce() -> Option<Rect>,
    ) -> Option<Rect> {
        match cache {
            Some(planes) => *planes.0.entry(id).or_insert_with(scan),
            None => scan(),
        }
    }
}

#[cfg(test)]
thread_local! {
    pub(super) static SOURCE_LOOKUPS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn source(id: EntityId, tile: &RasterTile2D) -> Option<Rect> {
    #[cfg(test)]
    SOURCE_LOOKUPS.with(|n| n.set(n.get() + 1));
    let revisions = tile.tile_revisions();
    let size = [tile.width(), tile.height()];
    KNOWN.with_borrow_mut(|known| {
        if let Some(old) = known.get(&id)
            && old.size == size
            && old.revisions == revisions
        {
            return old.rect;
        }
        let rect = bounds(tile);
        if revisions.len() <= 4096 {
            if known.len() == 128
                && !known.contains_key(&id)
                && let Some(first) = known.keys().next().copied()
            {
                known.remove(&first);
            }
            known.insert(
                id,
                Known {
                    size,
                    revisions: revisions.to_vec(),
                    rect,
                },
            );
        }
        rect
    })
}

enum Region {
    All,
    Model([f32; 4]),
    Plane([[f64; 3]; 5]),
}

impl Region {
    fn of(
        pass: &Pass<'_>,
        size: [u32; 2],
        shrink: u32,
        area: Rect,
        planes: Option<&mut PlaneBounds>,
    ) -> Option<Self> {
        let layer = &pass.layer;
        let [ox, oy] = layer.offset;
        match &pass.source {
            Source::Model(model) => {
                let [x, y, r, b] = model.coverage()?;
                if layer.motion.is_some() {
                    return Some(Self::All);
                }
                Some(Self::Model(
                    [x + ox, y + oy, r + ox, b + oy].map(|n| n / shrink as f32),
                ))
            }
            Source::Artwork(artwork, projection) => {
                let [w, h] = artwork.size;
                let full = [0, 0, w, h];
                let test = |rect: Rect| Self::plane(projection, rect.map(f64::from), size, None);
                let sheet = test(full);
                if !sheet.overlaps(area) {
                    return None;
                }
                let rect = PlaneBounds::get(planes, pass.id, || artwork.bounds(source))?;
                Some(if rect == full { sheet } else { test(rect) })
            }
            Source::Plane(tile, projection) => {
                let [w, h] = [tile.width(), tile.height()];
                let bent = layer.motion.is_some() && layer.affine.is_none();
                // Don't visit a huge raster just to find it offscreen.
                let test = |[x, y, r, b]: Rect| {
                    let rect = [
                        x as f64 + f64::from(ox),
                        y as f64 + f64::from(oy),
                        r as f64 + f64::from(ox),
                        b as f64 + f64::from(oy),
                    ];
                    Self::plane(projection, rect, size, layer.affine)
                };
                if !bent && !test([0, 0, w, h]).overlaps(area) {
                    return None;
                }
                let mut rect = PlaneBounds::get(planes, pass.id, || source(pass.id, tile));
                if let Some(live) = &layer.live {
                    let [l, t, r, b] = live.bounds.map(|n| n.clamp(0, i64::from(u32::MAX)) as u32);
                    if l < w && t < h && r > l && b > t {
                        let [x, y, x1, y1] = rect.unwrap_or([w, h, 0, 0]);
                        rect = Some([l.min(x), t.min(y), x1.max(r.min(w)), y1.max(b.min(h))]);
                    }
                }
                let rect = rect?;
                // A pin warp can bend even an interior texel beyond the
                // projected corners. Preserve the complete sampling path.
                Some(if bent { Self::All } else { test(rect) })
            }
        }
    }

    // The inverse projection is (u/q, v/q), q positive. Each edge of a
    // rectangle then defines a linear inequality, even if it crosses
    // the horizon. Grow the source by the bilinear filter radius and
    // the destination by half a pixel for every antialiasing tap.
    fn plane(
        p: &plane::Projection,
        rect: [f64; 4],
        size: [u32; 2],
        affine: Option<[f32; 6]>,
    ) -> Self {
        let [w, h] = size.map(f64::from);
        let motion = affine.unwrap_or([1., 0., 0., 1., 0., 0.]).map(f64::from);
        let edges = std::array::from_fn(|i| {
            let k = i % 2;
            let sign = if i < 2 { 1. } else { -1. };
            let edge = if i < 4 { rect[i] - sign * 0.5 } else { 0. };
            let line = |term: [f32; 3]| {
                let q = f64::from(term[2]);
                if i == 4 {
                    return (q, q.abs());
                }
                let u = f64::from(term[0]) * motion[k * 2];
                let v = f64::from(term[1]) * motion[k * 2 + 1];
                let t = motion[k + 4] * q;
                let magnitude = u.abs() + v.abs() + t.abs() + (edge.abs() + 1.) * q.abs();
                (sign * (u + v + t - edge * q), magnitude)
            };
            let (a, ax) = line(p.x);
            let (b, by) = line(p.y);
            let (c, c0) = line(p.origin);
            // Account for cancellation and f32 rounding in project()
            // with the magnitudes of the terms before subtraction.
            let error = 32. * f64::from(f32::EPSILON) * (ax * (w + 1.) + by * (h + 1.) + c0);
            [a, b, c + (a.abs() + b.abs()) * 0.5 + error]
        });
        Self::Plane(edges)
    }

    fn overlaps(&self, rect: Rect) -> bool {
        match self {
            Self::All => true,
            Self::Model([x, y, r, b]) => {
                let [l, t, right, bottom] = rect.map(|v| v as f32);
                *x <= right && *y <= bottom && *r >= l && *b >= t
            }
            Self::Plane(edges) => {
                let [l, t, r, b] = rect.map(f64::from);
                !edges.iter().any(|&[a, d, c]| {
                    let x = if a > 0. { r } else { l };
                    let y = if d > 0. { b } else { t };
                    a * x + d * y + c < 0.
                })
            }
        }
    }
}

pub(super) struct Grid {
    shift: u32,
    columns: usize,
    origin: usize,
    cells: Vec<Vec<usize>>,
}

impl Grid {
    pub(super) fn new(passes: &[Pass<'_>], size: [u32; 2], shrink: u32, cull: bool) -> Self {
        Self::for_window(passes, size, shrink, cull, Window::full(size), None)
    }

    pub(super) fn for_window(
        passes: &[Pass<'_>],
        size: [u32; 2],
        shrink: u32,
        cull: bool,
        area: Window,
        mut planes: Option<&mut PlaneBounds>,
    ) -> Self {
        let [w, h] = size;
        let mut shift = if cull { 4 } else { 30 };
        // Bound the index even for very large images or dense worlds.
        loop {
            let [cols, rows] = size.map(|n| n.div_ceil(1 << shift) as usize);
            if cols * rows <= (1_000_000 / passes.len().max(16)).max(1) {
                break;
            }
            shift += 1;
        }
        // Keep the same block boundaries as the full camera. A window
        // needs only the cells it can read, even with hundreds of tiles.
        // Editing guides reproject points and always request a full grid.
        let window = [area.x, area.y, area.right, area.bottom].map(|v| v as u32);
        let [left, top, right, bottom] = window;
        let (first_x, first_y) = (left >> shift, top >> shift);
        let columns = (right.div_ceil(1 << shift) - first_x) as usize;
        let rows = (bottom.div_ceil(1 << shift) - first_y) as usize;
        let origin = first_y as usize * columns + first_x as usize;
        let mut cells = vec![Vec::new(); columns * rows];
        for (index, pass) in passes.iter().enumerate() {
            let region = if cull {
                Region::of(pass, size, shrink, window, planes.as_deref_mut())
            } else {
                Some(Region::All)
            };
            let Some(region) = region else {
                continue;
            };
            for (y, row) in cells.chunks_exact_mut(columns).enumerate() {
                let y = first_y + y as u32;
                let (top, bottom) = (y << shift, ((y + 1) << shift).min(h));
                if !region.overlaps([left, top, right, bottom]) {
                    continue;
                }
                for (x, cell) in row.iter_mut().enumerate() {
                    let x = first_x + x as u32;
                    if region.overlaps([x << shift, top, ((x + 1) << shift).min(w), bottom]) {
                        cell.push(index);
                    }
                }
            }
        }
        Self {
            shift,
            columns,
            origin,
            cells,
        }
    }

    pub(super) fn empty(&self) -> bool {
        self.cells.iter().all(Vec::is_empty)
    }

    // In an unwarped output row, pixel centers visit the cells in order.
    // Skip only empty outer cells. Leave internal gaps to the usual lookup.
    pub(super) fn span(&self, area: Window, row: usize) -> std::ops::Range<usize> {
        let first = area.x >> self.shift;
        let start = (row >> self.shift) * self.columns + first - self.origin;
        let cells = &self.cells[start..start + self.columns];
        let Some(left) = cells.iter().position(|cell| !cell.is_empty()) else {
            return area.x..area.x;
        };
        let right = cells
            .iter()
            .rposition(|cell| !cell.is_empty())
            .unwrap_or(left);
        let x = area.x.max((first + left) << self.shift);
        x..area.right.min((first + right + 1) << self.shift)
    }

    pub(super) fn at(&self, [x, y]: [f32; 2]) -> &[usize] {
        &self.cells
            [(y as usize >> self.shift) * self.columns + (x as usize >> self.shift) - self.origin]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn row_spans_clip_the_outer_cells_of_an_unaligned_window() {
        let area = Window {
            x: 35,
            y: 19,
            right: 105,
            bottom: 78,
        };
        let mut grid = Grid::for_window(&[], [121, 100], 1, true, area, None);
        assert_eq!(grid.columns, 5);
        grid.cells[0].push(1);
        grid.cells[6].push(2);
        grid.cells[8].push(3);
        grid.cells[19].push(4);
        assert_eq!(grid.span(area, 19), 35..48);
        assert_eq!(grid.span(area, 32), 48..96);
        assert_eq!(grid.span(area, 55), 35..35);
        assert_eq!(grid.span(area, 77), 96..105);
        for y in area.y..area.bottom {
            let span = grid.span(area, y);
            for x in area.x..area.right {
                let cell = grid.at([x as f32 + 0.5, y as f32 + 0.5]);
                assert!(cell.is_empty() || span.contains(&x));
            }
        }
    }
}
