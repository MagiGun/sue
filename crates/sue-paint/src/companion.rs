//! A paired remote controls the current studio through a closed vocabulary.
//! No remote strings go to the command registry, file pickers or shortcuts.

use crate::dialogs::{Dialog, Outcome};
use crate::studio::SuePaint;
use crate::tools::Tool;
use egui::Ui;
use std::{net::Ipv4Addr, time::Duration};
use sue_core::EntityId;
use sue_platform::companion::{Host, Readout, ResultCode, Status};
use sue_wm::{AppletContext, Theme};

mod panel;
mod session;
#[cfg(test)]
mod tests;

#[derive(Default)]
pub(crate) struct Companion {
    host: Option<Host>,
    bound: Option<EntityId>,
    choices: Vec<Ipv4Addr>,
    chosen: usize,
    failure: Option<String>,
    code: Option<(String, egui::TextureHandle)>,
    // Pending status must be painted once before its approval can fire.
    shown: Option<String>,
}

#[derive(Debug, PartialEq, Eq)]
enum Press {
    Pick(Tool),
    Color([u8; 3]),
    Command(&'static str),
}

fn parse(input: &str) -> Option<Press> {
    if let Some(hex) = input.strip_prefix("color=#") {
        if hex.len() != 6 || !hex.bytes().all(|c| c.is_ascii_hexdigit()) {
            return None;
        }
        let mut rgb = [0; 3];
        for (k, v) in rgb.iter_mut().enumerate() {
            *v = u8::from_str_radix(&hex[2 * k..2 * k + 2], 16).ok()?;
        }
        return Some(Press::Color(rgb));
    }
    Some(match input {
        "pen" => Press::Pick(Tool::Pen),
        "pencil" => Press::Pick(Tool::Pencil),
        "brush" => Press::Pick(Tool::Brush),
        "eraser" => Press::Pick(Tool::Eraser),
        "fill" => Press::Pick(Tool::Fill),
        "blend" => Press::Pick(Tool::Blend),
        "undo" => Press::Command("edit.undo"),
        "redo" => Press::Command("edit.redo"),
        "size_up" => Press::Command("brush.bigger"),
        "size_down" => Press::Command("brush.smaller"),
        "fit" => Press::Command("view.fit"),
        "zoom_in" => Press::Command("view.zoom_in"),
        "zoom_out" => Press::Command("view.zoom_out"),
        "flip" => Press::Command("view.flip_h"),
        "previous" => Press::Command("anim.prev"),
        "next" => Press::Command("anim.next"),
        "play" => Press::Command("anim.play"),
        _ => return None,
    })
}

impl SuePaint {
    fn pad_readout(&self, cx: &AppletContext<'_>) -> Readout {
        let sub = self.toolbox.current();
        let doc = self.doc();
        let arena = &cx.world.arena;
        let frames = doc
            .filter(|d| crate::anim::timeline(arena, d.picture).is_some())
            .map_or(0, |d| crate::anim::length(arena, d.picture));
        Readout {
            // Index into the static labels on this session's page. Never
            // transmit a custom sub tool name, a layer or a history label.
            tool: Tool::ALL
                .iter()
                .position(|&tool| tool == sub.tool)
                .unwrap_or(Tool::ALL.len()) as u8,
            size: sub.tip.size,
            locked: sub.locked,
            main: self.main,
            sub: self.sub,
            sub_active: self.sub_active,
            transparent: self.transparent,
            zoom: doc.map_or(1., |d| d.view.zoom),
            flipped: doc.is_some_and(|d| d.view.flip_h),
            frame: doc.map_or(0, |d| d.frame.saturating_add(1).min(frames)),
            frames,
            playing: frames > 0 && doc.is_some_and(|d| d.playing.is_some()),
            undo: cx.history.can_undo(),
            redo: cx.history.can_redo(),
        }
    }

    fn pad_press(&mut self, press: Press, cx: &mut AppletContext<'_>) -> ResultCode {
        let before = self.pad_readout(cx);
        if matches!(
            press,
            Press::Command("anim.play" | "anim.next" | "anim.prev")
        ) && before.frames == 0
        {
            return ResultCode::Blocked;
        }
        let undo = cx.history.cursor();
        let view = self.doc().map(|d| d.view);
        self.apply_pad_press(press, cx);
        // Fit can change only the pan. An undo or redo can leave both
        // history buttons enabled. Check those effects locally as well.
        if undo != cx.history.cursor()
            || view != self.doc().map(|d| d.view)
            || before != self.pad_readout(cx)
        {
            ResultCode::Changed
        } else {
            ResultCode::Unchanged
        }
    }

    fn apply_pad_press(&mut self, press: Press, cx: &mut AppletContext<'_>) {
        match press {
            Press::Command(id) => self.run(id, cx),
            Press::Pick(tool) => {
                // A rearranged Pen slot can currently have an eraser
                // selected. Honor the requested tool even in a mixed group.
                if self.toolbox.tool() == tool {
                    return;
                }
                let old = self.toolbox.current_slot();
                self.toolbox.pick(tool);
                if self.toolbox.tool() == tool {
                    return;
                }
                let home = self.toolbox.current_slot();
                let row = |slot: usize| {
                    self.toolbox.slots()[slot]
                        .subs()
                        .iter()
                        .position(|sub| sub.tool == tool)
                        .map(|index| (slot, index))
                };
                if let Some((slot, index)) = row(home).or_else(|| {
                    self.toolbox
                        .slot_holding(|sub| sub.tool == tool)
                        .and_then(row)
                }) {
                    crate::commands::subtool::pick(&mut self.toolbox, slot, index);
                } else {
                    self.toolbox.pick_slot(old);
                    cx.notify(tr!("sub-tool-not-found"));
                }
            }
            Press::Color(rgb) => {
                self.transparent = false;
                self.set_drawing_color(rgb);
            }
        }
    }

    fn companion_available(&self, ui: &Ui) -> bool {
        self.ready
            && self.can_find_tool_setting()
            && self.new_canvas.category.is_none()
            && self.screen_pick.is_none()
            && self.screen_pick_asked.is_none()
            && !self.menubar.is_open()
            && !egui::Popup::is_any_open(ui.ctx())
            && ui.ctx().memory(|memory| memory.top_modal_layer().is_none())
            && self.touches.is_empty()
            && self.touch_gesture.is_none()
            && !self.finding_tool_setting()
            && self.polyline.is_empty()
            && self.figure_draft.bend.is_none()
            && self.held_tool.is_none()
            && self.three_draft.is_none()
            && !self.dragging_3d()
            && self.layer_drag.is_none()
            && self.auto.queue.is_empty()
            && self.auto.recording.is_none()
            && !self.engine_ending()
            && !self.layer_palette.blend_was_open
            && self.sheet.is_none()
            && self.quick_shown.is_none()
            && self.save_ask.is_none()
            && !ui.ctx().text_edit_focused()
            && ui.input(|input| {
                !input.pointer.any_down()
                    && !input.pointer.any_pressed()
                    && !input.pointer.any_released()
                    && (input.focused
                        || self
                            .companion
                            .choices
                            .get(self.companion.chosen)
                            .is_some_and(Ipv4Addr::is_loopback))
            })
    }

    pub(crate) fn companion_tick(&mut self, ui: &Ui, cx: &mut AppletContext<'_>) {
        let Some(host) = &self.companion.host else {
            return;
        };
        let status = host.status();
        if status == Status::Stopped
            || (self.companion.bound.is_some()
                && (!matches!(status, Status::Connected { .. })
                    || self.picture() != self.companion.bound))
        {
            self.companion_unlink();
            cx.notify(tr!("companion-ended"));
            return;
        }
        let connected = self.companion.bound.is_some();
        // Never replay old taps after a modal, gesture or document switch.
        // Poll only while paired, and never initiate a connection at startup.
        ui.ctx()
            .request_repaint_after(Duration::from_millis(if connected { 40 } else { 180 }));
        if !connected {
            return;
        }
        let completed = host.pop().map(|tap| {
            let result = if self.companion_available(ui)
                && let Some(press) = parse(&tap.word)
            {
                self.pad_press(press, cx)
            } else {
                ResultCode::Blocked
            };
            (tap, result)
        });
        if self.picture() != self.companion.bound {
            self.companion_unlink();
            cx.notify(tr!("companion-ended"));
        } else if let Some(host) = &self.companion.host {
            host.publish(self.pad_readout(cx), completed);
        }
    }

    pub(crate) fn companion_linked(&self) -> bool {
        self.companion.bound.is_some()
    }

    /// Keep a visible route back to Disconnect even with the menus hidden.
    /// Reserve room in the window bar, outside the drawing area.
    pub(crate) fn companion_bar(
        &mut self,
        ui: &Ui,
        mut rect: egui::Rect,
        theme: &Theme,
    ) -> egui::Rect {
        use sue_wm::{icons::Icon, ui};
        if !self.companion_linked() || rect.width() < 120. {
            return rect;
        }
        let label = tr!("companion-title");
        let wide = rect.width() > 840.;
        let mut chip = rect;
        chip.min.x = chip.right() - if wide { 116. } else { rect.height().max(44.) };
        let on = if wide {
            ui::toggle_button("companion-status", &label, true)
                .icon(Icon::Link)
                .show_at(ui, chip, theme)
        } else {
            ui::icon_button("companion-status", Icon::Link, &label)
                .selected(true)
                .show_at(ui, chip, theme)
        };
        rect.max.x = chip.left() - 4.;
        if on.clicked() {
            self.menubar.close();
            self.sheet = None;
            self.companion_open();
        }
        rect
    }

    pub(crate) fn companion_open(&mut self) {
        if self.dialog.is_some() {
            return;
        }
        if self.companion.host.is_none() {
            self.companion = Companion::default();
            self.companion.choices = sue_platform::companion::addresses();
            self.companion.choices.push(Ipv4Addr::LOCALHOST);
        }
        self.dialog = Some(Dialog::Companion);
    }
    pub(crate) fn companion_panel(
        &mut self,
        ui: &mut Ui,
        cx: &mut AppletContext<'_>,
        theme: &Theme,
    ) -> Outcome {
        let Some(picture) = self.picture() else {
            return Outcome::Cancel;
        };
        self.companion.show(ui, theme, picture, cx.view.interactive)
    }
    pub(crate) fn companion_unlink(&mut self) {
        self.companion = Companion::default();
        if matches!(self.dialog, Some(Dialog::Companion)) {
            self.dialog = None;
        }
    }
    pub(crate) fn companion_dismiss(&mut self) {
        if self.companion.bound.is_none() {
            self.companion = Companion::default();
        }
    }
}
