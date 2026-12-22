use super::*;
use crate::composite::{Compositor, RenderOptions, render};
use crate::{doc, psd_io};
use sue_core::txn::Relate;
use sue_core::{Relation, ReversibleTransaction, SueFile, UndoStack};

fn canvas(width: u32, height: u32) -> (Arena, EntityId, EntityId) {
    let mut arena = Arena::new();
    let (mut edit, page) = doc::create(&doc::NewPicture {
        width,
        height,
        paper: None,
        ..doc::NewPicture::default()
    })
    .unwrap();
    edit.apply(&mut arena).unwrap();
    let first = picture::layers(&arena, page)[0];
    (arena, page, first)
}

fn shown(arena: &Arena, page: EntityId) -> Vec<u8> {
    let [w, h] = size_of(arena, page).unwrap();
    render(arena, page, [0, 0, w, h], RenderOptions::default())
}

fn reopen(arena: &Arena) -> Arena {
    let mut file = SueFile::new();
    file.set_arena(arena);
    SueFile::from_bytes(&file.to_bytes())
        .unwrap()
        .arena(&sue_model::registry())
        .unwrap()
}

fn settings(arena: &Arena, layer: EntityId) -> Option<Pattern> {
    Pattern::of(arena.get_by_id(layer).unwrap())
}

fn insert(arena: &mut Arena, page: EntityId, pattern: Pattern) -> EntityId {
    let (mut edit, layer) = create(arena, page, None, pattern, None).unwrap();
    edit.apply(arena).unwrap();
    layer
}

#[test]
fn motifs_have_distinct_antialiased_ink_and_respond_to_their_controls() {
    let mut previous = Vec::new();
    for motif in Motif::ALL {
        let base = Pattern::preset(motif);
        let tile = base.pixels();
        assert!(tile == base.pixels(), "{motif:?} must be repeatable");
        assert_eq!(tile.len(), (base.size * base.size * 4) as usize);
        assert!(!previous.contains(&tile));
        let alpha: Vec<_> = tile.as_chunks::<4>().0.iter().map(|p| p[3]).collect();
        let mean = alpha.iter().map(|a| f64::from(*a)).sum::<f64>() / alpha.len() as f64;
        assert!((8.0..225.0).contains(&mean), "{motif:?} coverage {mean}");
        assert!(alpha.iter().any(|a| (5..=250).contains(a)));
        assert!(alpha.contains(&0), "{motif:?} leaves no paper");
        assert!(alpha.iter().any(|a| *a > 190), "{motif:?} has no clear ink");
        for next in [
            Pattern {
                detail: base.detail + 1,
                ..base
            },
            Pattern {
                variation: 15,
                ..base
            },
            Pattern { weight: 82, ..base },
            Pattern { seed: 71, ..base },
        ] {
            assert!(next.pixels() != tile, "{next:?}");
        }
        previous.push(tile);
    }
}

#[test]
fn odd_repeats_tile_exactly_and_opaque_paper_survives_translucent_ink() {
    let pattern = Pattern {
        size: 39,
        detail: 2,
        seed: 43,
        ink: [240, 24, 36, 117],
        paper: [3, 51, 180, 255],
        transparent: false,
        ..Pattern::preset(Motif::Fans)
    };
    let (mut arena, page, _) = canvas(117, 78);
    let layer = insert(&mut arena, page, pattern);
    let rendered = shown(&arena, page);
    for y in 0..39 {
        for x in 0..78 {
            let at = (y * 117 + x) * 4;
            let sample = |delta: usize| &rendered[at + delta..at + delta + 4];
            assert_eq!(sample(0), sample(39 * 4));
            assert_eq!(sample(0), sample(39 * 117 * 4));
            assert_eq!(sample(0)[3], 255);
        }
    }
    let alpha_only = Pattern {
        transparent: true,
        ..pattern
    }
    .pixels();
    for p in alpha_only.as_chunks::<4>().0 {
        assert!(p[3] <= 117);
        if p[3] == 0 {
            assert_eq!(*p, [0; 4]);
        } else {
            assert_eq!(p[..3], pattern.ink[..3]);
        }
    }
    assert_eq!(settings(&arena, layer), Some(pattern));
}

#[test]
fn selection_and_generator_undo_together_and_remain_editable_after_reopen() {
    let (mut arena, page, first) = canvas(9, 5);
    let before = shown(&arena, page);
    let mut mask = vec![0; 45];
    mask[19..24].copy_from_slice(&[60, 128, 255, 204, 120]);
    let selection = Selection::from_mask(9, 5, mask.clone()).unwrap();
    let pattern = Pattern {
        transparent: false,
        ink: [76, 11, 250, 179],
        paper: [22, 197, 216, 255],
        ..Pattern::preset(Motif::Ribbon)
    };
    let mut history = UndoStack::new();
    let (edit, layer) = create(&arena, page, Some(first), pattern, Some(&selection)).unwrap();
    assert_eq!(picture::layers(&arena, page), [first]);
    history.apply(&mut arena, edit).unwrap();
    let image = linked::embedded(&arena, layer).unwrap();
    let mask_id = doc::mask_of(&arena, layer).unwrap();
    let after = shown(&arena, page);
    assert_eq!(
        after
            .as_chunks::<4>()
            .0
            .iter()
            .map(|p| p[3])
            .collect::<Vec<_>>(),
        mask
    );
    history.undo(&mut arena).unwrap();
    assert_eq!(shown(&arena, page), before);
    for id in [layer, mask_id, image] {
        assert!(arena.get_by_id(id).is_err());
    }
    history.redo(&mut arena).unwrap();
    let mut loaded = reopen(&arena);
    assert_eq!(settings(&loaded, layer), Some(pattern));
    assert_eq!(shown(&loaded, page), after);
    assert_eq!(doc::mask_of(&loaded, layer), Some(mask_id));
    assert_eq!(linked::embedded(&loaded, layer), Some(image));
    let next = Pattern {
        motif: Motif::Twill,
        ink: [5, 45, 23, 255],
        paper: [230, 234, 211, 255],
        size: 96,
        ..pattern
    };
    let mut edits = UndoStack::new();
    let change = revise(&loaded, layer, pattern, next).unwrap().unwrap();
    edits.apply(&mut loaded, change).unwrap();
    let new = shown(&loaded, page);
    assert_ne!(new, after);
    assert_eq!(doc::mask_of(&loaded, layer), Some(mask_id));
    assert_eq!(settings(&loaded, layer), Some(next));
    assert_eq!(doc::material_image(&loaded, layer).unwrap().width(), 96);
    edits.undo(&mut loaded).unwrap();
    assert_eq!(settings(&loaded, layer), Some(pattern));
    assert_eq!(shown(&loaded, page), after);
    edits.redo(&mut loaded).unwrap();
    assert_eq!(shown(&reopen(&loaded), page), new);
}

#[test]
fn edit_refreshes_cached_tiles_without_moving_a_pattern_or_its_copy() {
    let (mut arena, page, _) = canvas(97, 73);
    let base = Pattern::preset(Motif::Contours);
    let layer = insert(&mut arena, page, base);
    doc::set(layer, doc::MATERIAL_ANGLE, 37.0)
        .apply(&mut arena)
        .unwrap();
    doc::set(layer, doc::MATERIAL_SCALE, 1.47)
        .apply(&mut arena)
        .unwrap();
    let place = Placement::of(arena.get_by_id(layer).unwrap());
    let (mut duplicate, copy) = doc::duplicate(&arena, page, layer).unwrap();
    duplicate.apply(&mut arena).unwrap();
    assert_ne!(
        linked::embedded(&arena, layer),
        linked::embedded(&arena, copy)
    );
    let mut cache = Compositor::new(page);
    assert!(cache.sync(&arena));
    let before = cache.display().0.to_vec();
    let next = Pattern {
        ink: [251, 0, 53, 255],
        ..base
    };
    revise(&arena, copy, base, next)
        .unwrap()
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    assert!(cache.sync(&arena));
    let mut fresh = Compositor::new(page);
    assert!(fresh.sync(&arena));
    assert!(cache.display().0 == fresh.display().0);
    assert!(cache.display().0 != before);
    assert_eq!(settings(&arena, copy), Some(next));
    assert_eq!(settings(&arena, layer), Some(base));
    assert_eq!(Placement::of(arena.get_by_id(copy).unwrap()), place);
    assert!(doc::material_image(&arena, layer).unwrap().bytes().unwrap() == base.pixels());
    assert!(revise(&arena, copy, base, next).is_err());
    assert!(revise(&arena, copy, next, next).unwrap().is_none());
}

#[test]
fn raster_export_and_plain_material_conversion_keep_the_picture() {
    let (mut arena, page, source) = canvas(113, 78);
    let base = Pattern {
        seed: 415,
        size: 61,
        ink: [199, 122, 54, 228],
        ..Pattern::preset(Motif::Inlay)
    };
    let layer = insert(&mut arena, page, base);
    let before = shown(&arena, page);
    // This is the common fallback used by layered PSD and Clip exports.
    let (raster, at) = psd_io::shown_alone(&arena, page, layer).unwrap();
    assert_eq!(at, [0, 0]);
    assert!(raster.bytes().unwrap() == before);
    assert!(linked::reconnect(&arena, layer, Some(source)).is_err());
    let mut history = UndoStack::new();
    let plain = embed(&arena, layer, base).unwrap();
    history.apply(&mut arena, plain).unwrap();
    assert!(!is_pattern(arena.get_by_id(layer).unwrap()));
    assert!(shown(&arena, page) == before);
    assert!(linked::reconnect(&arena, layer, Some(source)).is_ok());
    history.undo(&mut arena).unwrap();
    assert_eq!(settings(&arena, layer), Some(base));
    let (edit, _) = doc::rasterize(&arena, page, layer).unwrap();
    history.apply(&mut arena, edit).unwrap();
    assert!(shown(&arena, page) == before);
    history.undo(&mut arena).unwrap();
    assert_eq!(settings(&arena, layer), Some(base));
}

#[test]
fn malformed_locked_or_shared_tiles_are_never_regenerated() {
    let (mut arena, page, _) = canvas(45, 45);
    let base = Pattern::preset(Motif::Twill);
    let next = Pattern::preset(Motif::Fans);
    let layer = insert(&mut arena, page, base);
    let image = linked::embedded(&arena, layer).unwrap();
    let mut locked = doc::set(layer, picture::LOCKED, true);
    locked.apply(&mut arena).unwrap();
    assert!(revise(&arena, layer, base, next).is_err());
    assert!(embed(&arena, layer, base).is_err());
    locked.revert(&mut arena).unwrap();
    let previous = shown(&arena, page);
    for (key, value) in [
        (KIND, Value::from("future-art")),
        (SIZE, Value::Int(i64::MAX)),
        (DETAIL, Value::Int(-1)),
    ] {
        let mut corrupt = doc::set(layer, key, value);
        corrupt.apply(&mut arena).unwrap();
        assert!(is_pattern(arena.get_by_id(layer).unwrap()));
        assert_eq!(settings(&arena, layer), None);
        assert_eq!(shown(&arena, page), previous);
        assert!(revise(&arena, layer, base, next).is_err());
        corrupt.revert(&mut arena).unwrap();
    }
    let other = insert(&mut arena, page, next);
    Relate::new(Relation::new(other, doc::MATERIAL_IMAGE, image))
        .apply(&mut arena)
        .unwrap();
    assert!(revise(&arena, layer, base, next).is_err());
    assert!(embed(&arena, layer, base).is_err());
    assert!(raster(&arena, image).unwrap().bytes().unwrap() == base.pixels());
    let bad = Selection::all(1, 1);
    assert!(create(&arena, page, None, base, Some(&bad)).is_err());
    let excessive = Pattern {
        size: u32::MAX,
        detail: u32::MAX,
        variation: u32::MAX,
        weight: u32::MAX,
        seed: u32::MAX,
        ..base
    };
    assert_eq!(excessive.pixels().len(), 384 * 384 * 4);
}

/// A manual visual check of actual composited picture layers. Each
/// column shows one motif, read top to bottom as the starting design,
/// a revision in gold, then translucent ink rotated over a fill.
#[test]
#[ignore = "set SUE_PATTERN_SHEET to an output directory to save patterns.png"]
fn pattern_sheet() {
    let Some(folder) = std::env::var_os("SUE_PATTERN_SHEET").filter(|v| !v.is_empty()) else {
        return;
    };
    let folder = std::path::PathBuf::from(folder);
    std::fs::create_dir_all(&folder).unwrap();
    const W: usize = 248;
    const H: usize = 208;
    const BORDER: usize = 12;
    let width = (W + BORDER) * Motif::ALL.len() + BORDER;
    let height = (H + BORDER) * 3 + BORDER;
    let mut pixels = vec![255; width * height * 4];
    for (column, motif) in Motif::ALL.into_iter().enumerate() {
        println!("{}  {motif:?}", column + 1);
        let (mut arena, page, first) = canvas(W as u32, H as u32);
        let (mut fill, id) = doc::new_fill_layer(
            &arena,
            page,
            Some(first),
            "Paper",
            Color::srgb8(251, 209, 189),
        );
        fill.apply(&mut arena).unwrap();
        let base = Pattern {
            ink: [27, 49, 74, 255],
            paper: [251, 247, 235, 255],
            transparent: false,
            ..Pattern::preset(motif)
        };
        let (mut add, layer) = create(&arena, page, Some(id), base, None).unwrap();
        add.apply(&mut arena).unwrap();
        let gold = Pattern {
            ink: [250, 202, 103, 255],
            paper: [31, 53, 60, 255],
            size: 221,
            detail: base.detail + 1,
            variation: 23,
            weight: 54,
            seed: 57,
            ..base
        };
        let clear = Pattern {
            ink: [135, 44, 71, 199],
            transparent: true,
            seed: 149,
            variation: 86,
            weight: 47,
            ..base
        };
        for (row, draft) in [base, gold, clear].into_iter().enumerate() {
            let original = settings(&arena, layer).unwrap();
            if let Some(mut change) = revise(&arena, layer, original, draft).unwrap() {
                change.apply(&mut arena).unwrap();
            }
            if draft.transparent {
                doc::set(layer, doc::MATERIAL_ANGLE, 23.0)
                    .apply(&mut arena)
                    .unwrap();
                doc::set(layer, doc::MATERIAL_SCALE, 0.85)
                    .apply(&mut arena)
                    .unwrap();
            }
            let tile = shown(&arena, page);
            let left = BORDER + column * (W + BORDER);
            let top = BORDER + row * (H + BORDER);
            for (y, line) in tile.as_chunks::<{ W * 4 }>().0.iter().enumerate() {
                let start = ((top + y) * width + left) * 4;
                pixels[start..start + line.len()].copy_from_slice(line);
            }
        }
    }
    let bytes = sue_io::encode_png_rgba(width as u32, height as u32, &pixels).unwrap();
    let path = folder.join("patterns.png");
    std::fs::write(&path, bytes).unwrap();
    println!("{}", path.display());
}
