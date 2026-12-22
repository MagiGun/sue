use super::*;

use std::collections::BTreeMap;

use crate::doc;
use crate::model3d::{MATERIALS, file_of, import, sample};
use crate::three::paint::{Brush, Point, Stroke};
use crate::three::{self, View3D};
use sue_core::{Arena, Entity, ReversibleTransaction};

fn imported(document: &serde_json::Value) -> Entity {
    import(
        serde_json::to_vec(document).unwrap(),
        "Fabric",
        "gltf",
        &|_| None,
    )
    .unwrap()
}

fn painted() -> RenderSource {
    let mut data: serde_json::Value = serde_json::from_slice(&sample::painted_gltf(true)).unwrap();
    data["materials"][0]["name"] = "Silk drape".into();
    let model = imported(&data);
    let mut materials = Materials::of(&model).unwrap();
    materials.set_color(0, [210, 180, 130]);
    let model = model.with_property(MATERIALS, materials.value());
    let source = file_of(&model).unwrap().0.to_vec();
    let id = model.id();
    let mut arena = Arena::new();
    let (mut create, picture) = doc::create(&doc::NewPicture {
        width: 128,
        height: 128,
        ..doc::NewPicture::default()
    })
    .unwrap();
    create.apply(&mut arena).unwrap();
    let view = View3D {
        style: 0,
        ..View3D::default()
    }
    .preset(0);
    let (mut add, layer) =
        three::new_layer_viewed(&arena, picture, None, "Fabric", model, Some(view)).unwrap();
    add.apply(&mut arena).unwrap();
    let brush = Brush {
        size: 15.,
        color: [15, 225, 174],
        hardness: 1.,
        ..Brush::default()
    };
    let point = |x| Point {
        pos: [x, 64.],
        pressure: 1.,
    };
    let mut stroke = Stroke::start(&arena, layer, 0, brush, point(45.)).unwrap();
    stroke.push(point(82.));
    let mut edit = stroke.finish(&arena).unwrap().unwrap();
    edit.apply(&mut arena).unwrap();
    let captured = RenderSource::capture(&arena, arena.get_by_id(id).unwrap()).unwrap();
    // Editing the live picture after starting the export cannot change
    // the capture. No source bytes were changed by the texture paint.
    edit.revert(&mut arena).unwrap();
    assert_eq!(file_of(&captured.model).unwrap().0, source);
    assert!(three::paint::texture_of(&arena, id, 0).is_none());
    captured
}

fn files(input: RenderSource, count: usize) -> BTreeMap<String, Vec<u8>> {
    let mut archive = Vec::new();
    let mut previous = 0.;
    let (slots, bytes) = input
        .write_textures(&mut archive, |progress| {
            assert!((0.0..=1.0).contains(&progress));
            assert!(progress >= previous - 1e-6);
            previous = progress;
            Ok(())
        })
        .unwrap();
    assert_eq!(previous, 1.);
    assert_eq!((slots, bytes), (count, archive.len()));
    let entries = sue_io::zip::read_zip(&archive).unwrap();
    let n = entries.len();
    let entries: BTreeMap<_, _> = entries.into_iter().collect();
    assert_eq!(entries.len(), n);
    entries
}

#[test]
fn painted_glb_exports_aligned_color_paint_and_uv_layers() {
    let input = painted();
    let original = input.tiles[0].1.clone();
    let entries = files(input, 1);
    let read = |name: &str| {
        let tile = sue_io::decode_png(&entries[&format!("001-Silk-drape/{name}.png")])
            .unwrap()
            .tile;
        assert_eq!([tile.width(), tile.height()], [SIDE; 2]);
        tile
    };
    let paint = read("Paint");
    assert_eq!(paint, original);
    let base = read("Base");
    let final_map = read("Color");
    let template = read("UV");
    let pixel = |tile: &sue_core::RasterTile2D, x: usize, y: usize| {
        let start = (y * SIDE as usize + x) * 4;
        <[u8; 4]>::try_from(&tile.bytes().unwrap()[start..start + 4]).unwrap()
    };
    let [r, g, b, a] = pixel(&base, 128, 128);
    assert!(r >= 205 && g < 3 && b < 3 && a == 255);
    assert_eq!(pixel(&final_map, 128, 128), pixel(&base, 128, 128));
    assert_eq!(pixel(&final_map, 256, 256), [15, 225, 174, 255]);
    assert_eq!(pixel(&template, 128, 128)[3], 0);
    let inner = pixel(&template, 255, 256)[3];
    assert!(inner > 0 && inner < pixel(&template, 0, 100)[3]);
    let manifest: serde_json::Value = serde_json::from_slice(&entries["Materials.json"]).unwrap();
    assert_eq!(manifest["materials"][0]["sourceSize"], json!([2, 2]));
    assert_eq!(manifest["materials"][0]["outputSize"], json!([512, 512]));
    assert!(entries.contains_key("Read me.txt"));
}

fn repeated(count: usize, unmapped: Option<usize>) -> Entity {
    let mut json: serde_json::Value = serde_json::from_slice(&sample::painted_gltf(false)).unwrap();
    let mut material = json["materials"][0].clone();
    material["name"] = "../Con:Sheet?*".into();
    let mut copies = Vec::new();
    for i in 0..count {
        let mut primitive = json["meshes"][0]["primitives"][0].clone();
        primitive["material"] = i.into();
        if Some(i) == unmapped {
            primitive["attributes"]
                .as_object_mut()
                .unwrap()
                .remove("TEXCOORD_0");
        }
        copies.push(primitive);
    }
    json["materials"] = vec![material; count].into();
    json["meshes"][0]["primitives"] = copies.into();
    imported(&json)
}

#[test]
fn repeated_names_hidden_color_and_missing_uvs_have_distinct_results() {
    let model = repeated(3, Some(1));
    let mut materials = Materials::of(&model).unwrap();
    materials.set_color(0, [14, 96, 198]);
    materials.show_picture(0, false);
    let model = model.with_property(MATERIALS, materials.value());
    let input = RenderSource::capture(&Arena::new(), &model).unwrap();
    let entries = files(input, 2);
    assert!(entries.contains_key("003-Con-Sheet/UV.png"));
    assert!(
        entries
            .keys()
            .all(|name| !name.contains("..") && !name.contains('\\'))
    );
    let png = &entries["001-Con-Sheet/Color.png"];
    assert_ne!(png, &entries["003-Con-Sheet/Color.png"]);
    let tint = sue_io::decode_png(png).unwrap().tile;
    assert_eq!(&tint.bytes().unwrap()[..4], [14, 96, 198, 255]);
    let manifest: serde_json::Value = serde_json::from_slice(&entries["Materials.json"]).unwrap();
    assert_eq!(manifest["materials"][1]["skipped"], "no UVs");
    assert_eq!(manifest["materials"][0]["sourceEnabled"], false);
}

#[test]
fn plain_obj_exports_materials_and_uvs_without_the_original_sidecars() {
    let (obj, _) = sample::painted_obj();
    let model = import(obj.clone(), "Pyramid", "obj", &|_| None).unwrap();
    let mut materials = Materials::of(&model).unwrap();
    materials.set_color(1, [49, 88, 160]);
    let model = model.with_property(MATERIALS, materials.value());
    let files = files(RenderSource::capture(&Arena::new(), &model).unwrap(), 2);
    assert_eq!(file_of(&model), Some((obj.as_slice(), "obj")));
    assert!(files.contains_key("001-red/UV.png"));
    let tile = sue_io::decode_png(&files["002-pictured/Color.png"])
        .unwrap()
        .tile;
    assert_eq!(&tile.bytes().unwrap()[..4], [49, 88, 160, 255]);
}

#[test]
fn reject_unmapped_and_oversize_batches_before_the_first_entry() {
    for (model, expected) in [
        (repeated(1, Some(0)), tr!("model-textures-unmapped")),
        (repeated(129, None), too_large()),
    ] {
        let mut bytes = Vec::new();
        let source = RenderSource::capture(&Arena::new(), &model).unwrap();
        assert_eq!(
            source.write_textures(&mut bytes, |_| Ok(())).unwrap_err(),
            expected
        );
        assert!(bytes.is_empty());
    }
    let mut bytes = Vec::new();
    let mut package = Package::new(&mut bytes);
    package.bytes = MAX_BYTES - 32;
    assert!(package.file("small.png", b"ok").is_err());
    assert!(bytes.is_empty());
}

#[test]
fn cancellation_stops_before_the_color_png_and_directory() {
    let source = RenderSource::capture(&Arena::new(), &repeated(1, None)).unwrap();
    let mut bytes = Vec::new();
    let stop = |progress| {
        if progress > 0.25 {
            Err("cancel".to_owned())
        } else {
            Ok(())
        }
    };
    assert_eq!(
        source.write_textures(&mut bytes, stop).unwrap_err(),
        "cancel"
    );
    assert!(!bytes.is_empty());
    assert!(sue_io::zip::read_zip(&bytes).is_err());
}

#[test]
fn source_proportions_survive_and_the_original_strokes_are_included() {
    assert_eq!(output_size(Some([1024, 768])), [1024, 768]);
    assert_eq!(output_size(Some([8192, 2048])), [2048, 512]);
    assert_eq!(output_size(Some([16, 32])), [256, 512]);
    let mut paint = vec![0; (SIDE * SIDE * 4) as usize];
    paint[0..4].copy_from_slice(&[40, 130, 26, 212]);
    let slot = Slot {
        folder: "001-Ink".to_owned(),
        size: [512, 256],
        color: [255; 3],
        image: None,
        paint: Some(&paint),
        faces: vec![],
    };
    let mut bytes = Vec::new();
    let mut package = Package::new(&mut bytes);
    pixels::write(&mut package, &slot, |_| Ok(())).unwrap();
    package.finish().unwrap();
    let entries: BTreeMap<_, _> = sue_io::zip::read_zip(&bytes).unwrap().into_iter().collect();
    let raw = sue_io::decode_png(&entries["001-Ink/Original paint.png"])
        .unwrap()
        .tile;
    assert!(raw.bytes().unwrap() == paint);
    let aligned = sue_io::decode_png(&entries["001-Ink/Paint.png"])
        .unwrap()
        .tile;
    assert_eq!([aligned.width(), aligned.height()], slot.size);
}

#[test]
#[ignore = "set SUE_TEXTURE_SAMPLE to a new .zip path to inspect the exported PNGs"]
fn sample_texture_archive() {
    let mut bytes = Vec::new();
    painted().write_textures(&mut bytes, |_| Ok(())).unwrap();
    let path = std::env::var_os("SUE_TEXTURE_SAMPLE").expect("SUE_TEXTURE_SAMPLE");
    std::fs::File::create_new(path)
        .unwrap()
        .write_all(&bytes)
        .unwrap();
}
