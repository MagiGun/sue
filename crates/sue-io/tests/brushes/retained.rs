//! Material references beyond the current tip's visible pixels.
use super::*;
use sue_brush::paint::{Behaviours, PaperChoice};
use sue_brush::texture::TextureMode;

const ROOT: &str = ".:90:leaves";
const LEAF: &str = ".:90:leaves:data:material_3.layer";
const FERN: &str = ".:91:fern:data:material_0.layer";

#[test]
fn catalog_metadata_and_quality_follow_the_path_even_when_previews_match() {
    // The reset member sorts first and has only a preview. The active
    // one has an original of exactly the same pixels.
    let pixels = png(126, 16);
    let rows = [
        (ROOT, material(&pixels), 31u8),
        (FERN, archive(&[("data/material_0.layer", &pixels)]), 49u8),
    ];
    let file = sqlite::write(&[
        NewTable {
            name:"Node".to_owned(),
            sql:"CREATE TABLE Node(_PW_ID INTEGER PRIMARY KEY AUTOINCREMENT, NodeVariantID INTEGER, NodeInitVariantID INTEGER)".to_owned(),
            rows:vec![(1,vec![Value::Null,Value::Integer(1),Value::Integer(2)])],
        },
        NewTable {
            name:"Variant".to_owned(),
            sql:"CREATE TABLE Variant(_PW_ID INTEGER PRIMARY KEY AUTOINCREMENT, VariantID INTEGER, BrushUsePatternImage INTEGER, BrushPatternImageArray BLOB)".to_owned(),
            rows:[FERN,LEAF].into_iter().zip(1_i64..).map(|(path,id)|
                (id,vec![Value::Null,Value::Integer(id),Value::Integer(1),Value::Blob(array(&[path]))])
            ).collect(),
        },
        NewTable {
            name:"MaterialFile".to_owned(),
            sql:"CREATE TABLE MaterialFile(_PW_ID INTEGER PRIMARY KEY AUTOINCREMENT, OriginalPath TEXT, CatalogPath TEXT, FileData BLOB, MaterialUuid BLOB, FutureLayer BLOB)".to_owned(),
            rows:rows.iter().zip(1_i64..).map(|((path,bytes,marker),id)| (id,vec![
                Value::Null, Value::Text((*path).to_owned()),Value::Text(format!("Catalog {marker}")),
                Value::Blob(bytes.clone()),Value::Blob(vec![*marker;16]),Value::Blob(vec![0,*marker,255]),
            ])).collect(),
        },
    ]);
    let mut preset = sut::import(&file).unwrap().remove(0).preset;
    for _ in 0..2 {
        let saved = BrushPreset::from_bytes(&preset.to_bytes()).unwrap();
        let written = sut::export(&saved, &no_pictures).unwrap();
        let tables = sqlite::read(&written).unwrap();
        let files = tables.iter().find(|t| t.name == "MaterialFile").unwrap();
        assert_eq!(files.rows.len(), 2);
        for (path, data, marker) in &rows {
            let (_, record) = files
                .rows
                .iter()
                .find(|(_, row)| row[files.column("OriginalPath").unwrap()].text() == Some(*path))
                .unwrap();
            let get = |column: &str| &record[files.column(column).unwrap()];
            assert_eq!(get("FileData").bytes(), Some(data.as_slice()));
            assert_eq!(
                get("CatalogPath"),
                &Value::Text(format!("Catalog {marker}"))
            );
            assert_eq!(get("MaterialUuid"), &Value::Blob(vec![*marker; 16]));
            assert_eq!(get("FutureLayer"), &Value::Blob(vec![0, *marker, 255]));
        }
        let current = sut::import(&written).unwrap().remove(0);
        assert_eq!(current.status, sut::MaterialStatus::default());
        assert_eq!(current.pictures.len(), 1);
        preset = current.preset;
    }
}

#[test]
fn disabled_tip_arrays_travel_with_their_archives_without_becoming_active() {
    let (leaf, fern) = (png(45, 14), png(194, 9));
    let pattern = Value::Blob(array(&[LEAF, LEAF]));
    let secondary = Value::Blob(array(&[FERN]));
    // Opaque sibling data makes an archive rebuilt from the same PNG fail.
    let originals = [
        (
            ROOT,
            archive(&[
                ("data/material_3.png", &leaf),
                ("data/future.bin", &[0, 45, 255]),
            ]),
        ),
        (
            FERN,
            archive(&[
                ("thumbnail/thumbnail.png", &fern),
                ("data/settings.bin", &[1, 194, 0]),
            ]),
        ),
    ];
    let input = sut_archives(
        &[(
            "Dormant",
            vec![
                ("BrushUsePatternImage", Value::Integer(0)),
                ("BrushPatternImageArray", pattern.clone()),
                ("UseDualBrush", Value::Integer(0)),
                ("DualUsePatternImage", Value::Integer(1)),
                ("DualPatternImageArray", secondary.clone()),
            ],
        )],
        &originals,
    );
    let mut brush = sut::import(&input).unwrap().remove(0);
    assert!(brush.pictures.is_empty());
    assert_eq!(brush.status, sut::MaterialStatus::default());
    brush.preset.set(param::SIZE, 32.);
    let file = without_sue(&sut::export(&brush.preset, &no_pictures).unwrap());
    assert_eq!(column(&file, "BrushPatternImageArray"), Some(pattern));
    assert_eq!(column(&file, "DualPatternImageArray"), Some(secondary));
    let tables = sqlite::read(&file).unwrap();
    let files = tables.iter().find(|t| t.name == "MaterialFile").unwrap();
    assert_eq!(files.rows.len(), originals.len());
    let path = files.column("OriginalPath").unwrap();
    let data = files.column("FileData").unwrap();
    for (expected, archive) in &originals {
        let (_, row) = files
            .rows
            .iter()
            .find(|(_, row)| row[path].text() == Some(*expected))
            .unwrap();
        assert_eq!(row[data].bytes(), Some(archive.as_slice()));
    }
    let stored = sut::import(&file).unwrap().remove(0);
    assert!(stored.pictures.is_empty());
    assert_eq!(stored.status, sut::MaterialStatus::default());
    let enabled = edit_variant(&file, "BrushUsePatternImage", Value::Integer(1));
    let primary = sue_io::brushes::read("Leaf.sut", &enabled)
        .unwrap()
        .remove(0);
    assert_eq!(primary.tips.len(), 2);
    assert!(primary.resources.is_empty());
    assert_eq!(primary.status, sut::MaterialStatus::default());
    let enabled = edit_variant(&enabled, "UseDualBrush", Value::Integer(1));
    let loaded = sue_io::brushes::read("Fern.sut", &enabled)
        .unwrap()
        .remove(0);
    assert!(loaded.status.thumbnail && !loaded.status.missing);
    assert_eq!(
        loaded.tips.iter().map(|t| t.0).collect::<Vec<_>>(),
        [14, 14]
    );
    // The archive reader knows both pictures. Paint receives both
    // primary impressions as pixels and only the secondary as a PNG.
    let pictures = sut::import(&enabled).unwrap().remove(0).pictures;
    assert_eq!(pictures.len(), 2);
    assert!(pictures.iter().any(|picture| picture.png == leaf));
    assert!(pictures.iter().any(|picture| picture.png == fern));
    for (_, _, rgba) in &loaded.tips {
        assert_eq!(rgba[3], 45);
        assert_eq!(rgba[7], 210);
    }
    assert_eq!(loaded.resources.len(), 1);
    assert_eq!(loaded.resources[0].png, fern);
    let dual = Behaviours::from_preset(&loaded.preset.unwrap())
        .dual
        .unwrap();
    assert_eq!(dual.pictures, [sut::sha256(&fern)]);
}

#[test]
fn a_truncated_material_array_reports_the_omission_and_preserves_known_entries() {
    let mut paths = array(&[LEAF, FERN]);
    paths.pop();
    let raw = Value::Blob(paths);
    let file = sut_archives(
        &[(
            "Partial",
            vec![
                ("BrushUsePatternImage", Value::Integer(1)),
                ("BrushPatternImageArray", raw.clone()),
            ],
        )],
        &[(ROOT, archive(&[("data/material_3.png", &png(90, 6))]))],
    );
    let brush = sut::import(&file).unwrap().remove(0);
    assert!(brush.status.missing);
    assert_eq!(brush.pictures.len(), 1);
    let saved = sut::export(&brush.preset, &no_pictures).unwrap();
    assert_eq!(column(&saved, "BrushPatternImageArray"), Some(raw));
}

#[test]
fn large_material_arrays_never_export_or_import_as_a_shorter_sequence() {
    let source = |n| {
        sut_archives(
            &[(
                "Many",
                vec![
                    ("BrushUsePatternImage", Value::Integer(1)),
                    ("BrushPatternImageArray", Value::Blob(array(&vec![LEAF; n]))),
                ],
            )],
            &[(ROOT, archive(&[("data/material_3.png", &png(114, 3))]))],
        )
    };
    let mut brush = sut::import(&source(256)).unwrap().remove(0);
    let TipSource::Images { pictures, .. } = &mut brush.preset.tip else {
        panic!("expected the ordered tip sequence")
    };
    assert_eq!(pictures.len(), 256);
    pictures.push(pictures[0].clone());
    assert_eq!(
        sut::export(&brush.preset, &no_pictures).unwrap_err(),
        sut::PICTURE_LIMIT
    );
    assert_eq!(sut::import(&source(257)).unwrap_err(), sut::PICTURE_LIMIT);
}

#[test]
fn paper_edit_keeps_unmapped_composite_and_procedural_replacement_drops_old_member() {
    let file = sut_archives(
        &[(
            "Grain",
            vec![
                ("TextureImage", Value::Blob(array(&[LEAF]))),
                ("TextureCompositeMode", Value::Integer(9061)),
            ],
        )],
        &[(ROOT, archive(&[("data/material_3.png", &png(125, 8))]))],
    );
    let mut preset = sut::import(&file).unwrap().remove(0).preset;
    let mut b = Behaviours::from_preset(&preset);
    b.texture.as_mut().unwrap().settings.mode = TextureMode::Height;
    b.write_to(&mut preset);
    let modified = sut::export(&preset, &no_pictures).unwrap();
    assert_eq!(
        column(&modified, "TextureCompositeMode"),
        Some(Value::Integer(9061))
    );
    b.texture.as_mut().unwrap().paper = PaperChoice::Builtin("grain".to_owned());
    b.write_to(&mut preset);
    let replaced = sut::export(&preset, &no_pictures).unwrap();
    assert_eq!(column(&replaced, "TextureImage"), Some(Value::Null));
    let foreign = sut::import(&without_sue(&replaced)).unwrap().remove(0);
    assert!(foreign.pictures.is_empty());
    assert!(foreign.preset.texture.is_none());
    let own = sut::import(&replaced).unwrap().remove(0);
    assert_eq!(own.preset.texture, preset.texture);
}
