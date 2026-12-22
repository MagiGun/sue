//! Draw the actual unwrapped edges. Wrapping each endpoint first would
//! draw a spurious diagonal across the image whenever a UV crosses 1.

use super::{Materials, Slot, missing, too_large};

pub(super) const SAMPLES: usize = 32_000_000;

#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct Edge {
    ends: [[u32; 2]; 2],
    positive: bool,
}

impl Edge {
    fn new(a: [f32; 2], b: [f32; 2], winding: bool) -> Self {
        let bits = |point: [f32; 2]| point.map(|v| if v == 0. { 0 } else { v.to_bits() });
        let (a, b) = (bits(a), bits(b));
        Self {
            ends: [a.min(b), a.max(b)],
            positive: winding ^ (a > b),
        }
    }
}

struct Guide {
    size: [u32; 2],
    rgba: Vec<u8>,
}

impl Guide {
    fn new(size: [u32; 2]) -> Self {
        Self {
            size,
            rgba: vec![0; (size[0] * size[1] * 4) as usize],
        }
    }

    fn mark(&mut self, [x, y]: [i32; 2], distance: f64, seam: bool) {
        // One fine construction line on shared triangle edges, a
        // stronger contour on the outside of each UV island.
        let (half, opacity, color) = if seam {
            (1.27, 232., [24, 58, 90])
        } else {
            (1., 112., [42, 102, 158])
        };
        let alpha = ((half - distance).clamp(0., 1.) * opacity).round() as u8;
        let [w, h] = self.size.map(|side| side as i32);
        let at = ((y.rem_euclid(h) * w + x.rem_euclid(w)) * 4) as usize;
        if alpha > self.rgba[at + 3] {
            self.rgba[at..at + 3].copy_from_slice(&color);
            self.rgba[at + 3] = alpha;
        }
    }

    fn line(&mut self, edge: &Edge, seam: bool, budget: &mut usize) -> Result<(), String> {
        let [a, b] = edge.ends.map(|p| p.map(|v| f64::from(f32::from_bits(v))));
        let scale = self.size.map(f64::from);
        // Keep differences in UV space until after the translation.
        // Large, but nearby, negative tile numbers are valid too.
        let delta = [0, 1].map(|i| (b[i] - a[i]) * scale[i]);
        let major = usize::from(delta[1].abs() > delta[0].abs());
        let minor = 1 - major;
        let span = delta[major].abs();
        if !span.is_finite() || span > 65_536. {
            return Err(too_large());
        }
        let steps = (span.ceil() as usize).saturating_add(1);
        *budget = budget.checked_sub(steps).ok_or_else(too_large)?;
        let origin = [0, 1].map(|i| a[i].rem_euclid(1.) * scale[i] - 0.5);
        let start = origin[major];
        let end = start + delta[major];
        let first = start.min(end).ceil() as i32;
        let last = (start.max(end).floor() as i32).max(first);
        for i in first..=last {
            let t = if span < f64::EPSILON {
                0.5
            } else {
                ((f64::from(i) - start) / delta[major]).clamp(0., 1.)
            };
            let center = origin[minor] + t * delta[minor];
            let floor = center.floor() as i32;
            let fraction = center - f64::from(floor);
            let low = floor - i32::from(seam && fraction < 0.27);
            let high = floor + 1 + i32::from(seam && fraction > 0.73);
            for j in low..=high {
                let pos = if major == 0 { [i, j] } else { [j, i] };
                self.mark(pos, (f64::from(j) - center).abs(), seam);
            }
        }
        Ok(())
    }
}

pub(super) fn template(
    materials: &Materials,
    slot: &Slot<'_>,
    budget: &mut usize,
    mut check: impl FnMut() -> Result<(), String>,
) -> Result<Vec<u8>, String> {
    let mut edges = Vec::with_capacity(slot.faces.len() * 3);
    for (index, &face) in slot.faces.iter().enumerate() {
        if index.is_multiple_of(8192) {
            check()?;
        }
        let [a, b, c] = materials.uv_of(face).ok_or_else(missing)?;
        let winding = (b[0] - a[0]) * (c[1] - a[1]) > (b[1] - a[1]) * (c[0] - a[0]);
        edges.extend([
            Edge::new(a, b, winding),
            Edge::new(b, c, winding),
            Edge::new(c, a, winding),
        ]);
    }
    // A compact sorted array bounds the peak cost on dense meshes and
    // avoids darkening an edge twice when triangles share it.
    edges.sort_unstable();
    check()?;
    let mut guide = Guide::new(slot.size);
    for same in edges.chunk_by(|a, b| a.ends == b.ends) {
        let before = *budget;
        // Mirrored pieces often occupy exactly the same UV island.
        // Only an edge with faces on both sides is an interior line.
        let seam = same[0].positive == same[same.len() - 1].positive;
        guide.line(&same[0], seam, budget)?;
        if before / 65536 != *budget / 65536 {
            check()?;
        }
    }
    Ok(guide.rgba)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crossing_a_repeat_draws_only_the_two_short_ends() {
        for start in [-0.125, 0.875, 3.875] {
            let mut guide = Guide::new([80, 40]);
            let edge = Edge::new([start, 0.25], [start + 0.25, 0.25], true);
            let mut budget = 40;
            guide.line(&edge, true, &mut budget).unwrap();
            let alpha = |x: usize, y: usize| guide.rgba[(y * 80 + x) * 4 + 3];
            assert!(alpha(1, 9) > 130 && alpha(78, 10) > 130);
            assert_eq!(alpha(40, 10), 0);
            assert_eq!(alpha(78, 30), 0);
        }
    }

    #[test]
    fn reject_unbounded_repeat_and_exhausted_drawing_budget() {
        let mut guide = Guide::new([32; 2]);
        let mut budget = 80;
        let huge = Edge::new([0., 0.], [1e25, -1e25], true);
        assert!(guide.line(&huge, true, &mut budget).is_err());
        let side = Edge::new([0., 0.], [1., 1.], true);
        guide.line(&side, false, &mut budget).unwrap();
        guide.line(&side, false, &mut budget).unwrap();
        assert!(guide.line(&side, false, &mut budget).is_err());
    }
}
