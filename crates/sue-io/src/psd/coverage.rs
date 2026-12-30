use super::*;

fn tiny() -> Psd {
    let mut layer = PsdLayer::pixels("Ink", -1, 0, 2, 1, [7, 8, 9, 255].repeat(2));
    layer.locked = true;
    layer.alpha_locked = true;
    layer.mask = Some(PsdMask {
        left: 0,
        top: -1,
        width: 1,
        height: 2,
        pixels: vec![0, 128],
        outside: 255,
        enabled: false,
        linked: false,
        fine: Vec::new(),
    });
    Psd {
        width: 1,
        height: 1,
        layers: vec![layer],
        merged: vec![7, 8, 9, 255],
        ..Psd::default()
    }
}

#[test]
fn photoshop_masks_locks_resolution_and_feature_notes_round_trip() {
    for big in [false, true] {
        let document = tiny();
        let data = encode_psd_at(&document, big, Some(350.5)).unwrap();
        assert_eq!(psd_info(&data).unwrap().dpi, Some(350.5));
        let (read, features) = decode_psd_with_features(&data).unwrap();
        assert_eq!(read, document);
        assert_eq!(features, PsdFeatures::default());
        // Presence of a tagged layer is enough to warn about a feature.
        // No live data from an unknown tag is invented from the pixels.
        let start = data
            .windows(8)
            .position(|window| window == b"8BIMlspf")
            .unwrap()
            + 4;
        for key in [b"TySh", b"lfx2", b"curv", b"vmsk", b"SoLd"] {
            let mut tagged = data.clone();
            tagged[start..start + 4].copy_from_slice(key);
            let (read, features) = decode_psd_with_features(&tagged).unwrap();
            assert_eq!(read.layers[0].pixels, document.layers[0].pixels);
            assert_eq!(features.text, key == b"TySh");
            assert_eq!(features.effects, key == b"lfx2");
            assert_eq!(features.adjustments, key == b"curv");
            assert_eq!(features.shapes, key == b"vmsk");
            assert_eq!(features.objects, key == b"SoLd");
        }
    }
}

#[test]
fn photoshop_size_and_channel_checks_reject_incomplete_data() {
    let mut room = PixelBudget { remaining: 12 };
    assert_eq!(room.reserve(2, 1, 4).unwrap(), 8);
    assert!(room.reserve(2, 1, 4).is_err());
    assert_eq!(room.reserve(2, 2, 1).unwrap(), 4);
    assert!(
        PixelBudget::default()
            .reserve(PSB_MAX_SIDE + 1, 1, 1)
            .is_err()
    );
    assert!(
        PixelBudget::default()
            .reserve(PSB_MAX_SIDE, PSB_MAX_SIDE, 4)
            .is_err()
    );
    assert!(unpackbits(&[0, 5], 2).is_err());
    assert!(unpackbits(&[1, 5, 6], 1).is_err());
    for big in [false, true] {
        let data = encode_psd(&tiny(), big).unwrap();
        for end in 0..data.len() {
            assert!(decode_psd(&data[..end]).is_err(), "cut after {end}");
        }
        let mut document = tiny();
        document.layers[0].top = i32::MAX;
        assert!(encode_psd(&document, big).is_err());
        let mut document = tiny();
        document.layers[0].mask.as_mut().unwrap().pixels.pop();
        assert!(encode_psd(&document, big).is_err());
    }
}

/// Optional, read-only checks on the Krita PSD plugin's public samples.
/// SUE_PSD_FIXTURES points at plugins/impex/psd/tests/data.
#[test]
fn photoshop_reference_files_identify_masks_groups_resolution_and_live_features() {
    let Some(folder) = std::env::var_os("SUE_PSD_FIXTURES") else {
        return;
    };
    let root = std::path::Path::new(&folder);
    let read = |name: &str| {
        let bytes = std::fs::read(root.join(name)).unwrap();
        let info = psd_info(&bytes).unwrap();
        let (picture, features) =
            decode_psd_with_features(&bytes).unwrap_or_else(|message| panic!("{name}: {message}"));
        (picture, info, features)
    };
    let (picture, _, _) = read("sources/masks.psd");
    assert_eq!((picture.width, picture.height), (220, 220));
    let mask = picture
        .layers
        .iter()
        .find_map(|layer| layer.mask.as_ref())
        .unwrap();
    assert_eq!(
        (mask.left, mask.top, mask.width, mask.height),
        (27, 6, 187, 206)
    );
    assert!(mask.pixels.iter().any(|&pixel| pixel != 0));
    let (groups, _, _) = read("group_layers.psd");
    assert!(
        groups.layers.iter().any(
            |layer| matches!(layer.kind, PsdKind::FolderOpen { .. }) && &layer.blend == b"pass"
        )
    );
    let (_, info, text) = read("sources/rgb-paragraph-text.psd");
    assert_eq!(info.dpi, Some(300.0));
    assert!(text.text);
    assert!(read("testing_psd_ls.psd").2.effects);
    assert!(read("sources/vector_mask.psd").2.shapes);
}
