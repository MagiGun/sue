//! Label open scanline runs, joining only those overlapping in adjacent
//! rows. A single reserved label represents every route to the canvas edge.

use super::{Point, Problem};

#[path = "under_ink.rs"]
mod under_ink;

// Pale fringes are covered by the fill underneath the ink. The body of
// an antialiased line remains a barrier even without any opaque pixels.
const INK: u8 = 80;
const LINE: u8 = 1;
const BRIDGE: u8 = 2;

// Reject pathological noise before it can turn one pixel into a full
// descriptor each. Ordinary drawings need only a few runs per contour row.
const MAX_RUNS: usize = 1 << 20;
const MAX_REGIONS: usize = 1 << 16;

pub(super) struct Run {
    pub y: u32,
    pub start: u32,
    pub end: u32,
    pub label: usize,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Region {
    pub center: Point,
    pub area: f32,
    // Equivalent rectangle in the principal axes of the region.
    pub major: f32,
    pub minor: f32,
    pub angle: f32,
    pub fullness: f32,
}

#[derive(Default)]
struct Moments {
    area: f64,
    x: f64,
    y: f64,
    xx: f64,
    xy: f64,
    yy: f64,
}

impl Moments {
    fn add(&mut self, run: &Run) {
        let n = f64::from(run.end - run.start);
        let x = f64::from(run.start) + n * 0.5;
        let y = f64::from(run.y) + 0.5;
        self.area += n;
        self.x += n * x;
        self.y += n * y;
        // Integrate the whole n-by-one strip. Even a one-pixel highlight
        // has positive width in both directions.
        self.xx += n * (x * x + n * n / 12.0);
        self.xy += n * x * y;
        self.yy += n * (y * y + 1.0 / 12.0);
    }

    fn finish(self) -> Region {
        let area = self.area.max(1.0);
        let (x, y) = (self.x / area, self.y / area);
        let xx = self.xx / area - x * x;
        let xy = self.xy / area - x * y;
        let yy = self.yy / area - y * y;
        let spread = (xx - yy).hypot(2.0 * xy);
        let major = (6.0 * (xx + yy + spread)).max(1.0).sqrt();
        let minor = (6.0 * (xx + yy - spread)).max(1.0).sqrt();
        Region {
            center: Point(x as f32, y as f32),
            area: area as f32,
            major: major as f32,
            minor: minor as f32,
            angle: (0.5 * (2.0 * xy).atan2(xx - yy)) as f32,
            fullness: (area / (major * minor)) as f32,
        }
    }
}

// Join short breaks along the direction of the ink. Using only the
// original line for support prevents a bridge from growing another
// bridge. Parallel sides of a narrow clear channel do not point at it.
fn bridge(mask: &mut [u8], w: usize, gap: usize) {
    let w = w as isize;
    let h = (mask.len() as isize) / w;
    let at = |x: isize, y: isize| (y * w + x) as usize;
    let inside = |x: isize, y: isize| x >= 0 && y >= 0 && x < w && y < h;
    let ink = |m: &[u8], x, y| inside(x, y) && m[at(x, y)] == LINE;
    for y in 0..h {
        for x in 0..w {
            if mask[at(x, y)] != LINE {
                continue;
            }
            for (dx, dy) in [(1, 0), (0, 1), (1, 1), (-1, 1)] {
                if ink(mask, x + dx, y + dy) || !ink(mask, x - dx, y - dy) {
                    continue;
                }
                let cross = |m: &[u8], x, y| ink(m, x + dy, y - dx) && ink(m, x - dy, y + dx);
                if cross(mask, x, y) {
                    continue;
                }
                for n in 2..=gap as isize + 1 {
                    let (u, v) = (x + dx * n, y + dy * n);
                    if !ink(mask, u, v) {
                        continue;
                    }
                    if ink(mask, u + dx, v + dy) && !cross(mask, u, v) {
                        for i in 1..n {
                            mask[at(x + i * dx, y + i * dy)] = BRIDGE;
                        }
                    }
                    break;
                }
            }
        }
    }
}

fn root(parents: &mut [usize], mut i: usize) -> usize {
    while parents[i] != i {
        parents[i] = parents[parents[i]];
        i = parents[i];
    }
    i
}

pub(super) struct Frame {
    pub regions: Vec<Region>,
    pub runs: Vec<Run>,
    pub landmarks: Vec<usize>,
    rows: Vec<usize>,
    width: u32,
    soft_edges: bool,
}

impl Frame {
    pub fn read(rgba: &[u8], w: u32, h: u32, gap: u32) -> Option<Self> {
        let size = w.checked_mul(h)?;
        if size == 0 || (size as usize).checked_mul(4)? != rgba.len() {
            return None;
        }
        let mut soft_edges = false;
        let mut mask: Vec<_> = rgba
            .as_chunks::<4>()
            .0
            .iter()
            .map(|p| {
                soft_edges |= (INK..255).contains(&p[3]);
                u8::from(p[3] >= INK)
            })
            .collect();
        if gap != 0 {
            bridge(&mut mask, w as usize, gap.min(3) as usize);
        }
        let mut parents = vec![0];
        let mut runs: Vec<Run> = Vec::new();
        let mut rows = vec![0];
        for (y, row) in mask.chunks_exact(w as usize).enumerate() {
            let mut prev = rows[y.saturating_sub(1)];
            let mut x = 0;
            while x < row.len() {
                if row[x] != 0 {
                    x += 1;
                    continue;
                }
                let start = x as u32;
                while x < row.len() && row[x] == 0 {
                    x += 1;
                }
                let end = x as u32;
                if runs.len() == MAX_RUNS {
                    return None;
                }
                let border = start == 0 || end == w || y == 0 || y + 1 == h as usize;
                let mut label = if border { 0 } else { usize::MAX };
                while prev < rows[y] && runs[prev].end <= start {
                    prev += 1;
                }
                for above in &runs[prev..rows[y]] {
                    if above.start >= end {
                        break;
                    }
                    let neighbor = root(&mut parents, above.label);
                    if label == usize::MAX {
                        label = neighbor;
                    } else {
                        // Always point to a smaller label so a forward
                        // pass can compact this forest into dense ids.
                        parents[label.max(neighbor)] = label.min(neighbor);
                        label = label.min(neighbor);
                    }
                }
                if label == usize::MAX {
                    label = parents.len();
                    parents.push(label);
                }
                runs.push(Run {
                    y: y as u32,
                    start,
                    end,
                    label,
                });
            }
            rows.push(runs.len());
        }
        drop(mask);
        let mut count = 1;
        for id in 1..parents.len() {
            if parents[id] == id {
                parents[id] = count;
                count += 1;
            } else {
                parents[id] = parents[parents[id]];
            }
        }
        if count > MAX_REGIONS {
            return None;
        }
        let mut moments: Vec<Moments> = (0..count).map(|_| Moments::default()).collect();
        for run in &mut runs {
            run.label = parents[run.label];
            if run.label != 0 {
                moments[run.label].add(run);
            }
        }
        let regions: Vec<_> = moments.into_iter().map(Moments::finish).collect();
        // Keeping a bounded set of strong landmarks makes matching
        // independent of the number of incidental tiny holes.
        let mut landmarks: Vec<_> = (1..regions.len())
            .filter(|&i| regions[i].area >= 4.0)
            .collect();
        landmarks
            .sort_unstable_by(|&a, &b| regions[b].area.total_cmp(&regions[a].area).then(a.cmp(&b)));
        landmarks.truncate(64);
        Some(Self {
            regions,
            runs,
            rows,
            width: w,
            soft_edges,
            landmarks,
        })
    }

    // A concave region can move over its own centroid. If the transformed
    // pin lands in a hole, move it to the nearest interior pixel center.
    pub fn inside(&self, label: usize, p: Point) -> Point {
        if self.locate(p) == Ok(label) {
            return p;
        }
        self.runs
            .iter()
            .filter(|r| r.label == label)
            .map(|r| {
                let x = p.0.floor().clamp(r.start as f32, (r.end - 1) as f32);
                Point(x + 0.5, r.y as f32 + 0.5)
            })
            .min_by(|&a, &b| (a - p).length().total_cmp(&(b - p).length()))
            .unwrap_or(p)
    }

    pub fn locate(&self, p: Point) -> Result<usize, Problem> {
        if !(0.0..self.width as f32).contains(&p.0)
            || !(0.0..(self.rows.len() - 1) as f32).contains(&p.1)
        {
            return Err(Problem::Outside);
        }
        let (x, y) = (p.0 as u32, p.1 as usize);
        let row = &self.runs[self.rows[y]..self.rows[y + 1]];
        let i = row.partition_point(|run| run.end <= x);
        row.get(i)
            .filter(|run| run.start <= x)
            .map(|run| run.label)
            .ok_or(Problem::Ink)
    }
}
