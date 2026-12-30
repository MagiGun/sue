//! Bones, skins and blend shapes of a small jointed post.
use super::*;
use crate::figure;
use crate::three::Clear;

/// A post of three squares one over the other, a badge hung from its
/// upper bone, and a bone tip. The upper bone is turned a quarter since
/// the skin was made. `;more` takes other objects, `;links` their links.
const POST: &str = r#"; FBX 7.4.0 project file
FBXHeaderExtension: { FBXVersion: 7400 }
GlobalSettings: { Properties70: { P: "UnitScaleFactor","","","",100 } }
Objects: {
    Geometry: 10, "Geometry::Post", "Mesh" {
        Vertices: *27 { a: 0,0,0, 1,0,0, 0,1,0, 1,1,0, 0,2,0, 1,2,0, 5,0,0, 6,0,0, 5,1,0 }
        PolygonVertexIndex: *11 { a: 0,1,3,-3, 2,3,5,-5, 6,7,-9 }
    }
    Geometry: 11, "Geometry::Badge", "Mesh" {
        Vertices: *9 { a: 0,0,1, 1,0,1, 0,1,1 }
        PolygonVertexIndex: *3 { a: 0,1,-3 }
    }
    Geometry: 12, "Geometry::Wide", "Shape" {
        Indexes: *2 { a: 1,5 }
        Vertices: *6 { a: 0.5,0,0, 0,0.25,0 }
    }
    Model: 20, "Model::Post", "Mesh" { Properties70: { P: "Lcl Translation","","","",9,9,9 } }
    Model: 21, "Model::Badge", "Mesh" {}
    Model: 30, "Model::rig:Hips", "LimbNode" {}
    Model: 31, "Model::rig:Spine", "LimbNode" { Properties70: {
        P: "Lcl Translation","","","",0,1,0
        P: "Lcl Rotation","","","",0,0,90
    } }
    Model: 32, "Model::rig:Tip", "LimbNode" { Properties70: { P: "Lcl Translation","","","",0,1,0 } }
    Deformer: 40, "Deformer::Skin", "Skin" {}
    Deformer: 41, "SubDeformer::Hips", "Cluster" {
        Indexes: *6 { a: 0,1,2,3,900,4 }
        Weights: *6 { a: 1,1,0.5,2,1,0 }
        Transform: *16 { a: 1,0,0,0, 0,1,0,0, 0,0,1,0, 0,0,0,1 }
    }
    Deformer: 42, "SubDeformer::Spine", "Cluster" {
        Indexes: *4 { a: 2,3,4,5 }
        Weights: *4 { a: 0.5,2,1,1 }
        Transform: *16 { a: 1,0,0,0, 0,1,0,0, 0,0,1,0, 0,-1,0,1 }
    }
    Deformer: 43, "SubDeformer::Tip", "Cluster" {}
    Deformer: 50, "Deformer::Face", "BlendShape" {}
    Deformer: 51, "SubDeformer::face.Wide", "BlendShapeChannel" {
        Properties70: { P: "DeformPercent","Number","","A",25 }
    }
    Material: 60, "Material::Cloth", "" { Properties70: { P: "Opacity","Number","","A",0.5 } }
    AnimationCurve: 70, "AnimCurve::", "" { KeyValueFloat: *2 { a: 0,90 } } ;more
}
Connections: {
    C: "OO",10,20
    C: "OO",20,0
    C: "OO",11,21
    C: "OO",21,31
    C: "OO",30,0
    C: "OO",31,30
    C: "OO",32,31
    C: "OO",40,10
    C: "OO",41,40
    C: "OO",42,40
    C: "OO",43,40
    C: "OO",30,41
    C: "OO",31,42
    C: "OO",32,43
    C: "OO",50,10
    C: "OO",51,50
    C: "OO",12,51
    C: "OO",60,20 ;links
}
"#;

fn post(text: &str) -> Parsed {
    let gltf = read(text.as_bytes()).unwrap();
    // As the file Sue keeps says it, too.
    let kept = Gltf::read(&gltf.to_glb(), &never_read).unwrap();
    assert_eq!(kept.json["asset"]["generator"], "Sue rigged FBX 1");
    parse(&kept).unwrap()
}

/// Where the point the file has at `x`, `y` ended up.
fn moved_to(parsed: &Parsed, wanted: [f32; 3]) -> usize {
    let near = |p: &[f32; 3]| p.iter().zip(wanted).all(|(a, b)| (a - b).abs() < 1e-5);
    parsed
        .points
        .iter()
        .position(near)
        .unwrap_or_else(|| panic!("{wanted:?} in {:?}", parsed.points))
}

#[test]
fn a_skin_follows_its_bones_as_they_stand_in_the_file() {
    let parsed = post(POST);
    let bones: Vec<_> = parsed
        .bones
        .iter()
        .map(|(name, parent, at)| (name.as_str(), *parent, *at))
        .collect();
    assert_eq!(bones[0], ("rig:Hips", None, [0., 0., 0.]));
    assert_eq!(bones[1], ("rig:Spine", Some(0), [0., 1., 0.]));
    assert_eq!((bones[2].0, bones[2].1), ("rig:Tip", Some(1)));
    near(bones[2].2, [-1., 1., 0.]);
    // The mesh's own place does not matter: its bones have it. The lower
    // end stays, the upper one lies on its side.
    for (at, bone) in [([0., 0., 0.], 0), ([1., 0., 0.], 0), ([-1., 1., 0.], 1)] {
        let point = moved_to(&parsed, at);
        assert_eq!(parsed.skin[point][0], (bone, 1.), "{at:?}");
    }
    moved_to(&parsed, [-1., 2., 0.]);
    // Halfway between them, whatever the weights add up to.
    let half = moved_to(&parsed, [0.5, 1.5, 0.]);
    let [a, b, ..] = parsed.skin[half];
    assert_eq!([a, b], [(0, 0.5), (1, 0.5)]);
}

#[test]
fn loose_points_keep_to_the_root_and_a_hung_piece_to_its_bone() {
    let parsed = post(POST);
    // No bone holds the last triangle. It stands where the mesh does.
    let loose = moved_to(&parsed, [14., 9., 9.]);
    assert_eq!(parsed.skin[loose][0], (0, 1.));
    let badge = moved_to(&parsed, [0., 1., 1.]);
    assert_eq!(parsed.skin[badge][0], (1, 1.));
    moved_to(&parsed, [0., 2., 1.]);
}

#[test]
fn blend_shapes_come_in_as_sliders_turned_with_the_skin() {
    let parsed = post(POST);
    assert_eq!(parsed.morphs.len(), 1);
    let morph = &parsed.morphs[0];
    assert_eq!((morph.name.as_str(), morph.rest), ("Wide", 0.25));
    near(morph.moves[moved_to(&parsed, [1., 0., 0.])], [0.5, 0., 0.]);
    near(
        morph.moves[moved_to(&parsed, [-1., 2., 0.])],
        [-0.25, 0., 0.],
    );
    near(morph.moves[moved_to(&parsed, [0., 0., 0.])], [0.; 3]);
    // Without a skin the shape works on a model that is no figure.
    let still = POST
        .replace(r#"C: "OO",40,10"#, "")
        .replace(r#"C: "OO",21,31"#, "");
    let gltf = read(still.as_bytes()).unwrap();
    assert_eq!(gltf.json["asset"]["generator"], GENERATOR);
    let parsed = parse(&gltf).unwrap();
    assert!(parsed.bones.is_empty() && parsed.skin.is_empty());
    near(
        parsed.morphs[0].moves[moved_to(&parsed, [10., 9., 9.])],
        [0.5, 0., 0.],
    );
}

#[test]
fn a_rigged_file_opens_as_a_figure_whose_joints_turn() {
    let model = import(POST.as_bytes().to_vec(), "Post", "fbx", &never_read).unwrap();
    assert_eq!(model.class(), figure::CLASS);
    let pose = figure::Pose::of(&model);
    assert_eq!(pose.0.len(), 3);
    let finish = Materials::of(&model).unwrap().slots()[0].finish;
    assert_eq!((finish.clear, finish.opacity), (Clear::Through, 0.5));
    let top = |pose: &figure::Pose| {
        let turned = model
            .clone()
            .with_property(figure::POSE, sue_core::Value::from(pose.to_text()));
        drawn(&turned).positions
    };
    let still = top(&pose);
    let mut turned = pose.clone();
    turned.0[1][2] -= 90.;
    let upright = top(&turned);
    let highest = |points: &[[f32; 3]]| points.iter().fold(f32::MIN, |h, p| h.max(p[1]));
    assert_eq!(still.len(), upright.len());
    let apart = still
        .iter()
        .zip(&upright)
        .any(|(a, b)| (a[0] - b[0]).abs() > 0.5);
    assert!(apart && highest(&upright) > 1.9, "{}", highest(&upright));
}

#[test]
fn broken_skins_are_refused() {
    for (old, new) in [
        ("Weights: *4 { a: 0.5,2,1,1 }", "Weights: *3 { a: 0.5,2,1 }"),
        ("Weights: *4 { a: 0.5,2,1,1 }", ""),
        ("Indexes: *4 { a: 2,3,4,5 }", "Indexes: *4 { a: 2,3,4,-5 }"),
        (
            "Vertices: *6 { a: 0.5,0,0, 0,0.25,0 }",
            "Vertices: *3 { a: 0.5,0,0 }",
        ),
        ("0,-1,0,1 }", "0,inf,0,1 }"),
        (r#"C: "OO",30,0"#, r#"C: "OO",30,32"#),
    ] {
        let broken = POST.replacen(old, new, 1);
        assert_ne!(broken, POST);
        assert!(read(broken.as_bytes()).is_err(), "{old} => {new}");
    }
}
