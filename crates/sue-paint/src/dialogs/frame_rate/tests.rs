use super::*;
use crate::anim;
use crate::canvas::with_test_layers;
use crate::dialogs::{AnimDialog, Dialog, NewDialog, Project};
use crate::doc::NewPicture;
use crate::panels::timeline::forms::TimelineForm;
use crate::studio::SuePaint;
use egui::{Event, Key, Modifiers, Pos2, RawInput, Rect, vec2};
use sue_core::Time;

fn timeline_form(paint: &mut SuePaint) -> &mut TimelineForm {
    let Some(Dialog::Anim(dialog)) = &mut paint.dialog else {
        panic!("timeline dialog")
    };
    let AnimDialog::Timeline(form) = dialog.as_mut() else {
        panic!("timeline form")
    };
    form
}

#[test]
fn fractional_presets_use_exact_ratios_and_keep_lookalikes_distinct() {
    let other = Rate::new(2997, 100);
    let options = choices(other);
    assert_eq!(options.len(), 5);
    assert_eq!(options[0].0, Rate::FPS_30);
    assert_eq!(options[1], (Rate::new(24_000, 1001), "23.976 fps".into()));
    assert_eq!(options[2], (Rate::new(30_000, 1001), "29.97 fps".into()));
    assert_eq!(options[3], (Rate::new(60_000, 1001), "59.94 fps".into()));
    assert_eq!(options[4], (other, "2997/100 fps".into()));
    for rate in [
        Rate::new(7, 1),
        Rate::new(121, 1),
        Rate::new(1, 3),
        Rate::FPS_59_94,
    ] {
        assert_eq!(choices(rate).iter().filter(|(r, _)| *r == rate).count(), 1);
    }
}

#[test]
fn custom_fractions_are_exact_positive_u32_pairs_in_the_requested_range() {
    for (text, expected) in [
        (" 2997 / 100 ", Rate::new(2997, 100)),
        ("24000/1001", Rate::FPS_23_976),
        ("30000/1001", Rate::FPS_29_97),
        ("60000/1001", Rate::FPS_59_94),
        ("72/3", Rate::FPS_24),
        ("0001/0001", Rate::new(1, 1)),
        ("4294967295/4294967294", Rate::new(u32::MAX, u32::MAX - 1)),
        ("240/2", Rate::new(120, 1)),
    ] {
        assert_eq!(fraction(text, 120), Some(expected), "{text:?}");
    }
    assert_ne!(fraction("2997/100", 120), Some(Rate::FPS_29_97));
    for text in [
        "",
        "24",
        "23.976",
        "1/",
        "/1",
        "0/1",
        "1/0",
        "-24/1",
        "+24/1",
        "1/-2",
        "2/+1",
        "2/1/1",
        "2//1",
        "24fps/1",
        "24/1.0",
        "1e2/1",
        "2 4/1",
        "1/2",
        "241/2",
        "4294967296/4294967296",
        "4294967295/35791394",
    ] {
        assert_eq!(fraction(text, 120), None, "{text:?}");
    }
    assert_eq!(fraction("241/2", 240), Some(Rate::new(241, 2)));
    assert_eq!(fraction("480/2", 240), Some(Rate::new(240, 1)));
    assert_eq!(fraction("481/2", 240), None);
    assert_eq!(fraction("4294967295/17895697", 240), None);
}

#[test]
fn the_rate_picker_fits_a_phone_and_a_desktop_and_selects_exact_rates() {
    with_test_layers(vec![], |_, cx, _| {
        for (density, width) in [(Density::Touch, 256.), (Density::Regular, 416.)] {
            let ctx = egui::Context::default();
            cx.theme.apply(&ctx, None, None);
            let mut rate = Rate::FPS_24;
            let mut focus = None;
            for (key, expected) in [
                (None, Rate::FPS_24),
                (None, Rate::FPS_24),
                (Some(Key::ArrowDown), Rate::FPS_23_976),
                (None, Rate::FPS_23_976),
                (Some(Key::ArrowDown), Rate::FPS_29_97),
                (Some(Key::ArrowDown), Rate::FPS_59_94),
                (Some(Key::Home), Rate::FPS_60),
            ] {
                let input = RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, 568.))),
                    events: key
                        .into_iter()
                        .map(|key| Event::Key {
                            key,
                            physical_key: None,
                            pressed: true,
                            repeat: false,
                            modifiers: Modifiers::NONE,
                        })
                        .collect(),
                    ..RawInput::default()
                };
                ctx.run_ui(input, |ui| {
                    density.scope(ui, |ui| {
                        let room = ui.available_rect_before_wrap();
                        let response = sue_wm::ui::form_grid(ui, "rate-test", cx.theme, |grid| {
                            let group = grid.ui().scope_id().with(("rate", "frame-rate"));
                            let preset = row(grid, "rate", &mut rate, cx.theme);
                            let custom = ctx.read_response(group.with("custom")).unwrap();
                            assert!(custom.rect.left() >= room.left() - 1.);
                            assert!(custom.rect.right() <= room.right() + 1.);
                            assert!(custom.rect.height() >= density.control_height());
                            assert!(!custom.rect.intersects(preset.rect));
                            preset
                        });
                        assert!(response.rect.left() >= room.left() - 1.);
                        assert!(response.rect.right() <= room.right() + 1.);
                        assert!(response.rect.height() >= density.control_height());
                        // Request focus once. Re-requesting it after every
                        // event erases egui's arrow-key lock on a dropdown.
                        if let Some(id) = focus {
                            assert_eq!(response.id, id);
                            assert!(response.has_focus(), "focus lost after {key:?}");
                        } else {
                            response.request_focus();
                            focus = Some(response.id);
                        }
                    });
                })
                .drop_without_applying_deltas();
                assert_eq!(rate, expected, "{density:?} {key:?}");
            }
        }
    });
}

fn key(key: Key) -> Event {
    Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    }
}

#[test]
fn custom_rate_entry_keeps_the_parent_open_and_drops_cancelled_or_hidden_drafts() {
    with_test_layers(vec![], |_, cx, _| {
        for (density, width, max) in [(Density::Touch, 256., 120), (Density::Regular, 416., 240)] {
            let ctx = egui::Context::default();
            cx.theme.apply(&ctx, None, None);
            let mut rate = Rate::FPS_24;
            let mut frame = |events, visible| {
                let input = RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, 568.))),
                    events,
                    ..RawInput::default()
                };
                let mut controls = None;
                ctx.run_ui(input, |ui| {
                    if visible {
                        density.scope(ui, |ui| {
                            sue_wm::ui::form_grid(ui, "custom-test", cx.theme, |grid| {
                                let group = grid.ui().scope_id().with(("fps", "frame-rate"));
                                let preset = row_up_to(grid, "fps", &mut rate, max, cx.theme);
                                let open = ctx.read_response(group.with("custom")).unwrap();
                                controls = Some((preset, open));
                            });
                        });
                        assert!(
                            !ui.input(|i| i.key_pressed(Key::Escape) || i.key_pressed(Key::Enter))
                        );
                    }
                })
                .drop_without_applying_deltas();
                let text = controls.as_ref().and_then(|(_, opener)| {
                    ctx.data(|data| data.get_temp::<Draft>(opener.id.with("fraction")))
                        .map(|draft| draft.text)
                });
                (rate, text, controls)
            };
            let (preset, open) = frame(vec![], true).2.unwrap();
            let wheel = Event::MouseWheel {
                unit: egui::MouseWheelUnit::Line,
                delta: vec2(0.0, -4.0),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Wheel,
                modifiers: Modifiers::NONE,
            };
            let hover = Event::PointerMoved(preset.rect.center());
            assert_eq!(frame(vec![hover, wheel.clone()], true).0, Rate::FPS_24);
            open.request_focus();
            frame(vec![key(Key::Enter)], true);
            assert_eq!(frame(vec![], true).1.as_deref(), Some("24/1"));
            assert!(ctx.text_edit_focused());
            let bad = frame(vec![Event::Paste("481/2".into()), wheel], true);
            assert_eq!(bad.0, Rate::FPS_24);
            assert_eq!(bad.1.as_deref(), Some("481/2"));
            let bad = frame(vec![key(Key::Enter)], true);
            assert_eq!(bad.0, Rate::FPS_24);
            assert_eq!(bad.1.as_deref(), Some("481/2"));
            assert!(ctx.text_edit_focused());
            frame(vec![Event::Text("2997/100".into())], true);
            let exact = Rate::new(2997, 100);
            let applied = frame(vec![key(Key::Enter)], true);
            assert_eq!(applied.0, exact);
            assert!(applied.1.is_none());
            // A whole-to-fraction change can move the opener to another row.
            assert!(frame(vec![], true).2.unwrap().1.has_focus());
            frame(vec![key(Key::Space)], true);
            assert_eq!(frame(vec![], true).1.as_deref(), Some("2997/100"));
            frame(vec![Event::Text("25/1".into())], true);
            let cancelled = frame(vec![key(Key::Escape)], true);
            assert_eq!(cancelled.0, exact);
            assert!(cancelled.1.is_none());
            frame(vec![key(Key::Space)], true);
            frame(vec![], true);
            assert_eq!(
                frame(vec![Event::Text("31/1".into())], true).1.as_deref(),
                Some("31/1")
            );
            frame(vec![], false);
            let reopened = frame(vec![], true);
            assert_eq!(reopened.0, exact);
            assert!(reopened.1.is_none());
        }
    });
}

#[test]
fn changing_shot_settings_leaves_an_arbitrary_rate_and_subframe_data_untouched() {
    with_test_layers(vec![], |paint, cx, _| {
        let picture = paint.picture().unwrap();
        let rate = Rate::new(2997, 100);
        let create = anim::new_timeline_at_rate(&cx.world.arena, picture, rate, 50);
        assert!(SuePaint::apply(cx, create));
        let seq = anim::timeline(&cx.world.arena, picture).unwrap();
        let mut original = anim::assign(seq, 0, 3, None, picture, 50);
        original.tracks[0].clips_mut()[0].start = Time::from_frames(3, rate) + Time(1);
        assert!(SuePaint::apply(
            cx,
            anim::set(picture, original.clone(), "Subframe")
        ));
        let depth = cx.history.depth();
        paint.run("anim.timeline.settings", cx);
        let settings = timeline_form(paint);
        assert_eq!(settings.rate, rate);
        settings.name = "Walk".into();
        settings.shot = 7;
        settings.start = 3;
        settings.end = 40;
        let dialog = paint.dialog.take().unwrap();
        paint.dialog_ok(cx, dialog);
        let saved = anim::setup::Settings::of(&cx.world.arena, picture);
        assert_eq!(
            (saved.name.as_str(), saved.shot, saved.range(50)),
            ("Walk", 7, (2, 39))
        );
        assert_eq!(anim::timeline(&cx.world.arena, picture), Some(&original));
        assert_eq!(cx.history.depth(), depth + 1);
        paint.run("anim.timeline.edit", cx);
        let dialog = paint.dialog.take().unwrap();
        assert!(matches!(&dialog, Dialog::Timeline(shown, 50) if *shown == rate));
        paint.dialog_ok(cx, dialog);
        assert_eq!(cx.history.depth(), depth + 1);
        assert_eq!(anim::timeline(&cx.world.arena, picture), Some(&original));
        assert!(cx.undo(false).unwrap());
        assert_ne!(
            anim::setup::Settings::of(&cx.world.arena, picture).name,
            "Walk"
        );
        assert!(cx.undo(true).unwrap());
        assert_eq!(anim::timeline(&cx.world.arena, picture), Some(&original));
        paint.run("anim.timeline.edit", cx);
        let Some(Dialog::Timeline(_, length)) = &mut paint.dialog else {
            panic!("rate dialog")
        };
        *length = 80;
        let dialog = paint.dialog.take().unwrap();
        paint.dialog_ok(cx, dialog);
        assert_eq!(anim::timeline(&cx.world.arena, picture).unwrap().rate, rate);
        assert_eq!(anim::length(&cx.world.arena, picture), 80);
    });
}

#[test]
fn new_timeline_and_change_frame_rate_keep_exact_lengths_and_undo() {
    with_test_layers(vec![], |paint, cx, _| {
        let picture = paint.picture().unwrap();
        paint.run("anim.timeline.new", cx);
        let form = timeline_form(paint);
        assert_eq!(form.rate, Rate::FPS_24);
        form.rate = Rate::FPS_23_976;
        form.length = 24_000;
        form.end = form.length;
        let dialog = paint.dialog.take().unwrap();
        paint.dialog_ok(cx, dialog);
        let seq = anim::timeline(&cx.world.arena, picture).unwrap();
        assert_eq!(seq.rate, Rate::FPS_23_976);
        let track = anim::setup::layer_tracks(seq)[0];
        assert_eq!(
            seq.tracks[track].clips()[0].end(),
            Time::from_seconds(1001.0)
        );
        let depth = cx.history.depth();
        paint.run("anim.timeline.edit", cx);
        let Some(Dialog::Timeline(rate, length)) = &mut paint.dialog else {
            panic!("rate dialog")
        };
        assert_eq!((*rate, *length), (Rate::FPS_23_976, 24_000));
        *rate = Rate::FPS_59_94;
        *length = 60_000;
        let dialog = paint.dialog.take().unwrap();
        paint.dialog_ok(cx, dialog);
        assert_eq!(cx.history.depth(), depth + 1);
        let seq = anim::timeline(&cx.world.arena, picture).unwrap();
        assert_eq!(seq.rate, Rate::FPS_59_94);
        assert_eq!(
            seq.tracks[track].clips()[0].end(),
            Time::from_seconds(1001.0)
        );
        assert!(cx.undo(false).unwrap());
        assert_eq!(
            anim::timeline(&cx.world.arena, picture).unwrap().rate,
            Rate::FPS_23_976
        );
        assert_eq!(anim::length(&cx.world.arena, picture), 24_000);
        assert!(cx.undo(true).unwrap());
        paint.run("anim.timeline.settings", cx);
        let form = timeline_form(paint);
        assert_eq!((form.rate, form.length), (Rate::FPS_59_94, 60_000));
        form.rate = Rate::FPS_29_97;
        let dialog = paint.dialog.take().unwrap();
        paint.dialog_ok(cx, dialog);
        let seq = anim::timeline(&cx.world.arena, picture).unwrap();
        assert_eq!(seq.rate, Rate::FPS_29_97);
        assert_eq!(
            seq.tracks[track].clips()[0].end(),
            Time::from_seconds(2002.0)
        );
    });
}

#[test]
fn invalid_timeline_lengths_are_rejected_before_creating_or_changing_the_picture() {
    with_test_layers(vec![], |paint, cx, _| {
        let picture = paint.picture().unwrap();
        let depth = cx.history.depth();
        let mut new = NewDialog::new(&NewPicture::default());
        new.choose(Project::Animation);
        new.rate = Rate::FPS_59_94;
        new.frames = 108_000;
        paint.dialog_ok(cx, Dialog::New(new));
        assert_eq!(paint.picture(), Some(picture));
        assert_eq!(cx.history.depth(), depth);
        let mut form = TimelineForm::new_timeline(&cx.world.arena, picture);
        form.rate = Rate::FPS_59_94;
        form.length = 108_000;
        paint.timeline_form_ok(cx, &form);
        assert_eq!(cx.history.depth(), depth);
        assert!(anim::timeline(&cx.world.arena, picture).is_none());
        form.length = anim::MAX_TIMELINE_FRAMES;
        form.end = form.length;
        paint.timeline_form_ok(cx, &form);
        assert_eq!(anim::length(&cx.world.arena, picture), form.length);
        let seq = anim::timeline(&cx.world.arena, picture).unwrap();
        let layer = anim::setup::layer_tracks(seq)[0];
        assert_eq!(
            seq.tracks[layer].clips()[0].end(),
            Time::from_frames(i64::from(form.length), form.rate)
        );
        let before = cx.history.depth();
        paint.dialog_ok(cx, Dialog::Timeline(Rate::FPS_24, 0));
        form.new = false;
        form.length = 108_000;
        form.name = "Invalid".into();
        paint.timeline_form_ok(cx, &form);
        assert_eq!(cx.history.depth(), before);
        assert_eq!(
            anim::timeline(&cx.world.arena, picture).unwrap().rate,
            Rate::FPS_59_94
        );
        assert_ne!(
            anim::setup::Settings::of(&cx.world.arena, picture).name,
            "Invalid"
        );
    });
}

#[test]
fn file_new_and_a_moving_illustration_keep_the_selected_rate_from_the_first_cel() {
    with_test_layers(vec![], |paint, cx, _| {
        for project in [Project::Animation, Project::Illustration] {
            let mut new = NewDialog::new(&NewPicture::default());
            new.choose(project);
            new.moving = project == Project::Illustration;
            new.width = 64;
            new.height = 32;
            new.blank = [0; 4];
            new.rate = Rate::FPS_29_97;
            new.frames = 30;
            paint.dialog_ok(cx, Dialog::New(new));
            let picture = paint.picture().unwrap();
            let seq = anim::timeline(&cx.world.arena, picture).unwrap();
            assert_eq!(seq.rate, Rate::new(30_000, 1001));
            let folder = anim::folders(seq)[0];
            assert_eq!(
                seq.tracks[folder].clips()[0].end(),
                Time::from_frames(30, seq.rate)
            );
        }
    });
}
