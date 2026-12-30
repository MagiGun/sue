mod rig;
mod wire;

use super::*;
use crate::model3d::{Materials, file_of, import, parse, surface_of};

const LANTERN: &[u8] = include_bytes!("mini-lantern.fbx");
const TRI: &str = r#"; FBX 7.4.0 project file
FBXHeaderExtension: { FBXVersion: 7400 }
GlobalSettings: { Properties70: { P: "UnitScaleFactor","","","",100 } }
Objects: {
    Geometry: 9007199254740993, "Geometry::Badge", "Mesh" {
        Vertices: *9 { a: 1,0,0, 0,1,0, 0,0,0 }
        PolygonVertexIndex: *3 { a: 0,1,-3 }
        LayerElementNormal: 0 {
            MappingInformationType: "ByVertice"
            ReferenceInformationType: "IndexToDirect"
            Normals: *3 { a: 1,0,1 }
            NormalsIndex: *3 { a: 0,0,0 }
        }
        LayerElementUV: 0 {
            MappingInformationType: "ByPolygonVertex"
            ReferenceInformationType: "Direct"
            UV: *6 { a: 1,0, 0,1, 0,0 }
        }
    }
    Model: 9007199254740992, "Model::Badge", "Mesh" { Properties70: { ;child
    } }
    Model: 3, "Model::Group", "Null" { Properties70: { ;parent
    } }
    Material: 4, "Material::Ink", "" {
        Properties70: { P: "DiffuseColor","Color","","A",0.25,0.5,1 }
    }
    Texture: 5, "Texture::Print", "" { FileName: "../outside.png" }
    Video: 6, "Video::Print", "Clip" { RelativeFilename: "../outside.png" }
}
Connections: {
    C: "OO",9007199254740993,9007199254740992
    C: "OO",9007199254740992,3
    C: "OO",3,0
    C: "OO",4,9007199254740992
    C: "OO",6,5
    C: "OP",5,4,"DiffuseColor"
}
"#;

fn never_read(_: &str) -> Option<Vec<u8>> {
    panic!("FBX imports must not open a file beside the model")
}

fn near(value: [f32; 3], expected: [f32; 3]) {
    assert!(
        value
            .iter()
            .zip(expected)
            .all(|(v, e)| (v - e).abs() < 1.0e-5),
        "{value:?} != {expected:?}"
    );
}

/// What a model, or a figure in its pose, is drawn from.
fn drawn(model: &sue_core::Entity) -> Box<crate::three::Surface> {
    match crate::three::shape_of(model, &Placement::default()) {
        Some(crate::three::Shape::Surface(surface, _)) => surface,
        _ => panic!("no surface"),
    }
}

fn first(text: &str) -> [f32; 3] {
    let model = read(text.as_bytes()).unwrap();
    parse(&model).unwrap().points[0]
}

#[test]
fn lantern_reopens_as_a_portable_model_with_named_paintable_surfaces() {
    let entity = import(LANTERN.to_vec(), "Lantern", "FBX", &never_read).unwrap();
    let (bytes, format) = file_of(&entity).unwrap();
    assert_eq!(format, "glb");
    let model = Gltf::read(bytes, &never_read).unwrap();
    assert_eq!(model.json["nodes"].as_array().unwrap().len(), 7);
    let parsed = parse(&model).unwrap();
    assert_eq!(parsed.tris.len(), 84 * 3);
    let paint = Materials::of(&entity).unwrap();
    let slots: Vec<_> = paint
        .slots()
        .iter()
        .map(|s| (s.name.as_str(), s.faces, s.mapped))
        .collect();
    assert_eq!(
        slots,
        [
            ("Saffron paper", 8, 8),
            ("Midnight enamel", 20, 20),
            ("Brass", 56, 56)
        ]
    );
    assert_eq!(paint.uv_of(0), Some([[0., 1.], [1., 1.], [1., 0.]]));
    let (surface, _) = surface_of(&entity, &Placement::default()).unwrap();
    assert_eq!(surface.positions.len(), 84 * 3);
    assert!(
        surface
            .positions
            .iter()
            .any(|p| (p[1] - 1.70).abs() < 1.0e-5)
    );
    assert!(
        surface
            .positions
            .iter()
            .any(|p| (p[1] - 0.003).abs() < 1.0e-5)
    );
    // The lower cap is a negatively scaled instance of the upper cap.
    for (face, n) in surface
        .positions
        .as_chunks::<3>()
        .0
        .iter()
        .zip(surface.normals.iter().step_by(3))
    {
        let [a, b, c] = face.map(|p| p.map(f64::from));
        let normal = transform::cross(transform::sub(b, a), transform::sub(c, a));
        near(transform::unit(normal).unwrap(), *n);
    }
}

#[test]
fn mirror_inverse_transpose_and_placement_keep_authored_corner_normals() {
    let text = TRI.replace(";child", r#"P: "Lcl Scaling","","","",-2,1,1"#);
    let model = import(text.into_bytes(), "Badge", "fbx", &never_read).unwrap();
    let place = Placement {
        turn: [90., 0., 0.],
        ..Default::default()
    };
    let (surface, _) = surface_of(&model, &place).unwrap();
    near(surface.positions[0], [0., 0., 2.]);
    near(surface.normals[0], [0.8944272, 0., 0.4472136]);
    let paint = Materials::of(&model).unwrap();
    assert_eq!(paint.slots()[0].picture, None);
    assert_eq!(paint.uv_of(0), Some([[1., 1.], [0., 1.], [0., 0.]]));
    // Existing glTF imports retain their own computed crease behavior.
    let mut gltf = read(TRI.as_bytes()).unwrap();
    gltf.json["asset"]["generator"] = serde_json::json!("Other");
    assert!(parse(&gltf).unwrap().fbx_normals.is_empty());
}

#[test]
fn parent_scaling_modes_and_non_inherited_geometric_offsets() {
    for (mode, y) in [(0, 2.), (1, 3.), (2, 1.)] {
        let text = TRI
            .replace(
                ";parent",
                r#"
            P: "Lcl Scaling","","","",2,3,1
            P: "GeometricTranslation","","","",1000,0,0"#,
            )
            .replace(
                ";child",
                &format!(
                    r#"
            P: "Lcl Translation","","","",4,0,0
            P: "Lcl Rotation","","","",0,0,90
            P: "InheritType","","","",{mode}"#
                ),
            );
        near(first(&text), [8., y, 0.]);
    }
}

#[test]
fn pivots_pre_post_orders_and_z_up_units_are_applied_once() {
    let text = TRI.replace(
        ";child",
        r#"
        P: "Lcl Scaling","","","",2,1,1
        P: "ScalingPivot","","","",2,0,0
        P: "ScalingOffset","","","",1,0,0
        P: "RotationPivot","","","",-1,0,0
        P: "RotationOffset","","","",0,3,0
        P: "PreRotation","","","",0,0,90
        P: "Lcl Rotation","","","",0,0,90
        P: "PostRotation","","","",0,0,90
        P: "Lcl Translation","","","",4,0,0
        P: "GeometricTranslation","","","",1,0,0"#,
    );
    near(first(&text), [3., 7., 0.]);
    let z_up = text.replace(
        r#""UnitScaleFactor","","","",100"#,
        r#""UnitScaleFactor","","","",1
        P: "UpAxis","","","",2
        P: "FrontAxis","","","",1
        P: "FrontAxisSign","","","",-1"#,
    );
    near(first(&z_up), [0.03, 0., -0.07]);
    let orders = TRI.replace(";child", r#"P: "Lcl Rotation","","","",90,0,90"#);
    near(first(&orders), [0., 1., 0.]);
    near(
        first(&orders.replace(
            r#"P: "Lcl Rotation""#,
            r#"P: "RotationOrder","","","",5 P: "Lcl Rotation""#,
        )),
        [0., 0., 1.],
    );
}

#[test]
fn malformed_layers_graphs_numbers_and_unbounded_input_are_rejected() {
    for (old, new) in [
        ("7400", "6100"),
        ("*9", "*9000000000"),
        ("*9", "*8"),
        ("1,0,0, 0,1,0", "NaN,0,0, 0,1,0"),
        ("0,1,-3", "0,1,2"),
        ("0,1,-3", "0,1,-2147483648"),
        ("0,1,-3", "0,1,-1"),
        ("0,1,-3", "0,1.5,-3"),
        ("0,0,0 }", "0,0,0 } garbage"),
        ("NormalsIndex: *3 { a: 0,0,0", "NormalsIndex: *3 { a: 0,2,0"),
        ("ByPolygonVertex", "ByEdge"),
        ("1,0, 0,1, 0,0", "1,0, 0,inf, 0,0"),
        ("\"OO\",3,0", "\"OO\",3,9007199254740992"),
        ("\"OO\",3,0", "\"OO\",3,100"),
        (";child", r#"P: "Lcl Scaling","","","",0,1,1"#),
        (";child", r#"P: "RotationOrder","","","",6"#),
        (";parent", r#"P: "InheritType","","","",1.1"#),
        ("\"UnitScaleFactor\"", "\"UpAxis\""),
    ] {
        let broken = TRI.replacen(old, new, 1);
        assert_ne!(broken, TRI);
        assert!(read(broken.as_bytes()).is_err(), "{old} => {new}");
    }
    let deep = format!(
        "{}{}",
        "Outer: { ".repeat(MAX_DEPTH + 1),
        "}".repeat(MAX_DEPTH + 1)
    );
    assert_eq!(read(deep.as_bytes()).err(), Some(large()));
    let too_many = TRI.replace(
        "Connections: {",
        &format!(
            "Connections: {{ {}",
            "C: \"OO\",9007199254740993,9007199254740992\n".repeat(1024)
        ),
    );
    assert_eq!(read(too_many.as_bytes()).err(), Some(large()));
}

#[test]
fn what_only_moves_a_model_is_left_out_and_a_file_without_a_mesh_says_so() {
    let plain = read(TRI.as_bytes()).unwrap().json;
    for kind in ["AnimationCurve", "Constraint", "NodeAttribute"] {
        let text = TRI.replace(
            "Objects: {",
            &format!("Objects: {{ {kind}: 100,\"Name\",\"\""),
        );
        assert_eq!(read(text.as_bytes()).unwrap().json, plain, "{kind}");
    }
    for kind in ["NurbsCurve", "NurbsSurface"] {
        let text = TRI.replacen("\"Mesh\"", &format!("\"{kind}\""), 1);
        assert_eq!(read(text.as_bytes()).err(), Some(tr!("model-fbx-mesh")));
    }
}

#[test]
fn a_face_with_no_area_is_left_out_and_a_crossing_one_is_drawn() {
    let faces = |corners: &str, count: usize| {
        let text = TRI
            .replace(
                "*9 { a: 1,0,0, 0,1,0, 0,0,0 }",
                "*12 { a: 1,0,0, 0,1,0, 0,0,0, 1,1,0 }",
            )
            .replace("*3 { a: 1,0,1 }", "*3 { a: 0,0,1 }")
            .replace(
                "NormalsIndex: *3 { a: 0,0,0 }",
                "NormalsIndex: *4 { a: 0,0,0,0 }",
            )
            .replace("ByPolygonVertex", "AllSame")
            .replace("*3 { a: 0,1,-3 }", &format!("*{count} {{ a: {corners} }}"));
        parse(&read(text.as_bytes()).unwrap()).unwrap().tris.len() / 3
    };
    assert_eq!(faces("0,1,-3", 3), 1);
    assert_eq!(faces("0,1,-3, 1,1,-3, 2,-1", 8), 1);
    assert_eq!(faces("0,1,-3, 0,1,3,-3", 7), 3);
}

#[test]
#[ignore = "Set SUE_FBX_SAMPLE to a local FBX 7.x file, or several with ;"]
fn real_files() {
    for path in std::env::var("SUE_FBX_SAMPLE").unwrap().split(';') {
        real_file(std::path::Path::new(path));
    }
}

fn real_file(path: &std::path::Path) {
    eprintln!("{}", path.display());
    assert!(std::fs::metadata(path).unwrap().len() <= MAX_FILE as u64);
    let bytes = std::fs::read(path).unwrap();
    let model = import(bytes, "Reference", "fbx", &never_read).unwrap();
    let (glb, ext) = file_of(&model).unwrap();
    assert_eq!(ext, "glb");
    let surface = drawn(&model);
    assert!(!surface.indices.is_empty());
    assert!(surface.positions.iter().flatten().all(|n| n.is_finite()));
    let materials = Materials::of(&model).unwrap();
    let gltf = Gltf::read(glb, &never_read).unwrap();
    let parsed = parse(&gltf).unwrap();
    eprintln!(
        "{} triangles, {} GLB bytes, {} textures, {} bones, {} shapes, {} by class",
        surface.indices.len() / 3,
        glb.len(),
        surface.textures.len(),
        parsed.bones.len(),
        parsed.morphs.len(),
        model.class()
    );
    if let Some(folder) = std::env::var_os("SUE_FBX_SHOTS") {
        let view = crate::three::View3D::default();
        let buffers =
            crate::three::render_model(&model, &view, [900, 900], &Placement::default()).unwrap();
        let picture = crate::three::draw(&buffers, &view).unwrap();
        let name = path.with_extension("png");
        let name = std::path::Path::new(&folder).join(name.file_name().unwrap());
        std::fs::write(&name, sue_io::encode_png(&picture).unwrap()).unwrap();
        let points = surface.positions.iter().map(|p| format!("{p:?}\n"));
        std::fs::write(name.with_extension("txt"), points.collect::<String>()).unwrap();
    }
    for slot in materials.slots() {
        eprintln!(
            "{}: {} faces, {} mapped, texture {:?}",
            slot.name, slot.faces, slot.mapped, slot.picture
        );
    }
}
