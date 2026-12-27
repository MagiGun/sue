use super::*;
use crate::doc;
use sue_core::{Arena, EntityId, ReversibleTransaction};

pub(super) fn example() -> (Arena, EntityId, EntityId) {
    let mut arena = Arena::new();
    let (mut create, picture) = doc::create(&doc::NewPicture {
        width: 100,
        height: 64,
        paper: None,
        ..Default::default()
    })
    .unwrap();
    create.apply(&mut arena).unwrap();
    let id = doc::layers(&arena, picture).last().unwrap().id;
    let rgba = doc::raster_mut(&mut arena, id)
        .unwrap()
        .bytes_mut()
        .unwrap();
    for y in 9..56 {
        for x in 10..90 {
            let i = (y * 100 + x) * 4;
            rgba[i..i + 4].copy_from_slice(&[237, 138, 76, 255]);
        }
    }
    (arena, picture, id)
}

#[test]
fn shade_dialog_is_non_destructive_and_remembers_auto_action_settings() {
    let (arena, pic, id) = example();
    let before = arena.revision();
    let original = doc::raster(&arena, id).unwrap().clone();
    let mut review = Review::new(layer::prepare(&arena, pic, id, None).unwrap(), before);
    review.settings.strength = 0.8;
    review.settings.color = [10, 23, 37];
    review.settings.angle = 15.5;
    review.settings.regions = false;
    let text = review.action();
    assert_eq!(
        parse(text.strip_prefix("shade:").unwrap()),
        Some(review.settings)
    );
    let saved = review.settings;
    for invalid in [
        "",
        "v1,30,20,3,1,255,0,0,0,255,false",
        "v1,NaN,20,3,1,255,0,0,0,8,false",
    ] {
        assert!(!review.replay(invalid));
        assert_eq!(review.settings, saved);
    }
    assert!(review.started());
    drop(review);
    assert_eq!(arena.revision(), before);
    assert_eq!(&original, doc::raster(&arena, id).unwrap());
}

fn sample() -> (Vec<u8>, bool) {
    let mut rgba = vec![0; 80 * 40 * 4];
    for y in 10..30 {
        for x in 10..60 {
            let i = (y * 80 + x) * 4;
            rgba[i..i + 4].copy_from_slice(&[109, 220, 190, 255]);
        }
    }
    (rgba, false)
}

fn shade_clear() -> Vec<crate::panels::auto_action::Step> {
    ["edit.shading", "edit.clear"]
        .map(|name| crate::panels::auto_action::Step {
            command: name.to_owned(),
            dialog: false,
            settings: None,
        })
        .to_vec()
}

#[test]
fn shade_rejected_cannot_clear_the_original_or_record_a_step() {
    crate::canvas::with_test_layers(vec![sample(), sample()], |paint, cx, ids| {
        let id = ids[1];
        let before = doc::raster(&cx.world.arena, id).unwrap().clone();
        let depth = cx.history.len();
        doc::set(id, sue_model::picture::CLIP, true)
            .apply(&mut cx.world.arena)
            .unwrap();
        paint.play_steps(shade_clear(), cx);
        assert!(paint.dialog.is_none() && paint.auto.queue.is_empty());
        assert_eq!(cx.history.len(), depth);
        assert_eq!(&before, doc::raster(&cx.world.arena, id).unwrap());
        paint.auto.sets = vec![crate::panels::auto_action::AutoAction::new("Trial", &[])];
        paint.auto.recording = Some(0);
        paint.run("edit.shading", cx);
        assert!(paint.auto.sets[0].steps.is_empty());
    });
}

#[test]
fn shade_delayed_completion_never_clears_a_different_layer() {
    crate::canvas::with_test_layers(vec![sample(), sample()], |paint, cx, ids| {
        let before = doc::raster(&cx.world.arena, ids[0]).unwrap().clone();
        let depth = cx.history.len();
        let mut steps = shade_clear();
        steps[0].dialog = true;
        paint.play_steps(steps, cx);
        assert_eq!(paint.auto.queue.len(), 1);
        let Some(Dialog::Shade(mut review)) = paint.dialog.take() else {
            panic!("expected light review")
        };
        review.rendered = Some(review.source.generate(review.settings).unwrap());
        paint.doc_mut().unwrap().layer = Some(ids[0]);
        paint.dialog_ok(cx, Dialog::Shade(review));
        paint.auto_continue(cx);
        assert!(paint.dialog.is_none() && paint.auto.queue.is_empty());
        assert_eq!(cx.history.len(), depth);
        assert_eq!(&before, doc::raster(&cx.world.arena, ids[0]).unwrap());
    });
}

#[test]
fn recorded_variations_never_replace_a_previous_light() {
    let (mut arena, page, id) = example();
    let source = layer::prepare(&arena, page, id, None).unwrap();
    let (mut edit, shadow) = source
        .apply(&arena, source.generate(Settings::default()).unwrap(), false)
        .unwrap();
    edit.apply(&mut arena).unwrap();
    let input = layer::prepare(&arena, page, shadow, None).unwrap();
    let mut review = Review::new(input, arena.revision());
    assert!(!review.variation);
    let replace = review.action();
    review.variation = true;
    let keep = review.action();
    assert!(review.replay(replace.strip_prefix("shade:").unwrap()));
    assert!(!review.variation);
    assert!(review.replay(keep.strip_prefix("shade:").unwrap()));
    assert!(review.variation);
    doc::set(shadow, sue_model::picture::X, 5i64)
        .apply(&mut arena)
        .unwrap();
    let moved = layer::prepare(&arena, page, shadow, None).unwrap();
    let mut shifted = Review::new(moved, arena.revision());
    assert!(shifted.replay(replace.strip_prefix("shade:").unwrap()));
    assert!(shifted.variation);
}
