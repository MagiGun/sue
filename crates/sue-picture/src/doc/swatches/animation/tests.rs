use super::*;
use crate::composite::{self, Compositor, FrameView, RenderOptions};
use crate::doc::swatches;
use crate::{anim, doc};
use sue_core::txn::Relate;
use sue_core::{CHILD, Rate, Relation, ReversibleTransaction, SueFile, UndoStack};

fn red() -> Color {
    Color::srgb8(255, 0, 0)
}
fn blue() -> Color {
    Color::srgb8(0, 0, 255)
}
fn green() -> Color {
    Color::srgb8(0, 255, 0)
}
fn time(frame: i64) -> Time {
    Time::from_frames(frame, Rate::FPS_24)
}
fn key(color: Color, transition: Transition) -> ColorKey {
    ColorKey { color, transition }
}
fn at(arena: &Arena, picture: EntityId, frame: u32) -> FrameView {
    anim::frame_view(arena, picture, frame, None, None).unwrap()
}

fn fixture() -> (Arena, EntityId, [EntityId; 3], EntityId) {
    let mut arena = Arena::new();
    let (mut make, picture) = doc::create(&doc::NewPicture {
        width: 3,
        height: 1,
        paper: None,
        ..Default::default()
    })
    .unwrap();
    make.apply(&mut arena).unwrap();
    anim::new_timeline(&arena, picture, 24, 24)
        .apply(&mut arena)
        .unwrap();
    let (mut add, ids) = swatches::add(
        &arena,
        &[
            ("Iris".into(), red()),
            ("Hair".into(), green()),
            ("Ribbon".into(), red()),
        ],
    )
    .unwrap();
    add.apply(&mut arena).unwrap();
    let (mut link, fill) = swatches::new_fill(&arena, picture, None, ids[0]).unwrap();
    link.apply(&mut arena).unwrap();
    (arena, picture, ids.try_into().unwrap(), fill)
}

fn rgba(arena: &Arena, picture: EntityId, frame: u32) -> Vec<u8> {
    composite::render_view(
        arena,
        picture,
        [0, 0, 3, 1],
        RenderOptions::default(),
        Some(&at(arena, picture, frame)),
    )
}

#[test]
fn swatch_animation_baking_captures_the_visible_key_and_undo_restores_link() {
    let (mut arena, picture, [id, ..], fill) = fixture();
    // New Timeline puts an empty animation folder between the raster
    // and the linked fill. Remove it just as an artist preparing a bake
    // would. Merge Down needs the raster immediately below the fill.
    let empty = doc::layers(&arena, picture)
        .into_iter()
        .find(|row| anim::is_animation_folder(&arena, row.id))
        .unwrap()
        .id;
    assert!(anim::cels(&arena, picture, empty).is_empty());
    anim::delete_folder(&arena, picture, empty)
        .apply(&mut arena)
        .unwrap();
    let below = doc::layers(&arena, picture)
        .into_iter()
        .find(|item| item.id != fill && doc::raster(&arena, item.id).is_some())
        .unwrap()
        .id;
    put(&arena, id, time(4), key(green(), Transition::Hold))
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    let expected = rgba(&arena, picture, 4);
    assert_eq!(expected, [0, 255, 0, 255].repeat(3));
    assert_ne!(rgba(&arena, picture, 0), expected);
    for (mut edit, baked) in [
        doc::rasterize_at(&arena, picture, fill, 4).unwrap(),
        doc::merge_layers_at(&arena, picture, &[below, fill], 4).unwrap(),
        doc::merge_down_at(&arena, picture, fill, 4).unwrap(),
        doc::merge_visible_here_at(&arena, picture, 4).unwrap(),
        doc::merge_visible_at(&arena, picture, 4, false).unwrap(),
        doc::merge_visible_at(&arena, picture, 4, true).unwrap(),
    ] {
        let mut trial = arena.clone();
        edit.apply(&mut trial).unwrap();
        assert_eq!(
            doc::raster(&trial, baked).unwrap().bytes().unwrap(),
            expected
        );
        assert_eq!(rgba(&trial, picture, 0), expected);
        edit.revert(&mut trial).unwrap();
        assert_eq!(swatches::link(trial.get_by_id(fill).unwrap()), Some(id));
        assert_eq!(rgba(&trial, picture, 0), [255, 0, 0, 255].repeat(3));
        assert_eq!(rgba(&trial, picture, 4), expected);
    }
}

#[test]
fn swatch_animation_holds_and_interpolates_straight_rgba_with_base_before_first() {
    let (mut arena, picture, [id, _, _], fill) = fixture();
    let stamp = arena.get_by_id(fill).unwrap().revision();
    let transparent_red = Color { alpha: 0., ..red() };
    assert!(at(&arena, picture, 0).fill_colors.is_empty());
    // Insert out of order. The outgoing mode lives on the earlier key.
    for (frame, k) in [
        (10, key(blue(), Transition::Hold)),
        (2, key(green(), Transition::Hold)),
        (6, key(transparent_red, Transition::Linear)),
    ] {
        put(&arena, id, time(frame), k)
            .unwrap()
            .apply(&mut arena)
            .unwrap();
    }
    assert_eq!(
        times(&arena, id).collect::<Vec<_>>(),
        [time(2), time(6), time(10)]
    );
    assert!(at(&arena, picture, 1).fill_colors.is_empty());
    assert_eq!(sample(&arena, id, time(1)), Some(red()));
    assert_eq!(rgba(&arena, picture, 1), [255, 0, 0, 255].repeat(3));
    assert_eq!(at(&arena, picture, 2), at(&arena, picture, 5));
    assert_eq!(rgba(&arena, picture, 5), [0, 255, 0, 255].repeat(3));
    assert_eq!(rgba(&arena, picture, 6), [0; 12]);
    assert_ne!(at(&arena, picture, 7), at(&arena, picture, 8));
    assert_eq!(
        sample(&arena, id, time(8)),
        Some(Color {
            rgb: [0.5, 0., 0.5],
            alpha: 0.5,
            space: ColorSpace::Srgb
        })
    );
    assert_eq!(rgba(&arena, picture, 8), [128, 0, 128, 128].repeat(3));
    assert!(exact(&arena, id, time(8)).is_none());
    assert_eq!(at(&arena, picture, 10), at(&arena, picture, 23));
    assert_eq!(rgba(&arena, picture, 23), [0, 0, 255, 255].repeat(3));
    assert_eq!(swatches::color(&arena, id), Some(red()));
    assert_eq!(arena.get_by_id(fill).unwrap().revision(), stamp);
    assert_eq!(
        composite::render(&arena, picture, [0, 0, 3, 1], RenderOptions::default()),
        [255, 0, 0, 255].repeat(3)
    );
}

#[test]
fn swatch_animation_shares_elapsed_time_and_detaching_freezes_the_visible_frame() {
    let (mut arena, picture, [id, _, _], layer) = fixture();
    put(&arena, id, time(0), key(red(), Transition::Linear))
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    put(&arena, id, time(12), key(blue(), Transition::Hold))
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    let mut other = anim::timeline(&arena, picture).unwrap().clone();
    other.rate = Rate::new(12, 1);
    assert_eq!(
        anim::view_in(&arena, picture, &other, 3, None).fill_colors,
        at(&arena, picture, 6).fill_colors
    );
    let mut unlink = swatches::bind_at(&arena, layer, None, Some(time(6))).unwrap();
    unlink.apply(&mut arena).unwrap();
    assert!(at(&arena, picture, 12).fill_colors.is_empty());
    assert_eq!(rgba(&arena, picture, 12), [128, 0, 128, 255].repeat(3));
    unlink.revert(&mut arena).unwrap();
    assert_eq!(rgba(&arena, picture, 12), [0, 0, 255, 255].repeat(3));
}

#[test]
fn swatch_animation_retime_duplicate_and_undo_do_not_erase_other_properties() {
    let (mut arena, _, [id, _, _], _) = fixture();
    let mut extra = Animation::new();
    extra.channel_mut("test.foreign").insert(Key {
        time: time(0),
        value: 12.,
        interpolation: Interpolation::Constant,
    });
    SetExtension::set(id, extra.clone())
        .apply(&mut arena)
        .unwrap();
    let mut history = UndoStack::new();
    let k = key(blue(), Transition::Linear);
    let insert = put(&arena, id, time(12), k).unwrap();
    history.apply(&mut arena, insert).unwrap();
    assert!(put(&arena, id, time(12), k).is_none());
    let copy = retime(&arena, id, time(12), time(7), true).unwrap();
    history.apply(&mut arena, copy).unwrap();
    assert!(retime(&arena, id, time(12), time(7), false).is_none());
    assert_eq!(exact(&arena, id, time(7)), Some(k));
    let earlier = retime(&arena, id, time(12), time(2), false).unwrap();
    history.apply(&mut arena, earlier).unwrap();
    assert_eq!(times(&arena, id).collect::<Vec<_>>(), [time(2), time(7)]);
    history.undo(&mut arena).unwrap();
    assert_eq!(times(&arena, id).collect::<Vec<_>>(), [time(7), time(12)]);
    history.redo(&mut arena).unwrap();
    for frame in [2, 7] {
        remove(&arena, id, time(frame))
            .unwrap()
            .apply(&mut arena)
            .unwrap();
    }
    assert_eq!(tracks(&arena, id), Some(&extra));
    assert_eq!(sample(&arena, id, time(22)), Some(red()));
}

#[test]
fn swatch_animation_replacing_a_look_replaces_the_subset_as_one_edit() {
    let (mut arena, _, ids, _) = fixture();
    assert!(replace_look(&arena, &ids, "Dawn", time(0)).is_none());
    save_look(&arena, &ids[..2], "Dawn", time(0))
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    let saved = looks(&arena, &ids);
    assert!(save_look(&arena, &ids, "Dawn", time(0)).is_none());
    assert!(replace_look(&arena, &[], "Dawn", time(0)).is_none());
    let mut replace = replace_look(&arena, &ids[1..], "Dawn", time(3)).unwrap();
    replace.apply(&mut arena).unwrap();
    assert_eq!(
        looks(&arena, &ids)["Dawn"],
        [(ids[1], green()), (ids[2], red())]
    );
    replace.revert(&mut arena).unwrap();
    assert_eq!(looks(&arena, &ids), saved);
}

#[test]
fn swatch_animation_look_respects_identity_after_reorder_and_undo_is_one_step() {
    let (mut arena, _, [iris, hair, ribbon], _) = fixture();
    let name = "Moonlit / 夜";
    let initial = key(blue(), Transition::Hold);
    put(&arena, iris, time(0), initial)
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    put(&arena, hair, time(0), key(red(), Transition::Hold))
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    save_look(&arena, &[iris, hair, iris], name, time(0))
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    assert!(save_look(&arena, &[ribbon], name, time(0)).is_none());
    let palette = arena.relations().parent(iris, CHILD).unwrap();
    let order = arena.relations().next_order(palette, CHILD);
    Relate::new(Relation::new(palette, CHILD, iris).ordered(order))
        .apply(&mut arena)
        .unwrap();
    swatches::rename(&arena, iris, "Ribbon")
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    assert_eq!(list(&arena), [hair, ribbon, iris]);
    assert_eq!(
        looks(&arena, &list(&arena))[name],
        [(hair, red()), (iris, blue())]
    );
    let mut history = UndoStack::new();
    let restore = apply_look(&arena, name, time(4), Transition::Linear, true).unwrap();
    history.apply(&mut arena, restore).unwrap();
    let use_look = apply_look(&arena, name, time(8), Transition::Hold, false).unwrap();
    history.apply(&mut arena, use_look).unwrap();
    assert_eq!(exact(&arena, iris, time(8)), Some(initial));
    assert_eq!(sample(&arena, hair, time(8)), Some(red()));
    assert_eq!(sample(&arena, iris, time(6)).unwrap().rgb, [0.5, 0., 0.5]);
    assert_eq!(sample(&arena, hair, time(6)).unwrap().rgb, [0.5, 0.5, 0.]);
    assert_eq!(times(&arena, ribbon).len(), 0);
    assert!(history.undo(&mut arena).unwrap());
    assert_eq!(sample(&arena, iris, time(8)), Some(red()));
    assert_eq!(sample(&arena, hair, time(8)), Some(green()));
    assert!(history.redo(&mut arena).unwrap());
    let mut forget = forget_look(&arena, name).unwrap();
    forget.apply(&mut arena).unwrap();
    assert!(looks(&arena, &list(&arena)).is_empty());
    assert_eq!(exact(&arena, iris, time(8)), Some(initial));
    forget.revert(&mut arena).unwrap();
    assert_eq!(looks(&arena, &list(&arena))[name].len(), 2);
}

#[test]
fn swatch_animation_preview_export_and_reopen_agree_on_duplicated_masked_fills() {
    let (mut arena, picture, [iris, _, ribbon], layer) = fixture();
    let (mut duplicate, copy) = doc::duplicate(&arena, picture, layer).unwrap();
    duplicate.apply(&mut arena).unwrap();
    let (mut make, other) = swatches::new_fill(&arena, picture, None, ribbon).unwrap();
    make.apply(&mut arena).unwrap();
    for (x, id) in [(0, layer), (1, copy), (2, other)] {
        doc::new_mask(&arena, id, |i, _| if i == x { 1. } else { 0. })
            .unwrap()
            .0
            .apply(&mut arena)
            .unwrap();
    }
    assert_eq!(swatches::link(arena.get_by_id(copy).unwrap()), Some(iris));
    put(&arena, iris, time(0), key(red(), Transition::Linear))
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    put(&arena, iris, time(8), key(blue(), Transition::Hold))
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    save_look(&arena, &[iris], "Dusk", time(4))
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    let mut file = SueFile::new();
    file.set_arena(&arena);
    let opened = SueFile::from_bytes(&file.to_bytes())
        .unwrap()
        .arena(&sue_model::registry())
        .unwrap();
    assert_eq!(looks(&opened, &list(&opened)), looks(&arena, &list(&arena)));
    let mut render = FrameView::export_renderer(&opened, picture, RenderOptions::default());
    let mut canvas = Compositor::new(picture);
    for frame in [0, 8, 4, 8, 15, 0] {
        let view = at(&opened, picture, frame);
        let expected = rgba(&arena, picture, frame);
        assert_eq!(view.fill_colors.len(), 2);
        assert_eq!(&expected[8..], &[255, 0, 0, 255]);
        assert_eq!(&expected[..4], &expected[4..8]);
        if frame == 4 {
            assert_eq!(&expected[..4], &[128, 0, 128, 255]);
        }
        assert_eq!(render(&view).unwrap().bytes().unwrap(), expected);
        assert_eq!(
            composite::preview_frame(&opened, picture, [3, 1], &view, None)
                .unwrap()
                .0,
            expected
        );
        canvas.set_view(Some(view));
        canvas.sync(&opened);
        assert_eq!(canvas.display().0, expected);
    }
}

#[test]
fn swatch_animation_rejects_invalid_edits_without_touching_saved_colors() {
    let (arena, _, [id, _, _], layer) = fixture();
    let k = key(blue(), Transition::Hold);
    assert!(put(&arena, layer, Time::ZERO, k).is_none());
    assert!(put(&arena, id, time(-1), k).is_none());
    assert!(
        put(
            &arena,
            id,
            time(0),
            key(
                Color {
                    alpha: f32::NAN,
                    ..blue()
                },
                Transition::Linear
            )
        )
        .is_none()
    );
    assert!(save_look(&arena, &[id], "   ", time(0)).is_none());
    assert!(save_look(&arena, &[id, layer], "Missing", time(0)).is_none());
    assert!(apply_look(&arena, "Missing", time(1), Transition::Hold, false).is_none());
    assert_eq!(tracks(&arena, id), None);
}
