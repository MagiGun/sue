//! Pose corrections sit on small, overlapping patches of rest skin.
//! Never select by proximity after posing: a hand against the shoulder
//! and the next finger in a fist may be closer than the joint's own skin.

use super::{Mat3, Shaped, dot, smoothstep, sub3, unit};
use crate::figure::{Joint, Kind, apply, human::at};

type Point = [f32; 3];

#[derive(Clone, Copy)]
enum Form {
    ElbowOrKnee,
    Knuckle,
    Cap { side: f32 },
}

struct Sample {
    index: u32,
    weight: f32,
    radius: f32,
}

pub(crate) struct Patch {
    joint: usize,
    parent: usize,
    form: Form,
    skin: Vec<Sample>,
}

/// Select the skin once per build, using the shaped lengths, thicknesses
/// and weights. Each sample has a smooth falloff into unaffected skin.
pub(crate) fn patches(
    kind: Kind,
    joints: &[Joint],
    ends: &[[Point; 2]],
    points: &[Point],
    weights: &[[(u16, f32); 4]],
) -> Vec<Patch> {
    let mut patches = Vec::new();
    let mut add = |joint: usize, form| {
        let Some(parent) = joints[joint].parent else {
            return;
        };
        let center = ends[joint][0];
        let thickness = joints[joint].start[0].max(1e-6);
        let bone = joints[joint].bone;
        let reach = dot(bone, bone).sqrt().max(thickness);
        let radius = match form {
            Form::Cap { .. } => thickness * 2.6,
            Form::ElbowOrKnee => reach * 0.6,
            Form::Knuckle => (thickness * 2.4).min(reach * 0.93),
        };
        let palm = joints[parent].parent.is_none()
            || (kind == Kind::Body && at::ARMS.iter().any(|arm| parent == arm[2]));
        let mut skin = Vec::new();
        for (index, (&point, influences)) in points.iter().zip(weights).enumerate() {
            let from = sub3(point, center);
            let distance = dot(from, from);
            if distance >= radius * radius {
                continue;
            }
            let weight = |id| {
                influences
                    .iter()
                    .filter(|(bone, _)| usize::from(*bone) == id)
                    .map(|(_, w)| w)
                    .sum::<f32>()
            };
            let distance = distance.sqrt();
            let near = 1.0 - smoothstep(0.45 * radius, radius, distance);
            let share = near
                * match form {
                    Form::Cap { side } => {
                        // Keep the neck and inside of the armpit free.
                        let lateral = smoothstep(-1.25, 0.1, side * from[0] / thickness);
                        let outward = smoothstep(-1.8, -0.2, from[1] / thickness);
                        lateral * outward * smoothstep(0.03, 0.5, weight(joint))
                    }
                    Form::ElbowOrKnee => smoothstep(0.25, 0.75, weight(joint) + weight(parent)),
                    Form::Knuckle => {
                        // A shared palm alone never selects a neighboring digit.
                        let above = if palm { 0. } else { weight(parent) };
                        smoothstep(0.02, 0.55, weight(joint) + above)
                    }
                };
            if share > 0. {
                skin.push(Sample {
                    index: index as u32,
                    weight: share,
                    radius: distance,
                });
            }
        }
        patches.push(Patch {
            joint,
            parent,
            form,
            skin,
        });
    };
    if kind == Kind::Body {
        for (side, sign) in [1., -1.].into_iter().enumerate() {
            for chain in [at::ARMS[side], at::LEGS[side]] {
                add(chain[0], Form::Cap { side: sign });
                add(chain[1], Form::ElbowOrKnee);
            }
            for joint in at::FINGERS[side]..at::FINGERS[side] + 15 {
                add(joint, Form::Knuckle);
            }
        }
    } else if kind == Kind::Hand {
        for joint in 1..16 {
            add(joint, Form::Knuckle);
        }
    }
    patches
}

impl Patch {
    pub(super) fn apply(
        &self,
        points: &mut [Point],
        placed: &[(Point, Mat3)],
        shaped: &Shaped,
        size: f32,
    ) {
        let (center, turn) = placed[self.joint];
        let (above, parent) = placed[self.parent];
        let joint = &shaped.joints[self.joint];
        let thickness = joint.start[0] * size;
        let down = unit(apply(&turn, joint.bone));
        if let Form::Cap { .. } = self.form {
            // A high arm or thigh compresses the blended deltoid or hip.
            // Return part of its lost radius, bounded by the shaped limb's
            // thickness. Leave the full radius of rigid skin untouched.
            let elevation = dot(down, apply(&parent, [0., 1., 0.]));
            let strength = 0.72 * smoothstep(-0.45, 0.65, elevation);
            if strength <= 0. {
                return;
            }
            for sample in &self.skin {
                let p = &mut points[sample.index as usize];
                let delta = sub3(*p, center);
                let radius = dot(delta, delta).sqrt();
                let loss = (sample.radius * size - radius).clamp(0., 0.38 * thickness);
                let gain = strength * sample.weight * loss / radius.max(0.45 * thickness).max(1e-8);
                *p = [0, 1, 2].map(|k| p[k] + delta[k] * gain);
            }
            return;
        }
        let (before, factor) = match self.form {
            Form::Knuckle => (unit(apply(&parent, joint.bone)), 0.36),
            _ => (unit(sub3(center, above)), 0.5),
        };
        let half_cos = ((1. + dot(before, down)).clamp(0., 2.) * 0.5).sqrt();
        let bend = sub3(before, down);
        if dot(bend, bend) < 1e-6 {
            return;
        }
        let outside = unit(bend);
        let push = factor * thickness * (1. - half_cos) * smoothstep(0.01, 0.06, dot(bend, bend));
        for sample in &self.skin {
            let point = &mut points[sample.index as usize];
            let delta = sub3(*point, center);
            let facing = dot(delta, outside) / dot(delta, delta).sqrt().max(1e-8);
            let amount = sample.weight * push * smoothstep(0., 0.7, facing);
            *point = [0, 1, 2].map(|k| point[k] + outside[k] * amount);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::figure::{Body, Pose, human, skin, surface};

    fn length(v: Point) -> f32 {
        dot(v, v).sqrt()
    }

    #[test]
    fn lifting_an_arm_or_thigh_restores_radius_only_inside_its_own_cap() {
        let body = Body::default();
        let shaped = human::shaped(&body);
        for (joint, turn) in [
            (5, [0., 0., 145.]),
            (8, [0., 0., -145.]),
            (11, [-115., 0., 0.]),
        ] {
            let mut pose = Pose::rest();
            pose.0[joint] = turn;
            let placed = human::posed(&pose, &shaped, &body);
            let before = skin::blended(&shaped, &pose, &placed, 1.);
            let after = skin::skinned(&shaped, &pose, &placed, 1.);
            let patch = shaped.patches.iter().find(|p| p.joint == joint).unwrap();
            let mut recovered = 0.;
            for sample in &patch.skin {
                let index = sample.index as usize;
                let radius = |point| length(sub3(point, placed[joint].0));
                let a = radius(before[index]);
                let b = radius(after[index]);
                assert!(b + 1e-5 >= a && b <= sample.radius.max(a) + 1e-5);
                recovered += b - a;
            }
            assert!(recovered > 0.001, "joint {joint} recovered {recovered}");
            for (i, p) in before.iter().enumerate() {
                if shaped.skin[i][0].0 == at::HEAD as u16 {
                    assert_eq!(*p, after[i], "head skin moved with joint {joint}");
                }
            }
        }
    }

    #[test]
    fn knuckles_round_outward_without_disturbing_the_next_digit() {
        let body = Body {
            kind: Kind::Hand,
            ..Body::default()
        };
        let shaped = human::shaped(&body);
        let mut pose = Pose(vec![[0.; 3]; 16]);
        pose.0[2][0] = 100.;
        let placed = human::posed(&pose, &shaped, &body);
        let before = skin::blended(&shaped, &pose, &placed, 1.);
        let after = skin::skinned(&shaped, &pose, &placed, 1.);
        let out = unit(sub3(
            shaped.joints[2].bone,
            apply(&placed[2].1, shaped.joints[2].bone),
        ));
        let mut count = 0;
        for (index, (a, b)) in before.iter().zip(after).enumerate() {
            let delta = sub3(b, *a);
            if shaped.skin[index][0].0 == 5 {
                assert_eq!(delta, [0.; 3]);
            }
            assert!(dot(delta, out) >= -1e-7);
            if dot(delta, out) > 1e-5 {
                count += 1;
            }
        }
        assert!(count > 5, "moved {count} knuckle points");
    }

    #[test]
    fn folded_elbow_and_knee_skin_scales_with_the_limb() {
        let mut body = Body {
            ground: false,
            ..Body::default()
        };
        let mut pose = Pose::rest();
        pose.0[5] = [0., 0., 120.];
        pose.0[6] = [-137., 13., 0.];
        pose.0[12] = [148., 0., 0.];
        let base = surface(&pose, &body).positions;
        for size in [0.125, 8.] {
            body.place.scale = size;
            let scaled = surface(&pose, &body).positions;
            for (a, b) in base.iter().zip(scaled) {
                let delta = sub3(*a, b.map(|x| x / size));
                assert!(length(delta) < 1e-5, "scale {size}: {a:?} {b:?}");
            }
        }
    }
}
