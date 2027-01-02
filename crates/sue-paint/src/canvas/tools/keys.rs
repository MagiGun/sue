//! The modifier keys on the canvas, as the Modifier Key Settings say
//! (`crate::modifier_keys`): what a held Ctrl, Shift, Alt or Space does to
//! a press before any tool sees it, which tool and sub tool the press then
//! goes to (a key may borrow one while it is held), how a selection
//! combines, and the brush size drag. The right and middle buttons borrow
//! a tool the same way, and a tool key held down picks its tool only until
//! it comes up.

use egui::{Modifiers, Pos2, Rect};
use sue_wm::AppletContext;

use super::Press;
use crate::modifier_keys::{Action, HOLD, HeldTool, Input, Keys, ModifierKeys};
use crate::select::Op;
use crate::studio::{Gesture, Readout, ReadoutOf, SuePaint};
use crate::tools::{SubTool, Tool};

impl SuePaint {
    /// The modifier keys as set now: the file's rows, read on first use,
    /// over Sue's own.
    pub(crate) fn modifier_map(&mut self, cx: &mut AppletContext<'_>) -> &ModifierKeys {
        if self.modifier_keys.is_none() {
            let text = crate::colorsets::folder(cx).and_then(|folder| {
                sue_platform::fs::read_to_string(folder.join(crate::modifier_keys::FILE)).ok()
            });
            let (map, unread) = text.map_or_else(
                || (ModifierKeys::default(), 0),
                |text| ModifierKeys::parse(&text),
            );
            if unread > 0 {
                cx.notify(tr!("modifiers-lines-unread", count = unread));
            }
            self.modifier_keys = Some(map);
        }
        self.modifier_keys.get_or_insert_with(ModifierKeys::default)
    }

    /// Keeps `map` as the modifier keys: its rows in the file.
    pub(crate) fn keep_modifier_map(&mut self, map: ModifierKeys, cx: &mut AppletContext<'_>) {
        let written = crate::colorsets::folder(cx)
            .ok_or_else(|| tr!("sue-paint-has-no-data-folder"))
            .and_then(|folder| {
                sue_platform::fs::create_dir_all(&folder)
                    .and_then(|()| {
                        sue_platform::fs::write(
                            folder.join(crate::modifier_keys::FILE),
                            map.to_text(),
                        )
                    })
                    .map_err(|error| error.to_string())
            });
        if let Err(error) = written {
            cx.fail(tr!(
                "cannot-keep-the-modifier-keys",
                error = crate::why(&error)
            ));
        }
        self.modifier_keys = Some(map);
    }

    /// The tool a press goes to with `keys` held, as the cursor shows it.
    pub(in crate::canvas) fn tool_under_keys(
        &mut self,
        keys: Keys,
        cx: &mut AppletContext<'_>,
    ) -> Tool {
        let tool = self.toolbox.tool();
        if keys == Keys::NONE {
            return tool;
        }
        match self.modifier_map(cx).action(tool, Input::Press, keys) {
            Action::Borrow { tool: borrowed, .. } => borrowed,
            _ => tool,
        }
    }

    /// The sub tool `tool` lends while a key borrows it: the one of
    /// `mode` on its palette entry (else Sue's own of that mode), or the
    /// one picked on it.
    fn borrowed_sub(&self, tool: Tool, mode: Option<u8>) -> SubTool {
        let picked = || {
            if tool == self.toolbox.tool() {
                self.toolbox.current().clone()
            } else {
                self.toolbox.of(tool).clone()
            }
        };
        let Some(mode) = mode else {
            return picked();
        };
        if picked().tool == tool && picked().mode == mode {
            return picked();
        }
        self.toolbox
            .subs(tool)
            .iter()
            .find(|sub| sub.tool == tool && sub.mode == mode)
            .cloned()
            .or_else(|| tool.sub_tools().into_iter().find(|sub| sub.mode == mode))
            .unwrap_or_else(picked)
    }

    /// A press at `pos` (on screen) as the held keys see it: `None` when
    /// a key's own gesture took it, else the tool and sub tool it goes to
    /// and where it landed.
    pub(super) fn press_keys(
        &mut self,
        pos: Pos2,
        modifiers: Modifiers,
        space: bool,
        viewport: Rect,
        size: [u32; 2],
        cx: &mut AppletContext<'_>,
    ) -> Option<(Tool, SubTool, Press)> {
        let view = self.docs.get(self.active)?.view;
        // A tool borrowed by holding its key was used.
        if let Some(held) = self.held_tool.as_mut() {
            held.used = true;
        }
        let p = view.to_picture(viewport, size, pos);
        let current = self.toolbox.tool();
        let keys = Keys::of(modifiers, space);
        let action = if keys == Keys::NONE {
            Action::Own
        } else {
            self.modifier_map(cx).action(current, Input::Press, keys)
        };
        let borrowed = match action {
            Action::Borrow { tool, mode } => Some((tool, self.borrowed_sub(tool, mode))),
            _ => None,
        };
        // The view tools work whatever else is going on.
        let view_tool = borrowed
            .as_ref()
            .is_some_and(|(tool, _)| matches!(tool, Tool::Hand | Tool::Zoom));
        if !view_tool {
            // A press finds a transform whose OK was pressed ended, and a
            // large fill laid.
            self.settle_transform(cx);
            if !self.later_is_done(cx) {
                return None;
            }
            if self.light_tool && !space {
                // A hidden or removed reference must not send this drag
                // through to the brush on the actual drawing.
                if !self.light_table_press(p, modifiers, cx) {
                    cx.notify(tr!("light-table-nothing-to-move"));
                }
                return None;
            }
            // Picking the layer under the pointer and sizing the brush
            // come before a transform or a warp.
            if let Some((Tool::Operation, sub)) = &borrowed
                && sub.mode == 1
            {
                self.pick_layer_at(&cx.world.arena, p, sub, crate::select::Op::Replace);
                return None;
            }
            if action == Action::BrushSize && sized(self.toolbox.current()) {
                self.gesture = Some(Gesture::BrushSize {
                    anchor: pos,
                    last: pos.x,
                });
                return None;
            }
            if self.transform.is_some() {
                // A press on a transform under way is the transform's own,
                // never Move layer's drag of the selected pixels (that one
                // starts its transform itself), so its release does not
                // end the transform.
                self.move_lift = false;
                self.transform_press(pos, view, viewport, size);
                return None;
            }
            if self.warp.is_some() {
                self.warp_press(pos, view, modifiers, viewport, size, cx);
                return None;
            }
            // Blend's Copy stamp: Alt and click sets where it copies from.
            if borrowed.is_none()
                && modifiers.alt
                && current == Tool::Blend
                && self.toolbox.current().mode == crate::blend::COPY_STAMP
            {
                self.copy_stamp_source(p, cx);
                return None;
            }
        }
        let (tool, sub, modifiers, op) = match borrowed {
            // A borrowed tool sees none of the keys that borrowed it.
            Some((tool, sub)) => (tool, sub, Modifiers::NONE, self.select_op),
            None => {
                let op = match (modifiers.shift, modifiers.alt) {
                    (true, true) => Op::Intersect,
                    (true, false) => Op::Add,
                    (false, true) => Op::Subtract,
                    (false, false) => self.select_op,
                };
                (current, self.toolbox.current().clone(), modifiers, op)
            }
        };
        Some((
            tool,
            sub,
            Press {
                pos,
                p,
                modifiers,
                op,
                space: view_tool && keys.space,
                viewport,
                size,
            },
        ))
    }

    /// A right-click (`Input::Right`) or a middle-click
    /// (`Input::Middle`) at `pos`: the tool it borrows takes the press, as
    /// the Modifier Key Settings say (the Eyedropper and the Hand unless
    /// changed). `false` when it does nothing.
    pub(in crate::canvas) fn press_mouse_button(
        &mut self,
        input: Input,
        pos: Pos2,
        viewport: Rect,
        size: [u32; 2],
        cx: &mut AppletContext<'_>,
    ) -> bool {
        let tool = self.toolbox.tool();
        let Action::Borrow { tool, mode } = self.modifier_map(cx).action(tool, input, Keys::NONE)
        else {
            return false;
        };
        let Some(view) = self.docs.get(self.active).map(|doc| doc.view) else {
            return false;
        };
        let sub = self.borrowed_sub(tool, mode);
        let press = Press {
            pos,
            p: view.to_picture(viewport, size, pos),
            modifiers: Modifiers::NONE,
            op: self.select_op,
            space: false,
            viewport,
            size,
        };
        self.press_as(tool, sub, &press, cx);
        true
    }

    /// What the mouse wheel does with the keys held, as the Modifier Key
    /// Settings say: zoom, turn or scroll the view at `pointer`, or size
    /// the brush. `amount` is the wheel's turn (up is positive), `across`
    /// its sideways part.
    #[allow(clippy::too_many_arguments, reason = "one wheel turn and where")]
    pub(in crate::canvas) fn wheel(
        &mut self,
        keys: Keys,
        amount: f32,
        across: f32,
        pointer: Pos2,
        viewport: Rect,
        size: [u32; 2],
        cx: &mut AppletContext<'_>,
    ) {
        let tool = self.toolbox.tool();
        let action = self.modifier_map(cx).action(tool, Input::Wheel, keys);
        if action == Action::BrushSize {
            if sized(self.toolbox.current()) {
                let tip = &mut self.toolbox.current_mut().tip;
                tip.size = (tip.size * (amount * 0.0025).exp()).clamp(0.5, 2000.0);
                self.readout = Some(Readout::of(ReadoutOf::Size));
            }
            return;
        }
        let Some(doc) = self.docs.get_mut(self.active) else {
            return;
        };
        match action {
            Action::Zoom => {
                if amount != 0.0 {
                    doc.view
                        .zoom_at(viewport, size, pointer, (amount * 0.0025).exp());
                }
                doc.view.pan.x += across;
            }
            Action::Rotate => doc.view.rotate_by(viewport, size, (amount + across) * 0.15),
            Action::Scroll => doc.view.pan += egui::vec2(across, amount),
            _ => {}
        }
    }

    /// Ctrl and Alt dragged sideways to `pos`: the brush size, larger to
    /// the right, by a factor e every 120 points; with Shift held ten
    /// times finer, as every other drag in Sue.
    pub(super) fn brush_size_drag(&mut self, pos: Pos2) {
        let (Some(Gesture::BrushSize { last, .. }), Some(_)) =
            (self.gesture.as_mut(), self.docs.get_mut(self.active))
        else {
            return;
        };
        let moved = pos.x - *last;
        *last = pos.x;
        let tip = &mut self.toolbox.current_mut().tip;
        tip.size = sized_by(tip.size, moved, self.modifiers.shift);
    }

    /// The tool palette entry and its sub tool picked now, to come back
    /// to.
    pub(crate) fn tool_state(&self) -> (usize, usize) {
        let slot = self.toolbox.current_slot();
        (slot, self.toolbox.picked(self.toolbox.tool()))
    }

    /// The command `name` picked a tool from `before`: while the keys that
    /// ran it stay down it is only borrowed. Letting go after using it, or
    /// after holding the key a moment, goes back to the tool before; a tap
    /// keeps it. Which keys are down is read on the next frame
    /// ([`Self::follow_held_tool`]): a command run from a menu or a script
    /// has none, and picks the tool for good.
    pub(crate) fn hold_tool_key(&mut self, name: &str, before: (usize, usize)) {
        let picks = (name.starts_with("tool.")
            && !matches!(name, "tool.next_sub" | "tool.previous_sub"))
            || name.starts_with("subtool.");
        if !picks || self.tool_state() == before {
            return;
        }
        // A tool picked again while one is borrowed goes back to the
        // first tool.
        let before = self.held_tool.take().map_or(before, |held| held.before);
        self.held_tool = Some(HeldTool {
            command: name.to_owned(),
            keys: Vec::new(),
            before,
            since: f64::NAN,
            used: false,
        });
    }

    /// Follows a tool key held down: goes back to the tool before once the
    /// key is up (and what it began on the canvas has ended), when the
    /// tool was used or the key was held a moment.
    pub(crate) fn follow_held_tool(&mut self, ctx: &egui::Context, cx: &AppletContext<'_>) {
        let Some(held) = self.held_tool.as_mut() else {
            return;
        };
        // Just picked: the keys of its command that are down now are the
        // ones that picked it.
        if held.keys.is_empty() {
            let table = crate::studio::shortcut_table();
            let chords = sue_wm::shortcuts::resolve(cx.rice(), crate::studio::KEYS_SECTION, table);
            let (keys, now) = ctx.input(|input| {
                let keys = table
                    .iter()
                    .zip(&chords)
                    .filter(|(shortcut, _)| shortcut.command == held.command)
                    .flat_map(|(_, chords)| chords.chords().iter())
                    .filter_map(|chord| sue_wm::keys::egui_key(chord.key))
                    .filter(|key| input.key_down(*key))
                    .collect::<Vec<_>>();
                (keys, input.time)
            });
            if keys.is_empty() {
                self.held_tool = None;
            } else {
                held.keys = keys;
                held.since = now;
            }
            return;
        }
        let held = &*held;
        // What the tool began on the canvas ends with it.
        if self.gesture.is_some() {
            return;
        }
        let (down, now) =
            ctx.input(|input| (held.keys.iter().any(|key| input.key_down(*key)), input.time));
        if down {
            return;
        }
        let Some(held) = self.held_tool.take() else {
            return;
        };
        if held.used || now - held.since >= HOLD {
            let (slot, sub) = held.before;
            self.toolbox.pick_slot(slot);
            let tool = self.toolbox.tool();
            self.toolbox.pick_sub(tool, sub);
            ctx.request_repaint();
        }
    }
}

/// A brush `size` after a Ctrl and Alt drag `moved` points across: a
/// factor e every 120 points (1200 with Shift, `fine`), within 0.5 to
/// 2000 pixels.
fn sized_by(size: f32, moved: f32, fine: bool) -> f32 {
    let per_e = if fine { 1200.0 } else { 120.0 };
    (size * (moved / per_e).exp()).clamp(0.5, 2000.0)
}

/// Whether `sub` has a brush size for Ctrl and Alt to drag: the tools that
/// paint, Blend (Liquify too), Leftover pen and the selection pens.
fn sized(sub: &SubTool) -> bool {
    sub.tool.paints()
        || sub.tool == Tool::Blend
        || sub.leftover_pen()
        || (sub.tool == Tool::Select && sub.mode >= 4)
}

#[cfg(test)]
mod tests {
    use super::sized_by;

    #[test]
    fn ctrl_alt_sizes_the_fill_pen_but_leaves_the_bucket_alone() {
        use crate::tools::{SubTool, Tool};
        let pen = SubTool::builtin(Tool::Fill, "Paint unpainted area").unwrap();
        let bucket = SubTool::builtin(Tool::Fill, "Refer Other Layers").unwrap();
        assert!(super::sized(&pen));
        assert!(!super::sized(&bucket));
    }

    #[test]
    fn a_drag_sizes_the_brush_by_e_every_120_points_and_shift_ten_times_finer() {
        let e = std::f32::consts::E;
        assert!((sized_by(10.0, 120.0, false) - 10.0 * e).abs() < 1e-3);
        assert!((sized_by(10.0, -120.0, false) - 10.0 / e).abs() < 1e-3);
        assert!((sized_by(10.0, 1200.0, true) - 10.0 * e).abs() < 1e-3);
        assert!((sized_by(10.0, 120.0, true) - 10.0 * (0.1_f32).exp()).abs() < 1e-3);
        // Steps add up to the whole drag.
        let stepped = (0..10).fold(10.0, |size, _| sized_by(size, 12.0, false));
        assert!((stepped - 10.0 * e).abs() < 1e-3);
        // Never out of bounds.
        assert_eq!(sized_by(1000.0, 10_000.0, false), 2000.0);
        assert_eq!(sized_by(1.0, -10_000.0, false), 0.5);
    }
}
