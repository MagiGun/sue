//! Generated sub tools through the same import, palette and vector paths as Paint.
use super::downloaded_sub_tool;
use crate::tools::{SubTool, Tool};
use crate::vector;
use std::sync::Arc;
use sue_brush::paint::{Behaviours, DualBrush, DualMode, PaperChoice, TextureChoice};
use sue_io::brushes::{
    self, ImportedBrush,
    sut::{self, TipPicture},
};
use sue_model::BrushPreset;
use sue_model::brush::{EngineKind, Pick, PictureRef, Spacing, TipSource, param};

fn image(width: u32, height: u32, alpha: u8) -> TipPicture {
    let rgba = [0, 0, 0, alpha].repeat((width * height) as usize);
    TipPicture {
        png: sue_io::encode_png_rgba(width, height, &rgba).unwrap(),
    }
}

fn source(name: &str, tips: &[TipPicture], mask: Option<&TipPicture>) -> ImportedBrush {
    let mut preset = BrushPreset::new(name);
    preset.engine = EngineKind::Dab;
    preset.spacing = Spacing::Ratio;
    preset.set(param::SIZE, 32.).set(param::SPACING, 0.10);
    preset.tip = TipSource::Images {
        pictures: tips
            .iter()
            .map(|tip| PictureRef::Hash(tip.hash()))
            .collect(),
        pick: Pick::Sequence,
        keep_colors: false,
    };
    if let Some(mask) = mask {
        let mut b = Behaviours::from_preset(&preset);
        b.texture = Some(TextureChoice {
            paper: PaperChoice::Picture(mask.hash()),
            settings: Default::default(),
        });
        b.dual = Some(DualBrush {
            pictures: vec![mask.hash()],
            size: 1.,
            spacing: 0.1,
            scatter: 0.,
            ..Default::default()
        });
        b.write_to(&mut preset);
    }
    let bytes = sut::export(&preset, &|hash| {
        tips.iter()
            .chain(mask)
            .find(|picture| picture.hash() == *hash)
            .map(|picture| picture.png.clone())
    })
    .unwrap();
    brushes::read("Imported.sut", &bytes).unwrap().remove(0)
}

fn restored(sub: &SubTool) -> SubTool {
    let bytes = crate::brush_rows::to_preset(sub).unwrap().to_bytes();
    crate::brush_rows::from_preset(Tool::Brush, &BrushPreset::from_bytes(&bytes).unwrap())
}

#[test]
fn imported_sut_duplicate_names_never_replace_existing_tips_or_files() {
    let root = std::env::temp_dir().join(format!("sue-import-{}", sue_core::EntityId::new()));
    let load = |name: &str, alpha: u8| {
        let source = source(name, &[image(10, 10, 65), image(10, 10, alpha)], None);
        let (sub, saved) = downloaded_sub_tool(Tool::Brush, &source, Some(&root)).unwrap();
        assert!(saved);
        assert_eq!(sub.name, name);
        sub
    };
    let a = load("Leaf:print", 86);
    let a_ids = crate::brush_rows::tips_of(&a);
    let b = load("Leaf:print", 115);
    let c = load("Leaf?print", 158);
    let again = load("Leaf:print", 86);
    assert_eq!(crate::brush_rows::tips_of(&again), a_ids);
    for (sub, alpha) in [(a, 86), (b, 115), (c, 158)] {
        let restored = restored(&sub);
        for current in [&sub, &restored] {
            let brush = crate::canvas::engine::brush_of(current, false, false).unwrap();
            assert_eq!(brush.resources().pictures.len(), 2);
            let TipSource::Images { pictures, .. } = &brush.preset.tip else {
                panic!("two picture tips")
            };
            let [_, PictureRef::Hash(key)] = pictures.as_slice() else {
                panic!("second tip")
            };
            let (_, picture) = brush.pictures.iter().find(|(hash, _)| hash == key).unwrap();
            assert_eq!(picture.coverage.as_ref(), &[alpha; 100]);
        }
        let id = crate::brush_rows::tips_of(&sub)[1];
        let shape = crate::brush::shape(id).unwrap();
        let path = root.join("tips").join(format!("{}.png", shape.name));
        let stored = sue_io::decode_png(&std::fs::read(path).unwrap()).unwrap();
        assert_eq!(stored.tile.bytes().unwrap()[3], alpha);
    }
    std::fs::remove_dir_all(root).unwrap();
}

fn stamp(sub: &SubTool) -> Vec<u8> {
    let brush = crate::canvas::engine::brush_of(sub, false, false).unwrap();
    let mut line =
        vector::figure_engine_line(&[[24., 32.], [88., 32.]], sub.tip, [[0.; 3]; 2], false);
    let engine = line.engine.as_mut().unwrap();
    engine.brush_hash = brush.hash();
    engine.brush = Some(Arc::new(brush));
    let lines = [line];
    let painted = vector::render(&lines, 112, 64).unwrap();
    let replay = vector::lines(&vector::to_geometry(&lines));
    assert!(painted.bytes() == vector::render(&replay, 112, 64).unwrap().bytes());
    painted.bytes().unwrap().to_vec()
}

#[test]
fn imported_sut_one_member_tiles_as_paper_and_masks_as_a_centered_second_tip() {
    // Every pixel in the primary is 192/255. The other member is a
    // 64/255 rectangle, centered as a stamp and unpadded as paper.
    let source = source(
        "Shared leaf",
        &[image(16, 16, 192)],
        Some(&image(12, 6, 64)),
    );
    assert_eq!(source.resources.len(), 1);
    let (sub, _) = downloaded_sub_tool(Tool::Brush, &source, None).unwrap();
    let line = crate::canvas::engine::brush_of(&sub, false, false).unwrap();
    let resources = line.resources();
    let paper = resources.paper.unwrap();
    // Keep the unpadded image for replay. The texture sampler uses
    // a power-of-two pyramid with the same aspect and no blank rows.
    let (_, stored) = line
        .pictures
        .iter()
        .find(|(_, picture)| (picture.width, picture.height) == (12, 6))
        .expect("original paper");
    assert!(stored.coverage.iter().all(|&pixel| pixel == 64));
    assert_eq!((paper.width(), paper.height()), (16, 8));
    assert_eq!(resources.dual_pictures.len(), 1);
    assert_eq!(line.pictures.len(), 3);

    let full = stamp(&sub);
    assert!(full == stamp(&restored(&sub)));
    let mut mask = sub.clone();
    mask.behaviours.as_mut().unwrap().texture = None;
    let multiplied = stamp(&mask);
    let mut plain = mask.clone();
    plain.behaviours.as_mut().unwrap().dual = None;
    let original = stamp(&plain);
    mask.behaviours
        .as_mut()
        .unwrap()
        .dual
        .as_mut()
        .unwrap()
        .mode = DualMode::Subtract;
    let subtracted = stamp(&mask);
    let alpha = |pixels: &[u8], y: usize| pixels[(y * 112 + 56) * 4 + 3];
    for (pixels, expected) in [
        (&original, 192),
        (&multiplied, 48),
        (&subtracted, 144),
        (&full, 12),
    ] {
        assert!(
            alpha(pixels, 32).abs_diff(expected) <= 2,
            "expected {expected}, got {}",
            alpha(pixels, 32)
        );
    }
    assert!(alpha(&original, 20) > 170);
    assert_eq!(alpha(&multiplied, 20), 0);
}
