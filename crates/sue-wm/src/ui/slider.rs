//! Sliders: the controls a person drags a value along.
//!
//! - [`slider`]: a horizontal track with a thin upright handle
//!   (`---[]---`), an optional label before it and a number field after
//!   it that types the same value.
//! - [`tall_slider`]: a vertical track whose top is the most, lit from the
//!   bottom up to a flat thumb on its side, as the quick sliders beside a canvas
//!   stand. Its opacity form fades from solid at the top to clear at the
//!   bottom over a checkerboard.
//! - [`range`]: one track with two handles, for a lowest and a highest
//!   value.
//! - [`wedge`]: a triangle that grows to the right, lit up to the value,
//!   as the compact size and opacity sliders of a tool's settings are
//!   drawn.
//!
//! Every one follows the pointer from where it went down, takes the
//! arrow keys while it holds focus (Page Up and Page Down ten steps, Home
//! and End the ends), slows to a tenth while Shift is held during a drag,
//! can map its values by their logarithm (sizes, where the small end needs
//! room), and reads, draws and names itself as the inputs of
//! [`super::input`] do.
//!
//! [`sheet`] draws all of them, in every state, for review.

use std::ops::RangeInclusive;

use egui::AsIdSalt;
use egui::epaint::Mesh;
use egui::{
    Color32, CursorIcon, Event, EventFilter, Id, IdSalt, Key, Modifiers, Painter, Pos2, Rect,
    Response, Role, Sense, Shape, Stroke, StrokeKind, Ui, UiBuilder, Vec2, WidgetInfo, pos2, vec2,
};

use super::input::{
    Look, NumberFace, SLOW, STATES, Table, begin_typing, command_held, command_held_in, control_id,
    ctrl_wheel_steps, disabled_ink, hit_rect, is_typing, line, mix, number_face, number_field,
    paint_number_face, paint_number_sample, reset_asked, side_padding, snapped,
};
use super::{Density, Radius, Space, TextRole, focus};
use crate::Theme;

/// Room kept at the ends of a track, as a share of the thumb, so the
/// thumb stays inside.
const GROW_PRESSED: f32 = 0.25;

/// A step of the keys, as a share of the track, when no step is given.
const KEY_SHARE: f64 = 0.01;

// ----- Values on a track --------------------------------------------------------

/// How values map onto a track: evenly, or by their logarithm.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scale {
    low: f64,
    high: f64,
    log: bool,
}

impl Scale {
    /// The scale of `range`, by the logarithm when `log` (and the range
    /// reaches above 0).
    #[must_use]
    pub fn new(range: &RangeInclusive<f64>, log: bool) -> Self {
        let (low, high) = (*range.start(), *range.end());
        let (low, high) = if low <= high {
            (low, high)
        } else {
            (high, low)
        };
        Self {
            low,
            high,
            log: log && high > 0.0,
        }
    }

    /// The lowest value a logarithmic track reaches before its very end,
    /// which is the low end itself.
    fn floor(self) -> f64 {
        if self.low > 0.0 {
            self.low
        } else {
            (self.high * 1e-6).max(f64::MIN_POSITIVE)
        }
    }

    /// Where `value` lies along the track, from 0 at the low end to 1.
    #[must_use]
    pub fn to_unit(self, value: f64) -> f64 {
        if self.high.partial_cmp(&self.low) != Some(std::cmp::Ordering::Greater)
            || !value.is_finite()
        {
            return 0.0;
        }
        let t = if self.log {
            let floor = self.floor();
            (value.max(floor).ln() - floor.ln()) / (self.high.ln() - floor.ln())
        } else {
            (value - self.low) / (self.high - self.low)
        };
        t.clamp(0.0, 1.0)
    }

    /// The value at `t` along the track.
    #[must_use]
    pub fn from_unit(self, t: f64) -> f64 {
        let t = t.clamp(0.0, 1.0);
        if self.log {
            if t <= 0.0 {
                return self.low;
            }
            let floor = self.floor();
            (floor.ln() + t * (self.high.ln() - floor.ln()))
                .exp()
                .clamp(self.low, self.high)
        } else {
            self.low + t * (self.high - self.low)
        }
    }

    /// `value` held inside the range.
    #[must_use]
    pub fn clamp(self, value: f64) -> f64 {
        value.clamp(self.low, self.high)
    }
}

/// `value` rounded to `decimals` digits, without a negative zero.
pub(super) fn rounded(value: f64, decimals: usize) -> f64 {
    let factor = 10_f64.powi(decimals.min(9) as i32);
    let value = (value * factor).round() / factor;
    if value == 0.0 { 0.0 } else { value }
}

/// What the keys asked of a slider that holds focus: steps (ten for a
/// page) and an end (`Some(true)` for End). Its arrows are its own while
/// it holds focus.
pub(super) fn keyed(ui: &Ui, id: Id, focused: bool) -> (i64, Option<bool>) {
    if !focused {
        return (0, None);
    }
    ui.memory_mut(|memory| {
        memory.set_focus_lock_filter(
            id,
            EventFilter {
                horizontal_arrows: true,
                vertical_arrows: true,
                ..EventFilter::default()
            },
        );
    });
    ui.input_mut(|input| {
        let mut press = |key| input.count_and_consume_key(Modifiers::NONE, key) as i64;
        let steps = press(Key::ArrowRight) + press(Key::ArrowUp)
            - press(Key::ArrowLeft)
            - press(Key::ArrowDown)
            + 10 * (press(Key::PageUp) - press(Key::PageDown));
        let end = if press(Key::End) > 0 {
            Some(true)
        } else if press(Key::Home) > 0 {
            Some(false)
        } else {
            None
        };
        (steps, end)
    })
}

/// `value` moved by `steps` keys: `step` each where one is given, else a
/// hundredth of the track, times `fraction` (a tenth for Shift and the
/// wheel), rounded to `decimals` digits and kept inside the range. Where
/// rounding would undo the move (a hundredth of a short track, or the
/// small end of a logarithmic one), each key moves one unit of the last
/// digit kept instead, so a key always moves a value that can move.
pub(super) fn stepped(
    value: f64,
    steps: i64,
    scale: Scale,
    step: Option<f64>,
    decimals: usize,
    fraction: f64,
) -> f64 {
    let moved = match step {
        Some(step) if step > 0.0 => value + steps as f64 * step * fraction,
        _ => scale.from_unit(scale.to_unit(value) + steps as f64 * KEY_SHARE * fraction),
    };
    let current = rounded(value, decimals);
    let mut next = rounded(moved, decimals);
    if steps != 0 && next == current {
        let unit = 10_f64.powi(-(decimals.min(9) as i32));
        next = rounded(current + steps as f64 * unit, decimals);
    }
    scale.clamp(next)
}

/// The value at `t` along the track of `scale`, rounded to `decimals`
/// digits and kept inside the range (rounding can leave it).
fn value_at(scale: Scale, t: f64, decimals: usize) -> f64 {
    scale.clamp(rounded(scale.from_unit(t), decimals))
}

/// Where along `track` the pointer holds the control behind `response`,
/// from 0 to 1 (bottom to top when `upright`). While Shift is held during
/// a drag it moves a tenth of the drag from `now` instead.
fn held_share(ui: &Ui, response: &Response, track: Rect, upright: bool, now: f64) -> Option<f64> {
    if !response.is_pointer_button_down_on() {
        return None;
    }
    let length = if upright {
        track.height()
    } else {
        track.width()
    }
    .max(1.0);
    if response.dragged() && ui.input(|input| input.modifiers.shift_only()) {
        let delta = response.drag_delta();
        let along = if upright { -delta.y } else { delta.x };
        return Some((now + f64::from(along / length) * SLOW).clamp(0.0, 1.0));
    }
    let at = response.interact_pointer_pos()?;
    let t = if upright {
        (track.bottom() - at.y) / length
    } else {
        (at.x - track.left()) / length
    };
    Some(f64::from(t).clamp(0.0, 1.0))
}

// ----- How sliders are painted ----------------------------------------------------

/// The thickness of a horizontal track at `density`:
/// [`SLIDER_TRACK`](super::SLIDER_TRACK) (4), 6 on touch.
fn rail(density: Density) -> f32 {
    match density {
        Density::Compact | Density::Regular => super::SLIDER_TRACK,
        Density::Touch => 6.0,
    }
}

/// The size of the upright thumb at `density`:
/// [`SLIDER_THUMB`](super::SLIDER_THUMB) (12 by 16), larger on touch.
fn handle(density: Density) -> Vec2 {
    match density {
        Density::Compact | Density::Regular => Vec2::from(super::SLIDER_THUMB),
        Density::Touch => vec2(16.0, 28.0),
    }
}

/// The colors of a track: the part beyond the value (`hover`), the part
/// up to it (`text`).
fn track_colors(theme: &Theme, look: Look) -> (Color32, Color32) {
    if !look.enabled {
        let ink = disabled_ink(theme);
        return (mix(theme.border, ink, 0.4), ink);
    }
    (theme.fill_hover(), theme.text)
}

/// The fill of a handle or a knob.
fn grip_fill(theme: &Theme, look: Look) -> Color32 {
    if look.enabled {
        theme.text
    } else {
        disabled_ink(theme)
    }
}

/// How much larger a handle draws than at rest: never, nothing moves.
fn grow(_look: Look) -> f32 {
    1.0
}

/// Paints a horizontal track over `track`, lit from the left up to `t`
/// (or from `from` to `t`, for a range).
fn paint_rail(painter: &Painter, track: Rect, from: f32, t: f32, theme: &Theme, look: Look) {
    let track = super::snap_rect(track);
    let radius = 0.0;
    let (rest, lit) = track_colors(theme, look);
    painter.rect_filled(track, radius, rest);
    let x = |share: f32| track.left() + share.clamp(0.0, 1.0) * track.width();
    let part = Rect::from_min_max(pos2(x(from), track.top()), pos2(x(t), track.bottom()));
    if part.width() > 0.0 {
        painter.rect_filled(part, radius, lit);
    }
}

/// Paints a color slider's track: `stops` spread evenly along it, as
/// tall as half a handle so the colors read, with a hairline around it.
/// A disabled one is dimmed.
fn paint_gradient_rail(
    painter: &Painter,
    track: Rect,
    stops: &[Color32],
    density: Density,
    theme: &Theme,
    look: Look,
) {
    let band = Rect::from_center_size(
        track.center(),
        vec2(track.width(), (handle(density).y / 2.0).max(track.height())),
    );
    let dim = if look.enabled { 1.0 } else { 0.4 };
    let mut mesh = Mesh::default();
    let last = (stops.len() - 1) as f32;
    for (index, stop) in stops.iter().enumerate() {
        let x = band.left() + band.width() * index as f32 / last;
        let color = stop.gamma_multiply(dim);
        mesh.colored_vertex(pos2(x, band.top()), color);
        mesh.colored_vertex(pos2(x, band.bottom()), color);
        if index > 0 {
            let at = u32::try_from(index * 2).unwrap_or(u32::MAX);
            mesh.add_triangle(at - 2, at - 1, at);
            mesh.add_triangle(at - 1, at, at + 1);
        }
    }
    painter.add(Shape::mesh(mesh));
    painter.rect_stroke(band, 0.0, theme.hairline(), StrokeKind::Outside);
}

/// Paints the upright thumb centered on `center`: a rectangle with
/// [`Radius::Xs`] corners in `text` with a one-pixel `border` outline,
/// and its focus ring.
fn paint_handle(painter: &Painter, center: Pos2, density: Density, theme: &Theme, look: Look) {
    paint_thumb(painter, center, handle(density), theme, look);
}

/// Paints a thumb of `size` centered on `center`.
fn paint_thumb(painter: &Painter, center: Pos2, size: Vec2, theme: &Theme, look: Look) {
    let size = size * grow(look);
    let rect = super::snap_rect(Rect::from_center_size(center, size));
    let radius = theme.radius(Radius::Xs);
    if look.focus > 0.0 {
        // The focus ring, inside the thumb's edge as every control's is.
        painter.rect(
            rect,
            radius,
            grip_fill(theme, look),
            theme.focus_stroke(),
            StrokeKind::Inside,
        );
    } else {
        painter.rect(
            rect,
            radius,
            grip_fill(theme, look),
            Stroke::new(super::hairline_width(), theme.border),
            StrokeKind::Outside,
        );
    }
}

/// Paints the thumb of a tall slider on `center`: the slider's thumb
/// on its side, `half` across from the middle.
fn paint_knob(painter: &Painter, center: Pos2, half: f32, theme: &Theme, look: Look) {
    let thumb = Vec2::from(super::SLIDER_THUMB);
    let size = vec2((half * 2.0).max(thumb.y), thumb.x);
    paint_thumb(painter, center, size, theme, look);
}

/// Where the track of a slider lies in `room`: centered on its height,
/// inset at the ends by half a handle so the handle stays inside.
fn rail_in(room: Rect, density: Density) -> Rect {
    let inset = handle(density).x * (1.0 + GROW_PRESSED) / 2.0 + 1.5;
    Rect::from_center_size(
        room.center(),
        vec2((room.width() - inset * 2.0).max(1.0), rail(density)),
    )
}

/// Paints the label of a slider as every value row's label is painted
/// (Body, muted), cut short to `room`.
fn paint_label(painter: &Painter, room: Rect, text: &str, theme: &Theme, look: Look) {
    let ink = if look.enabled {
        theme.text_muted()
    } else {
        disabled_ink(theme)
    };
    super::property::paint_row_label(painter, theme, room, text, ink);
}

// ----- The slider ----------------------------------------------------------------

/// A horizontal slider. Made by [`slider`].
#[must_use = "a slider is drawn by `show`"]
pub struct Slider<'a> {
    salt: IdSalt,
    value: &'a mut f64,
    range: RangeInclusive<f64>,
    label: &'a str,
    show_label: bool,
    label_width: Option<f32>,
    field: bool,
    suffix: &'a str,
    decimals: usize,
    step: Option<f64>,
    log: bool,
    enabled: bool,
    width: Option<f32>,
    gradient: &'a [Color32],
    angle: Option<super::Zero>,
    default: Option<f64>,
}

/// A slider that holds `value` inside `range`. `salt` names it among the
/// controls of its `Ui`.
pub fn slider(salt: impl AsIdSalt, value: &mut f64, range: RangeInclusive<f64>) -> Slider<'_> {
    Slider {
        salt: IdSalt::new(salt),
        value,
        range,
        label: "",
        show_label: false,
        label_width: None,
        field: true,
        suffix: "",
        decimals: 0,
        step: None,
        log: false,
        enabled: true,
        width: None,
        gradient: &[],
        angle: None,
        default: None,
    }
}

impl<'a> Slider<'a> {
    /// Writes `label` before the track, and names it so for assistive
    /// technology.
    pub fn label(mut self, label: &'a str) -> Self {
        self.label = label;
        self.show_label = true;
        self
    }

    /// Names it `name` for assistive technology without writing it, where
    /// a label beside it says what it is.
    pub fn name(mut self, name: &'a str) -> Self {
        self.label = name;
        self.show_label = false;
        self
    }

    /// How wide the label is, so the bars of a column line up.
    pub fn label_width(mut self, width: f32) -> Self {
        self.label_width = Some(width);
        self
    }

    /// Whether it is a value bar, the number inside it, dragged and typed
    /// (it is unless told otherwise), or a bare track with a thumb.
    pub fn field(mut self, field: bool) -> Self {
        self.field = field;
        self
    }

    /// The unit the bar shows after the number.
    pub fn suffix(mut self, suffix: &'a str) -> Self {
        self.suffix = suffix;
        self
    }

    /// How many digits after the decimal separator it keeps.
    pub fn decimals(mut self, decimals: usize) -> Self {
        self.decimals = decimals.min(9);
        self
    }

    /// What one arrow key adds, and what a drag with Ctrl held snaps to.
    /// Without it, a key moves a hundredth of the track and Ctrl snaps to
    /// round values about a twentieth of the range apart.
    pub fn step(mut self, step: f64) -> Self {
        self.step = Some(step.abs());
        self
    }

    /// Maps the values by their logarithm, so the low end gets as much
    /// room as the high end (sizes).
    pub fn logarithmic(mut self) -> Self {
        self.log = true;
        self
    }

    /// Whether it can be used.
    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    /// Makes it `width` wide, label included. Without it, it is as wide as
    /// the room it is shown in.
    pub fn width(mut self, width: f32) -> Self {
        self.width = Some(width);
        self
    }

    /// Paints the track as the colors `stops`, spread evenly from its
    /// start to its end, instead of the theme's rail: what each place on
    /// a color slider gives. Two stops at least; fewer leave the rail.
    pub fn gradient(mut self, stops: &'a [Color32]) -> Self {
        self.gradient = stops;
        self
    }

    /// Puts a small [angle dial](super::angle_dial) inside the start of
    /// the bar (before the track of a bare slider), for an angle: it shows
    /// the way the value points (zero as `zero` says) and turns it by a
    /// drag around it, while the bar keeps the straight drag and the
    /// typing. The bar starts and ends where its neighbours' do.
    pub fn angle(mut self, zero: super::Zero) -> Self {
        self.angle = Some(zero);
        self
    }

    /// The value it goes back to on Ctrl+click and from its right-click
    /// menu, marked on the track by a tick. Without it, it has neither.
    pub fn default_value(mut self, value: f64) -> Self {
        self.default = Some(value);
        self
    }

    /// The width of the label at `density`, when it shows one.
    fn label_room(&self, theme: &Theme) -> f32 {
        if self.show_label {
            self.label_width
                .unwrap_or_else(|| theme.space(Space::P32) + theme.space(Space::P24))
        } else {
            0.0
        }
    }

    /// Shows it in the layout of `ui`. `changed()` on the response says
    /// the value changed, by dragging, the keys or typing;
    /// `drag_stopped()` says a drag ended.
    pub fn show(self, ui: &mut Ui, theme: &Theme) -> Response {
        let density = Density::of(ui);
        let width = match self.width {
            Some(width) => width,
            None if ui.available_width().is_finite() => ui.available_width(),
            None => density.control_height() * 8.0,
        };
        let rect = ui.allocate_space(vec2(width, density.control_height())).1;
        self.show_at(ui, rect, theme)
    }

    /// Shows it at `rect`, where the caller lays things out by hand.
    pub fn show_at(self, ui: &mut Ui, rect: Rect, theme: &Theme) -> Response {
        if self.field {
            self.show_bar(ui, rect, theme)
        } else {
            self.show_track(ui, rect, theme)
        }
    }

    /// The dial of an angle slider, shown at `place`; the value follows
    /// it while it turns.
    fn show_dial(&mut self, ui: &mut Ui, place: Rect, enabled: bool, theme: &Theme) -> Response {
        let scale = Scale::new(&self.range, self.log);
        let mut turned = *self.value;
        let dial = super::angle_dial((self.salt, "sue-dial"), &mut turned)
            .wheel(false)
            .zero(self.angle.unwrap_or(super::Zero::Right))
            .range(scale.low..=scale.high)
            .decimals(self.decimals)
            .label(self.label)
            .enabled(enabled)
            .show_at(ui, place, theme);
        if dial.response.changed() {
            *self.value = turned;
        }
        dial.response
    }

    /// The value bar: one inset body, lit up to the value, the number
    /// inside at its right end.
    fn show_bar(mut self, ui: &mut Ui, rect: Rect, theme: &Theme) -> Response {
        let density = Density::of(ui);
        let id = control_id(ui, self.salt);
        let field_id = control_id(ui, IdSalt::new((self.salt, "sue-field")));
        let enabled = self.enabled && ui.is_enabled();
        let scale = Scale::new(&self.range, self.log);
        let geometry = BarGeometry::new(
            rect,
            self.label_room(theme),
            self.angle.is_some(),
            density,
            theme,
        );
        if geometry.label.width() > 0.0 {
            let ink = if enabled {
                theme.text_muted()
            } else {
                disabled_ink(theme)
            };
            super::property::row_label(ui, theme, geometry.label, self.label, ink);
        }
        let old = *self.value;
        let typing = enabled && is_typing(ui, field_id);
        let mut response = if typing {
            // Typed: the number field of the same value, over the whole
            // bar, until Enter, Escape or a click elsewhere.
            let mut typed = *self.value;
            let mut field = number_field((self.salt, "sue-field"), &mut typed)
                .range(scale.low..=scale.high)
                .decimals(self.decimals)
                .step(self.step.unwrap_or(10_f64.powi(-(self.decimals as i32))))
                .suffix(self.suffix)
                .label(self.label)
                .enabled(enabled);
            if self.log {
                field = field.logarithmic();
            }
            let field = field.show_at(ui, geometry.bar, theme);
            if field.changed() {
                *self.value = typed;
            }
            field
        } else {
            self.bar_input(ui, id, field_id, &geometry, enabled, theme)
        };
        let mut dial_response = None;
        if !typing {
            if enabled && (response.hovered() || response.dragged()) {
                ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
            }
            let look = Look::of(ui, &response, enabled, false);
            let look = Look {
                pressed: look.pressed || response.dragged(),
                ..look
            };
            let face = BarFace {
                t: scale.to_unit(*self.value) as f32,
                default: self.default.map(|value| scale.to_unit(value) as f32),
                gradient: self.gradient,
                value: (*self.value, self.decimals),
                suffix: self.suffix,
            };
            paint_bar(ui.painter(), &geometry, &face, density, theme, look);
            // The dial over the start of the bar, painted after it. A turn
            // of the dial shows on the bar in the next frame, asked for
            // at once.
            if let Some(place) = geometry.dial {
                let before = *self.value;
                dial_response = Some(self.show_dial(ui, place, enabled, theme));
                if *self.value != before {
                    ui.ctx().request_repaint();
                }
            }
        }
        if *self.value != old {
            response.mark_changed();
        }
        if !typing {
            let (label, value) = (self.label, *self.value);
            response.widget_info(|| WidgetInfo::slider(enabled, value, label));
        }
        match dial_response {
            Some(dial) => response.union(dial),
            None => response,
        }
    }

    /// What the pointer, the keys and the wheel do to a value bar that is
    /// not being typed in: a sideways drag moves the value from where it
    /// was, a short click starts typing, a digit typed while it holds
    /// focus starts typing with that digit.
    fn bar_input(
        &mut self,
        ui: &mut Ui,
        id: Id,
        field_id: Id,
        geometry: &BarGeometry,
        enabled: bool,
        theme: &Theme,
    ) -> Response {
        let density = Density::of(ui);
        let scale = Scale::new(&self.range, self.log);
        let sense = if enabled {
            Sense::click_and_drag()
        } else {
            Sense::hover()
        };
        let response = ui
            .interact(hit_rect(geometry.bar, density.min_hit()), id, sense)
            .with_new_rect(geometry.bar);
        if !enabled {
            return response;
        }
        let (shift, ctrl) = ui.input(|input| (input.modifiers.shift, command_held_in(input)));
        // The drag: relative, from the value it had, never a jump to the
        // press. The bar's lit part follows the pointer.
        let held_key = id.with("sue-bar-held");
        if response.dragged()
            && let Some(at) = ui.input(|input| input.pointer.latest_pos())
        {
            let mut held: BarHeld = ui.data(|data| data.get_temp(held_key)).unwrap_or_else(|| {
                let from = ui.input(|input| input.pointer.press_origin()).unwrap_or(at);
                let touch = density == Density::Touch || ui.input(egui::InputState::any_touches);
                let moved = at - from;
                BarHeld {
                    raw: scale.to_unit(*self.value),
                    last: from,
                    scroll: touch && moved.y.abs() > moved.x.abs(),
                }
            });
            if held.scroll {
                // A finger that went up or down scrolls the palette.
                ui.scroll_with_delta(vec2(0.0, at.y - held.last.y));
            } else {
                let length = f64::from(geometry.area.width().max(1.0));
                let slow = if shift { SLOW } else { 1.0 };
                held.raw =
                    (held.raw + f64::from(at.x - held.last.x) / length * slow).clamp(0.0, 1.0);
                let mut value = value_at(scale, held.raw, self.decimals);
                if ctrl {
                    value = scale.clamp(snapped(
                        value,
                        (scale.low, scale.high),
                        scale.log,
                        self.step,
                        self.decimals,
                        shift,
                    ));
                }
                *self.value = value;
            }
            held.last = at;
            ui.data_mut(|data| data.insert_temp(held_key, held));
        } else {
            ui.data_mut(|data| data.remove_temp::<BarHeld>(held_key));
        }
        // Back to the default, or a short click: typing.
        if reset_asked(ui, &response, self.default, theme) {
            if let Some(default) = self.default {
                *self.value = scale.clamp(default);
            }
        } else if response.clicked() && !ctrl {
            let held_for = ui
                .input(|input| input.time - input.pointer.press_start_time().unwrap_or(input.time));
            if held_for <= TYPE_CLICK {
                begin_typing(ui, field_id, None, *self.value);
            }
        }
        // The keys, while it holds focus.
        let focused = response.has_focus();
        let (steps, end) = keyed(ui, id, focused);
        if steps != 0 {
            *self.value = stepped(*self.value, steps, scale, self.step, self.decimals, 1.0);
        }
        if let Some(end) = end {
            *self.value = if end { scale.high } else { scale.low };
        }
        if focused {
            let started = ui.input_mut(|input| {
                if input.consume_key(Modifiers::NONE, Key::Enter)
                    || input.consume_key(Modifiers::NONE, Key::F2)
                {
                    return Some(None);
                }
                let mut text = None;
                input.events.retain(|event| match event {
                    Event::Text(typed) if text.is_none() && starts_a_number(typed) => {
                        text = Some(typed.clone());
                        false
                    }
                    _ => true,
                });
                text.map(Some)
            });
            if let Some(text) = started {
                begin_typing(ui, field_id, text, *self.value);
            }
        }
        // Ctrl and the wheel, with the pointer over it (its dial too).
        if !response.dragged() {
            let over = ui.rect_contains_pointer(geometry.bar);
            let (steps, fine) = ctrl_wheel_steps(ui, id, over);
            if steps != 0 {
                let fraction = if fine { SLOW } else { 1.0 };
                *self.value = stepped(
                    *self.value,
                    steps,
                    scale,
                    self.step,
                    self.decimals,
                    fraction,
                );
            }
        }
        response
    }

    /// The bare track with its thumb (`field(false)`).
    fn show_track(mut self, ui: &mut Ui, rect: Rect, theme: &Theme) -> Response {
        let density = Density::of(ui);
        let id = control_id(ui, self.salt);
        let enabled = self.enabled && ui.is_enabled();
        let scale = Scale::new(&self.range, self.log);
        let gap = theme.space(Space::P8);
        let label_room = self.label_room(theme);
        let mut left = rect.left();
        let label_rect = Rect::from_min_size(rect.min, vec2(label_room, rect.height()));
        if label_room > 0.0 {
            left += label_room + gap;
        }
        let right = rect.right();
        // An angle's dial, as tall as the row leaves room for, first.
        let dial_rect = self.angle.map(|_| {
            let side = (rect.height() - 4.0).clamp(12.0, density.row());
            let dial =
                Rect::from_center_size(pos2(left + side / 2.0, rect.center().y), Vec2::splat(side));
            left += side + gap;
            dial
        });
        let room = Rect::from_min_max(pos2(left, rect.top()), pos2(right.max(left), rect.bottom()));
        let track = rail_in(room, density);
        let sense = if enabled {
            Sense::click_and_drag()
        } else {
            Sense::hover()
        };
        let mut response = ui
            .interact(hit_rect(room, density.min_hit()), id, sense)
            .with_new_rect(room);
        let old = *self.value;
        let now = scale.to_unit(old);
        let ctrl = command_held(ui);
        // A Ctrl press waits: a click goes back to the default, a drag
        // snaps.
        let waits = ctrl && self.default.is_some() && !response.dragged();
        if enabled
            && !waits
            && let Some(t) = held_share(ui, &response, track, false, now)
        {
            *self.value = settle(scale, t, self.decimals, self.step, ui);
        }
        if enabled
            && reset_asked(ui, &response, self.default, theme)
            && let Some(default) = self.default
        {
            *self.value = scale.clamp(default);
        }
        let (steps, end) = keyed(ui, id, enabled && response.has_focus());
        if steps != 0 {
            *self.value = stepped(*self.value, steps, scale, self.step, self.decimals, 1.0);
        }
        if let Some(end) = end {
            *self.value = if end { scale.high } else { scale.low };
        }
        if enabled && !response.dragged() {
            let (steps, fine) = ctrl_wheel_steps(ui, id, ui.rect_contains_pointer(room));
            if steps != 0 {
                let fraction = if fine { SLOW } else { 1.0 };
                *self.value = stepped(
                    *self.value,
                    steps,
                    scale,
                    self.step,
                    self.decimals,
                    fraction,
                );
            }
        }
        let dial_response = dial_rect.map(|place| self.show_dial(ui, place, enabled, theme));
        let look = Look::of(ui, &response, enabled, false);
        let look = Look {
            pressed: look.pressed || response.dragged(),
            ..look
        };
        if label_room > 0.0 {
            let ink = if enabled {
                theme.text_muted()
            } else {
                disabled_ink(theme)
            };
            super::property::row_label(ui, theme, label_rect, self.label, ink);
        }
        let painter = ui.painter();
        let t = scale.to_unit(*self.value) as f32;
        if self.gradient.len() >= 2 {
            paint_gradient_rail(painter, track, self.gradient, density, theme, look);
        } else {
            paint_rail(painter, track, 0.0, t, theme, look);
        }
        if let Some(default) = self.default {
            paint_default_tick(
                painter,
                track,
                scale.to_unit(default) as f32,
                density,
                theme,
                look,
            );
        }
        paint_handle(
            painter,
            pos2(track.left() + t * track.width(), track.center().y),
            density,
            theme,
            look,
        );
        if *self.value != old {
            response.mark_changed();
        }
        let (label, value) = (self.label, *self.value);
        response.widget_info(|| WidgetInfo::slider(enabled, value, label));
        // A drag of the dial ends as a drag of the track does.
        match dial_response {
            Some(dial) => response.union(dial),
            None => response,
        }
    }
}

/// How long a press on a value bar may last and still start typing when
/// it lets go without moving, in seconds.
const TYPE_CLICK: f64 = 0.4;

/// `true` when `text`, typed into a value bar that holds focus, starts a
/// number or a sum, so it starts typing.
fn starts_a_number(text: &str) -> bool {
    text.chars()
        .next()
        .is_some_and(|c| c.is_ascii_digit() || "-.,*/+(".contains(c))
}

/// What a drag on a value bar holds between frames: the unsnapped share
/// of the track it reached, where the pointer was, and whether it turned
/// out to be a finger scrolling the palette instead.
#[derive(Clone, Copy, Debug, Default)]
struct BarHeld {
    raw: f64,
    last: Pos2,
    scroll: bool,
}

/// Where the parts of a value bar lie.
#[derive(Clone, Copy, Debug, PartialEq)]
struct BarGeometry {
    /// The label before it (no width without one).
    label: Rect,
    /// The bar: its body, its hit and where typing shows.
    bar: Rect,
    /// An angle's dial, inside the start of the bar.
    dial: Option<Rect>,
    /// The part of the bar the value is lit along: all of it, or what
    /// the dial leaves.
    area: Rect,
}

impl BarGeometry {
    fn new(rect: Rect, label_room: f32, angle: bool, density: Density, theme: &Theme) -> Self {
        let gap = theme.space(Space::P8);
        let label = Rect::from_min_size(rect.min, vec2(label_room, rect.height()));
        let left = if label_room > 0.0 {
            rect.left() + label_room + gap
        } else {
            rect.left()
        };
        let bar = Rect::from_min_max(
            pos2(left, rect.top()),
            pos2(rect.right().max(left), rect.bottom()),
        );
        let inset = 2.0;
        let dial = angle.then(|| {
            let side = (bar.height() - inset * 2.0).clamp(12.0, density.row());
            Rect::from_center_size(
                pos2(bar.left() + inset + side / 2.0, bar.center().y),
                Vec2::splat(side),
            )
        });
        let area = match dial {
            Some(dial) => Rect::from_min_max(
                pos2((dial.right() + inset).min(bar.right()), bar.top()),
                bar.max,
            ),
            None => bar,
        };
        Self {
            label,
            bar,
            dial,
            area,
        }
    }
}

/// What a value bar shows.
struct BarFace<'a> {
    /// How far along it the value lies, 0 to 1.
    t: f32,
    /// How far along the default lies, if it has one.
    default: Option<f32>,
    /// A color slider's stops (fewer than two for none).
    gradient: &'a [Color32],
    /// The value and the digits it keeps.
    value: (f64, usize),
    /// Its unit.
    suffix: &'a str,
}

/// Paints a value bar: the inset body over the bar, lit in the chosen
/// fill up to the value (or a color slider's band), a hairline in the
/// text color at the value's edge, a tick at the default and the number
/// at its right end.
fn paint_bar(
    painter: &Painter,
    geometry: &BarGeometry,
    face: &BarFace<'_>,
    density: Density,
    theme: &Theme,
    look: Look,
) {
    let bar = super::snap_rect(geometry.bar);
    let radius = theme.radius(Radius::Md);
    let pixel = super::hairline_width();
    let edge = if !look.enabled {
        theme.border
    } else if look.pressed {
        theme.border_strong()
    } else {
        mix(theme.border, theme.border_strong(), look.hover * 0.5)
    };
    painter.rect_filled(bar, radius, theme.void);
    let starts_at_bar = geometry.dial.is_none();
    let inner = Rect::from_min_max(
        pos2(
            if starts_at_bar {
                bar.left() + pixel
            } else {
                super::snap(geometry.area.left())
            },
            bar.top() + pixel,
        ),
        pos2(bar.right() - pixel, bar.bottom() - pixel),
    );
    let t = face.t.clamp(0.0, 1.0);
    let x = super::snap(inner.left() + t * inner.width());
    let inner_radius = (radius - pixel).max(0.0);
    let gradient = face.gradient.len() >= 2;
    let lit = if look.enabled {
        theme.fill_value()
    } else {
        mix(theme.void, disabled_ink(theme), 0.25)
    };
    if gradient {
        paint_band(painter, inner, face.gradient, look);
    } else if x > inner.left() {
        let round = if starts_at_bar { inner_radius } else { 0.0 };
        let end = if x >= inner.right() - 0.5 {
            inner_radius
        } else {
            0.0
        };
        let corners = egui::CornerRadius {
            nw: round as u8,
            sw: round as u8,
            ne: end as u8,
            se: end as u8,
        };
        painter.rect_filled(
            Rect::from_min_max(inner.min, pos2(x, inner.bottom())),
            corners,
            lit,
        );
    }
    painter.rect_stroke(bar, radius, Stroke::new(pixel, edge), StrokeKind::Inside);
    if let Some(default) = face.default {
        let at = super::snap(inner.left() + default.clamp(0.0, 1.0) * inner.width()) + pixel / 2.0;
        let tick = if look.enabled {
            theme.border_active
        } else {
            mix(theme.border, disabled_ink(theme), 0.4)
        };
        painter.line_segment(
            [pos2(at, inner.top() + 2.0), pos2(at, inner.bottom() - 2.0)],
            Stroke::new(pixel, tick),
        );
    }
    // Where the number lies, so the edge's line never runs through it
    // (the lit part's own edge shows the value there).
    let padding = side_padding(theme, density);
    let number_room = Rect::from_min_max(pos2(geometry.area.left(), bar.top()), bar.max);
    let shown = number_face(
        painter,
        theme,
        face.value,
        face.suffix,
        (number_room.width() - padding * 2.0).max(0.0),
    );
    let number_width = face_width(painter, theme, &shown, face.suffix);
    let number_left = number_room.right() - padding - number_width;
    // The value's edge, a hairline in the text color (with the page on
    // either side of it over a color band, so it reads on any color).
    let ink = if look.enabled {
        theme.text
    } else {
        disabled_ink(theme)
    };
    let width = if look.pressed { 2.0 } else { 1.0 } * pixel;
    let line_x = (x + width / 2.0).clamp(inner.left() + width / 2.0, inner.right() - width / 2.0);
    if gradient {
        painter.line_segment(
            [pos2(line_x, inner.top()), pos2(line_x, inner.bottom())],
            Stroke::new(width + pixel * 2.0, theme.void),
        );
    }
    let under_number = !gradient && line_x >= number_left - padding / 2.0;
    // Drawn at every value, 0 included (on the bar's left end then).
    if !under_number {
        painter.line_segment(
            [pos2(line_x, inner.top()), pos2(line_x, inner.bottom())],
            Stroke::new(width, ink),
        );
    }
    // The number at the right end; over a color band it sits on a plate
    // of the page so it reads.
    let mut under = if x >= number_left { lit } else { theme.void };
    if gradient {
        let plate = Rect::from_min_max(
            pos2((number_left - padding).max(inner.left()), inner.top() + 2.0),
            pos2(inner.right() - 2.0, inner.bottom() - 2.0),
        );
        painter.rect_filled(
            plate,
            theme.radius(Radius::Xs),
            theme.void.gamma_multiply(0.85),
        );
        under = theme.void;
    }
    paint_number_face(
        painter,
        number_room,
        theme,
        density,
        face.value,
        face.suffix,
        look,
        under,
    );
    focus::paint_focus_ring(painter, bar, radius, look.focus, theme);
}

/// The width a number face takes, its unit included.
fn face_width(painter: &Painter, theme: &Theme, face: &NumberFace, suffix: &str) -> f32 {
    let role = if face.small {
        TextRole::Caption
    } else {
        TextRole::Body
    };
    let number = line(painter, &face.number, theme.text_font(role), f32::INFINITY)
        .size()
        .x;
    let unit = if face.unit {
        line(
            painter,
            suffix,
            theme.text_font(TextRole::Caption),
            f32::INFINITY,
        )
        .size()
        .x + theme.space(Space::P4)
    } else {
        0.0
    };
    number + unit
}

/// Paints a color slider's stops evenly across `band`, dimmed when it
/// cannot be used.
fn paint_band(painter: &Painter, band: Rect, stops: &[Color32], look: Look) {
    let dim = if look.enabled { 1.0 } else { 0.4 };
    let mut mesh = Mesh::default();
    let last = (stops.len() - 1) as f32;
    for (index, stop) in stops.iter().enumerate() {
        let x = band.left() + band.width() * index as f32 / last;
        let color = stop.gamma_multiply(dim);
        mesh.colored_vertex(pos2(x, band.top()), color);
        mesh.colored_vertex(pos2(x, band.bottom()), color);
        if index > 0 {
            let at = u32::try_from(index * 2).unwrap_or(u32::MAX);
            mesh.add_triangle(at - 2, at - 1, at);
            mesh.add_triangle(at - 1, at, at + 1);
        }
    }
    painter.add(Shape::mesh(mesh));
}

/// Paints the tick of a default on a horizontal `track` at `t`: a
/// hairline in `border_active` as tall as the thumb, under it.
fn paint_default_tick(
    painter: &Painter,
    track: Rect,
    t: f32,
    density: Density,
    theme: &Theme,
    look: Look,
) {
    let x = super::snap(track.left() + t.clamp(0.0, 1.0) * track.width())
        + super::hairline_width() / 2.0;
    let half = handle(density).y / 2.0;
    let ink = if look.enabled {
        theme.border_active
    } else {
        mix(theme.border, disabled_ink(theme), 0.4)
    };
    painter.line_segment(
        [
            pos2(x, track.center().y - half),
            pos2(x, track.center().y + half),
        ],
        Stroke::new(super::hairline_width(), ink),
    );
}

/// The value a press or drag at `t` along a track gives: rounded, held in
/// range and, with Ctrl held, snapped (see [`snapped`]).
fn settle(scale: Scale, t: f64, decimals: usize, step: Option<f64>, ui: &Ui) -> f64 {
    let value = value_at(scale, t, decimals);
    let (shift, ctrl) = ui.input(|input| (input.modifiers.shift, command_held_in(input)));
    if ctrl {
        scale.clamp(snapped(
            value,
            (scale.low, scale.high),
            scale.log,
            step,
            decimals,
            shift,
        ))
    } else {
        value
    }
}

// ----- The tall slider ----------------------------------------------------------

/// A vertical slider. Made by [`tall_slider`].
#[must_use = "a slider is drawn by `show`"]
pub struct TallSlider<'a> {
    salt: IdSalt,
    value: &'a mut f64,
    range: RangeInclusive<f64>,
    label: &'a str,
    fading: bool,
    log: bool,
    step: Option<f64>,
    decimals: usize,
    enabled: bool,
    height: Option<f32>,
    default: Option<f64>,
}

/// A tall slider that holds `value` inside `range`, the top being the
/// most. `salt` names it among the controls of its `Ui`.
pub fn tall_slider(
    salt: impl AsIdSalt,
    value: &mut f64,
    range: RangeInclusive<f64>,
) -> TallSlider<'_> {
    TallSlider {
        salt: IdSalt::new(salt),
        value,
        range,
        label: "",
        fading: false,
        log: false,
        step: None,
        decimals: 0,
        enabled: true,
        height: None,
        default: None,
    }
}

impl<'a> TallSlider<'a> {
    /// The name assistive technology reads out for it.
    pub fn label(mut self, label: &'a str) -> Self {
        self.label = label;
        self
    }

    /// Draws it as an opacity: solid at the top fading to clear at the
    /// bottom, over a checkerboard.
    pub fn fading(mut self) -> Self {
        self.fading = true;
        self
    }

    /// Maps the values by their logarithm (sizes).
    pub fn logarithmic(mut self) -> Self {
        self.log = true;
        self
    }

    /// What one arrow key adds.
    pub fn step(mut self, step: f64) -> Self {
        self.step = Some(step.abs());
        self
    }

    /// How many digits after the decimal separator it keeps.
    pub fn decimals(mut self, decimals: usize) -> Self {
        self.decimals = decimals.min(9);
        self
    }

    /// Whether it can be used.
    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    /// Makes it `height` tall. Without it, it takes the height there is,
    /// or ten rows.
    pub fn height(mut self, height: f32) -> Self {
        self.height = Some(height);
        self
    }

    /// The value it goes back to on Ctrl+click and from its right-click
    /// menu, marked on the track by a tick.
    pub fn default_value(mut self, value: f64) -> Self {
        self.default = Some(value);
        self
    }

    /// Shows it in the layout of `ui`, an icon button wide.
    pub fn show(self, ui: &mut Ui, theme: &Theme) -> Response {
        let density = Density::of(ui);
        let height = match self.height {
            Some(height) => height,
            None if ui.available_height().is_finite() => ui.available_height(),
            None => density.row() * 10.0,
        };
        let rect = ui.allocate_space(vec2(density.icon_button(), height)).1;
        self.show_at(ui, rect, theme)
    }

    /// Shows it down the middle of `lane`.
    pub fn show_at(self, ui: &mut Ui, lane: Rect, theme: &Theme) -> Response {
        let density = Density::of(ui);
        let id = control_id(ui, self.salt);
        let enabled = self.enabled && ui.is_enabled();
        let scale = Scale::new(&self.range, self.log);
        let geometry = TallGeometry::new(ui.painter(), lane, density, self.fading);
        let sense = if enabled {
            Sense::click_and_drag()
        } else {
            Sense::hover()
        };
        let mut response = ui
            .interact(hit_rect(lane, density.min_hit()), id, sense)
            .with_new_rect(lane);
        let old = *self.value;
        let waits = command_held(ui) && self.default.is_some() && !response.dragged();
        if enabled
            && !waits
            && let Some(t) = held_share(ui, &response, geometry.track, true, scale.to_unit(old))
        {
            *self.value = settle(scale, t, self.decimals, self.step, ui);
        }
        if enabled
            && reset_asked(ui, &response, self.default, theme)
            && let Some(default) = self.default
        {
            *self.value = scale.clamp(default);
        }
        let (steps, end) = keyed(ui, id, enabled && response.has_focus());
        if steps != 0 {
            *self.value = stepped(*self.value, steps, scale, self.step, self.decimals, 1.0);
        }
        if let Some(end) = end {
            *self.value = if end { scale.high } else { scale.low };
        }
        if enabled && !response.dragged() {
            let (steps, fine) = ctrl_wheel_steps(ui, id, ui.rect_contains_pointer(lane));
            if steps != 0 {
                let fraction = if fine { SLOW } else { 1.0 };
                *self.value = stepped(
                    *self.value,
                    steps,
                    scale,
                    self.step,
                    self.decimals,
                    fraction,
                );
            }
        }
        let look = Look::of(ui, &response, enabled, false);
        let look = Look {
            pressed: look.pressed || response.dragged(),
            ..look
        };
        paint_tall(
            ui.painter(),
            &geometry,
            scale.to_unit(*self.value) as f32,
            self.default.map(|value| scale.to_unit(value) as f32),
            theme,
            look,
        );
        if *self.value != old {
            response.mark_changed();
        }
        let (label, value) = (self.label, *self.value);
        response.widget_info(|| WidgetInfo::slider(enabled, value, label));
        response
    }
}

/// Where the parts of a tall slider lie, on whole screen pixels so its
/// checkerboard stays crisp.
struct TallGeometry {
    track: Rect,
    knob: f32,
    cell: f32,
    fading: bool,
}

impl TallGeometry {
    fn new(painter: &Painter, lane: Rect, density: Density, fading: bool) -> Self {
        let pixel = 1.0 / painter.pixels_per_point();
        let snap = |value: f32| (value / pixel).round() * pixel;
        let cell = snap(3.0).max(pixel);
        let width = if fading {
            cell * 2.0
        } else {
            snap(rail(density))
        };
        let knob = density.icon() * 0.4;
        let inset = knob * (1.0 + GROW_PRESSED) + 2.0;
        let track = Rect::from_min_max(
            pos2(
                snap(lane.center().x - width / 2.0),
                snap(lane.top() + inset),
            ),
            pos2(
                snap(lane.center().x - width / 2.0) + width,
                snap((lane.bottom() - inset).max(lane.top() + inset + 1.0)),
            ),
        );
        Self {
            track,
            knob,
            cell,
            fading,
        }
    }
}

/// Paints a tall slider at `t` of the way up, with a tick at `default`.
fn paint_tall(
    painter: &Painter,
    geometry: &TallGeometry,
    t: f32,
    default: Option<f32>,
    theme: &Theme,
    look: Look,
) {
    let track = geometry.track;
    let y = track.bottom() - t.clamp(0.0, 1.0) * track.height();
    if geometry.fading {
        paint_fade(painter, track, geometry.cell, look.enabled);
        if !look.enabled {
            // A checkerboard is the loudest thing on a panel: a disabled
            // one sinks under a veil of the panel, as the other tracks
            // turn gray.
            painter.rect_filled(track, 0.0, theme.surface(1).gamma_multiply(0.6));
        }
        painter.rect_stroke(
            track,
            0.0,
            Stroke::new(1.0, track_colors(theme, look).0),
            StrokeKind::Outside,
        );
    } else {
        let radius = 0.0;
        let (rest, lit) = track_colors(theme, look);
        painter.rect_filled(track, radius, rest);
        painter.rect_filled(
            Rect::from_min_max(pos2(track.left(), y), track.right_bottom()),
            radius,
            lit,
        );
    }
    if let Some(default) = default {
        let at = super::snap(track.bottom() - default.clamp(0.0, 1.0) * track.height())
            + super::hairline_width() / 2.0;
        let ink = if look.enabled {
            theme.border_active
        } else {
            mix(theme.border, disabled_ink(theme), 0.4)
        };
        painter.line_segment(
            [
                pos2(track.center().x - geometry.knob, at),
                pos2(track.center().x + geometry.knob, at),
            ],
            Stroke::new(super::hairline_width(), ink),
        );
    }
    paint_knob(
        painter,
        pos2(track.center().x, y),
        geometry.knob,
        theme,
        look,
    );
}

/// Paints opacity down `track`: solid black at the top fading to clear
/// at the bottom over Sue's checkerboard, evenly to the eye. This is a
/// picture of transparency, as a canvas shows it, so it keeps the
/// checkerboard's own colors in every theme; disabled, it is half as
/// strong.
fn paint_fade(painter: &Painter, track: Rect, cell: f32, enabled: bool) {
    crate::checker_fill(painter, track, 0.0, cell);
    let strength = if enabled { 1.0 } else { 0.5 };
    let mut mesh = Mesh::default();
    let steps = 48;
    for step in 0..=steps {
        let t = step as f32 / steps as f32;
        let opacity = 1.0 - t;
        // The screen blends in linear light: each step's alpha is the one
        // that darkens as much as the opacity does to the eye.
        let alpha =
            1.0 - egui::ecolor::linear_f32_from_gamma_u8(((1.0 - opacity) * 255.0).round() as u8);
        let color = Color32::from_black_alpha((alpha * strength * 255.0).round() as u8);
        let y = track.top() + t * track.height();
        mesh.colored_vertex(pos2(track.left(), y), color);
        mesh.colored_vertex(pos2(track.right(), y), color);
        if step > 0 {
            let at = step * 2;
            mesh.add_triangle(at - 2, at - 1, at + 1);
            mesh.add_triangle(at - 2, at + 1, at);
        }
    }
    painter.add(Shape::mesh(mesh));
}

// ----- The range ----------------------------------------------------------------

/// A track with two handles. Made by [`range`].
#[must_use = "a range is drawn by `show`"]
pub struct RangeSlider<'a> {
    salt: IdSalt,
    low: &'a mut f64,
    high: &'a mut f64,
    bounds: RangeInclusive<f64>,
    label: &'a str,
    gap: f64,
    fields: bool,
    suffix: &'a str,
    decimals: usize,
    step: Option<f64>,
    log: bool,
    enabled: bool,
    width: Option<f32>,
    defaults: Option<(f64, f64)>,
}

/// A track from `bounds` with a handle at `low` and one at `high`, which
/// never pass each other. `salt` names it among the controls of its `Ui`.
pub fn range<'a>(
    salt: impl AsIdSalt,
    low: &'a mut f64,
    high: &'a mut f64,
    bounds: RangeInclusive<f64>,
) -> RangeSlider<'a> {
    RangeSlider {
        salt: IdSalt::new(salt),
        low,
        high,
        bounds,
        label: "",
        gap: 0.0,
        fields: true,
        suffix: "",
        decimals: 0,
        step: None,
        log: false,
        enabled: true,
        width: None,
        defaults: None,
    }
}

impl<'a> RangeSlider<'a> {
    /// The name assistive technology reads out for it; its handles are
    /// read out as its start and its end.
    pub fn label(mut self, label: &'a str) -> Self {
        self.label = label;
        self
    }

    /// The least the two may lie apart.
    pub fn gap(mut self, gap: f64) -> Self {
        self.gap = gap.abs();
        self
    }

    /// Whether number fields at either end type the two values (they do
    /// unless told otherwise).
    pub fn fields(mut self, fields: bool) -> Self {
        self.fields = fields;
        self
    }

    /// The unit the fields show after the numbers.
    pub fn suffix(mut self, suffix: &'a str) -> Self {
        self.suffix = suffix;
        self
    }

    /// How many digits after the decimal separator it keeps.
    pub fn decimals(mut self, decimals: usize) -> Self {
        self.decimals = decimals.min(9);
        self
    }

    /// What one arrow key adds.
    pub fn step(mut self, step: f64) -> Self {
        self.step = Some(step.abs());
        self
    }

    /// Maps the values by their logarithm.
    pub fn logarithmic(mut self) -> Self {
        self.log = true;
        self
    }

    /// Whether it can be used.
    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    /// Makes it `width` wide, fields included.
    pub fn width(mut self, width: f32) -> Self {
        self.width = Some(width);
        self
    }

    /// The two values it goes back to on Ctrl+click and from its
    /// right-click menu, each marked on the track by a tick.
    pub fn default_values(mut self, low: f64, high: f64) -> Self {
        self.defaults = Some((low.min(high), low.max(high)));
        self
    }

    /// Shows it in the layout of `ui`. `changed()` on the response says
    /// either value changed.
    pub fn show(self, ui: &mut Ui, theme: &Theme) -> Response {
        let density = Density::of(ui);
        let width = match self.width {
            Some(width) => width,
            None if ui.available_width().is_finite() => ui.available_width(),
            None => density.control_height() * 10.0,
        };
        let rect = ui.allocate_space(vec2(width, density.control_height())).1;
        self.show_at(ui, rect, theme)
    }

    /// Shows it at `rect`, where the caller lays things out by hand.
    pub fn show_at(mut self, ui: &mut Ui, rect: Rect, theme: &Theme) -> Response {
        let density = Density::of(ui);
        let id = control_id(ui, self.salt);
        let enabled = self.enabled && ui.is_enabled();
        let scale = Scale::new(&self.bounds, self.log);
        let gap = theme.space(Space::P8);
        let field_room = if self.fields {
            (density.control_height() * 2.4).round()
        } else {
            0.0
        };
        let low_field = Rect::from_min_size(rect.min, vec2(field_room, rect.height()));
        let high_field = Rect::from_min_max(pos2(rect.right() - field_room, rect.top()), rect.max);
        let inset = if self.fields { field_room + gap } else { 0.0 };
        let room = Rect::from_min_max(
            pos2(rect.left() + inset, rect.top()),
            pos2(
                (rect.right() - inset).max(rect.left() + inset),
                rect.bottom(),
            ),
        );
        let track = rail_in(room, density);
        let (old_low, old_high) = (*self.low, *self.high);
        // The two in order, inside the bounds.
        *self.high = scale.clamp(*self.high);
        *self.low = scale.clamp(*self.low).min(*self.high);
        let sense = if enabled {
            Sense::CLICK | Sense::DRAG
        } else {
            Sense::hover()
        };
        let mut response = ui
            .interact(hit_rect(room, density.min_hit()), id, sense)
            .with_new_rect(room);
        let x_of = |value: f64| track.left() + scale.to_unit(value) as f32 * track.width();
        let handle_rect = |value: f64| {
            hit_rect(
                Rect::from_center_size(pos2(x_of(value), track.center().y), handle(density)),
                density.min_hit(),
            )
        };
        let focusable = if enabled {
            Sense::focusable_noninteractive()
        } else {
            Sense::hover()
        };
        let low_id = id.with("sue-low");
        let high_id = id.with("sue-high");
        let low_handle = ui.interact(handle_rect(*self.low), low_id, focusable);
        let high_handle = ui.interact(handle_rect(*self.high), high_id, focusable);
        // Which handle the pointer holds: the one nearer where it went
        // down. On two handles that lie together, the way the pointer
        // then goes picks one, so they can always be parted.
        let grab_key = id.with("sue-grab");
        let grabbed = ui.data(|data| data.get_temp::<bool>(grab_key));
        let picked = grabbed.or_else(|| {
            let (at, now) =
                ui.input(|input| (input.pointer.press_origin(), input.pointer.latest_pos()));
            let at = at.map_or(track.center().x, |at| at.x);
            let (to_low, to_high) = ((at - x_of(*self.low)).abs(), (at - x_of(*self.high)).abs());
            if (to_low - to_high).abs() >= f32::EPSILON {
                Some(to_high < to_low)
            } else if to_high > density.min_hit() / 2.0 {
                Some(at > x_of(*self.high))
            } else {
                let moved = now.map_or(0.0, |now| now.x - at);
                (moved.abs() >= 1.0).then_some(moved > 0.0)
            }
        });
        let waits = command_held(ui) && self.defaults.is_some() && !response.dragged();
        if enabled
            && !waits
            && response.is_pointer_button_down_on()
            && let Some(high) = picked
        {
            if grabbed.is_none() {
                ui.data_mut(|data| data.insert_temp(grab_key, high));
                ui.memory_mut(|memory| memory.request_focus(if high { high_id } else { low_id }));
            }
            let now = scale.to_unit(if high { *self.high } else { *self.low });
            if let Some(t) = held_share(ui, &response, track, false, now) {
                let value = settle(scale, t, self.decimals, self.step, ui);
                self.set(high, value, scale);
            }
        } else if !(enabled && response.is_pointer_button_down_on()) {
            ui.data_mut(|data| data.remove_temp::<bool>(grab_key));
        }
        if enabled
            && reset_asked(ui, &response, self.defaults.map(|(low, _)| low), theme)
            && let Some((low, high)) = self.defaults
        {
            *self.high = scale.clamp(high);
            *self.low = scale.clamp(low).min(*self.high);
        }
        for (high, held) in [(false, &low_handle), (true, &high_handle)] {
            let (steps, end) = keyed(ui, held.id, enabled && held.has_focus());
            let current = if high { *self.high } else { *self.low };
            let mut value = current;
            if steps != 0 {
                value = stepped(value, steps, scale, self.step, self.decimals, 1.0);
            }
            if let Some(end) = end {
                value = if end { scale.high } else { scale.low };
            }
            if value != current {
                self.set(high, value, scale);
            }
        }
        // Its two ends, as assistive technology reads them out.
        let start = tr!("range-start", name = self.label.to_owned());
        let end = tr!("range-end", name = self.label.to_owned());
        if self.fields {
            for (high, place) in [(false, low_field), (true, high_field)] {
                let mut typed = if high { *self.high } else { *self.low };
                let field = number_field((self.salt, "sue-field", high), &mut typed)
                    .range(scale.low..=scale.high)
                    .decimals(self.decimals)
                    .step(self.step.unwrap_or(10_f64.powi(-(self.decimals as i32))))
                    .suffix(self.suffix)
                    .label(if high { &end } else { &start })
                    .enabled(enabled)
                    .show_at(ui, place, theme);
                if field.changed() {
                    self.set(high, typed, scale);
                }
            }
        }
        let look = Look::of(ui, &response, enabled, false);
        let held: Option<bool> = ui.data(|data| data.get_temp(grab_key));
        let look_of = |handle: &Response, high: bool| Look {
            pressed: held == Some(high) && (look.pressed || response.dragged()),
            focus: if enabled && focus::focus_visible(ui.ctx()) && handle.has_focus() {
                1.0
            } else {
                0.0
            },
            ..look
        };
        let painter = ui.painter();
        let (from, to) = (
            scale.to_unit(*self.low) as f32,
            scale.to_unit(*self.high) as f32,
        );
        paint_rail(painter, track, from, to, theme, look);
        if let Some((low, high)) = self.defaults {
            for value in [low, high] {
                paint_default_tick(
                    painter,
                    track,
                    scale.to_unit(value) as f32,
                    density,
                    theme,
                    look,
                );
            }
        }
        for (high, handle_response, value) in [
            (false, &low_handle, *self.low),
            (true, &high_handle, *self.high),
        ] {
            paint_handle(
                painter,
                pos2(x_of(value), track.center().y),
                density,
                theme,
                look_of(handle_response, high),
            );
        }
        let changed = *self.low != old_low || *self.high != old_high;
        let label = self.label;
        let (low, high) = (*self.low, *self.high);
        low_handle.widget_info(|| WidgetInfo::slider(enabled, low, &start));
        high_handle.widget_info(|| WidgetInfo::slider(enabled, high, &end));
        response.widget_info(|| WidgetInfo::labeled(Role::Group, enabled, label));
        response = response.union(low_handle).union(high_handle);
        if changed {
            response.mark_changed();
        }
        response
    }

    /// Moves the `high` handle (or the low one) to `value`, held at least
    /// the gap from the other and inside the bounds.
    fn set(&mut self, high: bool, value: f64, scale: Scale) {
        let value = scale.clamp(value);
        if high {
            *self.high = value.max(*self.low + self.gap).min(scale.high);
            *self.low = (*self.low).min(*self.high - self.gap).max(scale.low);
        } else {
            *self.low = value.min(*self.high - self.gap).max(scale.low);
            *self.high = (*self.high).max(*self.low + self.gap).min(scale.high);
        }
    }
}

// ----- The wedge ----------------------------------------------------------------

/// A wedge slider. Made by [`wedge`].
#[must_use = "a wedge is drawn by `show`"]
pub struct Wedge<'a> {
    salt: IdSalt,
    value: &'a mut f64,
    range: RangeInclusive<f64>,
    label: &'a str,
    log: bool,
    step: Option<f64>,
    decimals: usize,
    enabled: bool,
    width: Option<f32>,
    default: Option<f64>,
}

/// A wedge that holds `value` inside `range`. `salt` names it among the
/// controls of its `Ui`.
pub fn wedge(salt: impl AsIdSalt, value: &mut f64, range: RangeInclusive<f64>) -> Wedge<'_> {
    Wedge {
        salt: IdSalt::new(salt),
        value,
        range,
        label: "",
        log: false,
        step: None,
        decimals: 0,
        enabled: true,
        width: None,
        default: None,
    }
}

/// The height of a wedge at `density`.
fn wedge_height(density: Density) -> f32 {
    (density.control_height() * 0.75).round()
}

impl<'a> Wedge<'a> {
    /// The name assistive technology reads out for it.
    pub fn label(mut self, label: &'a str) -> Self {
        self.label = label;
        self
    }

    /// Maps the values by their logarithm (sizes).
    pub fn logarithmic(mut self) -> Self {
        self.log = true;
        self
    }

    /// What one arrow key adds.
    pub fn step(mut self, step: f64) -> Self {
        self.step = Some(step.abs());
        self
    }

    /// How many digits after the decimal separator it keeps.
    pub fn decimals(mut self, decimals: usize) -> Self {
        self.decimals = decimals.min(9);
        self
    }

    /// Whether it can be used.
    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    /// Makes it `width` wide. Without it, it is as wide as the room.
    pub fn width(mut self, width: f32) -> Self {
        self.width = Some(width);
        self
    }

    /// The value it goes back to on Ctrl+click and from its right-click
    /// menu, marked by a tick.
    pub fn default_value(mut self, value: f64) -> Self {
        self.default = Some(value);
        self
    }

    /// Shows it in the layout of `ui`.
    pub fn show(self, ui: &mut Ui, theme: &Theme) -> Response {
        let density = Density::of(ui);
        let width = match self.width {
            Some(width) => width,
            None if ui.available_width().is_finite() => ui.available_width(),
            None => density.control_height() * 5.0,
        };
        let rect = ui
            .allocate_space(vec2(width.max(24.0), wedge_height(density)))
            .1;
        self.show_at(ui, rect, theme)
    }

    /// Shows it at `rect`, where the caller lays things out by hand.
    pub fn show_at(self, ui: &mut Ui, rect: Rect, theme: &Theme) -> Response {
        let density = Density::of(ui);
        let id = control_id(ui, self.salt);
        let enabled = self.enabled && ui.is_enabled();
        let scale = Scale::new(&self.range, self.log);
        let shape = wedge_rect(rect);
        let sense = if enabled {
            Sense::click_and_drag()
        } else {
            Sense::hover()
        };
        let mut response = ui
            .interact(hit_rect(rect, density.min_hit()), id, sense)
            .with_new_rect(rect);
        let old = *self.value;
        let waits = command_held(ui) && self.default.is_some() && !response.dragged();
        if enabled
            && !waits
            && let Some(t) = held_share(ui, &response, shape, false, scale.to_unit(old))
        {
            *self.value = settle(scale, t, self.decimals, self.step, ui);
        }
        if enabled
            && reset_asked(ui, &response, self.default, theme)
            && let Some(default) = self.default
        {
            *self.value = scale.clamp(default);
        }
        let (steps, end) = keyed(ui, id, enabled && response.has_focus());
        if steps != 0 {
            *self.value = stepped(*self.value, steps, scale, self.step, self.decimals, 1.0);
        }
        if let Some(end) = end {
            *self.value = if end { scale.high } else { scale.low };
        }
        if enabled && !response.dragged() {
            let (steps, fine) = ctrl_wheel_steps(ui, id, ui.rect_contains_pointer(rect));
            if steps != 0 {
                let fraction = if fine { SLOW } else { 1.0 };
                *self.value = stepped(
                    *self.value,
                    steps,
                    scale,
                    self.step,
                    self.decimals,
                    fraction,
                );
            }
        }
        let look = Look::of(ui, &response, enabled, false);
        let look = Look {
            pressed: look.pressed || response.dragged(),
            ..look
        };
        paint_wedge(
            ui.painter(),
            rect,
            scale.to_unit(*self.value) as f32,
            self.default.map(|value| scale.to_unit(value) as f32),
            theme,
            look,
        );
        if *self.value != old {
            response.mark_changed();
        }
        let (label, value) = (self.label, *self.value);
        response.widget_info(|| WidgetInfo::slider(enabled, value, label));
        response
    }
}

/// Where the triangle of a wedge lies in `rect`.
fn wedge_rect(rect: Rect) -> Rect {
    rect.shrink2(vec2(1.0, 2.0))
}

/// Paints a wedge over `rect`, lit up to `t`, with a tick at `default`.
fn paint_wedge(
    painter: &Painter,
    rect: Rect,
    t: f32,
    default: Option<f32>,
    theme: &Theme,
    look: Look,
) {
    let wedge = wedge_rect(rect);
    let x = wedge.left() + t.clamp(0.0, 1.0) * wedge.width();
    // The top edge at `x`: a point at the left, full height at the right.
    let top_at = |x: f32| {
        let u = (x - wedge.left()) / wedge.width().max(1.0);
        wedge.bottom() - wedge.height() * (0.08 + 0.92 * u)
    };
    let lit = if look.enabled {
        let hot = look.hover.max(if look.pressed { 1.0 } else { 0.0 });
        mix(mix(theme.text, theme.surface(1), 0.22), theme.text, hot)
    } else {
        disabled_ink(theme)
    };
    let dark = theme.surface(0);
    let part = |from: f32, to: f32, color: Color32| {
        if to - from < 0.5 {
            return;
        }
        painter.add(Shape::convex_polygon(
            vec![
                pos2(from, wedge.bottom()),
                pos2(from, top_at(from)),
                pos2(to, top_at(to)),
                pos2(to, wedge.bottom()),
            ],
            color,
            Stroke::NONE,
        ));
    };
    part(wedge.left(), x, lit);
    part(x, wedge.right(), dark);
    let edge = if look.enabled {
        theme.border_strong()
    } else {
        mix(theme.border, disabled_ink(theme), 0.4)
    };
    painter.add(Shape::closed_line(
        vec![
            pos2(wedge.left(), wedge.bottom()),
            pos2(wedge.left(), top_at(wedge.left())),
            pos2(wedge.right(), wedge.top()),
            pos2(wedge.right(), wedge.bottom()),
        ],
        Stroke::new(1.0, edge),
    ));
    if let Some(default) = default {
        let at = super::snap(wedge.left() + default.clamp(0.0, 1.0) * wedge.width())
            + super::hairline_width() / 2.0;
        let ink = if look.enabled {
            theme.border_active
        } else {
            mix(theme.border, disabled_ink(theme), 0.4)
        };
        painter.line_segment(
            [pos2(at, wedge.top()), pos2(at, wedge.bottom())],
            Stroke::new(super::hairline_width(), ink),
        );
    }
    let bar = if look.enabled {
        theme.text
    } else {
        disabled_ink(theme)
    };
    painter.line_segment(
        [pos2(x, wedge.top()), pos2(x, wedge.bottom())],
        Stroke::new(if look.pressed { 2.0 } else { 1.5 }, bar),
    );
    focus::paint_focus_ring(painter, rect, theme.radius(Radius::Xs), look.focus, theme);
}

// ----- The review sheet ---------------------------------------------------------

/// What a review sheet of the sliders shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Sheet {
    /// Every slider in every state, painted as it would look.
    States,
    /// Every slider in the three densities, live.
    Densities,
    /// The value bar in every state and form, painted as it would look.
    Bars,
}

impl Sheet {
    /// Every page.
    pub const ALL: [Self; 3] = [Self::States, Self::Densities, Self::Bars];

    /// Its name in file names.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::States => "states",
            Self::Densities => "densities",
            Self::Bars => "bars",
        }
    }
}

/// Draws the review sheet `page` of the sliders over `rect`, in `theme`,
/// at the scale of the painter.
pub fn sheet(painter: &Painter, rect: Rect, theme: &Theme, page: Sheet) {
    match page {
        Sheet::States => states_sheet(painter, rect, theme),
        Sheet::Densities => densities_sheet(painter, rect, theme),
        Sheet::Bars => bars_sheet(painter, rect, theme),
    }
}

/// The value bar's page: its forms down, its states across.
fn bars_sheet(painter: &Painter, rect: Rect, theme: &Theme) {
    let density = Density::Compact;
    let columns = ["Rest", "Hover", "Drag", "Focus", "Typing", "Disabled"];
    let looks = [
        Look::REST,
        Look::HOVER,
        Look::PRESSED,
        Look::FOCUS,
        Look::REST,
        Look::DISABLED,
    ];
    let rows = [
        "Value bar",
        "With its default",
        "Narrow, a long number",
        "Color band",
        "Angle, with its dial",
    ];
    let table = Table::new(
        painter,
        rect,
        theme,
        "Value bars",
        &columns,
        rows.len(),
        density.row() + theme.space(Space::P32),
    );
    let hues: Vec<Color32> = (0..=6)
        .map(|step| egui::ecolor::Hsva::new(step as f32 / 6.0, 0.9, 0.9, 1.0).into())
        .collect();
    for (row, name) in rows.iter().enumerate() {
        table.name(painter, theme, row, name);
        for (column, look) in looks.iter().enumerate() {
            let cell = table.cell(row, column);
            let width = (cell.width() - theme.space(Space::P16)).min(230.0);
            let width = if row == 2 && column != 4 {
                width * 0.62
            } else {
                width
            };
            let place = table.place(row, column, vec2(width, density.row()));
            let (label, value, range, suffix, decimals, log) = match row {
                0 => ("Opacity", 64.0, 0.0..=100.0, "%", 0, false),
                1 => ("Size", 24.0, 0.5..=2000.0, "px", 1, true),
                2 => ("Size", 1500.0, 0.5..=2000.0, "px", 1, true),
                3 => ("Hue", 200.0, 0.0..=360.0, "\u{b0}", 0, false),
                _ => ("Angle", 45.0, -180.0..=180.0, "\u{b0}", 0, false),
            };
            let geometry = BarGeometry::new(place, 56.0, row == 4, density, theme);
            paint_label(painter, geometry.label, label, theme, *look);
            if column == 4 {
                paint_number_sample(
                    painter,
                    geometry.bar,
                    theme,
                    density,
                    value,
                    suffix,
                    Look::REST,
                    Some(&super::input::plain_number(value, 0)),
                );
                continue;
            }
            let scale = Scale::new(&range, log);
            let face = BarFace {
                t: scale.to_unit(value) as f32,
                default: (row == 1).then(|| scale.to_unit(10.0) as f32),
                gradient: if row == 3 { &hues } else { &[] },
                value: (value, decimals),
                suffix,
            };
            paint_bar(painter, &geometry, &face, density, theme, *look);
            if let Some(dial) = geometry.dial {
                super::paint_compass(
                    painter,
                    dial.center(),
                    dial.width() / 2.0,
                    value,
                    super::Zero::Right,
                    theme,
                );
            }
        }
    }
}

fn states_sheet(painter: &Painter, rect: Rect, theme: &Theme) {
    let density = Density::Regular;
    let split = rect.top() + rect.height() * 0.62;
    let upper = Rect::from_min_max(rect.min, pos2(rect.right(), split));
    let lower = Rect::from_min_max(pos2(rect.left(), split - theme.space(Space::P16)), rect.max);
    let columns: Vec<&str> = STATES.iter().map(|(name, _)| *name).collect();
    let rows = ["Slider", "Value bar, with a label", "Range", "Wedge"];
    let table = Table::new(
        painter,
        upper,
        theme,
        "Sliders",
        &columns,
        rows.len(),
        density.control_height() + theme.space(Space::P24),
    );
    let width = (table.cell(0, 0).width() - theme.space(Space::P16)).min(230.0);
    for (row, name) in rows.iter().enumerate() {
        table.name(painter, theme, row, name);
        for (column, (_, look)) in STATES.iter().enumerate() {
            let place = table.place(row, column, vec2(width, density.control_height()));
            match row {
                0 => {
                    let track = rail_in(place, density);
                    paint_rail(painter, track, 0.0, 0.6, theme, *look);
                    paint_handle(
                        painter,
                        pos2(track.left() + 0.6 * track.width(), track.center().y),
                        density,
                        theme,
                        *look,
                    );
                }
                1 => paint_slider_sample(painter, place, theme, density, *look),
                2 => {
                    let track = rail_in(place, density);
                    paint_rail(painter, track, 0.25, 0.7, theme, *look);
                    for (share, focused) in [(0.25, false), (0.7, true)] {
                        let handle_look = Look {
                            focus: if focused { look.focus } else { 0.0 },
                            pressed: focused && look.pressed,
                            ..*look
                        };
                        paint_handle(
                            painter,
                            pos2(track.left() + share * track.width(), track.center().y),
                            density,
                            theme,
                            handle_look,
                        );
                    }
                }
                _ => {
                    let place = Rect::from_min_size(
                        pos2(place.left(), place.center().y - wedge_height(density) / 2.0),
                        vec2(width, wedge_height(density)),
                    );
                    paint_wedge(painter, place, 0.45, None, theme, *look);
                }
            }
        }
    }
    // The tall sliders, a pair in each state.
    let tall = Table::new(
        painter,
        lower,
        theme,
        "Tall sliders: size and opacity",
        &columns,
        1,
        f32::INFINITY,
    );
    for (column, (_, look)) in STATES.iter().enumerate() {
        let cell = tall.cell(0, column);
        let height = (cell.height() - theme.space(Space::P16)).max(40.0);
        for (index, fading) in [false, true].into_iter().enumerate() {
            let lane = Rect::from_min_size(
                pos2(
                    cell.left() + index as f32 * density.icon_button() * 1.5,
                    cell.top(),
                ),
                vec2(density.icon_button(), height),
            );
            let geometry = TallGeometry::new(painter, lane, density, fading);
            paint_tall(
                painter,
                &geometry,
                if fading { 0.8 } else { 0.35 },
                None,
                theme,
                *look,
            );
        }
    }
}

/// Paints a value bar with a label, as [`Slider::show_at`] lays it out,
/// in `look`.
fn paint_slider_sample(
    painter: &Painter,
    place: Rect,
    theme: &Theme,
    density: Density,
    look: Look,
) {
    let geometry = BarGeometry::new(place, theme.space(Space::P48) * 1.5, false, density, theme);
    paint_label(painter, geometry.label, "Size", theme, look);
    let scale = Scale::new(&(1.0..=1000.0), true);
    let face = BarFace {
        t: scale.to_unit(12.0) as f32,
        default: None,
        gradient: &[],
        value: (12.0, 0),
        suffix: "px",
    };
    paint_bar(painter, &geometry, &face, density, theme, look);
}

/// The live column of one density: one of each slider, as a studio draws
/// them.
fn live_column(ui: &mut Ui, theme: &Theme) {
    let width = ui.available_width();
    let mut size = 12.0;
    let mut plain = 0.6;
    let mut low = 20.0;
    let mut high = 80.0;
    let mut wedge_value = 40.0;
    let mut tall_size = 30.0;
    let mut opacity = 80.0;
    let mut off = 50.0;
    let mut angle = 30.0;
    slider("size", &mut size, 1.0..=1000.0)
        .label("Size")
        .suffix("px")
        .logarithmic()
        .decimals(1)
        .default_value(10.0)
        .width(width)
        .show(ui, theme);
    slider("angle", &mut angle, -180.0..=180.0)
        .label("Angle")
        .suffix("\u{b0}")
        .angle(super::Zero::Right)
        .width(width)
        .show(ui, theme);
    slider("plain", &mut plain, 0.0..=1.0)
        .name("Plain")
        .field(false)
        .decimals(2)
        .width(width)
        .show(ui, theme);
    range("range", &mut low, &mut high, 0.0..=100.0)
        .label("Pressure")
        .suffix("%")
        .width(width)
        .show(ui, theme);
    wedge("wedge", &mut wedge_value, 0.0..=100.0)
        .label("Opacity")
        .width(width.min(160.0))
        .show(ui, theme);
    slider("off", &mut off, 0.0..=100.0)
        .label("Disabled")
        .enabled(false)
        .width(width)
        .show(ui, theme);
    ui.horizontal(|ui| {
        let height = ui.spacing().interact_size.y * 6.0;
        tall_slider("tall", &mut tall_size, 1.0..=100.0)
            .label("Size")
            .height(height)
            .show(ui, theme);
        tall_slider("opacity", &mut opacity, 0.0..=100.0)
            .label("Opacity")
            .fading()
            .height(height)
            .show(ui, theme);
    });
}

fn densities_sheet(painter: &Painter, rect: Rect, theme: &Theme) {
    let columns = ["Compact", "Regular", "Touch"];
    let table = Table::new(
        painter,
        rect,
        theme,
        "Sliders, live",
        &columns,
        1,
        f32::INFINITY,
    );
    for (column, density) in Density::ALL.into_iter().enumerate() {
        let cell = table.cell(0, column);
        let room = Rect::from_min_max(
            cell.min,
            pos2(
                cell.right() - theme.space(Space::P24),
                rect.bottom() - theme.space(Space::P48),
            ),
        );
        let mut ui = Ui::new(
            painter.ctx().clone(),
            Id::unique(("sue-sliders-sheet", column)),
            UiBuilder::new().max_rect(room).layer_id(painter.layer_id()),
        );
        ui.spacing_mut().item_spacing = Vec2::splat(theme.space(Space::P12));
        density.scope(&mut ui, |ui| live_column(ui, theme));
    }
}

#[cfg(test)]
mod tests;
