//! Inspect the portable file and feed it back through the 3D importer.
use super::*;
use crate::{avatar::tests::portrait, figure::Body, model3d};
use expressions::Clip;

#[test]
fn clip_source_and_last_highlight_control_the_same_lid() {
    let (a, page, ids) = crate::avatar::tests::artwork::painted_eye();
    let mut rig = Rig::suggest(&a, page);
    for i in [4, 5] {
        rig.part_mut(ids[i]).unwrap().clip = Some(ids[2]);
    }
    let s = Studio::capture(&a, page, &rig).unwrap();
    let atlas = atlas::layout(&s).unwrap();
    let lid = eyes::Lid::plan(&s, &rig, &atlas, true).unwrap().unwrap();
    assert!(!lid.after(4));
    assert!(lid.after(5));
    for (index, paired) in [(1, false), (2, true), (3, false), (4, true), (5, true)] {
        assert_eq!(lid.target(index, &mut []), paired);
    }
}

#[test]
fn every_vowel_scales_the_teeth_and_tongue_around_the_whole_drawing() {
    let (a, page, _) = crate::avatar::tests::artwork::mouth();
    let rig = Rig::suggest(&a, page);
    let s = Studio::capture(&a, page, &rig).unwrap();
    let atlas = atlas::layout(&s).unwrap();
    let space = Space::new(&s, &rig).unwrap();
    let joints = Springs::new(&s, &rig, &space, &mut bones::nodes(), false).unwrap();
    let sheet = space.draw(&s, &rig, atlas, &joints).unwrap();
    for vowel in [Clip::A, Clip::I, Clip::U, Clip::E, Clip::O] {
        let [sx, sy] = vowel.vowel().unwrap();
        for i in [2, 3, 4] {
            let start = (0..i)
                .map(|n| s.mesh(n).unwrap().vertices.len())
                .sum::<usize>();
            for (j, [x, y]) in s.posed(i, vowel.pose()).unwrap().0.into_iter().enumerate() {
                let expected = space.point(
                    [24. + (x - 24.) * sx, 32. + (y - 32.) * sy],
                    Role::MouthOpen,
                );
                for (axis, target) in expected.into_iter().enumerate() {
                    let actual =
                        sheet.vertices[start + j][axis] + sheet.shapes[&vowel][start + j][axis];
                    assert!(
                        (target - actual).abs() < 0.00001,
                        "{vowel:?} part {i} vertex {j}"
                    );
                }
            }
        }
    }
}

fn sample() -> (Studio, Rig) {
    let (a, page, _) = portrait();
    let mut rig = Rig::load(&a, page).unwrap();
    rig.expressions.push((
        "Hello".into(),
        Pose::default()
            .with(Channel::BlinkL, 0.5)
            .with(Channel::Smile, 0.75),
    ));
    rig.expressions
        .push(("Tilt".into(), Pose::default().with(Channel::HeadRoll, 14.)));
    let mut studio = Studio::capture(&a, page, &rig).unwrap();
    studio.puppet.name = r"C:\private\portrait".into();
    (studio, rig)
}

fn header(bytes: &[u8]) -> Value {
    let word = |i: usize| u32::from_le_bytes(bytes[i..i + 4].try_into().unwrap()) as usize;
    assert_eq!(&bytes[..4], b"glTF");
    assert_eq!((word(4), word(8)), (2, bytes.len()));
    let end = 20 + word(12);
    assert_eq!(&bytes[16..20], b"JSON");
    assert_eq!(end % 4, 0);
    assert_eq!(end + word(end) + 8, bytes.len());
    assert_eq!(&bytes[end + 4..end + 8], b"BIN\0");
    let doc: Value = serde_json::from_slice(&bytes[20..end]).unwrap();
    assert!(!doc.to_string().contains("private"));
    for view in doc["bufferViews"].as_array().unwrap() {
        let off = view["byteOffset"].as_u64().unwrap();
        assert_eq!(off % 4, 0);
        assert!(off + view["byteLength"].as_u64().unwrap() <= word(end) as u64);
    }
    doc
}

#[test]
fn portable_bust_reopens_in_the_vrm_humanoid_importer() {
    let (mut studio, rig) = sample();
    let file = studio.vrm(&rig, &VrmOptions::default()).unwrap();
    assert!(!file.reduced);
    assert!(file.atlas.into_iter().all(|a| a <= 4096));
    assert_eq!(
        file.bytes,
        studio
            .export(&rig, super::super::Format::Vrm, 0, false)
            .unwrap()
    );
    let doc = header(&file.bytes);
    assert_eq!(doc["images"].as_array().unwrap().len(), 2);
    assert!(
        doc["images"]
            .as_array()
            .unwrap()
            .iter()
            .all(|i| i["uri"].is_null())
    );
    let ext = &doc["extensions"]["VRM"];
    assert_eq!(ext["meta"]["title"], "portrait");
    assert_eq!(ext["meta"]["author"], "Anonymous");
    assert_eq!(ext["meta"]["commercialUssageName"], "Disallow");
    assert_eq!(ext["meta"]["allowedUserName"], "OnlyAuthor");
    assert_eq!(ext["meta"]["licenseName"], "Redistribution_Prohibited");
    assert_eq!(
        ext["materialProperties"][0]["shader"],
        "VRM/UnlitTransparent"
    );
    assert_eq!(doc["materials"][0]["doubleSided"], false);
    let mesh = &doc["meshes"][0];
    assert_eq!(mesh["extras"], mesh["primitives"][0]["extras"]);
    let entity =
        model3d::import(file.bytes, "Portrait", "vrm", &|_| panic!("external path")).unwrap();
    let map = model3d::humanoid(Body::of(&entity).rig).unwrap();
    assert!(map.joints.iter().all(Option::is_some));
    // Read back, the drawings lie over each other in their own order.
    let finish = model3d::Materials::of(&entity).unwrap().slots()[0].finish;
    assert_eq!(finish.clear, crate::three::Clear::Pieces);
}

#[test]
fn credit_and_saved_face_bindings_are_explicit() {
    let (studio, rig) = sample();
    let options = VrmOptions {
        author: "  彩 - Muse  ".into(),
        commercial: true,
        ..Default::default()
    };
    let file = studio.vrm(&rig, &options).unwrap();
    let doc = header(&file.bytes);
    let ext = &doc["extensions"]["VRM"];
    assert_eq!(ext["meta"]["author"], "彩 - Muse");
    assert_eq!(ext["meta"]["commercialUssageName"], "Allow");
    for name in [
        "Neutral",
        "Blink",
        "Blink_R",
        "LookLeft",
        "LookRight",
        "LookUp",
        "LookDown",
        "A",
        "I",
        "U",
        "E",
        "O",
        "Joy",
        "Surprised",
        "Sue - Hello",
    ] {
        assert!(file.groups.iter().any(|n| n == name), "{name}");
    }
    // Only the eye on the viewer's left is painted. No bogus second eye.
    assert!(
        !file
            .groups
            .iter()
            .any(|s| s == "Blink_L" || s == "Sue - Tilt")
    );
    let hello = ext["blendShapeMaster"]["blendShapeGroups"]
        .as_array()
        .unwrap()
        .iter()
        .find(|group| group["name"] == "Sue - Hello")
        .unwrap();
    assert_eq!(hello["binds"][0]["weight"], 50.);
    assert_eq!(hello["binds"][1]["weight"], 75.);
    for author in ["a\nb".into(), "a".repeat(81)] {
        assert!(
            studio
                .vrm(
                    &rig,
                    &VrmOptions {
                        author,
                        commercial: false,
                        ..Default::default()
                    }
                )
                .is_err()
        );
    }
}

#[test]
fn masks_move_while_the_iris_keeps_its_shape() {
    let (studio, rig) = sample();
    let page = atlas::layout(&studio).unwrap();
    assert!(
        eyes::Lid::plan(&studio, &rig, &page, true)
            .unwrap()
            .is_some()
    );
    let space = Space::new(&studio, &rig).unwrap();
    let motion = Springs::new(&studio, &rig, &space, &mut bones::nodes(), true).unwrap();
    let sheet = space.draw(&studio, &rig, page, &motion).unwrap();
    let blink = &sheet.shapes[&Clip::RightEye];
    assert_eq!(sheet.vertices.len(), blink.len());
    assert!(
        sheet
            .weights
            .iter()
            .all(|w| (w.iter().sum::<f32>() - 1.).abs() < 1e-5)
    );
    for tri in &sheet.triangles {
        assert!(tri.iter().all(|&i| (i as usize) < sheet.vertices.len()));
    }
    let start: usize = (0..4).map(|i| studio.mesh(i).unwrap().vertices.len()).sum();
    let end = start + studio.mesh(4).unwrap().vertices.len();
    assert!(blink[start..end].iter().all(|p| *p == [0.; 3]));
    assert!(blink[end..end + 8].iter().any(|d| d[1] != 0.));
    assert!(
        sheet.shapes[&Clip::Left][start..end]
            .iter()
            .any(|d| d[0] != 0.)
    );
}

#[test]
fn smile_and_speech_never_expose_two_full_mouths() {
    let (studio, rig) = sample();
    let page = atlas::layout(&studio).unwrap();
    let space = Space::new(&studio, &rig).unwrap();
    let motion = Springs::new(&studio, &rig, &space, &mut bones::nodes(), true).unwrap();
    let sheet = space.draw(&studio, &rig, page, &motion).unwrap();
    let offset = (0..7)
        .map(|i| studio.mesh(i).unwrap().triangles.len())
        .sum::<usize>()
        + sheet.triangles.len()
        - (0..10)
            .map(|i| studio.mesh(i).unwrap().triangles.len())
            .sum::<usize>();
    let mut index = offset;
    for role in [Role::MouthClosed, Role::MouthOpen, Role::MouthSmile] {
        let i = studio
            .parts()
            .iter()
            .position(|part| rig.part(part.layer).unwrap().role == role)
            .unwrap();
        let [a, b, c] = sheet.triangles[index].map(|j| {
            let k = j as usize;
            let [x, y, _] = sheet.vertices[k];
            let [sx, sy, _] = sheet.shapes[&Clip::Smile][k];
            let [tx, ty, _] = sheet.shapes[&Clip::A][k];
            [x + sx + 0.45 * tx, y + sy + 0.45 * ty]
        });
        let area = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
        assert_eq!(area < 0., role == Role::MouthOpen, "{role:?}");
        index += studio.mesh(i).unwrap().triangles.len();
    }
}

#[test]
fn soft_hair_bones_stay_attached_and_can_be_disabled() {
    let (studio, mut rig) = sample();
    let options = VrmOptions::default();
    let animated = studio.vrm(&rig, &options).unwrap();
    assert_eq!(animated.springs, 1);
    let doc = header(&animated.bytes);
    let chain = &doc["extensions"]["VRM"]["secondaryAnimation"]["boneGroups"][0];
    assert_eq!(chain["center"], bones::HIPS);
    let root = chain["bones"][0].as_u64().unwrap() as usize;
    assert_eq!(doc["skins"][0]["joints"][21], root);
    assert_eq!(doc["nodes"][bones::HEAD]["children"][0], root);
    assert!(doc["nodes"][root + 1]["translation"][1].as_f64().unwrap() < 0.);
    let static_rig = studio
        .vrm(
            &rig,
            &VrmOptions {
                springs: false,
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(static_rig.springs, 0);
    let hair = rig
        .parts
        .iter_mut()
        .find(|item| item.role == Role::BackHair)
        .unwrap();
    hair.strength = 0.;
    assert_eq!(studio.vrm(&rig, &options).unwrap().springs, 0);
}

#[test]
fn user_permission_is_written_separately_from_commercial_and_redistribution() {
    let (studio, rig) = sample();
    for user in VrmUser::ALL {
        let result = studio
            .vrm(
                &rig,
                &VrmOptions {
                    user,
                    ..Default::default()
                },
            )
            .unwrap();
        let doc = header(&result.bytes);
        let meta = &doc["extensions"]["VRM"]["meta"];
        assert_eq!(meta["allowedUserName"], user.id());
        assert_eq!(meta["licenseName"], "Redistribution_Prohibited");
        assert_eq!(meta["commercialUssageName"], "Disallow");
    }
}
