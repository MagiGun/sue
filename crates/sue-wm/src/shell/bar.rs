//! The top bar: the Sue button and the menus of the page (on Sue START,
//! the Sue button and, on touch screens, the current section).

use egui::{Align, Align2, Id, Layout, Rect, Sense, Ui, UiBuilder, Vec2, pos2};
use sue_platform::time::Instant;

use super::{Shell, ShellIo, split};
use crate::ui::{Density, TextRole, hairline_width, snap_line, snap_rect};
use crate::{AppletId, ItemState, LayoutSolution, Theme};

impl Shell {
    /// The top bar: the Sue button and its menu, then the page's menus (or
    /// the launcher's section name on touch screens).
    #[allow(clippy::too_many_arguments, reason = "the bar and what is in it")]
    pub(super) fn bar_ui(
        &mut self,
        root: &mut Ui,
        layout: &LayoutSolution,
        page: Option<&AppletId>,
        io: &mut ShellIo<'_>,
        theme: &Theme,
        now: Instant,
        dt: f32,
    ) {
        let painter = root.painter().clone();
        painter.rect_filled(layout.bar, 0.0, theme.panel);
        painter.hline(
            layout.bar.x_range(),
            snap_line(layout.bar.bottom() - hairline_width() / 2.0),
            theme.hairline(),
        );

        // The Sue button uses the current app icon, or text without a GPU.
        let button = layout.sue_button;
        let response = root
            .interact(button, Id::unique("sue-button"), Sense::click())
            .on_hover_text(tr!("sue-hub-every-studio-tool-files"));
        let open = self.sue_menu.is_open();
        // A square as tall as the bar, flat like the menu titles beside
        // it, over the bar's hairline.
        let face = snap_rect(Rect::from_min_max(
            button.min,
            pos2(button.right(), button.bottom() - hairline_width()),
        ));
        if open || response.hovered() {
            painter.rect_filled(face, 0.0, if open { theme.active } else { theme.hover });
        }
        let side = if page.is_none() && self.form_factor() != sue_platform::FormFactor::Desktop {
            30.
        } else {
            Density::of(root).icon()
        }
        .min(face.height());
        let mark = snap_rect(Rect::from_center_size(face.center(), Vec2::splat(side)));
        if !crate::brand::AppIcon::from_rice(&io.world.rice).paint(
            &painter,
            &mut *io.textures,
            mark,
        ) {
            painter.text(
                face.center(),
                Align2::CENTER_CENTER,
                "Sue",
                theme.text_font(TextRole::Caption),
                theme.text,
            );
        }
        if response.clicked() && !open {
            self.build_sue_menu(io);
            if let Some(palette) = self.palette.as_mut() {
                palette.close();
            }
        }
        let picked = {
            let runs = &self.sue_runs;
            let state = |command: &str| {
                command
                    .strip_prefix("sue:")
                    .and_then(|index| index.parse::<usize>().ok())
                    .and_then(|index| runs.get(index))
                    .map_or(ItemState::off(), |(_, checked)| {
                        if *checked {
                            ItemState::check(true)
                        } else {
                            ItemState::on()
                        }
                    })
            };
            self.sue_menu.dropdown(
                root,
                button,
                response.clicked(),
                &self.sue_items,
                &state,
                theme,
            )
        };
        if let Some(command) = picked {
            self.run_sue_item(&command, io, now);
        }

        // Phones and tablets use the space beside the app menu for the section title.
        if let Some(id) = page {
            let view = self.view(now, dt);
            let mut bar = root.new_child(
                UiBuilder::new()
                    .max_rect(layout.menus)
                    .id_salt(("sue-bar", id.as_str()))
                    .style(root.ctx().global_style())
                    .layout(Layout::left_to_right(Align::Center)),
            );
            bar.set_clip_rect(layout.menus);
            let _language = sue_lang::scope(&crate::applet_language(&io.world.rice, id));
            let (applets, mut cx) = split(io, theme, view);
            if let Some(applet) = applets.get_mut(id) {
                applet.bar_ui(&mut bar, &mut cx);
            }
        } else {
            self.start_touch_header(root, layout.menus, io, theme, now);
        }
    }
}
