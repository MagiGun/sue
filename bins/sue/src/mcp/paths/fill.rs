//! Even-odd coverage, including intersections and same-direction holes.
//! Integrate spans horizontally and sample vertically at subpixel centers.
use super::*;
use sue_brush::raster::PixelRect;

const SAMPLES: usize = 32;

#[derive(Clone, Copy)]
struct Edge {
    top: [f64; 2],
    bottom: [f64; 2],
}

impl Edge {
    fn at(self, y: f64) -> f64 {
        let t = (y - self.top[1]) / (self.bottom[1] - self.top[1]);
        self.top[0] + (self.bottom[0] - self.top[0]) * t
    }
}

pub(super) fn draw(
    drawing: &mut Drawing,
    lines: &[Polyline],
    paint: Paint,
    budget: &mut Budget,
) -> Result<(), String> {
    let width = drawing.raster.width() as i32;
    let height = drawing.raster.height() as i32;
    let (mut x0, mut y0, mut x1, mut y1) = (width, height, 0, 0);
    let mut edges = Vec::new();
    for line in lines.iter().filter(|l| l.points.len() >= 3) {
        // Fill closes each contour, even if the stroke is open.
        let mut prev = line.points[line.points.len() - 1];
        for &p in &line.points {
            x0 = x0.min(p[0].floor() as i32);
            y0 = y0.min(p[1].floor() as i32);
            x1 = x1.max(p[0].ceil() as i32);
            y1 = y1.max(p[1].ceil() as i32);
            let (a, b) = if prev[1] < p[1] { (prev, p) } else { (p, prev) };
            prev = p;
            let top = a.map(f64::from);
            let bottom = b.map(f64::from);
            let span = bottom[1].min(f64::from(height)) - top[1].max(0.);
            if span > 0. {
                budget.crossings += (span * SAMPLES as f64).ceil() as u64 + 1;
                edges.push(Edge { top, bottom });
            }
        }
    }
    let (x0, y0, x1, y1) = (x0.max(0), y0.max(0), x1.min(width), y1.min(height));
    if x0 >= x1 || y0 >= y1 || edges.is_empty() {
        return Ok(());
    }
    budget.fill_pixels += (x1 - x0) as u64 * (y1 - y0) as u64;
    if budget.fill_pixels > 134_217_728 || budget.crossings > 16_777_216 {
        return Err("Too much fill area or edge detail. Split the batch.".into());
    }
    edges.sort_unstable_by(|a, b| a.top[1].total_cmp(&b.top[1]));
    let mut remaining = edges.into_iter().peekable();
    let mut active: Vec<Edge> = vec![];
    let mut crossings = vec![];
    let w = (x1 - x0) as usize;
    let mut delta = vec![0_f64; w + 1];
    // Keep only a narrow strip in memory, even for a full-canvas shape.
    for first in (y0..y1).step_by(64) {
        let rect = PixelRect {
            x0,
            y0: first,
            x1,
            y1: (first + 64).min(y1),
        };
        let mut field = Field::empty(rect);
        for (y, row) in (first..rect.y1).zip(field.alpha.chunks_exact_mut(w)) {
            delta.fill(0.);
            for sample in 0..SAMPLES {
                let at = f64::from(y) + (sample as f64 + 0.5) / SAMPLES as f64;
                // Half-open intervals count a shared vertex exactly once.
                while let Some(edge) = remaining.next_if(|e| e.top[1] <= at) {
                    active.push(edge);
                }
                active.retain(|e| e.bottom[1] > at);
                crossings.clear();
                crossings.extend(active.iter().map(|e| e.at(at)));
                crossings.sort_unstable_by(f64::total_cmp);
                // Crossings alternately open and close spans. Split each
                // step between adjacent columns, then prefix-sum once per
                // pixel row. Clamping after sorting preserves offscreen parity.
                for (k, &x) in crossings.iter().enumerate() {
                    let at = (x - f64::from(x0)).clamp(0., w as f64);
                    let i = at as usize;
                    if i < w {
                        let fraction = at - i as f64;
                        let change = if k.is_multiple_of(2) { 1. } else { -1. };
                        delta[i] += change * (1. - fraction);
                        delta[i + 1] += change * fraction;
                    }
                }
            }
            let mut sum = 0_f64;
            for (alpha, step) in row.iter_mut().zip(&delta) {
                sum += step;
                // Do not tint transparent pixels with floating-point residue.
                *alpha = if sum < 1e-9 {
                    0.
                } else {
                    (sum / SAMPLES as f64).min(1.) as f32
                };
            }
        }
        drawing.lay(&field, paint.lay())?;
    }
    Ok(())
}
