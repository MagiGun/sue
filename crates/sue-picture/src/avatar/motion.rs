//! Generate player-independent parameter stops from the drawing's landmarks.
//! Offsets add in picture space, so editing one control does not change another.
use super::{
    Channel, Keyform, PartInfo, Role, Setup,
    model::{Binding, Form, Part},
};
use std::collections::HashMap;

mod movement;
type Point = [f32; 2];

#[derive(Clone, Copy)]
struct Box2([f32; 4]);
impl Box2 {
    fn width(self) -> f32 {
        (self.0[2] - self.0[0]).max(1.)
    }
    fn height(self) -> f32 {
        (self.0[3] - self.0[1]).max(1.)
    }
    fn at(self, x: f32, y: f32) -> Point {
        [self.0[0] + x * self.width(), self.0[1] + y * self.height()]
    }
    fn center(self) -> Point {
        self.at(0.5, 0.5)
    }
    fn join(&mut self, b: Self) {
        for i in 0..2 {
            self.0[i] = self.0[i].min(b.0[i]);
            self.0[i + 2] = self.0[i + 2].max(b.0[i + 2]);
        }
    }
}

pub(super) struct Face {
    pub head: [f32; 4],
    size: Point,
    roll_pivot: Point,
    roles: Vec<Role>,
    groups: HashMap<Role, Box2>,
    eye: [Box2; 2],
    scale: f32,
}
impl Face {
    pub(super) fn new(
        size: [u32; 2],
        head: Option<[f32; 4]>,
        parts: &[PartInfo],
        setups: &[&Setup],
    ) -> Self {
        use Role::*;
        let [w, h] = size.map(|v| v as f32);
        let mut groups = HashMap::new();
        for (info, b) in parts.iter().zip(setups) {
            let bounds = Box2(info.bounds.map(|v| v as f32));
            groups
                .entry(b.role)
                .and_modify(|g: &mut Box2| g.join(bounds))
                .or_insert(bounds);
        }
        let default_head = || {
            if let Some(face) = groups.get(&Face) {
                return face.0;
            }
            let locate =
                |left, right| Some((groups.get(&left)?.center(), groups.get(&right)?.center()));
            if let Some(([x, y], [u, v])) = locate(EyeL, EyeR).or_else(|| locate(IrisL, IrisR)) {
                let eye_span = (u - x).abs();
                if eye_span > 0.04 * w {
                    let cx = (x + u) * 0.5;
                    let cy = (y + v) * 0.5;
                    return [
                        cx - eye_span,
                        cy - 1.25 * eye_span,
                        cx + eye_span,
                        cy + 1.1 * eye_span,
                    ];
                }
            }
            [0.2 * w, 0.1 * h, 0.8 * w, 0.7 * h]
        };
        let head = head
            .map(|[l, t, r, b]| [l * w, t * h, r * w, b * h])
            .unwrap_or_else(default_head);
        let rect = Box2(head);
        // All features rotate around the same anchor. An artist can move
        // it on the face or use a combined head drawing as a fallback.
        let roll_pivot = [Face, Head]
            .into_iter()
            .find_map(|role| {
                setups
                    .iter()
                    .filter(|b| b.role == role)
                    .find_map(|b| b.pivot)
            })
            .map(|[x, y]| [x * w, y * h])
            .unwrap_or_else(|| rect.at(0.5, 0.9));
        let scale = rect.width().min(rect.height());
        let eye = |sclera, iris, fraction| {
            groups
                .get(&sclera)
                .or_else(|| groups.get(&iris))
                .copied()
                .unwrap_or_else(|| {
                    let [x, y] = rect.at(fraction, 0.54);
                    Box2([
                        x - 0.13 * scale,
                        y - 0.075 * scale,
                        x + 0.13 * scale,
                        y + 0.075 * scale,
                    ])
                })
        };
        let eye = [eye(EyeL, IrisL, 0.26), eye(EyeR, IrisR, 0.74)];
        Self {
            head,
            size: [w, h],
            roll_pivot,
            roles: setups.iter().map(|b| b.role).collect(),
            groups,
            eye,
            scale,
        }
    }
    fn pivot(&self, b: &Setup, rect: Box2) -> Point {
        use Role::*;
        if let Some([x, y]) = b.pivot {
            return [x * self.size[0], y * self.size[1]];
        }
        match b.role {
            Face | Head => self.roll_pivot,
            EyeL | LashesL | BlinkL | IrisL => self.eye[0].center(),
            EyeR | LashesR | BlinkR | IrisR => self.eye[1].center(),
            EarringL | EarringR => rect.at(0.5, 0.03),
            SideHairL | SideHairR | Bangs | BackHair | Ribbon => rect.at(0.5, 0.12),
            Body | Chest | Neck => rect.at(0.5, 0.93),
            _ => rect.center(),
        }
    }
    pub(super) fn bind(&self, b: &Setup, info: &mut PartInfo, part: &mut Part) {
        let rect = Box2(info.bounds.map(|v| v as f32));
        info.pivot = self.pivot(b, rect);
        grid(b, rect, part);
        // Mouth ink, teeth and tongue are often separate tiny drawings.
        // Keep their local mesh and manual Warp pivot, but articulate
        // the entire state about the same lip line and horizontal axis.
        let mouth = matches!(
            b.role,
            Role::MouthClosed | Role::MouthOpen | Role::MouthSmile
        );
        let rect = if mouth { self.groups[&b.role] } else { rect };
        info.articulation = if mouth && b.pivot.is_none() {
            rect.center()
        } else {
            info.pivot
        };
        part.bindings.clear();
        let target = Target {
            setup: b,
            mask: part.clip_to.and_then(|i| self.roles.get(i)).copied(),
            pivot: info.articulation,
            manual_pivot: info.pivot,
            rect,
            face: self,
        };
        for (parameter, ch) in Channel::ALL.into_iter().enumerate() {
            // Zero movement still switches hidden eyelids and mouths.
            let drives = movement::drives(b.role, ch);
            let auto = b.strength > 0. && drives;
            if !drives && !b.forms.iter().any(|f| f.channel == ch) {
                continue;
            }
            let forms: Vec<_> = ch
                .axis()
                .iter()
                .enumerate()
                .map(|(stop, &value)| {
                    let key = b.form(ch, stop);
                    let opacity = key
                        .and_then(|f| f.opacity)
                        .unwrap_or_else(|| target.fade(ch, value));
                    if !auto && key.is_none() {
                        return Form {
                            opacity,
                            deltas: Vec::new(),
                        };
                    }
                    let mut deltas: Vec<_> = part
                        .vertices
                        .iter()
                        .map(|&p| {
                            let offset = if auto {
                                target.generated(ch, value, p)
                            } else {
                                [0.; 2]
                            };
                            let edit = key.map_or([0.; 2], |f| target.manual(f, p));
                            [
                                offset[0] * b.strength + edit[0],
                                offset[1] * b.strength + edit[1],
                            ]
                        })
                        .collect();
                    if deltas
                        .iter()
                        .all(|p| p[0].abs() < 0.0001 && p[1].abs() < 0.0001)
                    {
                        deltas = Vec::new();
                    }
                    Form { opacity, deltas }
                })
                .collect();
            if forms
                .iter()
                .any(|f| f.opacity != 1. || !f.deltas.is_empty())
            {
                part.bindings.push(Binding { parameter, forms });
            }
        }
    }
}

struct Target<'a> {
    setup: &'a Setup,
    mask: Option<Role>,
    pivot: Point,
    manual_pivot: Point,
    rect: Box2,
    face: &'a Face,
}

fn rotate([x, y]: Point, [cx, cy]: Point, degrees: f32) -> Point {
    let (s, c) = degrees.to_radians().sin_cos();
    let dx = x - cx;
    let dy = y - cy;
    [(c - 1.) * dx - s * dy, s * dx + (c - 1.) * dy]
}

impl Target<'_> {
    fn manual(&self, f: &Keyform, [x, y]: Point) -> Point {
        let [w, h] = self.face.size;
        let [cx, cy] = self.manual_pivot;
        let u = (x - cx) * (f.scale[0] - 1.);
        let v = (y - cy) * (f.scale[1] - 1.);
        let [dx, dy] = rotate([x + u, y + v], self.manual_pivot, f.angle);
        let mut offset = [u + dx + w * f.shift[0], v + dy + h * f.shift[1]];
        for pin in &f.pins {
            let radius = pin.radius * w.min(h);
            let distance = (x - pin.position[0] * w).hypot(y - pin.position[1] * h);
            let weight = 1. - smooth(0., radius, distance);
            offset[0] += w * pin.shift[0] * weight;
            offset[1] += h * pin.shift[1] * weight;
        }
        offset
    }
}

fn smooth(a: f32, b: f32, v: f32) -> f32 {
    let t = ((v - a) / (b - a)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

fn grid(b: &Setup, rect: Box2, part: &mut Part) {
    use Role::*;
    let count = if b.grid != 0 {
        b.grid
    } else if b.forms.iter().any(|f| !f.pins.is_empty()) {
        16
    } else {
        match b.role {
            Face | BackHair | Bangs | SideHairL | SideHairR | Body | Chest => 10,
            Static | Ignore => 2,
            _ => 6,
        }
    };
    let size = [rect.width(), rect.height()];
    let longer = size[0].max(size[1]);
    let [nx, ny] = size.map(|n| (n / longer * f32::from(count)).round().max(2.) as u16);
    part.uvs.clear();
    part.vertices.clear();
    part.triangles.clear();
    for j in 0..=ny {
        for i in 0..=nx {
            let u = f32::from(i) / f32::from(nx);
            let v = f32::from(j) / f32::from(ny);
            part.uvs.push([u, v]);
            part.vertices.push(rect.at(u, v));
            if i < nx && j < ny {
                let a = j * (nx + 1) + i;
                let d = a + nx + 1;
                part.triangles.extend([[a, a + 1, d + 1], [a, d + 1, d]]);
            }
        }
    }
}
