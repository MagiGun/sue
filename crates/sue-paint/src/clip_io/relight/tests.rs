use super::*;
use crate::clip_io;
use crate::composite::{RenderOptions, flatten};
use crate::select::Selection;
use crate::shading::layer::{link, prepare};
use sue_core::{ReversibleTransaction, UndoStack};
use sue_model::picture::{self, LayerStyle};

fn drawing() -> (Arena, EntityId, EntityId) {
    let mut arena = Arena::new();
    let (mut edit, page) = doc::create(&doc::NewPicture {
        width: 16,
        height: 16,
        paper: None,
        ..Default::default()
    })
    .unwrap();
    edit.apply(&mut arena).unwrap();
    let base = picture::layers(&arena, page)[0];
    let pixels = doc::raster_mut(&mut arena, base)
        .unwrap()
        .bytes_mut()
        .unwrap();
    for y in 2..13 {
        for x in 2..13 {
            let i = 4 * (16 * y + x);
            pixels[i..i + 4].copy_from_slice(&[230, 150, 110, if x == 12 { 128 } else { 255 }]);
        }
    }
    (arena, page, base)
}

fn settings() -> shading::Settings {
    shading::Settings {
        angle: 180.,
        strength: 1.,
        bands: 1,
        ..Default::default()
    }
}

fn shade(
    arena: &mut Arena,
    page: EntityId,
    base: EntityId,
    selection: Option<&Selection>,
) -> EntityId {
    let input = prepare(arena, page, base, selection).unwrap();
    let (mut edit, light) = input
        .apply(arena, input.generate(settings()).unwrap(), false)
        .unwrap();
    edit.apply(arena).unwrap();
    light
}

fn exported(arena: &Arena, page: EntityId) -> ClipDocument {
    let bytes = clip_io::encode(arena, page).unwrap();
    sue_io::clip::read(&bytes).unwrap()
}

fn opened(doc: &ClipDocument) -> (Arena, EntityId, Report) {
    let (mut edit, page, report) = clip_io::new_picture(doc, "Page", "Open").unwrap();
    let mut arena = Arena::new();
    edit.apply(&mut arena).unwrap();
    (arena, page, report)
}

#[test]
fn relight_round_trip_keeps_selection_offsets_and_alpha_and_reviews_every_export() {
    let (mut arena, page, base) = drawing();
    doc::set(base, picture::X, 2_i64).apply(&mut arena).unwrap();
    doc::set(base, picture::Y, -1_i64)
        .apply(&mut arena)
        .unwrap();
    let (mut mask, _) = doc::new_mask(&arena, base, |x, _| if x == 11 { 0.5 } else { 1. }).unwrap();
    mask.apply(&mut arena).unwrap();
    let mut values = vec![255; 256];
    for row in values.as_chunks_mut::<16>().0 {
        row[..5].fill(0);
        row[14] = 128;
    }
    let selection = Selection::from_mask(16, 16, values).unwrap();
    let light = shade(&mut arena, page, base, Some(&selection));
    let original = prepare(&arena, page, light, None).unwrap();
    let image = flatten(&arena, page, RenderOptions::default()).unwrap();
    assert_eq!(image.bytes().unwrap()[(6 * 16 + 14) * 4 + 3], 128);

    let (bytes, report) = clip_io::encode_with_report(&arena, page).unwrap();
    assert!(!report.exact());
    assert_eq!(report.lines[0].outcome, Outcome::Exact);
    assert_eq!(report.lines[1].outcome, Outcome::Live);
    assert!(report.lines[1].approximated);
    assert!(report.summary().contains(&tr!("clip-report-relight")));
    let file = sue_io::clip::read(&bytes).unwrap();
    let row = &file.layers()[1];
    assert!(row.clipped());
    assert_eq!(row.composite, composite_of(BlendMode::Multiply));
    assert_eq!(
        row.pixels.as_ref().unwrap().decode().unwrap().data,
        doc::raster(&arena, light).unwrap().bytes().unwrap()
    );
    assert_eq!(Lights::read(&file).restored.len(), 1);
    assert!(file.sue.is_none());

    let (mut reopened, page, read) = opened(&file);
    assert!(read.exact(), "{read:?}");
    let ids = picture::layers(&reopened, page);
    assert_ne!(ids[0], base);
    assert_eq!(
        link(reopened.get_by_id(ids[1]).unwrap()),
        Some((ids[0], settings()))
    );
    assert_eq!(
        flatten(&reopened, page, RenderOptions::default()).unwrap(),
        image
    );
    let again = prepare(&reopened, page, ids[1], None).unwrap();
    assert_eq!(again.offset(), [2, -1]);
    assert_eq!(again.selection(), original.selection());
    assert!(!again.edited());
    let (file, report) = clip_io::document(&reopened, page).unwrap();
    assert_eq!(report.lines[1].outcome, Outcome::Live);
    assert!(report.lines[1].approximated);
    assert_eq!(Lights::read(&file).restored.len(), 1);
    let next = shading::Settings {
        color: [32, 45, 70],
        ..settings()
    };
    let (edit, update) = again
        .apply(&reopened, again.generate(next).unwrap(), false)
        .unwrap();
    assert_eq!(update, ids[1]);
    let mut history = UndoStack::new();
    history.apply(&mut reopened, edit).unwrap();
    let (saved, _, _) = opened(&exported(&reopened, page));
    assert!(
        saved
            .iter()
            .any(|(_, e)| link(e).is_some_and(|(_, s)| s == next))
    );
    assert!(history.undo(&mut reopened).unwrap());
    assert_eq!(
        flatten(&reopened, page, RenderOptions::default()).unwrap(),
        image
    );
    doc::delete(ids[1]).apply(&mut reopened).unwrap();
    let after = exported(&reopened, page);
    assert!(!after.foreign.rows.iter().any(|row| row.table == TABLE));
}

#[test]
fn hand_painted_shadows_still_require_a_variation_and_hidden_lights_relink() {
    let (mut arena, page, base) = drawing();
    let light = shade(&mut arena, page, base, None);
    doc::raster_mut(&mut arena, light)
        .unwrap()
        .bytes_mut()
        .unwrap()[300..304]
        .copy_from_slice(&[5, 14, 123, 201]);
    let (mut arena, page, _) = opened(&exported(&arena, page));
    let ids = picture::layers(&arena, page);
    let input = prepare(&arena, page, ids[1], None).unwrap();
    assert!(input.edited());
    let next = input.generate(settings()).unwrap();
    assert!(input.apply(&arena, next.clone(), false).is_err());
    let (mut edit, _) = input.apply(&arena, next, true).unwrap();
    edit.apply(&mut arena).unwrap();
    let mut file = exported(&arena, page);
    file.foreign.rows.reverse();
    let (arena, page, report) = opened(&file);
    assert!(report.exact());
    let ids = picture::layers(&arena, page);
    assert_eq!(ids.len(), 3);
    for &id in &ids[1..] {
        assert_eq!(
            link(arena.get_by_id(id).unwrap()),
            Some((ids[0], settings()))
        );
    }
    assert!(!LayerStyle::of(arena.get_by_id(ids[2]).unwrap()).visible);
    assert_eq!(
        &doc::raster(&arena, ids[2]).unwrap().bytes().unwrap()[300..304],
        &[5, 14, 123, 201]
    );
}

#[test]
fn inserting_a_lit_folder_only_links_to_its_own_imported_drawing() {
    let (mut arena, page, base) = drawing();
    let (mut wrap, folder) = doc::new_folder(&arena, page, Some(base), true);
    wrap.apply(&mut arena).unwrap();
    doc::set(folder, picture::BLEND, BlendMode::Normal.name())
        .apply(&mut arena)
        .unwrap();
    let light = shade(&mut arena, page, folder, None);
    let file = exported(&arena, page);
    let (mut target, other, existing) = drawing();
    let (edit, report) =
        clip_io::into_picture(&target, other, Some(existing), &file, "Insert").unwrap();
    assert!(report.exact());
    let mut history = UndoStack::new();
    history.apply(&mut target, edit).unwrap();
    let ids = picture::layers(&target, other);
    assert_eq!(ids.len(), 4);
    assert_ne!(ids[2], folder);
    assert_ne!(ids[3], light);
    assert_eq!(doc::folder_of(&target, ids[1]), Some(ids[2]));
    assert_eq!(
        link(target.get_by_id(ids[3]).unwrap()),
        Some((ids[2], settings()))
    );
    assert!(history.undo(&mut target).unwrap());
    assert_eq!(picture::layers(&target, other), [existing]);
    assert!(history.redo(&mut target).unwrap());
    assert_eq!(
        prepare(&target, other, ids[3], None).unwrap().source_id(),
        ids[2]
    );
}

#[test]
fn stale_ambiguous_or_invalid_parts_never_create_a_link() {
    let (mut arena, page, base) = drawing();
    let selection = Selection::from_mask(16, 16, vec![192; 256]).unwrap();
    shade(&mut arena, page, base, Some(&selection));
    let original = exported(&arena, page);
    let row = original
        .foreign
        .rows
        .iter()
        .position(|row| row.table == TABLE)
        .unwrap();
    for case in 0..10 {
        let mut file = original.clone();
        match case {
            0 => file.root.children[0].uuid = "replaced".into(),
            1 => file.root.children[1].clip = 0,
            2 => file.root.children[1].composite = composite_of(BlendMode::Normal),
            3 => file.foreign.rows.push(file.foreign.rows[row].clone()),
            4 => {
                let Sql::Blob(data) = &mut file.foreign.rows[row]
                    .columns
                    .iter_mut()
                    .find(|(key, _)| key == "Data")
                    .unwrap()
                    .1
                else {
                    panic!()
                };
                *data.last_mut().unwrap() ^= 1;
            }
            5 => {
                let ordinary = file.root.children[1].clone();
                file.root.children.insert(1, ordinary);
                file.root.children[1].uuid = "unrelated".into();
            }
            6 => file.root.children.push(file.root.children[0].clone()),
            7 => {
                let version = file.foreign.rows[row]
                    .columns
                    .iter_mut()
                    .find(|(key, _)| key == "Version")
                    .unwrap();
                version.1 = Sql::Integer(VERSION + 1);
            }
            _ => {
                let ids = picture::layers(&arena, page);
                let mut recipe = Recipe::from_layer(arena.get_by_id(ids[1]).unwrap(), 0).unwrap();
                if case == 8 {
                    recipe.base = u32::MAX;
                } else {
                    recipe.settings = "v1,NaN,35,56,1,92,77,133,0,1,true";
                }
                file.foreign.rows[row] = recipe.row(
                    &ClipLayerPath(vec![1]),
                    &file.layers()[1].uuid,
                    &file.layers()[0].uuid,
                );
            }
        }
        let (arena, page, report) = opened(&file);
        assert!(!report.exact(), "case {case}");
        assert!(
            report
                .parts
                .iter()
                .any(|line| line.outcome == Outcome::LeftOut)
        );
        for id in picture::layers(&arena, page) {
            let item = arena.get_by_id(id).unwrap();
            assert!(item.property("shade.version").is_none());
            assert!(item.property("shade.source").is_none());
        }
        let (saved, exported) = clip_io::document(&arena, page).unwrap();
        assert!(!exported.exact());
        assert_eq!(saved.foreign.rows, file.foreign.rows);
    }
}

#[test]
fn broken_links_warn_without_changing_pixels_or_clipping_and_ordinary_clips_stay_ordinary() {
    let (mut arena, page, base) = drawing();
    let light = shade(&mut arena, page, base, None);
    doc::set(light, "shade.source", Value::Entity(EntityId::new()))
        .apply(&mut arena)
        .unwrap();
    let (mut file, report) = clip_io::document(&arena, page).unwrap();
    assert_eq!(report.lines[1].outcome, Outcome::Flattened);
    assert!(report.lines[1].approximated);
    assert!(report.summary().contains(&tr!("clip-report-relight-loss")));
    assert!(file.layers()[1].clipped());
    assert_eq!(
        file.layers()[1].composite,
        composite_of(BlendMode::Multiply)
    );
    assert!(file.foreign.rows.is_empty());
    let (ordinary, other, report) = opened(&file);
    assert!(report.exact());
    let (rewritten, report) = clip_io::document(&ordinary, other).unwrap();
    assert!(report.exact());
    assert!(rewritten.layers()[1].clipped());
    assert_eq!(rewritten.layers()[1].pixels, file.layers()[1].pixels);
    file.root.children[1].clip = 0;
    let (ordinary, other, _) = opened(&file);
    assert!(!exported(&ordinary, other).layers()[1].clipped());
}

#[test]
fn limits_total_selection_work_before_decompression() {
    let (mut arena, page, base) = drawing();
    let selection = Selection::from_mask(16, 16, vec![128; 256]).unwrap();
    let light = shade(&mut arena, page, base, Some(&selection));
    let file = exported(&arena, page);
    let recipe = Recipe::from_layer(arena.get_by_id(light).unwrap(), 0).unwrap();
    let mut checked = Checked {
        expanded: 2 * shading::MAX_PIXELS - 1,
        ..Default::default()
    };
    assert!(
        checked
            .accept(&file, &ClipLayerPath(vec![1]), &recipe)
            .is_none()
    );
    assert!(checked.bases.is_empty());
}
