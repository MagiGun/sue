//! A take from an FBX file as a clip: each bone's turn since the rest
//! becomes its channels, so the rest itself is all zeros.

use super::names;
use super::{Channel, Clip, Error, Joint, Mat3, Point, retarget::Binding};
use crate::figure::human::at;
use crate::figure::{IDENTITY, mul, transpose};
use crate::model3d::Take;

/// The angles of `m` about Z, then Y, then X, as [`CHANNELS`] has them.
fn angles(m: &Mat3) -> Point {
    let level = m[0][0].hypot(m[1][0]);
    let y = (-m[2][0]).atan2(level);
    let (z, x) = if level < 1e-6 {
        (0., (-m[1][2]).atan2(m[1][1]))
    } else {
        (m[1][0].atan2(m[0][0]), m[2][1].atan2(m[2][2]))
    };
    [z, y, x].map(f32::to_degrees)
}

const CHANNELS: [Channel; 3] = [
    Channel::Rotation(2),
    Channel::Rotation(1),
    Channel::Rotation(0),
];

/// The names without what all of them begin with, up to a separator:
/// the character's own name, or the letters a rig marks its bones by.
fn plain(names: &[&str]) -> Vec<String> {
    let first = names.first().copied().unwrap_or_default();
    let common = names.iter().fold(first, |common, name| {
        let same = common
            .char_indices()
            .zip(name.chars())
            .find(|((_, a), b)| a != b)
            .map_or(common.len().min(name.len()), |((at, _), _)| at);
        &common[..same]
    });
    let marks = [':', '_', '-', ' ', '|'];
    // A root named as the character is: the others follow its name.
    let named = names.iter().any(|name| name.len() > common.len())
        && names
            .iter()
            .all(|name| name.len() == common.len() || name[common.len()..].starts_with(marks));
    let cut = if named && !common.is_empty() {
        common.len() + 1
    } else {
        common.rfind(marks).map_or(0, |at| at + 1)
    };
    names
        .iter()
        .map(|name| name.get(cut..).unwrap_or(name).replace(' ', "_"))
        .collect()
}

pub(super) fn read(take: &Take) -> Result<Clip, Error> {
    let count = take.bones.len();
    let names: Vec<&str> = take.bones.iter().map(|bone| bone.0.as_str()).collect();
    let joints: Vec<Joint> = take
        .bones
        .iter()
        .zip(plain(&names))
        .enumerate()
        .map(|(index, ((_, parent, at), name))| {
            let from = parent.map_or([0.; 3], |parent| take.bones[parent].2);
            let turns = CHANNELS;
            Joint {
                name,
                parent: *parent,
                offset: [0, 1, 2].map(|i| at[i] - from[i]),
                end: None,
                first: if index == 0 { 0 } else { index * 3 + 3 },
                channels: if index == 0 {
                    [0, 1, 2]
                        .map(Channel::Position)
                        .into_iter()
                        .chain(turns)
                        .collect()
                } else {
                    turns.to_vec()
                },
            }
        })
        .collect();
    // The hips carry the body even where a still root carries the hips.
    let carrier = names::slots(&joints)?[at::HIPS].unwrap_or(0);
    let binding = Binding::new(&joints)?;
    let width = count * 3 + 3;
    let mut motion = Vec::with_capacity(take.at.len() / count * width);
    for (places, turns) in take
        .at
        .chunks_exact(count)
        .zip(take.turns.chunks_exact(count))
    {
        motion.extend(places[carrier]);
        for (turn, (_, parent, _)) in turns.iter().zip(&take.bones) {
            let above = parent.map_or(IDENTITY, |parent| turns[parent]);
            motion.extend(angles(&mul(&transpose(&above), turn)));
        }
    }
    Ok(Clip {
        joints,
        binding,
        width,
        time: take.time,
        motion,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bones_lose_what_all_their_names_begin_with() {
        assert_eq!(
            plain(&["Bip001 Pelvis", "Bip001 L Thigh", "Bip001 R Thigh"]),
            ["Pelvis", "L_Thigh", "R_Thigh"]
        );
        assert_eq!(plain(&["Hero_Hips", "Hero_Spine"]), ["Hips", "Spine"]);
        assert_eq!(plain(&["LeftArm", "LeftLeg"]), ["LeftArm", "LeftLeg"]);
        assert_eq!(
            plain(&["Character1", "Character1_Hips", "Character1_Spine"]),
            ["Character1", "Hips", "Spine"]
        );
        assert_eq!(plain(&["\u{e9}_a", "\u{e8}_b"]), ["\u{e9}_a", "\u{e8}_b"]);
        assert_eq!(plain(&["DEF-hand.L"]), ["hand.L"]);
    }

    #[test]
    fn angles_give_the_turn_back_also_straight_up() {
        for turn in [
            [10., 20., 30.],
            [-120., 80., 170.],
            [40., 90., 0.],
            [0., -90., 25.],
        ] {
            let m = crate::figure::euler(turn);
            let [z, y, x] = angles(&m);
            let again = crate::figure::euler([x, y, z]);
            for (a, b) in m.iter().flatten().zip(again.iter().flatten()) {
                assert!((a - b).abs() < 1e-4, "{turn:?}: {m:?} {again:?}");
            }
        }
    }

    /// Hips, a spine, a left arm whose bones are turned a quarter in the
    /// file, and legs, over two frames from the first `;key` on.
    fn walker() -> String {
        const FRAME: i64 = 46_186_158_000 / 24;
        let mut objects = String::new();
        let mut links = String::new();
        let bones: [(&str, usize, [i32; 3]); 9] = [
            ("Hips", 0, [0, 90, 0]),
            ("Spine", 1, [0, 20, 0]),
            ("LeftArm", 2, [15, 30, 0]),
            ("LeftForeArm", 3, [0, -30, 0]),
            ("LeftHand", 4, [0, -25, 0]),
            ("LeftUpLeg", 1, [10, -5, 0]),
            ("LeftLeg", 6, [0, -40, 0]),
            ("LeftFoot", 7, [0, -40, 0]),
            ("RightUpLeg", 1, [-10, -5, 0]),
        ];
        for (index, (name, parent, [x, y, z])) in bones.into_iter().enumerate() {
            let id = index + 1;
            let turned = if name == "LeftArm" { 90 } else { 0 };
            objects += &format!(
                r#"Model: {id}, "Model::Hero_{name}", "LimbNode" {{ Properties70: {{
                    P: "Lcl Translation","","","",{x},{y},{z}
                    P: "PreRotation","","","",0,0,{turned} }} }} "#
            );
            links += &format!("C: \"OO\",{id},{parent}\n");
        }
        for (id, model, what, axis, values) in [
            (100, 3, "Lcl Rotation", "Y", "0,40"),
            (110, 4, "Lcl Rotation", "Z", "10,-50"),
            (120, 1, "Lcl Translation", "Y", "90,70"),
        ] {
            let curve = id + 1;
            objects += &format!(
                r#"AnimationCurveNode: {id}, "AnimCurveNode::T", "" {{}}
                AnimationCurve: {curve}, "AnimCurve::", "" {{
                    KeyTime: *2 {{ a: {},{} }}
                    KeyValueFloat: *2 {{ a: {values} }}
                    KeyAttrFlags: *1 {{ a: 8456 }}
                    KeyAttrDataFloat: *4 {{ a: 0,0,0,0 }}
                    KeyAttrRefCount: *1 {{ a: 2 }} }} "#,
                FRAME * 1000,
                FRAME * 1002,
            );
            links += &format!(
                "C: \"OP\",{curve},{id},\"d|{axis}\"\nC: \"OP\",{id},{model},\"{what}\"\nC: \"OO\",{id},200\n"
            );
        }
        format!(
            r#"; FBX 7.4.0 project file
            FBXHeaderExtension: {{ FBXVersion: 7400 }}
            GlobalSettings: {{ Properties70: {{ P: "TimeMode","enum","","",11 }} }}
            Objects: {{ {objects} AnimationLayer: 200, "AnimLayer::Base", "" {{}} }}
            Connections: {{ {links} }}"#
        )
    }

    #[test]
    fn a_take_moves_a_figure_as_the_same_motion_in_a_bvh_does() {
        let text = "HIERARCHY ROOT Hips { OFFSET 0 90 0 CHANNELS 6 Xposition Yposition Zposition Zrotation Xrotation Yrotation
            JOINT Spine { OFFSET 0 20 0 CHANNELS 1 Zrotation
              JOINT LeftArm { OFFSET 15 30 0 CHANNELS 1 Xrotation
                JOINT LeftForeArm { OFFSET 30 0 0 CHANNELS 1 Zrotation
                  JOINT LeftHand { OFFSET 25 0 0 CHANNELS 1 Zrotation End Site { OFFSET 0 0 0 } } } } }
            JOINT LeftUpLeg { OFFSET 10 -5 0 CHANNELS 1 Zrotation
              JOINT LeftLeg { OFFSET 0 -40 0 CHANNELS 1 Zrotation
                JOINT LeftFoot { OFFSET 0 -40 0 CHANNELS 1 Zrotation End Site { OFFSET 0 0 0 } } } }
            JOINT RightUpLeg { OFFSET -10 -5 0 CHANNELS 1 Zrotation End Site { OFFSET 0 0 0 } } }
            MOTION Frames: 3 Frame Time: 0.0416666667
            0 90 0 0 0 0 0 0 10 0 0 0 0 0
            0 80 0 0 0 0 0 -20 -20 0 0 0 0 0
            0 70 0 0 0 0 0 -40 -50 0 0 0 0 0";
        let wanted = super::super::parse(text.as_bytes()).unwrap();
        let found = super::super::open(walker().as_bytes()).unwrap();
        assert_eq!(found.frame_count(), 3);
        assert!((found.fps() - 24.).abs() < 1e-9);
        assert_eq!(found.mapped_joints(), wanted.mapped_joints());
        let body = crate::figure::Body::default();
        let base = body.standing();
        for frame in 0..3 {
            let [a, b] =
                [&wanted, &found].map(|clip| clip.sample(frame, &base, &body, false).unwrap());
            for (joint, (a, b)) in a.0.iter().zip(&b.0).enumerate() {
                let [a, b] = [a, b].map(|turn| crate::figure::euler(*turn));
                for (a, b) in a.iter().flatten().zip(b.iter().flatten()) {
                    assert!(
                        (a - b).abs() < 1e-3,
                        "frame {frame}, joint {joint}: {a} {b}"
                    );
                }
            }
            let [a, b] = [&wanted, &found].map(|clip| clip.root_delta(frame, &body).unwrap());
            assert!(
                a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-4),
                "{a:?} {b:?}"
            );
        }
    }

    #[test]
    fn a_file_whose_bones_stand_still_says_so() {
        let still = walker().replace("AnimationCurveNode", "Constraint");
        let why = super::super::open(still.as_bytes()).unwrap_err();
        assert_eq!(why, tr!("model-fbx-still"));
        let broken = walker().replacen(
            "KeyValueFloat: *2 { a: 0,40 }",
            "KeyValueFloat: *1 { a: 0 }",
            1,
        );
        assert!(super::super::open(broken.as_bytes()).is_err());
    }
}
