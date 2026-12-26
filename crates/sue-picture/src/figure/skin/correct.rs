//! Pose corrections sit on small, overlapping patches of rest skin.
//! Never select by proximity after posing: a hand against the shoulder
//! and the next finger in a fist may be closer than the joint's own skin.

use super::{Mat3, Shaped, dot, smoothstep, sub3, unit};
use crate::figure::{
    Joint, Kind, apply,
    human::{Tendons, at},
};

type Point = [f32; 3];

#[derive(Clone, Copy)]
enum Form {
    ElbowOrKnee,
    Biceps,
    Wrist,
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
    tendon: Vec<(u32, f32)>,
}

/// Select the skin once per build, using the shaped lengths, thicknesses
/// and weights. Each sample has a smooth falloff into unaffected skin.
pub(crate) fn patches(
    kind: Kind,
    joints: &[Joint],
    ends: &[[Point; 2]],
    points: &[Point],
    weights: &[[(u16, f32); 4]],
    tendons: impl IntoIterator<Item = Tendons>,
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
            Form::Biceps => {
                let upper = joints[parent].bone;
                0.82 * dot(upper, upper).sqrt()
            }
            // A wide, short palm needs room for the whole wrist ring
            // inside the falloff. Still stop well before the knuckles.
            Form::Wrist => (reach * 0.45)
                .clamp(1.6 * thickness, 2. * thickness)
                .min(0.6 * reach),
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
                    Form::ElbowOrKnee | Form::Wrist => {
                        smoothstep(0.25, 0.75, weight(joint) + weight(parent))
                    }
                    Form::Biceps => {
                        smoothstep(0.22, 0.56, distance / radius)
                            * smoothstep(0.5, 0.9, weight(parent))
                    }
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
            tendon: Vec::new(),
        });
    };
    if kind == Kind::Body {
        for (side, sign) in [1., -1.].into_iter().enumerate() {
            for chain in [at::ARMS[side], at::LEGS[side]] {
                add(chain[0], Form::Cap { side: sign });
                add(chain[1], Form::ElbowOrKnee);
            }
            add(at::ARMS[side][1], Form::Biceps);
            add(at::ARMS[side][2], Form::Wrist);
            for joint in at::FINGERS[side]..at::FINGERS[side] + 15 {
                add(joint, Form::Knuckle);
            }
        }
    } else if kind == Kind::Hand {
        for joint in 1..16 {
            add(joint, Form::Knuckle);
        }
    }
    for (side, strips) in tendons.into_iter().enumerate() {
        let first = if kind == Kind::Body {
            at::FINGERS[side]
        } else {
            1
        };
        for (digit, strip) in strips.into_iter().enumerate() {
            if let Some(base) = patches.iter_mut().find(|p| p.joint == first + 3 * digit) {
                base.tendon = strip;
            }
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
        if let Form::Biceps = self.form {
            // Fullest at a right angle. Ease off as the forearm comes
            // against the upper arm. The bend plane follows the shoulder.
            let arm = unit(sub3(center, above));
            let cosine = dot(arm, down);
            let strength = smoothstep(0.94, -0.1, cosine) * smoothstep(-1., -0.55, cosine);
            if strength <= 0. {
                return;
            }
            let radial = |v| unit(sub3(v, arm.map(|a| a * dot(v, arm))));
            let inward = radial(down);
            let bulge = 0.12 * shaped.joints[self.parent].start[0] * size * strength;
            for sample in &self.skin {
                let p = &mut points[sample.index as usize];
                let normal = radial(sub3(*p, center));
                let lift = sample.weight * bulge * smoothstep(-0.25, 0.9, dot(normal, inward));
                *p = [0, 1, 2].map(|k| p[k] + normal[k] * lift);
            }
            return;
        }
        if !self.tendon.is_empty() {
            // Only closing toward the palm tightens the strip. Spreading
            // fingers or rotating the entire wrist leaves it at rest.
            let side = usize::from(self.parent == at::ARMS[1][2]);
            let back = apply(&parent, apply(&shaped.hands[side], [0., 0., -1.]));
            let tension = smoothstep(0.12, 0.96, -dot(down, back));
            if tension > 0. {
                for &(index, height) in &self.tendon {
                    let p = &mut points[index as usize];
                    let lift = 1.8 * height * size * tension;
                    *p = [0, 1, 2].map(|k| p[k] + back[k] * lift);
                }
            }
        }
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
            Form::Wrist => (unit(apply(&parent, joint.bone)), 0.42),
            _ => (unit(sub3(center, above)), 0.5),
        };
        let half_cos = ((1. + dot(before, down)).clamp(0., 2.) * 0.5).sqrt();
        let bend = sub3(before, down);
        if dot(bend, bend) < 1e-6 {
            return;
        }
        let outside = unit(bend);
        let push = factor * thickness * (1. - half_cos) * smoothstep(0.01, 0.06, dot(bend, bend));
        // On a deep wrist bend the coarse rings leave a corner when
        // pushed out equally. Ease the outside toward a rounded profile
        // along the bisector of the forearm and palm. Keep shallow bends
        // and twists unchanged, and never pull the outer skin inward.
        let curve = if matches!(self.form, Form::Wrist) && push > 0. && dot(before, down) < 0.5 {
            let tangent = unit([0, 1, 2].map(|k| before[k] + down[k]));
            let peak = self
                .skin
                .iter()
                .map(|s| dot(sub3(points[s.index as usize], center), outside))
                .fold(0., f32::max);
            // Only redistribute the lift if the peak would already
            // protrude past the modeled thickness.
            let round = smoothstep(0.5, 0.1, dot(before, down))
                * smoothstep(thickness - push, thickness, peak);
            Some((tangent, round))
        } else {
            None
        };
        for sample in &self.skin {
            let point = &mut points[sample.index as usize];
            let delta = sub3(*point, center);
            let depth = dot(delta, outside);
            let facing = depth / dot(delta, delta).sqrt().max(1e-8);
            let mut lift = push;
            if let Some((tangent, round)) = curve {
                let along = dot(delta, tangent);
                let profile = thickness + push - along * along / (4. * thickness);
                let fill = (profile - depth).clamp(0., 1.6 * push);
                lift += (fill - push) * round * smoothstep(0.45, 0.85, facing);
            }
            let amount = sample.weight * lift * smoothstep(0., 0.7, facing);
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
    fn a_flexed_upper_arm_fills_out_toward_its_own_forearm() {
        let body = Body::default();
        let shaped = human::shaped(&body);
        for [_, elbow, _] in at::ARMS {
            let patch = shaped
                .patches
                .iter()
                .find(|p| p.joint == elbow && matches!(p.form, Form::Biceps))
                .unwrap();
            let mut pose = Pose::rest();
            pose.0[patch.parent] = [0., 35., 50.];
            pose.0[patch.joint] = [-90., 0., 0.];
            let placed = human::posed(&pose, &shaped, &body);
            let mut points = skin::blended(&shaped, &pose, &placed, 1.);
            let fore = unit(apply(
                &placed[patch.joint].1,
                shaped.joints[patch.joint].bone,
            ));
            let before: Vec<_> = patch
                .skin
                .iter()
                .map(|s| points[s.index as usize])
                .collect();
            patch.apply(&mut points, &placed, &shaped, 1.);
            let lift = patch
                .skin
                .iter()
                .zip(before)
                .map(|(s, p)| dot(fore, sub3(points[s.index as usize], p)))
                .fold(0_f32, f32::max);
            assert!((0.001..0.01).contains(&lift), "elbow {elbow}: {lift}");
        }
    }

    #[test]
    fn bent_wrists_round_on_the_outside_and_twist_stays_free() {
        let body = Body::default();
        let shaped = human::shaped(&body);
        for [_, _, wrist] in at::ARMS {
            let patch = shaped.patches.iter().find(|p| p.joint == wrist).unwrap();
            for bend in [-85., 0., 85.] {
                let mut pose = Pose::rest();
                pose.0[wrist] = [bend, 20., 0.];
                let placed = human::posed(&pose, &shaped, &body);
                let mut points = skin::blended(&shaped, &pose, &placed, 1.);
                let before: Vec<_> = patch
                    .skin
                    .iter()
                    .map(|s| points[s.index as usize])
                    .collect();
                patch.apply(&mut points, &placed, &shaped, 1.);
                let mut rounded = 0;
                for (sample, p) in patch.skin.iter().zip(before) {
                    let q = points[sample.index as usize];
                    let center = placed[wrist].0;
                    assert!(length(sub3(q, center)) + 1e-6 >= length(sub3(p, center)));
                    if length(sub3(q, p)) > 1e-5 {
                        rounded += 1;
                    }
                }
                assert_eq!(rounded > 0, bend != 0., "wrist {wrist} bend {bend}");
            }
        }
    }

    #[test]
    fn deeply_bent_wrists_spread_the_outer_contour_over_several_vertices() {
        // Sweep the profile normal across the bend. A sharp corner
        // leaves the same point outermost over a large range of angles.
        for build in crate::figure::Build::ALL {
            for heads in [2., Body::HEADS] {
                let body = Body {
                    build,
                    heads,
                    ..Body::default()
                };
                let shaped = human::shaped(&body);
                for [_, _, wrist] in at::ARMS {
                    let patch = shaped.patches.iter().find(|p| p.joint == wrist).unwrap();
                    for angle in [-85., 85.] {
                        let mut pose = Pose::rest();
                        pose.0[wrist][0] = angle;
                        let placed = human::posed(&pose, &shaped, &body);
                        let points = skin::skinned(&shaped, &pose, &placed, 1.);
                        let center = placed[wrist].0;
                        let mut previous = None;
                        let mut run = 0;
                        for offset in -35..=35 {
                            let (sin, cos) = (angle / 2. + offset as f32).to_radians().sin_cos();
                            let normal = [0., -sin * angle.signum(), cos * angle.signum()];
                            let depth =
                                |s: &Sample| dot(sub3(points[s.index as usize], center), normal);
                            let tip = patch
                                .skin
                                .iter()
                                .max_by(|a, b| depth(a).total_cmp(&depth(b)))
                                .unwrap()
                                .index;
                            run = if previous == Some(tip) { run + 1 } else { 1 };
                            assert!(
                                run <= 26,
                                "{build:?} {heads} heads, wrist {wrist} at {angle}: {run} degrees"
                            );
                            previous = Some(tip);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn closing_one_finger_tightens_only_its_tendon() {
        let hand = Body {
            kind: Kind::Hand,
            ..Body::default()
        }
        .with_slider("prominence", 1.);
        let shaped = human::shaped(&hand);
        let mut pose = Pose(vec![[0.; 3]; 16]);
        pose.0[4][0] = 85.;
        let placed = human::posed(&pose, &shaped, &hand);
        let before = skin::blended(&shaped, &pose, &placed, 1.);
        let after = skin::skinned(&shaped, &pose, &placed, 1.);
        for joint in [1, 4, 7, 10] {
            let patch = shaped.patches.iter().find(|p| p.joint == joint).unwrap();
            let mut raised = 0;
            for &(index, _) in &patch.tendon {
                let i = index as usize;
                // Keep clear of the knuckle itself.
                if before[i][1] < 0.07 && before[i][2] - after[i][2] > 1e-5 {
                    raised += 1;
                }
            }
            assert_eq!(raised > 0, joint == 4, "finger joint {joint}");
        }
        let smooth = human::shaped(&hand.with_slider("prominence", 0.));
        assert!(smooth.patches.iter().all(|patch| patch.tendon.is_empty()));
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
