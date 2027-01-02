//! The canvas: tabs of open pictures, the turned and zoomed view, every
//! tool's gesture under the pointer or pen, the overlays (selection,
//! shape previews, brush outline, grids) and the status strip below.
//!
//! Pointer input is read as egui's raw event stream, in order, so a fast
//! stroke keeps every sample between frames and a pen's pressure arrives
//! with it (from touch events that carry force).
//!
//! The chrome around the view (the tab strip, the status strip, the
//! scroll bars, canvases in windows of their own and pictures dropped on
//! the canvas) is drawn by `tabs.rs`, `status.rs`, `view.rs` and
//! `window.rs`; what they keep between frames is [`Chrome`].

use egui::{Id, Key, Rect, Sense, Ui, pos2};
use sue_model::picture;
use sue_wm::ui::Density;
use sue_wm::{AppletContext, Theme};

use crate::panels::child;
use crate::studio::SuePaint;
use crate::tools::Tool;
use view::{SCROLLBAR, scrollbar};

pub(crate) use window::Chrome;

mod camera_frame;
pub(crate) mod crisp;
pub(crate) mod endless;
pub(crate) mod engine;
pub(crate) mod fill;
#[cfg(test)]
pub(crate) use fill::tests::with_layers as with_test_layers;
mod frame_cut;
pub(crate) mod gpu;
mod input;
pub(crate) mod large;
mod lay;
pub(crate) mod lines;
pub(crate) mod marks;
mod overlays;
mod pick;
mod place;
mod pose_drop;
pub(crate) mod puppet;
pub(crate) mod shape;
pub(crate) use shape::FigureDraft;
pub(crate) use status::ENDLESS_STEP;
pub(crate) use tools::three::PoseControls;
pub(crate) mod stage;
mod status;
mod tabs;
mod tools;
pub(crate) mod view;
mod window;

/// What surrounds the view in the canvas column.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Column {
    /// Sue Paint's own column: the tab strip over the view.
    Main,
    /// A canvas in a window of its own: no tabs, the window's title names
    /// it.
    Window,
}

impl SuePaint {
    /// On a phone the Layers sheet is drawn after the canvas. Until
    /// the list has seen its dismissal, it owns Enter and Escape.
    pub(crate) fn draft_keys(&mut self, ui: &Ui, size: [u32; 2], cx: &mut AppletContext<'_>) {
        if self.layer_palette.blend_was_open {
            return;
        }
        let (enter, escape) = ui.input(|input| {
            (
                input.key_pressed(Key::Enter),
                input.key_pressed(Key::Escape),
            )
        });
        if self.polyline_for == Some((Tool::Frame, 1)) {
            if self.frame_cut_ready(ui.ctx()) {
                if escape {
                    self.cancel_frame_cut();
                } else if enter && self.polyline.len() >= 2 {
                    self.finish_corners(self.select_op, cx);
                }
            }
        } else if !self.polyline.is_empty() {
            // The corners belong to the sub tool that started them.
            let owner = self.polyline_for.unwrap_or((Tool::Select, 3));
            let now = (self.toolbox.tool(), self.toolbox.current().mode);
            let least = if owner.0 == Tool::Figure { 2 } else { 3 };
            if enter && self.polyline.len() >= least {
                self.finish_corners(self.select_op, cx);
            } else if escape || now != owner {
                self.polyline.clear();
                self.polyline_for = None;
            }
        }
        if let Some(bend) = &self.figure_draft.bend {
            // A Curve waiting for its bend: Esc, another sub tool, or
            // another picture drops it.
            let now = (self.toolbox.tool(), self.toolbox.current().mode);
            let elsewhere = self.picture() != Some(bend.picture);
            if escape || elsewhere || now != (Tool::Figure, crate::tools::CURVE) {
                self.figure_draft.bend = None;
            }
        }
        if let Some(turn) = &self.select_turn {
            // Cancel an unfinished rotation on Esc or leaving its tool or page.
            let now = (self.toolbox.tool(), self.toolbox.current().mode);
            if escape
                || self.picture() != Some(turn.picture)
                || now != (turn.sub.tool, turn.sub.mode)
            {
                self.select_turn = None;
            } else if enter {
                self.fix_select_turn(None, size, cx);
            }
        }
        if !self.curve_points.is_empty() {
            // Enter lays the curve ruler, Esc drops it.
            if enter {
                self.finish_curve(cx);
            } else if escape || self.toolbox.tool() != Tool::Ruler {
                self.curve_points.clear();
            }
        }
    }

    /// The canvas column: tabs, view and status strip.
    pub(crate) fn canvas_area(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        cx: &mut AppletContext<'_>,
        theme: &Theme,
    ) {
        self.keep_windows(cx);
        // While the studio comes in or goes out, the tabs and the status
        // strip slide off with the panels and the view takes their room.
        // Simple Mode shows the canvas bare: no tabs, no status strip.
        let chrome = if self.bare { 0.0 } else { chrome_height(ui) };
        let slide = self.hide * chrome;
        // With one view the title already names the picture. Keep the
        // clean mark current even in Simple Mode and detached views.
        for index in 0..self.docs.len() {
            self.modified(index);
        }
        let show_tabs = !self.bare && self.docs.len() > 1;
        let tabs = if show_tabs {
            Rect::from_min_max(
                pos2(rect.left(), rect.top() - slide),
                pos2(rect.right(), rect.top() - slide + chrome),
            )
        } else {
            Rect::NOTHING
        };
        self.take_drops(ui, tabs, cx);
        if show_tabs {
            self.tabs(ui, tabs, cx, theme);
            place::drop_hint(ui, tabs, true, theme);
        }
        let below = if show_tabs {
            Rect::from_min_max(pos2(rect.left(), tabs.bottom()), rect.max)
        } else {
            rect
        };
        match self.column_doc() {
            Some(index) if index != self.active => {
                // The current canvas is in a window of its own: the column
                // shows the one it showed last, which a press makes
                // current again.
                self.column_for(index, ui, below, slide, cx, theme);
            }
            Some(_) => self.canvas_column(ui, below, slide, Column::Main, cx, theme),
            None => {
                let status = status_rect(below, chrome, slide);
                let viewport = Rect::from_min_max(below.min, pos2(below.right(), status.top()));
                ui.painter()
                    .rect_filled(viewport, egui::CornerRadius::ZERO, theme.void);
                if self.docs.is_empty() {
                    self.viewport = viewport;
                    self.empty_canvas(ui, viewport, cx, theme);
                } else {
                    self.all_in_windows(ui, viewport, cx, theme);
                }
                if !self.bare {
                    self.status_strip(ui, status, None, Column::Main, cx, theme);
                }
            }
        }
        self.keep_window_viewport();
    }

    /// The view of the current canvas in `rect` with the status strip
    /// under it (`slide` points of it below `rect` while the studio comes
    /// in) and the scroll bars, in Sue Paint's column or in a window of
    /// its own.
    fn canvas_column(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        slide: f32,
        column: Column,
        cx: &mut AppletContext<'_>,
        theme: &Theme,
    ) {
        let chrome = if self.bare { 0.0 } else { chrome_height(ui) };
        let status = status_rect(rect, chrome, slide);
        let bars = self.scroll_bars && !self.bare;
        let scroll = if bars { SCROLLBAR } else { 0.0 };
        let mut viewport = Rect::from_min_max(rect.min, pos2(rect.right() - scroll, status.top()));
        if column == Column::Main && self.tiled && self.main_docs().len() > 1 {
            viewport = self.tile_others(ui, viewport, cx, theme);
        }
        // The Page Manager fills the canvas area, or a column of it (in
        // Sue Paint's column; a canvas window shows its canvas alone).
        let viewport = if column == Column::Main {
            let Some(viewport) = self.page_manager_area(ui, viewport, cx, theme) else {
                if !self.bare {
                    self.status_strip(ui, status, None, column, cx, theme);
                }
                return;
            };
            viewport
        } else {
            viewport
        };
        let viewport = self.touch_room(ui, viewport, cx, theme);
        self.viewport = viewport;
        ui.painter().rect_filled(
            viewport,
            egui::CornerRadius::ZERO,
            theme.void.gamma_multiply(self.cover),
        );
        let size = self
            .picture()
            .and_then(|picture| cx.world.arena.get_by_id(picture).ok())
            .and_then(picture::size);
        let Some(size) = size else {
            self.empty_canvas(ui, viewport, cx, theme);
            if !self.bare {
                self.status_strip(ui, status, None, column, cx, theme);
            }
            return;
        };
        if self.endless(&cx.world.arena) {
            self.endless_canvas(ui, viewport, column, cx, theme);
            if !self.bare {
                self.status_strip(ui, status, Some(size), column, cx, theme);
            }
            return;
        }
        let stage = self.stage(ui, viewport, &cx.world.arena, theme);
        let viewport = stage.canvas;
        self.viewport = viewport;
        let (hide, ready, leaving) = (self.hide, self.ready, self.leaving());
        if let Some(doc) = self.doc_mut() {
            if let Some(previous) = doc.fit_viewport.replace(viewport.size()) {
                doc.view.refit_if_needed(previous, viewport, size);
            }
            if !ready && hide > 0.0 && !leaving {
                // Coming in, the picture fits the room the palettes leave
                // as they slide in; going out, it stays as it was.
                doc.view.fit(viewport, size);
            } else if !doc.view.fitted {
                doc.view.fit(viewport, size);
            }
        }
        if let Some(doc) = self.doc() {
            self.drop_on_view(ui, self.active, viewport, doc.view, size);
        }
        let salt = match column {
            Column::Main => Id::unique("sue-paint-canvas"),
            Column::Window => Id::unique((
                "sue-paint-canvas-window",
                self.doc().and_then(|doc| doc.window),
            )),
        };
        let response = ui.interact(viewport, salt, Sense::click_and_drag());
        self.prepare_world_input(&cx.world.arena);
        self.sync_frame_cut();
        self.canvas_input(ui, viewport, &response, size, cx);
        if let Some(doc) = self.doc() {
            window::track_view(doc, viewport, doc.view, size);
        }
        self.draw_picture(ui, viewport, size, cx, theme);
        self.tone_overlay(ui, viewport, size, cx);
        self.page_frames(ui, viewport, size, cx, theme);
        self.overlays(ui, viewport, size, &response, cx, theme);
        // Change Canvas Size's box, while the dialog is open.
        self.canvas_size_marks(ui, viewport, size, theme);
        self.comic_overlay(ui, viewport, size, cx, theme);
        self.view_marks(ui, viewport, size, cx, theme);
        self.turn_readout(ui, viewport, theme);
        self.typing_ui(ui, viewport, size, cx);
        self.warp_ui(ui, viewport, size, cx, theme);
        self.selection_launcher(ui, viewport, size, cx, theme);
        self.text_launcher(ui, viewport, size, cx, theme);
        if !self.pose_controls_ui(ui, &stage, size, cx, theme) {
            self.object_launcher(ui, viewport, size, cx, theme);
        }
        self.light_table_launcher(ui, viewport, size, cx, theme);
        self.placement_ui(ui, viewport, size, cx, theme);
        self.pose_drop_ui(ui, &response, size, cx, theme);
        if stage.density == sue_wm::ui::Density::Touch {
            stage
                .density
                .scope(ui, |ui| self.world_strip(ui, &stage, size, cx, theme));
        } else {
            self.world_strip(ui, &stage, size, cx, theme);
        }
        self.world_return_ui(ui, viewport, cx, theme);
        if self.ruler_bar {
            self.ruler_bars(ui, viewport, size, theme);
        }
        self.draft_keys(ui, size, cx);
        self.frame_cut_launcher(ui, viewport, cx, theme);
        if self.transform.is_some() {
            self.transform_ui(ui, viewport, size, cx, theme);
        }
        if !self.bare {
            self.status_strip(ui, status, Some(size), column, cx, theme);
        }
        if bars {
            let bar = Rect::from_min_max(
                pos2(viewport.right(), viewport.top()),
                pos2(viewport.right() + SCROLLBAR, viewport.bottom()),
            );
            let salt = match column {
                Column::Main => "sue-paint-scroll-v",
                Column::Window => "sue-paint-scroll-v-window",
            };
            if let Some(doc) = self.docs.get_mut(self.active) {
                let extent = size[1] as f32 * doc.view.zoom;
                if let Some(pan) = scrollbar(
                    ui,
                    bar,
                    false,
                    doc.view.pan.y,
                    extent,
                    viewport.height(),
                    salt,
                    theme,
                ) {
                    doc.view.pan.y = pan;
                }
            }
        }
    }

    /// What the canvas area shows while no canvas is open: the empty
    /// state of Sue's design system, with New and Open. On a touch
    /// screen New opens the New canvas page; on the desktop the New
    /// dialog.
    fn empty_canvas(
        &mut self,
        ui: &mut Ui,
        viewport: Rect,
        cx: &mut AppletContext<'_>,
        theme: &Theme,
    ) {
        let mut inner = child(ui, viewport, "empty-canvas");
        inner.multiply_opacity(self.cover);
        if !self.ready {
            inner.disable();
        }
        let title = tr!("no-canvas-is-open");
        let (new, open) = (tr!("new-ellipsis"), tr!("open-ellipsis"));
        let new_keys = self.command_keys("file.new", cx.rice());
        let open_keys = self.command_keys("file.open", cx.rice());
        // The keys of the way in, then the drop: a picture dropped
        // anywhere on Sue opens as a canvas.
        let detail = if new_keys.is_empty() || open_keys.is_empty() {
            tr!("or-drop-a-picture-here")
        } else {
            tr!(
                "empty-canvas-keys",
                new = new_keys.as_str(),
                open = open_keys.as_str()
            )
        };
        let mut run = None;
        sue_wm::ui::empty_state("sue-paint-no-canvas", &title)
            .icon(sue_wm::icons::Icon::Picture)
            .detail(&detail)
            .show_actions(&mut inner, theme, |ui| {
                if sue_wm::ui::button("sue-paint-empty-new", &new)
                    .shortcut(&new_keys)
                    .primary()
                    .icon(sue_wm::icons::Icon::FileNew)
                    .show(ui, theme)
                    .clicked()
                {
                    run = Some("new");
                }
                if sue_wm::ui::button("sue-paint-empty-open", &open)
                    .shortcut(&open_keys)
                    .icon(sue_wm::icons::Icon::FileOpen)
                    .show(ui, theme)
                    .clicked()
                {
                    run = Some("file.open");
                }
            });
        match run {
            Some("new") if cx.view.form_factor != sue_platform::FormFactor::Desktop => {
                self.new_canvas.category = Some(0);
            }
            Some("new") => self.run("file.new", cx),
            Some(command) => self.run(command, cx),
            None => {}
        }
    }
}

/// How tall the tab strip and the status strip are: the canvas tab
/// strip's height on the desktop, a finger's on a touch screen.
fn chrome_height(ui: &Ui) -> f32 {
    match density(ui) {
        Density::Touch => Density::Touch.tab_strip(),
        _ => sue_wm::ui::CANVAS_TAB_STRIP_HEIGHT,
    }
}

/// The density of the canvas chrome: compact as the palettes around it,
/// finger sized on a touch screen.
fn density(ui: &Ui) -> Density {
    if sue_wm::widgets::is_touch(ui.ctx()) {
        Density::Touch
    } else {
        Density::Compact
    }
}

/// The status strip at the bottom of `column`, `chrome` tall, `slide`
/// points of it below while the studio comes in.
fn status_rect(column: Rect, chrome: f32, slide: f32) -> Rect {
    Rect::from_min_max(
        pos2(column.left(), column.bottom() - chrome + slide),
        pos2(column.right(), column.bottom() + slide),
    )
}

#[cfg(test)]
mod tests {
    use super::input::{lean_in_picture, twist_in_picture};
    use egui::Pos2;

    #[test]
    fn the_pens_lean_turns_and_mirrors_with_the_view() {
        let near =
            |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).abs() < 1e-4 && (a[1] - b[1]).abs() < 1e-4;
        let at = egui::pos2(40.0, 30.0);
        // Zoomed only: the same way, the same length.
        let zoomed = |p: Pos2| egui::pos2(p.x * 3.0, p.y * 3.0);
        assert!(near(
            lean_in_picture(Some([0.3, -0.4]), at, zoomed),
            [0.3, -0.4]
        ));
        // A view flipped left to right mirrors it.
        let flipped = |p: Pos2| egui::pos2(500.0 - p.x, p.y);
        assert!(near(
            lean_in_picture(Some([0.5, 0.0]), at, flipped),
            [-0.5, 0.0]
        ));
        // A view turned a quarter: leaning down on screen leans the
        // picture's way that the screen's down lands on.
        let turned = |p: Pos2| egui::pos2(-p.y, p.x);
        assert!(near(
            lean_in_picture(Some([0.0, 0.5]), at, turned),
            [-0.5, 0.0]
        ));
        // Upright or unknown: no way at all; how far is tilt's.
        assert_eq!(lean_in_picture(None, at, zoomed), [0.0, 0.0]);
        assert_eq!(lean_in_picture(Some([0.0, 0.0]), at, zoomed), [0.0, 0.0]);
    }

    #[test]
    fn the_pens_twist_turns_and_mirrors_with_the_view() {
        let near = |a: f32, b: f32| (a - b).abs() < 1e-3;
        let at = egui::pos2(40.0, 30.0);
        let zoomed = |p: Pos2| egui::pos2(p.x * 3.0, p.y * 3.0);
        assert!(near(twist_in_picture(30.0, at, zoomed), 30.0));
        // A view turned a quarter clockwise on screen: the picture under
        // the pen is turned back a quarter.
        let turned = |p: Pos2| egui::pos2(p.y, -p.x);
        assert!(near(twist_in_picture(30.0, at, turned), 300.0));
        assert!(near(twist_in_picture(100.0, at, turned), 10.0));
        // Mirrored left to right: clockwise reads as counterclockwise.
        let flipped = |p: Pos2| egui::pos2(500.0 - p.x, p.y);
        assert!(near(twist_in_picture(30.0, at, flipped), 150.0));
        assert!(near(twist_in_picture(0.0, at, flipped), 180.0));
    }
}
