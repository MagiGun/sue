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
        self.show_replaced(&pictures);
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
        if self.picture() != current {
            self.leave_trace();
        }
        // A second view can be the only one the artist sees. Keep the
        // original display generation current without rendering the
        // hidden canvas. All tabs share its saved state.
        let other = self
            .docs
            .get(self.active)
            .filter(|doc| doc.secondary)
            .map(|doc| doc.picture);
        for (index, doc) in self.docs.iter_mut().enumerate() {
            doc.follow_selection(arena);
            let alternate = !doc.secondary
                && other == Some(doc.picture)
                && doc.mirror_check != Some(arena.revision());
            if alternate {
                doc.mirror_check = Some(arena.revision());
            }
            if index != self.active
                && (doc.compositor.artwork_changed(arena)
                    || (alternate && !doc.compositor.same_document(arena)))
            {
                doc.compositor.park();
                doc.compositor.sync(arena);
            }
            if let Some(follow) = doc.timing_target {
                doc.timing_target = if self.timeline_on {
                    follow.refresh(arena, doc)
                } else {
                    None
                };
            }
            // A valid current layer needs only its membership relation.
            if doc.layer.is_none_or(|layer| {
                arena.get_by_id(layer).is_err()
                    || picture::picture_of(arena, layer) != Some(doc.picture)
            }) {
                let stack = doc::layers(arena, doc.picture);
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
                doc.selection_history = Default::default();
                doc.selection = None;
                doc.selection_bar = Default::default();
                doc.edges = None;
            }
        }
    }

    /// Undo can take away the page on the canvas (Add Page shows the new
    /// one in place of the one before): that one is shown again, so there
    /// is a canvas to go on with and to redo on.
    fn show_replaced(&mut self, pictures: &[EntityId]) {
        for index in 0..self.docs.len() {
            let gone = self.docs[index].picture;
            if self.docs[index].secondary || pictures.contains(&gone) {
                continue;
            }
            // Pages flipped back and forth name each other: no longer
            // round than there are.
            let mut back = self.replaced.get(&gone).copied();
            for _ in 0..self.replaced.len() {
                match back {
                    Some(id) if !pictures.contains(&id) => {
                        back = self.replaced.get(&id).copied();
                    }
                    _ => break,
                }
            }
            if let Some(id) = back.filter(|id| pictures.contains(id))
                && !self.docs.iter().any(|doc| doc.picture == id)
            {
                self.closed.remove(&id);
                self.docs[index] = Doc::new(id);
            }
        }
    }

    /// A new canvas or built-in example is safe to recreate until edited.
    /// An imported file without a saved baseline must keep its own policy.
    pub(crate) fn activate_new_drawing(&mut self, arena: &Arena, picture: EntityId) {
        self.activate(arena, picture);
        self.stroke_marks.saved_now(picture, arena);
    }

    /// Creates a picture from the New dialog and makes it current.
    pub(crate) fn make_picture(&mut self, cx: &mut AppletContext<'_>, spec: &NewPicture) {
        match doc::create(spec) {
            Ok((edit, picture)) => {
                if Self::apply(cx, edit) {
                    self.activate_new_drawing(&cx.world.arena, picture);
                }
            }
            Err(error) => cx.fail(error),
        }
    }

    /// Makes or opens a work with `make`. What made it is no step of its
    /// own: Undo stops at the canvas as it came, the first row of its
    /// History palette, and never closes it.
    pub(crate) fn start_work<R>(
        &mut self,
        cx: &mut AppletContext<'_>,
        make: impl FnOnce(&mut Self, &mut AppletContext<'_>) -> R,
    ) -> R {
        cx.typing.flush(cx.history);
        let before = self.picture();
        let mark = cx.history.cursor();
        let made = make(self, cx);
        if let Some(picture) = self.picture().filter(|now| Some(*now) != before) {
            drop(cx.history.take_since(mark));
            // The file it was read from is where its history starts.
            if let Some(at) = self.saved_at.get_mut(&picture) {
                *at = sue_core::NodeId::ROOT;
            }
        }
        made
    }

    /// Makes `picture` the current tab, opening one if it has none.
    pub(crate) fn activate(&mut self, arena: &Arena, picture: EntityId) {
        self.closed.remove(&picture);
        self.sync_docs(arena);
        if let Some(index) = self.docs.iter().position(|doc| doc.picture == picture) {
            self.switch_canvas(index);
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
        self.finish_later(cx);
        // A transform or a warp still open: kept.
        self.keep_open_box(cx);
        // What was typed in a review note is in it.
        self.keep_note_text(cx);
        // A 3D layer being dragged: drawn finely and kept.
        self.finish_drag_3d(cx);
        // Tone dots or the grid held by Move layer: kept as one step.
        if matches!(self.gesture, Some(Gesture::Nudge { .. }))
            && let Some(gesture) = self.gesture.take()
        {
            self.nudge_release(gesture, cx);
        }
        if matches!(self.gesture, Some(Gesture::Move { .. }))
            && let Some(Gesture::Move { layers, .. }) = self.gesture.take()
        {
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
        // Leaving Studio mid-drag must release preview-only writes
        // before another window edits or saves the same document.
        if self.gesture.is_some() {
            self.abandon_touch(cx);
        }
        self.clear_canvas_contacts();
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
        self.frame_gutters = crate::comic::frame_gutters(cx);
        // Android can rotate or lose focus without delivering the
        // matching pointer release. Discard old coordinates before any
        // new input, changing the active document or hiding the dock.
        let room = ui.max_rect();
        let resized = self.touch.room.replace(room).is_some_and(|old| old != room);
        let blurred = ui.input(|i| {
            !i.focused
                || i.events
                    .iter()
                    .any(|event| matches!(event, egui::Event::WindowFocused(false)))
        });
        let present = cx.view.page.as_ref().map(AppletId::as_str) == Some(ID);
        let shown = cx.view.reveal > 0.0;
        let interrupted =
            resized || blurred || !present || !shown || self.new_canvas.category.is_some();
        self.check_camera_strip(ui, interrupted, cx);
        if interrupted {
            self.interrupt_canvas_contacts(cx);
            if let Some(doc) = self.doc_mut() {
                doc.selection_bar.cancel_drag();
            }
            self.touch.cancel_swipe();
            self.dock.cancel_drag();
            if blurred || !present {
                self.touch.release();
            }
        }
        // Let the canvas classify successive contacts. Keyboard input
        // and presses elsewhere must see the completed edits first.
        if (interrupted && self.engine_pending())
            || (self.engine_ending() && self.engine_barrier(ui.ctx(), ui.layer_id()))
        {
            self.engine_settle(cx);
        }
        self.guard_later(ui.ctx(), ui.layer_id(), cx);
        self.poll_later(cx);
        if self.show_later(ui.ctx(), cx) {
            // The press that asked for it went to whatever is under it.
            ui.disable();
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
        (self.hide, self.cover) = if shown { (0.0, 1.0) } else { (1.0, 0.0) };
        self.ready = present && shown;
        self.present = present;
        if present {
            self.shown = true;
        }
        self.sync_docs(&cx.world.arena);
        // Another page of the same story came to the front.
        self.keep_left_behind(cx);
        self.follow_inks(&cx.world.arena);
        self.poll_scans(cx);
        self.poll_hand_scanner(cx);
        self.poll_exports(cx);
        self.follow_notes(cx);
        self.poll_queue(cx);
        self.companion_tick(ui, cx);
        // The palette is drawn after the canvas is prepared. It renews
        // its preview each pass. Closing the entire palette cancels too.
        let preview = self.layer_palette.take_blend_preview();
        let shown = preview.filter(|(layer, _)| {
            !interrupted
                && Some(*layer) == self.layer()
                && !ui.input(|i| i.key_pressed(egui::Key::Escape) || i.key_pressed(egui::Key::Tab))
        });
        self.sync_canvas_frame(ui, cx, shown);
        self.chrome.input = None;
        self.frame_controls(ui, cx);
        if let Some(input) = self.chrome.input.take() {
            input.publish(ui.ctx(), self, &cx.world.arena);
        }
        if interrupted
            || self
                .layer_palette
                .blend_preview
                .is_some_and(|(layer, _)| Some(layer) != self.layer())
        {
            self.layer_palette.blend_preview = None;
        }
        if shown != self.layer_palette.blend_preview {
            ui.ctx().request_repaint();
        }
        self.keep_picked_inks(cx);
    }

    pub(crate) fn sync_canvas_frame(
        &mut self,
        ui: &Ui,
        cx: &mut AppletContext<'_>,
        preview: Option<(EntityId, sue_model::BlendMode)>,
    ) {
        // The display still holds the preceding frame until bring_screen.
        // A temporary blend must never enter a recorded timelapse, nor a
        // review note's drawing.
        let shown = self.doc().and_then(|doc| doc.compositor.view());
        let previous = shown.and_then(|view| view.blend_preview);
        let noted = shown.is_some_and(|view| view.review.is_some());
        let reframed = self.animate(cx, &ui.ctx().clone(), preview);
        if previous.is_none() && !noted {
            self.record_timelapse(cx, &ui.ctx().clone());
        }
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
        // A tab switch can consume the same input that dismisses the list.
        // Tiled documents use cached pixels even when another tile has focus.
        for index in 0..self.docs.len() {
            if index != self.active {
                self.clear_inactive_preview(index, cx);
            }
        }
        if let Some(doc) = self.docs.get_mut(self.active) {
            doc.compositor.set_palette_colors(palette);
            // A preview changes the display version used by tabs and
            // Save. Carry a clean mark across the repaint only when all
            // document revisions still match, even on the GPU path.
            let proxy = doc.compositor.showing_preview();
            let clean = (previous != preview || reframed || proxy || doc.playing.is_some())
                && self.clean.get(&doc.picture) == Some(&doc.compositor.display().2)
                && doc.compositor.same_document(&cx.world.arena);
            let within = (held && doc.playing.is_none() && !proxy).then_some((
                visible,
                step,
                FRAME_COMPOSITE,
            ));
            self.bring_screen(self.active, within, cx);
            if clean {
                let doc = &self.docs[self.active];
                self.clean.insert(doc.picture, doc.compositor.display().2);
            }
        }
        self.settle_stroke_mark(cx.arena());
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
    }

    fn clear_inactive_preview(&mut self, index: usize, cx: &mut AppletContext<'_>) {
        let doc = &mut self.docs[index];
        let blend = doc
            .compositor
            .view()
            .filter(|view| view.blend_preview.is_some())
            .cloned();
        // The GPU may already be showing the full view while the CPU
        // still holds the last reduced frame.
        if blend.is_none() && (!doc.compositor.showing_preview() || self.gpu.shows(doc)) {
            return;
        }
        let clean = self.clean.get(&doc.picture) == Some(&doc.compositor.display().2)
            && doc.compositor.same_document(&cx.world.arena);
        if let Some(mut view) = blend {
            view.blend_preview = None;
            doc.compositor
                .set_view((view != Default::default()).then_some(view));
        }
        self.bring_screen(index, None, cx);
        if clean {
            let doc = &self.docs[index];
            self.clean.insert(doc.picture, doc.compositor.display().2);
        }
    }

    fn frame_controls(&mut self, ui: &mut Ui, cx: &mut AppletContext<'_>) {
        // File, New's template, on the canvas New just made.
        if let Some(key) = self.pending_template.take() {
            self.new_from_template(cx, &key);
        }
        // An Auto Action waiting on a dialog it showed goes on once the
        // dialog is closed.
        if !self.auto.queue.is_empty() && !self.auto.paused && self.dialog.is_none() {
            self.auto_continue(cx);
        }
        let ctx = ui.ctx().clone();
        if self.ready && !self.layer_palette.blend_was_open {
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
        // Settings and a reloaded rice can switch modes without the Studio
        // menu. The hidden keyboard must never keep a modifier pressed.
        if self.bare {
            self.touch.hide_keys();
        }
        self.touch.swipe_press = None;
        let was_handheld = self.touch.handheld;
        self.touch.handheld = !self.bare
            && form != sue_platform::FormFactor::Desktop
            && !self.touch.use_docks(ui.ctx().content_rect());
        if self.bare
            || self.touch.handheld
            || (form != sue_platform::FormFactor::Desktop && self.touch.fullscreen)
        {
            self.dock.cancel_drag();
        }
        if was_handheld && !self.touch.handheld && !self.bare {
            // Rotation from a compact workspace can leave a full palette
            // open. Bring that very palette to the front of the dock.
            use crate::dock::Palette;
            use crate::phone::Sheet;
            let reopen = match self.sheet {
                Some(Sheet::Desktop(p)) => Some(p),
                Some(Sheet::Timeline) => Some(Palette::Timeline),
                Some(Sheet::Reference) => Some(Palette::SubView),
                Some(Sheet::Navigator) => Some(Palette::Navigator),
                Some(Sheet::Materials) => Some(Palette::Material),
                Some(Sheet::LayerProperty) => Some(Palette::LayerProperty),
                _ => None,
            };
            if let Some(panel) = reopen {
                self.sheet = None;
                self.show_palette(panel);
            }
        }
        if form != sue_platform::FormFactor::Desktop {
            if self.bare {
                self.simple_frame(ui, full, cx, &theme);
            } else {
                // Studio Mode on phones and tablets.
                self.studio_frame(ui, full, cx, &theme);
            }
            // New on a touch screen: the New canvas page over it all.
            self.new_canvas_ui(ui, full, cx, &theme);
        } else {
            // The desktop has the New dialog. Menus are in the top bar.
            self.new_canvas.category = None;
            self.body(ui, full, cx, &theme);
        }
        if self.ready {
            // Search, naming and per-brush settings must run even while
            // the desktop dock is collapsed into sheets or hidden.
            self.tool_palettes_frame(&ctx, cx, &theme);
            self.dialog_ui(&ctx, cx, &theme);
            self.files_ui(&ctx, cx, &theme);
            self.queue_ui(&ctx, cx, &theme);
        }
        self.screen_pick_frame(&ctx, cx);
        self.scan_frame(&ctx, cx);
    }

    /// The workspace belongs to the project window across form factors.
    /// Dock layout already folds columns into strips according to actual
    /// space. Never replace the user's dock on a resize or a mode change.
    pub(super) fn lay_out_for(&mut self, form: sue_platform::FormFactor) {
        use sue_platform::FormFactor;
        let was_touch = self.laid_for.is_some_and(|old| old != FormFactor::Desktop);
        self.laid_for = Some(form);
        if !was_touch || form == FormFactor::Desktop {
            self.sheet = None;
            self.touch.hide_keys();
            self.touch.reveal = None;
            self.touch.visible = 0;
        }
        self.menubar.close();
    }

    /// Lays out the palettes around the canvas: docked, tabbed, collapsed
    /// or floating (`dock`), the timeline and other palettes under the
    /// canvas, and the canvas; and keeps the layout for the next run.
    pub(crate) fn body(
        &mut self,
        ui: &mut Ui,
        body: Rect,
        cx: &mut AppletContext<'_>,
        theme: &sue_wm::Theme,
    ) {
        let laid = self.dock_ui(ui, body, cx, theme);
        // A shortcut may have hidden the Layer palette mid-gesture.
        if self.layer_palette.eye_sweep.is_some() && !ui.input(|i| i.pointer.primary_down()) {
            self.end_eye_sweep(cx);
        }
        self.canvas_area(ui, laid.center, cx, theme);
        if self.ready {
            // A divider straddles its two neighbours. Register it last so
            // the canvas cannot take the inner half of the grab area.
            self.dock.splitters(ui, &laid, theme);
            self.keep_layout(ui.ctx(), cx);
        }
    }
}
