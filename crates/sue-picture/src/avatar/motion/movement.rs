//! Head motion bends the face and its features together. The neck and
//! planted shoulders follow more slowly. Secondary controls are independent
//! so that external tracking or the artist can supply a different follow-through.
use super::{Box2, Channel, Point, Role, Target, rotate, smooth};
use Channel::{
    Accessory, BlinkL as LeftBlink, BlinkR as RightBlink, BodyLean, Breath, BrowL as LeftBrow,
    BrowR as RightBrow, GazeX, GazeY, Hair, HeadPitch, HeadRoll, HeadYaw, MouthOpen as Talk, Smile,
};
use Role::*;

fn torso(role: Role) -> bool {
    matches!(role, Body | Chest | Ribbon | Badge)
}
fn mouth(role: Role) -> bool {
    matches!(role, MouthClosed | MouthOpen | MouthSmile)
}

pub(super) fn drives(role: Role, ch: Channel) -> bool {
    if matches!(role, Static | Ignore) {
        return false;
    }
    match ch {
        HeadYaw | HeadPitch | HeadRoll => !torso(role),
        BodyLean | Breath => true,
        GazeX | GazeY => matches!(role, IrisL | IrisR),
        LeftBlink => matches!(role, EyeL | BlinkL | IrisL | LashesL),
        RightBlink => matches!(role, EyeR | BlinkR | IrisR | LashesR),
        LeftBrow => role == BrowL,
        RightBrow => role == BrowR,
        Smile => mouth(role) || matches!(role, Cheeks | BrowL | BrowR),
        Talk => mouth(role),
        Hair => matches!(role, BackHair | SideHairL | SideHairR | Bangs),
        Accessory => matches!(role, EarringL | EarringR | Ribbon | Hat),
    }
}

impl Target<'_> {
    // Two drawn mouths can switch from closed to open even if no smile
    // has been drawn. With only a single drawing, reshape the same ink.
    pub(super) fn fade(&self, ch: Channel, value: f32) -> f32 {
        let has = |role| self.face.groups.contains_key(&role);
        let alternate = || if value >= ch.axis()[2] { 1. } else { 0. };
        let role = self.setup.role;
        match ch {
            LeftBlink | RightBlink if drives(role, ch) => {
                let shut = if ch == LeftBlink { BlinkL } else { BlinkR };
                if !has(shut) {
                    // With no replacement drawing, the lashes narrow to
                    // a line. A bright pupil must disappear beneath it.
                    return if matches!(role, IrisL | IrisR) {
                        1. - smooth(ch.axis()[1], 1., value)
                    } else {
                        1.
                    };
                }
                let amount = alternate();
                if role == shut {
                    amount
                } else if self
                    .mask
                    .is_some_and(|mask| mask != shut && drives(mask, ch))
                {
                    // Inherit the blink once from a closing eye mask.
                    // A static face mask never closes, so fade the iris.
                    1.
                } else {
                    1. - amount
                }
            }
            Talk if mouth(role) && has(MouthOpen) && (has(MouthClosed) || has(MouthSmile)) => {
                let amount = alternate();
                if role == MouthOpen {
                    amount
                } else {
                    1. - amount
                }
            }
            Smile if has(MouthSmile) && has(MouthClosed) => {
                if role == MouthClosed {
                    1. - alternate()
                } else if role == MouthSmile {
                    alternate()
                } else {
                    1.
                }
            }
            _ => 1.,
        }
    }

    pub(super) fn generated(&self, ch: Channel, v: f32, point: Point) -> Point {
        let role = self.setup.role;
        let [x, y] = point;
        let face = Box2(self.face.head);
        let [cx, cy] = face.center();
        let s = self.face.scale;
        let w = face.width();
        let h = face.height();
        let [u, z] = [(x - cx) / w, (y - cy) / h];
        let neck = role == Neck;
        let back = role == BackHair;
        let fixed = torso(role);
        let side = matches!(
            role,
            EarL | EarR | EarringL | EarringR | SideHairL | SideHairR
        );
        let crown = matches!(role, Hat | Bangs | Head);
        let pivot = self.face.roll_pivot;
        let eye = self.face.eye[usize::from(matches!(role, IrisR | EyeR | BlinkR | LashesR))];
        let earring = matches!(role, EarringL | EarringR);
        match ch {
            HeadYaw => {
                let t = v / 30.;
                let depth = if neck {
                    0.16 * (1. - smooth(0.25, 0.6, z))
                } else if back {
                    0.07
                } else if side {
                    0.36
                } else if crown {
                    0.52
                } else {
                    (1. - 1.65 * u * u - 0.8 * z * z).clamp(0.18, 1.)
                };
                let contour = if back || neck || side || crown {
                    0.
                } else {
                    u.clamp(-0.52, 0.52)
                };
                let shift = t * 0.102 * depth - t * t * 0.052 * contour;
                let tilt = if side || back || neck || crown {
                    0.
                } else {
                    -0.027 * t * u * z
                };
                [shift * w, tilt * h]
            }
            HeadPitch => {
                let t = v / 30.;
                let depth = if neck {
                    0.1
                } else if back {
                    0.18
                } else if side || crown {
                    0.4
                } else {
                    (1. - 1.4 * z * z - u * u).clamp(0.3, 1.)
                };
                [0., t * h * 0.058 * depth]
            }
            HeadRoll => {
                let weight = if neck {
                    0.16 * (1. - smooth(0.25, 0.6, z))
                } else if back {
                    0.24
                } else {
                    1.
                };
                rotate(point, pivot, v * 0.24 * weight)
            }
            BodyLean => {
                let weight = if fixed || neck {
                    1. - smooth(cy + h * 0.48, self.face.size[1].max(cy + h * 0.68), y)
                } else if back {
                    0.45
                } else {
                    1.
                };
                [v * 0.046 * s * weight, 0.]
            }
            Breath => {
                let chest = if fixed || neck {
                    1. - smooth(cy + h * 0.5, self.face.size[1].max(cy + h * 0.72), y)
                } else {
                    0.
                };
                [
                    v * (x - cx) * 0.008 * chest,
                    -v * s * if fixed || neck { 0.024 * chest } else { 0.014 },
                ]
            }
            GazeX => [v * (0.052 * eye.width()).min(0.016 * s), 0.],
            GazeY => [0., v * (0.041 * eye.height()).min(0.008 * s)],
            LeftBlink | RightBlink => {
                let masked_iris =
                    matches!((role, self.mask), (IrisL, Some(EyeL)) | (IrisR, Some(EyeR)));
                if masked_iris || matches!(role, BlinkL | BlinkR) {
                    // The moving stencil progressively hides a round
                    // iris. Squashing both destroys the catchlights.
                    return [0.; 2];
                }
                let eyelash = matches!(role, LashesL | LashesR);
                let has_lid =
                    self.face
                        .groups
                        .contains_key(&if ch == LeftBlink { BlinkL } else { BlinkR });
                let height = eye.height();
                // Aim at a slightly bowed seam. The upper lid travels
                // farther, while the outer wings keep their weight.
                let side = ((x - eye.center()[0]) / (eye.width() * 0.5)).clamp(-1., 1.);
                let line = eye.at(0.5, 0.67 - side * side * 0.17)[1];
                let edge = if eyelash {
                    y.clamp(eye.0[1] + 0.025 * height, eye.0[3] - 0.035 * height)
                } else {
                    y
                };
                let travel = if has_lid { v * 1.05 } else { v * 0.97 };
                // Strength can be boosted for head motion. Limit the
                // generated eye displacement before it flips the mesh.
                let limit = if eyelash { 0.91 } else { 0.97 };
                let travel = travel.min(limit / self.setup.strength.max(0.01));
                [0., (line - edge) * travel]
            }
            LeftBrow | RightBrow => {
                let sign = if role == BrowL { 1. } else { -1. };
                let [dx, dy] = rotate(point, self.pivot, v * sign * 7.);
                [dx, -v * s * 0.033 + dy]
            }
            Smile => {
                if mouth(role) {
                    let local = (x - self.pivot[0]) / self.rect.width();
                    let flex = if self.face.groups.contains_key(&MouthSmile) {
                        0.26
                    } else {
                        1.
                    };
                    [
                        v * local * 0.09 * self.rect.width() * flex,
                        -v * local * local * 0.076 * s * flex,
                    ]
                } else {
                    [0., -v * 0.008 * s]
                }
            }
            Talk => {
                let alternate = self.face.groups.contains_key(&MouthOpen)
                    && (self.face.groups.contains_key(&MouthClosed)
                        || self.face.groups.contains_key(&MouthSmile));
                let factor = if !alternate && role != MouthOpen {
                    1. + 0.75 * v
                } else if role == MouthOpen && alternate {
                    0.15 + 0.85 * v
                } else if role == MouthOpen {
                    1. + 0.18 * v
                } else {
                    1. + 1.4 * v
                };
                let top = self.rect.at(0.5, 0.22)[1];
                [-v * 0.05 * (x - self.pivot[0]), (factor - 1.) * (y - top)]
            }
            Hair => {
                let weight = smooth(self.pivot[1], self.rect.0[3].max(self.pivot[1] + 1.), y);
                let angle = if back {
                    1.6
                } else if role == Bangs {
                    1.45
                } else {
                    5.8
                };
                let [dx, dy] = rotate(point, self.pivot, -v * angle);
                [dx * (0.2 + 0.8 * weight), dy * weight]
            }
            Accessory => {
                let angle = if earring {
                    15.
                } else if role == Ribbon {
                    3.
                } else {
                    1.2
                };
                rotate(point, self.pivot, -v * angle)
            }
        }
    }
}
