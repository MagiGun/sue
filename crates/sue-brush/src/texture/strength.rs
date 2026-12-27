//! A pressure or tilt driven paper applied once to the completed mark.
//!
//! Dabs already know their own strength. Applying a paper per dab to
//! approximate stroke-wide paper would change how overlapping ink builds
//! up. Instead keep a small, sparse strength field along the pen line.
//! The temporary tail can be replaced without touching the committed line.

use crate::input::StrokePoint;
use std::collections::HashMap;

const SIDE: i32 = 16;
const CELLS: usize = SIDE as usize * SIDE as usize;
// Two MiB per pass before falling back to the brush setting on new tiles.
const LIMIT: usize = 4096;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Cell {
    strength: u8,
    weight: u8,
}
type Tiles = HashMap<(i32, i32), Box<[Cell; CELLS]>>;

#[derive(Clone, Copy, Debug)]
struct Point {
    x: f32,
    y: f32,
    radius: f32,
    value: f32,
}

impl Point {
    fn from(stroke: &StrokePoint, step: f32) -> Option<Self> {
        let [x, y] = stroke.pos;
        let size = stroke.size;
        let value = stroke.texture_strength;
        if ![x, y, size, value].iter().all(|v| v.is_finite())
            || x.abs().max(y.abs()) > 1.0e8
            || size <= 0.
        {
            return None;
        }
        Some(Self {
            x: x / step,
            y: y / step,
            radius: (size * 0.5 / step + 1.).clamp(1., 48.),
            value: value.clamp(0., 1.),
        })
    }
}

#[derive(Clone, Debug)]
pub(super) struct Strength {
    step: f32,
    last: Option<Point>,
    base: Tiles,
    tail: Tiles,
}

fn cell(x: i32, y: i32) -> ((i32, i32), usize) {
    let bit = SIDE - 1;
    (
        (x.div_euclid(SIDE), y.div_euclid(SIDE)),
        ((y & bit) * SIDE + (x & bit)) as usize,
    )
}

// The closest part of the path, relative to its tip size, sets paper
// pressure. Ties at a crossing belong to the later pass.
fn line(out: &mut Tiles, a: Point, b: Point) {
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let d2 = dx * dx + dy * dy;
    let r = a.radius.max(b.radius);
    if d2 > 64. * 64. {
        // Sparse input can have widely separated samples. Subdivide to
        // visit a narrow strip, never a diagonal rectangle of page size.
        if d2 > 16384. * 16384. {
            line(out, b, b);
            return;
        }
        let mid = Point {
            x: a.x + dx * 0.5,
            y: a.y + dy * 0.5,
            radius: (a.radius + b.radius) * 0.5,
            value: (a.value + b.value) * 0.5,
        };
        line(out, a, mid);
        line(out, mid, b);
        return;
    }
    let x0 = (a.x.min(b.x) - r).floor() as i32;
    let y0 = (a.y.min(b.y) - r).floor() as i32;
    let x1 = (a.x.max(b.x) + r).ceil() as i32;
    let y1 = (a.y.max(b.y) + r).ceil() as i32;
    let inv = if d2 > 1.0e-6 { 1. / d2 } else { 0. };
    for ty in y0.div_euclid(SIDE)..=y1.div_euclid(SIDE) {
        for tx in x0.div_euclid(SIDE)..=x1.div_euclid(SIDE) {
            let full = out.len() >= LIMIT;
            let block = if full {
                out.get_mut(&(tx, ty))
            } else {
                Some(
                    out.entry((tx, ty))
                        .or_insert_with(|| Box::new([Cell::default(); CELLS])),
                )
            };
            let Some(block) = block else {
                continue;
            };
            let top = ty * SIDE;
            let left = tx * SIDE;
            for y in top.max(y0)..(top + SIDE).min(y1) {
                let py = y as f32 + 0.5 - a.y;
                for x in left.max(x0)..(left + SIDE).min(x1) {
                    let px = x as f32 + 0.5 - a.x;
                    let mix = if inv == 0. {
                        1.
                    } else {
                        ((px * dx + py * dy) * inv).clamp(0., 1.)
                    };
                    let (ox, oy) = (px - dx * mix, py - dy * mix);
                    let radius = a.radius + (b.radius - a.radius) * mix;
                    let distance = ox * ox + oy * oy;
                    if distance >= radius * radius {
                        continue;
                    }
                    let weight = 1 + (254. * (1. - distance / (radius * radius))).round() as u8;
                    let slot = &mut block[((y - top) * SIDE + x - left) as usize];
                    if weight >= slot.weight {
                        *slot = Cell {
                            strength: ((a.value + (b.value - a.value) * mix) * 255.).round() as u8,
                            weight,
                        };
                    }
                }
            }
        }
    }
}

impl Strength {
    pub(super) fn new(diameter: f32) -> Self {
        let step = if diameter.is_finite() {
            (diameter / 24.).max(1.)
        } else {
            1.
        };
        Self {
            step,
            last: None,
            base: Tiles::default(),
            tail: Tiles::default(),
        }
    }

    pub(super) fn record(&mut self, points: &[StrokePoint], tail: bool) {
        self.tail.clear();
        let out = if tail { &mut self.tail } else { &mut self.base };
        let mut last = self.last;
        for point in points.iter().filter_map(|p| Point::from(p, self.step)) {
            let start = last.unwrap_or(point);
            line(out, start, point);
            last = Some(point);
        }
        if !tail {
            self.last = last;
        }
    }

    pub(super) fn at(&self, p: [f32; 2], fallback: f32) -> f32 {
        let [x, y] = p.map(|v| (v / self.step).floor() as i32);
        let (tile, i) = cell(x, y);
        let mut hit = self.base.get(&tile).map_or_else(Cell::default, |c| c[i]);
        if !self.tail.is_empty()
            && let Some(c) = self.tail.get(&tile)
            && c[i].weight >= hit.weight
        {
            hit = c[i];
        }
        if hit.weight == 0 {
            fallback
        } else {
            f32::from(hit.strength) / 255.
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn mark(x: f32, y: f32, value: f32) -> Point {
        Point {
            x,
            y,
            value,
            radius: 4.,
        }
    }

    #[test]
    fn pressure_follows_a_diagonal_across_tiles_and_an_independent_tail() {
        let mut field = Strength::new(8.);
        line(
            &mut field.base,
            mark(-130., -130., 0.),
            mark(130., 130., 1.),
        );
        assert!((field.at([0., 0.], 0.) - 0.5).abs() < 0.01);
        assert!((field.at([-65., -65.], 1.) - 0.25).abs() < 0.01);
        assert!((field.at([65., 65.], 0.) - 0.75).abs() < 0.01);
        assert_eq!(field.at([200., 0.], 0.39), 0.39);
        line(&mut field.tail, mark(-5., 5., 0.), mark(5., -5., 0.));
        assert_eq!(field.at([-0.5, 0.5], 1.), 0.);
        field.record(&[], true);
        assert!((field.at([-0.5, 0.5], 0.) - 0.5).abs() < 0.01);
    }
}
