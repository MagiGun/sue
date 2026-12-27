//! Dock the actual timeline beside a narrow Studio drawing. Keep both
//! regions usable so seeing a cel does not require closing its timeline.

use super::{KeyBar, Rect, Sheet, TARGET, Touch};
use crate::{dock::Palette, studio::SuePaint};
use egui::{Ui, UiBuilder};
use sue_wm::{AppletContext, Theme, ui::Density};

impl Touch {
    pub(crate) fn can_dock_timing(&self) -> bool {
        self.handheld && self.strip.timing
    }
    pub(crate) fn timing_docked(&self) -> bool {
        self.can_dock_timing() && self.timeline_open && !self.fullscreen
    }

    /// The shortcuts already reserve space above or beside the picture.
    /// Very small screens still have the full sheet as a fallback.
    pub(super) fn time_room(&self, canvas: &mut Rect, column: &mut Rect) -> Option<Rect> {
        if !self.timing_docked() || self.bar != KeyBar::Hidden {
            return None;
        }
        let mut panel = *canvas;
        if canvas.width() >= TARGET * 11. && canvas.width() > canvas.height() * 1.25 {
            let width = (canvas.width() * 0.46).clamp(TARGET * 7., TARGET * 11.);
            panel.min.x = canvas.right() - width;
            canvas.max.x = panel.left();
        } else {
            let maximum = canvas.height() - TARGET * 4.5;
            let height = (canvas.height() * 0.4).clamp(TARGET * 4., TARGET * 8.);
            if maximum < TARGET * 3.5 {
                return None;
            }
            panel.min.x = column.left();
            panel.min.y = canvas.bottom() - height.min(maximum);
            column.max.y = panel.top();
            canvas.max.y = panel.top();
        }
        Some(panel)
    }
}

impl SuePaint {
    pub(super) fn draw_time_room(
        &mut self,
        ui: &mut Ui,
        panel: Rect,
        cx: &mut AppletContext<'_>,
        theme: &Theme,
    ) {
        if self.sheet == Some(Sheet::Timeline) {
            return;
        }
        let mut child = ui.new_child(UiBuilder::new().max_rect(panel).id_salt("handheld-time"));
        child.set_clip_rect(panel.intersect(ui.clip_rect()));
        if self.dialog.is_some()
            || self.sheet.is_some()
            || self.files.dialog_open()
            || self.menubar.is_open()
        {
            child.disable();
        }
        sue_wm::cover::cover(child.ctx(), child.layer_id(), panel);
        self.mark_palette(&child, Palette::Timeline, panel);
        Density::Touch.scope(&mut child, |ui| {
            self.timeline_contents(ui, panel, cx, theme, true)
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mobile::bars::ROW;
    use egui::{pos2, vec2};

    #[test]
    fn the_timeline_leaves_a_working_drawing_and_usable_controls_after_rotation() {
        let mut touch = Touch {
            handheld: true,
            timeline_open: true,
            ..Default::default()
        };
        touch.strip.timing = true;
        for (w, h, side) in [
            (320., 568., false),
            (390., 844., false),
            (568., 320., true),
            (844., 390., true),
            (412., 732., false),
        ] {
            let mut canvas = Rect::from_min_max(pos2(ROW, ROW), pos2(w, h - ROW));
            let mut tools = Rect::from_min_size(pos2(0., ROW), vec2(ROW, canvas.height()));
            let area = canvas.area() + tools.area();
            let timeline = touch.time_room(&mut canvas, &mut tools).unwrap();
            assert_eq!(timeline.top() == canvas.top(), side);
            assert!(timeline.width() >= TARGET * 7. && timeline.height() >= TARGET * 4.);
            assert!(canvas.width() >= TARGET * 4.5 && canvas.height() >= TARGET * 4.5);
            assert!(tools.height() >= TARGET * 4.5);
            assert!(!timeline.shrink(0.01).intersects(canvas));
            assert!(!timeline.shrink(0.01).intersects(tools));
            assert!((canvas.area() + tools.area() + timeline.area() - area).abs() < 0.1);
        }
        touch.fullscreen = true;
        assert!(!touch.timing_docked());
        touch.fullscreen = false;
        touch.strip.timing = false;
        assert!(!touch.timing_docked());
    }
}
