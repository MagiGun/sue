//! Studio on a touch screen shares the desktop menu, workspace, panel
//! widgets, layout history and document windows. Only the room for the
//! dock and the touch shortcuts around it are decided here.

use super::{KeyBar, Touch};
use crate::mobile::bars::{GLYPH, TARGET};
use crate::phone::Sheet;
use crate::studio::SuePaint;
use egui::{Rect, Ui, pos2, vec2};
use sue_wm::{AppletContext, Facts, Theme, icons::Icon, ui};

impl Touch {
    /// Use actual available points. A tablet in split view can be smaller
    /// than a phone in landscape, and an external display much larger.
    pub(crate) fn use_docks(&self, room: Rect) -> bool {
        self.docks
            .unwrap_or(room.width() >= 720. && room.height() >= 520.)
    }
}

impl SuePaint {
    /// A deliberate layout command should be visible immediately on
    /// a phone. It is still possible to switch back to Auto at any time.
    pub(crate) fn reveal_desktop_layout(&mut self) {
        if self.touch.handheld {
            self.touch.docks = Some(true);
            self.touch.handheld = false;
            self.touch.fullscreen = false;
            self.touch.hide_keys();
            self.sheet = None;
            self.menubar.close();
        } else if self
            .laid_for
            .is_some_and(|f| f != sue_platform::FormFactor::Desktop)
        {
            self.touch.fullscreen = false;
        }
    }

    pub(crate) fn desktop_menus(
        &mut self,
        ui: &mut Ui,
        area: Rect,
        cx: &mut AppletContext<'_>,
        theme: &Theme,
    ) {
        if self.menus_hidden || area.width() < 1. {
            return;
        }
        let mut bar = std::mem::take(&mut self.menubar);
        let picked = {
            let facts = Facts::of(cx);
            let state = |command: &str| self.state(command, &facts);
            bar.ui(ui, area, &self.menus, &state, theme)
        };
        self.menubar = bar;
        if let Some(command) = picked {
            self.run(&command, cx);
        }
    }

    /// Show every menu title when they fit. At split widths, use the
    /// searchable menu tree instead of painting titles behind buttons.
    pub(super) fn workspace_header(
        &mut self,
        ui: &mut Ui,
        bar: Rect,
        cx: &mut AppletContext<'_>,
        theme: &Theme,
    ) {
        let width: f32 = self
            .menus
            .iter()
            .map(|m| {
                let font = theme.text_font(ui::TextRole::Body);
                ui.painter()
                    .layout_no_wrap(m.title.clone(), font, theme.text)
                    .size()
                    .x
                    .ceil()
                    + 16.
            })
            .sum();
        let shown = !self.menus_hidden && width + 10. * TARGET <= bar.width();
        let cell = (bar.width() / 4.).clamp(0., TARGET);
        let button = |n: usize| {
            Rect::from_center_size(
                pos2(bar.right() - cell * (n as f32 + 0.5), bar.center().y),
                vec2(cell, bar.height().min(TARGET)),
            )
        };
        let menu = Rect::from_center_size(
            pos2(bar.left() + cell / 2., bar.center().y),
            button(0).size(),
        );
        if ui::icon_button("studio-open-menu", Icon::Menu, &tr!("menus-2"))
            .selected(self.sheet == Some(Sheet::Menu))
            .min_icon_size(GLYPH)
            .show_at(ui, menu, theme)
            .clicked()
        {
            self.menubar.close();
            self.toggle_sheet(Sheet::Menu);
        }
        let mut region = bar;
        region.min.x = menu.right();
        let room = region.width() - if shown { width } else { 0. };
        let fit = (room / TARGET).floor() as usize;
        if ui::icon_button("studio-keyboard", Icon::Keyboard, &tr!("edge-key-bar"))
            .selected(self.touch.bar != KeyBar::Hidden)
            .min_icon_size(GLYPH)
            .show_at(ui, button(0), theme)
            .clicked()
        {
            if self.touch.bar == KeyBar::Hidden {
                self.touch.bar = KeyBar::Peek;
            } else {
                self.touch.hide_keys();
            }
            self.sheet = None;
        }
        let hint = if self.touch.fullscreen {
            tr!("studio-leave-fullscreen")
        } else {
            tr!("studio-fullscreen")
        };
        if ui::icon_button("studio-focus", Icon::Fullscreen, &hint)
            .selected(self.touch.fullscreen)
            .min_icon_size(GLYPH)
            .show_at(ui, button(1), theme)
            .clicked()
        {
            self.touch.fullscreen = !self.touch.fullscreen;
            self.sheet = None;
        }
        if ui::icon_button(
            "studio-palettes",
            Icon::LayoutStyle,
            &tr!("studio-all-palettes"),
        )
        .selected(self.sheet == Some(Sheet::Palettes))
        .min_icon_size(GLYPH)
        .show_at(ui, button(2), theme)
        .clicked()
        {
            self.menubar.close();
            self.toggle_sheet(Sheet::Palettes);
        }
        let mut count = 3;
        // Even a 320 point phone fits Undo and Redo. Keep both at the
        // left of the command group before adding less frequent actions.
        if fit >= 7 {
            self.color_swatch(ui, button(count), theme);
            count += 1;
        }
        let mut action = None;
        let facts = Facts::of(cx);
        for name in [
            (fit >= 6).then_some("touch.finger_draws"),
            (fit >= 9).then_some("file.timelapse.record"),
            (fit >= 8).then_some("file.save"),
            (fit >= 5).then_some("edit.redo"),
            (fit >= 4).then_some("edit.undo"),
        ]
        .into_iter()
        .flatten()
        {
            if self.touch_command_button(ui, button(count), name, &facts, theme) {
                action = Some(name.to_owned());
            }
            count += 1;
        }
        if let Some(action) = action {
            self.run(&action, cx);
        }
        if shown {
            region.max.x = button(count - 1).left();
            self.desktop_menus(ui, region, cx, theme);
        } else {
            self.menubar.close();
            if fit > count && !self.menus_hidden {
                let label = self
                    .picture()
                    .and_then(|p| cx.world.arena.get_by_id(p).ok())
                    .map(|e| e.name())
                    .unwrap_or_default();
                let inset =
                    egui::Vec2::X * (theme.space(ui::Space::P4) + theme.space(ui::Space::P2));
                let title =
                    Rect::from_min_max(region.min + inset, button(count - 1).left_bottom() - inset);
                ui.painter().with_clip_rect(title).text(
                    title.left_center(),
                    egui::Align2::LEFT_CENTER,
                    label,
                    theme.text_font(ui::TextRole::BodyStrong),
                    theme.text,
                );
            }
        }
    }

    pub(super) fn workspace_body(
        &mut self,
        ui: &mut Ui,
        full: Rect,
        cx: &mut AppletContext<'_>,
        theme: &Theme,
    ) {
        let mut run = None;
        let mut area = full;
        let strip = self.key_strip(full);
        if let Some(keys) = strip {
            area.max.y = keys.top();
        } else if self.touch.bar != KeyBar::Hidden {
            let width = Self::key_grid(ui, full, theme).width;
            match self.touch.edge {
                super::Edge::Left => area.min.x += width,
                super::Edge::Right => area.max.x -= width,
            }
        }
        self.bare = self.touch.fullscreen;
        if self.bare {
            self.canvas_area(ui, area, cx, theme);
        } else {
            ui::Density::desktop_workspace(ui, |ui| self.body(ui, area, cx, theme));
        }
        self.bare = false;
        if let Some(strip) = strip {
            self.key_strip_ui(ui, strip, cx, theme, &mut run);
        } else {
            self.key_bar_body(ui, full, cx, theme, &mut run);
        }
        if self.sheet.is_none() && !self.touch_popup() && full.width() >= 540. {
            self.edge_swipes(ui, full, theme);
        }
        if let Some(sheet) = self.sheet {
            self.phone_sheet(ui, area, sheet, cx, theme, &mut run);
        }
        if let Some(command) = run {
            self.run(&command, cx);
        }
    }

    pub(super) fn studio_layout_choices(&mut self, ui: &mut Ui, theme: &Theme) {
        if ui::list_row("touch-browse-panels", &tr!("studio-all-palettes"))
            .icon(Icon::LayoutStyle)
            .show(ui, theme)
            .response
            .clicked()
        {
            self.sheet = Some(Sheet::Palettes);
        }
        ui::heading(ui, &tr!("studio-on-screen"), theme);
        let labels = [
            tr!("studio-layout-auto"),
            tr!("studio-layout-desktop"),
            tr!("studio-layout-compact"),
        ];
        let choices = [None, Some(true), Some(false)];
        let selected = choices.iter().position(|c| *c == self.touch.docks);
        let row = ui::segmented("touch-layout-choice", &labels, selected)
            .full_width()
            .show(ui, theme);
        if let Some(choice) = row.picked {
            self.touch.docks = choices[choice];
            self.sheet = None;
            self.touch.hide_keys();
            self.menubar.close();
            ui.ctx().request_repaint();
        }
        ui::divider(ui, theme);
    }
}
