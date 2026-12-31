//! A compact presentation of the desktop palette registry. The same
//! command IDs, contents and context menus are used at every width.

use super::{Sheet, search};
use crate::dock::Palette;
use crate::mobile::bars::TARGET;
use crate::studio::SuePaint;
use egui::{Rect, Ui, pos2, vec2};
use sue_wm::{AppletContext, Theme, dock::DockPanel, icons::Icon, ui};

impl SuePaint {
    /// Include closed palettes, even when a saved layout has no slot
    /// for one. Tapping on a roomy screen reveals its actual dock tab.
    pub(super) fn palette_browser(&mut self, ui: &mut Ui, theme: &Theme) {
        let query = search::query(ui, theme, Sheet::Palettes);
        let mut chosen = None;
        let mut any = false;
        for visible in [true, false] {
            let mut header = false;
            for &panel in Palette::all() {
                let name = panel.title();
                let in_workspace = panel.shown(&self.panels) && self.dock.has(panel);
                if in_workspace != visible || !search::matches(&query, &name) {
                    continue;
                }
                if !header {
                    let title = if visible {
                        tr!("studio-in-workspace")
                    } else {
                        tr!("studio-hidden-palettes")
                    };
                    ui::heading(ui, &title, theme);
                    header = true;
                }
                let hit = ui::list_row(("studio-palette", panel), &name)
                    .icon(panel.symbol())
                    .show(ui, theme)
                    .response;
                if hit.clicked() {
                    chosen = Some(panel);
                }
                any = true;
            }
        }
        if !any {
            ui.label(tr!("phone-no-command"));
        }
        if let Some(panel) = chosen {
            self.sheet = None;
            self.show_palette(panel);
            ui.ctx().request_repaint();
        }
    }

    pub(super) fn mobile_desktop_palette(
        &mut self,
        ui: &mut Ui,
        body: Rect,
        panel: Palette,
        cx: &mut AppletContext<'_>,
        theme: &Theme,
    ) {
        let mut header = body;
        header.max.y = header.top() + TARGET;
        let mut back = header;
        back.max.x = header.right() - TARGET - 4.;
        let menu = Rect::from_min_size(
            pos2(header.right() - TARGET, header.top()),
            vec2(TARGET, TARGET),
        );
        // In Simple Mode these were opened from the timeline.
        let (from, name) =
            if self.bare && matches!(panel, Palette::Mixer | Palette::Nodes | Palette::Cuts) {
                (Sheet::Timeline, tr!("timeline"))
            } else {
                (Sheet::Palettes, tr!("studio-all-palettes"))
            };
        if ui::button("phone-back-to-panels", &name)
            .ghost()
            .icon(Icon::ArrowLeft)
            .show_at(ui, back, theme)
            .clicked()
        {
            self.sheet = Some(from);
            self.dock.menu = None;
        }
        let mut content = Rect::from_min_max(
            header.left_bottom() + egui::Vec2::Y * theme.space(ui::Space::P4),
            body.max,
        );
        if content.is_positive() {
            if matches!(panel, Palette::CommandBar) {
                content.max.y = content.bottom().min(content.top() + TARGET + 4.);
            }
            // Use the same widget and local state as a headed dock tab.
            // Giving a complex palette its own scroll viewport also keeps
            // the timeline and navigator usable on a split screen.
            let mut host = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(content)
                    .id_salt(("touch-studio-palette", panel)),
            );
            host.set_clip_rect(content.intersect(ui.clip_rect()));
            let min_width = match panel {
                Palette::Timeline => 520.,
                Palette::Material => 340.,
                _ => 0.,
            };
            if content.width() < min_width {
                egui::ScrollArea::horizontal()
                    .id_salt(("studio-wide", panel))
                    .auto_shrink([false, false])
                    .show(&mut host, |ui| {
                        let (_, area) =
                            ui.allocate_space(vec2(min_width, (content.height() - 12.).max(1.)));
                        self.draw_palette(ui, panel, area, true, cx, theme);
                    });
            } else {
                self.draw_palette(&mut host, panel, content, true, cx, theme);
            }
            self.mark_palette(ui, panel, content);
        }
        self.palette_menu_at(ui, panel, menu, body, cx, theme);
        if self.dialog.is_some() || self.files.dialog_open() {
            self.sheet = None;
        }
    }
}
