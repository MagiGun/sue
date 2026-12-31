use super::*;
use crate::composite::{RenderOptions, render};
use crate::doc::{self, NewPicture};
use crate::ramp::{BASE_AT, Start};
use sue_core::{ReversibleTransaction, UndoStack};

const SKIN: [u8; 3] = [245, 203, 167];
const HAIR: [u8; 3] = [120, 70, 50];

/// Grays of 60 % on the left half and 20 % on the right half of a layer,
/// over a layer of plain green.
fn grays() -> (Arena, EntityId, EntityId) {
    let mut arena = Arena::new();
    let (mut edit, page) = doc::create(&NewPicture {
        width: 16,
        height: 8,
        paper: None,
        ..NewPicture::default()
    })
    .unwrap();
    edit.apply(&mut arena).unwrap();
    let under = picture::layers(&arena, page)[0];
    fill(&mut arena, under, |_| [0, 200, 0, 255]);
    let (mut add, layer) =
        doc::add_raster_layer(&arena, page, Some(under), "Grays".to_owned(), None).unwrap();
    add.apply(&mut arena).unwrap();
    fill(&mut arena, layer, |x| match x {
        0..6 => [153, 153, 153, 255],
        8..14 => [51, 51, 51, 255],
        _ => [0; 4],
    });
    (arena, page, layer)
}

fn fill(arena: &mut Arena, layer: EntityId, color: impl Fn(usize) -> [u8; 4]) {
    let pixels = doc::raster_mut(arena, layer).unwrap().bytes_mut().unwrap();
    for (at, pixel) in pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        *pixel = color(at % 16);
    }
}

fn shown(arena: &Arena, page: EntityId, x: usize) -> [u8; 3] {
    let view = render(arena, page, [0, 0, 16, 8], RenderOptions::default());
    let [r, g, b, _] = view.as_chunks::<4>().0[3 * 16 + x];
    [r, g, b]
}

fn near(a: [u8; 3], b: [u8; 3]) -> bool {
    a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= 1)
}

fn ramp(base: [u8; 3]) -> ShadingRamp {
    ShadingRamp::new(base, Start::Skin.look())
}

fn half(right: bool) -> Selection {
    let mask = (0..128).map(|at| if (at % 16 >= 8) == right { 255 } else { 0 });
    Selection::from_mask(16, 8, mask.collect::<Vec<u8>>()).unwrap()
}

#[test]
fn grays_take_the_ramp_and_nothing_else_does() {
    let (mut arena, page, layer) = grays();
    let mut history = UndoStack::new();
    let pixels = doc::raster(&arena, layer).unwrap().clone();
    let (edit, id) = color_grays(&arena, page, layer, &ramp(SKIN), None).unwrap();
    history.apply(&mut arena, edit).unwrap();
    assert!(near(shown(&arena, page, 2), ramp(SKIN).at(BASE_AT)));
    assert!(near(shown(&arena, page, 10), ramp(SKIN).at(0.2)));
    assert_eq!(shown(&arena, page, 7), [0, 200, 0]);
    assert_eq!(doc::raster(&arena, layer), Some(&pixels));
    assert_eq!(coloring(arena.get_by_id(id).unwrap()), Some(ramp(SKIN)));
    // Again, from the drawing or the coloring: the same layer.
    for (from, base) in [(layer, HAIR), (id, SKIN), (id, HAIR)] {
        let (edit, again) = color_grays(&arena, page, from, &ramp(base), None).unwrap();
        assert_eq!(again, id);
        history.apply(&mut arena, edit).unwrap();
        assert!(near(shown(&arena, page, 2), base));
    }
    assert_eq!(picture::layers(&arena, page).len(), 3);
    for _ in 0..4 {
        assert!(history.undo(&mut arena).unwrap());
    }
    assert_eq!(shown(&arena, page, 2), [153; 3]);
    assert_eq!(picture::layers(&arena, page).len(), 2);
}

#[test]
fn each_selection_gets_its_own_ramp_and_keeps_it() {
    let (mut arena, page, layer) = grays();
    let mut made = Vec::new();
    for (right, base) in [(false, SKIN), (true, HAIR), (false, HAIR), (false, SKIN)] {
        let area = half(right);
        let (mut edit, id) = color_grays(&arena, page, layer, &ramp(base), Some(&area)).unwrap();
        edit.apply(&mut arena).unwrap();
        made.push(id);
    }
    assert!(made[0] != made[1] && made[2] == made[0] && made[3] == made[0]);
    assert!(near(shown(&arena, page, 2), SKIN));
    assert!(near(shown(&arena, page, 10), ramp(HAIR).at(0.2)));
    // From the coloring itself without a selection, its place stays.
    let (mut edit, id) = color_grays(&arena, page, made[1], &ramp(SKIN), None).unwrap();
    edit.apply(&mut arena).unwrap();
    assert_eq!(id, made[1]);
    assert!(near(shown(&arena, page, 10), ramp(SKIN).at(0.2)));
}

#[test]
fn a_gradient_the_artist_changed_is_left_alone() {
    let (mut arena, page, layer) = grays();
    let (mut edit, id) = color_grays(&arena, page, layer, &ramp(SKIN), None).unwrap();
    edit.apply(&mut arena).unwrap();
    let mine = Filter::GradientMap {
        from: [0; 3],
        to: [255, 0, 0],
    }
    .to_text()
    .unwrap();
    doc::set(id, CORRECTION_FILTER, mine.as_str())
        .apply(&mut arena)
        .unwrap();
    let (_, other) = color_grays(&arena, page, layer, &ramp(HAIR), None).unwrap();
    assert_ne!(other, id);
}

#[test]
fn a_cel_becomes_a_folder_cel_and_says_when_it_cannot() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let (mut arena, page, _) = grays();
    anim::new_timeline(&arena, page, 12, 6)
        .apply(&mut arena)
        .unwrap();
    let folder = anim::track_folder(&anim::timeline(&arena, page).unwrap().tracks[0]).unwrap();
    let (mut add, cel) = anim::cels::new_cel(&arena, page, folder, 0).unwrap();
    add.apply(&mut arena).unwrap();
    fill(&mut arena, cel, |_| [153, 153, 153, 255]);
    let (mut edit, id) = color_grays(&arena, page, cel, &ramp(SKIN), None).unwrap();
    edit.apply(&mut arena).unwrap();
    let group = doc::folder_of(&arena, cel).unwrap();
    assert_eq!(doc::folder_of(&arena, id), Some(group));
    assert_eq!(anim::cels(&arena, page, folder), [group]);
    assert!(near(shown(&arena, page, 2), SKIN));
}

#[test]
fn layers_that_cannot_take_colors_say_why_in_plain_words() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let (mut arena, page, layer) = grays();
    let refused = |arena: &Arena, layer| {
        color_grays(arena, page, layer, &ramp(SKIN), None)
            .err()
            .unwrap()
    };
    let (mut paper, id) = doc::add_paper(&arena, page, sue_core::Color::srgb8(255, 255, 255));
    paper.apply(&mut arena).unwrap();
    assert!(refused(&arena, id).starts_with("Select a layer"));
    let (mut other, id) = doc::new_correction(&arena, page, Some(layer), "Invert", "invert");
    other.apply(&mut arena).unwrap();
    assert!(refused(&arena, id).starts_with("Select a layer"));
    let (mut wrap, folder) = doc::new_folder(&arena, page, Some(layer), true);
    wrap.apply(&mut arena).unwrap();
    doc::set(folder, picture::LOCKED, true)
        .apply(&mut arena)
        .unwrap();
    assert!(refused(&arena, layer).contains("locked"));
    doc::set(folder, picture::LOCKED, false)
        .apply(&mut arena)
        .unwrap();
    // The layer itself may be locked: nothing in it changes.
    doc::set(layer, picture::LOCKED, true)
        .apply(&mut arena)
        .unwrap();
    assert!(color_grays(&arena, page, layer, &ramp(SKIN), None).is_ok());
    doc::set(layer, picture::CLIP, true)
        .apply(&mut arena)
        .unwrap();
    assert!(refused(&arena, layer).starts_with("Select a layer"));
}

#[test]
fn shadows_over_grays_are_colored_with_them() {
    let (mut arena, page, layer) = grays();
    let input = crate::shading::layer::prepare(&arena, page, layer, None).unwrap();
    let settings = crate::shading::Settings {
        angle: 180.0,
        reach: 6.0,
        strength: 1.0,
        bands: 1,
        ..Default::default()
    };
    let (mut edit, light) = input
        .apply(&arena, input.generate(settings).unwrap(), false)
        .unwrap();
    edit.apply(&mut arena).unwrap();
    let (mut edit, id) = color_grays(&arena, page, layer, &ramp(SKIN), None).unwrap();
    edit.apply(&mut arena).unwrap();
    let order = picture::layers(&arena, page);
    assert_eq!(order[1..], [layer, light, id]);
    // The shadow can still be changed under its colors.
    let again = crate::shading::layer::prepare(&arena, page, layer, None).unwrap();
    assert_eq!(again.shadow(), Some(light));
}
