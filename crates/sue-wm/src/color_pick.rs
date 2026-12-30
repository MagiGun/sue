//! The color wheel every color control shares: a hue ring around a
//! saturation and value square or a lightness and saturation triangle, an
//! opacity bar, direct color entry and a swatch button that opens it.

mod code;
mod value;
pub use code::{color_code, parse_rgb_code};
pub use value::WheelColor;

use egui::{
    Color32, Id, Mesh, Pos2, Rect, Response, Sense, Shape, Stroke, StrokeKind, Ui, Vec2, pos2, vec2,
};

use crate::Theme;
use crate::ui::{Density, Elevation, Layer, Radius, Space, TextRole, focus_ring};

/// What a color control did this frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ColorPick {
    /// The color changed.
    pub changed: bool,
    /// The pointer is still dragging, so the change is a preview.
    pub dragging: bool,
    /// A drag ended this frame: commit what it previewed.
    pub released: bool,
    /// The wheel's shape button was pressed: every wheel shows the other
    /// shape from now on (see [`wheel_shape`]).
    pub reshaped: bool,
}

impl ColorPick {
    fn merge(self, other: Self) -> Self {
        Self {
            changed: self.changed || other.changed,
            dragging: self.dragging || other.dragging,
            released: self.released || other.released,
            reshaped: self.reshaped || other.reshaped,
        }
    }
}

/// What lies inside the color wheel's hue ring. A button at the wheel's
/// bottom right switches between the two, and every wheel in Sue follows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum WheelShape {
    /// Saturation across and value up a square: the HSV color space.
    #[default]
    Square,
    /// A triangle between the hue, white and black: lightness from black
    /// to white along one side, saturation toward the hue (HLS).
    Triangle,
}

impl WheelShape {
    /// The shape the button switches to.
    #[must_use]
    pub const fn other(self) -> Self {
        match self {
            Self::Square => Self::Triangle,
            Self::Triangle => Self::Square,
        }
    }
}

/// Where the shape every wheel draws is kept.
fn shape_id() -> Id {
    Id::NULL.with("sue-wheel-shape")
}

/// The shape every color wheel draws.
#[must_use]
pub fn wheel_shape(ctx: &egui::Context) -> WheelShape {
    ctx.data(|data| data.get_temp(shape_id()))
        .unwrap_or_default()
}

/// Sets the shape every color wheel draws, for a studio that keeps the
/// choice between sessions.
pub fn set_wheel_shape(ctx: &egui::Context, shape: WheelShape) {
    ctx.data_mut(|data| data.insert_temp(shape_id(), shape));
}

/// Hue (0 to 360), saturation and value (0 to 1) of sRGB bytes. Gray keeps
/// hue 0.
#[must_use]
pub fn hsv_of([r, g, b]: [u8; 3]) -> [f32; 3] {
    let [r, g, b] = [r, g, b].map(|value| f32::from(value) / 255.0);
    let max = r.max(g).max(b);
    let delta = max - r.min(g).min(b);
    let h = if delta <= 0.0 {
        0.0
    } else if max == r {
        60.0 * ((g - b) / delta).rem_euclid(6.0)
    } else if max == g {
        60.0 * ((b - r) / delta + 2.0)
    } else {
        60.0 * ((r - g) / delta + 4.0)
    };
    [h, if max <= 0.0 { 0.0 } else { delta / max }, max]
}

/// Hue (0 to 360), lightness and saturation (0 to 1) of sRGB bytes, the
/// numbers of the triangle wheel. Gray keeps hue 0 and saturation 0.
#[must_use]
pub fn hls_of(rgb: [u8; 3]) -> [f32; 3] {
    let [h, s, v] = hsv_of(rgb);
    let l = v * (1.0 - s / 2.0);
    let room = l.min(1.0 - l);
    let saturation = if room <= 0.0 {
        0.0
    } else {
        ((v - l) / room).clamp(0.0, 1.0)
    };
    [h, l, saturation]
}

/// sRGB bytes of hue (0 to 360), saturation and value (0 to 1).
#[must_use]
pub fn rgb_of([h, s, v]: [f32; 3]) -> [u8; 3] {
    let h = h.rem_euclid(360.0) / 60.0;
    let c = v * s;
    let x = c * (1.0 - (h % 2.0 - 1.0).abs());
    let (r, g, b) = match h as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = v - c;
    [r + m, g + m, b + m].map(|value| (value * 255.0).round().clamp(0.0, 255.0) as u8)
}

fn opaque([r, g, b]: [u8; 3]) -> Color32 {
    Color32::from_rgb(r, g, b)
}

/// A checkerboard under translucent colors.
fn checker(ui: &Ui, rect: Rect, radius: f32) {
    checker_fill(ui.painter(), rect, radius, 6.0);
}

/// What clear looks like: a checkerboard of `cell`-point squares filling
/// `rect`, its corners rounded by `radius` (a pill when it is half the
/// height). Every transparent swatch and opacity track in Sue draws it, so
/// clear looks the same everywhere.
pub fn checker_fill(painter: &egui::Painter, rect: Rect, radius: f32, cell: f32) {
    let ctx = painter.ctx();
    let id = Id::NULL.with("sue-checker-texture");
    let texture = ctx.data(|data| data.get_temp::<egui::TextureHandle>(id));
    let texture = texture.unwrap_or_else(|| {
        let (light, dark) = (Color32::WHITE, Color32::from_gray(204));
        let image = egui::ColorImage::new([2, 2], vec![light, dark, dark, light]);
        let handle = ctx.load_texture("sue-checker", image, egui::TextureOptions::NEAREST_REPEAT);
        ctx.data_mut(|data| data.insert_temp(id, handle.clone()));
        handle
    });
    let uv = Rect::from_min_size(pos2(0.0, 0.0), rect.size() / (cell.max(0.5) * 2.0));
    painter.add(
        egui::epaint::RectShape::filled(rect, radius, Color32::WHITE)
            .with_texture(texture.id(), uv),
    );
}

/// The color of saturation `s` and value `v` at `hue`, as a vertex color.
fn shade(hue: f32, s: f32, v: f32) -> Color32 {
    opaque(rgb_of([hue, s, v]))
}

/// Adds the quad `a b c d` (corners in order around it) as two triangles.
fn add_quad(mesh: &mut Mesh, [a, b, c, d]: [u32; 4]) {
    mesh.add_triangle(a, b, c);
    mesh.add_triangle(a, c, d);
}

/// The hue ring. egui does not antialias meshes, so each round edge carries
/// its own one point feather: the ring is four concentric loops of
/// vertices, the innermost and outermost fully transparent. The feather
/// stays between `inner - 1` and `outer`, so nothing lands outside the
/// wheel's radius.
fn ring_mesh(center: Pos2, inner: f32, outer: f32) -> Mesh {
    // Each loop's radius and whether it carries the hue, hole outward.
    let loops = [
        (inner - 1.0, false),
        (inner, true),
        (outer - 1.0, true),
        (outer, false),
    ];
    let per_spoke = loops.len() as u32;
    // Finer for bigger wheels, between what looks round and what stays cheap.
    let segments = (outer as u32).clamp(96, 360);
    let mut mesh = Mesh::default();
    for spoke in 0..=segments {
        let turn = spoke as f32 / segments as f32;
        let hue = shade(turn * 360.0, 1.0, 1.0);
        let (sin, cos) = (turn * std::f32::consts::TAU).sin_cos();
        for (radius, opaque) in loops {
            let color = if opaque { hue } else { Color32::TRANSPARENT };
            mesh.colored_vertex(center + vec2(cos, sin) * radius, color);
        }
    }
    // Join every spoke to the next, one quad per pair of neighbouring loops.
    for spoke in 0..segments {
        let here = spoke * per_spoke;
        let next = here + per_spoke;
        for band in 0..per_spoke - 1 {
            add_quad(
                &mut mesh,
                [here + band, here + band + 1, next + band + 1, next + band],
            );
        }
    }
    mesh
}

/// The saturation and value square at `hue`.
fn square_mesh(square: Rect, hue: f32) -> Mesh {
    let mut mesh = Mesh::default();
    // A cell about two points wide. Coarser cells let the grid show, the
    // diagonal fold inside each one breaking the gradient into blocks.
    let cells = ((square.width() / 2.0).round() as usize).clamp(24, 96);
    for row in 0..=cells {
        for column in 0..=cells {
            let (s, v) = (
                column as f32 / cells as f32,
                1.0 - row as f32 / cells as f32,
            );
            mesh.colored_vertex(
                pos2(
                    square.left() + s * square.width(),
                    square.top() + (1.0 - v) * square.height(),
                ),
                shade(hue, s, v),
            );
            if row > 0 && column > 0 {
                let at = (row * (cells + 1) + column) as u32;
                let up = at - (cells + 1) as u32;
                add_quad(&mut mesh, [up - 1, up, at, at - 1]);
            }
        }
    }
    mesh
}

/// The triangle of the HLS wheel: its corners at the pure hue, at white
/// and at black. The hue corner points at the hue on the ring.
#[derive(Clone, Copy, Debug)]
struct Triangle {
    hue: Pos2,
    white: Pos2,
    black: Pos2,
}

impl Triangle {
    /// The triangle inside a circle of `radius` around `center`, its hue
    /// corner toward `hue` degrees.
    fn new(center: Pos2, radius: f32, hue: f32) -> Self {
        let corner = |turn: f32| {
            let angle = (hue + turn).to_radians();
            center + vec2(angle.cos(), angle.sin()) * radius
        };
        Self {
            hue: corner(0.0),
            white: corner(120.0),
            black: corner(240.0),
        }
    }

    /// The point of shares `hue` of the pure hue and `white` of white, the
    /// rest black.
    fn mix(&self, hue: f32, white: f32) -> Pos2 {
        let black = 1.0 - hue - white;
        pos2(
            hue * self.hue.x + white * self.white.x + black * self.black.x,
            hue * self.hue.y + white * self.white.y + black * self.black.y,
        )
    }

    /// Where saturation `s` and value `v` lie: the color is the share
    /// `s * v` of the pure hue plus `v * (1 - s)` of white.
    fn at(&self, s: f32, v: f32) -> Pos2 {
        self.mix(s * v, v * (1.0 - s))
    }

    /// The shares of the pure hue, white and black at `point`; one is
    /// below 0 outside the triangle.
    fn weights(&self, point: Pos2) -> [f32; 3] {
        let (along, across, to) = (
            self.white - self.hue,
            self.black - self.hue,
            point - self.hue,
        );
        let (d00, d01, d11) = (along.dot(along), along.dot(across), across.dot(across));
        let (d20, d21) = (to.dot(along), to.dot(across));
        let denominator = d00 * d11 - d01 * d01;
        if denominator.abs() <= f32::EPSILON {
            return [1.0, 0.0, 0.0];
        }
        let white = (d11 * d20 - d01 * d21) / denominator;
        let black = (d00 * d21 - d01 * d20) / denominator;
        [1.0 - white - black, white, black]
    }

    /// The point of the triangle nearest `point`.
    fn nearest(&self, point: Pos2) -> Pos2 {
        if self.weights(point).iter().all(|share| *share >= 0.0) {
            return point;
        }
        let on_side = |a: Pos2, b: Pos2| {
            let side = b - a;
            let t = if side.length_sq() <= f32::EPSILON {
                0.0
            } else {
                ((point - a).dot(side) / side.length_sq()).clamp(0.0, 1.0)
            };
            a + side * t
        };
        [
            on_side(self.hue, self.white),
            on_side(self.white, self.black),
            on_side(self.black, self.hue),
        ]
        .into_iter()
        .min_by(|a, b| a.distance(point).total_cmp(&b.distance(point)))
        .unwrap_or(point)
    }

    /// Saturation and value of the point of the triangle nearest `point`.
    fn pick(&self, point: Pos2) -> [f32; 2] {
        let [hue, white, _] = self.weights(self.nearest(point));
        let v = (hue + white).clamp(0.0, 1.0);
        let s = if v <= 0.0 {
            0.0
        } else {
            (hue / v).clamp(0.0, 1.0)
        };
        [s, v]
    }

    /// The triangle filled with its colors at `hue`, cut into small enough
    /// pieces that its gradient shows no crease, its three sides feathered
    /// over `feather` points outward, since egui antialiases no mesh.
    fn mesh(&self, hue: f32, feather: f32) -> Mesh {
        let color = |share_hue: f32, share_white: f32| {
            let v = (share_hue + share_white).clamp(0.0, 1.0);
            let s = if v <= 0.0 { 0.0 } else { share_hue / v };
            shade(hue, s.clamp(0.0, 1.0), v)
        };
        let mut mesh = Mesh::default();
        let steps = ((self.hue.distance(self.white) / 2.0).round() as usize).clamp(24, 96);
        // Row `i` holds the points of hue share i/steps, from no white to
        // all that is left.
        let first = |i: usize| (i * (steps + 1) - i * i.saturating_sub(1) / 2) as u32;
        for i in 0..=steps {
            for j in 0..=steps - i {
                let (a, w) = (i as f32 / steps as f32, j as f32 / steps as f32);
                mesh.colored_vertex(self.mix(a, w), color(a, w));
            }
        }
        for i in 0..steps {
            let (row, next) = (first(i), first(i + 1));
            for j in 0..(steps - i) as u32 {
                mesh.add_triangle(row + j, next + j, row + j + 1);
                if (j as usize) + 1 < steps - i {
                    mesh.add_triangle(next + j, next + j + 1, row + j + 1);
                }
            }
        }
        // The feather along each side: the side's colors fading outward.
        let middle = self.mix(1.0 / 3.0, 1.0 / 3.0);
        let sides = [
            ((1.0, 0.0), (0.0, 1.0)),
            ((0.0, 1.0), (0.0, 0.0)),
            ((0.0, 0.0), (1.0, 0.0)),
        ];
        for ((a0, w0), (a1, w1)) in sides {
            let (from, to) = (self.mix(a0, w0), self.mix(a1, w1));
            let mut out = (to - from).rot90().normalized();
            if out.dot(from - middle) < 0.0 {
                out = -out;
            }
            let base = mesh.vertices.len() as u32;
            for step in 0..=steps {
                let t = step as f32 / steps as f32;
                let (a, w) = (a0 + (a1 - a0) * t, w0 + (w1 - w0) * t);
                let at = from + (to - from) * t;
                mesh.colored_vertex(at, color(a, w));
                mesh.colored_vertex(at + out * feather, Color32::TRANSPARENT);
                if step > 0 {
                    let low = base + (step as u32 - 1) * 2;
                    mesh.add_triangle(low, low + 1, low + 2);
                    mesh.add_triangle(low + 1, low + 3, low + 2);
                }
            }
        }
        mesh
    }
}

/// The side of the shape button of a wheel `side` points across, or
/// `None` when the wheel's corner is too small to hold one.
fn shape_button_side(ui: &Ui, side: f32) -> Option<f32> {
    // The corner of the wheel's square outside the ring holds a square of
    // a little over a quarter of the radius.
    let room = side / 2.0 * 0.26;
    let button = room.min(Density::of(ui).icon_button());
    (button >= 12.0).then_some(button)
}

/// The button at the wheel's bottom right that switches its shape. Its
/// picture is the shape it switches to.
fn shape_button(ui: &mut Ui, area: Rect, id: Id, shape: WheelShape) -> Option<Response> {
    let side = shape_button_side(ui, area.width())?;
    let rect = Rect::from_min_max(area.max - Vec2::splat(side), area.max);
    let response = ui.interact(rect, id.with("shape-button"), Sense::click());
    let label = match shape {
        WheelShape::Square => tr!("color-wheel-show-triangle"),
        WheelShape::Triangle => tr!("color-wheel-show-square"),
    };
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &label));
    // The fill, text and focus colors egui's own widgets have, which
    // [`Theme::visuals`] sets from the color roles, since a wheel is drawn
    // without a theme at hand.
    let visuals = ui.visuals().widgets.clone();
    let lit = response.hovered() || response.is_pointer_button_down_on();
    let t = if lit { 1.0 } else { 0.0 };
    let corner = visuals.inactive.corner_radius;
    let painter = ui.painter();
    painter.rect_filled(
        rect,
        corner,
        Color32::TRANSPARENT.lerp_to_gamma(visuals.hovered.weak_bg_fill, t),
    );
    let ink = visuals
        .inactive
        .fg_stroke
        .color
        .lerp_to_gamma(visuals.hovered.fg_stroke.color, t);
    // The icon stroke rule of the tokens: 1.5 at 16 to 20 points.
    let icon = side * 0.55;
    let stroke = Stroke::new(1.5 * (icon / icon.clamp(16.0, 20.0)), ink);
    let c = rect.center();
    match shape.other() {
        WheelShape::Square => {
            painter.rect_stroke(
                Rect::from_center_size(c, Vec2::splat(icon * 0.8)),
                1.0,
                stroke,
                StrokeKind::Middle,
            );
        }
        WheelShape::Triangle => {
            let r = icon * 0.55;
            let corners: Vec<Pos2> = [270.0_f32, 30.0, 150.0]
                .iter()
                .map(|degrees| {
                    let angle = degrees.to_radians();
                    c + vec2(angle.cos(), angle.sin()) * r + vec2(0.0, r * 0.12)
                })
                .collect();
            painter.add(Shape::closed_line(corners, stroke));
        }
    }
    if crate::ui::focus_visible(ui.ctx()) && response.has_focus() {
        painter.rect_stroke(rect, corner, visuals.active.bg_stroke, StrokeKind::Outside);
    }
    Some(response.on_hover_text(label))
}

/// A hue ring around a saturation and value square or a lightness and
/// saturation triangle ([`wheel_shape`]), `side` points across, editing
/// `rgba` in place. A button at the bottom right switches the shape of
/// every wheel. The hue of a gray is remembered under `id`, so dragging
/// into gray and back keeps it.
pub fn color_wheel(ui: &mut Ui, id: Id, rgba: &mut [u8; 4], side: f32) -> ColorPick {
    let [r, g, b, _] = *rgba;
    let rgb = [r, g, b];
    let hue_id = id.with("hue");
    let previous = ui.data(|data| data.get_temp::<WheelColor>(hue_id));
    let mut color = previous.unwrap_or_else(|| WheelColor::new(rgb, 0.));
    color.sync(rgb);
    let (pick, chosen) = wheel_input(ui, id, &mut color, side);
    if Some(color) != previous {
        ui.data_mut(|data| data.insert_temp(hue_id, color));
    }
    if chosen {
        rgba[..3].copy_from_slice(&color.rgb());
    }
    pick
}

/// Reserve space for the full black and white selection marker even
/// when a value is at the very corner of the square or triangle.
fn wheel_marks(inner: f32) -> (f32, f32) {
    let marker = (inner * 0.075).clamp(2.5, 4.5);
    ((inner - marker - 4.0).max(inner * 0.55), marker)
}

fn wheel_input(ui: &mut Ui, id: Id, color: &mut WheelColor, side: f32) -> (ColorPick, bool) {
    if !side.is_finite() || side < 1. {
        return (ColorPick::default(), false);
    }
    let (area, response) = ui.allocate_exact_size(vec2(side, side), Sense::click_and_drag());
    if !ui.is_rect_visible(area) && !response.dragged() && !response.drag_stopped() {
        return (ColorPick::default(), false);
    }
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::Role::ColorWell, true, tr!("color-wheel-picker"))
    });
    let center = area.center();
    let outer = side / 2.0;
    let inner = outer * 0.84;
    let shape = wheel_shape(ui.ctx());
    let hsv = color.hsv();

    ui.painter()
        .add(Shape::mesh(ring_mesh(center, inner, outer)));
    let (reach, marker) = wheel_marks(inner);
    let square = Rect::from_center_size(center, Vec2::splat(reach * std::f32::consts::SQRT_2));
    let triangle = Triangle::new(center, reach, hsv[0]);
    let mark = match shape {
        WheelShape::Square => {
            ui.painter().add(Shape::mesh(square_mesh(square, hsv[0])));
            pos2(
                square.left() + hsv[1] * square.width(),
                square.top() + (1.0 - hsv[2]) * square.height(),
            )
        }
        WheelShape::Triangle => {
            ui.painter().add(Shape::mesh(triangle.mesh(hsv[0], 1.0)));
            triangle.at(hsv[1], hsv[2])
        }
    };

    // Markers, white over black so they show on any color.
    let angle = hsv[0].to_radians();
    let ring_mark = center + vec2(angle.cos(), angle.sin()) * (inner + outer) / 2.0;
    let radius = (outer - inner) / 2.0;
    ui.painter()
        .circle_stroke(ring_mark, radius, Stroke::new(1.5, Color32::WHITE));
    ui.painter()
        .circle_stroke(ring_mark, radius + 1.0, Stroke::new(1.0, Color32::BLACK));
    ui.painter()
        .circle_stroke(mark, marker, Stroke::new(1.5, Color32::WHITE));
    ui.painter()
        .circle_stroke(mark, marker + 1.0, Stroke::new(1.0, Color32::BLACK));

    // The shape button lies over the wheel's corner, so a press on it is
    // not a pick. egui hands a drag that starts on a click-only button to
    // the wheel under it, so a hand that slips while pressing the button
    // must not turn the hue either.
    // egui forgets where the press began on the frame it ends, so it is
    // remembered for the frame the drag stops.
    let button = shape_button(ui, area, id, shape);
    let held_id = id.with("wheel-gesture");
    let region = |point: Pos2| {
        let radius = (point - center).length();
        if radius > outer || button.as_ref().is_some_and(|b| b.rect.contains(point)) {
            None
        } else {
            Some(radius >= inner)
        }
    };
    let gesture = if response.is_pointer_button_down_on() || response.dragged() {
        let gesture = ui
            .input(|input| input.pointer.press_origin())
            .and_then(region);
        ui.data_mut(|data| data.insert_temp(held_id, gesture));
        gesture
    } else if response.drag_stopped() || response.clicked() {
        ui.data_mut(|data| data.remove_temp::<Option<bool>>(held_id))
            .unwrap_or_else(|| response.interact_pointer_pos().and_then(region))
    } else {
        None
    };
    let mut pick = ColorPick {
        dragging: response.dragged() && gesture.is_some(),
        released: response.drag_stopped() && gesture.is_some(),
        ..ColorPick::default()
    };
    if let Some(button) = button
        && button.clicked()
    {
        set_wheel_shape(ui.ctx(), shape.other());
        pick.reshaped = true;
        ui.ctx().request_repaint();
    }

    // Picking: a press on the ring turns the hue, one inside sets
    // saturation and value, and the drag keeps doing what the press began.
    if let Some(pointer) = response.interact_pointer_pos().or_else(|| {
        if response.drag_stopped() {
            ui.input(|i| i.pointer.interact_pos())
        } else {
            None
        }
    }) && let Some(on_ring) = gesture
        && (response.dragged()
            || response.clicked()
            || response.drag_started()
            || response.drag_stopped())
    {
        let mut next = hsv;
        // The ring begins at its own inner edge: a press on the square's
        // corner or just past the triangle's tip, both close to it,
        // stays with the shape instead of turning the hue.
        if on_ring {
            let offset = pointer - center;
            if offset.length_sq() > f32::EPSILON {
                next[0] = offset.y.atan2(offset.x).to_degrees().rem_euclid(360.0);
                if next[1] == 0. && next[2] == 0. {
                    next[1] = 1.;
                }
            }
        } else {
            match shape {
                WheelShape::Square => {
                    next[1] = ((pointer.x - square.left()) / square.width()).clamp(0.0, 1.0);
                    next[2] = 1.0 - ((pointer.y - square.top()) / square.height()).clamp(0.0, 1.0);
                }
                WheelShape::Triangle => {
                    [next[1], next[2]] = triangle.pick(pointer);
                }
            }
        }
        let before = color.rgb();
        color.set_hsv(next);
        pick.changed = color.rgb() != before;
        return (pick, true);
    }
    (pick, false)
}

/// An opacity bar under the wheel, `width` points wide.
pub fn alpha_bar(ui: &mut Ui, rgba: &mut [u8; 4], width: f32) -> ColorPick {
    let (bar, response) = ui.allocate_exact_size(vec2(width, 14.0), Sense::click_and_drag());
    checker(ui, bar, 0.0);
    let mut mesh = Mesh::default();
    let [r, g, b] = [rgba[0], rgba[1], rgba[2]];
    mesh.colored_vertex(bar.left_top(), Color32::from_rgba_unmultiplied(r, g, b, 0));
    mesh.colored_vertex(bar.right_top(), opaque([r, g, b]));
    mesh.colored_vertex(bar.right_bottom(), opaque([r, g, b]));
    mesh.colored_vertex(
        bar.left_bottom(),
        Color32::from_rgba_unmultiplied(r, g, b, 0),
    );
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    ui.painter().add(Shape::mesh(mesh));
    // The handle, white over black like the wheel's marks, so it shows on
    // the light checkerboard of a light theme too.
    let x = bar.left() + f32::from(rgba[3]) / 255.0 * bar.width();
    let handle = Rect::from_center_size(pos2(x, bar.center().y), vec2(5.0, bar.height() + 4.0));
    ui.painter().rect_stroke(
        handle,
        1.0,
        Stroke::new(1.5, Color32::WHITE),
        StrokeKind::Middle,
    );
    ui.painter().rect_stroke(
        handle.expand(1.0),
        2.0,
        Stroke::new(1.0, Color32::BLACK),
        StrokeKind::Middle,
    );
    let mut pick = ColorPick {
        dragging: response.dragged(),
        released: response.drag_stopped(),
        ..ColorPick::default()
    };
    if let Some(pointer) = response.interact_pointer_pos()
        && (response.dragged() || response.clicked() || response.drag_started())
    {
        let alpha =
            (((pointer.x - bar.left()) / bar.width()).clamp(0.0, 1.0) * 255.0).round() as u8;
        if alpha != rgba[3] {
            rgba[3] = alpha;
            pick.changed = true;
        }
    }
    pick
}

/// A swatch with corners of `radius`, a checkerboard under its
/// translucent part and `edge` around it.
fn swatch_with(ui: &Ui, rect: Rect, rgba: [u8; 4], radius: f32, edge: Stroke) {
    if rgba[3] < 255 {
        checker(ui, rect, radius);
    }
    ui.painter().rect_filled(
        rect,
        radius,
        Color32::from_rgba_unmultiplied(rgba[0], rgba[1], rgba[2], rgba[3]),
    );
    ui.painter()
        .rect_stroke(rect, radius, edge, StrokeKind::Inside);
}

/// The swatch of a color, with a checkerboard under its translucent part.
pub fn swatch(ui: &mut Ui, rect: Rect, rgba: [u8; 4], theme: &Theme) {
    swatch_with(ui, rect, rgba, theme.radius(Radius::Xs), theme.hairline());
}

/// A swatch button that opens the color wheel (and the opacity bar when
/// `alpha`) in a popup next to it, with the color's numbers underneath.
/// It is as tall as the other controls of its row, so it never makes a
/// toolbar or a settings row taller (a touch layout makes the whole row
/// taller, not one swatch), and twice as wide.
pub fn color_button(
    ui: &mut Ui,
    id_salt: impl std::hash::Hash + std::fmt::Debug,
    rgba: &mut [u8; 4],
    alpha: bool,
    theme: &Theme,
) -> ColorPick {
    let height = ui.spacing().interact_size.y.round();
    let (rect, response) = ui.allocate_exact_size(vec2(height * 2.0, height), Sense::click());
    let corner = theme.radius(Radius::Md);
    let edge = if response.hovered() {
        theme.hairline_active()
    } else {
        Stroke::new(theme.border_width, theme.border_strong())
    };
    swatch_with(ui, rect, *rgba, corner, edge);
    focus_ring(ui, &response, corner, theme);
    let label = tr!("pick-a-color");
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &label));
    let response = response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(label);
    let id = ui.scope_id().with(id_salt);
    let open_id = id.with("open");
    let size_id = id.with("size");
    let mut open = ui
        .data(|data| data.get_temp::<bool>(open_id))
        .unwrap_or(false);
    if response.clicked() {
        open = !open;
    }
    let mut pick = ColorPick::default();
    // The popup fades in when it opens and out when it closes.
    let shown = if open { 1.0 } else { 0.0 };
    if shown > 0.0 {
        // Below the swatch, right-aligned to it, flipped above when the
        // window has no room; over the window it was opened from.
        let gap = theme.space(Space::P8);
        let margin = theme.space(Space::P4);
        let screen = ui.ctx().content_rect();
        let rect = crate::ui::on_screen(ui, rect);
        let size = ui
            .data(|data| data.get_temp::<Vec2>(size_id))
            .unwrap_or(vec2(200.0, 330.0));
        let mut at = pos2(rect.right() - size.x, rect.bottom() + gap);
        if at.y + size.y > screen.bottom() - margin {
            at.y = (rect.top() - gap - size.y).max(screen.top() + margin);
        }
        at.x = at.x.clamp(
            screen.left() + margin,
            (screen.right() - size.x - margin).max(screen.left() + margin),
        );
        let popup = egui::Area::new(id.with("popup"))
            .order(Layer::Popover.order())
            .fixed_pos(at)
            .fade_in(false)
            .interactable(open)
            .show(ui.ctx(), |ui| {
                ui.set_opacity(shown);
                crate::widgets::window_frame(theme)
                    .shadow(theme.elevation(Elevation::Floating))
                    .inner_margin(egui::Margin::same(
                        theme.card_padding().clamp(0.0, 127.0) as i8
                    ))
                    .show(ui, |ui| {
                        let pad = 2. * (margin + theme.card_padding() + theme.border_width);
                        let room = (screen.size() - Vec2::splat(pad)).max(Vec2::splat(1.));
                        let side = POPUP_WHEEL.min(room.x);
                        ui.set_width(side);
                        if side >= 140. && room.y >= side + 7. * Density::of(ui).row() {
                            return color_popup(ui, id, rgba, alpha, theme, side);
                        }
                        crate::ui::ScrollView::vertical(("picker", id))
                            .min_scrolled_height(0.)
                            .max_height(room.y)
                            .auto_shrink(false, true)
                            .show(ui, theme, |ui| {
                                color_popup(ui, id, rgba, alpha, theme, side)
                            })
                            .inner
                    })
                    .inner
            });
        if open {
            pick = popup.inner;
            let inside = popup.response.rect;
            ui.data_mut(|data| data.insert_temp(size_id, inside.size()));
            // A press anywhere else, or Esc, closes it.
            let outside = ui.input(|input| {
                input.pointer.any_pressed()
                    && input
                        .pointer
                        .interact_pos()
                        .is_some_and(|point| !inside.contains(point) && !rect.contains(point))
            });
            let escape =
                ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
            if outside || escape {
                open = false;
            }
        }
    }
    ui.data_mut(|data| data.insert_temp(open_id, open));
    pick
}

/// How wide the wheel in the color button's popup is.
const POPUP_WHEEL: f32 = 180.0;

/// What the color button's popup holds: the wheel, the opacity bar, the
/// numbers and a row of grays.
fn color_popup(
    ui: &mut Ui,
    id: Id,
    rgba: &mut [u8; 4],
    alpha: bool,
    theme: &Theme,
    side: f32,
) -> ColorPick {
    let mut pick = ColorPick::default();
    ui.spacing_mut().item_spacing = Vec2::splat(theme.space(Space::P8));
    pick = pick.merge(color_wheel(ui, id, rgba, side));
    if alpha {
        pick = pick.merge(alpha_bar(ui, rgba, side));
    }
    let height = Density::of(ui).control_height();
    let (rect, _) = ui.allocate_exact_size(vec2(side, height), Sense::hover());
    if let Some(next) = color_code(
        ui,
        id.with("entry"),
        rect,
        *rgba,
        alpha,
        &tr!("color-code"),
        theme,
    ) && *rgba != next
    {
        *rgba = next;
        pick.changed = true;
    }
    let rgb = [rgba[0], rgba[1], rgba[2]];
    let mut selected = ui
        .data(|data| data.get_temp::<WheelColor>(id.with("hue")))
        .unwrap_or_else(|| WheelColor::new(rgb, 0.));
    selected.sync(rgb);
    // The numbers of the color space the wheel shows.
    let percent = |share: f32| share * 100.0;
    let numbers = match wheel_shape(ui.ctx()) {
        WheelShape::Square => {
            let [h, s, v] = selected.hsv();
            format!("H {h:.0}  S {:.0}  V {:.0}", percent(s), percent(v))
        }
        WheelShape::Triangle => {
            let [_, l, s] = hls_of(rgb);
            let h = selected.hsv()[0];
            format!("H {h:.0}  L {:.0}  S {:.0}", percent(l), percent(s))
        }
    };
    let numbers = if alpha {
        format!("{numbers}  A {:.0}%", f32::from(rgba[3]) / 2.55)
    } else {
        numbers
    };
    ui.label(
        egui::RichText::new(numbers)
            .font(theme.text_font(TextRole::Caption))
            .color(theme.text_muted()),
    );
    // A row of grays for Sue's monochrome look, as wide as the wheel.
    const GRAYS: [u8; 9] = [0, 32, 64, 96, 128, 160, 192, 224, 255];
    let gap = theme.space(Space::P2);
    let grays: &[u8] = if side < 140. {
        &[0, 64, 128, 192, 255]
    } else {
        &GRAYS
    };
    let cell = ((side - gap * (grays.len() - 1) as f32) / grays.len() as f32).max(1.);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = gap;
        for &value in grays {
            let (rect, response) = ui.allocate_exact_size(Vec2::splat(cell), Sense::click());
            swatch(ui, rect, [value, value, value, 255], theme);
            if response.hovered() {
                ui.painter().rect_stroke(
                    rect,
                    theme.radius(Radius::Xs),
                    theme.hairline_active(),
                    StrokeKind::Inside,
                );
            }
            if response.clicked() {
                let next = [value, value, value, rgba[3]];
                if next != *rgba {
                    *rgba = next;
                    pick.changed = true;
                }
            }
        }
    });
    pick
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, Pos2};

    #[test]
    fn hsv_round_trips_through_rgb() {
        for rgb in [
            [255, 0, 0],
            [12, 200, 99],
            [128, 128, 128],
            [0, 0, 0],
            [250, 250, 10],
        ] {
            assert_eq!(rgb_of(hsv_of(rgb)), rgb, "{rgb:?}");
        }
        assert_eq!(hsv_of([255, 0, 0]), [0.0, 1.0, 1.0]);
        assert_eq!(rgb_of([120.0, 1.0, 1.0]), [0, 255, 0]);
    }

    #[test]
    fn hls_numbers_follow_lightness_and_saturation() {
        assert_eq!(hls_of([255, 0, 0]), [0.0, 0.5, 1.0]);
        assert_eq!(hls_of([255, 255, 255]), [0.0, 1.0, 0.0]);
        assert_eq!(hls_of([0, 0, 0]), [0.0, 0.0, 0.0]);
        let [h, l, s] = hls_of([128, 128, 128]);
        assert!(h == 0.0 && (l - 0.502).abs() < 0.01 && s == 0.0);
        // A light, half saturated blue: lightness 0.75, saturation 0.5.
        let [h, l, s] = hls_of([159, 159, 223]);
        assert!((h - 240.0).abs() < 0.5, "{h}");
        assert!((l - 0.749).abs() < 0.01, "{l}");
        assert!((s - 0.5).abs() < 0.01, "{s}");
    }

    fn press(pos: Pos2, pressed: bool) -> Event {
        Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        }
    }

    /// Draws a wheel 200 points across at the top left for each frame of
    /// events, and answers what each frame picked.
    fn wheel_frames(
        ctx: &egui::Context,
        rgba: &mut [u8; 4],
        frames: Vec<Vec<Event>>,
    ) -> Vec<ColorPick> {
        let mut picks = Vec::new();
        for events in frames {
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(400.0, 400.0))),
                events,
                ..egui::RawInput::default()
            };
            ctx.run_ui(raw, |ui| {
                egui::Area::new(Id::unique("wheel"))
                    .fixed_pos(Pos2::ZERO)
                    .show(ui.ctx(), |ui| {
                        ui.spacing_mut().item_spacing = Vec2::ZERO;
                        picks.push(color_wheel(ui, Id::unique("test"), rgba, 200.0));
                    });
            })
            .drop_without_applying_deltas();
        }
        picks
    }

    /// A click at `at` after two quiet frames, so egui knows the wheel.
    fn click_at(at: Pos2) -> Vec<Vec<Event>> {
        vec![
            Vec::new(),
            Vec::new(),
            vec![Event::PointerMoved(at)],
            vec![press(at, true)],
            vec![press(at, false)],
            Vec::new(),
        ]
    }

    /// The color button's popup sits on the popover layer, the order of
    /// dialogs: opened from a dialog, it still lies over it and takes the
    /// picks, and a press beside it closes it.
    #[test]
    fn the_popup_over_a_dialog_takes_the_pick() {
        let ctx = egui::Context::default();
        let theme = Theme::from_rice(&sue_rice::RiceSchema::parse(sue_rice::DEFAULT_RICE).unwrap());
        let dialog = Id::unique("test-dialog");
        let mut rgba = [255, 255, 255, 255];
        let frame = |events: Vec<Event>, rgba: &mut [u8; 4]| {
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(600.0, 600.0))),
                events,
                ..egui::RawInput::default()
            };
            let mut pick = ColorPick::default();
            ctx.run_ui(raw, |ui| {
                egui::Area::new(dialog)
                    .order(Layer::Dialog.order())
                    .fixed_pos(pos2(100.0, 20.0))
                    .show(ui.ctx(), |ui| {
                        ui.spacing_mut().item_spacing = Vec2::ZERO;
                        ui.set_min_size(vec2(400.0, 400.0));
                        pick = color_button(ui, "test", rgba, false, &theme);
                    });
            })
            .drop_without_applying_deltas();
            pick
        };
        let click = |at: Pos2| {
            vec![
                vec![Event::PointerMoved(at)],
                vec![press(at, true)],
                vec![press(at, false)],
            ]
        };
        for _ in 0..2 {
            frame(Vec::new(), &mut rgba);
        }
        // The swatch is the dialog's first widget, at its top left.
        for events in click(pos2(110.0, 30.0)) {
            frame(events, &mut rgba);
        }
        for _ in 0..30 {
            frame(Vec::new(), &mut rgba);
        }
        let popup = ctx.memory(|memory| {
            memory
                .layer_ids()
                .filter(|layer| layer.order == Layer::Popover.order() && layer.id != dialog)
                .find_map(|layer| memory.area_rect(layer.id))
        });
        let popup = popup.expect("the popup opened");
        let top = ctx.memory(|memory| memory.layer_ids().last());
        assert_ne!(
            top.map(|layer| layer.id),
            Some(dialog),
            "the dialog covers the popup"
        );
        // The middle of the wheel, the first thing in the popup.
        let margin = theme.card_padding().clamp(0.0, 127.0).trunc();
        let middle = popup.min + Vec2::splat(margin + POPUP_WHEEL / 2.0);
        let mut changed = false;
        for events in click(middle) {
            changed |= frame(events, &mut rgba).changed;
        }
        assert!(changed, "the press on the popup's wheel picked nothing");
        assert_ne!(rgba, [255, 255, 255, 255]);
        // A press beside it closes it.
        for events in click(pos2(560.0, 560.0)) {
            frame(events, &mut rgba);
        }
        for _ in 0..30 {
            frame(Vec::new(), &mut rgba);
        }
        let before = rgba;
        for events in click(middle) {
            frame(events, &mut rgba);
        }
        assert_eq!(rgba, before, "the closed popup still picked");
    }

    #[test]
    fn the_wheel_picks_by_eye() {
        let ctx = egui::Context::default();
        let mut rgba = [255, 255, 255, 255];
        let picks = wheel_frames(&ctx, &mut rgba, click_at(pos2(100.0, 100.0)));
        // The middle of the square: half saturation, half value, hue 0.
        assert!(picks.iter().any(|pick| pick.changed));
        let [h, s, v] = hsv_of([rgba[0], rgba[1], rgba[2]]);
        assert!(h.abs() < 1.0 && (s - 0.5).abs() < 0.05 && (v - 0.5).abs() < 0.05);
        assert_eq!(rgba[3], 255, "opacity untouched");
    }

    #[test]
    fn the_ring_keeps_a_new_hue_at_zero_value() {
        let ctx = egui::Context::default();
        let mut rgba = [0, 0, 0, 73];
        let picks = wheel_frames(&ctx, &mut rgba, click_at(pos2(100., 192.)));
        assert!(picks.iter().all(|pick| !pick.changed));
        assert_eq!(rgba, [0, 0, 0, 73]);
        let mut wheel = ctx
            .data(|data| data.get_temp::<WheelColor>(Id::unique("test").with("hue")))
            .unwrap();
        let [h, s, v] = wheel.hsv();
        assert!((h - 90.).abs() < 0.01 && s == 1. && v == 0.);
        wheel.set_hsv([h, s, 1.]);
        assert_eq!(wheel.rgb(), [128, 255, 0]);
    }

    #[test]
    fn a_blank_corner_ignores_clicks_and_a_ring_drag_stays_on_the_ring() {
        let ctx = egui::Context::default();
        let mut rgba = [255, 0, 0, 85];
        wheel_frames(&ctx, &mut rgba, click_at(pos2(5., 5.)));
        assert_eq!(rgba, [255, 0, 0, 85]);
        let start = pos2(192., 100.);
        let end = pos2(100., 134.);
        let frames = vec![
            vec![Event::PointerMoved(start)],
            vec![press(start, true)],
            vec![Event::PointerMoved(end)],
            vec![press(end, false)],
        ];
        let picks = wheel_frames(&ctx, &mut rgba, frames);
        assert!(picks.iter().any(|pick| pick.released));
        assert_eq!(rgba, [128, 255, 0, 85]);
    }

    /// The hue the wheel under `Id::unique("test")` keeps.
    fn kept_hue(ctx: &egui::Context) -> f32 {
        ctx.data(|data| data.get_temp::<WheelColor>(Id::unique("test").with("hue")))
            .expect("the wheel picked")
            .hsv()[0]
    }

    #[test]
    fn wheel_markers_stay_apart_at_each_extreme() {
        for side in [48., 64., 80., 100., 124., 160., 220., 320.] {
            let inner = side * 0.42;
            let (reach, marker) = wheel_marks(inner);
            // The outline of the ring marker extends 1.5 points inward.
            assert!(reach + marker + 1.5 < inner - 1.5);
        }
    }

    /// A press beyond one of the square's corners sets
    /// saturation and value and leaves the hue alone.
    #[test]
    fn a_press_at_the_squares_corner_leaves_the_hue() {
        let ctx = egui::Context::default();
        let mut rgba = [0, 128, 0, 255];
        // Just past the top right corner (full saturation and value),
        // 0.98 of the way from the middle to the ring.
        wheel_frames(&ctx, &mut rgba, click_at(pos2(158.0, 42.0)));
        let [h, s, v] = hsv_of([rgba[0], rgba[1], rgba[2]]);
        assert!((h - 120.0).abs() < 1.0, "the hue stayed green: {rgba:?}");
        assert!(s > 0.95 && v > 0.95, "{rgba:?}");
    }

    /// Just past the triangle's hue corner, still inside the ring, takes
    /// the corner's color and leaves the hue alone.
    #[test]
    fn a_press_beyond_the_triangles_hue_corner_leaves_the_hue() {
        let ctx = egui::Context::default();
        set_wheel_shape(&ctx, WheelShape::Triangle);
        let center = pos2(100.0, 100.0);
        let mut rgba = [0, 128, 0, 255];
        let triangle = Triangle::new(center, 100.0 * 0.84 * 0.94, 120.0);
        let past = center + (triangle.hue - center) * (0.99 / 0.94);
        wheel_frames(&ctx, &mut rgba, click_at(past));
        let [h, _, s] = hls_of([rgba[0], rgba[1], rgba[2]]);
        assert!((h - 120.0).abs() < 1.0 && s > 0.9, "{rgba:?}");
    }

    /// Picks inside the square never turn the hue, not by the fraction
    /// of a degree a color's bytes round it by.
    #[test]
    fn presses_inside_the_square_leave_the_kept_hue_bit_for_bit() {
        let ctx = egui::Context::default();
        let mut rgba = [255, 0, 0, 255];
        // A hue no byte holds exactly: 37.3 degrees on the ring.
        let angle = 37.3_f32.to_radians();
        let on_ring = pos2(100.0, 100.0) + vec2(angle.cos(), angle.sin()) * 92.0;
        wheel_frames(&ctx, &mut rgba, click_at(on_ring));
        let hue = kept_hue(&ctx);
        assert!((hue - 37.3).abs() < 0.5, "{hue}");
        for at in [
            pos2(70.0, 130.0),
            pos2(60.0, 150.0),
            pos2(120.0, 140.0),
            pos2(90.0, 90.0),
        ] {
            let _ = wheel_frames(&ctx, &mut rgba, click_at(at));
            assert_eq!(kept_hue(&ctx).to_bits(), hue.to_bits(), "at {at:?}");
        }
    }

    /// Crash tips, tip 17: the button at the wheel's bottom right switches
    /// every wheel between the HSV square and the HLS triangle, and a
    /// press on it picks no color.
    #[test]
    fn the_shape_button_switches_every_wheel_between_square_and_triangle() {
        let ctx = egui::Context::default();
        let mut rgba = [200, 40, 40, 255];
        assert_eq!(wheel_shape(&ctx), WheelShape::Square);
        let corner = pos2(196.0, 196.0);
        let picks = wheel_frames(&ctx, &mut rgba, click_at(corner));
        assert_eq!(wheel_shape(&ctx), WheelShape::Triangle);
        assert!(picks.iter().any(|pick| pick.reshaped));
        assert!(!picks.iter().any(|pick| pick.changed), "the press picked");
        assert_eq!(rgba, [200, 40, 40, 255]);
        let picks = wheel_frames(&ctx, &mut rgba, click_at(corner));
        assert_eq!(wheel_shape(&ctx), WheelShape::Square);
        assert!(picks.iter().any(|pick| pick.reshaped));
    }

    /// A press on the shape button that slips into a drag picks nothing:
    /// egui hands that drag to the wheel under the button, which would
    /// turn the hue to the corner's angle.
    #[test]
    fn a_drag_from_the_shape_button_picks_no_color() {
        let ctx = egui::Context::default();
        let mut rgba = [200, 40, 40, 255];
        let corner = pos2(196.0, 196.0);
        let mut frames = vec![
            Vec::new(),
            Vec::new(),
            vec![Event::PointerMoved(corner)],
            vec![press(corner, true)],
        ];
        let mut at = corner;
        for _ in 0..3 {
            at -= vec2(8.0, 4.0);
            frames.push(vec![Event::PointerMoved(at)]);
        }
        frames.push(vec![press(at, false)]);
        frames.push(Vec::new());
        let picks = wheel_frames(&ctx, &mut rgba, frames);
        assert_eq!(rgba, [200, 40, 40, 255], "the drag turned the hue");
        assert!(
            !picks
                .iter()
                .any(|pick| pick.changed || pick.dragging || pick.released),
            "{picks:?}"
        );
        assert_eq!(wheel_shape(&ctx), WheelShape::Square, "a drag is no click");
    }

    /// In the triangle, the middle of the side from white to black is a
    /// middle gray, the hue corner the pure hue, and a press outside the
    /// triangle (but inside the ring) takes the nearest color of its edge.
    #[test]
    fn the_triangle_picks_lightness_and_saturation() {
        let ctx = egui::Context::default();
        set_wheel_shape(&ctx, WheelShape::Triangle);
        let center = pos2(100.0, 100.0);
        let triangle = Triangle::new(center, 100.0 * 0.8 * 0.94, 0.0);

        let mut rgba = [255, 0, 0, 255];
        let gray = triangle.white.lerp(triangle.black, 0.5);
        wheel_frames(&ctx, &mut rgba, click_at(gray));
        let [_, l, s] = hls_of([rgba[0], rgba[1], rgba[2]]);
        assert!((l - 0.5).abs() < 0.02 && s < 0.02, "{rgba:?}");

        // Back to the hue corner, a little inside it.
        let corner = triangle.hue.lerp(center, 0.02);
        wheel_frames(&ctx, &mut rgba, click_at(corner));
        let [h, l, s] = hls_of([rgba[0], rgba[1], rgba[2]]);
        assert!(
            h.abs() < 1.0 && (l - 0.5).abs() < 0.04 && s > 0.95,
            "{rgba:?}"
        );

        // Beyond the white and black side, still inside the ring: the
        // edge's gray.
        let beyond = gray + (gray - center).normalized() * 6.0;
        wheel_frames(&ctx, &mut rgba, click_at(beyond));
        let [_, l, s] = hls_of([rgba[0], rgba[1], rgba[2]]);
        assert!((l - 0.5).abs() < 0.04 && s < 0.02, "{rgba:?}");
    }

    #[test]
    fn the_triangle_places_and_finds_every_color_alike() {
        let triangle = Triangle::new(pos2(50.0, 50.0), 40.0, 210.0);
        for s in [0.0, 0.25, 0.5, 1.0] {
            for v in [0.1, 0.5, 0.9, 1.0] {
                let [s2, v2] = triangle.pick(triangle.at(s, v));
                assert!((v2 - v).abs() < 1e-3, "v {v} came back {v2}");
                assert!((s2 - s).abs() < 1e-3, "s {s} at v {v} came back {s2}");
            }
        }
    }

    /// Every mesh among `shapes` in drawing order, nested shape lists
    /// opened up.
    fn meshes_in(shapes: &[egui::epaint::ClippedShape]) -> Vec<&Mesh> {
        let mut found = Vec::new();
        let mut pending: Vec<&Shape> = shapes.iter().rev().map(|clip| &clip.shape).collect();
        while let Some(shape) = pending.pop() {
            match shape {
                Shape::Mesh(mesh) => found.push(mesh.as_ref()),
                Shape::Vec(inner) => pending.extend(inner.iter().rev()),
                _ => {}
            }
        }
        found
    }

    /// Smooth at any size, in either shape. egui antialiases no mesh, so
    /// the ring (drawn first) must bring transparent feather vertices of its
    /// own, and so must the triangle (drawn next) for its sides. The inner
    /// mesh grows with the wheel, so a bigger wheel shows no coarser grid.
    #[test]
    fn the_wheel_is_feathered_and_scales_its_meshes() {
        for shape in [WheelShape::Square, WheelShape::Triangle] {
            let ctx = egui::Context::default();
            set_wheel_shape(&ctx, shape);
            let mut sizes = [0_usize; 2];
            for (slot, side) in [(0, 150.0_f32), (1, 320.0)] {
                let mut blue = [0, 0, 255, 255];
                let room = Rect::from_min_max(Pos2::ZERO, pos2(side + 24.0, side + 24.0));
                let input = egui::RawInput {
                    screen_rect: Some(room),
                    ..Default::default()
                };
                let frame = ctx.run_ui(input, |ui| {
                    ui.spacing_mut().item_spacing = Vec2::ZERO;
                    color_wheel(ui, Id::unique("test"), &mut blue, side);
                });
                let meshes = meshes_in(&frame.shapes);
                let clear = |at: usize| {
                    meshes.get(at).map_or(0, |mesh| {
                        mesh.vertices.iter().filter(|v| v.color.a() == 0).count()
                    })
                };
                assert_ne!(
                    clear(0),
                    0,
                    "{shape:?} at {side}: the ring is not feathered"
                );
                if shape == WheelShape::Triangle {
                    assert_ne!(clear(1), 0, "{side}: the triangle is not feathered");
                }
                sizes[slot] = meshes
                    .iter()
                    .map(|mesh| mesh.vertices.len())
                    .max()
                    .unwrap_or(0);
                frame.drop_without_applying_deltas();
            }
            assert!(
                sizes[0] < sizes[1],
                "{shape:?}: meshes ignore the size {sizes:?}"
            );
        }
    }
}
