//! Layout shared by both touch modes. Slot width is also the hit area.
//! Allocate from the host's safe rectangle, including the shorter tablet bar.

use egui::{Align2, Rect, Ui, pos2, vec2};
use sue_wm::icons::Icon;
use sue_wm::ui::{self, Density, TextRole};
use sue_wm::{AppletContext, Facts, Theme};

use crate::phone::Sheet;
use crate::studio::SuePaint;

pub(crate) const TARGET: f32 = Density::Touch.icon_button();
pub(crate) const ROW: f32 = TARGET + 8.0;
pub(crate) const GLYPH: f32 = 23.0;
pub(crate) const MAIN: [&str; 4] = ["edit.undo", "edit.redo", "file.save", "touch.finger_draws"];

fn header_slot() -> egui::Id {
    egui::Id::unique("touch-visible-actions")
}

/// If zoom has reduced the safe header to two or three buttons,
/// keep hidden commands in the menu. Simple already has its own
/// Draw with Fingers row in More.
pub(crate) fn extra_commands(ui: &Ui, studio: bool) -> &'static [&'static str] {
    let shown = ui
        .data(|data| data.get_temp::<usize>(header_slot()))
        .unwrap_or(MAIN.len());
    let end = if studio { MAIN.len() } else { MAIN.len() - 1 };
    &MAIN[shown.min(end)..end]
}

pub(crate) const EDIT: [&str; 2] = ["file.place_image", "edit.transform.scale"];

/// Split a bar into equal targets. Keep adjacent controls together on a
/// tablet, with room on either side for the hand holding the device.
pub(crate) fn slot(bar: Rect, count: usize, index: usize) -> Rect {
    let cell = (bar.width() / count as f32).clamp(0.0, 68.0);
    let x = bar.center().x + (index as f32 + 0.5 - count as f32 * 0.5) * cell;
    Rect::from_center_size(
        pos2(x, bar.center().y),
        vec2(cell, TARGET.min(bar.height())),
    )
}

pub(crate) fn band(ui: &Ui, bar: Rect, theme: &Theme) {
    ui.painter().rect_filled(bar, 0.0, theme.panel);
    sue_wm::cover::cover(ui.ctx(), ui.layer_id(), bar);
    ui.painter()
        .hline(bar.x_range(), bar.top(), theme.hairline());
}

pub(crate) fn divider(ui: &Ui, slot: Rect, theme: &Theme) {
    ui.painter().vline(
        slot.left(),
        slot.center().y - 12.0..=slot.center().y + 12.0,
        theme.hairline(),
    );
}

impl SuePaint {
    /// Back, document name where it fits, undo/redo, save and input
    /// mode. Simple puts More in the header when its lower row is too
    /// short for that button. Larger screens get image editing controls.
    pub(crate) fn touch_header(
        &mut self,
        ui: &Ui,
        bar: Rect,
        cx: &AppletContext<'_>,
        theme: &Theme,
        studio: bool,
    ) -> Option<String> {
        let creating = self.new_canvas.category.is_some();
        // The Sue button occupies the first square of the safe header.
        // That square plus the menu width is the exact painting width.
        let overflow = !studio && !crate::simple::shows_bottom_more(bar.width() + bar.height());
        let fit = if studio {
            bar.width() >= 7. * TARGET
        } else {
            bar.width() >= 6. * 50.
        };
        let edit = !studio && bar.width() >= 8. * 46.;
        let reference = !studio && bar.width() >= 9. * 52.;
        let visible = if studio || overflow {
            ((bar.width() / TARGET).floor() as usize)
                .saturating_sub(2)
                .min(MAIN.len())
        } else {
            MAIN.len()
        };
        ui.data_mut(|data| data.insert_temp(header_slot(), visible));
        let count = 1
            + visible
            + usize::from(studio || overflow)
            + usize::from(reference)
            + usize::from(fit)
            + if edit { EDIT.len() } else { 0 };
        let cell = (bar.width() / count as f32).clamp(0.0, ROW);
        let at = |left| {
            Rect::from_center_size(
                pos2(left + cell / 2.0, bar.center().y),
                vec2(
                    cell,
                    if studio {
                        bar.height().min(TARGET)
                    } else {
                        bar.height()
                    },
                ),
            )
        };
        let back = at(bar.left());
        if ui::icon_button("sue-paint-touch-back", Icon::ArrowLeft, &tr!("start-back"))
            .min_icon_size(GLYPH)
            .show_at(ui, back, theme)
            .clicked()
        {
            self.sheet = None;
            if creating {
                self.new_canvas.category = None;
                return None;
            }
            return Some("file.start_page".to_owned());
        }
        let quiet = creating || (!studio && self.side_palette_open(ui));
        let start = if quiet {
            bar.right()
        } else {
            bar.right() - cell * (count - 1) as f32
        };
        let title = Rect::from_min_max(
            pos2(back.right() + 6.0, bar.top()),
            pos2(start - 8.0, bar.bottom()),
        );
        if title.width() > 46.0 {
            let (name, role) = if creating {
                (tr!("start-new-canvas"), TextRole::Heading)
            } else {
                let name = self
                    .picture()
                    .and_then(|id| cx.world.arena.get_by_id(id).ok())
                    .map(|entity| entity.name().to_owned())
                    .unwrap_or_default();
                (name, TextRole::BodyStrong)
            };
            ui.painter().with_clip_rect(title).text(
                title.left_center(),
                Align2::LEFT_CENTER,
                name,
                theme.text_font(role),
                theme.text,
            );
        }
        if quiet {
            return None;
        }
        let mut x = start;
        let mut next = || {
            let rect = at(x);
            x += cell;
            rect
        };
        let facts = Facts::of(cx);
        for command in MAIN
            .into_iter()
            .take(visible)
            .chain(fit.then_some("view.fit"))
            .chain(EDIT.into_iter().filter(|_| edit))
        {
            let rect = next();
            if command == "touch.finger_draws" {
                divider(ui, rect, theme);
            }
            if self.touch_command_button(ui, rect, command, &facts, theme) {
                self.sheet = None;
                return Some(command.to_owned());
            }
        }
        if reference
            && ui::icon_button(
                "sue-paint-simple-reference",
                Icon::PaletteSubView,
                &tr!("simple-reference"),
            )
            .selected(self.sheet == Some(Sheet::Reference))
            .min_icon_size(GLYPH)
            .show_at(ui, next(), theme)
            .clicked()
        {
            self.toggle_sheet(Sheet::Reference);
        }
        if !studio && !overflow {
            return None;
        }
        let end = next();
        if studio {
            let hint = if self.touch.fullscreen {
                tr!("studio-leave-fullscreen")
            } else {
                tr!("studio-fullscreen")
            };
            if ui::icon_button("sue-paint-fullscreen", Icon::Fullscreen, &hint)
                .selected(self.touch.fullscreen)
                .min_icon_size(GLYPH)
                .show_at(ui, end, theme)
                .clicked()
            {
                self.touch.fullscreen = !self.touch.fullscreen;
                self.sheet = None;
            }
        } else if ui::icon_button("sue-paint-simple-more", Icon::More, &tr!("simple-more"))
            .selected(self.sheet == Some(Sheet::More))
            .min_icon_size(GLYPH)
            .show_at(ui, end, theme)
            .clicked()
        {
            self.toggle_sheet(Sheet::More);
        }
        None
    }
}
