//! Morph channels. The tracker names left and right from the character's
//! perspective. Sue's layer roles refer to the side visible on the canvas.
use super::{Channel, Pose, Value, json};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Clip {
    LeftEye,
    RightEye,
    Left,
    Right,
    Up,
    Down,
    BrowUp,
    BrowDown,
    Smile,
    A,
    I,
    U,
    E,
    O,
}

use Clip::*;

impl Clip {
    pub(super) const ALL: [Self; 14] = [
        LeftEye, RightEye, Left, Right, Up, Down, BrowUp, BrowDown, Smile, A, I, U, E, O,
    ];

    pub(super) fn title(self) -> &'static str {
        match self {
            LeftEye => "Blink_L",
            RightEye => "Blink_R",
            Left => "LookLeft",
            Right => "LookRight",
            Up => "LookUp",
            Down => "LookDown",
            BrowUp => "Brows up",
            BrowDown => "Brows down",
            Smile => "Smile",
            A => "A",
            I => "I",
            U => "U",
            E => "E",
            O => "O",
        }
    }
    pub(super) fn pose(self) -> Pose {
        use Channel::{BlinkL, BlinkR, BrowL, BrowR, GazeX, GazeY, MouthOpen};
        let p = Pose::default();
        match self {
            LeftEye => p.with(BlinkR, 1.),
            RightEye => p.with(BlinkL, 1.),
            Left => p.with(GazeX, 1.),
            Right => p.with(GazeX, -1.),
            Up => p.with(GazeY, -1.),
            Down => p.with(GazeY, 1.),
            BrowUp => p.with(BrowL, 1.).with(BrowR, 1.),
            BrowDown => p.with(BrowL, -1.).with(BrowR, -1.),
            Self::Smile => p.with(Channel::Smile, 1.),
            A | I | U | E | O => p.with(MouthOpen, 1.),
        }
    }
    // One drawn open mouth can provide five related, mixable silhouettes.
    // Keep each target in the same coordinate space so vowels can blend.
    pub(super) fn vowel(self) -> Option<[f32; 2]> {
        match self {
            A => Some([1., 1.]),
            I => Some([1.06, 0.38]),
            U => Some([0.61, 0.51]),
            E => Some([1.05, 0.68]),
            O => Some([0.71, 0.94]),
            _ => None,
        }
    }
}

#[derive(Default)]
pub(super) struct Faces(BTreeMap<Clip, Vec<(usize, usize)>>);
impl Faces {
    pub(super) fn bind(&mut self, clip: Clip, mesh: usize, index: usize) {
        self.0.entry(clip).or_default().push((mesh, index));
    }
    pub(super) fn groups(&self, expressions: &[(String, Pose)]) -> Vec<Value> {
        let mut result = Vec::new();
        let mut push = |name: &str, preset: &str, parts: &[(Clip, f32)]| {
            let mut binds = Vec::new();
            for &(clip, weight) in parts {
                if weight > 0.
                    && let Some(entries) = self.0.get(&clip)
                {
                    for &(mesh, index) in entries {
                        binds.push(json!({"mesh":mesh,"index":index,"weight":weight}));
                    }
                }
            }
            if !binds.is_empty() || preset == "neutral" {
                result.push(json!({"name":name,"presetName":preset,"binds":binds,"materialValues":[],"isBinary":false}));
            }
        };
        push("Neutral", "neutral", &[]);
        for clip in Clip::ALL {
            let id = clip.title().to_ascii_lowercase();
            let preset = match clip {
                BrowUp | BrowDown | Smile => "unknown",
                _ => &id,
            };
            push(clip.title(), preset, &[(clip, 100.)]);
        }
        push("Blink", "blink", &[(LeftEye, 100.), (RightEye, 100.)]);
        push("Joy", "joy", &[(Smile, 100.), (BrowUp, 38.)]);
        push("Fun", "fun", &[(Smile, 100.), (BrowUp, 10.)]);
        push("Surprised", "unknown", &[(BrowUp, 100.), (O, 65.)]);
        push(
            "Sorrow",
            "sorrow",
            &[(BrowUp, 66.), (LeftEye, 20.), (RightEye, 20.), (Down, 35.)],
        );
        push(
            "Angry",
            "angry",
            &[(BrowDown, 100.), (LeftEye, 12.), (RightEye, 12.)],
        );
        // Saved face controls stay mixable. The tracker owns the head,
        // chest and camera. A head-only pose has no facial binding.
        for (name, pose) in expressions {
            let x = pose.get(Channel::GazeX) * 100.;
            let y = pose.get(Channel::GazeY) * 100.;
            let brow = (pose.get(Channel::BrowL) + pose.get(Channel::BrowR)) * 50.;
            push(
                &format!("Sue - {name}"),
                "unknown",
                &[
                    (RightEye, pose.get(Channel::BlinkL) * 100.),
                    (LeftEye, pose.get(Channel::BlinkR) * 100.),
                    (Left, x),
                    (Right, -x),
                    (Down, y),
                    (Up, -y),
                    (BrowUp, brow),
                    (BrowDown, -brow),
                    (A, pose.get(Channel::MouthOpen) * 100.),
                    (Smile, pose.get(Channel::Smile) * 100.),
                ],
            );
        }
        result
    }
}
