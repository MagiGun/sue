use super::*;
use sue_core::txn::SetProperty;
use sue_core::{ReversibleTransaction, UndoStack};
use sue_io::psd::PsdMask;

fn blank() -> (Arena, EntityId) {
    let mut arena = Arena::new();
    let page = Entity::empty("Page", class::IMAGE)
        .with_property(picture::WIDTH, 4_i64)
        .with_property(picture::HEIGHT, 3_i64)
        .with_property(picture::DPI, 350.0);
    let id = page.id();
    arena.insert(page);
    (arena, id)
}

fn sample() -> Psd {
    let mut layer = PsdLayer::pixels("Ink", -1, -1, 6, 5, [20, 60, 90, 255].repeat(30));
    layer.mask = Some(PsdMask {
        left: 1,
        top: 0,
        width: 2,
        height: 2,
        pixels: vec![0, 80, 180, 255],
        outside: 0,
        enabled: true,
        linked: true,
    });
    layer.locked = true;
    layer.alpha_locked = true;
    let mut folder = PsdLayer::folder("Group", PsdKind::FolderOpen { open: false });
    folder.clip = true;
    folder.blend = *b"mul ";
    folder.opacity = 137;
    folder.mask = Some(PsdMask {
        left: -2,
        top: -3,
        width: 2,
        height: 1,
        pixels: vec![5, 255],
        outside: 0,
        enabled: false,
        linked: false,
    });
    Psd {
        width: 4,
        height: 3,
        merged: vec![0; 48],
        layers: vec![
            PsdLayer::folder("</Layer group>", PsdKind::FolderEnd),
            layer,
            folder,
        ],
    }
}

#[test]
fn photoshop_refuses_a_hidden_world_inside_a_folder_in_both_sizes() {
    let (mut arena, picture) = blank();
    let (mut folder_edit, folder) = doc::new_folder(&arena, picture, None, false);
    folder_edit.apply(&mut arena).unwrap();
    let (mut create, camera) = crate::three::world::create(&arena, picture, Some(folder)).unwrap();
    create.apply(&mut arena).unwrap();
    let (mut add, _) = crate::three::world::add_plane(&arena, picture, camera).unwrap();
    add.apply(&mut arena).unwrap();
    doc::set(camera, picture::VISIBLE, false)
        .apply(&mut arena)
        .unwrap();

    assert!(to_psd(&arena, picture).is_none());
    for big in [false, true] {
        assert_eq!(
            encode(&arena, picture, big).unwrap_err(),
            tr!("world-layered-export")
        );
    }
}

#[test]
fn photoshop_paint_keeps_off_page_ink_group_blend_locks_and_independent_masks() {
    let document = sample();
    let (mut arena, picture) = blank();
    let edit = import(&arena, picture, None, &document).unwrap();
    let mut history = UndoStack::new();
    history.apply(&mut arena, edit).unwrap();
    assert_eq!(history.depth(), 1);
    let layers = doc::layers(&arena, picture);
    let ink = layers.iter().find(|info| info.name == "Ink").unwrap();
    let id = ink.id;
    assert_eq!(ink.style.offset, [-1, -1]);
    assert!(ink.locked && ink.alpha_locked);
    let group = doc::folder_of(&arena, id).unwrap();
    assert!(!doc::is_open(&arena, group));
    assert_eq!(doc::folder_blend(&arena, group), BlendMode::Multiply);
    let mask = doc::mask_of(&arena, id).unwrap();
    assert_eq!(
        doc::raster(&arena, mask).unwrap().format(),
        PixelFormat::Gray8
    );
    assert_eq!(doc::mask_offset(&arena, id), Some([1, 0]));
    assert_eq!(doc::mask_offset(&arena, group), Some([-2, -3]));
    assert!(!doc::mask_on(&arena, group));
    assert!(!doc::mask_linked(&arena, group));
    for big in [false, true] {
        let (encoded, features) = encode(&arena, picture, big).unwrap();
        assert_eq!(features, PsdFeatures::default());
        assert_eq!(sue_io::psd::psd_info(&encoded).unwrap().dpi, Some(350.0));
        let psd = sue_io::psd::decode_psd(&encoded).unwrap();
        assert_eq!(psd.layers, document.layers);
    }
    assert!(history.undo(&mut arena).unwrap());
    assert!(arena.get_by_id(mask).is_err());
    assert!(doc::layers(&arena, picture).is_empty());
    assert!(history.redo(&mut arena).unwrap());
    assert_eq!(doc::mask_of(&arena, id), Some(mask));
    SetProperty::new(id, picture::X, 4_i64)
        .apply(&mut arena)
        .unwrap();
    assert_eq!(doc::mask_offset(&arena, id), Some([6, 0]));
}

#[test]
fn photoshop_white_mask_margin_remains_visible_and_can_be_disabled() {
    let mut source = sample();
    source.layers = vec![source.layers.remove(1)];
    let mask = source.layers[0].mask.as_mut().unwrap();
    mask.outside = 255;
    mask.linked = false;
    let (mut arena, picture) = blank();
    import(&arena, picture, None, &source)
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    let ink = doc::layers(&arena, picture)[0].id;
    assert_eq!(doc::shown_at(&arena, ink, -1, -1), 1.0);
    assert_eq!(doc::shown_at(&arena, ink, 1, 0), 0.0);
    assert!((doc::shown_at(&arena, ink, 2, 0) - 80.0 / 255.0).abs() < 0.001);
    let mask = doc::mask_of(&arena, ink).unwrap();
    SetProperty::new(ink, doc::MASK_ON, false)
        .apply(&mut arena)
        .unwrap();
    assert_eq!(doc::shown_at(&arena, ink, 1, 0), 1.0);
    let written = to_psd(&arena, picture).unwrap();
    let exported = written.layers[0].mask.as_ref().unwrap();
    assert!(!exported.enabled && !exported.linked);
    assert_eq!(exported.outside, 255);
    assert_eq!(
        exported.pixels,
        doc::raster(&arena, mask).unwrap().bytes().unwrap()
    );
}

#[test]
fn photoshop_fails_before_applying_any_bad_layer_data() {
    let (arena, picture) = blank();
    let mut document = sample();
    document.layers[1].pixels.pop();
    assert!(import(&arena, picture, None, &document).is_err());
    let mut document = sample();
    document.layers[2].mask.as_mut().unwrap().pixels.clear();
    assert!(import(&arena, picture, None, &document).is_err());
    let mut document = sample();
    document.layers[1].left = -500_000;
    assert!(import(&arena, picture, None, &document).is_err());
    assert!(doc::layers(&arena, picture).is_empty());
}

#[test]
fn photoshop_paint_rendered_layer_effect_matches_the_merged_appearance() {
    let (mut arena, picture) = blank();
    let source = Psd {
        width: 4,
        height: 3,
        layers: Vec::new(),
        merged: [0, 0, 0, 255].repeat(12),
    };
    import(&arena, picture, None, &source)
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    let ink = doc::layers(&arena, picture)[0].id;
    SetProperty::new(ink, crate::effects::COLOR, true)
        .apply(&mut arena)
        .unwrap();
    SetProperty::new(
        ink,
        crate::effects::COLOR_VALUE,
        sue_core::Color::srgb8(20, 100, 230),
    )
    .apply(&mut arena)
    .unwrap();
    let (psd, features) = document(&arena, picture).unwrap();
    assert!(features.effects);
    assert_ne!(psd.merged, source.merged);
    assert_eq!(psd.layers[0].pixels, psd.merged);
}
