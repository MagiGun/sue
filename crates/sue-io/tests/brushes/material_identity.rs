//! Synthetic public-row fixtures. Every check following export also
//! reads the file without SueBrush to expose broken foreign references.
use super::*;
use std::collections::BTreeMap;
use sue_brush::paint::{Behaviours, Flip, PaperChoice, TipOrder};

const A: &str = ".:1:a:data:material_0.layer";
const B: &str = ".:2:b:data:material_0.layer";
const PAPER: &str = ".:3:paper:data:material_0.layer";
const PRIMARY: &str = "BrushPatternImageArray";

fn archives(file: &[u8]) -> BTreeMap<String, Vec<u8>> {
    let tables = sqlite::read(file).unwrap();
    let files = tables.iter().find(|t| t.name == "MaterialFile").unwrap();
    let path = files.column("OriginalPath").unwrap();
    let raw = files.column("FileData").unwrap();
    files
        .rows
        .iter()
        .map(|(_, row)| {
            (
                row[path].text().unwrap().to_owned(),
                row[raw].bytes().unwrap().to_vec(),
            )
        })
        .collect()
}

#[test]
fn changing_order_retains_unreadable_primary_entries_and_repeats() {
    for paths in [vec![A, A], vec![A, B, A]] {
        let mut materials = vec![(A, archive(&[("data/material_0.layer", b"opaque tip")]))];
        if paths.contains(&B) {
            materials.push((B, archive(&[("data/material_0.layer", &png(180, 9))])));
        }
        let input = sut_archives(
            &[(
                "Mixed",
                vec![
                    ("BrushUsePatternImage", Value::Integer(1)),
                    ("BrushPatternOrderType", Value::Integer(0)),
                    (PRIMARY, Value::Blob(array(&paths))),
                ],
            )],
            &materials,
        );
        let mut brush = sut::import(&input).unwrap().remove(0);
        assert!(brush.status.missing);
        assert_eq!(brush.pictures.len(), materials.len() - 1);
        let mut settings = Behaviours::from_preset(&brush.preset);
        settings.tip_order = TipOrder::BackAndForth;
        settings.write_to(&mut brush.preset);
        let saved = BrushPreset::from_bytes(&brush.preset.to_bytes()).unwrap();
        let file = without_sue(&sut::export(&saved, &no_pictures).unwrap());
        assert_eq!(
            column(&file, "BrushUsePatternImage"),
            Some(Value::Integer(1))
        );
        assert_eq!(column(&file, PRIMARY), column(&input, PRIMARY));
        assert_eq!(archives(&file), archives(&input));
        let reopened = sut::import(&file).unwrap().remove(0);
        assert_eq!(reopened.pictures, brush.pictures);
        assert!(reopened.status.missing);
        assert_eq!(
            Behaviours::from_preset(&reopened.preset).tip_order,
            TipOrder::BackAndForth
        );
    }
}

// Separate archives can share identical pixels. The original path and
// the rest of the archive still identify the selected material.
fn aliases() -> Vec<u8> {
    let same = png(113, 12);
    let tagged = |tag: &[u8]| {
        archive(&[
            ("data/material_0.png", &same),
            ("data/material_0.layer", tag),
        ])
    };
    sut_archives(
        &[(
            "Foliage",
            vec![
                ("BrushUsePatternImage", Value::Integer(1)),
                (PRIMARY, Value::Blob(array(&[B, A, B]))),
                ("TextureImage", Value::Blob(array(&[PAPER]))),
                ("TextureDensity", Value::Integer(80)),
            ],
        )],
        &[
            (A, tagged(b"fern")),
            (B, tagged(b"leaf")),
            (PAPER, tagged(b"paper")),
        ],
    )
}

#[test]
fn changing_flip_and_density_keeps_each_material_identity() {
    let input = aliases();
    let mut brush = sut::import(&input).unwrap().remove(0);
    assert_eq!(brush.pictures.len(), 1);
    let mut settings = Behaviours::from_preset(&brush.preset);
    settings.flip[0] = Flip::Random;
    settings.texture.as_mut().unwrap().settings.strength = 0.42;
    settings.write_to(&mut brush.preset);
    let file = without_sue(&sut::export(&brush.preset, &no_pictures).unwrap());
    for key in [PRIMARY, "TextureImage"] {
        assert_eq!(column(&file, key), column(&input, key), "{key}");
    }
    assert_eq!(archives(&file), archives(&input));
    let reopened = sut::import(&file).unwrap().remove(0);
    let settings = Behaviours::from_preset(&reopened.preset);
    assert_eq!(settings.flip[0], Flip::Random);
    assert_eq!(settings.texture.unwrap().settings.strength, 0.42);
}

#[test]
fn replacing_both_pictures_updates_the_active_public_references() {
    let mut preset = sut::import(&aliases()).unwrap().remove(0).preset;
    let tip = TipPicture { png: png(50, 5) };
    let paper = TipPicture { png: png(70, 7) };
    let TipSource::Images { pictures, .. } = &mut preset.tip else {
        panic!("expected a picture tip");
    };
    *pictures = vec![PictureRef::Hash(tip.hash())];
    let mut settings = Behaviours::from_preset(&preset);
    settings.texture.as_mut().unwrap().paper = PaperChoice::Picture(paper.hash());
    settings.write_to(&mut preset);
    let file = sut::export(&preset, &|hash| {
        [&tip, &paper]
            .into_iter()
            .find(|pic| pic.hash() == *hash)
            .map(|pic| pic.png.clone())
    })
    .unwrap();
    for data in [&file, &without_sue(&file)] {
        let reopened = sut::import(data).unwrap().remove(0);
        assert!(!reopened.status.missing);
        assert_eq!(reopened.preset.tip, preset.tip);
        assert_eq!(
            Behaviours::from_preset(&reopened.preset)
                .texture
                .unwrap()
                .paper,
            PaperChoice::Picture(paper.hash())
        );
    }
}

#[test]
fn explicitly_clearing_resolved_pictures_stays_clear() {
    let mut preset = sut::import(&aliases()).unwrap().remove(0).preset;
    preset.tip = TipSource::Round;
    let mut settings = Behaviours::from_preset(&preset);
    settings.texture = None;
    settings.write_to(&mut preset);
    let file = sut::export(&preset, &no_pictures).unwrap();
    assert_eq!(
        column(&file, "BrushUsePatternImage"),
        Some(Value::Integer(0))
    );
    assert_eq!(column(&file, "TextureImage"), Some(Value::Null));
    for data in [&file, &without_sue(&file)] {
        let reopened = sut::import(data).unwrap().remove(0);
        assert_eq!(reopened.preset.tip, TipSource::Round);
        assert!(Behaviours::from_preset(&reopened.preset).texture.is_none());
        assert!(reopened.pictures.is_empty());
        assert_eq!(reopened.status, sut::MaterialStatus::default());
    }
}

// Install a reset variant first. Its old material stays in use by the
// primary tip. The new material must be referenced only by the current
// paper or secondary tip. The editor leaves both archives in place.
fn replace_current(dual: bool) -> Vec<u8> {
    let original = sut::import(&aliases()).unwrap().remove(0);
    let baseline = sut::export(&original.preset, &no_pictures).unwrap();
    let mut preset = sut::import(&baseline).unwrap().remove(0).preset;
    let new = TipPicture { png: png(111, 8) };
    let mut settings = Behaviours::from_preset(&preset);
    if dual {
        settings.dual = Some(sue_brush::paint::DualBrush {
            pictures: vec![new.hash()],
            ..Default::default()
        });
    } else {
        settings.texture.as_mut().unwrap().paper = PaperChoice::Picture(new.hash());
    }
    settings.write_to(&mut preset);
    let file = sut::export(&preset, &|hash| {
        (*hash == new.hash()).then(|| new.png.clone())
    })
    .unwrap();
    let read = sut::import(&file).unwrap().remove(0);
    assert_eq!(read.status, sut::MaterialStatus::default());
    assert!(read.pictures.contains(&new));
    file
}

#[test]
fn external_clear_of_current_only_paper_overrides_the_embedded_preset() {
    let data = edit_variant(&replace_current(false), "TextureImage", Value::Null);
    let check = |file: &[u8]| {
        let brush = sut::import(file).unwrap().remove(0);
        assert!(Behaviours::from_preset(&brush.preset).texture.is_none());
        assert_eq!(brush.status, sut::MaterialStatus::default());
        assert_eq!(brush.pictures.len(), 1);
        brush.preset
    };
    let written = sut::export(&check(&data), &no_pictures).unwrap();
    check(&without_sue(&written));
}

#[test]
fn external_clear_of_current_only_second_tip_keeps_an_enabled_round_dual() {
    let data = edit_variant(&replace_current(true), "DualPatternImageArray", Value::Null);
    let data = edit_variant(&data, "DualUsePatternImage", Value::Integer(0));
    let check = |file: &[u8]| {
        let brush = sut::import(file).unwrap().remove(0);
        let settings = Behaviours::from_preset(&brush.preset);
        assert!(settings.dual.unwrap().pictures.is_empty());
        assert!(settings.texture.is_some());
        assert_eq!(brush.status, sut::MaterialStatus::default());
        assert_eq!(brush.pictures.len(), 1);
        brush.preset
    };
    let written = sut::export(&check(&data), &no_pictures).unwrap();
    check(&without_sue(&written));
}
