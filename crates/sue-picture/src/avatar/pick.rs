//! Hit tests use the same triangles as the player. A pose can overlap
//! itself, so walk front to back and return every painted candidate.
use super::{Pose, Studio, model::Part};
use sue_core::EntityId;
type Point = [f32; 2];

fn sub([x, y]: Point, [a, b]: Point) -> Point {
    [x - a, y - b]
}
fn cross([x, y]: Point, [a, b]: Point) -> f32 {
    x * b - y * a
}
fn map(part: &Part, from: &[Point], to: &[Point], p: Point) -> Option<Point> {
    for triangle in part.triangles.iter().rev() {
        let [a, b, c] = triangle.map(|i| from[usize::from(i)]);
        let ab = sub(b, a);
        let ac = sub(c, a);
        let ap = sub(p, a);
        let area = cross(ab, ac);
        if area.abs() < 1e-8 {
            continue;
        }
        let u = cross(ap, ac) / area;
        let v = cross(ab, ap) / area;
        if u >= -0.00001 && v >= -0.00001 && u + v <= 1.00001 {
            let [i, j, k] = triangle.map(|i| to[usize::from(i)]);
            return Some(std::array::from_fn(|n| {
                i[n] + (j[n] - i[n]) * u + (k[n] - i[n]) * v
            }));
        }
    }
    None
}

impl Studio {
    /// Locate the original ink under a point on the deformed drawing.
    #[must_use]
    pub fn rest(&self, index: usize, pose: Pose, point: Point) -> Option<Point> {
        let part = self.mesh(index)?;
        let (positions, _) = self.posed(index, pose)?;
        map(part, &positions, &part.vertices, point)
    }
    /// Track a point from the source drawing through the current deformation.
    #[must_use]
    pub fn project(&self, index: usize, pose: Pose, point: Point) -> Option<Point> {
        let part = self.mesh(index)?;
        let (positions, _) = self.posed(index, pose)?;
        map(part, &part.vertices, &positions, point)
    }
    fn hit(&self, index: usize, pose: Pose, point: Point) -> Option<f32> {
        let part = self.mesh(index)?;
        let (positions, opacity) = self.posed(index, pose)?;
        if opacity <= 0.001 {
            return None;
        }
        let [u, v] = map(part, &positions, &part.uvs, point)?;
        let texture = &self.textures[index];
        let [w, h] = texture.size;
        let x = (u * w as f32).floor() as u32;
        let y = (v * h as f32).floor() as u32;
        if x >= w || y >= h {
            return None;
        }
        let a = opacity * f32::from(texture.rgba[((y * w + x) * 4 + 3) as usize]) / 255.;
        if let Some(clip) = part.clip_to {
            return Some(a * self.hit(clip, pose, point)?);
        }
        Some(a)
    }
    /// Painted layers under the cursor, front to back. Repeated clicks can
    /// reach overlapping hair, eyes and other details without hiding layers.
    #[must_use]
    pub fn hits(&self, pose: Pose, point: Point) -> Vec<EntityId> {
        self.parts()
            .iter()
            .enumerate()
            .rev()
            .filter_map(|(i, info)| (self.hit(i, pose, point)? > 0.02).then_some(info.layer))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::avatar::{Channel, Rig, tests::portrait};
    #[test]
    fn posed_pixel_hits_the_iris_and_then_the_eye_and_face() {
        let (arena, page, layers) = portrait();
        let rig = Rig::suggest(&arena, page);
        let studio = Studio::capture(&arena, page, &rig).unwrap();
        for yaw in [-22., 0., 16.] {
            let pose = Pose::default().with(Channel::HeadYaw, yaw);
            let p = [15., 19.];
            let q = studio.project(4, pose, p).unwrap();
            let back = studio.rest(4, pose, q).unwrap();
            assert!((back[0] - p[0]).hypot(back[1] - p[1]) < 0.001);
            assert_eq!(
                &studio.hits(pose, q)[..3],
                &[layers[4], layers[3], layers[2]]
            );
            assert!(
                !studio
                    .hits(pose.with(Channel::BlinkL, 1.), q)
                    .contains(&layers[4])
            );
        }
    }
}
