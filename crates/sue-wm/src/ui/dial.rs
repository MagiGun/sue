//! Dials: round controls for a value that turns, and for a wide range
//! that needs room at its small end.
//!
//! - [`angle_dial`]: an endless ring with a needle that points the way
//!   the value does. A drag around its middle turns it by the angle the
//!   pointer travels, from wherever it went down, so a press never makes
//!   it jump. Near the middle, where an angle cannot be read, a straight
//!   drag turns it instead (right or up for more).
//! - [`knob`]: an arc of 270 degrees lit up to the value, optionally
//!   mapped by the logarithm (zoom from 1 to 6400 percent). A drag up or
//!   to the right turns it up; it never asks for a circular motion, which
//!   a mouse, a trackpad and a pen all do badly.
//!
//! Both slow to a tenth while Shift is held during a drag, snap while
//! Ctrl is held (to a step of degrees, or to the knob's stops such as
//! 25, 50, 100 and 200 percent), step with the wheel once the pointer has
//! rested on them (as a dropdown does, so a page scrolled under the
//! pointer keeps scrolling), take the arrow keys, Page Up and Page Down,
//! Home and End while they hold focus, and name themselves to assistive
//! technology as a slider does.
//!
//! A dial large enough ([`MIDDLE_LEAST`] across or more) can carry a
//! button in its middle, such as Reset Rotation: a click there (not a
//! drag) presses it, and it is a control of its own for the keyboard and
//! for assistive technology. [`DialResponse::middle`] says it was
//! pressed; the caller runs what it stands for.
//!
//! A dial shows no number of its own: a [`number_field`](super::number_field)
//! beside it types the same value, as a slider's does.
//!
//! [`sheet`] draws both in every state, for review.

use std::ops::RangeInclusive;

use egui::{
    AsIdSalt, Color32, Id, IdSalt, Key, Modifiers, Painter, Pos2, Rect, Response, Role, Sense,
    Shape, Stroke, Ui, UiBuilder, Vec2, WidgetInfo, pos2, vec2,
};

use super::input::{
    Look, STATES, Table, control_id, disabled_ink, mix, wheel_is_ours, wheel_steps,
};
use super::slider::{Scale, keyed, rounded};
use super::{Density, Space, Tip, focus};
use crate::Theme;
use crate::icons::{self, Icon};

/// How far a drag goes, in points, to take a knob from one end to the
/// other: as far as a mouse travels without lifting.
pub const KNOB_TRAVEL: f64 = 200.0;

/// How much slower a drag goes while Shift is held.
const FINE: f64 = 0.1;

/// Degrees a point of straight drag turns an angle dial while the
/// pointer is too near its middle to read an angle.
const NEAR_DEGREES: f64 = 1.0;

/// The step Ctrl snaps an angle to unless told otherwise.
pub const ANGLE_SNAP: f64 = 15.0;

/// A knob's arc, in degrees, open at the bottom.
const SWEEP: f32 = 270.0;

/// Where a knob's arc starts, in degrees clockwise from the right on
/// screen: the lower left.
const ARC_START: f32 = 135.0;

/// A key's (and a wheel notch's) step on a knob with no step: a
/// fortieth of the arc. On zoom from 1 to 6400 percent that is a factor
/// of 1.245, as Zoom In takes.
const KNOB_KEY_SHARE: f64 = 1.0 / 40.0;

/// The middle button's share of a dial's radius.
const MIDDLE_SHARE: f32 = 0.46;

/// The least side of a dial that carries a middle button.
pub const MIDDLE_LEAST: f32 = 32.0;

/// Points of wheel travel (on a trackpad) a step.
const WHEEL_NOTCH: f32 = 24.0;

/// Where an angle dial's zero points. Both count clockwise on screen,
/// as Sue's pictures do (their y grows downward).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Zero {
    /// Zero points up: how far something is turned, such as the canvas,
    /// whose top the needle shows.
    #[default]
    Up,
    /// Zero points right: a direction, such as a brush tip's or a
    /// blur's.
    Right,
}

impl Zero {
    /// The direction `degrees` points on screen, in degrees clockwise
    /// from the right (screen y grows downward).
    #[must_use]
    pub fn screen(self, degrees: f64) -> f32 {
        match self {
            Self::Up => (degrees - 90.0) as f32,
            Self::Right => degrees as f32,
        }
    }
}

/// The two kinds of dial.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Angle(Zero),
    Knob { log: bool },
}

/// The button in a dial's middle.
#[derive(Clone, Copy, Debug)]
struct Middle<'a> {
    name: &'a str,
    keys: &'a str,
    icon: Icon,
}

/// A dial. Made by [`angle_dial`] or [`knob`].
#[must_use = "a dial is drawn by `show_at`"]
pub struct Dial<'a> {
    salt: IdSalt,
    id: Option<Id>,
    value: &'a mut f64,
    kind: Kind,
    range: RangeInclusive<f64>,
    label: &'a str,
    middle: Option<Middle<'a>>,
    stops: &'a [f64],
    snap: f64,
    step: Option<f64>,
    decimals: usize,
    enabled: bool,
    wheel: bool,
    default: Option<f64>,
}

/// What showing a dial gave.
#[derive(Clone, Debug)]
pub struct DialResponse {
    /// The dial: `changed()` says its value changed (by a drag, the
    /// wheel or the keys), `drag_stopped()` that a drag ended, so a
    /// caller that keeps one undo step a drag keeps it then, as with a
    /// slider.
    pub response: Response,
    /// The middle button was pressed (clicked, or Enter or Space while
    /// it held focus).
    pub middle: bool,
}

/// An endless dial of `value` degrees, from -180 to 180 unless
/// [`Dial::range`] says otherwise. `salt` names it among the controls of
/// its `Ui`.
pub fn angle_dial(salt: impl AsIdSalt, value: &mut f64) -> Dial<'_> {
    Dial {
        salt: IdSalt::new(salt),
        id: None,
        value,
        kind: Kind::Angle(Zero::Up),
        range: -180.0..=180.0,
        label: "",
        middle: None,
        stops: &[],
        snap: ANGLE_SNAP,
        step: None,
        decimals: 1,
        enabled: true,
        wheel: true,
        default: None,
    }
}

/// A knob of `value` inside `range`. `salt` names it among the controls
/// of its `Ui`.
pub fn knob(salt: impl AsIdSalt, value: &mut f64, range: RangeInclusive<f64>) -> Dial<'_> {
    Dial {
        salt: IdSalt::new(salt),
        id: None,
        value,
        kind: Kind::Knob { log: false },
        range,
        label: "",
        middle: None,
        stops: &[],
        snap: 0.0,
        step: None,
        decimals: 0,
        enabled: true,
        wheel: true,
        default: None,
    }
}

/// Whether `range` is a whole turn wide (-180 to 180, 0 to 360): an
/// angle, which a slider row shows with a small angle dial before its
/// track.
#[must_use]
pub fn whole_turn(range: &RangeInclusive<f64>) -> bool {
    ((range.end() - range.start()).abs() - 360.0).abs() < 1e-9
}

/// The side of a full dial at `density`: two icon buttons stacked, so
/// the buttons that belong to it stand two high beside it.
#[must_use]
pub fn dial_side(density: Density) -> f32 {
    density.icon_button() * 2.0 + density.gap()
}

impl<'a> Dial<'a> {
    /// The name assistive technology reads out for it, and its tooltip's.
    pub fn label(mut self, label: &'a str) -> Self {
        self.label = label;
        self
    }

    /// Gives it the id `id` instead of one made from its salt and its
    /// `Ui`, so a caller (or a test) can find its response again.
    pub fn id(mut self, id: Id) -> Self {
        self.id = Some(id);
        self
    }

    /// For an angle dial: where its zero points.
    pub fn zero(mut self, zero: Zero) -> Self {
        if let Kind::Angle(_) = self.kind {
            self.kind = Kind::Angle(zero);
        }
        self
    }

    /// For an angle dial: the values it holds. A range 360 degrees wide
    /// goes round (the dial is endless); a narrower or wider one stops
    /// at its ends.
    pub fn range(mut self, range: RangeInclusive<f64>) -> Self {
        self.range = range;
        self
    }

    /// For a knob: maps the values by their logarithm, so the small end
    /// gets as much of the arc as the large end (zoom).
    pub fn logarithmic(mut self) -> Self {
        if let Kind::Knob { .. } = self.kind {
            self.kind = Kind::Knob { log: true };
        }
        self
    }

    /// The values Ctrl snaps a knob to (25, 50, 100, 200 percent).
    pub fn stops(mut self, stops: &'a [f64]) -> Self {
        self.stops = stops;
        self
    }

    /// The step Ctrl snaps an angle to ([`ANGLE_SNAP`] unless told
    /// otherwise; 0 for none).
    pub fn snap(mut self, degrees: f64) -> Self {
        self.snap = degrees.abs();
        self
    }

    /// What one arrow key or wheel notch adds: a degree on an angle dial
    /// and a fortieth of the arc on a knob unless told otherwise.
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

    /// Whether the wheel steps it (on by default). A small dial in a row
    /// of a page that scrolls leaves the wheel to the page, as the
    /// sliders beside it do.
    pub fn wheel(mut self, wheel: bool) -> Self {
        self.wheel = wheel;
        self
    }

    /// Puts a button in its middle, named `name` with the keys `keys`
    /// (empty for none) and drawn as `icon`. A dial smaller than
    /// [`MIDDLE_LEAST`] has no room for it and leaves it out.
    pub fn middle(mut self, name: &'a str, keys: &'a str, icon: Icon) -> Self {
        self.middle = Some(Middle { name, keys, icon });
        self
    }

    /// The value it goes back to on Ctrl+click, a double click on its
    /// ring and its right-click menu's Reset to Default. A single click
    /// on the ring does nothing, so a double click there loses nothing.
    pub fn default_value(mut self, value: f64) -> Self {
        self.default = Some(value);
        self
    }

    /// The scale a knob maps its values on.
    fn scale(&self) -> Scale {
        let log = matches!(self.kind, Kind::Knob { log: true });
        Scale::new(&self.range, log)
    }

    /// Whether an angle dial goes round (its range is 360 degrees wide).
    fn round(&self) -> bool {
        whole_turn(&self.range)
    }

    /// `value` as the dial keeps it: an angle wrapped into a round range
    /// or held inside another, a knob's held inside its range, rounded
    /// to its decimals.
    fn settled(&self, value: f64) -> f64 {
        let scale = self.scale();
        let value = rounded(value, self.decimals);
        match self.kind {
            Kind::Angle(_) if self.round() => {
                let low = (*self.range.start()).min(*self.range.end());
                let wrapped = low + (value - low).rem_euclid(360.0);
                // Rounding can land on the far end, which is the near one.
                if wrapped >= low + 360.0 {
                    low
                } else {
                    rounded(wrapped, self.decimals)
                }
            }
            _ => scale.clamp(value),
        }
    }

    /// What a drag holds as it goes: degrees for an angle, the share of
    /// the arc for a knob.
    fn raw_of(&self, value: f64) -> f64 {
        match self.kind {
            Kind::Angle(_) => value,
            Kind::Knob { .. } => self.scale().to_unit(value),
        }
    }

    /// The value a drag's `raw` stands for, snapped while `snap` says.
    fn value_of(&self, raw: f64, snap: bool) -> f64 {
        match self.kind {
            Kind::Angle(_) => {
                let degrees = if snap && self.snap > 0.0 {
                    (raw / self.snap).round() * self.snap
                } else {
                    raw
                };
                self.settled(degrees)
            }
            Kind::Knob { .. } => {
                let scale = self.scale();
                let value = scale.from_unit(raw);
                let value = if snap {
                    snapped_to_stop(scale, self.stops, self.step, value)
                } else {
                    value
                };
                self.settled(value)
            }
        }
    }

    /// `value` moved by `steps` keys or notches.
    fn stepped(&self, value: f64, steps: i64) -> f64 {
        if steps == 0 {
            return value;
        }
        let moved = match (self.kind, self.step) {
            (_, Some(step)) if step > 0.0 => value + steps as f64 * step,
            (Kind::Angle(_), _) => value + steps as f64,
            (Kind::Knob { .. }, _) => {
                let scale = self.scale();
                scale.from_unit(scale.to_unit(value) + steps as f64 * KNOB_KEY_SHARE)
            }
        };
        let next = self.settled(moved);
        if next == self.settled(value) {
            // Rounding held it still: move one unit of the last digit.
            let unit = 10_f64.powi(-(self.decimals as i32));
            return self.settled(value + steps as f64 * unit);
        }
        next
    }

    /// Shows it as a circle filling the middle of `rect` (as wide as the
    /// rect's shorter side).
    pub fn show_at(self, ui: &mut Ui, rect: Rect, theme: &Theme) -> DialResponse {
        let density = Density::of(ui);
        let id = self.id.unwrap_or_else(|| control_id(ui, self.salt));
        let enabled = self.enabled && ui.is_enabled();
        let side = rect.width().min(rect.height()).max(1.0);
        let face = Rect::from_center_size(rect.center(), Vec2::splat(side));
        let center = face.center();
        let radius = side / 2.0;
        let sense = if enabled {
            Sense::click_and_drag()
        } else {
            Sense::hover()
        };
        let mut response = ui
            .interact(super::input::hit_rect(face, density.min_hit()), id, sense)
            .with_new_rect(face);
        let middle = self.middle.filter(|_| side >= MIDDLE_LEAST);
        let middle_radius = radius * MIDDLE_SHARE;
        let in_middle = |at: Pos2| middle.is_some() && at.distance(center) <= middle_radius;
        let old = *self.value;
        let (shift, ctrl) = ui.input(|input| {
            (
                input.modifiers.shift,
                input.modifiers.ctrl || input.modifiers.command,
            )
        });

        // The drag: relative, from where the pointer went down.
        let held_key = id.with("sue-dial-held");
        if enabled
            && response.dragged()
            && let Some(at) = response.interact_pointer_pos()
        {
            let mut held: Held = ui.data(|data| data.get_temp(held_key)).unwrap_or_else(|| {
                let from = ui.input(|input| input.pointer.press_origin());
                let from = from.map_or(at, |from| super::within(ui, from));
                Held {
                    raw: self.raw_of(old),
                    last: from,
                }
            });
            let fine = if shift { FINE } else { 1.0 };
            let (dx, dy) = (f64::from(at.x - held.last.x), f64::from(at.y - held.last.y));
            match self.kind {
                Kind::Angle(_) => {
                    let near = (radius * 0.5).max(6.0);
                    let inside = |point: Pos2| point.distance(center) < near;
                    let change = match turned_around(center, held.last, at, near) {
                        Some(clockwise) => clockwise,
                        // Both near the middle: a straight drag.
                        None if inside(held.last) && inside(at) => (dx - dy) * NEAR_DEGREES,
                        // Leaving or reaching the middle turns nothing.
                        None => 0.0,
                    };
                    held.raw += change * fine;
                    if !self.round() {
                        held.raw = self.scale().clamp(held.raw);
                    }
                }
                Kind::Knob { .. } => {
                    held.raw = (held.raw + (dx - dy) / KNOB_TRAVEL * fine).clamp(0.0, 1.0);
                }
            }
            held.last = at;
            ui.data_mut(|data| data.insert_temp(held_key, held));
            *self.value = self.value_of(held.raw, ctrl);
        } else {
            ui.data_mut(|data| data.remove_temp::<Held>(held_key));
        }

        // The keys, while it holds focus.
        let (steps, end) = keyed(ui, id, enabled && response.has_focus());
        if steps != 0 {
            *self.value = self.stepped(*self.value, steps);
        }
        if let Some(end) = end {
            let (low, high) = (*self.range.start(), *self.range.end());
            *self.value = self.settled(if end { low.max(high) } else { low.min(high) });
        }

        // The wheel, once the pointer has rested on it.
        if enabled
            && self.wheel
            && !response.dragged()
            && wheel_is_ours(ui, id, face, response.hovered())
        {
            // A wheel turned up (away) turns the dial up.
            let notches = -wheel_steps(ui, id, WHEEL_NOTCH);
            if notches != 0 {
                *self.value = self.stepped(*self.value, notches);
            }
            ui.input_mut(|input| input.smooth_scroll_delta = Vec2::ZERO);
        }

        // Back to the default: Ctrl+click, a double click on the ring
        // (not on the middle button, whose clicks are its own) or the
        // right-click menu.
        let on_ring = || {
            ui.input(|input| input.pointer.interact_pos())
                .is_some_and(|at| !in_middle(super::within(ui, at)))
        };
        let reset = enabled
            && self.default.is_some()
            && ((response.double_clicked() && on_ring())
                || super::input::reset_asked(ui, &response, self.default, theme));
        if reset && let Some(default) = self.default {
            *self.value = self.settled(default);
        }

        // The middle button: a click there, or its own focus and a key.
        let mut pressed_middle = false;
        let mut middle_focus = 0.0;
        if let Some(middle) = middle {
            let place = Rect::from_center_size(center, Vec2::splat(middle_radius * 2.0));
            let focusable = if enabled {
                Sense::focusable_noninteractive()
            } else {
                Sense::hover()
            };
            let own = ui.interact(place, id.with("sue-dial-middle"), focusable);
            if enabled && own.has_focus() {
                pressed_middle |= ui.input_mut(|input| {
                    input.consume_key(Modifiers::NONE, Key::Enter)
                        || input.consume_key(Modifiers::NONE, Key::Space)
                });
                if focus::focus_visible(ui.ctx()) {
                    middle_focus = 1.0;
                }
            }
            if enabled
                && response.clicked()
                && !ctrl
                && response.interact_pointer_pos().is_some_and(in_middle)
            {
                pressed_middle = true;
            }
            let name = middle.name;
            own.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, name));
        }

        let look = Look::of(ui, &response, enabled, false);
        let look = Look {
            pressed: look.pressed || response.dragged(),
            ..look
        };
        let pointer = ui.input(|input| input.pointer.latest_pos());
        let pointer = pointer.map(|at| super::within(ui, at));
        let middle_hot =
            enabled && response.hovered() && !response.dragged() && pointer.is_some_and(in_middle);
        let face_look = Face {
            look,
            middle: middle.map(|middle| middle.icon),
            middle_hot,
            middle_pressed: middle_hot && look.pressed,
            middle_focus,
        };
        match self.kind {
            Kind::Angle(zero) => paint_angle(
                ui.painter(),
                center,
                radius,
                zero.screen(*self.value),
                theme,
                &face_look,
            ),
            Kind::Knob { .. } => paint_knob(
                ui.painter(),
                center,
                radius,
                self.scale().to_unit(*self.value) as f32,
                theme,
                &face_look,
            ),
        }
        if *self.value != old {
            response.mark_changed();
        }
        let (label, value) = (self.label, *self.value);
        response.widget_info(|| WidgetInfo::slider(enabled, value, label));
        if !label.is_empty() {
            let mut help = match self.kind {
                Kind::Angle(_) => tr!("dial-angle-help"),
                Kind::Knob { .. } => tr!("dial-knob-help"),
            };
            if self.default.is_some() {
                help = format!("{help}\n{}", tr!("dial-default-help"));
            }
            if let Some(middle) = middle {
                let action = if middle.keys.is_empty() {
                    middle.name.to_owned()
                } else {
                    format!("{} ({})", middle.name, middle.keys)
                };
                help = format!("{help}\n{}", tr!("dial-middle-help", action = action));
            }
            response = super::tooltip(response, &Tip::new(label).help(&help), theme);
        }
        if middle_hot {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        } else if enabled && (response.hovered() || response.dragged()) {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
        }
        DialResponse {
            response,
            middle: pressed_middle,
        }
    }
}

/// What a drag holds between frames: the unsnapped value it has reached
/// and where the pointer was.
#[derive(Clone, Copy, Debug, Default)]
struct Held {
    raw: f64,
    last: Pos2,
}

/// The degrees the pointer turned clockwise (on screen) around `center`
/// going from `from` to `to`, or `None` when either lies nearer the
/// middle than `near`, where an angle cannot be read.
#[must_use]
pub fn turned_around(center: Pos2, from: Pos2, to: Pos2, near: f32) -> Option<f64> {
    let (a, b) = (from - center, to - center);
    if a.length() < near || b.length() < near {
        return None;
    }
    let turn = f64::from(b.y.atan2(b.x) - a.y.atan2(a.x)).to_degrees();
    Some((turn + 180.0).rem_euclid(360.0) - 180.0)
}

/// `value` snapped to the nearest of `stops` along `scale` (or, with no
/// stops, to a whole `step`); as it is with neither.
fn snapped_to_stop(scale: Scale, stops: &[f64], step: Option<f64>, value: f64) -> f64 {
    let at = scale.to_unit(value);
    if let Some(stop) = stops.iter().copied().min_by(|a, b| {
        (scale.to_unit(*a) - at)
            .abs()
            .total_cmp(&(scale.to_unit(*b) - at).abs())
    }) {
        return stop;
    }
    match step {
        Some(step) if step > 0.0 => (value / step).round() * step,
        _ => value,
    }
}

// ----- How dials are painted --------------------------------------------------------

/// How a dial's face looks: the control's look and its middle button's.
#[derive(Clone, Copy, Debug)]
struct Face {
    look: Look,
    middle: Option<Icon>,
    middle_hot: bool,
    middle_pressed: bool,
    middle_focus: f32,
}

impl Face {
    /// A face in `look`, with `middle` drawn as its button.
    fn of(look: Look, middle: Option<Icon>) -> Self {
        Self {
            look,
            middle,
            middle_hot: false,
            middle_pressed: false,
            middle_focus: 0.0,
        }
    }
}

/// The ink of the parts that show the value: the needle, the lit arc.
fn value_ink(theme: &Theme, look: Look) -> Color32 {
    if look.enabled {
        theme.text
    } else {
        disabled_ink(theme)
    }
}

/// The ring's ink: quiet at rest, stronger under the pointer.
fn ring_ink(theme: &Theme, look: Look) -> Color32 {
    if !look.enabled {
        return mix(theme.border, disabled_ink(theme), 0.4);
    }
    let hot = look.hover.max(if look.pressed { 1.0 } else { 0.0 });
    mix(theme.border_strong(), theme.text, hot * 0.6)
}

/// The point `radius` from `center` toward `degrees` (clockwise from the
/// right on screen).
fn toward(center: Pos2, radius: f32, degrees: f32) -> Pos2 {
    let (sin, cos) = degrees.to_radians().sin_cos();
    center + vec2(cos, sin) * radius
}

/// The points of an arc around `center`, from `from` degrees `sweep`
/// degrees clockwise.
fn arc(center: Pos2, radius: f32, from: f32, sweep: f32) -> Vec<Pos2> {
    let steps = ((sweep.abs() / 6.0).ceil() as usize).max(2);
    (0..=steps)
        .map(|step| toward(center, radius, from + sweep * step as f32 / steps as f32))
        .collect()
}

/// The width of a dial's strokes for a dial of `radius`.
fn stroke_width(radius: f32) -> f32 {
    (radius * 0.12).clamp(1.5, 4.0)
}

/// Paints the body every dial shares: the well, then the middle button
/// and the focus ring.
fn paint_well(painter: &Painter, center: Pos2, radius: f32, theme: &Theme, face: &Face) {
    let fill = if face.look.enabled {
        theme.surface(0)
    } else {
        mix(theme.surface(0), theme.surface(1), 0.5)
    };
    painter.circle_filled(center, radius, fill);
}

/// Paints the middle button over the face, and the focus rings.
fn paint_top(painter: &Painter, center: Pos2, radius: f32, theme: &Theme, face: &Face) {
    if let Some(icon) = face.middle.filter(|_| radius * 2.0 >= MIDDLE_LEAST) {
        let middle = radius * MIDDLE_SHARE;
        let look = face.look;
        let fill = if !look.enabled {
            theme.surface(1)
        } else if face.middle_pressed {
            theme.fill_pressed()
        } else if face.middle_hot {
            theme.fill_hover()
        } else {
            theme.surface(1)
        };
        painter.circle(
            center,
            middle,
            fill,
            Stroke::new(super::hairline_width(), ring_ink(theme, look)),
        );
        let ink = if !look.enabled {
            disabled_ink(theme)
        } else if face.middle_hot {
            theme.text
        } else {
            theme.text_muted()
        };
        let size = (middle * 1.25).min(theme.space(Space::P16) + 4.0);
        icons::paint(
            painter,
            Rect::from_center_size(center, Vec2::splat(size)),
            icon,
            ink,
        );
        if face.middle_focus > 0.0 {
            let mut stroke = theme.focus_stroke();
            stroke.color = stroke.color.gamma_multiply(face.middle_focus);
            painter.circle_stroke(center, middle + stroke.width / 2.0, stroke);
        }
    }
    if face.look.focus > 0.0 {
        let mut stroke = theme.focus_stroke();
        stroke.color = stroke.color.gamma_multiply(face.look.focus.min(1.0));
        painter.circle_stroke(center, radius + stroke.width / 2.0 + 1.0, stroke);
    }
}

/// Paints an angle dial of `radius` around `center` whose needle points
/// `screen` degrees clockwise from the right.
fn paint_angle(
    painter: &Painter,
    center: Pos2,
    radius: f32,
    screen: f32,
    theme: &Theme,
    face: &Face,
) {
    let look = face.look;
    paint_well(painter, center, radius, theme, face);
    let width = stroke_width(radius);
    let ring = ring_ink(theme, look);
    painter.circle_stroke(
        center,
        radius - width / 2.0,
        Stroke::new(width.min(2.0), ring),
    );
    // The four quarters, so the needle reads against them.
    if radius >= 12.0 {
        for quarter in 0..4 {
            let degrees = quarter as f32 * 90.0;
            painter.line_segment(
                [
                    toward(center, radius - width, degrees),
                    toward(center, radius - width - radius * 0.16, degrees),
                ],
                Stroke::new(super::hairline_width().max(1.0), ring),
            );
        }
    }
    let ink = value_ink(theme, look);
    let has_middle = face.middle.is_some() && radius * 2.0 >= MIDDLE_LEAST;
    let inner = if has_middle {
        radius * MIDDLE_SHARE + width
    } else {
        0.0
    };
    let tip = toward(center, radius - width * 1.5, screen);
    painter.line_segment(
        [toward(center, inner, screen), tip],
        Stroke::new(if look.pressed { width + 0.5 } else { width }, ink),
    );
    painter.circle_filled(tip, width * 0.9, ink);
    if !has_middle {
        painter.circle_filled(center, width * 0.8, ink);
    }
    paint_top(painter, center, radius, theme, face);
}

/// Paints a knob of `radius` around `center`, lit to `t` of its arc.
fn paint_knob(painter: &Painter, center: Pos2, radius: f32, t: f32, theme: &Theme, face: &Face) {
    let look = face.look;
    paint_well(painter, center, radius, theme, face);
    let width = stroke_width(radius) + 0.5;
    let track = radius - width / 2.0 - 1.0;
    let rest = if look.enabled {
        mix(theme.fill_hover(), ring_ink(theme, look), 0.35)
    } else {
        mix(theme.border, disabled_ink(theme), 0.4)
    };
    let ink = value_ink(theme, look);
    painter.add(Shape::line(
        arc(center, track, ARC_START, SWEEP),
        Stroke::new(width, rest),
    ));
    let lit = SWEEP * t.clamp(0.0, 1.0);
    if lit > 0.5 {
        painter.add(Shape::line(
            arc(center, track, ARC_START, lit),
            Stroke::new(width, ink),
        ));
    }
    // The pointer: a line from inside to the arc, where the value is.
    let at = ARC_START + lit;
    let has_middle = face.middle.is_some() && radius * 2.0 >= MIDDLE_LEAST;
    let inner = if has_middle {
        radius * MIDDLE_SHARE + width * 0.5
    } else {
        radius * 0.2
    };
    painter.line_segment(
        [
            toward(center, inner, at),
            toward(center, track + width / 2.0, at),
        ],
        Stroke::new(if look.pressed { width } else { width * 0.75 }, ink),
    );
    paint_top(painter, center, radius, theme, face);
}

/// Paints an angle dial's face at rest, pointing at `degrees` (zero as
/// `zero` says), with nothing to press: a compass that shows a turn
/// while something else makes it, such as the canvas's Rotate tool.
pub fn paint_compass(
    painter: &Painter,
    center: Pos2,
    radius: f32,
    degrees: f64,
    zero: Zero,
    theme: &Theme,
) {
    let face = Face::of(Look::REST, None);
    paint_angle(painter, center, radius, zero.screen(degrees), theme, &face);
}

// ----- The review sheet ---------------------------------------------------------

/// What a review sheet of the dials shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Sheet {
    /// Every dial in every state, painted as it would look.
    States,
    /// Every dial in the three densities, live.
    Densities,
}

impl Sheet {
    /// Both pages.
    pub const ALL: [Self; 2] = [Self::States, Self::Densities];

    /// Its name in file names.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::States => "states",
            Self::Densities => "densities",
        }
    }
}

/// Draws the review sheet `page` of the dials over `rect`, in `theme`,
/// at the scale of the painter.
pub fn sheet(painter: &Painter, rect: Rect, theme: &Theme, page: Sheet) {
    match page {
        Sheet::States => states_sheet(painter, rect, theme),
        Sheet::Densities => densities_sheet(painter, rect, theme),
    }
}

fn states_sheet(painter: &Painter, rect: Rect, theme: &Theme) {
    let columns: Vec<&str> = STATES.iter().map(|(name, _)| *name).collect();
    let rows = [
        "Angle dial, Reset in the middle",
        "Knob, Fit or 100% in the middle",
        "Angle dial, row high",
        "Knob, row high",
    ];
    let full = dial_side(Density::Compact);
    let table = Table::new(
        painter,
        rect,
        theme,
        "Dials",
        &columns,
        rows.len(),
        full + theme.space(Space::P24),
    );
    for (row, name) in rows.iter().enumerate() {
        table.name(painter, theme, row, name);
        for (column, (_, look)) in STATES.iter().enumerate() {
            let side = if row < 2 { full } else { 20.0 };
            let place = table.place(row, column, Vec2::splat(side));
            let mut face = Face::of(*look, None);
            if row < 2 {
                face.middle = Some(if row == 0 { Icon::Reset } else { Icon::ZoomFit });
                // The Hover column shows the middle under the pointer.
                face.middle_hot = look.enabled && look.hover > 0.0 && !look.pressed;
            }
            let (center, radius) = (place.center(), side / 2.0);
            if row % 2 == 0 {
                paint_angle(painter, center, radius, Zero::Up.screen(30.0), theme, &face);
            } else {
                paint_knob(painter, center, radius, 0.55, theme, &face);
            }
        }
    }
}

/// The live column of one density: one of each dial, as a palette draws
/// them.
fn live_column(ui: &mut Ui, theme: &Theme) {
    let density = Density::of(ui);
    let side = dial_side(density);
    let mut angle = 30.0;
    let mut zoom = 72.8;
    let mut off = 45.0;
    let mut small = -60.0;
    let at = ui.cursor().min;
    let gap = theme.space(Space::P12);
    let place = |column: f32, row: f32, side: f32| {
        Rect::from_min_size(at + vec2(column, row), Vec2::splat(side))
    };
    let _ = angle_dial("angle", &mut angle)
        .label("Rotation")
        .middle("Reset Rotation", "", Icon::Reset)
        .show_at(ui, place(0.0, 0.0, side), theme);
    let _ = knob("zoom", &mut zoom, 1.0..=6400.0)
        .logarithmic()
        .label("Zoom")
        .middle("Fit or 100%", "", Icon::ZoomFit)
        .show_at(ui, place(side + gap, 0.0, side), theme);
    let _ = angle_dial("off", &mut off)
        .label("Disabled")
        .enabled(false)
        .show_at(ui, place(2.0 * (side + gap), 0.0, side), theme);
    let row = density.row();
    let _ = angle_dial("small", &mut small)
        .zero(Zero::Right)
        .label("Angle")
        .show_at(ui, place(0.0, side + gap, row), theme);
    let _ = knob("small-knob", &mut zoom, 1.0..=6400.0)
        .logarithmic()
        .label("Zoom")
        .show_at(ui, place(row + gap, side + gap, row), theme);
}

fn densities_sheet(painter: &Painter, rect: Rect, theme: &Theme) {
    let columns = ["Compact", "Regular", "Touch"];
    let table = Table::new(
        painter,
        rect,
        theme,
        "Dials, live",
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
            Id::unique(("sue-dials-sheet", column)),
            UiBuilder::new().max_rect(room).layer_id(painter.layer_id()),
        );
        density.scope(&mut ui, |ui| live_column(ui, theme));
    }
}

#[cfg(test)]
mod tests;
