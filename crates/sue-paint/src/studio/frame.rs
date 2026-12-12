//! Each frame: the language, the layout for the device, the body, and
//! keeping the canvases in step with the arena.

use egui::{Rect, Ui};
use sue_core::txn::{Batch, SetProperty};
use sue_core::{Arena, EntityId};
use sue_model::picture::{self, LayerKind};
use sue_wm::{AppletContext, AppletId, ArenaEdit};

use super::{Doc, Gesture, ID, KEYS_SECTION, SuePaint, shortcut_table};
use crate::dialogs::NewDialog;
use crate::doc::{self, NewPicture};

/// How long a frame may composite the canvas while a button is held
/// (see `Compositor::sync_within`).
const FRAME_COMPOSITE: std::time::Duration = std::time::Duration::from_millis(8);

/// The memory the composited tiles kept for the current canvas may take
/// (see `Compositor::set_tile_memory`).
const TILE_MEMORY: usize = 96 << 20;

impl SuePaint {
    /// Opens a tab for every picture in the arena that has none (the newest
    /// becomes current), drops tabs whose picture is gone, and keeps every
    /// tab's current layer valid.
    pub(crate) fn sync_docs(&mut self, arena: &Arena) {
        let pictures: Vec<EntityId> = arena
            .iter()
            .filter(|(_, entity)| picture::is_picture(entity))
            .map(|(_, entity)| entity.id())
            .collect();
        let current = self.picture();
        let shown = self.docs.get(self.active).map(|doc| doc.picture);
        let before = self.docs.len();
        self.docs.retain(|doc| pictures.contains(&doc.picture));
        let kept_index = (self.docs.len() == before && shown == current).then_some(self.active);
        let mut added = None;
        for id in pictures {
            if !self.closed.contains(&id) && !self.docs.iter().any(|doc| doc.picture == id) {
                self.docs.push(Doc::new(id));
                added = Some(self.docs.len() - 1);
            }
        }
        self.active = added
            .or(kept_index)
            .or_else(|| current.and_then(|id| self.docs.iter().position(|doc| doc.picture == id)))
            .unwrap_or(0)
            .min(self.docs.len().saturating_sub(1));
        for doc in &mut self.docs {
            let stack = doc::layers(arena, doc.picture);
            if doc
                .layer
                .is_none_or(|layer| !stack.iter().any(|info| info.id == layer))
            {
                doc.layer = stack
                    .iter()
                    .rev()
                    .find(|info| info.kind == LayerKind::Raster)
                    .or(stack.last())
                    .map(|info| info.id);
            }
            if let Some(size) = arena.get_by_id(doc.picture).ok().and_then(picture::size)
                && doc
                    .selection
                    .as_ref()
                    .is_some_and(|selection| selection.size() != size)
            {
                doc.selection = None;
                doc.edges = None;
            }
        }
    }

    /// Creates a picture from the New dialog and makes it current.
    pub(crate) fn make_picture(&mut self, cx: &mut AppletContext<'_>, spec: &NewPicture) {
        match doc::create(spec) {
            Ok((edit, picture)) => {
                if Self::apply(cx, edit) {
                    self.activate(&cx.world.arena, picture);
                }
            }
            Err(error) => cx.fail(error),
        }
    }

    /// Makes `picture` the current tab, opening one if it has none.
    pub(crate) fn activate(&mut self, arena: &Arena, picture: EntityId) {
        self.closed.remove(&picture);
        self.sync_docs(arena);
        if let Some(index) = self.docs.iter().position(|doc| doc.picture == picture) {
            self.active = index;
        }
    }

    /// A New dialog set to the last canvas made (its kind, size,
    /// resolution and the rest), so `Ctrl+N` then `Enter` makes it again;
    /// Clip Studio Paint's Illustration the first time.
    pub(crate) fn new_dialog(&self) -> NewDialog {
        let mut dialog = NewDialog::new(&NewPicture::default());
        if let Some(last) = &self.last_canvas {
            dialog.apply_preset(&last.preset());
            dialog.preset = None;
        }
        dialog
    }

    /// Records what an unfinished gesture or slider already changed in
    /// place, so nothing escapes the history when the studio closes.
    pub(super) fn settle(&mut self, cx: &mut AppletContext<'_>) {
        // A stroke of the new brush engine ends where the pen last was.
        self.engine_settle(cx);
        // A 3D layer being dragged: drawn finely and kept.
        self.finish_drag_3d(cx);
        // Tone dots or the grid held by Move layer: kept as one step.
        if matches!(self.gesture, Some(Gesture::Nudge { .. }))
            && let Some(gesture) = self.gesture.take()
        {
            self.nudge_release(gesture, cx);
        }
        if let Some(Gesture::Move { layers, .. }) = self.gesture.take() {
            let mut steps = Batch::new(tr!("move-layer"));
            for (layer, _, old) in layers {
                for (key, before) in [(picture::X, old[0].clone()), (picture::Y, old[1].clone())] {
                    steps = steps.then(match before {
                        Some(value) => SetProperty::new(layer, key, value),
                        None => SetProperty::remove(layer, key),
                    });
                }
            }
            cx.record(ArenaEdit(steps));
        }
        if let Some(live) = self.live.take() {
            let label = cx
                .world
                .arena
                .get_by_id(live.id)
                .ok()
                .and_then(|entity| entity.property(&live.key).cloned())
                .map_or_else(
                    || tr!("set-2", key = sue_core::txn::readable_key(&live.key)),
                    |value| doc::label(&live.key, &value),
                );
            let step = match live.old {
                Some(old) => SetProperty::new(live.id, live.key, old),
                None => SetProperty::remove(live.id, live.key),
            };
            cx.record(ArenaEdit(Batch::new(label).then(step)));
        }
    }

    /// Builds the menus again when the language changed (with the recent
    /// files and workspaces in them), and keeps their keys in step with the
    /// settings.
    pub(super) fn follow_language(&mut self, cx: &AppletContext<'_>) {
        if self.language.changed() {
            self.menus = crate::menus::menus();
            crate::menus::set_recent(
                &mut self.menus,
                crate::menus::recent_items(&self.recent_files),
            );
            self.refresh_workspace_menu();
            self.bound.invalidate();
        }
        self.follow_canvases(&cx.world.arena);
        // Hide All Palettes reads Show All Palettes while they are hidden.
        let hide_all = if self.hidden_all.is_some() {
            tr!("show-all-palettes")
        } else {
            crate::commands::registry()
                .label("window.hide_all")
                .unwrap_or_default()
        };
        if crate::menus::set_label(&mut self.menus, "window.hide_all", &hide_all) {
            self.bound.invalidate();
        }
        // Undo and Redo name the step they would take: "Undo G-pen".
        for command in ["edit.undo", "edit.redo"] {
            let label = crate::commands::edit::history_label(command, cx.history)
                .or_else(|| crate::commands::registry().label(command))
                .unwrap_or_default();
            if crate::menus::set_label(&mut self.menus, command, &label) {
                self.bound.invalidate();
            }
        }
        self.bound
            .refresh(&mut self.menus, cx.rice(), KEYS_SECTION, shortcut_table());
    }

    pub(super) fn frame(&mut self, ui: &mut Ui, cx: &mut AppletContext<'_>) {
        // A lifted stroke its worker is still laying lands before
        // anything is pressed or typed, so whatever that starts finds
        // the picture and the history in order.
        if self.engine_ending()
            && ui.ctx().input(|input| {
                input.pointer.any_pressed()
                    || input.events.iter().any(|event| {
                        matches!(
                            event,
                            egui::Event::Key { pressed: true, .. }
                                | egui::Event::Text(_)
                                | egui::Event::Paste(_)
                                | egui::Event::Cut
                        )
                    })
            })
        {
            self.engine_settle(cx);
        }
        // Esc takes back a drag of a 3D layer under way, before a control
        // that Esc lets go of could keep it.
        if self.dragging_3d() && ui.input(|input| input.key_pressed(egui::Key::Escape)) {
            self.cancel_drag_3d(cx);
        }
        // A frame after the pointer was let go (the frame it is let go
        // in, a control keeps its own drag): a drag of a 3D layer in Tool
        // Property whose control went away (a key picked another tool)
        // ends, and a control held after its drag was taken back is
        // free again.
        if ui.input(|input| !input.pointer.any_down() && !input.pointer.any_released()) {
            if self.view3d_before.is_some() || self.pose_before.is_some() {
                self.finish_panel_drag_3d(cx);
            }
            self.three_held_back = false;
        }
        self.follow_language(cx);
        // The layout style, changed in Settings, the Window menu or by undo.
        self.follow_layout_style(cx);
        self.pen_curve = cx
            .rice()
            .get_str(crate::dialogs::PEN_PRESSURE)
            .and_then(|text| text.parse().ok())
            .unwrap_or_default();
        let present = cx.view.page.as_ref().map(AppletId::as_str) == Some(ID);
        // The page is shown (reveal 1) or not (0).
        let shown = cx.view.reveal > 0.0;
        (self.hide, self.cover) = if shown { (0.0, 1.0) } else { (1.0, 0.0) };
        self.ready = present && shown;
        self.present = present;
        if present {
            self.shown = true;
        }
        self.sync_docs(&cx.world.arena);
        self.poll_scans(cx);
        self.poll_hand_scanner(cx);
        self.poll_exports(cx);
        self.animate(cx, &ui.ctx().clone());
        self.record_timelapse(cx, &ui.ctx().clone());
        // Layer Settings, Display palette colors on canvas.
        let palette = cx
            .rice()
            .get_bool(crate::commands::PALETTE_ON_CANVAS)
            .unwrap_or(false);
        // While a button is held (a slider dragged, a row dragged in the
        // Layer palette) the canvas follows the layers for a few
        // milliseconds a frame, what is on screen first, so the drag
        // never waits for a big picture; let go, it is brought exact.
        let held = ui.ctx().input(|input| input.pointer.any_down());
        let (visible, step) = self.on_screen;
        // Composited tiles are kept for the canvas being worked on only
        // (undo, a layer shown again, an animation's next round), less
        // of them where memory is short.
        let kept = if cx.view.form_factor == sue_platform::FormFactor::Desktop {
            TILE_MEMORY
        } else {
            TILE_MEMORY / 4
        };
        let active = self.active;
        for (index, doc) in self.docs.iter_mut().enumerate() {
            doc.compositor
                .set_tile_memory(if index == active { kept } else { 0 });
        }
        self.sweep_gpu(cx);
        if let Some(doc) = self.docs.get_mut(self.active) {
            doc.compositor.set_palette_colors(palette);
            let within =
                (held && doc.playing.is_none()).then_some((visible, step, FRAME_COMPOSITE));
            self.bring_screen(self.active, within, cx);
        }
        if self.gpu.take_waiting() {
            // The GPU program is being made beside the interface.
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(50));
        }
        if let Some(doc) = self.docs.get_mut(self.active) {
            if doc.compositor.settling() {
                ui.ctx().request_repaint();
            }
            if doc.compositor.take_starved() {
                cx.fail(tr!("canvas-no-memory"));
            }
        }
        // File, New's template, on the canvas New just made.
        if let Some(key) = self.pending_template.take() {
            self.new_from_template(cx, &key);
        }
        // An Auto Action waiting on a dialog it showed goes on once the
        // dialog is closed.
        if !self.auto.queue.is_empty() && self.dialog.is_none() {
            self.auto_continue(cx);
        }
        let ctx = ui.ctx().clone();
        if self.ready {
            self.keys(&ctx, cx);
        }
        let theme = cx.theme.clone();
        let full = ui.max_rect();
        self.interface = cx
            .rice()
            .get_str("display.interface")
            .unwrap_or("auto")
            .to_owned();
        let form = cx.view.form_factor;
        if self.laid_for != Some(form) {
            self.lay_out_for(form);
        }
        // Simple Mode, unless Studio Mode was chosen.
        self.bare = form != sue_platform::FormFactor::Desktop && !crate::simple::studio_mode(cx);
        if form != sue_platform::FormFactor::Desktop {
            if self.bare {
                self.simple_frame(ui, full, cx, &theme);
            } else {
                // Studio Mode on phones and tablets.
                self.studio_frame(ui, full, cx, &theme);
            }
            // New on a touch screen: the New canvas page over it all.
            self.new_canvas_ui(ui, full, cx, &theme);
            if self.ready {
                self.dialog_ui(&ctx, cx, &theme);
                self.files_ui(&ctx, cx, &theme);
            }
            return;
        }
        // The New canvas page is a touch screen's; the desktop has the
        // New dialog.
        self.new_canvas.category = None;

        // The menus are in Sue's top bar (`bar_ui`); the command bar is a
        // palette, in the dock's top row until people move it. While the
        // studio comes in or goes out, every palette slides in from or out
        // to its edge of the window.
        self.body(ui, full, cx, &theme);
        if self.ready {
            self.dialog_ui(&ctx, cx, &theme);
            self.files_ui(&ctx, cx, &theme);
        }
        self.screen_pick_frame(&ctx, cx);
    }

    /// Puts the palettes where `form`'s layout wants them, once, when the
    /// studio first shows in it or the interface changes: a tablet keeps the
    /// tool strip and the layers docked and the rest as icons beside the
    /// canvas, ready to pop out over it.
    pub(super) fn lay_out_for(&mut self, form: sue_platform::FormFactor) {
        use crate::dock::Palette;
        self.laid_for = Some(form);
        self.sheet = None;
        match form {
            sue_platform::FormFactor::Tablet => {
                if self.desk_dock.is_none() {
                    self.desk_dock = Some(self.dock.clone());
                }
                self.dock = self.style_layout();
                // Every palette but the tools and the layers as icons, a
                // group's tabs sharing one.
                for palette in [
                    Palette::SubTool,
                    Palette::ToolProperty,
                    Palette::BrushGrid,
                    Palette::Color,
                    Palette::Navigator,
                    Palette::LayerProperty,
                ] {
                    self.dock.iconize_group(palette);
                }
            }
            // Back from a tablet: the desktop's layout as it was.
            sue_platform::FormFactor::Desktop => {
                if let Some(dock) = self.desk_dock.take() {
                    self.dock = dock;
                }
            }
            sue_platform::FormFactor::Mobile => {}
        }
    }

    /// Lays out the palettes around the canvas: docked, tabbed, collapsed
    /// or floating (`dock`), the timeline and other palettes under the
    /// canvas, and the canvas; and keeps the layout for the next run.
    pub(super) fn body(
        &mut self,
        ui: &mut Ui,
        body: Rect,
        cx: &mut AppletContext<'_>,
        theme: &sue_wm::Theme,
    ) {
        let center = self.dock_ui(ui, body, cx, theme);
        self.canvas_area(ui, center, cx, theme);
        if self.ready {
            self.keep_layout(ui.ctx(), cx);
            self.tool_palettes_frame(ui.ctx(), cx, theme);
        }
    }
}
