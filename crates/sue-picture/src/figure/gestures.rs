//! Drawing references for dialogue and action. The appended presets share
//! the ordinary pose format. Hands are fitted by the existing hand rig, so
//! the same gestures also work on their own or as partial poses.

use super::human::at;
use super::{HEAD_JOINTS, HEAD_PRESETS, PRESETS, Pose};

pub(super) const FIRST_BODY: usize = 20;
pub(super) const FIRST_HAND: usize = 16;
pub(super) const FIRST_HEAD: usize = 7;

type Turn = [i16; 3];

struct Face {
    jaw: i16,
    /// Across and up, like the figure's gaze editor.
    gaze: [i16; 2],
}

impl Face {
    fn apply(&self, pose: &mut Pose, jaw: usize, eyes: [usize; 2]) {
        pose.0[jaw] = [f32::from(self.jaw), 0., 0.];
        let [across, up] = self.gaze.map(f32::from);
        for eye in eyes {
            pose.0[eye] = [-up, across, 0.];
        }
    }
}

pub(super) struct Gesture {
    /// Hips, spine, chest, neck, head.
    trunk: [Turn; 5],
    /// Clavicle, upper arm, forearm, wrist.
    left_arm: [Turn; 4],
    right_arm: [Turn; 4],
    /// Thigh, shin, foot.
    left_leg: [Turn; 3],
    right_leg: [Turn; 3],
    pub(super) hands: [usize; 2],
    face: Face,
}

impl Gesture {
    pub(super) fn pose(&self) -> Pose {
        let mut pose = Pose::rest();
        for (joint, turn) in pose.0.iter_mut().zip(self.trunk) {
            *joint = turn.map(f32::from);
        }
        for (side, (arm, leg)) in [
            (self.left_arm, self.left_leg),
            (self.right_arm, self.right_leg),
        ]
        .into_iter()
        .enumerate()
        {
            pose.0[at::SHOULDERS[side]] = arm[0].map(f32::from);
            for (i, joint) in at::ARMS[side].into_iter().enumerate() {
                pose.0[joint] = arm[i + 1].map(f32::from);
            }
            for (i, joint) in at::LEGS[side].into_iter().enumerate() {
                pose.0[joint] = leg[i].map(f32::from);
            }
        }
        self.face.apply(&mut pose, at::JAW, at::EYES);
        pose
    }
}

pub(super) fn body(index: usize) -> Option<&'static Gesture> {
    BODIES.get(index.checked_sub(FIRST_BODY)?)
}

const BODIES: [Gesture; PRESETS.len() - FIRST_BODY] = [
    // Questioning shrug. An uneven lift, both palms up and the head answering the higher shoulder.
    Gesture {
        trunk: [
            [0, -5, 0],
            [-4, 3, 2],
            [-3, 7, -3],
            [4, -2, -7],
            [5, -3, -8],
        ],
        left_arm: [[-3, -6, 14], [-45, 7, -19], [-103, 70, 0], [61, 25, 23]],
        right_arm: [[-3, 3, -10], [-45, -4, 5], [-90, -90, 0], [31, -25, -5]],
        left_leg: [[-2, 10, -2], [9, 0, 0], [-7, 0, 2]],
        right_leg: [[-6, -6, 3], [10, 0, 0], [-4, 0, -3]],
        hands: [16, 16],
        face: Face {
            jaw: 5,
            gaze: [-5, 6],
        },
    },
    // Stop signal. Open left palm forward, right arm back to counter the reach.
    Gesture {
        trunk: [[0, -6, 0], [-5, -6, -4], [-3, -6, -3], [3, 8, 2], [4, 6, 2]],
        left_arm: [[0, -12, 7], [-17, 14, 65], [-87, 20, 0], [-15, -25, 35]],
        right_arm: [[0, -6, -2], [27, -5, -14], [-16, 6, 0], [6, 4, -3]],
        left_leg: [[-13, 8, -3], [18, 0, 0], [-5, 0, 3]],
        right_leg: [[4, -15, 1], [11, 0, 0], [-15, 0, -1]],
        hands: [7, 1],
        face: Face {
            jaw: 9,
            gaze: [4, 1],
        },
    },
    // Reading a book. Hands on either side of an open book, eyes below the head turn.
    Gesture {
        trunk: [[0, 2, 0], [4, -5, 1], [6, -6, -2], [13, 0, 1], [12, -2, 2]],
        left_arm: [[4, -8, 3], [-11, 0, 8], [-103, -10, 0], [-24, 8, 14]],
        right_arm: [[5, 7, -4], [-13, 5, -10], [-98, 10, 0], [-29, -10, -17]],
        left_leg: [[-2, 5, 0], [7, 0, 0], [-5, 0, 0]],
        right_leg: [[-8, -9, 5], [9, 0, 0], [-2, 0, -5]],
        hands: [20, 20],
        face: Face {
            jaw: 1,
            gaze: [3, -25],
        },
    },
    // Shading the eyes. The right hand spans the brow with the palm down, looking into the light.
    Gesture {
        trunk: [[0, 7, 0], [5, 7, 2], [4, 9, 5], [-7, 3, 0], [-6, 6, -4]],
        left_arm: [[0, 4, 3], [18, 0, 16], [-23, 0, 0], [-3, 2, 0]],
        right_arm: [[0, 12, -13], [-62, -65, -69], [-99, 0, 0], [-27, -25, 31]],
        left_leg: [[-13, 9, -6], [14, 0, 0], [-2, 0, 6]],
        right_leg: [[6, -14, -1], [6, 0, 0], [-12, 0, 1]],
        hands: [1, 0],
        face: Face {
            jaw: 4,
            gaze: [8, 5],
        },
    },
    // Boxing guard. A staggered stance, knees soft, right fist at the cheek and left fist ahead.
    Gesture {
        trunk: [
            [0, -19, 0],
            [9, -9, 1],
            [8, -7, -5],
            [-4, 16, 3],
            [-6, 14, 3],
        ],
        left_arm: [[0, -17, 14], [-25, 21, 36], [-133, 50, 0], [27, 21, 8]],
        right_arm: [[0, 10, -9], [-57, 10, 6], [-108, 20, 0], [-32, -18, 10]],
        left_leg: [[-32, 11, -5], [33, 0, 0], [-2, 0, 5]],
        right_leg: [[-6, -13, -7], [33, 0, 0], [-25, 3, 6]],
        hands: [2, 2],
        face: Face {
            jaw: 0,
            gaze: [5, 6],
        },
    },
    // Drawing a bow. Left arm almost straight, string hand below the jaw, eyes down the arrow.
    Gesture {
        trunk: [[0, -8, 0], [-2, 4, 0], [-3, 7, -1], [0, 34, 0], [3, 29, -3]],
        left_arm: [[0, -8, 5], [-1, -5, 103], [-10, -50, 0], [-3, -25, -3]],
        right_arm: [[0, -12, -10], [-95, -10, -19], [-113, 40, 0], [12, -25, 11]],
        left_leg: [[-3, 17, 0], [9, 0, 0], [-6, 0, 0]],
        right_leg: [[-5, -12, 0], [9, 0, 0], [-4, 0, 0]],
        hands: [6, 19],
        face: Face {
            jaw: 0,
            gaze: [10, 1],
        },
    },
];

// Separate turns for the neck and skull. Jaw and gaze are joint motion,
// leaving the artist's expression sliders and face proportions untouched.
struct Head {
    neck: Turn,
    skull: Turn,
    face: Face,
}

const HEADS: [Head; HEAD_PRESETS.len() - FIRST_HEAD] = [
    // Side glance. The eyes look back against the head turn.
    Head {
        neck: [1, 12, 0],
        skull: [3, 8, 5],
        face: Face {
            jaw: 0,
            gaze: [-29, -3],
        },
    },
    // Calling out.
    Head {
        neck: [-8, -22, 0],
        skull: [-5, -16, 3],
        face: Face {
            jaw: 25,
            gaze: [-10, -9],
        },
    },
    // Defiant stare. Chin down, eyes up.
    Head {
        neck: [10, -6, 2],
        skull: [12, 7, -5],
        face: Face {
            jaw: 0,
            gaze: [0, 24],
        },
    },
    // Startled. The neck pulls back first.
    Head {
        neck: [-16, 6, -4],
        skull: [6, 9, 7],
        face: Face {
            jaw: 16,
            gaze: [12, -10],
        },
    },
    // Listening closely. Turn one ear toward the speaker.
    Head {
        neck: [6, -14, 18],
        skull: [4, -11, 8],
        face: Face {
            jaw: 4,
            gaze: [8, -8],
        },
    },
];

pub(super) fn head(index: usize) -> Option<Pose> {
    let head = HEADS.get(index.checked_sub(FIRST_HEAD)?)?;
    let mut pose = Pose(vec![[0.; 3]; HEAD_JOINTS.len()]);
    pose.0[0] = head.neck.map(f32::from);
    pose.0[1] = head.skull.map(f32::from);
    head.face.apply(&mut pose, 2, [5, 6]);
    Some(pose)
}

#[cfg(test)]
mod tests;
