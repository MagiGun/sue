//! Registration of drawings imported as a layered eye or mouth.
use super::*;
use sue_core::txn::Rename;

fn sheet(layers: Vec<(&str, RasterTile2D)>) -> (Arena, EntityId, Vec<EntityId>) {
    let mut a = Arena::new();
    let (mut make, page) = doc::create_with_layers(
        &doc::NewPicture {
            width: SIZE[0],
            height: SIZE[1],
            paper: None,
            ..Default::default()
        },
        layers.into_iter().map(|(n, r)| (n.to_owned(), r)).collect(),
    )
    .unwrap();
    make.apply(&mut a).unwrap();
    let ids = picture::layers(&a, page);
    (a, page, ids)
}

pub(in crate::avatar) fn mouth() -> (Arena, EntityId, Vec<EntityId>) {
    sheet(vec![
        ("Face", image([2, 1, 46, 50], SKIN)),
        ("Mouth closed", image([14, 30, 34, 32], INK)),
        ("Mouth open", image([12, 20, 36, 44], INK)),
        ("Teeth", image([14, 21, 30, 25], [255; 4])),
        ("Tongue", image([18, 35, 34, 43], [213, 91, 71, 255])),
        ("Mouth smile", image([14, 27, 34, 39], INK)),
        ("Mouth smile crease", image([12, 25, 15, 28], INK)),
        ("Mouth smile crease R", image([33, 25, 36, 28], INK)),
    ])
}

#[test]
fn teeth_tongue_and_ink_share_lip_line_in_partial_speech() {
    let (a, p, ids) = mouth();
    let mut rig = Rig::suggest(&a, p);
    for clip in [None, Some(ids[2])] {
        for &i in &[3, 4] {
            rig.part_mut(ids[i]).unwrap().clip = clip;
        }
        let s = Studio::capture(&a, p, &rig).unwrap();
        assert_eq!(s.parts()[4].pivot, [26., 39.]);
        for v in [0.19, 0.25, 0.5, 1.] {
            for smile in [0., 1.] {
                let pose = Pose::default()
                    .with(Channel::MouthOpen, v)
                    .with(Channel::Smile, smile);
                for n in [2, 3, 4] {
                    let mesh = s.mesh(n).unwrap();
                    let (moved, opacity) = s.posed(n, pose).unwrap();
                    assert_eq!(opacity, 1.);
                    for (&[x, y], [u, w]) in mesh.vertices.iter().zip(moved) {
                        let top = 19. + 0.22 * 26.;
                        let expected = top + (y - top) * (0.22 + 0.78 * v)
                            - smile * ((x - 24.) / 26.).powi(2) * 0.076 * 46. * 0.26;
                        assert!(
                            (w - expected).abs() < 1e-4,
                            "{w} != {expected} for part {n} at {v}"
                        );
                        let dx = x - 24.;
                        assert!((u - x - dx * (smile * 0.09 * 0.26 - 0.05 * v)).abs() < 1e-4);
                    }
                }
            }
        }
        for i in [5, 6, 7] {
            assert_eq!(s.parts()[i].articulation, [24., 32.]);
        }
        assert_ne!(s.parts()[6].pivot, s.parts()[6].articulation);
    }
    rig.part_mut(ids[4]).unwrap().pivot = Some([0.25, 0.5]);
    let s = Studio::capture(&a, p, &rig).unwrap();
    assert_eq!(s.parts()[4].pivot, [12., 26.]);
    assert_eq!(s.parts()[4].articulation, [12., 26.]);
}

pub(in crate::avatar) fn painted_eye() -> (Arena, EntityId, Vec<EntityId>) {
    let mut outline = image([8, 14, 22, 27], INK);
    for y in 15..26 {
        for x in 9..21 {
            outline.bytes_mut().unwrap()[4 * (y * SIZE[0] as usize + x) + 3] = 0;
        }
    }
    sheet(vec![
        ("Face", image([1, 1, 46, 50], SKIN)),
        ("Eye L outline", outline.clone()),
        ("Eye L", image([9, 15, 21, 26], [255; 4])),
        ("Eye L line", outline),
        ("Iris L", image([12, 17, 19, 24], INK)),
        ("Iris L light", image([13, 18, 15, 20], [255; 4])),
    ])
}

#[test]
fn clip_to_the_white_between_two_hollow_outlines() {
    let (a, p, ids) = painted_eye();
    let mut rig = Rig::suggest(&a, p);
    let s = Studio::capture(&a, p, &rig).unwrap();
    assert_eq!(s.eye_clips(&rig), [(ids[4], ids[2]), (ids[5], ids[2])]);
    rig.part_mut(ids[2]).unwrap().role = Role::Static;
    assert!(s.eye_clips(&rig).is_empty());
    rig.part_mut(ids[2]).unwrap().role = Role::EyeL;
    rig.part_mut(ids[4]).unwrap().clip = Some(ids[3]);
    assert_eq!(s.eye_clips(&rig), [(ids[5], ids[2])]);
}

#[test]
fn intentional_hidden_expression_folders_and_hidden_references_differ() {
    let (mut a, p, ids) = sheet(vec![
        ("Lips", image([11, 20, 30, 24], INK)),
        ("Teeth", image([10, 20, 29, 26], INK)),
    ]);
    let (mut edit, group) = doc::new_folder(&a, p, Some(ids[1]), true);
    edit.apply(&mut a).unwrap();
    doc::set_folder(&a, ids[0], Some(group))
        .unwrap()
        .apply(&mut a)
        .unwrap();
    doc::set(group, picture::VISIBLE, false)
        .apply(&mut a)
        .unwrap();
    let check = |a: &Arena, want| {
        let rig = Rig::suggest(a, p);
        for id in &ids {
            assert_eq!(rig.part(*id).unwrap().role, want);
        }
    };
    for (name, expected) in [
        ("Reference", Role::Ignore),
        ("Mouth smile", Role::MouthSmile),
        ("Mouth open", Role::MouthOpen),
    ] {
        Rename::new(group, name).apply(&mut a).unwrap();
        check(&a, expected);
    }
    let (mut edit, outer) = doc::new_folder(&a, p, Some(group), true);
    edit.apply(&mut a).unwrap();
    Rename::new(outer, "Sketch").apply(&mut a).unwrap();
    check(&a, Role::Ignore);
    Rename::new(outer, "Head").apply(&mut a).unwrap();
    doc::set(outer, picture::DRAFT, true).apply(&mut a).unwrap();
    check(&a, Role::Ignore);
}
