//! Map the stored samples through the same projective box as a raster
//! transform. Pen packets stay paired with their original path points.

use super::{Line, LineBrush, MIN_SIZE, corners};
use crate::brush::{Copy2D, SAME, copied};
use crate::transform::{Quad, on_quad};
use std::collections::BTreeMap;
use std::sync::Arc;
use sue_model::brush::{ContentHash, EngineKind, TipSource, input, param};
use sue_model::{AttributeData, Domain, Geometry};

/// A box must have usable sides, including for dots and perfectly
/// horizontal or vertical strokes. Include the copies a ruler painted.
#[must_use]
pub fn ink_bounds(lines: &[Line], picked: &[usize]) -> Option<[f32; 4]> {
    let mut rect = [
        f32::INFINITY,
        f32::INFINITY,
        f32::NEG_INFINITY,
        f32::NEG_INFINITY,
    ];
    for &index in picked {
        let line = lines.get(index)?;
        let preset = line
            .engine
            .as_ref()
            .and_then(|engine| engine.brush.as_ref())
            .map(|brush| &brush.preset);
        let size = preset
            .and_then(|p| p.value(param::SIZE))
            .unwrap_or(line.tip.size);
        let scatter = preset
            .and_then(|p| p.value(param::SCATTER))
            .unwrap_or(line.tip.scatter);
        // A square image rotated through 45 degrees can reach its
        // half-diagonal. A round brush needs only its radius.
        let radius = if line.tip.shape != 0
            || preset.is_some_and(|p| matches!(p.tip, TipSource::Images { .. }))
        {
            std::f32::consts::FRAC_1_SQRT_2
        } else {
            0.5
        };
        let copies = if line.copies.is_empty() {
            &[SAME][..]
        } else {
            &line.copies
        };
        for sample in &line.samples {
            let margin = (size * (sample.width.max(1.0) * radius + scatter.abs())).max(0.5);
            for copy in copies {
                let [x, y] = copied(copy, sample.at);
                if !x.is_finite() || !y.is_finite() || !margin.is_finite() {
                    return None;
                }
                rect[0] = rect[0].min(x - margin);
                rect[1] = rect[1].min(y - margin);
                rect[2] = rect[2].max(x + margin);
                rect[3] = rect[3].max(y + margin);
            }
        }
    }
    (rect[0] < rect[2] && rect[1] < rect[3]).then_some(rect)
}

/// Why a proposed box cannot be represented by editable strokes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Invalid {
    /// A folded or collapsed box has no continuous inverse.
    Box,
    /// A projective symmetry copy can no longer be stored as an affine map.
    Symmetry,
}

/// Composition, in the order the mappings are applied.
fn then([a, b, c, d, x, y]: Copy2D, [e, f, g, h, u, v]: Copy2D) -> Copy2D {
    [
        e * a + f * c,
        e * b + f * d,
        g * a + h * c,
        g * b + h * d,
        e * x + f * y + u,
        g * x + h * y + v,
    ]
}

fn inverse([a, b, c, d, x, y]: Copy2D) -> Copy2D {
    let k = (a * d - b * c).recip();
    [
        d * k,
        -b * k,
        -c * k,
        a * k,
        (b * y - d * x) * k,
        (c * x - a * y) * k,
    ]
}

/// Growing a cache to the left or top changes the origin for every line,
/// including unselected ones and their symmetry axes.
pub fn rebase(lines: &mut [Line], origin: [i64; 2]) {
    if origin == [0; 2] {
        return;
    }
    let [dx, dy] = origin.map(|v| v as f32);
    for line in lines {
        for point in &mut line.samples {
            point.at[0] -= dx;
            point.at[1] -= dy;
        }
        for copy in &mut line.copies {
            if *copy != SAME {
                copy[4] += copy[0] * dx + copy[1] * dy - dx;
                copy[5] += copy[2] * dx + copy[3] * dy - dy;
            }
        }
    }
}

/// A transform from a layer-local source rectangle to layer-local corners.
pub struct Mapping {
    from: [f32; 4],
    to: Quad,
    affine: Option<Copy2D>,
    scale: f32,
    turn: f32,
    reflected: bool,
}

impl Mapping {
    /// Reject a concave or folded box before trying to replay a stroke
    /// across a projection singularity. A mirror is still a valid box.
    #[must_use]
    pub fn new(from: [f32; 4], to: Quad, thicken: bool) -> Option<Self> {
        let [x, y, right, bottom] = from;
        let (w, h) = (right - x, bottom - y);
        if w <= 0. || h <= 0. || !w.is_finite() || !h.is_finite() {
            return None;
        }
        let edge = |i: usize| {
            let [x, y] = to[i];
            [to[(i + 1) % 4][0] - x, to[(i + 1) % 4][1] - y]
        };
        let cross = |i| {
            let [a, b] = edge(i);
            let [c, d] = edge((i + 1) % 4);
            a * d - b * c
        };
        let first = cross(0);
        if (0..4).any(|i| {
            let area = cross(i);
            !area.is_finite() || area.abs() < 1e-5 || area.signum() != first.signum()
        }) {
            return None;
        }
        let [a, c] = edge(0).map(|v| v / w);
        let [b, d] = edge(3).map(|v| -v / h);
        let affine = (0..2)
            .all(|i| (edge(0)[i] + edge(2)[i]).abs() < 0.002)
            .then_some([
                a,
                b,
                c,
                d,
                to[0][0] - a * x - b * y,
                to[0][1] - c * x - d * y,
            ]);
        let scale = if thicken {
            ((first + cross(2)).abs() * 0.5 / (w * h)).sqrt()
        } else {
            1.0
        };
        let scale = if (scale - 1.).abs() < 1e-5 {
            1.0
        } else {
            scale
        };
        let turn = c.atan2(a).to_degrees();
        Some(Self {
            from,
            to,
            affine,
            scale,
            turn,
            reflected: first < 0.,
        })
    }

    fn position(&self, at: [f32; 2]) -> [f32; 2] {
        if let Some(map) = &self.affine {
            return copied(map, at);
        }
        let [x, y, r, b] = self.from;
        on_quad(&self.to, [(at[0] - x) / (r - x), (at[1] - y) / (b - y)])
    }

    fn angle(&self, angle: f32, follows: bool) -> f32 {
        let by = if follows { 0. } else { self.turn };
        let angle = if self.reflected {
            by - angle
        } else {
            by + angle
        };
        if angle.abs() <= 360. {
            angle
        } else {
            angle.rem_euclid(360.)
        }
    }

    fn size(&self, size: f32) -> f32 {
        (size * self.scale).clamp(MIN_SIZE, 10_000.)
    }

    fn brush(&self, source: &Arc<LineBrush>) -> (ContentHash, Arc<LineBrush>) {
        let mut brush = (**source).clone();
        let preset = &mut brush.preset;
        let follows = preset.engine == EngineKind::Ribbon
            || preset
                .bindings(param::ANGLE)
                .any(|binding| binding.on && binding.input == input::DIRECTION);
        if self.scale != 1. {
            let size = self.size(preset.value(param::SIZE).unwrap_or(8.));
            preset.set(param::SIZE, size);
        }
        let angle = preset.value(param::ANGLE).unwrap_or(0.);
        let turned = self.angle(angle, follows);
        if angle != turned {
            preset.set(param::ANGLE, turned);
        }
        if self.reflected {
            // The reflected X axis is already in the new angle. Reflect
            // across that axis locally, retaining the original artwork.
            let key = sue_brush::paint::field::FLIP_Y;
            if let Some((_, bytes)) = preset.extra.iter_mut().find(|(name, _)| name == key) {
                match bytes.as_slice() {
                    b"off" => *bytes = b"on".to_vec(),
                    b"on" => *bytes = b"off".to_vec(),
                    _ => {}
                }
            } else {
                preset.extra.push((key.to_owned(), b"on".to_vec()));
            }
        }
        (brush.hash(), Arc::new(brush))
    }

    /// Project the chosen paths. A kept original adds an editable line
    /// per chosen stroke, in drawing order, above the original artwork.
    ///
    /// # Errors
    /// An unsupported symmetry or a malformed path, before any document edit.
    pub fn project(
        &self,
        lines: &[Line],
        picked: &[usize],
        keep: bool,
    ) -> Result<Vec<Line>, Invalid> {
        let mut out = lines.to_vec();
        let mut brushes = BTreeMap::new();
        for &index in picked {
            let source = lines.get(index).ok_or(Invalid::Box)?;
            let line = if keep {
                out.push(source.clone());
                out.last_mut().expect("a copy was appended")
            } else {
                &mut out[index]
            };
            if self.to == corners(self.from) {
                continue;
            }
            for copy in line.copies.iter_mut().filter(|copy| **copy != SAME) {
                let map = self.affine.ok_or(Invalid::Symmetry)?;
                *copy = then(then(inverse(map), *copy), map);
            }
            for sample in &mut line.samples {
                sample.at = self.position(sample.at);
                if !sample.at.iter().all(|v| v.is_finite()) {
                    return Err(Invalid::Box);
                }
            }
            if self.scale == 1. && self.turn == 0. && !self.reflected {
                continue;
            }
            let tip = &mut line.tip;
            if self.scale != 1. {
                tip.size = self.size(tip.size);
            }
            tip.angle = self.angle(tip.angle, tip.follow || tip.ribbon);
            if let Some(engine) = &mut line.engine
                && let Some(original) = &engine.brush
            {
                let (hash, brush) = brushes
                    .entry(engine.brush_hash)
                    .or_insert_with(|| self.brush(original));
                engine.brush_hash = *hash;
                engine.brush = Some(Arc::clone(brush));
            }
        }
        Ok(out)
    }
}

/// A new geometry including the source's extra stroke attributes. A
/// duplicated line inherits the corresponding rows in every domain.
#[must_use]
pub fn geometry(base: &Geometry, lines: &[Line], copies: &[usize]) -> Option<Geometry> {
    let mut out = super::to_geometry(lines);
    if out.prims().len() != base.prims().len() + copies.len() {
        return None;
    }
    for (domain, key, data) in base.attributes() {
        if out.attribute(domain, key).is_some() {
            continue;
        }
        let mut extra = data.clone();
        for &index in copies {
            let prim = base.prims().get(index)?;
            let mut duplicate = |row: usize| match &mut extra {
                AttributeData::Int { width, values } => {
                    let w = usize::from(*width);
                    values.extend_from_within(row * w..(row + 1) * w);
                }
                AttributeData::Float { width, values } => {
                    let w = usize::from(*width);
                    values.extend_from_within(row * w..(row + 1) * w);
                }
                AttributeData::Text(values) => values.push(values[row].clone()),
            };
            match domain {
                Domain::Point => base
                    .prim_points(prim)
                    .iter()
                    .for_each(|&i| duplicate(i as usize)),
                Domain::Vertex => {
                    (prim.start..prim.start + prim.count).for_each(|i| duplicate(i as usize))
                }
                Domain::Primitive => duplicate(index),
                Domain::Detail => {}
            }
        }
        out.set_attribute(domain, key, extra).ok()?;
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::brush::Tip;
    use crate::vector::{BrushPicture, figure_engine_line, figure_line, render};
    use sue_model::brush::{Pick, PictureRef};

    fn line() -> Line {
        figure_line(
            &[[10., 10.], [20., 20.]],
            Tip {
                size: 4.,
                ..Tip::default()
            },
            [[0.; 3]; 2],
            true,
        )
    }

    #[test]
    fn symmetry_copies_move_with_the_path_and_rebase_but_cannot_take_perspective() {
        let mut line = line();
        let mirror = [-1., 0., 0., 1., 60., 0.];
        line.copies = vec![SAME, mirror];
        let lines = [line];
        let rect = ink_bounds(&lines, &[0]).unwrap();
        assert_eq!(rect, [8., 8., 52., 22.]);
        // A quarter turn followed by rebasing the cache below.
        let mut quad = corners(rect).map(|[x, y]| [y, -x]);
        let turn = Mapping::new(rect, quad, true).unwrap();
        let mut moved = turn.project(&lines, &[0], false).unwrap();
        rebase(&mut moved, [0, -52]);
        assert_eq!(moved[0].samples[0].at, [10., 42.]);
        assert_eq!(
            copied(&moved[0].copies[1], moved[0].samples[0].at),
            [10., 2.]
        );
        quad[1][1] += 4.;
        let perspective = Mapping::new(rect, quad, true).unwrap();
        assert_eq!(
            perspective.project(&lines, &[0], false),
            Err(Invalid::Symmetry)
        );
        quad.swap(0, 1);
        assert!(Mapping::new(rect, quad, false).is_none());
    }

    #[test]
    fn a_rotated_image_tip_keeps_its_embedded_pixels_and_turns_the_stamp() {
        let mut stroke = figure_engine_line(
            &[[24., 24.]],
            Tip {
                size: 16.,
                ..Tip::default()
            },
            [[0.; 3]; 2],
            true,
        );
        let engine = stroke.engine.as_mut().unwrap();
        let brush = Arc::make_mut(engine.brush.as_mut().unwrap());
        let image = BrushPicture {
            width: 16,
            height: 16,
            rgb: None,
            coverage: (0..256)
                .map(|i| if (6..10).contains(&(i / 16)) { 255 } else { 0 })
                .collect(),
        };
        let hash = image.hash();
        brush.pictures.push((hash, image.clone()));
        brush.preset.engine = EngineKind::Dab;
        brush.preset.tip = TipSource::Images {
            pictures: vec![PictureRef::Hash(hash)],
            pick: Pick::Random,
            keep_colors: false,
        };
        engine.brush_hash = brush.hash();
        let lines = [stroke];
        let rect = ink_bounds(&lines, &[0]).unwrap();
        let quad = corners(rect).map(|[x, y]| [48. - y, x]);
        let moved = Mapping::new(rect, quad, true)
            .unwrap()
            .project(&lines, &[0], false)
            .unwrap();
        let brush = moved[0].engine.as_ref().unwrap().brush.as_ref().unwrap();
        assert_eq!(brush.pictures, [(hash, image)]);
        assert_eq!(brush.preset.value(param::ANGLE), Some(90.));
        let extent = |lines: &[Line]| {
            let raster = render(lines, 48, 48).unwrap();
            let mut bounds = [48_usize, 48, 0, 0];
            for (index, pixel) in raster
                .bytes()
                .unwrap()
                .as_chunks::<4>()
                .0
                .iter()
                .enumerate()
            {
                if pixel[3] > 16 {
                    let [x, y] = [index % 48, index / 48];
                    bounds = [
                        bounds[0].min(x),
                        bounds[1].min(y),
                        bounds[2].max(x + 1),
                        bounds[3].max(y + 1),
                    ];
                }
            }
            assert!(bounds[0] < bounds[2] && bounds[1] < bounds[3]);
            [bounds[2] - bounds[0], bounds[3] - bounds[1]]
        };
        let [w, h] = extent(&lines);
        assert!(w > h);
        let [w, h] = extent(&moved);
        assert!(h > w);
    }

    #[test]
    fn a_direction_driven_tip_turns_only_once_and_shared_brush_data_stays_shared() {
        let stroke = figure_engine_line(
            &[[10., 10.], [20., 20.]],
            Tip {
                follow: true,
                angle: 20.,
                size: 4.,
                ..Tip::default()
            },
            [[0.; 3]; 2],
            true,
        );
        let lines = [stroke.clone(), stroke];
        let rect = ink_bounds(&lines, &[0, 1]).unwrap();
        let quad = corners(rect).map(|[x, y]| [60. - 2. * y, 2. * x]);
        let moved = Mapping::new(rect, quad, true)
            .unwrap()
            .project(&lines, &[0, 1], false)
            .unwrap();
        assert_eq!(moved[0].tip.angle, 20.);
        let first = moved[0].engine.as_ref().unwrap().brush.as_ref().unwrap();
        let second = moved[1].engine.as_ref().unwrap().brush.as_ref().unwrap();
        assert_eq!(first.preset.value(param::ANGLE), Some(20.));
        assert_eq!(first.preset.value(param::SIZE), Some(8.));
        assert!(Arc::ptr_eq(first, second));
    }
}
