//! Pointer, pen and touch input: the raw event stream read in order, and
//! which gesture each event drives. A brush stroke takes the pen's own
//! packets from `sue_platform::stylus::take_pen_samples` (see
//! `canvas/engine.rs`); nothing here reads a global "latest pressure".

use egui::{Event, Key, PointerButton, Pos2, Rect, Response, TouchPhase, Ui};
use sue_wm::AppletContext;

use super::view::on_screen;
use crate::modifier_keys::{Input, Keys};
use crate::studio::{Gesture, SuePaint};
use crate::tools::Tool;

mod cancel;
mod contacts;
use contacts::Pair;

/// A pen's lean on screen at `at` as a lean in the picture
/// (a sample's tilt): as long, pointing where that way on
/// screen goes in the picture (`to_picture`), so a turned or mirrored view
/// turns and mirrors it too. Upright (or unknown), none.
pub(super) fn lean_in_picture(
    lean: Option<[f32; 2]>,
    at: Pos2,
    to_picture: impl Fn(Pos2) -> Pos2,
) -> [f32; 2] {
    let Some([x, y]) = lean else {
        return [0.0, 0.0];
    };
    let length = x.hypot(y).min(1.0);
    if length <= 1e-6 {
        return [0.0, 0.0];
    }
    // A step of a hundred points that way, in the picture.
    let way = to_picture(at + egui::vec2(x, y) * (100.0 / length)) - to_picture(at);
    let reach = way.length();
    if !reach.is_finite() || reach <= 1e-6 {
        return [0.0, 0.0];
    }
    [way.x / reach * length, way.y / reach * length]
}

/// A pen's twist on screen at `at` (degrees clockwise) as a twist in the
/// picture: the way it points on screen, followed into the picture
/// (`to_picture`), so a turned view turns it and a mirrored view mirrors
/// it, as [`lean_in_picture`] does the lean. 0 to 360.
pub(super) fn twist_in_picture(twist: f32, at: Pos2, to_picture: impl Fn(Pos2) -> Pos2) -> f32 {
    let (sin, cos) = twist.to_radians().sin_cos();
    let way = to_picture(at + egui::vec2(cos, sin) * 100.0) - to_picture(at);
    if !way.x.is_finite() || !way.y.is_finite() || way.length() <= 1e-6 {
        return twist.rem_euclid(360.0);
    }
    way.y.atan2(way.x).to_degrees().rem_euclid(360.0)
}

/// The angle of a screen vector, in degrees.
pub(super) fn angle(v: egui::Vec2) -> f32 {
    v.y.atan2(v.x).to_degrees()
}

/// Whether `gesture` drags a handle of a box, a frame or a pin, whose
/// cursor stays the one it had under the pointer.
fn drags_a_handle(gesture: &Gesture) -> bool {
    matches!(
        gesture,
        Gesture::Transform { .. }
            | Gesture::Camera { .. }
            | Gesture::Keyed { .. }
            | Gesture::LightTable { .. }
            | Gesture::EndlessHold(_)
            | Gesture::Pin { .. }
    )
}

impl SuePaint {
    /// Follows the handle under the pointer (`hovered`, `hover_cursor`)
    /// while nothing is dragged and no key is held; keeps it while that
    /// handle is dragged, and drops it for any other gesture. Nothing is
    /// read during a stroke.
    fn follow_hover(&mut self, keys: Keys, viewport: Rect, size: [u32; 2], cx: &AppletContext<'_>) {
        match &self.gesture {
            None => {}
            Some(gesture) if drags_a_handle(gesture) => return,
            Some(_) => {
                self.hovered = None;
                self.hover_cursor = None;
                return;
            }
        }
        let found = self
            .pointer
            .filter(|pos| keys == Keys::NONE && viewport.contains(*pos))
            .and_then(|pos| self.hover_handle(pos, viewport, size, &cx.world.arena));
        (self.hovered, self.hover_cursor) = match found {
            Some((hovered, cursor)) => (hovered, Some(cursor)),
            None => (None, None),
        };
    }

    /// Keeps track of the fingers on the canvas. A second finger takes back
    /// the stroke the first one began (the fingers move the view instead);
    /// a quick tap of two fingers undoes, of three redoes, as in Clip
    /// Studio Paint on tablets.
    #[allow(
        clippy::too_many_arguments,
        reason = "one touch event and where it lands"
    )]
    fn track_touch(
        &mut self,
        id: u64,
        phase: TouchPhase,
        pos: Pos2,
        time: f64,
        viewport: Rect,
        size: [u32; 2],
        cx: &mut AppletContext<'_>,
    ) {
        let _ = size;
        if phase == TouchPhase::Start && !viewport.contains(pos) {
            return;
        }
        let view = self
            .docs
            .get(self.active)
            .map_or((1.0, egui::Vec2::ZERO, 0.), |doc| {
                (doc.view.zoom, doc.view.pan, doc.view.rotation)
            });
        match phase {
            TouchPhase::Start => {
                if self.touches.is_empty() {
                    self.touch_gesture = Some(crate::studio::TouchTap {
                        began: time,
                        most: 1,
                        travel: 0.0,
                        view,
                    });
                }
                self.touches.retain(|(known, _)| *known != id);
                self.touches.push((id, pos));
                if let Some(tap) = self.touch_gesture.as_mut() {
                    tap.most = tap.most.max(self.touches.len());
                }
                if self.touches.len() >= 2 {
                    // A second finger takes over as a pinch or a pan.
                    self.abandon_touch(cx);
                }
            }
            TouchPhase::Move => {
                if let Some((_, at)) = self.touches.iter_mut().find(|(known, _)| *known == id) {
                    let moved = at.distance(pos);
                    *at = pos;
                    if let Some(tap) = self.touch_gesture.as_mut() {
                        tap.travel += moved;
                    }
                }
            }
            TouchPhase::End | TouchPhase::Cancel => {
                if phase == TouchPhase::Cancel {
                    // Android can send Cancel then PointerGone with no
                    // matching release. Neither commit ink nor fire Undo.
                    self.touch_gesture = None;
                    self.abandon_touch(cx);
                }
                if let Some(tap) = &mut self.touch_gesture
                    && let Some((_, from)) = self.touches.iter().find(|(known, _)| *known == id)
                {
                    // Coalesced events may report the movement only on lift.
                    tap.travel += from.distance(pos);
                }
                self.touches.retain(|(known, _)| *known != id);
                // A tap: quick, the fingers all but still, and the view
                // neither zoomed nor moved (that was a pinch).
                if self.touches.is_empty()
                    && let Some(tap) = self.touch_gesture.take()
                    && phase == TouchPhase::End
                    && time - tap.began < 0.3
                    && tap.travel < 12.0
                    && (tap.view.0 - view.0).abs() <= tap.view.0 * 0.01
                    && (tap.view.1 - view.1).length() < 2.0
                    && (tap.view.2 - view.2).abs() < 0.5
                {
                    // Preferences, Touch gestures: what each tap does.
                    let does = |key: &str, default: &str| {
                        cx.rice().get_str(key).unwrap_or(default) != "none"
                    };
                    match tap.most {
                        2 if does("sue_paint.two_finger_tap", "undo") => self.run("edit.undo", cx),
                        3 if does("sue_paint.three_finger_tap", "redo") => {
                            self.run("edit.redo", cx)
                        }
                        _ => {}
                    }
                }
            }
        }
    }

    /// How hard the pen presses now, through the pen pressure curve: its
    /// latest packet in the stream, else the window's touch (its force),
    /// else evenly (a mouse). For tools that read the pen as it moves
    /// (Correct Line's redraw), not for brush strokes, which take every
    /// packet as it came.
    pub(super) fn pressing_now(&self) -> f32 {
        self.pen_stream
            .iter()
            .rev()
            .filter(|sample| sample.source.is_pen())
            .find_map(|sample| sample.pressure)
            .map(|raw| self.pen_curve.eval(raw.clamp(0.0, 1.0)))
            .or(self.pressure)
            .unwrap_or(1.0)
    }

    pub(crate) fn canvas_input_blocked(&self, ctx: &egui::Context) -> bool {
        !ctx.input(|input| input.focused)
            // The press that dismisses the mode list must not start a stroke.
            || self.layer_palette.blend_was_open
            || self.checking_cels()
            || self.dialog.is_some()
            || self.sheet.is_some()
            || self.touch_popup()
            || self.files.dialog_open()
            || self.menubar.is_open()
            || !self.ready
    }

    pub(super) fn canvas_input(
        &mut self,
        ui: &Ui,
        viewport: Rect,
        response: &Response,
        size: [u32; 2],
        cx: &mut AppletContext<'_>,
    ) {
        let ctx = ui.ctx().clone();
        let blocked = self.canvas_input_blocked(&ctx);
        let (events, space, time, dt, held) = ctx.input(|input| {
            (
                input.events.clone(),
                input.key_down(Key::Space),
                input.time,
                input.unstable_dt,
                input.modifiers,
            )
        });
        // The pointer left the canvas window (or there is none).
        let gone = ctx.pointer_hover_pos().is_none();
        // The pressure pad reads its own packets. Leave an existing
        // canvas gesture its last samples if a shortcut opened the pad.
        let calibrating = matches!(self.dialog, Some(crate::dialogs::Dialog::Pressure(_)));
        let mut presses = if calibrating && self.gesture.is_none() {
            self.pen_stream.clear();
            Vec::new()
        } else {
            self.engine_take_samples()
        };
        // The pen turned over to its eraser end picks the Eraser, and back
        // the tool before; only between strokes, so a stroke under way
        // finishes with the tool it began with.
        if !calibrating
            && self.eraser_end.follow(
                sue_platform::stylus::eraser(),
                self.gesture.is_some(),
                &mut self.toolbox,
            )
        {
            ctx.request_repaint();
        }
        // How far a handle reaches for a press: wider for a finger.
        self.grab_reach = super::marks::grab_reach(super::density(ui));
        // A readout asked for since the last frame starts its time now.
        if let Some(readout) = self.readout.as_mut()
            && readout.since.is_nan()
        {
            readout.since = time;
        }
        if matches!(self.gesture, Some(Gesture::World(_)))
            && (blocked || ctx.input(|i| i.key_pressed(Key::Escape)))
        {
            self.gesture = None;
        }
        // Esc while picking colors puts back the color from before the
        // press; the button's release then does nothing more.
        if let Some(Gesture::Pick { before, clear, .. }) = self.gesture
            && ctx.input(|input| input.key_pressed(Key::Escape))
        {
            self.set_drawing_color(before);
            self.transparent = clear;
            self.gesture = None;
        }
        // So do the lines of an endless canvas that are being dragged.
        if matches!(self.gesture, Some(Gesture::EndlessHold(_)))
            && ctx.input(|input| input.key_pressed(Key::Escape))
            && let Some(Gesture::EndlessHold(hold)) = self.gesture.take()
        {
            self.endless_hold_cancel(&hold);
        }
        // Studio Mode's modifier keys count as held.
        let held = held | self.touch.modifiers();
        self.modifiers = held;
        let space = (space || self.touch.space) && !ctx.text_edit_focused();
        // Spread this frame's pointer samples evenly over the frame's time,
        // so the stabilizer and flicks see the pen's real speed.
        let moves = events
            .iter()
            .filter(|event| matches!(event, Event::PointerMoved(_)))
            .count()
            .max(1);
        let frame = dt.clamp(0.001, 0.1);
        let step = frame / moves as f32;
        self.clock = (time - f64::from(frame), step);
        // Under a menu, popup, dialog or sheet the canvas neither paints
        // nor shows its brush (see sue_wm::cover).
        let layer = ui.layer_id();
        let launchers = crate::launchers::take(&ctx);
        let swipe_press = self.touch.swipe_press;
        let covered = |pos: Pos2| {
            swipe_press == Some(pos)
                || sue_wm::cover::covered(&ctx, layer, pos)
                || launchers.iter().any(|bar| bar.expand(2.0).contains(pos))
        };
        self.pointer = response.hover_pos().filter(|pos| !covered(*pos));
        let gestures = crate::studio_mode::Gestures::of(cx.rice());
        let mut pair = Pair::read(&self.touches);
        let mut lifted = false;
        let mut events = events.into_iter();
        while let Some(event) = events.next() {
            let event = match event {
                Event::Touch {
                    id,
                    phase,
                    pos,
                    force,
                    ..
                } => {
                    // Only the contacts that started here belong to this
                    // view. In particular, a resting hand must not cancel
                    // an identified pen or become one half of a pinch.
                    if phase == TouchPhase::Start {
                        if blocked
                            || !viewport.contains(pos)
                            || covered(pos)
                            || !self.accept_contact(id.0, cx)
                        {
                            continue;
                        }
                        if self.touches.is_empty() {
                            lifted = false;
                            self.pressure = None;
                        }
                    } else if !self.touches.iter().any(|(known, _)| *known == id.0) {
                        continue;
                    }
                    if !blocked && matches!(phase, TouchPhase::Start | TouchPhase::End) {
                        let now = if phase == TouchPhase::End {
                            Pair::at_lift(&self.touches, id.0, pos, events.as_slice())
                        } else {
                            Pair::read(&self.touches)
                        };
                        Pair::advance(pair, now, self, viewport, size, gestures, &covered);
                    }
                    self.track_touch(id.0, phase, pos, time, viewport, size, cx);
                    self.touch_seen(id.0, phase, force);
                    if phase != TouchPhase::Move {
                        pair = Pair::read(&self.touches);
                    }
                    match phase {
                        TouchPhase::Start | TouchPhase::Move => {
                            if let Some(force) = force {
                                self.pressure = Some(self.pen_curve.eval(force.clamp(0.0, 1.0)));
                            }
                        }
                        // Keep the final pressure through this release.
                        TouchPhase::End | TouchPhase::Cancel => lifted = true,
                    }
                    if self.touch.pen != Some(id.0) {
                        continue;
                    }
                    if lifted {
                        self.touch.pen = None;
                    }
                    let Some(event) = contacts::pen_event(phase, pos, held) else {
                        continue;
                    };
                    event
                }
                _ if self.touch.pen.is_some() => continue,
                other => other,
            };
            match event {
                Event::PointerButton {
                    pos,
                    button,
                    pressed: true,
                    modifiers,
                } => {
                    // A button above the drawing can change the layer,
                    // tool or selection before the next canvas frame.
                    if self.engine_ending() && (blocked || !viewport.contains(pos) || covered(pos))
                    {
                        self.engine_settle(cx);
                    }
                    // Change Canvas Size open: its box's handles take
                    // the press, though the dialog holds the rest.
                    if button == PointerButton::Primary
                        && self.gesture.is_none()
                        && viewport.contains(pos)
                        && !covered(pos)
                        && self.canvas_size_press(pos, viewport, size)
                    {
                        continue;
                    }
                    // Two fingers down are a pinch or a pan, never a stroke.
                    // A pen tapped quickly can come near, touch and go away
                    // within one frame: nothing is hovered by the frame's
                    // end, yet the touch was on the canvas.
                    if blocked
                        || (self.gesture.is_some() && !self.engine_ending())
                        || self.touches.len() >= 2
                        || !viewport.contains(pos)
                        || !(response.hovered() || gone || self.touch.pen.is_some())
                        || covered(pos)
                    {
                        continue;
                    }
                    // A palm can be cancelled and a pen take over within
                    // one frame. Follow that press now, after cancellation,
                    // even when the pen has already lifted by frame end.
                    if button == PointerButton::Primary && !calibrating {
                        let eraser = presses
                            .iter()
                            .position(|(at, _)| at.distance(pos) <= super::engine::NEAR)
                            .map_or_else(sue_platform::stylus::eraser, |index| {
                                presses.remove(index).1
                            });
                        if self.eraser_end.follow(eraser, false, &mut self.toolbox) {
                            ctx.request_repaint();
                        }
                    }
                    // Only an ordinary raster contact can wait in line.
                    // Decide after resolving the actual end of the pen.
                    let modifiers = modifiers | self.touch.modifiers();
                    let pan = button == PointerButton::Primary
                        && self.finger_moves_view(cx)
                        && self.transform.is_none()
                        && self.warp.is_none();
                    if self.engine_ending()
                        && (button != PointerButton::Primary
                            || pan
                            || space
                            || modifiers != egui::Modifiers::NONE
                            || !self.engine_can_follow(&cx.world.arena))
                    {
                        self.engine_settle(cx);
                    }
                    // A stroke is a drag, so the usual click-based change
                    // of keyboard focus need not run. Delete now belongs
                    // to the canvas, even after a timeline edit.
                    if let Some(focus) = ctx.memory(|m| m.focused())
                        && let Some(picture) = self.picture()
                        && let Some(sequence) = crate::anim::timeline(&cx.world.arena, picture)
                        && (0..sequence.tracks.len()).any(|track| {
                            egui::Id::unique(("timeline-cells", picture, track)) == focus
                        })
                    {
                        ctx.memory_mut(|memory| memory.surrender_focus(focus));
                    }
                    match button {
                        // Draw with Fingers affects painting. A single finger can still
                        // manipulate a transform or pin. Two fingers move the view.
                        PointerButton::Primary if pan => {
                            self.gesture = Some(Gesture::Pan { last: pos });
                        }
                        PointerButton::Primary => {
                            self.press(pos, modifiers, space, viewport, size, cx)
                        }
                        // The middle button scrolls and a right-click picks
                        // a color, as in Clip Studio Paint, unless the
                        // Modifier Key Settings give them other tools.
                        PointerButton::Middle => {
                            self.press_mouse_button(Input::Middle, pos, viewport, size, cx);
                        }
                        PointerButton::Secondary => {
                            let cutting = self.remove_cut_point();
                            if !cutting {
                                self.press_mouse_button(Input::Right, pos, viewport, size, cx);
                            }
                        }
                        _ => {}
                    }
                }
                Event::PointerGone if matches!(self.gesture, Some(Gesture::World(_))) => {
                    self.gesture = None;
                }
                Event::PointerMoved(pos) => {
                    self.clock.0 += f64::from(self.clock.1);
                    self.drag(pos, viewport, size, cx);
                }
                Event::PointerButton {
                    pos,
                    button,
                    pressed: false,
                    ..
                } => {
                    let _ = button;
                    if matches!(self.gesture, Some(Gesture::Engine(_))) {
                        // A brush stroke ends where the pen last was; the
                        // release is not a point of it.
                        self.engine_release(pos, viewport, size, cx);
                    } else if self.gesture.is_some() {
                        // Every other gesture ends where it was let go.
                        self.drag(pos, viewport, size, cx);
                        self.release(viewport, size, cx);
                    }
                }
                _ => {}
            }
        }
        if lifted {
            self.pressure = None;
        }
        if !blocked {
            let now = Pair::read(&self.touches);
            Pair::advance(pair, now, self, viewport, size, gestures, &covered);
        }
        // egui's zoom_delta also includes the whole window's pinch.
        // Only read it as a wheel or touchpad gesture without that pinch.
        let pinch = ctx.input(egui::InputState::multi_touch);
        if response.hovered() && !blocked && pinch.is_none() {
            let (scroll, zoom) = ctx.input(|input| (input.smooth_scroll_delta, input.zoom_delta()));
            let keys = Keys::of(held, space);
            if let Some(pointer) = response.hover_pos().filter(|pos| !covered(*pos)) {
                if (zoom - 1.0).abs() > 1e-4 && !keys.ctrl {
                    // Two fingers pinching on a touchpad always zoom.
                    if let Some(doc) = self.docs.get_mut(self.active) {
                        doc.view.zoom_at(viewport, size, pointer, zoom);
                    }
                } else if (zoom - 1.0).abs() > 1e-4 {
                    // Ctrl and the wheel come as a zoom: back to a turn of
                    // the wheel, for the row of Ctrl.
                    self.wheel(keys, zoom.ln() / 0.0025, 0.0, pointer, viewport, size, cx);
                } else if scroll.x != 0.0 || scroll.y != 0.0 {
                    // Shift and the wheel can come sideways.
                    let (amount, across) = if keys.shift {
                        (scroll.y + scroll.x, 0.0)
                    } else {
                        (scroll.y, scroll.x)
                    };
                    self.wheel(keys, amount, across, pointer, viewport, size, cx);
                }
            }
            // The handle under the pointer, lit, with the cursor of what
            // a drag there does; kept while that handle is dragged.
            self.follow_hover(keys, viewport, size, cx);
            // The cursor of the tool a press would go to: the one a held
            // key borrows.
            let tool = self.tool_under_keys(keys, cx);
            let icon = match (tool, &self.gesture) {
                (_, Some(Gesture::Pan { .. })) => egui::CursorIcon::Grabbing,
                // Sizing the brush: the outline stays where the drag
                // began, the pointer says the drag goes sideways.
                (_, Some(Gesture::BrushSize { .. })) => egui::CursorIcon::ResizeHorizontal,
                // Picking: the crosshair in the loupe's middle.
                (_, Some(Gesture::Pick { .. })) => egui::CursorIcon::Crosshair,
                (_, gesture)
                    if self.hover_cursor.is_some()
                        && gesture.as_ref().is_none_or(drags_a_handle) =>
                {
                    self.hover_cursor.unwrap_or_default()
                }
                (Tool::Hand, _) => egui::CursorIcon::Grab,
                (Tool::Zoom, _) => egui::CursorIcon::ZoomIn,
                (Tool::MoveLayer, _) => egui::CursorIcon::Move,
                (Tool::Fill, _) if self.toolbox.current().leftover_pen() => egui::CursorIcon::None,
                (tool, _) if tool.paints() => egui::CursorIcon::None,
                _ => egui::CursorIcon::Crosshair,
            };
            ctx.set_cursor_icon(icon);
        } else if self.gesture.is_none() {
            self.hovered = None;
            self.hover_cursor = None;
        }
        if let Some(doc) = self.docs.get(self.active) {
            self.on_screen = on_screen(&doc.view, viewport, size, ctx.pixels_per_point());
        }
        self.smart_shape(&ctx, viewport, size, cx);
        let visible = self.on_screen.0;
        // The new engine's stroke: this frame's samples to its worker, and
        // what it laid since the last frame.
        self.engine_frame(viewport, size, cx);
        if self.engine_ending() {
            // The worker is still laying a lifted stroke: a quiet mark.
            ctx.set_cursor_icon(egui::CursorIcon::Progress);
        }
        self.later_cursor(&ctx);
        if self.gesture.is_some() {
            ctx.request_repaint();
        } else if let Some(doc) = self.docs.get_mut(self.active) {
            // Between strokes, what was shown coarse or was off screen
            // comes to full detail, a little each frame.
            let tiles = 32 * crate::composite::workers();
            if doc.compositor.refine(&cx.world.arena, visible, tiles) {
                ctx.request_repaint();
            }
        }
        // Keep the exact view that will draw the picture, after wheel and pen input.
        if !blocked && let Some(doc) = self.doc().filter(|doc| doc.window.is_none()) {
            self.chrome.input = crate::view::CanvasInput::capture(
                doc,
                viewport,
                size,
                response,
                cx.world.arena.revision(),
            );
        }
    }
}
