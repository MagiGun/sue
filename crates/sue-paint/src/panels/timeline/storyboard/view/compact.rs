//! On small screens a single row switches the storyboard workspace.
//! Keep panel navigation available while editing timing and sound.
use super::{Form, button, caption};
use egui::{Align, Layout, Ui, vec2};
use sue_core::Arena;
use sue_wm::{Theme, icons::Icon, ui as wm};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Page {
    #[default]
    View,
    Panel,
    Timing,
    Export,
}

impl Page {
    const ALL: [Self; 4] = [Self::View, Self::Panel, Self::Timing, Self::Export];
}

pub(super) fn needed(ui: &Ui, theme: &Theme) -> bool {
    let unit = theme.space(wm::Space::P48);
    ui.available_width() < unit * 13. || ui.ctx().content_rect().height() < unit * 14.
}

impl Form {
    pub(super) fn compact(&mut self, ui: &mut Ui, theme: &Theme, arena: &Arena, now: f64) {
        if self.board.panels.is_empty() {
            self.cache.page = Page::Panel;
            self.toolbar(ui, theme, arena);
            if self.board.panels.is_empty() {
                caption(ui, theme, &tr!("board-empty"));
            }
            return;
        }
        self.transport_keys(ui, now);
        if self.playing.is_some() {
            self.cache.page = Page::View;
        }
        let tabs = [
            tr!("view"),
            tr!("board-tab-panel"),
            tr!("board-tab-short-time"),
            tr!("export"),
        ];
        if let Some(index) = wm::segmented("board-pages", &tabs, Some(self.cache.page as usize))
            .full_width()
            .show(ui, theme)
            .picked
        {
            self.cache.page = Page::ALL[index];
            if self.cache.page != Page::View {
                self.playing = None;
            }
        }
        self.panel_navigation(ui, theme);
        match self.cache.page {
            Page::View => {
                if ui.available_width() >= theme.space(wm::Space::P48) * 12. {
                    ui.columns(2, |cols| {
                        self.playback_row(&mut cols[1], theme, now);
                        self.large(&mut cols[0], theme, arena);
                    });
                } else {
                    self.playback_row(ui, theme, now);
                    self.large(ui, theme, arena);
                }
                self.strip(ui, theme, arena);
                ui.horizontal_wrapped(|ui| self.switches(ui, theme));
            }
            Page::Panel => {
                self.timing = false;
                ui.horizontal_wrapped(|ui| self.manage(ui, theme, arena));
                if !self.board.panels.is_empty() {
                    self.edit_fields(ui, theme);
                    if button(ui, theme, "board-go", &tr!("board-jump"), true) {
                        self.finish = super::Finish::Jump;
                    }
                }
            }
            Page::Timing => {
                self.timing = true;
                self.edit_fields(ui, theme);
            }
            Page::Export => {
                self.clock(ui, theme);
                ui.horizontal_wrapped(|ui| self.switches(ui, theme));
                self.actions(ui, theme);
                caption(ui, theme, &tr!("board-note"));
            }
        }
    }

    fn panel_navigation(&mut self, ui: &mut Ui, theme: &Theme) {
        let count = self.board.panels.len();
        let side = wm::Density::of(ui).icon_button();
        let prev = tr!("board-previous-panel");
        let next = tr!("board-next-panel");
        ui.horizontal(|ui| {
            let response = wm::icon_button("board-prev", Icon::ChevronLeft, &prev)
                .enabled(self.selected > 0)
                .show(ui, theme);
            if wm::tooltip(response, &wm::Tip::new(&prev), theme).clicked() {
                self.select(self.selected - 1);
            }
            let w = (ui.available_width() - side - ui.spacing().item_spacing.x).max(1.);
            ui.allocate_ui_with_layout(vec2(w, side), Layout::left_to_right(Align::Center), |ui| {
                let title = &self.board.panels[self.selected].title;
                let name = format!("{} / {}    {}", self.selected + 1, count, title.trim());
                ui.add(egui::Label::new(&name).truncate())
                    .on_hover_text(&name);
            });
            let response = wm::icon_button("board-next", Icon::ChevronRight, &next)
                .enabled(self.selected + 1 < count)
                .show(ui, theme);
            if wm::tooltip(response, &wm::Tip::new(&next), theme).clicked() {
                self.select(self.selected + 1);
            }
        });
    }

    fn playback_row(&mut self, ui: &mut Ui, theme: &Theme, now: f64) {
        ui.horizontal_wrapped(|ui| self.play_controls(ui, theme, now));
        self.scrub(ui, theme);
        self.clock(ui, theme);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{anim, canvas::with_test_layers, studio::SuePaint};
    use egui::{Pos2, Rect};

    #[test]
    fn compact_sections_keep_the_selected_panel_and_fit_in_the_window() {
        with_test_layers(vec![], |paint, cx, _| {
            let picture = paint.picture().unwrap();
            let timeline = anim::new_timeline(&cx.world.arena, picture, 24, 32);
            assert!(SuePaint::apply(cx, timeline));
            let mut board = anim::storyboard::Board::open(&cx.world.arena, picture).unwrap();
            for (name, first) in [
                ("Establishing shot", 0),
                ("An incoming train at the far end of the platform", 12),
            ] {
                board
                    .add(board.active(), first, first + 11, name.to_owned())
                    .unwrap();
            }
            board.panels[1].overlap = 3;
            let panels = board.panels.clone();
            let mut form = Form {
                board,
                range: [0, 0],
                selected: 1,
                local: 1,
                playing: None,
                sound: true,
                has_sound: true,
                timing: false,
                preview: Default::default(),
                cache: Default::default(),
                finish: super::super::Finish::Keep,
                error: None,
            };
            for (w, h) in [(288., 600.), (372., 764.), (766., 360.)] {
                let ctx = egui::Context::default();
                cx.theme.apply(&ctx, None, None);
                for page in Page::ALL {
                    form.cache.page = page;
                    for _ in 0..2 {
                        let input = egui::RawInput {
                            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(w, h))),
                            ..Default::default()
                        };
                        ctx.run_ui(input, |ui| {
                            wm::Density::Touch.scope(ui, |ui| {
                                assert!(needed(ui, cx.theme));
                                assert!(!form.ui(ui, cx.theme, &cx.world.arena));
                                assert!(
                                    ui.min_rect().width() <= w + 1.,
                                    "{page:?} at {w}: {:?}",
                                    ui.min_rect()
                                );
                            });
                        })
                        .drop_without_applying_deltas();
                    }
                    assert_eq!(form.cache.page, page);
                    assert_eq!((form.selected, form.local), (1, 1));
                    assert_eq!(form.board.panels, panels);
                }
            }
        });
    }
}
