//! Open paths for Divide Frame Border and Divide Frame Folder.

use egui::{Context, Key, Modifiers, Rect, Ui};
use sue_core::EntityId;
use sue_wm::icons::Icon;
use sue_wm::{AppletContext, Theme};

use crate::launchers::{Button, Slot, bar};
use crate::studio::SuePaint;
use crate::tools::Tool;

/// Both division tools use mode 1, so the mode alone cannot identify a draft.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Owner {
    picture: EntityId,
    layer: Option<EntityId>,
    tool: (usize, usize),
    shape: u8,
}

/// Preview and commit use the same open spline. Keep room in the geometry
/// budget for the panel outline when a path has many control points.
pub(super) fn sample(points: Vec<[f32; 2]>, shape: u8) -> Vec<[f32; 2]> {
    if shape == 2 && points.len() > 2 {
        crate::manga::smooth_open(&points, (1536 / points.len()).clamp(1, 12))
    } else {
        points
    }
}

impl SuePaint {
    pub(super) fn frame_cut_owner(&self) -> Option<Owner> {
        let sub = self.toolbox.current();
        if self.toolbox.tool() != Tool::Frame || sub.mode != 1 || sub.division_shape == 0 {
            return None;
        }
        Some(Owner {
            picture: self.picture()?,
            layer: self.layer(),
            tool: self.tool_state(),
            shape: sub.division_shape,
        })
    }

    pub(super) fn sync_frame_cut(&mut self) {
        if self.polyline_for != Some((Tool::Frame, 1)) {
            self.chrome.frame_cut = None;
        } else if self.chrome.frame_cut.is_none() || self.chrome.frame_cut != self.frame_cut_owner()
        {
            self.cancel_frame_cut();
        }
    }

    pub(super) fn frame_cut_ready(&self, ctx: &Context) -> bool {
        self.polyline_for == Some((Tool::Frame, 1))
            && self.chrome.frame_cut.is_some()
            && self.chrome.frame_cut == self.frame_cut_owner()
            && !ctx.text_edit_focused()
            && self.dialog.is_none()
            && !self.files.dialog_open()
            && self.sheet.is_none()
            && !self.touch_popup()
            && !self.menubar.is_open()
    }

    pub(super) fn cancel_frame_cut(&mut self) {
        self.chrome.frame_cut = None;
        self.polyline_for = None;
        self.polyline.clear();
    }

    pub(super) fn remove_cut_point(&mut self) -> bool {
        if self.polyline_for != Some((Tool::Frame, 1)) {
            return false;
        }
        self.polyline.pop();
        if self.polyline.is_empty() {
            self.cancel_frame_cut();
        }
        true
    }

    pub(crate) fn frame_cut_backspace(&mut self, ctx: &Context) {
        if self.frame_cut_ready(ctx)
            && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Backspace))
        {
            self.remove_cut_point();
        }
    }

    /// A touch or narrow canvas needs a way to finish without a keyboard.
    pub(super) fn frame_cut_launcher(
        &mut self,
        ui: &mut Ui,
        viewport: Rect,
        cx: &mut AppletContext<'_>,
        theme: &Theme,
    ) {
        if !self.frame_cut_ready(ui.ctx())
            || (viewport.width() >= 640.0 && !sue_wm::widgets::is_touch(ui.ctx()))
        {
            return;
        }
        let mut done = Button::own("frame-cut.divide", Icon::Confirm, tr!("divide-frame"));
        done.enabled = self.polyline.len() >= 2;
        let slots = [
            Button::own(
                "frame-cut.remove",
                Icon::Undo,
                tr!("frame-cut-remove-point"),
            ),
            Button::own("frame-cut.cancel", Icon::Cancel, tr!("cancel")),
            done,
        ]
        .map(Slot::Button);
        super::density(ui).scope(ui, |ui| {
            let (action, _) = bar(ui, viewport, &[viewport.center_bottom()], &slots, theme);
            match action.as_deref() {
                Some("launcher.frame-cut.remove") => {
                    self.remove_cut_point();
                }
                Some("launcher.frame-cut.cancel") => self.cancel_frame_cut(),
                Some("launcher.frame-cut.divide") => self.finish_corners(self.select_op, cx),
                _ => return,
            }
            ui.ctx().request_repaint();
        });
    }
}
