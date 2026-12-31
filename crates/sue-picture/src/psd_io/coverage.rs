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
        fine: Vec::new(),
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
        fine: Vec::new(),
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
        ..Psd::default()
    }
}

/// A shot of 40 by 30: a red background, a folder at half opacity with a
/// camera that pans away from a blue drawing in eight frames, and a green
/// title over it.
fn shot() -> (Arena, EntityId, EntityId, EntityId) {
    use crate::anim::{self, motion};
    use crate::three::world;

    let mut arena = Arena::new();
    let (mut make, picture) = doc::create(&doc::NewPicture {
        width: 40,
        height: 30,
        ..Default::default()
    })
    .unwrap();
    make.apply(&mut arena).unwrap();
    let mut layer = |name: &str, color| {
        let (mut add, id) =
            doc::add_raster_layer(&arena, picture, None, name.into(), Some(color)).unwrap();
        add.apply(&mut arena).unwrap();
        id
    };
    let back = layer("Back", [200, 30, 30, 255]);
    let title = layer("Title", [20, 160, 40, 255]);
    let ink = doc::raster_mut(&mut arena, title).unwrap();
    ink.bytes_mut().unwrap()[4 * 40 * 6..].fill(0);
    let (mut add, folder) = doc::new_folder(&arena, picture, Some(back), false);
    add.apply(&mut arena).unwrap();
    let (mut add, camera) = world::create(&arena, picture, Some(folder)).unwrap();
    add.apply(&mut arena).unwrap();
    let (mut add, plane) = world::add_plane(&arena, picture, camera).unwrap();
    add.apply(&mut arena).unwrap();
    doc::raster_mut(&mut arena, plane)
        .unwrap()
        .bytes_mut()
        .unwrap()
        .as_chunks_mut::<4>()
        .0
        .fill([48, 113, 189, 255]);
    let mut shot = anim::setup::create_timeline(
        &arena,
        picture,
        24,
        24,
        &anim::setup::Settings::named("Shot"),
    );
    shot.apply(&mut arena).unwrap();
    let rate = anim::timeline(&arena, picture).unwrap().rate;
    for (frame, x) in [(0, 0.), (8, 1.)] {
        let mut view = world::home();
        view.pan[0] = x;
        let time = sue_core::Time::from_frames(frame, rate);
        motion::key_camera(&arena, camera, time, &view, motion::Ease::Linear)
            .apply(&mut arena)
            .unwrap();
    }
    doc::set(camera, picture::OPACITY, 0.5)
        .apply(&mut arena)
        .unwrap();
    (arena, picture, camera, plane)
}

#[test]
fn photoshop_gets_what_a_world_camera_sees_with_its_drawings_hidden_beside_it() {
    use crate::three::world;

    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let (arena, picture, camera, plane) = shot();
    let revision = arena.revision();
    let options = RenderOptions {
        paper: true,
        drafts: false,
    };
    let mut seen = Vec::new();
    for big in [false, true] {
        for playhead in [0, 8] {
            let (bytes, features) = encode_at(&arena, picture, big, Some(playhead), None).unwrap();
            assert!(features.world);
            let psd = sue_io::psd::decode_psd(&bytes).unwrap();
            let view = crate::anim::setup::poster_view(&arena, picture, Some(playhead));
            let wanted = flatten_view(&arena, picture, options, view.as_ref()).unwrap();
            assert_eq!(psd.merged, wanted.bytes().unwrap());
            let named = |name: &str| psd.layers.iter().find(|layer| layer.name == name);
            let name = arena.get_by_id(camera).unwrap().name();
            let picture_of_it = named(&format!("{name} (camera)")).expect("the camera's layer");
            assert!(picture_of_it.visible);
            assert_eq!(picture_of_it.opacity, 128);
            let drawing = named(arena.get_by_id(plane).unwrap().name()).unwrap();
            assert!(!drawing.visible);
            assert_eq!([drawing.width, drawing.height], [40, 30]);
            assert!(named("Back").unwrap().visible && named("Title").unwrap().visible);
            // The layers make the same picture again.
            let (mut back, id) = blank();
            for (key, value) in [(picture::WIDTH, 40_i64), (picture::HEIGHT, 30)] {
                doc::set(id, key, value).apply(&mut back).unwrap();
            }
            import(&back, id, None, &psd)
                .unwrap()
                .apply(&mut back)
                .unwrap();
            let shown = crate::composite::flatten(&back, id, options).unwrap();
            let shown = shown.bytes().unwrap();
            let off = shown.iter().zip(&psd.merged).map(|(a, b)| a.abs_diff(*b));
            assert!(off.max().unwrap() <= 1);
            seen.push(psd.merged);
        }
    }
    assert_ne!(seen[0], seen[1], "the camera moved");
    assert_eq!(seen[..2], seen[2..]);
    // The scene is as it was.
    assert_eq!(arena.revision(), revision);
    assert_eq!(world::owner(&arena, plane), Some(camera));
}

#[test]
fn a_hidden_world_camera_stays_hidden_in_a_photoshop_file() {
    let (mut arena, picture, camera, _) = shot();
    doc::set(camera, picture::VISIBLE, false)
        .apply(&mut arena)
        .unwrap();
    let psd = to_psd(&arena, picture).unwrap();
    let name = format!("{} (camera)", arena.get_by_id(camera).unwrap().name());
    let layer = psd.layers.iter().find(|layer| layer.name == name).unwrap();
    assert!(!layer.visible);
    assert!(layer.pixels.iter().any(|v| *v > 0), "it can be shown again");
}

#[test]
fn poster_frame_matches_the_reopened_layers_without_discarding_other_cels() {
    use crate::anim::{self, setup};
    use sue_core::txn::Rename;

    let (mut arena, picture) = blank();
    anim::new_timeline(&arena, picture, 12, 7)
        .apply(&mut arena)
        .unwrap();
    let folder = anim::track_folder(&anim::timeline(&arena, picture).unwrap().tracks[0]).unwrap();
    let mut cel = |frame, name: &str, x: usize, rgba: [u8; 4]| {
        let (mut edit, id) = anim::new_cel(&arena, picture, folder, frame).unwrap();
        edit.apply(&mut arena).unwrap();
        Rename::new(id, name).apply(&mut arena).unwrap();
        doc::raster_mut(&mut arena, id)
            .unwrap()
            .bytes_mut()
            .unwrap()[4 * x..4 * x + 4]
            .copy_from_slice(&rgba);
        id
    };
    let first = cel(0, "First", 0, [255, 0, 0, 255]);
    let ink = cel(3, "Ink", 1, [0, 255, 0, 255]);
    let hidden = cel(6, "Hidden", 2, [0, 0, 255, 255]);
    doc::set(hidden, picture::VISIBLE, false)
        .apply(&mut arena)
        .unwrap();
    let (mut wrap, group) = doc::new_folder(&arena, picture, Some(ink), true);
    wrap.apply(&mut arena).unwrap();
    Rename::new(group, "Second").apply(&mut arena).unwrap();
    let (mut spawn, short) =
        doc::add_raster_layer(&arena, picture, None, "Short".into(), Some([255; 4])).unwrap();
    spawn.apply(&mut arena).unwrap();
    let sequence = anim::timeline(&arena, picture).unwrap();
    let sequence = anim::assign(sequence, 0, 3, Some(group), picture, 7);
    let mut sequence = anim::assign(&sequence, 0, 5, None, picture, 7);
    sequence
        .tracks
        .push(setup::layer_track("Short", short, sequence.rate, 1));
    anim::set(picture, sequence, "Exposure")
        .apply(&mut arena)
        .unwrap();
    doc::set(picture, setup::PLAY_START, 4_i64)
        .apply(&mut arena)
        .unwrap();

    let revision = arena.revision();
    let options = RenderOptions {
        paper: true,
        drafts: false,
    };
    for big in [false, true] {
        // A live playhead can precede the playback range. Frame 5 is
        // blank and frame 6 shows a manually hidden cel.
        for (playhead, red, green) in [
            (None, false, true),
            (Some(99), false, true),
            (Some(1), true, false),
            (Some(5), false, false),
            (Some(6), false, false),
        ] {
            let (bytes, _) = encode_at(&arena, picture, big, playhead, None).unwrap();
            let psd = sue_io::psd::decode_psd(&bytes).unwrap();
            let layer = |name: &str| psd.layers.iter().find(|l| l.name == name).unwrap();
            assert_eq!(layer("First").visible, red);
            assert_eq!(layer("Second").visible, green);
            assert!(
                layer("Ink").visible,
                "revealing the group reveals its drawing"
            );
            assert!(!layer("Hidden").visible && !layer("Short").visible);
            assert_eq!(layer("Hidden").pixels, [0, 0, 255, 255]);
            assert_eq!(psd.merged[3], if red { 255 } else { 0 });
            assert_eq!(psd.merged[7], if green { 255 } else { 0 });
            assert!(psd.merged[8..].iter().all(|&v| v == 0));
            let (mut back, id) = blank();
            import(&back, id, None, &psd)
                .unwrap()
                .apply(&mut back)
                .unwrap();
            let shown = crate::composite::flatten(&back, id, options).unwrap();
            assert_eq!(shown.bytes().unwrap(), psd.merged.as_slice());
        }
    }
    assert_eq!(arena.revision(), revision);
    assert!(picture::LayerStyle::of(arena.get_by_id(first).unwrap()).visible);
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
        ..Psd::default()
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
    let (psd, features) = document(&arena, picture, None).unwrap();
    assert!(features.effects);
    assert_ne!(psd.merged, source.merged);
    assert_eq!(psd.layers[0].pixels, psd.merged);
}

#[test]
fn poster_frame_matches_animated_opacity_offsets_rotation_scale_and_mask() {
    use crate::anim::{self, motion};
    use sue_core::{Rate, Time};
    let (mut arena, picture) = blank();
    anim::new_timeline(&arena, picture, 12, 4)
        .apply(&mut arena)
        .unwrap();
    let (mut spawn, ink) =
        doc::add_raster_layer(&arena, picture, None, "Ink".into(), None).unwrap();
    spawn.apply(&mut arena).unwrap();
    doc::raster_mut(&mut arena, ink)
        .unwrap()
        .bytes_mut()
        .unwrap()[16..24]
        .copy_from_slice(&[240, 160, 5, 255, 50, 200, 27, 255]);
    let options = RenderOptions {
        paper: true,
        drafts: false,
    };
    let key = |arena: &mut Arena, frame: i64, x: f64, rotation: f64, scale: f64| {
        motion::key(
            arena,
            ink,
            Time::from_frames(frame, Rate::new(12, 1)),
            &[
                (motion::POSITION_X, x),
                (motion::OPACITY, 0.5),
                (motion::ROTATION, rotation),
                (motion::SCALE, scale),
            ],
            motion::Ease::Hold,
        )
        .apply(arena)
        .unwrap();
    };
    key(&mut arena, 0, 0., 0., 1.);
    key(&mut arena, 1, 1., 0., 1.);
    key(&mut arena, 2, 0.5, 0., 1.);
    key(&mut arena, 3, 0., 90., 1.2);
    for masked in [false, true] {
        if masked {
            doc::new_mask(&arena, ink, |x, _| if x == 0 { 0.0 } else { 1.0 })
                .unwrap()
                .0
                .apply(&mut arena)
                .unwrap();
        }
        let revision = arena.revision();
        for big in [false, true] {
            for i in 1..=3 {
                let (bytes, _) = encode_at(&arena, picture, big, Some(i), None).unwrap();
                let psd = sue_io::psd::decode_psd(&bytes).unwrap();
                let layer = psd.layers.iter().find(|l| l.name == "Ink").unwrap();
                assert_eq!(layer.opacity, 128);
                assert_eq!(layer.mask.is_some(), masked);
                if i == 1 {
                    assert_eq!(layer.left, 1);
                    assert_eq!(psd.merged[23], if masked { 0 } else { 128 });
                    assert_eq!(psd.merged[27], 128);
                }
                let (mut back, id) = blank();
                import(&back, id, None, &psd)
                    .unwrap()
                    .apply(&mut back)
                    .unwrap();
                let shown = crate::composite::flatten(&back, id, options).unwrap();
                // Compare layer reconstruction with the original straight
                // colors. The merged PSD image stores RGB composited over
                // white, where a one-step change at alpha 64 represents
                // four steps in straight RGB. Check that storage exactly.
                let original = document(&arena, picture, Some(i)).unwrap().0.merged;
                let pixels = shown.bytes().unwrap();
                assert_eq!(pixels.len(), original.len());
                assert_eq!(psd.merged.len(), original.len());
                assert!(
                    pixels
                        .iter()
                        .zip(&original)
                        .all(|(x, y)| x.abs_diff(*y) <= 1),
                    "Frame {i}, masked {masked}, PSB {big}: {pixels:?} vs {original:?}"
                );
                let on_white = |rgb: &[u8]| {
                    let a = f64::from(rgb[3]) / 255.0;
                    [0, 1, 2].map(|c| (f64::from(rgb[c]) * a + 255.0 * (1.0 - a)).round() as u8)
                };
                for (src, dst) in original
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .zip(psd.merged.as_chunks::<4>().0)
                {
                    assert_eq!(src[3], dst[3]);
                    assert_eq!(on_white(src), on_white(dst));
                }
            }
        }
        assert_eq!(revision, arena.revision());
    }
}
