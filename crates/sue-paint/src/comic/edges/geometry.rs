//! Picture-coordinate frame edges. The outward normal is independent
//! of the drawing order, including borders produced by diagonal cuts.

use crate::manga::Panel;
use egui::{Pos2, Vec2, pos2, vec2};

const EPS: f32 = 0.001;

fn cross(a: Vec2, b: Vec2) -> f32 {
    a.x * b.y - a.y * b.x
}

fn area(panel: &Panel) -> f32 {
    let origin = Pos2::from(panel[0]);
    panel[1..]
        .windows(2)
        .map(|p| cross(Pos2::from(p[0]) - origin, Pos2::from(p[1]) - origin))
        .sum::<f32>()
        * 0.5
}

#[derive(Debug, Clone, Copy)]
pub(super) struct Edge {
    pub index: usize,
    a: Pos2,
    b: Pos2,
    t: Vec2,
    pub out: Vec2,
    pub length: f32,
}

impl Edge {
    pub fn middle(self) -> Pos2 {
        self.a.lerp(self.b, 0.5)
    }

    /// Parallel edges with enough overlap to share a boundary. The
    /// caller can extend the same gutter into the next row of panels.
    pub fn relative(self, other: Self) -> Option<Neighbor> {
        let d1 = (other.a - self.a).dot(self.out);
        let d2 = (other.b - self.a).dot(self.out);
        if self.out.dot(other.out).abs() < 0.9999 || (d2 - d1).abs() > 0.55 {
            return None;
        }
        let u = (other.a - self.a).dot(self.t);
        let v = (other.b - self.a).dot(self.t);
        Some(Neighbor {
            distance: (d1 + d2) * 0.5,
            opposite: self.out.dot(other.out) < 0.,
            adjacent: u.max(v).min(self.length) - u.min(v).max(0.) > 0.5,
        })
    }

    pub fn margin(self, size: [u32; 2]) -> Option<f32> {
        let [w, h] = size.map(|x| x as f32);
        let (start, direction, limit) = if self.out.x.abs() > 0.9999 {
            (self.a.x, self.out.x, w)
        } else if self.out.y.abs() > 0.9999 {
            (self.a.y, self.out.y, h)
        } else {
            return None;
        };
        let edge = if direction < 0. { 0. } else { limit };
        Some((edge - start) / direction)
    }

    /// Slide the end points along the two adjoining lines. Clamping
    /// happens for the drag as a whole so the two sides keep their gap.
    pub fn slide(self, p: &Panel, by: f32) -> Option<Panel> {
        if by.abs() < EPS {
            return Some(p.clone());
        }
        let n = p.len();
        let (a, b) = (self.index, (self.index + 1) % n);
        let slide = |idx: usize, near: usize| {
            let start = Pos2::from(p[idx]);
            let along = Pos2::from(p[near]) - start;
            let d = along.dot(self.out);
            let u = by / d;
            if d.abs() < EPS || !u.is_finite() || (1. - u) * along.length() < 0.5 {
                return None;
            }
            let point = start + along * u;
            (point.is_finite() && point.distance(start) < 32. * by.abs()).then_some(point)
        };
        let left = slide(a, (a + n - 1) % n)?;
        let right = slide(b, (b + 1) % n)?;
        if (right - left).dot(self.t) < 0.5 {
            return None;
        }
        let mut panel = p.clone();
        panel[a] = left.to_array();
        panel[b] = right.to_array();
        if area(&panel) * area(p) <= EPS {
            return None;
        }
        for i in [(a + n - 1) % n, a, b] {
            let j = (i + 1) % n;
            for k in 0..n {
                let l = (k + 1) % n;
                if i != k
                    && i != l
                    && j != k
                    && j != l
                    && crosses(panel[i], panel[j], panel[k], panel[l])
                {
                    return None;
                }
            }
        }
        Some(panel)
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Neighbor {
    pub distance: f32,
    pub opposite: bool,
    pub adjacent: bool,
}

fn crosses(a: [f32; 2], b: [f32; 2], c: [f32; 2], d: [f32; 2]) -> bool {
    let [a, b, c, d] = [a, b, c, d].map(Pos2::from);
    let projects =
        |x: f32, y: f32, u: f32, v: f32| x.min(y) <= u.max(v) + EPS && u.min(v) <= x.max(y) + EPS;
    projects(a.x, b.x, c.x, d.x)
        && projects(a.y, b.y, c.y, d.y)
        && cross(b - a, c - a) * cross(b - a, d - a) <= EPS
        && cross(d - c, a - c) * cross(d - c, b - c) <= EPS
}

pub(super) fn sides(panel: &Panel) -> impl Iterator<Item = Edge> + '_ {
    let sign = if panel.len() >= 3 {
        area(panel).signum()
    } else {
        0.
    };
    panel.iter().enumerate().filter_map(move |(index, &p)| {
        let a = Pos2::from(p);
        let b = Pos2::from(panel[(index + 1) % panel.len()]);
        let length = a.distance(b);
        if length < 1. || sign == 0. || !length.is_finite() {
            return None;
        }
        let t = (b - a) / length;
        Some(Edge {
            index,
            a,
            b,
            t,
            out: vec2(t.y, -t.x) * sign,
            length,
        })
    })
}

pub(super) fn middle([l, t, r, b]: [f32; 4]) -> Pos2 {
    pos2((l + r) * 0.5, (t + b) * 0.5)
}

pub(super) fn rotate(panel: &Panel, centre: Pos2, from: Pos2, to: Pos2, snap: bool) -> Panel {
    let step = std::f32::consts::FRAC_PI_4;
    let mut angle = (to - centre).angle() - (from - centre).angle();
    if snap {
        angle = (angle / step).round() * step;
    }
    if angle.abs() < 1e-5 || (to - centre).length_sq() < EPS {
        return panel.clone();
    }
    let turn = egui::emath::Rot2::from_angle(angle);
    panel
        .iter()
        .map(|p| (centre + turn * (Pos2::from(*p) - centre)).to_array())
        .collect()
}

pub(super) fn stretch(
    panel: &Panel,
    anchor: Pos2,
    corner: Pos2,
    delta: Vec2,
    uniform: bool,
) -> Panel {
    let d = corner - anchor;
    let scale = |length: f32, shift: f32| {
        if length.abs() < EPS {
            1.
        } else {
            (1. + shift / length).clamp((1. / length.abs()).min(1.), 128.)
        }
    };
    let mut factor = vec2(scale(d.x, delta.x), scale(d.y, delta.y));
    if uniform && d.x.abs() > EPS && d.y.abs() > EPS {
        factor = Vec2::splat(if (factor.x - 1.).abs() > (factor.y - 1.).abs() {
            factor.x
        } else {
            factor.y
        });
    }
    if factor == Vec2::splat(1.) {
        return panel.clone();
    }
    panel
        .iter()
        .map(|p| (anchor + (Pos2::from(*p) - anchor) * factor).to_array())
        .collect()
}
