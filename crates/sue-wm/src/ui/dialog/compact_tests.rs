//! Embedded desktop dialogs on touch devices, driven with real frames.

use super::tests::{Bench, key};
use super::*;
use egui::Vec2;

fn phone(size: Vec2) -> Bench {
    let mut bench = Bench::with(size, &[]);
    // The safe content need not begin at the physical top left.
    bench.screen = Rect::from_min_size(pos2(22., 17.), size);
    bench
        .ctx
        .data_mut(|data| data.insert_temp(Id::NULL.with("sue-touch"), true));
    bench
}

fn wide(ui: &mut Ui, theme: &Theme) -> DialogResponse<Rect> {
    Dialog::new("wide", "Customize Command Bar", theme)
        .width(844.)
        .height(520.)
        .resizable()
        .extra("Restore Default")
        .accept("Save Changes")
        .alternate("Do Not Save")
        .cancel()
        .show(ui.ctx(), |ui| {
            let viewport = ui.clip_rect();
            // Like a desktop command editor with several side-by-side lists.
            ui.set_min_width(760.);
            ui.set_min_height(560.);
            viewport
        })
}

#[test]
fn wide_panel_keeps_answers_visible_through_rotation_and_resize() {
    let mut bench = phone(vec2(320., 568.));
    for size in [vec2(320., 568.), vec2(640., 320.), vec2(316., 296.)] {
        bench.screen = Rect::from_min_size(bench.screen.min, size);
        let shown = bench.frames(16, wide);
        let screen = bench.screen.expand(0.5);
        assert!(
            screen.contains_rect(shown.rect),
            "{:?} in {screen:?}",
            shown.rect
        );
        assert!(shown.rect.contains_rect(shown.inner));
        assert!(shown.inner.height() >= 2. * Density::Touch.control_height());
        let buttons = Answer::ORDER.map(|answer| shown.button_rect(answer).expect("footer"));
        for (index, button) in buttons.iter().enumerate() {
            assert!(shown.rect.contains_rect(*button));
            assert!(button.height() >= 44. && button.width() >= 44.);
            assert!(button.top() > shown.inner.bottom());
            assert!(
                !buttons[..index]
                    .iter()
                    .any(|other| button.intersects(*other))
            );
        }
        for (button, answer) in buttons.into_iter().zip(Answer::ORDER) {
            let clicks = bench.click(button.center(), wide);
            assert!(
                clicks.iter().any(|r| r.answer == Some(answer)),
                "{answer:?} on {size:?}"
            );
        }
    }
}

#[test]
fn a_desktop_button_can_be_panned_into_reach_and_pressed() {
    let mut bench = phone(vec2(320., 568.));
    let draw = |ui: &mut Ui, theme: &Theme| {
        Dialog::new("horizontal", "Command Bar", theme)
            .width(700.)
            .ok_cancel()
            .show(ui.ctx(), |ui| {
                let (_, panel) = ui.allocate_space(vec2(460., 100.));
                let target =
                    Rect::from_min_size(panel.right_top() + vec2(-116., 28.), vec2(108., 44.));
                let add = crate::ui::button("add", "Add").show_at(ui, target, theme);
                (ui.clip_rect(), target, add.clicked())
            })
    };
    let start = bench.frames(16, draw);
    let (clip, hidden, _) = start.inner;
    assert!(hidden.left() > clip.right());
    bench.drag(
        pos2(clip.right() - 16., hidden.center().y),
        vec2(-220., 0.),
        12,
        draw,
    );
    let end = bench.frames(48, draw);
    let (clip, target, _) = end.inner;
    assert!(clip.contains_rect(target), "{target:?} in {clip:?}");
    assert_eq!(
        start.button_rect(Answer::Accept),
        end.button_rect(Answer::Accept)
    );
    assert!(
        bench
            .click(target.center(), draw)
            .iter()
            .any(|frame| frame.inner.2)
    );
    assert_eq!(
        bench.frame(key(Key::Escape), draw).out.answer,
        Some(Answer::Cancel)
    );
}

#[test]
fn narrow_text_reflows_and_a_field_follows_the_keyboard() {
    let mut bench = phone(vec2(320., 568.));
    let mut text = String::new();
    let mut draw = |ui: &mut Ui, theme: &Theme| {
        Dialog::new("responsive", "Layer Properties", theme)
            .ok_cancel()
            .show(ui.ctx(), |ui| {
                let row = ui.label("Choose the name that will appear beside your layer thumbnail.");
                ui.add_space(186.);
                let field = ui.add(egui::TextEdit::singleline(&mut text).desired_width(176.));
                (ui.clip_rect(), row.rect, field.rect, field.has_focus())
            })
    };
    let shown = bench.frames(15, &mut draw);
    let (clip, label, field, _) = shown.inner;
    assert!(clip.expand(1.).contains_rect(label));
    assert!(label.height() > 20.);
    assert!(clip.contains_rect(field));
    assert!(
        bench
            .click(field.center(), &mut draw)
            .iter()
            .any(|f| f.inner.3)
    );
    bench.screen.max.y = bench.screen.top() + 306.;
    let smaller = bench.frames(36, &mut draw);
    let (clip, _, field, focused) = smaller.inner;
    assert!(focused);
    assert!(
        clip.expand(1.).contains_rect(field),
        "{field:?} in {clip:?}"
    );
    assert!(bench.screen.contains_rect(smaller.rect));
}

#[test]
fn touch_scrim_intercepts_outside_clicks_and_keeps_enter() {
    let mut bench = phone(vec2(640., 320.));
    let draw = |ui: &mut Ui, theme: &Theme| {
        let underneath = ui.interact(ui.max_rect(), Id::unique("behind"), Sense::click());
        let shown = Dialog::new("accept", "Rename Layer", theme)
            .ok_cancel()
            .scrim_cancels()
            .show(ui.ctx(), |ui| ui.label("Layer name"));
        (shown, underneath.clicked())
    };
    let (dialog, _) = bench.frames(12, draw);
    let (enter, _) = bench.frame(key(Key::Enter), draw).out;
    assert_eq!(enter.answer, Some(Answer::Accept));
    let point = bench.screen.min + vec2(15., 15.);
    assert!(!dialog.rect.contains(point));
    let outside = bench.click(point, draw);
    assert!(
        outside
            .iter()
            .any(|(r, _)| r.answer == Some(Answer::Cancel))
    );
    assert!(!outside.iter().any(|(_, behind)| *behind));
}
