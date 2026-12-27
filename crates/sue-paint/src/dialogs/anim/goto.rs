//! A typed frame is one-based even when the ruler shows timecode.

use egui::{Key, Rect, Ui, pos2, vec2};
use sue_core::{Arena, EntityId};
use sue_wm::Theme;
use sue_wm::icons::Icon;
use sue_wm::ui::{self as wm_ui, Density, Space};

use super::{AnimDialog, Outcome};
use crate::anim;
use crate::dialogs::Dialog;
use crate::studio::SuePaint;

#[derive(Clone, Debug)]
pub(crate) struct Form {
    picture: EntityId,
    last: u32,
    text: String,
    opening: bool,
}

/// Manual stepping wraps at the ends. A typed destination must not.
fn destination(text: &str, last: u32) -> Option<u32> {
    let digits = text.trim();
    if !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let frame = digits.parse::<u32>().ok()?.checked_sub(1)?;
    (frame < last).then_some(frame)
}

impl SuePaint {
    pub(crate) fn ask_goto_frame(&mut self, arena: &Arena) {
        let Some(picture) = self.picture() else {
            return;
        };
        if self.dialog.is_some()
            || self.world_stroke_active()
            || anim::timeline(arena, picture).is_none()
        {
            return;
        }
        let last = anim::length(arena, picture);
        let current = self.doc().map_or(0, |doc| doc.frame);
        self.dialog = Some(Dialog::Anim(Box::new(AnimDialog::GoToFrame(Form {
            picture,
            last,
            text: current.saturating_add(1).min(last).to_string(),
            opening: true,
        }))));
    }
}

impl Form {
    pub(crate) fn valid(&self) -> bool {
        destination(&self.text, self.last).is_some()
    }

    pub(super) fn apply(self, paint: &mut SuePaint, arena: &Arena) {
        if paint.picture() != Some(self.picture) || anim::timeline(arena, self.picture).is_none() {
            return;
        }
        let last = self.last.min(anim::length(arena, self.picture));
        if let Some(frame) = destination(&self.text, last) {
            paint.go_to_frame(arena, i64::from(frame));
            paint.timeline_view.reveal_current();
        }
    }

    pub(super) fn ui(&mut self, ui: &mut Ui, theme: &Theme) -> Outcome {
        let range = tr!("go-to-frame-range", last = self.last);
        ui.label(&range);
        let side = Density::of(ui).icon_button();
        let gap = theme.space(Space::P4);
        let (row, _) =
            ui.allocate_exact_size(vec2(ui.available_width(), side), egui::Sense::hover());
        let start = Rect::from_min_size(row.min, vec2(side, side));
        let end = Rect::from_min_size(pos2(row.right() - side, row.top()), vec2(side, side));
        let edges = row.width() >= 3.0 * side + 2.0 * gap;
        let input = if edges {
            row.shrink2(egui::Vec2::X * (side + gap))
        } else {
            row
        };
        // A single-line text field accepts replacement typing and paste.
        // The mouse wheel never scrubs the destination behind a scroll.
        let opening = self.opening;
        // Opening from the timeline or pose column can put the dialog
        // on screen during the same click. egui clears the focus of
        // fields outside that click at the end of the pass.
        self.opening = opening && ui.input(|i| i.pointer.any_released());
        if self.opening {
            ui.ctx().request_repaint();
        }
        let (escape, enter) = ui.input(|i| (i.key_pressed(Key::Escape), i.key_pressed(Key::Enter)));
        let field = wm_ui::text_field("goto-frame-number", &mut self.text)
            .label(&range)
            .show_at(ui, input, theme);
        if escape {
            return Outcome::Cancel;
        }
        let entered = !opening && enter && (field.lost_focus() || field.has_focus());
        if opening || entered && !self.valid() {
            field.request_focus();
            let mut state = egui::TextEdit::load_state(ui.ctx(), field.id).unwrap_or_default();
            state
                .cursor
                .set_char_range(Some(egui::text::CCursorRange::select_all_str(&self.text)));
            state.store(ui.ctx(), field.id);
        }
        for (rect, icon, label, frame) in [
            (start, Icon::FrameFirst, tr!("go-to-start"), 1),
            (end, Icon::FrameLast, tr!("go-to-end"), self.last),
        ] {
            if edges
                && wm_ui::icon_button(("goto-frame-edge", icon), icon, &label)
                    .show_at(ui, rect, theme)
                    .clicked()
            {
                self.text = frame.to_string();
                return Outcome::Ok;
            }
        }
        if !self.valid() {
            ui.colored_label(theme.danger(), tr!("go-to-frame-invalid", last = self.last));
            Outcome::Invalid
        } else if entered {
            Outcome::Ok
        } else {
            Outcome::Open
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canvas::with_test_layers;
    use egui::{Event, Modifiers, RawInput};
    use sue_wm::Facts;

    #[test]
    fn typed_frames_are_one_based_and_never_wrap() {
        assert_eq!(destination("1", 1), Some(0));
        assert_eq!(destination(" 0009 ", 24), Some(8));
        assert_eq!(destination("24", 24), Some(23));
        for bad in ["", "0", "25", "-1", "+2", "1.5", "3+02", "4294967296"] {
            assert_eq!(destination(bad, 24), None, "{bad}");
        }
    }

    #[test]
    fn touching_the_readout_on_a_320_point_phone_opens_the_frame_dialog() {
        with_test_layers(vec![], |paint, cx, _| {
            let picture = paint.picture().unwrap();
            let create = anim::new_timeline(&cx.world.arena, picture, 12, 36);
            assert!(SuePaint::apply(cx, create));
            paint.go_to_frame(&cx.world.arena, 11);
            let depth = cx.history.depth();
            let ctx = egui::Context::default();
            let theme = cx.theme;
            theme.apply(&ctx, None, None);
            let bar = Rect::from_min_size(pos2(16., 26.), vec2(288., 48.));
            let pos = bar.right_center() - vec2(42., 0.);
            let press = |pressed| Event::PointerButton {
                pos,
                pressed,
                button: egui::PointerButton::Primary,
                modifiers: Modifiers::NONE,
            };
            for events in [
                vec![],
                vec![Event::PointerMoved(pos)],
                vec![press(true)],
                vec![press(false)],
            ] {
                let input = RawInput {
                    screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(320., 568.))),
                    events,
                    ..RawInput::default()
                };
                ctx.run_ui(input, |ui| {
                    Density::Touch.scope(ui, |ui| paint.timeline_bar(ui, bar, cx, theme));
                    paint.dialog_ui(ui.ctx(), cx, theme);
                })
                .drop_without_applying_deltas();
            }
            let Some(Dialog::Anim(dialog)) = &paint.dialog else {
                panic!("Go to Frame")
            };
            let AnimDialog::GoToFrame(form) = dialog.as_ref() else {
                panic!("Go to Frame")
            };
            assert_eq!((form.text.as_str(), form.last), ("12", 36));
            // A single tap must suffice. Send typing without clicking the
            // field a second time, just as a keyboard case on a tablet does.
            for events in [
                vec![],
                vec![],
                vec![
                    Event::Text("3".into()),
                    Event::Key {
                        key: Key::Enter,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: Modifiers::NONE,
                    },
                ],
            ] {
                let input = RawInput {
                    screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(320., 568.))),
                    events,
                    ..RawInput::default()
                };
                ctx.run_ui(input, |ui| paint.dialog_ui(ui.ctx(), cx, theme))
                    .drop_without_applying_deltas();
            }
            assert!(paint.dialog.is_none());
            assert_eq!(paint.doc().unwrap().frame, 2);
            assert_eq!(cx.history.depth(), depth);
        });
    }

    #[test]
    fn goto_requires_a_timeline_and_reveals_a_panned_frame_without_an_edit() {
        with_test_layers(vec![], |paint, cx, _| {
            assert!(!paint.state("anim.goto", &Facts::of(cx)).enabled);
            paint.run("anim.goto", cx);
            assert!(paint.dialog.is_none());
            let picture = paint.picture().unwrap();
            let create = anim::new_timeline(&cx.world.arena, picture, 12, 36);
            assert!(SuePaint::apply(cx, create));
            assert!(paint.state("anim.goto", &Facts::of(cx)).enabled);
            let depth = cx.history.depth();
            paint.go_to_frame(&cx.world.arena, 35);
            let view = &mut paint.timeline_view;
            view.settle(35, 36, 150., 10., 200., 200.);
            view.pan(300., 10.);
            view.settle(35, 36, 150., 10., 200., 200.);
            assert!(view.first + 15. < 35.);
            paint.run("anim.goto", cx);
            let dialog = paint.dialog.take().unwrap();
            paint.dialog_ok(cx, dialog);
            assert_eq!(paint.doc().unwrap().frame, 35);
            let view = &mut paint.timeline_view;
            view.settle(35, 36, 150., 10., 200., 200.);
            assert!(view.first + 15. > 35.);
            assert_eq!(cx.history.depth(), depth);
        });
    }

    #[test]
    fn typed_destination_replaces_the_selection_enter_seeks_and_escape_cancels() {
        with_test_layers(vec![], |paint, cx, _| {
            let picture = paint.picture().unwrap();
            let create = anim::new_timeline(&cx.world.arena, picture, 12, 36);
            assert!(SuePaint::apply(cx, create));
            let depth = cx.history.depth();
            let ctx = egui::Context::default();
            let theme = cx.theme;
            theme.apply(&ctx, None, None);
            let draw = |paint: &mut SuePaint, cx: &mut sue_wm::AppletContext<'_>, events| {
                let input = RawInput {
                    screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(320., 568.))),
                    events,
                    ..RawInput::default()
                };
                ctx.run_ui(input, |ui| paint.dialog_ui(ui.ctx(), cx, theme))
                    .drop_without_applying_deltas();
            };
            let key = |key, pressed| Event::Key {
                key,
                pressed,
                physical_key: None,
                repeat: false,
                modifiers: Modifiers::NONE,
            };
            paint.run("anim.goto", cx);
            draw(paint, cx, vec![]);
            draw(paint, cx, vec![]);
            draw(
                paint,
                cx,
                vec![Event::Text("37".into()), key(Key::Enter, true)],
            );
            assert!(paint.dialog.is_some());
            assert_eq!(paint.doc().unwrap().frame, 0);
            draw(paint, cx, vec![key(Key::Enter, false)]);
            draw(
                paint,
                cx,
                vec![Event::Text("17".into()), key(Key::Enter, true)],
            );
            assert!(paint.dialog.is_none());
            assert_eq!(paint.doc().unwrap().frame, 16);
            paint.run("anim.goto", cx);
            draw(paint, cx, vec![key(Key::Enter, false)]);
            draw(
                paint,
                cx,
                vec![Event::Text("2".into()), key(Key::Escape, true)],
            );
            assert!(paint.dialog.is_none());
            assert_eq!(paint.doc().unwrap().frame, 16);
            assert_eq!(cx.history.depth(), depth);
        });
    }
}
