use std::collections::HashMap;

use super::*;
use crate::figure::{self, Build, Kind};
use crate::three::Surface;

fn head() -> Body {
    Body {
        kind: Kind::Head,
        guides: false,
        ..Body::default()
    }
}

/// The frontmost triangle at a point in a straight-on orthographic
/// view. Test occlusion without depending on lighting or a GPU.
fn visible(surface: &Surface, x: f32, y: f32) -> Option<(usize, f32)> {
    let mut hit = None;
    let mut depth = f32::NEG_INFINITY;
    for t in surface.indices.as_chunks::<3>().0 {
        let [a, b, c] = t.map(|n| surface.positions[n as usize]);
        let (b, c, p) = (sub(b, a), sub(c, a), [x - a[0], y - a[1]]);
        let det = b[0] * c[1] - c[0] * b[1];
        if det.abs() < 1e-14 {
            continue;
        }
        let u = (p[0] * c[1] - c[0] * p[1]) / det;
        let v = (b[0] * p[1] - p[0] * b[1]) / det;
        let z = a[2] + u * b[2] + v * c[2];
        if u >= -1e-4 && v >= -1e-4 && u + v <= 1.0001 && z > depth {
            depth = z;
            hit = Some((t[0] as usize, z));
        }
    }
    hit
}

#[test]
fn head_pupils_follow_eye_axes_and_lids_clear_the_globes_at_extremes() {
    for mut body in [
        head(),
        head()
            .with_slider("eye_size", -1.)
            .with_slider("eye_slant", 1.),
        head().with_slider("anime", 1.).with_slider("surprised", 1.),
        head().with_slider("eyes_closed", 1.),
    ] {
        body.place.scale = 1.6;
        body.place.turn = [32., -17., 5.];
        let mesh = super::super::shaped(&body);
        let face = mesh.face.as_ref().unwrap();
        assert!(face.lids.iter().filter(|lid| lid.exterior).count() > 200);
        for gaze in [[-35., 30.], [35., -30.], [0., 0.]] {
            let mut pose = figure::with_gaze(&body.standing(), &body, gaze);
            pose.0[1] = [-12., 17., 7.];
            let placed = figure::solve(&pose, &body);
            let surface = figure::surface(&pose, &body);
            for joint in [5, 6] {
                let (pivot, frame) = placed[joint];
                let pupil = mesh
                    .skin
                    .iter()
                    .position(|s| s[0] == (joint as u16, 1.))
                    .unwrap();
                let expected = unit_or(apply(&frame, mesh.joints[joint].bone), [0.; 3]);
                let actual = unit_or(sub(surface.positions[pupil], pivot), [0.; 3]);
                assert!(dot(expected, actual) > 0.9999, "eye {joint} gaze {gaze:?}");
                assert!(surface.colors[pupil][0] < 0.1);
            }
            for lid in face.lids.iter().filter(|lid| lid.exterior) {
                let pivot = placed[5 + lid.eye].0;
                let distance = length(sub(surface.positions[lid.point], pivot));
                assert!(
                    distance >= face.radii[lid.eye] * body.place.scale * 1.02,
                    "lid vertex {} entered the eye",
                    lid.point
                );
            }
        }
    }
}

#[test]
fn head_lids_follow_vertical_gaze_but_a_blink_covers_the_pupil() {
    for closed in [false, true] {
        let body = head().with_slider("eyes_closed", if closed { 1. } else { 0. });
        let mesh = super::super::shaped(&body);
        let face = mesh.face.as_ref().unwrap();
        let rest = body.standing();
        let neutral = figure::surface(&rest, &body);
        let looking = |pitch| figure::surface(&figure::with_gaze(&rest, &body, [0., pitch]), &body);
        let up = looking(24.);
        let down = looking(-24.);
        for eye in [0, 1] {
            let owner = (5 + eye) as u16;
            let pupil = mesh.skin.iter().position(|s| s[0] == (owner, 1.)).unwrap();
            let [x, y, _] = neutral.positions[pupil];
            let (seen, _) = visible(&neutral, x, y).unwrap();
            assert_eq!(mesh.skin[seen][0].0 == owner, !closed);
            let lid = face
                .lids
                .iter()
                .filter(|lid| lid.eye == eye && lid.exterior)
                .max_by(|a, b| a.follow.total_cmp(&b.follow))
                .unwrap();
            let travel = up.positions[lid.point][1] - down.positions[lid.point][1];
            if closed {
                assert!(travel.abs() < 1e-6, "gaze pulled the closed lid");
            } else {
                assert!(
                    travel > 0.25 * face.radii[eye],
                    "the upper lid tracked the eye"
                );
            }
        }
    }
}

#[test]
fn head_mouth_wall_is_marked_through_the_last_closed_ring() {
    let count = asset().points.len();
    let slots: Vec<_> = (0..count as u32).map(Some).collect();
    let tags = Marks::new(&slots, count).tags;
    assert_eq!(tags.iter().filter(|m| m.shade > 0.5).count(), 38 * 12);
    // Both ends of the central closing edge are far inside the cavity.
    assert!(tags[707].shade > 0.9 && tags[710].shade > 0.9);
}

#[test]
fn head_mouth_is_recessed_and_has_a_visible_arch_tongue_and_shadow() {
    let body = head();
    let mesh = super::super::shaped(&body);
    let face = mesh.face.as_ref().unwrap();
    let mouth = face.mouth.as_ref().unwrap();
    assert!(face.lips.len() > 100);
    let mut pose = body.standing();
    pose.0[2][0] = 25.;
    let surface = figure::surface(&pose, &body);
    let (top, low) = (surface.positions[mouth.top], surface.positions[mouth.low]);
    let gap = top[1] - low[1];
    assert!(gap > mouth.half);
    let mut seen = [false; 3];
    for i in 1..32 {
        let [x, y, _] = add(top, scale(sub(low, top), i as f32 / 32.));
        let (index, z) = visible(&surface, x, y).unwrap();
        if mouth.arch.contains(&index) {
            seen[0] = true;
            assert!(z < top[2] - mouth.half * 0.3);
        } else if mouth.tongue.contains(&index) {
            seen[1] = true;
            assert!(z < low[2] - mouth.half * 0.3);
        } else if surface.colors[index][0] < 0.22 {
            seen[2] = true;
        }
    }
    assert_eq!(seen, [true; 3], "arch, tongue and mouth wall");
    // Every dark non-eye point belongs to the oral cavity. No distant
    // part of the face may have leaked into the mouth's edge loops.
    let mut interior = 0;
    for (i, color) in surface.colors.iter().enumerate() {
        if color[0] >= 0.5 || [5, 6].contains(&mesh.skin[i][0].0) {
            continue;
        }
        let [x, y, z] = sub(surface.positions[i], top).map(|v| v / mouth.half);
        assert!(
            x.abs() < 2.3 && (-4.5..3.).contains(&y) && (-6.5..0.35).contains(&z),
            "unexpected dark point {i} at {x} {y} {z}"
        );
        interior += 1;
    }
    assert!(interior > 1000);
}

#[test]
fn head_new_shells_are_closed_consistently_wound_and_finite() {
    for body in [
        head(),
        Body {
            build: Build::Female,
            ..head()
        }
        .with_slider("lips", 1.)
        .with_slider("mouth_width", -1.)
        .with_slider("mouth_open", 1.),
        head()
            .with_slider("mouth_width", 1.)
            .with_slider("smile", 1.),
    ] {
        let mesh = super::super::shaped(&body);
        let first = mesh.skin.iter().position(|s| s[0] == (5, 1.)).unwrap();
        let mut pose = body.standing();
        pose.0[2] = [32., -6., 5.];
        let surface = figure::surface(&pose, &body);
        assert_eq!(surface.positions.len(), surface.colors.len());
        assert!(
            surface
                .positions
                .iter()
                .chain(&surface.normals)
                .flatten()
                .all(|v| v.is_finite())
        );
        let mut edges = HashMap::new();
        for t in surface.indices.as_chunks::<3>().0 {
            if (t[0] as usize) < first {
                continue;
            }
            assert!(t.iter().all(|&i| i as usize >= first));
            let [a, b, c] = t.map(|n| surface.positions[n as usize]);
            assert!(length(cross(sub(b, a), sub(c, a))) > 1e-12);
            for i in 0..3 {
                let (a, b) = (t[i], t[(i + 1) % 3]);
                let entry = edges.entry((a.min(b), a.max(b))).or_insert([0, 0]);
                entry[usize::from(a < b)] += 1;
            }
        }
        assert!(edges.len() > 1000 && edges.values().all(|e| *e == [1, 1]));
    }
}
