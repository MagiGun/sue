//! Compare the temporary stack with the ordinary rendered frame after
//! the actual edit, including folder wrapping and existing fill updates.

use super::*;
use crate::anim::color_pins::{
    Fill, Mark, Review,
    track::{Hit, Problem},
};
use crate::anim::motion;
use crate::composite::{preview_frame, signature};
use sue_core::{Color, ReversibleTransaction, Time};

const SIZE: [u32; 2] = [40, 28];
const HAIR: [u8; 4] = [70, 46, 105, 255];
const SKIN: [u8; 4] = [246, 201, 182, 255];
const BANGS: [u8; 4] = [119, 94, 165, 255];

fn scene([width, height]: [u32; 2]) -> (Arena, EntityId, EntityId, EntityId) {
    let mut arena = Arena::new();
    let (mut create, page) = doc::create(&doc::NewPicture {
        width,
        height,
        paper: None,
        ..Default::default()
    })
    .unwrap();
    create.apply(&mut arena).unwrap();
    anim::new_timeline(&arena, page, 12, 6)
        .apply(&mut arena)
        .unwrap();
    let folder = anim::track_folder(&anim::timeline(&arena, page).unwrap().tracks[0]).unwrap();
    let ink = cel(&mut arena, page, folder, 0);
    (arena, page, folder, ink)
}

fn cel(arena: &mut Arena, page: EntityId, folder: EntityId, frame: u32) -> EntityId {
    let (mut edit, ink) = anim::new_cel(arena, page, folder, frame).unwrap();
    edit.apply(arena).unwrap();
    ink
}

fn above(arena: &mut Arena, page: EntityId) -> EntityId {
    let (mut edit, folder, _) = anim::add_folder(arena, page, None);
    edit.apply(arena).unwrap();
    folder
}

fn draw(arena: &mut Arena, ink: EntityId, [x0, y0, x1, y1]: [u32; 4], fill: Option<[u8; 4]>) {
    doc::rewrite(arena, ink, "Draw", |pixels, w, _| {
        for y in y0..=y1 {
            for x in x0..=x1 {
                if fill.is_some() || x == x0 || x == x1 || y == y0 || y == y1 {
                    let start = ((y * w + x) * 4) as usize;
                    pixels[start..start + 4].copy_from_slice(&fill.unwrap_or([0, 0, 0, 255]));
                }
            }
        }
    })
    .unwrap()
    .unwrap()
    .apply(arena)
    .unwrap();
}

fn frame(arena: &Arena, page: EntityId, at: u32, max: [u32; 2]) -> (Vec<u8>, [u32; 2]) {
    let view = anim::frame_view(arena, page, at, None, Some(false)).unwrap();
    preview_frame(arena, page, max, &view, None).unwrap()
}

fn inspect(
    arena: &mut Arena,
    page: EntityId,
    folder: EntityId,
    ink: EntityId,
    color: [u8; 4],
) -> Vec<u8> {
    let mut pins = Pins::default();
    pins.add(Mark { ink, at: [20., 8.] }, color, None, false)
        .unwrap();
    let mut review = Review::new(arena, page, folder, 2..=3, false, pins).unwrap();
    assert!(review.step(arena).unwrap());
    let drawing = &review.drawings()[0];
    assert!(drawing.repeated);
    assert_eq!(drawing.frame, 2);
    let before = (
        arena.revision(),
        signature(arena, page),
        frame(arena, page, 2, SIZE),
    );
    let proof = preview_auto_paint(arena, page, drawing, review.pins(), SIZE).unwrap();
    let small = preview_auto_paint(arena, page, drawing, review.pins(), [17, 13]).unwrap();
    assert_eq!(
        before,
        (
            arena.revision(),
            signature(arena, page),
            frame(arena, page, 2, SIZE)
        )
    );
    assert_eq!(color_pins::result_for(arena, ink, 1), None);
    assert_ne!(before.2, proof);
    review.edit(arena, false).unwrap().apply(arena).unwrap();
    assert_eq!(proof, frame(arena, page, 2, SIZE));
    assert_eq!(small, frame(arena, page, 2, [17, 13]));
    proof.0
}

fn pixel(pixels: &[u8], x: usize, y: usize) -> &[u8] {
    let start = (y * SIZE[0] as usize + x) * 4;
    &pixels[start..start + 4]
}

#[test]
fn held_back_hair_behind_the_exposed_neck_and_front_bangs_over_the_face() {
    let (mut arena, page, rear, back) = scene(SIZE);
    draw(&mut arena, back, [3, 2, 36, 25], None);
    let middle = above(&mut arena, page);
    let previous = cel(&mut arena, page, middle, 0);
    draw(&mut arena, previous, [0, 0, 39, 27], Some([0, 0, 255, 255]));
    let face = cel(&mut arena, page, middle, 1);
    draw(&mut arena, face, [12, 5, 27, 16], Some(SKIN));
    draw(&mut arena, face, [16, 17, 23, 24], Some(SKIN));
    let front = above(&mut arena, page);
    let fringe = cel(&mut arena, page, front, 0);
    draw(&mut arena, fringe, [10, 4, 29, 11], None);

    let rear_proof = inspect(&mut arena, page, rear, back, HAIR);
    assert_eq!(pixel(&rear_proof, 0, 0), [255; 4]);
    assert_eq!(pixel(&rear_proof, 3, 22), [0, 0, 0, 255]);
    assert_eq!(pixel(&rear_proof, 9, 22), HAIR);
    assert_eq!(pixel(&rear_proof, 20, 22), SKIN);
    assert_eq!(pixel(&rear_proof, 20, 8), SKIN);
    let front_proof = inspect(&mut arena, page, front, fringe, BANGS);
    assert_eq!(pixel(&front_proof, 20, 8), BANGS);
    assert_eq!(pixel(&front_proof, 20, 22), SKIN);
    assert_eq!(pixel(&front_proof, 9, 22), HAIR);
}

fn hit(id: u32, spans: Vec<[u32; 3]>) -> Hit {
    Hit {
        id,
        x: 8.,
        y: 9.,
        score: 1.,
        spans,
        problem: None,
        open_outline_id: None,
    }
}

fn planned(ink: EntityId, hits: Vec<Hit>) -> (Drawing, Pins) {
    let mut pins = Pins::default();
    for h in &hits {
        pins.add(
            Mark {
                ink,
                at: [h.x, h.y],
            },
            HAIR,
            None,
            false,
        )
        .unwrap();
    }
    (
        Drawing {
            frame: 2,
            ink,
            name: String::new(),
            hits,
            repeated: true,
        },
        pins,
    )
}

fn fill(ink: EntityId, id: u32, color: [u8; 4], spans: Vec<[u32; 3]>) -> Fill {
    Fill {
        ink,
        id,
        color,
        spans,
        swatch: None,
    }
}

#[test]
fn masked_moving_folder_keeps_old_fill_order_and_ignores_unresolved_or_excluded_marks() {
    let (mut arena, page, folder, ink) = scene(SIZE);
    doc::set(ink, picture::X, 3_i64).apply(&mut arena).unwrap();
    doc::set(ink, picture::Y, -2_i64).apply(&mut arena).unwrap();
    let old = [
        fill(ink, 1, SKIN, vec![[6, 2, 7]]),
        fill(ink, 2, BANGS, vec![[9, 8, 14]]),
    ];
    color_pins::apply(&arena, page, &old)
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    let group = doc::folder_of(&arena, ink).unwrap();
    let layer = color_pins::result_for(&arena, ink, 1).unwrap();
    doc::set(layer, picture::OPACITY, 0.45_f64)
        .apply(&mut arena)
        .unwrap();
    doc::set(folder, picture::BLEND, "normal")
        .apply(&mut arena)
        .unwrap();
    doc::set(ink, picture::OPACITY, 0.25_f64)
        .apply(&mut arena)
        .unwrap();
    doc::new_mask(&arena, ink, |_, _| 0.)
        .unwrap()
        .0
        .apply(&mut arena)
        .unwrap();
    doc::new_mask(&arena, group, |x, _| if x < 19 { 0.7 } else { 0. })
        .unwrap()
        .0
        .apply(&mut arena)
        .unwrap();
    doc::new_mask(&arena, folder, |_, y| if y == 8 { 0.4 } else { 1. })
        .unwrap()
        .0
        .apply(&mut arena)
        .unwrap();
    let time = Time::from_frames(2, anim::timeline(&arena, page).unwrap().rate);
    motion::key(
        &arena,
        group,
        time,
        &[(motion::POSITION_X, 1.75), (motion::OPACITY, 0.8)],
        motion::Ease::Linear,
    )
    .apply(&mut arena)
    .unwrap();

    let (mut drawing, mut pins) = planned(
        ink,
        vec![
            hit(1, vec![[9, 1, 18], [10, 3, 13]]),
            hit(2, vec![[13, 8, 18]]),
            hit(3, vec![[12, 4, 9]]),
            hit(4, vec![[9, 6, 23], [11, 8, 19]]),
        ],
    );
    pins.pins[1].exclude = true;
    drawing.hits[2].problem = Some(Problem::Conflict);
    let color = Color {
        alpha: 0.653,
        ..Color::srgb8(7, 185, 247)
    };
    let (mut add, ids) = doc::swatches::add(&arena, &[("Sky".into(), color)]).unwrap();
    add.apply(&mut arena).unwrap();
    pins.pins[3].swatch = Some(ids[0]);
    let proof = preview_auto_paint(&arena, page, &drawing, &pins, SIZE).unwrap();
    assert_ne!(proof, frame(&arena, page, 2, SIZE));
    assert_eq!(pixel(&proof.0, 7, 4), [255; 4]);
    assert_ne!(pixel(&proof.0, 7, 7), [255; 4]);
    assert_eq!(pixel(&proof.0, 21, 7), [255; 4]);
    let update = fill(ink, 1, HAIR, drawing.hits[0].spans.clone());
    let mut extra = fill(ink, 4, HAIR, drawing.hits[3].spans.clone());
    extra.swatch = Some(ids[0]);
    color_pins::apply(&arena, page, &[update, extra])
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    assert_eq!(proof, frame(&arena, page, 2, SIZE));
    assert_eq!(color_pins::result_for(&arena, ink, 1), Some(layer));
}

#[test]
fn invalid_spans_wrong_exposure_and_retouched_masks_fail_without_needing_an_unlocked_ink() {
    let (mut arena, page, folder, ink) = scene([1100, 12]);
    cel(&mut arena, page, folder, 4);
    let (mut drawing, pins) = planned(ink, vec![hit(1, vec![[8, 4, 9]])]);
    let check = |arena: &Arena, drawing: &Drawing| {
        preview_auto_paint(arena, page, drawing, &pins, [u32::MAX; 2])
    };
    assert!(preview_auto_paint(&arena, page, &drawing, &pins, [0, 10]).is_none());
    let mut lock = doc::set(ink, picture::LOCKED, true);
    lock.apply(&mut arena).unwrap();
    assert_eq!(check(&arena, &drawing).unwrap().1, [1024, 11]);
    lock.revert(&mut arena).unwrap();
    let mut invalid = doc::set(ink, picture::X, i64::MIN);
    invalid.apply(&mut arena).unwrap();
    assert!(check(&arena, &drawing).is_none());
    invalid.revert(&mut arena).unwrap();
    drawing.frame = 5;
    assert!(check(&arena, &drawing).is_none());
    drawing.frame = 2;
    let raster = doc::raster(&arena, ink).unwrap();
    let mut remaining = 16;
    let (tile, at) = crop(&[[1, 1, 5], [4, 3, 5]], raster, [2, -1], &mut remaining).unwrap();
    assert_eq!(
        (tile.width(), tile.height(), at, remaining),
        (4, 4, [3, 0], 0)
    );
    assert!(crop(&[[1, 1, 2]], raster, [0, 0], &mut remaining).is_none());
    for spans in [
        vec![[12, 0, 1]],
        vec![[0, 1, 1101]],
        vec![[0, 4, 3]],
        vec![[5, 1, 4], [5, 3, 6]],
    ] {
        drawing.hits[0].spans = spans;
        assert!(check(&arena, &drawing).is_none());
    }
    drawing.hits[0].spans = vec![[8, 4, 9]];
    drawing.hits.push(hit(1, vec![[4, 1, 3]]));
    assert!(check(&arena, &drawing).is_none());
    drawing.hits.pop();
    color_pins::apply(&arena, page, &[fill(ink, 1, SKIN, vec![[1, 1, 4]])])
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    assert!(check(&arena, &drawing).is_some());
    let layer = color_pins::result_for(&arena, ink, 1).unwrap();
    let mask = doc::mask_of(&arena, layer).unwrap();
    doc::rewrite(&arena, mask, "Hand edit", |p, _, _| p[3] = 64)
        .unwrap()
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    assert!(check(&arena, &drawing).is_none());
}

#[test]
fn held_ink_previews_its_linked_color_at_each_frame_before_and_after_paint() {
    use doc::swatches::{
        self,
        animation::{self, ColorKey, Transition},
    };
    let (mut arena, page, _, ink) = scene(SIZE);
    let (mut add, ids) =
        swatches::add(&arena, &[("Ribbon".into(), Color::srgb8(10, 60, 215))]).unwrap();
    add.apply(&mut arena).unwrap();
    let rate = anim::timeline(&arena, page).unwrap().rate;
    for (f, color) in [
        (0, Color::srgb8(20, 200, 180)),
        (4, Color::srgb8(240, 40, 60)),
    ] {
        animation::put(
            &arena,
            ids[0],
            Time::from_frames(f, rate),
            ColorKey {
                color,
                transition: Transition::Linear,
            },
        )
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    }
    let spans = vec![[8, 8, 26], [9, 8, 26]];
    let (drawing, mut pins) = planned(ink, vec![hit(1, spans.clone())]);
    pins.pins[0].swatch = Some(ids[0]);
    let keys = [0, 2, 4];
    let proof = |arena: &Arena| {
        keys.map(|at| preview_auto_paint_at(arena, page, &drawing, &pins, at, SIZE).unwrap())
    };
    let proposed = proof(&arena);
    assert_ne!(proposed[0], proposed[1]);
    assert_ne!(proposed[1], proposed[2]);
    let mut flat = fill(ink, 1, HAIR, spans);
    flat.swatch = Some(ids[0]);
    color_pins::apply(&arena, page, &[flat])
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    assert_eq!(proposed, keys.map(|at| frame(&arena, page, at, SIZE)));
    assert_eq!(proposed, proof(&arena));
}
