//! Each flat color's own shadows, laid by the ramp of that color.
use super::*;
use crate::composite::{RenderOptions, render};
use crate::ramp::{BASE_AT, Look, ShadingRamp, Start, shadow_step};
use sue_core::{ReversibleTransaction, SueFile, UndoStack};

const SKIN: [u8; 3] = [245, 203, 167];
const LEAF: [u8; 3] = [96, 160, 60];

/// Two flats side by side, skin on the left and leaves on the right, the
/// last column of the drawing half see-through.
fn flats() -> (Arena, EntityId, EntityId) {
    let mut arena = Arena::new();
    let (mut edit, page) = doc::create(&doc::NewPicture {
        width: 64,
        height: 32,
        paper: None,
        ..doc::NewPicture::default()
    })
    .unwrap();
    edit.apply(&mut arena).unwrap();
    let layer = picture::layers(&arena, page)[0];
    let pixels = doc::raster_mut(&mut arena, layer)
        .unwrap()
        .bytes_mut()
        .unwrap();
    for (at, pixel) in pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let (x, y) = (at % 64, at / 64);
        if (4..60).contains(&x) && (4..28).contains(&y) {
            let [r, g, b] = if x < 32 { SKIN } else { LEAF };
            *pixel = [r, g, b, if x == 59 { 128 } else { 255 }];
        }
    }
    (arena, page, layer)
}

fn own(look: Look, bands: u8) -> Settings {
    Settings {
        angle: 180.0,
        elevation: 20.0,
        reach: 12.0,
        strength: 1.0,
        bands,
        ramp: Some(look),
        ..Settings::default()
    }
}

fn shown(arena: &Arena, page: EntityId) -> Vec<[u8; 4]> {
    render(arena, page, [0, 0, 64, 32], RenderOptions::default())
        .as_chunks::<4>()
        .0
        .to_vec()
}

/// The colors a half of the drawing shows, 0 the left one.
fn colors(shown: &[[u8; 4]], half: usize) -> Vec<[u8; 3]> {
    let mut found: Vec<[u8; 3]> = shown
        .iter()
        .enumerate()
        .filter(|(at, pixel)| at % 64 / 32 == half && pixel[3] > 0)
        .map(|(_, [r, g, b, _])| [*r, *g, *b])
        .collect();
    found.sort_unstable();
    found.dedup();
    found
}

/// The base color and its shadows in `bands` steps.
fn ramp(base: [u8; 3], look: Look, bands: u8) -> Vec<[u8; 3]> {
    let ramp = ShadingRamp::new(base, look);
    let mut colors: Vec<_> = (0..=bands)
        .map(|step| ramp.at(BASE_AT * (1.0 - shadow_step(step, bands))))
        .collect();
    colors.sort_unstable();
    colors
}

fn light(
    arena: &mut Arena,
    history: &mut UndoStack<Arena>,
    page: EntityId,
    layer: EntityId,
    settings: Settings,
    keep: bool,
) -> EntityId {
    let input = prepare(arena, page, layer, None).unwrap();
    let (edit, id) = input
        .apply(arena, input.generate(settings).unwrap(), keep)
        .unwrap();
    history.apply(arena, edit).unwrap();
    id
}

#[test]
fn flats_side_by_side_get_shadows_of_their_own_hue() {
    for bands in [1, 2, 3] {
        let (mut arena, page, layer) = flats();
        let mut history = UndoStack::new();
        let before = shown(&arena, page);
        let look = Look::default();
        let id = light(
            &mut arena,
            &mut history,
            page,
            layer,
            own(look, bands),
            false,
        );
        let style = LayerStyle::of(arena.get_by_id(id).unwrap());
        assert_eq!((style.blend, style.clip), (BlendMode::Normal, true));
        let after = shown(&arena, page);
        assert_eq!(colors(&after, 0), ramp(SKIN, look, bands));
        assert_eq!(colors(&after, 1), ramp(LEAF, look, bands));
        // The see-through edge stays as see-through as it was drawn.
        assert!(before.iter().zip(&after).all(|(a, b)| a[3] == b[3]));
        assert!(history.undo(&mut arena).unwrap());
        assert_eq!(shown(&arena, page), before);
        assert!(history.redo(&mut arena).unwrap());
        assert_eq!(shown(&arena, page), after);
    }
}

#[test]
fn smooth_shadows_run_from_the_flat_itself_to_its_deepest_shadow() {
    let (mut arena, page, layer) = flats();
    let mut history = UndoStack::new();
    light(
        &mut arena,
        &mut history,
        page,
        layer,
        own(Start::Leaves.look(), 0),
        false,
    );
    let after = shown(&arena, page);
    for (half, base) in [(0, SKIN), (1, LEAF)] {
        let found = colors(&after, half);
        assert!(found.contains(&base) && found.len() > 6, "{found:?}");
        let ramp = ShadingRamp::new(base, Start::Leaves.look());
        for color in found {
            let near = (0..=300).any(|at| {
                let on = ramp.at(BASE_AT * f32::from(at as u16) / 300.0);
                on.iter().zip(color).all(|(a, b)| a.abs_diff(b) <= 3)
            });
            assert!(near, "{color:?} is not on the ramp of {base:?}");
        }
    }
}

#[test]
fn relighting_changes_the_same_layer_between_one_color_and_each_colors_own() {
    let (mut arena, page, layer) = flats();
    let mut history = UndoStack::new();
    let one = Settings {
        ramp: None,
        ..own(Look::default(), 2)
    };
    let id = light(&mut arena, &mut history, page, layer, one, false);
    let plain = shown(&arena, page);
    let next = own(Start::Skin.look(), 2);
    assert_eq!(
        light(&mut arena, &mut history, page, id, next, false),
        id,
        "the shadow is the same layer"
    );
    let changed = shown(&arena, page);
    assert_eq!(colors(&changed, 0), ramp(SKIN, Start::Skin.look(), 2));
    let input = prepare(&arena, page, layer, None).unwrap();
    assert_eq!(input.settings(), Some(next));
    assert!(!input.edited());
    // Undo brings back the one color and its Multiply together.
    assert!(history.undo(&mut arena).unwrap());
    assert_eq!(shown(&arena, page), plain);
    let input = prepare(&arena, page, id, None).unwrap();
    assert_eq!(input.settings(), Some(one));
    assert!(history.redo(&mut arena).unwrap());
    light(&mut arena, &mut history, page, id, one, false);
    assert_eq!(shown(&arena, page), plain);
}

#[test]
fn a_kept_shadow_hides_and_painted_ones_are_never_lost() {
    let (mut arena, page, layer) = flats();
    let mut history = UndoStack::new();
    let first = light(
        &mut arena,
        &mut history,
        page,
        layer,
        own(Start::Skin.look(), 2),
        false,
    );
    let mine = doc::raster_mut(&mut arena, first)
        .unwrap()
        .bytes_mut()
        .unwrap();
    mine[(10 * 64 + 40) * 4..][..4].copy_from_slice(&[1, 2, 3, 255]);
    let kept = doc::raster(&arena, first).unwrap().clone();
    let input = prepare(&arena, page, first, None).unwrap();
    assert!(input.edited());
    let again = own(Start::Metal.look(), 3);
    let made = input.generate(again).unwrap();
    assert!(input.apply(&arena, made.clone(), false).is_err());
    let (edit, second) = input.apply(&arena, made, true).unwrap();
    history.apply(&mut arena, edit).unwrap();
    assert_ne!(second, first);
    assert!(!LayerStyle::of(arena.get_by_id(first).unwrap()).visible);
    assert_eq!(doc::raster(&arena, first), Some(&kept));
    let after = shown(&arena, page);
    assert_eq!(colors(&after, 1), ramp(LEAF, Start::Metal.look(), 3));
    // Changing the blending mode unlinks it, as with one color.
    doc::set(second, picture::BLEND, "multiply")
        .apply(&mut arena)
        .unwrap();
    assert!(prepare(&arena, page, layer, None).is_err());
}

#[test]
fn a_saved_shadow_opens_with_its_ramp_and_merges_as_it_looks() {
    let (mut arena, page, layer) = flats();
    let mut history = UndoStack::new();
    let settings = own(
        Look {
            light: 0.123_456_7,
            turn: 33.3,
            depth: 0.71,
        },
        2,
    );
    let id = light(&mut arena, &mut history, page, layer, settings, false);
    let look = shown(&arena, page);
    let mut file = SueFile::new();
    file.set_arena(&arena);
    let mut again = SueFile::from_bytes(&file.to_bytes())
        .unwrap()
        .arena(&sue_model::registry())
        .unwrap();
    assert_eq!(shown(&again, page), look);
    let input = prepare(&again, page, layer, None).unwrap();
    assert_eq!(
        (input.shadow(), input.settings()),
        (Some(id), Some(settings))
    );
    assert!(!input.edited());
    let (mut edit, into) = doc::merge_down(&again, page, id).unwrap();
    edit.apply(&mut again).unwrap();
    assert_eq!(into, layer);
    assert_eq!(shown(&again, page), look);
}

#[test]
fn settings_without_a_ramp_read_as_before_and_wrong_ramps_are_refused() {
    let plain = Settings::default();
    assert_eq!(plain.recipe().split(',').count(), 11);
    assert_eq!(Settings::from_recipe(&plain.recipe()), Some(plain));
    let ramp = own(Start::Hair.look(), 4);
    assert_eq!(Settings::from_recipe(&ramp.recipe()), Some(ramp));
    for wrong in ["", "0.4/40", "0.4/40/2", "0.4/40/0.5/6", "x/40/0.5"] {
        let text = format!("{},{wrong}", plain.recipe());
        assert_eq!(Settings::from_recipe(&text), None, "{wrong}");
    }
}
