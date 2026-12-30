//! Where every visible point goes by the next frame.
//!
//! A drawing is a sheet: its point is found again on the sheet of the
//! next frame, even when another drawing shows there. A model's point is
//! found on the triangle under it, in the pose of the next frame. Ink
//! outside the surface goes with the surface beside it.

use super::super::mapping::{LayerMap, inside};
use super::super::{Shot, model, plane::Projection};
use super::{EntityId, Seen, in_bands};
use crate::doc;
use crate::three::{self, Shape, near::Cut};

/// How far from its surface an outline can be.
const REACH: u8 = 48;

enum Path {
    Sheet(Projection, Projection),
    /// How far each pixel of the model's own image moves.
    Model(Vec<[f32; 2]>),
}

/// How far each pixel of the camera's image moves. None when nothing
/// does.
pub(super) fn vectors(shot: &Shot<'_>, next: &Shot<'_>, seen: &Seen) -> Option<Vec<[f32; 2]>> {
    if shot.frame == next.frame {
        return None;
    }
    let size = shot.size;
    let width = size[0] as usize;
    let mut out = vec![[0.; 2]; seen.owner.len()];
    let mut shown = vec![false; seen.sources.len() + 1];
    for owner in &seen.owner {
        shown[*owner as usize] = true;
    }
    for (index, &id) in seen.sources.iter().enumerate() {
        let owner = index as u32 + 1;
        if !shown[index + 1] {
            continue;
        }
        let Some((path, from, to)) = path(shot, next, id) else {
            continue;
        };
        in_bands(&mut out, width, |first, band| {
            for (at, vector) in band.iter_mut().enumerate() {
                let at = first * width + at;
                if seen.owner[at] != owner {
                    continue;
                }
                let point = [(at % width) as f32 + 0.5, (at / width) as f32 + 0.5];
                let end = match &path {
                    Path::Sheet(before, after) => before
                        .project(point)
                        .and_then(|(uv, _)| to.forward(from.at(uv)))
                        .and_then(|uv| after.screen(uv)),
                    Path::Model(moved) => {
                        let on = from.local(from.at(point));
                        inside(on, size)
                            .then(|| moved[on[1] as usize * width + on[0] as usize])
                            .and_then(|[dx, dy]| to.forward(to.picture([on[0] + dx, on[1] + dy])))
                    }
                };
                if let Some(end) = end.filter(|end| end.iter().all(|n| n.is_finite())) {
                    *vector = [end[0] - point[0], end[1] - point[1]];
                }
            }
        });
    }
    Some(out)
}

fn path(shot: &Shot<'_>, next: &Shot<'_>, id: EntityId) -> Option<(Path, LayerMap, LayerMap)> {
    let arena = shot.arena;
    let outside = doc::folders_around(arena, shot.world);
    let (a, b) = (shot.local_frame(&outside), next.local_frame(&outside));
    let from = LayerMap::new(arena, id, a.as_ref().or(shot.frame))?;
    let to = LayerMap::new(arena, id, b.as_ref().or(next.frame))?;
    let path = if three::is_3d(arena, id) {
        Path::Model(surface(shot, next, id)?)
    } else {
        Path::Sheet(shot.plane(id)?, next.plane(id)?)
    };
    Some((path, from, to))
}

/// The corners of a model's triangles as the camera of `shot` sees them.
fn corners(shot: &Shot<'_>, id: EntityId) -> Option<(Vec<[f32; 3]>, Vec<u32>)> {
    let entity = shot.arena.get_by_id(id).ok()?;
    let (shape, _) = model::placed(shot.arena, entity, shot.frame, &shot.place(id)?)?;
    let (positions, faces) = match &shape {
        Shape::Flat(mesh, _) => (mesh.positions(), mesh.indices()),
        Shape::Surface(surface, _) => (surface.positions.as_slice(), surface.indices.as_slice()),
    };
    let see = |point: &[f32; 3]| shot.camera.see(*point).1;
    Some((positions.iter().map(see).collect(), faces.to_vec()))
}

fn surface(shot: &Shot<'_>, next: &Shot<'_>, id: EntityId) -> Option<Vec<[f32; 2]>> {
    let (before, faces) = corners(shot, id)?;
    let (after, same) = corners(next, id)?;
    if faces != same || before.len() != after.len() {
        return None;
    }
    let [width, height] = shot.size.map(|n| n as usize);
    let known = before.len() as u32;
    // The part of the canvas under each triangle that is in view.
    let faces: Vec<_> = faces
        .as_chunks::<3>()
        .0
        .iter()
        .filter(|face| face.iter().all(|&corner| corner < known))
        .filter_map(|face| {
            let cut = Cut::seen(face.map(|corner| before[corner as usize]))?;
            let [left, top, right, bottom] = cut.bounds(&shot.camera);
            let clip = |low: f32, high: f32, most: usize| {
                let low = (low - 0.5).ceil().max(0.) as usize;
                let high = ((high - 0.5).floor() + 1.).max(0.) as usize;
                low..high.min(most)
            };
            let (x, y) = (clip(left, right, width), clip(top, bottom, height));
            (!x.is_empty() && !y.is_empty()).then_some((*face, cut, x, y))
        })
        .collect();
    let (camera, moved_camera) = (&shot.camera, &next.camera);
    // The distance, how far off the surface it was taken, and the motion.
    let mut found = vec![(f32::INFINITY, u8::MAX, [0.; 2]); width * height];
    in_bands(&mut found, width, |first, band| {
        let rows = first..first + band.len() / width;
        for (face, cut, x, y) in &faces {
            for row in y.start.max(rows.start)..y.end.min(rows.end) {
                for col in x.clone() {
                    let point = [col as f32 + 0.5, row as f32 + 0.5];
                    let slot = &mut band[(row - first) * width + col];
                    let Some((depth, weights)) = cut.at(camera, point) else {
                        continue;
                    };
                    if depth >= slot.0 {
                        continue;
                    }
                    let mut end = [0.; 3];
                    for (corner, weight) in face.iter().zip(weights) {
                        for (sum, value) in end.iter_mut().zip(after[*corner as usize]) {
                            *sum += value * weight;
                        }
                    }
                    let [ex, ey, z] = moved_camera.screen(end);
                    let moved = if z > three::near::NEAR {
                        [ex - point[0], ey - point[1]]
                    } else {
                        // It goes behind the camera.
                        [0.; 2]
                    };
                    *slot = (depth, 0, moved);
                }
            }
        }
    });
    // Out from the surface, down and right first, then back.
    let spread = |found: &mut Vec<(f32, u8, [f32; 2])>, at: usize, from: Option<usize>| {
        if let Some((_, off, moved)) = from.map(|from| found[from])
            && off < REACH
            && off + 1 < found[at].1
        {
            found[at] = (f32::INFINITY, off + 1, moved);
        }
    };
    for at in 0..found.len() {
        spread(&mut found, at, (at % width > 0).then(|| at - 1));
        spread(&mut found, at, at.checked_sub(width));
    }
    for at in (0..found.len()).rev() {
        spread(&mut found, at, (at % width + 1 < width).then_some(at + 1));
        spread(
            &mut found,
            at,
            Some(at + width).filter(|n| *n < width * height),
        );
    }
    Some(found.into_iter().map(|(_, _, moved)| moved).collect())
}
