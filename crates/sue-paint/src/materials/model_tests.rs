//! Exercise the on-disk material library after the source folder moves.

use super::*;
use crate::{figure, model3d};
use sue_platform::fs;

fn reopen(folder: &Path, path: &Path) -> Entity {
    let material = library(Some(folder))
        .into_iter()
        .find(|item| matches!(&item.source, Source::File(saved) if saved == path))
        .expect("the saved file is listed in the palette");
    assert_eq!(material.kind, OBJECT);
    assert_eq!(material.placement, Placement::Model);
    model_of(&material).expect("the material still opens")
}

#[test]
fn registered_obj_keeps_materials_and_pixels_after_the_source_folder_moves() {
    let root = std::env::temp_dir().join(format!("sue-model-{}", EntityId::new()));
    let source = root.join("source");
    let path = source.join("Pyramid.obj");
    let (obj, mtl) = model3d::sample::painted_obj();
    let png = model3d::sample::four_colors_png();
    fs::create_dir_all(&source).unwrap();
    fs::write(&path, &obj).unwrap();
    fs::write(source.join("pyramid.mtl"), &mtl).unwrap();
    fs::write(source.join("colors.png"), &png).unwrap();
    let (model, origin) = model_with_source(&path).unwrap();
    let kept = register_model(&root, &path).unwrap();
    assert_eq!(kept, root.join("models/Pyramid.glb"));
    assert_eq!(fs::read(&path).unwrap(), obj);
    assert_eq!(fs::read(source.join("pyramid.mtl")).unwrap(), mtl);
    assert_eq!(fs::read(source.join("colors.png")).unwrap(), png);
    fs::rename(&source, root.join("moved")).unwrap();
    // The layer import path already owns the model, so it need not open
    // any of the original files again, even when registering a new copy.
    let other = root.join("second");
    let second = register_imported_model(&other, origin, &model).unwrap();
    assert_eq!(fs::read(second).unwrap(), fs::read(&kept).unwrap());
    let imported = reopen(&root, &kept);
    let (surface, _) = model3d::surface_of(&imported, &crate::three::Placement::default()).unwrap();
    assert_eq!(surface.skins, [u32::MAX, u32::MAX, 0, 0]);
    assert_eq!(surface.colors[0], [1., 0., 0.]);
    assert_eq!(surface.textures.len(), 1);
    assert_eq!(surface.textures[0].size, [2, 2]);
    assert_eq!(
        surface.textures[0].rgba,
        [
            255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 255
        ]
    );
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn missing_images_never_bind_to_namesakes_in_the_material_library() {
    let root = std::env::temp_dir().join(format!("sue-model-{}", EntityId::new()));
    let source = root.join("source");
    let path = source.join("Square.gltf");
    let mut json = String::from_utf8(model3d::sample::painted_gltf(false)).unwrap();
    let start = json.find("data:image/png;").unwrap();
    let end = start + json[start..].find('"').unwrap();
    json.replace_range(start..end, "colors.png");
    fs::write_new(&path, json.as_bytes()).unwrap();
    let unrelated = root.join("models/colors.png");
    let png = model3d::sample::four_colors_png();
    fs::write_new(&unrelated, &png).unwrap();

    // Opening a layer can still use the untextured model. A GLB made
    // from that layer also retains the unresolved image URI.
    let layer = model_file(&path).unwrap();
    let placement = crate::three::Placement::default();
    let (surface, _) = model3d::surface_of(&layer, &placement).unwrap();
    assert!(surface.textures.is_empty());
    let binary = source.join("Square.glb");
    fs::write_new(&binary, model3d::file_of(&layer).unwrap().0).unwrap();
    for file in [&path, &binary] {
        let (model, origin) = model_with_source(file).unwrap();
        let expected = tr!("model-registration-sidecar", file = "colors.png");
        assert_eq!(register_model(&root, file).unwrap_err(), expected);
        assert_eq!(
            register_imported_model(&root, origin, &model).unwrap_err(),
            expected
        );
    }
    assert!(
        scan_objects(Some(&root))
            .iter()
            .all(|item| matches!(item.source, Source::Builtin(_)))
    );
    assert_eq!(fs::read(&unrelated).unwrap(), png);
    assert_eq!(fs::read(&path).unwrap(), json.as_bytes());

    // Restoring the source image makes the material safe to register.
    fs::write_new(&source.join("colors.png"), &png).unwrap();
    let kept = register_model(&root, &path).unwrap();
    fs::rename(&source, root.join("moved")).unwrap();
    fs::rename(&unrelated, root.join("other.png")).unwrap();
    let (surface, _) = model3d::surface_of(&reopen(&root, &kept), &placement).unwrap();
    assert_eq!(surface.textures.len(), 1);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn missing_obj_library_or_diffuse_map_allows_a_layer_but_no_registration() {
    let root = std::env::temp_dir().join(format!("sue-model-{}", EntityId::new()));
    let path = root.join("source/Pyramid.obj");
    let (obj, mtl) = model3d::sample::painted_obj();
    fs::write_new(&path, &obj).unwrap();
    fs::write_new(&root.join("models/pyramid.mtl"), &mtl).unwrap();
    for missing in ["pyramid.mtl", "colors.png"] {
        assert!(model_file(&path).is_ok());
        assert_eq!(
            register_model(&root, &path).unwrap_err(),
            tr!("model-registration-sidecar", file = missing)
        );
        assert!(
            scan_objects(Some(&root))
                .iter()
                .all(|item| matches!(item.source, Source::Builtin(_)))
        );
        if missing == "pyramid.mtl" {
            fs::write_new(&root.join("source/pyramid.mtl"), &mtl).unwrap();
        }
    }
    fs::remove_dir_all(root).unwrap();
}

// A triangle bound to one bone. Both forms of glTF can point to a BIN
// alongside the source document, including a GLB with just a JSON chunk.
fn external_rig(binary: bool) -> (Vec<u8>, Vec<u8>) {
    let mut json = br#"{
        "asset":{"version":"2.0"}, "scene":0, "scenes":[{"nodes":[0,1]}],
        "nodes":[{"mesh":0,"skin":0},{"name":"Pivot"}],
        "skins":[{"joints":[1]}],
        "meshes":[{"primitives":[{"attributes":{"POSITION":0,"JOINTS_0":1,"WEIGHTS_0":2}}]}],
        "buffers":[{"byteLength":96,"uri":"triangle.bin"}],
        "bufferViews":[{"buffer":0,"byteLength":36},
                       {"buffer":0,"byteOffset":36,"byteLength":12},
                       {"buffer":0,"byteOffset":48,"byteLength":48}],
        "accessors":[{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3"},
                     {"bufferView":1,"componentType":5121,"count":3,"type":"VEC4"},
                     {"bufferView":2,"componentType":5126,"count":3,"type":"VEC4"}]
    }"#
    .to_vec();
    let mut bin: Vec<u8> = [0., 0., 0., 1., 0., 0., 0., 1., 0.]
        .into_iter()
        .flat_map(f32::to_le_bytes)
        .collect();
    bin.extend([0; 12]);
    for _ in 0..3 {
        bin.extend([1., 0., 0., 0.].into_iter().flat_map(f32::to_le_bytes));
    }
    if !binary {
        return (json, bin);
    }
    while !json.len().is_multiple_of(4) {
        json.push(b' ');
    }
    let mut glb = b"glTF".to_vec();
    glb.extend(2_u32.to_le_bytes());
    glb.extend(((20 + json.len()) as u32).to_le_bytes());
    glb.extend((json.len() as u32).to_le_bytes());
    glb.extend(b"JSON");
    glb.extend(json);
    (glb, bin)
}

#[test]
fn registered_gltf_and_glb_keep_external_buffers_and_posable_bones() {
    for (name, binary) in [("Triangle.gltf", false), ("Triangle.glb", true)] {
        let root = std::env::temp_dir().join(format!("sue-model-{}", EntityId::new()));
        let source = root.join("source");
        let path = source.join(name);
        let (scene, bin) = external_rig(binary);
        fs::create_dir_all(&source).unwrap();
        fs::write(&path, &scene).unwrap();
        assert!(register_model(&root, &path).is_err());
        assert!(!fs::exists(root.join("models")));
        fs::write(source.join("triangle.bin"), &bin).unwrap();
        let kept = register_model(&root, &path).unwrap();
        assert_eq!(kept, root.join("models/Triangle.glb"));
        assert_eq!(fs::read(&path).unwrap(), scene);
        assert_eq!(fs::read(source.join("triangle.bin")).unwrap(), bin);
        fs::rename(&source, root.join("moved")).unwrap();
        let imported = reopen(&root, &kept);
        let packed = fs::read(&kept).unwrap();
        assert_eq!(
            model3d::file_of(&imported).unwrap(),
            (packed.as_slice(), "glb")
        );
        assert_eq!(register_model(&root, &kept).unwrap(), kept);
        let body = figure::Body::of(&imported);
        assert_eq!(body.kind, figure::Kind::Imported);
        assert_eq!(body.joints()[0].name, "Pivot");
        let mut pose = figure::Pose::of(&imported);
        let before = figure::surface(&pose, &body).positions;
        pose.0[0][2] = 45.;
        assert_ne!(figure::surface(&pose, &body).positions, before);
        fs::remove_dir_all(root).unwrap();
    }
}

#[test]
fn registered_plain_obj_reuses_identical_bytes_and_never_replaces_namesakes() {
    let root = std::env::temp_dir().join(format!("sue-model-{}", EntityId::new()));
    let first = root.join("one/Panel.OBJ");
    let second = root.join("two/Panel.OBJ");
    let original = b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n";
    let different = b"v 0 0 0\nv 2 0 0\nv 0 1 0\nf 1 2 3\n";
    fs::write_new(&first, original).unwrap();
    fs::write_new(&second, different).unwrap();
    let kept = register_model(&root, &first).unwrap();
    assert_eq!(kept, root.join("models/Panel.OBJ"));
    assert_eq!(register_model(&root, &first).unwrap(), kept);
    assert_eq!(register_model(&root, &kept).unwrap(), kept);
    let other = register_model(&root, &second).unwrap();
    assert_ne!(other, kept);
    assert_eq!(register_model(&root, &second).unwrap(), other);
    assert_eq!(model3d::file_of(&reopen(&root, &kept)).unwrap().0, original);
    assert_eq!(
        model3d::file_of(&reopen(&root, &other)).unwrap().0,
        different
    );
    fs::remove_dir_all(root).unwrap();
}
