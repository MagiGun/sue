//! One projected rig serves picking and drawing. Coordinates are layer
//! pixels: camera projection and canvas transforms each happen once.
//! Interaction tolerances are in points, independent of document zoom.

use egui::{Pos2, Rect, Vec2, pos2, vec2};

use super::FigureSight;
use crate::canvas::overlays::segment_distance;
use crate::figure;

fn distance(p: Pos2, a: Pos2, b: Pos2) -> f32 {
    segment_distance([p.x, p.y], [a.x, a.y], [b.x, b.y])
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Hit {
    Part(usize),
    Ring(usize, [f32; 3]),
    Tangent(usize, [f32; 3]),
    Arrow(usize, [f32; 3]),
    Swivel,
}

pub(super) struct Bone {
    pub index: usize,
    pub name: &'static str,
    pub points: [Pos2; 2],
    depth: [f32; 2],
    radius: [f32; 2],
    pub behind: bool,
}

impl Bone {
    /// Signed depth and distance from the projected bone at its nearest point.
    fn at(&self, p: Pos2) -> (f32, f32, f32) {
        let [a, b] = self.points;
        let ab = b - a;
        let t = ((p - a).dot(ab) / ab.length_sq().max(1e-6)).clamp(0.0, 1.0);
        let mix = |[a, b]: [f32; 2]| a + (b - a) * t;
        (p.distance(a + ab * t), mix(self.depth), mix(self.radius))
    }
}

pub(super) struct Ring {
    pub axis: usize,
    pub points: Vec<Pos2>,
    pub handle: Pos2,
    center: Pos2,
    radius: f32,
    orientation: f32,
}

impl Ring {
    fn new(
        axis: usize,
        mut points: Vec<Pos2>,
        center: Pos2,
        zoom: f32,
        touch: bool,
    ) -> Option<Self> {
        if points.len() < 4 {
            return None;
        }
        let outer = points
            .iter()
            .map(|p| p.distance(center))
            .fold(0.0, f32::max);
        if !outer.is_finite() || outer < 0.001 {
            return None;
        }
        let radius = (outer * zoom).clamp(if touch { 36.0 } else { 22.0 }, 92.0) / zoom;
        for p in &mut points {
            *p = center + (*p - center) * (radius / outer);
        }
        // Projected ellipse area divided by circle area. Its sign gives
        // the direction of positive rotation, its size tells us when a
        // radial drag would be degenerate (a side-on ring).
        let area = points
            .windows(2)
            .map(|pair| {
                let (a, b) = (pair[0] - center, pair[1] - center);
                a.x * b.y - a.y * b.x
            })
            .sum::<f32>()
            * 0.5;
        let orientation = area / (std::f32::consts::PI * radius * radius);
        Some(Self {
            axis,
            handle: points[0],
            points,
            center,
            radius,
            orientation,
        })
    }

    fn distance(&self, p: Pos2) -> f32 {
        self.points
            .windows(2)
            .map(|pair| distance(p, pair[0], pair[1]))
            .fold(f32::INFINITY, f32::min)
    }

    fn grab(&self, p: Pos2) -> Hit {
        if self.orientation.abs() >= 0.2 {
            return Hit::Ring(
                self.axis,
                [self.center.x, self.center.y, self.orientation.signum()],
            );
        }
        // A side-on ring projects to a line. Drag along its tangent,
        // keeping the tangent fixed throughout the drag. At the very
        // end of the line choose a nearby non-degenerate segment.
        let mut best = (f32::INFINITY, Vec2::X);
        for pair in self.points.windows(2) {
            let tangent = pair[1] - pair[0];
            if tangent.length() < self.radius * 0.04 {
                continue;
            }
            let distance = (pair[0] + tangent * 0.5).distance(p);
            if distance < best.0 {
                best = (distance, tangent.normalized());
            }
        }
        Hit::Tangent(
            self.axis,
            [best.1.x, best.1.y, 1.0_f32.to_degrees() / self.radius],
        )
    }
}

pub(super) struct Arrow {
    pub axis: usize,
    pub points: [Pos2; 2],
    start: [f32; 3],
}

pub(super) struct Rig {
    pub bones: Vec<Bone>,
    pub rings: Vec<Ring>,
    pub arrows: Vec<Arrow>,
    /// Hinge, control, limb.
    pub swivel: Option<(Pos2, Pos2, [usize; 3])>,
    pub chosen: Option<usize>,
    /// The current local angles, shared with the numeric pose controls.
    pub angles: Option<[f32; 3]>,
    pub ranges: Option<figure::Limits>,
    pub touch: bool,
    zoom: f32,
}

impl Rig {
    pub fn new(
        sight: &FigureSight,
        chosen: Option<usize>,
        zoom: f32,
        touch: bool,
        bounds: Rect,
    ) -> Self {
        let zoom = zoom.max(0.01);
        let project = |p| {
            sight
                .lens
                .project(p)
                .map(|[x, y]| pos2(x, y))
                .filter(|p| p.is_finite())
        };
        let (body, pose) = (&sight.body, &sight.pose);
        let joints = body.joints();
        let hand = |id: usize| {
            (body.kind == figure::Kind::Body && (21..51).contains(&id)).then(|| (id - 21) / 15)
        };
        let placed = figure::bones(pose, body);
        // Don't let hidden fingers compete with the hand controller. A
        // selected finger always opens its hand, even at a small zoom.
        let opened = chosen.and_then(|id| {
            if let Some(side) = hand(id) {
                return Some(side);
            }
            let side = match id {
                7 => 0,
                10 => 1,
                _ => return None,
            };
            let (a, b) = placed.get(id)?;
            let length = project(*a)?.distance(project(*b)?) * zoom;
            (length >= if touch { 40.0 } else { 24.0 }).then_some(side)
        });
        let depth =
            |[x, y, z]: [f32; 3]| x * sight.front[0] + y * sight.front[1] + z * sight.front[2];
        let mut bones: Vec<_> = placed
            .iter()
            .zip(&joints)
            .enumerate()
            .filter_map(|(index, (&(a, b), joint))| {
                if joint.name.is_empty() || hand(index).is_some_and(|h| Some(h) != opened) {
                    return None;
                }
                let points = [project(a)?, project(b)?];
                let radius = [0, 1].map(|end| {
                    let half = [joint.start, joint.end][end];
                    let thickness = half[0].max(half[1]);
                    let outer = [0, 1, 2].map(|i| [a, b][end][i] + sight.right[i] * thickness);
                    project(outer).map_or(0.0, |p| p.distance(points[end]))
                });
                Some(Bone {
                    index,
                    name: joint.name,
                    points,
                    radius,
                    depth: [depth(a), depth(b)],
                    behind: false,
                })
            })
            .collect();
        // Fade controls genuinely behind a nearer limb, while keeping them
        // in the list of candidates accessible via the overlap button.
        let epsilon = body.frame().1 * body.place.scale * 0.025;
        // Imported skeletons can contain thousands of helpers. Limit
        // pairwise fading to figures with a human-sized skeleton.
        let fade = if bones.len() <= 96 { bones.len() } else { 0 };
        for i in 0..fade {
            let bone = &bones[i];
            let hidden = bones.iter().any(|other| {
                if other.index == bone.index || joints[bone.index].parent == Some(other.index) {
                    return false;
                }
                let (distance, front, radius) = other.at(bone.points[0]);
                distance < radius * 0.8 && front > bone.depth[0] + epsilon
            });
            bones[i].behind = hidden;
        }
        let chosen = chosen.filter(|id| bones.iter().any(|bone| bone.index == *id));
        let mut rig = Self {
            bones,
            chosen,
            angles: chosen.and_then(|id| pose.0.get(id).copied()),
            // Body fingers use hand-space bounds. Imported rigs have
            // generic stops only when explicitly enabled on the model.
            ranges: chosen
                .filter(|&id| {
                    hand(id).is_none() && (body.kind != figure::Kind::Imported || body.limits)
                })
                .map(|id| figure::limits(body, id)),
            zoom,
            touch,
            rings: Vec::new(),
            arrows: Vec::new(),
            swivel: None,
        };
        let Some(joint) = chosen else { return rig };
        let Some(center) = project(placed[joint].0) else {
            return rig;
        };
        if let Some(rings) = figure::rings(pose, body, joint) {
            for (axis, ring) in rings.into_iter().enumerate() {
                let Some(points) = ring.into_iter().map(project).collect::<Option<Vec<_>>>() else {
                    continue;
                };
                if let Some(ring) = Ring::new(axis, points, center, zoom, touch) {
                    rig.rings.push(ring);
                }
            }
        }
        if let Some(arrows) = figure::arrows(pose, body, joint) {
            for (axis, [from, to]) in arrows.into_iter().enumerate() {
                let (Some(a), Some(b)) = (project(from), project(to)) else {
                    continue;
                };
                let line = b - a;
                if line.length() * zoom < 3.0 {
                    continue;
                }
                let along = line.normalized();
                let start = center
                    + along
                        * a.distance(center)
                            .max(if touch { 40.0 } else { 25.0 } / zoom);
                let end = start + along * line.length().max(if touch { 26.0 } else { 16.0 } / zoom);
                rig.arrows.push(Arrow {
                    axis,
                    points: [start, end],
                    start: from,
                });
            }
        }
        if let Some(limb) = figure::limb_of(body, joint)
            && let Some(hinge) = project(placed[limb[1]].0)
        {
            // Prefer the outer side of the arm or leg and keep the red
            // hinge control clear of projected bones and the axis rings.
            let radius = rig.rings.iter().map(|r| r.radius).fold(0.0, f32::max);
            let offset = (if touch { 41.0 } else { 28.0 } / zoom)
                .max(radius - hinge.distance(center) + if touch { 22.0 } else { 15.0 } / zoom);
            let options = (0..12).map(|i| {
                let (sin, cos) = (std::f32::consts::TAU * i as f32 / 12.0).sin_cos();
                hinge + vec2(cos, sin) * offset
            });
            if let Some(knob) = rig.clearest(options, bounds) {
                rig.swivel = Some((hinge, knob, limb));
            }
        }
        for i in 0..rig.rings.len() {
            let options = rig.rings[i].points.iter().copied().step_by(2);
            if let Some(p) = rig.clearest(options, bounds) {
                rig.rings[i].handle = p;
            }
        }
        rig
    }

    fn clearest(&self, points: impl Iterator<Item = Pos2>, bounds: Rect) -> Option<Pos2> {
        let score = |p: Pos2| {
            let mut space = self
                .bones
                .iter()
                .map(|bone| bone.at(p).0)
                .fold(f32::INFINITY, f32::min);
            for ring in &self.rings {
                space = space.min(p.distance(ring.handle));
            }
            if let Some((_, knob, _)) = self.swivel {
                space = space.min(p.distance(knob));
            }
            for arrow in &self.arrows {
                space = space.min(p.distance(arrow.points[1]));
            }
            if bounds.shrink(12.0 / self.zoom).contains(p) {
                space
            } else {
                space * 0.05
            }
        };
        points
            .map(|p| (p, score(p)))
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(p, _)| p)
    }

    /// All the parts under one contact. Favor an exact visible joint
    /// center over a nearby bone, then the nearest exposed limb. Keep
    /// foreshortened parts available even when their centers coincide.
    pub fn parts(&self, p: Pos2) -> Vec<usize> {
        let mut candidates: Vec<_> = self
            .bones
            .iter()
            .filter_map(|bone| {
                let (distance, front, radius) = bone.at(p);
                let gap = distance * self.zoom;
                let reach = if self.touch { 22.0 } else { 14.0 };
                let joint = p.distance(bone.points[0]) * self.zoom;
                let target = joint < if self.touch { 11.0 } else { 6.0 };
                let inside = gap <= radius * self.zoom + 1.5;
                if gap > reach && !inside {
                    return None;
                }
                let score = if target { joint } else { gap };
                Some((bone.index, !target, !inside, bone.behind, score, front))
            })
            .collect();
        candidates.sort_by(|a, b| {
            (a.1, a.2, a.3)
                .cmp(&(b.1, b.2, b.3))
                .then_with(|| (a.4 * 0.5).round().total_cmp(&(b.4 * 0.5).round()))
                .then_with(|| b.5.total_cmp(&a.5))
                .then_with(|| a.4.total_cmp(&b.4))
        });
        candidates.into_iter().map(|entry| entry.0).collect()
    }

    pub fn hit(&self, p: Pos2) -> Option<Hit> {
        let reach = if self.touch { 13.0 } else { 7.0 } / self.zoom;
        let knob = if self.touch { 17.0 } else { 10.0 } / self.zoom;
        // A deliberately cycled, occluded joint can still be grabbed.
        if let Some(id) = self.chosen
            && let Some(bone) = self.bones.iter().find(|bone| bone.index == id)
            && p.distance(bone.points[0]) <= reach * 0.8
        {
            return Some(Hit::Part(id));
        }
        if self
            .swivel
            .is_some_and(|(_, center, _)| p.distance(center) <= knob)
        {
            return Some(Hit::Swivel);
        }
        let part = self.parts(p).first().copied();
        if let Some(id) = part
            && let Some(bone) = self.bones.iter().find(|bone| bone.index == id)
            && p.distance(bone.points[0])
                <= if self.chosen == Some(id) {
                    knob
                } else {
                    reach * 0.8
                }
        {
            return Some(Hit::Part(id));
        }
        if let Some(ring) = self
            .rings
            .iter()
            .filter(|r| r.handle.distance(p) <= knob)
            .min_by(|a, b| a.handle.distance(p).total_cmp(&b.handle.distance(p)))
        {
            return Some(ring.grab(p));
        }
        if let Some(arrow) = self.arrows.iter().find(|arrow| {
            let [a, b] = arrow.points;
            distance(p, a, b) <= reach
        }) {
            return Some(Hit::Arrow(arrow.axis, arrow.start));
        }
        if let Some((ring, _)) = self
            .rings
            .iter()
            .map(|ring| (ring, ring.distance(p)))
            .filter(|(ring, gap)| *gap <= reach && p.distance(ring.center) > knob)
            .min_by(|a, b| a.1.total_cmp(&b.1))
        {
            return Some(ring.grab(p));
        }
        part.map(Hit::Part)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body() -> FigureSight {
        let body = figure::Body::default();
        let view = crate::three::View3D {
            yaw: 0.0,
            pitch: 0.0,
            ..Default::default()
        };
        FigureSight {
            model: sue_core::EntityId::new(),
            pose: body.standing(),
            lens: crate::three::Camera::new(&view, [768, 1024], body.frame()),
            body,
            front: [0.0, 0.0, 1.0],
            right: [1.0, 0.0, 0.0],
            offset: [0.0; 2],
            editable: true,
        }
    }

    #[test]
    fn selected_joint_readout_distinguishes_axis_ranges_and_locked_turns() {
        let _language = sue_lang::scope(sue_lang::ENGLISH);
        let mut model = body();
        model.pose.0[6][0] = -42.25;
        let elbow = Rig::new(&model, Some(6), 1., false, Rect::EVERYTHING);
        let x = Some(Hit::Ring(0, [0.; 3]));
        let z = Some(Hit::Tangent(2, [0.; 3]));
        let caption = elbow.caption(x, true).unwrap();
        assert!(
            caption.contains("-42.2") && caption.contains("-155"),
            "{caption}"
        );
        assert!(elbow.caption(z, true).unwrap().contains("locked"));
        assert!(!elbow.caption(z, false).unwrap().contains("locked"));
        assert!(!elbow.caption(x, false).unwrap().contains("-155"));
        let idle = elbow.caption(None, true).unwrap();
        for letter in ["X", "Y", "Z"] {
            assert!(idle.contains(letter), "{idle}");
        }
        let finger = Rig::new(&model, Some(21), 1., true, Rect::EVERYTHING);
        assert!(finger.ranges.is_none());
    }

    #[test]
    fn an_imported_ring_shows_only_the_stops_enabled_on_its_model() {
        let _language = sue_lang::scope(sue_lang::ENGLISH);
        let bytes = crate::model3d::sample::post_gltf();
        let imported = crate::model3d::import(bytes, "Post", "gltf", &|_| None).unwrap();
        let mut sight = body();
        sight.body = figure::Body::of(&imported);
        sight.pose = figure::Pose::of(&imported);
        sight.lens = crate::three::Camera::new(
            &crate::three::figure_view(sight.body.kind),
            [768, 1024],
            sight.body.frame(),
        );
        let x = Some(Hit::Ring(0, [0.; 3]));
        let free = Rig::new(&sight, Some(1), 1., false, Rect::EVERYTHING);
        assert!(free.ranges.is_none());
        let label = free.caption(x, sight.body.limits_enabled(true)).unwrap();
        assert!(!label.contains("-120"), "{label}");
        sight.body.limits = true;
        let stopped = Rig::new(&sight, Some(1), 1., false, Rect::EVERYTHING);
        let label = stopped
            .caption(x, sight.body.limits_enabled(false))
            .unwrap();
        assert!(label.contains("-120"), "{label}");
    }

    #[test]
    fn hidden_fingers_do_not_steal_picks_and_center_drags_survive_small_zooms() {
        let sight = body();
        for (zoom, touch) in [(1.0, false), (0.12, true)] {
            let plain = Rig::new(&sight, None, zoom, touch, Rect::EVERYTHING);
            assert!(
                plain
                    .bones
                    .iter()
                    .all(|bone| !bone.name.is_empty() && !(21..51).contains(&bone.index))
            );
            let hand = plain
                .bones
                .iter()
                .find(|bone| bone.index == 7)
                .unwrap()
                .points[0];
            let rig = Rig::new(&sight, Some(7), zoom, touch, Rect::EVERYTHING);
            assert_eq!(rig.hit(hand), Some(Hit::Part(7)));
            assert_eq!(rig.rings.len(), 3);
            assert!(
                rig.rings
                    .iter()
                    .all(|ring| ring.radius * zoom >= if touch { 35.9 } else { 21.9 })
            );
            let (_, knob, limb) = rig.swivel.unwrap();
            assert_eq!(limb, [5, 6, 7]);
            assert_eq!(rig.hit(knob), Some(Hit::Swivel));
        }
    }

    #[test]
    fn an_edge_on_ring_has_a_nonzero_drag_direction() {
        let points = (0..=48)
            .map(|i| pos2((i as f32 * std::f32::consts::TAU / 48.0).cos() * 32.0, 0.0))
            .collect();
        let ring = Ring::new(0, points, Pos2::ZERO, 1.0, false).unwrap();
        let Hit::Tangent(0, [x, y, speed]) = ring.grab(pos2(18.0, 0.0)) else {
            panic!("a side-on ring should not use a polar angle");
        };
        assert!(x.abs() > 0.9 && y.abs() < 0.01 && speed > 0.0);
    }

    #[test]
    fn overlapping_parts_choose_the_front_limb_then_allow_the_hidden_one() {
        let bone = |index, depth, behind| Bone {
            index,
            name: "limb",
            points: [pos2(20.0, 40.0), pos2(20.0, 100.0)],
            depth: [depth; 2],
            radius: [7.0; 2],
            behind,
        };
        let mut rig = Rig {
            bones: vec![bone(6, -1.0, true), bone(9, 1.0, false)],
            rings: Vec::new(),
            arrows: Vec::new(),
            swivel: None,
            chosen: None,
            angles: None,
            ranges: None,
            touch: true,
            zoom: 1.0,
        };
        let elbow = pos2(20.0, 40.0);
        assert_eq!(rig.parts(elbow), [9, 6]);
        assert_eq!(rig.hit(elbow), Some(Hit::Part(9)));
        rig.chosen = Some(6);
        assert_eq!(rig.hit(elbow), Some(Hit::Part(6)));
        assert_eq!(rig.hit(pos2(40.0, 70.0)), Some(Hit::Part(9)));
        rig.touch = false;
        assert_eq!(rig.hit(pos2(40.0, 70.0)), None);
    }
}
