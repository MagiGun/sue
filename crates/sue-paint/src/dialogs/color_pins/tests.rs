use super::*;
use crate::doc;
use egui::{Event, Modifiers, PointerButton, Pos2, RawInput, Rect, vec2};
use sue_core::ReversibleTransaction;
use sue_wm::ui::Density;

pub(super) fn scene(frame: u32) -> (Arena, Review) {
    let mut arena = Arena::new();
    let (mut setup, page) = doc::create(&doc::NewPicture {
        width: 100,
        height: 60,
        paper: None,
        ..Default::default()
    })
    .unwrap();
    setup.apply(&mut arena).unwrap();
    anim::new_timeline(&arena, page, 12, 8)
        .apply(&mut arena)
        .unwrap();
    let folder = anim::track_folder(&anim::timeline(&arena, page).unwrap().tracks[0]).unwrap();
    let [first, _] = [0, 2].map(|f| {
        let (mut add, ink) = anim::new_cel(&arena, page, folder, f).unwrap();
        add.apply(&mut arena).unwrap();
        let left = 19 + f;
        doc::rewrite(&arena, ink, "Ink", |bytes, w, _| {
            for y in 9..=51 {
                for x in left..=81 {
                    if y == 9 || y == 51 || x == left || x == 81 {
                        bytes[((y * w + x) * 4 + 3) as usize] = 255;
                    }
                }
            }
        })
        .unwrap()
        .unwrap()
        .apply(&mut arena)
        .unwrap();
        ink
    });
    let seq = anim::assign(anim::timeline(&arena, page).unwrap(), 0, 4, None, folder, 8);
    let seq = anim::assign(&seq, 0, 6, Some(first), folder, 8);
    anim::set(page, seq, "Timing").apply(&mut arena).unwrap();
    let review = Review::new(&arena, page, folder, frame, [130, 72, 28]).unwrap();
    (arena, review)
}

fn folds() -> (Arena, Review, EntityId) {
    let (mut arena, old) = scene(0);
    for drawing in old.run.drawings() {
        doc::rewrite(&arena, drawing.ink, "Folds", |bytes, w, _| {
            for y in 10..51 {
                for x in [33, 46, 64] {
                    bytes[((y * w + x) * 4 + 3) as usize] = 255;
                }
            }
        })
        .unwrap()
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    }
    let (mut add, colors) = sue_picture::doc::swatches::add(
        &arena,
        &[("Indigo".into(), sue_core::Color::srgb8(36, 32, 81))],
    )
    .unwrap();
    add.apply(&mut arena).unwrap();
    let review = Review::new(&arena, old.page, old.folder, 0, [36, 32, 81]).unwrap();
    (arena, review, colors[0])
}

#[test]
fn one_sweep_preserves_exclusions_and_swatch_links_and_undoes_as_a_group() {
    let (mut arena, mut review, swatch) = folds();
    let revision = arena.revision();
    review.tool = Tool::Exclude;
    review.place(None, [39., 25.]);
    let mut before = review.run.pins().clone();
    before.gap = 1;
    review.change(before.clone());
    let edits = review.history.len();
    review.tool = Tool::Sweep;
    review.swatch = Some(swatch);
    let path = [[2., 30.], [96., 30.]];
    review.add_sweep(&arena, &path);
    let saved = review.run.pins().clone();
    assert_eq!(saved.gap, 1);
    assert_eq!(saved.pins.len(), 4);
    assert_eq!(saved.pins[0], before.pins[0]);
    assert!(
        saved.pins[1..]
            .iter()
            .all(|p| { !p.exclude && p.swatch == Some(swatch) && p.color == [36, 32, 81, 255] })
    );
    review.add_sweep(&arena, &path);
    assert_eq!(review.history.len(), edits + 1);
    review.undo_pin_edit(&arena);
    assert_eq!(review.run.pins(), &before);
    assert_eq!(review.history.len(), edits);
    assert_eq!(arena.revision(), revision);
    assert_eq!(Pins::read(&arena, review.folder), Some(Pins::default()));

    review.add_sweep(&arena, &path);
    while !review.run.step(&arena).unwrap() {}
    let mut history = sue_core::UndoStack::new();
    let edit = review.run.edit(&arena, false).unwrap();
    history.apply(&mut arena, edit).unwrap();
    assert_eq!(Pins::read(&arena, review.folder), Some(saved));
    assert!(sue_picture::doc::swatches::uses(&arena, swatch) >= 3);
    assert!(history.undo(&mut arena).unwrap());
    assert_eq!(Pins::read(&arena, review.folder), Some(Pins::default()));
    assert_eq!(sue_picture::doc::swatches::uses(&arena, swatch), 0);
}

#[test]
fn an_inherited_keep_clear_pin_reserves_its_region_even_without_paint_spans() {
    let (arena, mut review) = scene(0);
    review.tool = Tool::Exclude;
    review.place(None, [48., 20.]);
    review.current = 1;
    review.tool = Tool::Sweep;
    let path = [[5., 30.], [93., 30.]];
    review.add_sweep(&arena, &path);
    assert_eq!(review.history.len(), 1);
    while !review.run.step(&arena).unwrap() {}
    let hit = &review.run.drawings()[1].hits[0];
    assert!(hit.spans.is_empty() && hit.problem.is_none());
    review.add_sweep(&arena, &path);
    assert_eq!(review.history.len(), 1);
    assert_eq!(review.run.pins().pins.len(), 1);
}

#[test]
fn sweep_path_is_transient_until_release_on_phone_and_desktop() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let mut rice = sue_rice::RiceSchema::new();
    sue_wm::register_rice(&mut rice).unwrap();
    let theme = Theme::from_rice(&rice);
    for (width, density) in [(280., Density::Touch), (740., Density::Regular)] {
        let ctx = egui::Context::default();
        theme.apply(&ctx, None, None);
        let (arena, mut review, _) = folds();
        review.tool = Tool::Sweep;
        let mut tick = 0;
        let mut step = |review: &mut Review, events| {
            tick += 1;
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, 184.))),
                time: Some(tick as f64 / 60.),
                events,
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| {
                density.scope(ui, |ui| review.preview(ui, &theme, &arena, 180.));
            });
            output.textures_delta.clear();
        };
        let press = |pos, pressed| Event::PointerButton {
            pos,
            pressed,
            button: PointerButton::Primary,
            modifiers: Modifiers::NONE,
        };
        let from = egui::pos2(width * 0.5 - 112., 90.);
        let to = from + vec2(224., 0.);
        let mid = from + vec2(112., 15.);
        step(&mut review, vec![]);
        for cancel in [true, false] {
            step(&mut review, vec![Event::PointerMoved(from)]);
            step(&mut review, vec![press(from, true)]);
            step(&mut review, vec![Event::PointerMoved(mid)]);
            assert!(review.view.sweep.active());
            assert!(review.history.is_empty());
            if cancel {
                step(
                    &mut review,
                    vec![Event::Key {
                        key: egui::Key::Escape,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: Modifiers::NONE,
                    }],
                );
                assert!(!review.view.sweep.active());
            }
            step(&mut review, vec![press(to, false)]);
            assert!(!review.view.sweep.active());
            if cancel {
                assert!(review.history.is_empty());
                assert!(review.run.pins().pins.is_empty());
            }
        }
        assert_eq!(review.run.pins().pins.len(), 4);
        assert_eq!(review.history.len(), 1);
        review.undo_pin_edit(&arena);
        step(&mut review, vec![Event::PointerMoved(mid)]);
        step(&mut review, vec![press(mid, true)]);
        step(&mut review, vec![press(mid, false)]);
        assert_eq!(review.run.pins().pins.len(), 1);
    }
}

#[test]
fn start_from_current_hold_or_reuse_and_correct_without_changing_the_ink() {
    let (_, reused) = scene(7);
    assert_eq!(reused.current, 0);
    let (arena, mut review) = scene(3);
    let revision = arena.revision();
    assert_eq!(review.current, 1);
    let ink = review.run.drawings()[1].ink;
    review.place(None, [42., 27.]);
    assert_eq!(review.selected, Some(1));
    assert!(!review.can_apply());
    review.rescan(&arena, 0, 3, true);
    assert_eq!(review.run.drawings()[0].ink, ink);
    assert_eq!(review.current, 0);
    while !review.run.step(&arena).unwrap() {}
    assert_eq!(review.run.regions(), 2);
    assert!(review.can_apply());
    review.current = 1;
    review.place(Some(1), [5., 5.]);
    while !review.run.step(&arena).unwrap() {}
    assert!(review.run.drawings()[1].uncertain());
    assert_eq!(review.run.regions(), 1);
    review.place(Some(1), [53., 31.]);
    while !review.run.step(&arena).unwrap() {}
    assert_eq!(review.run.pins().get(1).unwrap().marks.len(), 2);
    assert_eq!(review.run.regions(), 2);
    assert_eq!(arena.revision(), revision);
    assert_eq!(Pins::read(&arena, review.folder), Some(Pins::default()));
}

#[test]
fn blank_only_range_keeps_previous_range_and_a_new_edit_recovers() {
    let (arena, mut review) = scene(0);
    review.rescan(&arena, 4, 5, false);
    assert!(review.error.is_some());
    assert_eq!((review.first, review.last), (0, 7));
    assert!(!review.can_apply());
    review.tool = Tool::Exclude;
    review.place(None, [35., 33.]);
    assert!(review.error.is_none());
    while !review.run.step(&arena).unwrap() {}
    assert!(!review.can_apply());
    review.marks_only = true;
    assert!(review.can_apply());
    assert!(review.run.edit(&arena, true).is_ok());
}

#[test]
fn phone_and_desktop_drag_the_same_pin_even_if_the_pointer_moves_past_its_radius() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let mut rice = sue_rice::RiceSchema::new();
    sue_wm::register_rice(&mut rice).unwrap();
    let theme = Theme::from_rice(&rice);
    for (width, density) in [(280., Density::Touch), (740., Density::Regular)] {
        let ctx = egui::Context::default();
        theme.apply(&ctx, None, None);
        let (arena, mut review) = scene(0);
        let mut tick = 0;
        let mut step = |review: &mut Review, events| {
            tick += 1;
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, 184.))),
                time: Some(tick as f64 / 60.),
                events,
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| {
                density.scope(ui, |ui| review.preview(ui, &theme, &arena, 180.));
            });
            output.textures_delta.clear();
        };
        let press = |pos, pressed| Event::PointerButton {
            pos,
            pressed,
            button: PointerButton::Primary,
            modifiers: Modifiers::NONE,
        };
        let from = egui::pos2(width * 0.5, 90.);
        let to = from + vec2(38., 10.);
        for events in [
            vec![],
            vec![Event::PointerMoved(from)],
            vec![press(from, true)],
            vec![press(from, false)],
        ] {
            step(&mut review, events);
        }
        assert_eq!(review.run.pins().pins.len(), 1);
        let original = review.run.pins().pins[0].marks[0].at;
        for events in [
            vec![press(from, true)],
            vec![Event::PointerMoved(to)],
            vec![press(to, false)],
        ] {
            step(&mut review, events);
        }
        let pins = &review.run.pins().pins;
        assert_eq!(pins.len(), 1);
        assert_eq!(pins[0].marks.len(), 1);
        assert!(pins[0].marks[0].at[0] > original[0] + 9.);
        review.original = true;
        for events in [
            vec![Event::PointerMoved(from)],
            vec![press(from, true)],
            vec![press(from, false)],
        ] {
            step(&mut review, events);
        }
        assert_eq!(review.run.pins().pins.len(), 1);
        assert_eq!(review.history.len(), 2);
    }
}

#[test]
fn a_long_cut_opens_at_the_selected_exposure_and_preserves_corrections() {
    let mut arena = Arena::new();
    let (mut setup, page) = doc::create(&doc::NewPicture {
        width: 8,
        height: 8,
        paper: None,
        ..Default::default()
    })
    .unwrap();
    setup.apply(&mut arena).unwrap();
    let tile = sue_core::RasterTile2D::new(8, 8, sue_core::PixelFormat::Rgba8).unwrap();
    let images = (0..540).map(|i| Ok((i.to_string(), tile.clone())));
    let timing = anim::SequenceTiming {
        new_fps: 24.,
        hold_identical: false,
        retained_bytes: None,
    };
    let (mut edit, row) =
        anim::import_sequence(&arena, page, None, "Cut", images, timing, "Import").unwrap();
    edit.apply(&mut arena).unwrap();
    let seq = anim::timeline(&arena, page).unwrap();
    let folder = anim::track_folder(&seq.tracks[row]).unwrap();
    let selected = anim::cel_at(&seq.tracks[row], seq.rate, 533).unwrap();
    let mut review = Review::new(&arena, page, folder, 533, [2, 15, 84]).unwrap();
    assert_eq!(review.initial_limit, Some(512));
    assert_eq!(review.last - review.first + 1, 24);
    assert!((review.first..=review.last).contains(&533));
    assert_eq!(review.run.drawings()[review.current].ink, selected);
    review.place(None, [4., 4.]);
    let draft = review.run.pins().clone();
    let range = (review.first, review.last);
    review.rescan(&arena, 0, 539, false);
    assert_eq!(review.rejected_limit, Some(512));
    assert_eq!((review.first, review.last), range);
    assert_eq!(*review.run.pins(), draft);
    assert!(!review.can_apply());
    review.marks_only = true;
    assert!(review.can_apply());
    assert!(review.run.edit(&arena, true).is_ok());
    review.rescan(&arena, 529, 534, true);
    assert_eq!(review.rejected_limit, None);
    assert_eq!(*review.run.pins(), draft);
    assert_eq!(review.run.drawings()[review.current].ink, selected);
    assert_eq!(review.run.processed(), 0);
    assert!(review.can_apply());
}

#[test]
fn a_rescan_cannot_rebase_a_stale_draft_even_in_save_only_mode() {
    let (mut arena, mut review) = scene(0);
    review.place(None, [35., 33.]);
    review.marks_only = true;
    assert!(review.can_apply());
    let mut elsewhere = review.run.pins().clone();
    elsewhere.gap = 1;
    pins::save_marks(&arena, review.page, review.folder, &elsewhere)
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    review.rescan(&arena, 0, 3, true);
    assert!(!review.can_apply());
    assert!(review.run.edit(&arena, true).is_err());
    assert_eq!(Pins::read(&arena, review.folder), Some(elsewhere));
}

#[test]
fn clearing_requires_a_saved_pin_and_preview_and_keeps_the_mark() {
    let (mut arena, mut draft) = scene(0);
    draft.place(None, [30., 32.]);
    let id = draft.selected.unwrap();
    assert!(draft.inspect_clear(&arena, id).is_err());
    while !draft.run.step(&arena).unwrap() {}
    draft
        .run
        .edit(&arena, false)
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    let mut view = Review::new(&arena, draft.page, draft.folder, 0, [130, 72, 28]).unwrap();
    view.select(&arena, Some(id));
    let ink = view.run.drawings()[0].ink;
    view.clearing = Some(view.inspect_clear(&arena, id).unwrap());
    assert_eq!(view.clearing.as_ref().unwrap().count, 2);
    assert!(view.can_apply());
    assert!(view.footer().danger);
    assert!(pins::result_for(&arena, ink, id).is_some());
    let mut edit = view.clear_edit(&arena).unwrap();
    edit.apply(&mut arena).unwrap();
    assert!(pins::result_for(&arena, ink, id).is_none());
    assert!(
        pins::Pins::read(&arena, view.folder)
            .unwrap()
            .get(id)
            .is_some()
    );
    edit.revert(&mut arena).unwrap();
    assert!(pins::result_for(&arena, ink, id).is_some());
}
