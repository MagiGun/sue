use std::sync::Arc;

use sue_core::{Arena, Color, EntityId, PixelFormat, RasterTile2D, UndoStack};
use sue_model::picture;

use crate::composite::{
    Compositor, LiveStroke, RenderOptions,
    gather::gather,
    gpu_tests::{agrees, picture, set},
    painted_in, render,
    rows::{pixel_plain, to_byte},
};
use crate::doc;

fn add(
    arena: &mut Arena,
    history: &mut UndoStack<Arena>,
    page: EntityId,
    pixels: &[[u8; 4]],
) -> EntityId {
    let raster =
        RasterTile2D::from_bytes(pixels.len() as u32, 1, PixelFormat::Rgba8, pixels.concat())
            .unwrap();
    let (spawn, id) = doc::add_layer_pixels(arena, page, None, "Ink".into(), raster).unwrap();
    history
        .apply(arena, doc::Edit::new("Add").then(spawn))
        .unwrap();
    id
}

fn light(
    arena: &mut Arena,
    history: &mut UndoStack<Arena>,
    page: EntityId,
    pixels: &[[u8; 4]],
) -> EntityId {
    let base = doc::layers(arena, page)
        .into_iter()
        .rev()
        .find(|row| !row.style.clip)
        .unwrap()
        .id;
    let id = add(arena, history, page, pixels);
    set(
        arena,
        history,
        id,
        "shade.source",
        sue_core::Value::Entity(base),
    );
    set(arena, history, id, picture::BLEND, "multiply");
    set(arena, history, id, picture::CLIP, true);
    set(arena, history, id, "shade.version", 1_i64);
    id
}

fn check(arena: &Arena, page: EntityId, expected: &[[u8; 4]]) {
    let rect = [0, 0, expected.len() as u32, 1];
    let options = RenderOptions::default();
    let result = render(arena, page, rect, options);
    let layers = gather(arena, page, options);
    assert_eq!(result.len(), expected.len() * 4);
    for (pixel, want) in result.as_chunks::<4>().0.iter().zip(expected) {
        assert_eq!(pixel[3], want[3], "coverage at {pixel:?}");
        assert!(
            pixel.iter().zip(want).all(|(a, b)| a.abs_diff(*b) <= 1),
            "{pixel:?} instead of {want:?}"
        );
    }
    if layers.iter().all(|layer| layer.plain()) {
        let rows: Vec<_> = layers.iter().map(|layer| layer.row(0)).collect();
        for (x, pixel) in result.as_chunks::<4>().0.iter().enumerate() {
            assert_eq!(
                pixel_plain(&layers, &rows, x as u32, 0).map(to_byte),
                *pixel
            );
        }
    }
    agrees(arena, page, rect);
}

#[test]
fn generated_multiply_keeps_source_alpha_and_leaves_the_backdrop_alone() {
    for background in [false, true] {
        let paper = background.then(|| Color::srgb8(20, 40, 200));
        let (mut a, p, mut h) = picture(3, 1, paper);
        add(
            &mut a,
            &mut h,
            p,
            &[[200, 100, 50, 128], [0; 4], [160, 120, 60, 255]],
        );
        let shadow = light(
            &mut a,
            &mut h,
            p,
            &[[0, 255, 0, 255], [0, 0, 0, 255], [0, 0, 0, 128]],
        );
        set(&mut a, &mut h, shadow, picture::OPACITY, 0.5);
        let expected = if background {
            [[60, 70, 112, 255], [20, 40, 200, 255], [120, 90, 45, 255]]
        } else {
            [[100, 100, 25, 128], [0; 4], [120, 90, 45, 255]]
        };
        check(&a, p, &expected);
        let hit = |x| {
            painted_in(&a, p, [x, 0, x + 1, 1], RenderOptions::default(), None).contains(&shadow)
        };
        assert!(hit(0));
        assert!(!hit(1));
    }
}

#[test]
fn the_base_keeps_its_blend_and_an_ordinary_clip_above_uses_the_original_alpha() {
    let (mut a, p, mut h) = picture(1, 1, Some(Color::srgb8(120, 80, 30)));
    let base = add(&mut a, &mut h, p, &[[200, 100, 50, 128]]);
    set(&mut a, &mut h, base, picture::BLEND, "screen");
    light(&mut a, &mut h, p, &[[0, 0, 0, 255]]);
    // Screen with the black, fully shadowed subject leaves paper unchanged.
    check(&a, p, &[[120, 80, 30, 255]]);
    let marks = add(&mut a, &mut h, p, &[[255; 4]]);
    set(&mut a, &mut h, marks, picture::CLIP, true);
    check(&a, p, &[[188, 168, 143, 255]]);
}

#[test]
fn moving_a_mask_reveals_lit_ink_with_independent_shadow_mask_and_opacity() {
    let (mut a, p, mut h) = picture(3, 1, None);
    let base = add(&mut a, &mut h, p, &[[200, 100, 60, 255]; 3]);
    let (edit, mask) = doc::new_mask(&a, base, |x, _| if x == 0 { 0.5 } else { 1. }).unwrap();
    h.apply(&mut a, edit).unwrap();
    set(&mut a, &mut h, mask, picture::X, 1_i64);
    let shadow = light(&mut a, &mut h, p, &[[0, 0, 0, 255]; 3]);
    set(&mut a, &mut h, shadow, picture::OPACITY, 0.5);
    let (edit, _) = doc::new_mask(&a, shadow, |x, _| match x {
        0 => 1.,
        1 => 0.5,
        _ => 0.,
    })
    .unwrap();
    h.apply(&mut a, edit).unwrap();
    check(&a, p, &[[0; 4], [150, 75, 45, 128], [200, 100, 60, 255]]);
    set(&mut a, &mut h, base, doc::MASK_ON, false);
    check(
        &a,
        p,
        &[[100, 50, 30, 255], [150, 75, 45, 255], [200, 100, 60, 255]],
    );
}

#[test]
fn a_light_on_an_isolated_folder_shades_each_flat_and_honors_the_group_mask() {
    let (mut a, p, mut h) = picture(3, 1, None);
    let left = add(&mut a, &mut h, p, &[[180, 100, 60, 255], [0; 4], [0; 4]]);
    let right = add(&mut a, &mut h, p, &[[0; 4], [80, 160, 200, 128], [0; 4]]);
    let (wrap, folder) = doc::new_folder(&a, p, Some(right), true);
    h.apply(&mut a, wrap).unwrap();
    let into = doc::set_folder(&a, left, Some(folder)).unwrap();
    h.apply(&mut a, into).unwrap();
    set(&mut a, &mut h, folder, picture::BLEND, "normal");
    set(&mut a, &mut h, folder, picture::OPACITY, 0.5);
    let (mask, _) = doc::new_mask(&a, folder, |x, _| if x == 0 { 0.5 } else { 1. }).unwrap();
    h.apply(&mut a, mask).unwrap();
    let old = light(&mut a, &mut h, p, &[[0, 0, 0, 255]; 3]);
    set(&mut a, &mut h, old, picture::VISIBLE, false);
    let shadow = light(&mut a, &mut h, p, &[[0, 0, 0, 255]; 3]);
    set(&mut a, &mut h, shadow, picture::OPACITY, 0.5);
    check(&a, p, &[[90, 50, 30, 64], [40, 80, 100, 64], [0; 4]]);
    set(&mut a, &mut h, folder, picture::VISIBLE, false);
    check(&a, p, &[[0; 4]; 3]);
}

#[test]
fn through_folders_do_not_apply_shared_opacity_and_coverage_twice() {
    let (mut a, p, mut h) = picture(1, 1, None);
    let base = add(&mut a, &mut h, p, &[[180, 100, 60, 255]]);
    let shadow = light(&mut a, &mut h, p, &[[0, 0, 0, 255]]);
    let (edit, folder) = doc::new_folder(&a, p, Some(shadow), true);
    h.apply(&mut a, edit).unwrap();
    let into = doc::set_folder(&a, base, Some(folder)).unwrap();
    h.apply(&mut a, into).unwrap();
    set(&mut a, &mut h, folder, picture::OPACITY, 0.5);
    let (mask, _) = doc::new_mask(&a, folder, |_, _| 0.5).unwrap();
    h.apply(&mut a, mask).unwrap();
    check(&a, p, &[[0, 0, 0, 64]]);
}

#[test]
fn ordinary_clips_and_other_modes_keep_their_previous_compositing() {
    let (mut a, p, mut h) = picture(1, 1, None);
    let base = add(&mut a, &mut h, p, &[[200, 100, 50, 128]]);
    let shadow = add(&mut a, &mut h, p, &[[0, 0, 0, 255]]);
    set(&mut a, &mut h, shadow, picture::BLEND, "multiply");
    set(&mut a, &mut h, shadow, picture::CLIP, true);
    let ordinary = [[67, 33, 17, 192]];
    check(&a, p, &ordinary);
    set(&mut a, &mut h, shadow, "shade.version", 1.0);
    check(&a, p, &ordinary);
    set(&mut a, &mut h, shadow, "shade.version", 1_i64);
    check(&a, p, &ordinary);
    // A moved light is just a clipped raster until it sits on its own source.
    set(
        &mut a,
        &mut h,
        shadow,
        "shade.source",
        sue_core::Value::Entity(p),
    );
    check(&a, p, &ordinary);
    set(
        &mut a,
        &mut h,
        shadow,
        "shade.source",
        sue_core::Value::Entity(base),
    );
    check(&a, p, &[[0, 0, 0, 128]]);
    set(&mut a, &mut h, shadow, picture::CLIP, false);
    check(&a, p, &[[0, 0, 0, 255]]);
    set(&mut a, &mut h, shadow, picture::CLIP, true);
    set(&mut a, &mut h, shadow, picture::BLEND, "normal");
    check(&a, p, &ordinary);
}

#[derive(Debug)]
struct Erase(EntityId);

impl LiveStroke for Erase {
    fn layer(&self) -> EntityId {
        self.0
    }
    fn bounds(&self) -> Option<[i64; 4]> {
        Some([0, 0, 1, 1])
    }
    fn over(&self, _: i64, _: i64, _: [f32; 4]) -> [f32; 4] {
        [0.; 4]
    }
}

#[test]
fn painting_either_member_updates_the_live_composite_and_cancel_restores_it() {
    let (mut a, p, mut h) = picture(1, 1, Some(Color::srgb8(20, 40, 200)));
    let base = add(&mut a, &mut h, p, &[[200, 100, 50, 128]]);
    let shadow = light(&mut a, &mut h, p, &[[0, 255, 0, 255]]);
    set(&mut a, &mut h, shadow, picture::OPACITY, 0.5);
    let mut screen = Compositor::new(p);
    screen.sync(&a);
    let before = screen.pixel(0, 0).unwrap();
    assert_eq!(before, [60, 70, 112, 255]);
    for (id, expected) in [(shadow, [110, 70, 125, 255]), (base, [20, 40, 200, 255])] {
        screen.set_live(&a, Some(Arc::new(Erase(id))));
        assert_eq!(screen.pixel(0, 0), Some(expected));
        screen.set_live(&a, None);
        assert_eq!(screen.pixel(0, 0), Some(before));
    }
}

#[test]
fn a_correction_clipped_to_a_drawing_leaves_what_is_under_it_alone() {
    let (mut arena, page, mut history) = picture(3, 1, None);
    let under = [[0, 200, 0, 255]; 3];
    add(&mut arena, &mut history, page, &under);
    let ink = [[100, 40, 20, 255], [100, 40, 20, 128], [0; 4]];
    let base = add(&mut arena, &mut history, page, &ink);
    let (edit, id) = doc::new_correction(&arena, page, Some(base), "Reverse", "invert");
    history.apply(&mut arena, edit).unwrap();
    // Unclipped, it changes everything below.
    let shown = |arena: &Arena| render(arena, page, [0, 0, 3, 1], RenderOptions::default());
    assert_eq!(shown(&arena)[8..], [255, 55, 255, 255]);
    set(&mut arena, &mut history, id, picture::CLIP, true);
    let half = |over: u8, below: u8| {
        ((f32::from(over) * 128.0 + f32::from(below) * 127.0) / 255.0).round() as u8
    };
    let edge = [half(155, 0), half(215, 200), half(235, 0), 255];
    check(&arena, page, &[[155, 215, 235, 255], edge, under[2]]);
    assert!(!crate::composite::has_clipped_layer(&arena, page, base));
    // An ordinary layer clipped after it still clips to the drawing.
    let top = add(&mut arena, &mut history, page, &[[9, 9, 9, 255]; 3]);
    set(&mut arena, &mut history, top, picture::CLIP, true);
    let [r, g, b, a] = edge;
    let edge = [half(9, r), half(9, g), half(9, b), a];
    check(&arena, page, &[[9, 9, 9, 255], edge, under[2]]);
    assert!(crate::composite::has_clipped_layer(&arena, page, base));
    // Hiding the drawing hides its correction with it.
    set(&mut arena, &mut history, base, picture::VISIBLE, false);
    assert_eq!(shown(&arena), under.concat());
}
