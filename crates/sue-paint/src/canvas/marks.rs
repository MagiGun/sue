//! The marks Sue Paint draws over the picture to be dragged: the handles
//! of a transform box and of the camera and light table frames, the
//! rotation centre, puppet warp's pins, and the guide lines between them.
//!
//! They are Sue's own drawing, read from the theme so they follow it (the
//! default look is monochrome): every mark is two tones, the theme's text
//! color on its panel color, so it reads on a light picture and on a dark
//! one alike, and a mark being dragged or picked is lit in the theme's
//! focus color. Their sizes come from the spacing scale.

use egui::{Color32, Painter, Pos2, Rect, Shape, Stroke, Vec2};
use sue_wm::Theme;
use sue_wm::ui::Space;

/// How far from a mark, in points, a press still grabs it at `density`:
/// half the least target side (12 with a mouse or pen, 22 on a touch
/// screen), so a pen or a finger that lands beside the mark still takes
/// it.
#[must_use]
pub(crate) fn grab_reach(density: sue_wm::ui::Density) -> f32 {
    density.min_hit() / 2.0
}

/// The color of Correct Line's control points and of the way it traces,
/// and the white inside of a point that is no corner. They lie on the
/// picture, as [`path_tones`] do.
pub(crate) fn trace_tones() -> [Color32; 2] {
    [Color32::from_rgb(120, 160, 255), Color32::WHITE]
}

/// How long, in points, the stalk of a frame's turning handle is.
pub(crate) const STALK: f32 = 28.0;

/// The width of a guide line's light middle.
fn thin(theme: &Theme) -> f32 {
    theme.border_width.max(1.0)
}

/// A hairline over the picture: the theme's border width.
pub(crate) fn hair(theme: &Theme) -> f32 {
    thin(theme)
}

/// A firmer line over the picture (a ruler, a path being drawn).
pub(crate) fn firm(theme: &Theme) -> f32 {
    thin(theme) * 1.5
}

/// A bold line over the picture.
pub(crate) fn bold(theme: &Theme) -> f32 {
    thin(theme) * 2.0
}

/// The radius of the smallest dot (the middle of the brush cursor).
pub(crate) fn speck(theme: &Theme) -> f32 {
    thin(theme)
}

/// The radius of a dot a little larger (a vanishing point's middle).
pub(crate) fn speck_mid(theme: &Theme) -> f32 {
    thin(theme) * 1.5
}

/// The radius of the dot cursor.
pub(crate) fn speck_big(theme: &Theme) -> f32 {
    thin(theme) * 2.5
}

/// The radius of a small knob (a corner being clicked out, a ruler end).
pub(crate) fn knob_small(theme: &Theme) -> f32 {
    theme.space(Space::P4) - theme.space(Space::P2) / 4.0
}

/// The radius of a knob (a gradient's ends, an effect line's ends).
pub(crate) fn knob(theme: &Theme) -> f32 {
    theme.space(Space::P4)
}

/// The radius of a small ring (a vanishing point, a ruler's centre).
pub(crate) fn ring_small(theme: &Theme) -> f32 {
    theme.space(Space::P4) + theme.space(Space::P2) / 2.0
}

/// The side of a vector line's control point.
pub(crate) fn control_point(theme: &Theme) -> f32 {
    theme.space(Space::P8) + theme.space(Space::P2) / 2.0
}

/// The side of a square mark (the eye level's handle).
pub(crate) fn square(theme: &Theme) -> f32 {
    theme.space(Space::P8)
}

/// The arm of a crosshair.
pub(crate) fn arm(theme: &Theme) -> f32 {
    theme.space(Space::P8)
}

/// The ring round a picked pin, `radius` out from it.
pub(crate) fn ring(painter: &Painter, at: Pos2, radius: f32, theme: &Theme) {
    painter.circle_stroke(at, radius, Stroke::new(thick(theme), theme.panel));
    painter.circle_stroke(at, radius, Stroke::new(thin(theme), theme.text));
}

/// The width of the dark edge under a guide line.
fn thick(theme: &Theme) -> f32 {
    thin(theme) + sue_wm::Theme::STRONG_STROKE
}

/// A guide line through `points` (screen), closed when `closed`: the
/// panel color under the text color.
pub(crate) fn guide(painter: &Painter, points: Vec<Pos2>, closed: bool, theme: &Theme) {
    let under = Stroke::new(thick(theme), theme.panel);
    let over = Stroke::new(thin(theme), theme.text);
    if closed {
        painter.add(Shape::closed_line(points.clone(), under));
        painter.add(Shape::closed_line(points, over));
    } else {
        painter.add(Shape::line(points.clone(), under));
        painter.add(Shape::line(points, over));
    }
}

/// The two tones of a selection path: its light rim (white, nearly
/// opaque) and its dark core (near black). They lie on the picture, so
/// they are fixed, not the theme's.
pub(crate) fn path_tones() -> [egui::Color32; 2] {
    [
        egui::Color32::from_rgba_premultiplied(242, 242, 242, 242),
        egui::Color32::from_rgb(16, 16, 16),
    ]
}

/// The two strokes of an outline over the picture (the brush's outline,
/// its size readout, the eyedropper's loupe): a wide dark one under a
/// thin light one, so it reads on any color of picture. Black and white,
/// not the theme's, for the same reason as [`path_tones`].
pub(crate) fn outline_strokes(theme: &Theme) -> [Stroke; 2] {
    let [dark, light, _] = outline_tones();
    [
        Stroke::new(bold(theme), dark),
        Stroke::new(hair(theme), light),
    ]
}

/// The tones of an outline over the picture: its dark edge, its light
/// line and the light speck at its middle.
pub(crate) fn outline_tones() -> [egui::Color32; 3] {
    [
        egui::Color32::from_black_alpha(140),
        egui::Color32::from_white_alpha(220),
        egui::Color32::WHITE,
    ]
}

/// The light and dark squares that stand for the transparent color in a
/// swatch drawn over the picture (the loupe's halves).
pub(crate) fn checker_tones() -> [egui::Color32; 2] {
    [egui::Color32::from_gray(204), egui::Color32::from_gray(140)]
}

/// The path of a selection being drawn (lasso, lasso fill, Shrink
/// selection, a polyline selection) through `points` (screen), closed
/// when `closed`: a dark core on a light rim on both sides. It is not the
/// theme's colors but black and white, since what it lies on is the
/// picture, which can be any color: on white paper the core reads, on
/// black ink the rim, on any middle color both.
pub(crate) fn selection_path(painter: &Painter, points: Vec<Pos2>, closed: bool, theme: &Theme) {
    let core = firm(theme);
    let rim = core + 2.0 * thin(theme);
    let [light, dark] = path_tones();
    let strokes = [Stroke::new(rim, light), Stroke::new(core, dark)];
    for stroke in strokes {
        painter.add(if closed {
            Shape::closed_line(points.clone(), stroke)
        } else {
            Shape::line(points.clone(), stroke)
        });
    }
}

/// A faint guide line, for what only shows the way (a path, a frame
/// before or after this one).
pub(crate) fn faint(painter: &Painter, points: Vec<Pos2>, closed: bool, theme: &Theme) {
    let stroke = Stroke::new(thin(theme), theme.muted);
    if closed {
        painter.add(Shape::closed_line(points, stroke));
    } else {
        painter.add(Shape::line(points, stroke));
    }
}

/// The lines of a mesh laid over the picture (puppet warp's): thin ones in
/// the theme's border color, quieter than a guide, so the drawing under
/// them still reads. `faces` are its triangles before they were bent and on
/// the screen. A side two of them share is drawn once, and each side alone:
/// the corners of a line round a narrow triangle would stick out as spikes.
pub(crate) fn mesh(
    painter: &Painter,
    faces: impl Iterator<Item = ([[f32; 2]; 3], [Pos2; 3])>,
    theme: &Theme,
    opacity: f32,
) {
    let stroke = Stroke::new(thin(theme), theme.border.gamma_multiply(opacity));
    let mut drawn = std::collections::HashSet::new();
    let mut lines = Vec::new();
    for (from, at) in faces {
        for (a, b) in [(0, 1), (1, 2), (2, 0)] {
            let mut side = [from[a], from[b]].map(|end| end.map(f32::to_bits));
            side.sort_unstable();
            if drawn.insert(side) {
                lines.push(Shape::line_segment([at[a], at[b]], stroke));
            }
        }
    }
    painter.extend(lines);
}

/// A dashed guide line from `a` to `b`.
pub(crate) fn dashed(painter: &Painter, a: Pos2, b: Pos2, theme: &Theme) {
    let dash = theme.space(Space::P4);
    painter.extend(Shape::dashed_line(
        &[a, b],
        Stroke::new(thick(theme), theme.panel),
        dash,
        dash,
    ));
    painter.extend(Shape::dashed_line(
        &[a, b],
        Stroke::new(thin(theme), theme.text),
        dash,
        dash,
    ));
}

/// A square handle at `at`, lit while `held` (dragged, or under the
/// pointer): larger, in the focus color and with a heavier edge, so it
/// shows in a monochrome theme too, where the focus color is close to
/// the text color.
pub(crate) fn handle(painter: &Painter, at: Pos2, held: bool, theme: &Theme) {
    let side = if held {
        theme.space(Space::P12)
    } else {
        theme.space(Space::P8)
    };
    let square = Rect::from_center_size(at, Vec2::splat(side));
    let fill = if held { theme.focus() } else { theme.text };
    painter.rect_filled(square, theme.radius(sue_wm::ui::Radius::Xs), fill);
    painter.rect_stroke(
        square,
        theme.radius(sue_wm::ui::Radius::Xs),
        Stroke::new(edge(held, theme), theme.panel),
        egui::StrokeKind::Outside,
    );
}

/// The width of a handle's dark edge: heavier while it is lit.
fn edge(held: bool, theme: &Theme) -> f32 {
    if held { thick(theme) } else { thin(theme) }
}

/// A round handle at `at` (a pin, a lattice point), lit while `held`:
/// larger, in the focus color and with a heavier edge, as [`handle`].
pub(crate) fn dot(painter: &Painter, at: Pos2, held: bool, theme: &Theme) {
    let radius = theme.space(Space::P4) + theme.space(Space::P2) * if held { 2.0 } else { 1.0 };
    let fill = if held { theme.focus() } else { theme.text };
    painter.circle_filled(at, radius, fill);
    painter.circle_stroke(at, radius, Stroke::new(edge(held, theme), theme.panel));
}

/// The rotation centre at `at`: a ring with a cross, lit while `held`.
pub(crate) fn pivot(painter: &Painter, at: Pos2, held: bool, theme: &Theme) {
    let radius = theme.space(Space::P8);
    let ink = if held { theme.focus() } else { theme.text };
    let arm = Vec2::new(radius + theme.space(Space::P4), 0.0);
    for stroke in [
        Stroke::new(thick(theme), theme.panel),
        Stroke::new(thin(theme), ink),
    ] {
        painter.circle_stroke(at, radius, stroke);
        painter.line_segment([at - arm, at + arm], stroke);
        painter.line_segment([at - arm.yx(), at + arm.yx()], stroke);
    }
}

/// A pin at `at` turned `angle` radians, with a tick that shows which
/// way it faces; lit while `held`.
pub(crate) fn pin(painter: &Painter, at: Pos2, angle: f32, held: bool, theme: &Theme) {
    dot(painter, at, held, theme);
    let reach = theme.space(Space::P12);
    let (sin, cos) = angle.sin_cos();
    let tip = at + Vec2::new(cos, sin) * reach;
    let stroke = Stroke::new(thin(theme), if held { theme.focus() } else { theme.text });
    painter.line_segment([at, tip], Stroke::new(thick(theme), theme.panel));
    painter.line_segment([at, tip], stroke);
}

/// A handle on a stalk from `from` to `at`: the one that turns a frame.
pub(crate) fn stalk(painter: &Painter, from: Pos2, at: Pos2, held: bool, theme: &Theme) {
    guide(painter, vec![from, at], false, theme);
    dot(painter, at, held, theme);
}

/// The text `label` in a small chip at `at` (its top left), for the
/// name of a frame.
pub(crate) fn tag(painter: &Painter, at: Pos2, label: &str, theme: &Theme) {
    let font = theme.text_font(sue_wm::ui::TextRole::Caption);
    let galley = painter.layout_no_wrap(label.to_owned(), font, theme.text);
    let pad = theme.space(Space::P2);
    let rect = Rect::from_min_size(at, galley.size() + Vec2::splat(pad + pad));
    painter.rect_filled(rect, theme.radius(sue_wm::ui::Radius::Xs), theme.panel);
    painter.galley(rect.min + Vec2::splat(pad), galley, theme.text);
}

#[cfg(test)]
mod selection_path_tests {
    use super::*;

    /// The contrast ratio of two sRGB colors, as WCAG reckons it.
    fn contrast(a: [u8; 3], b: [u8; 3]) -> f32 {
        let luminance = |color: [u8; 3]| {
            let linear = color.map(|channel| {
                let value = f32::from(channel) / 255.0;
                if value <= 0.040_45 {
                    value / 12.92
                } else {
                    ((value + 0.055) / 1.055).powf(2.4)
                }
            });
            0.2126 * linear[0] + 0.7152 * linear[1] + 0.0722 * linear[2]
        };
        let (x, y) = (luminance(a), luminance(b));
        (x.max(y) + 0.05) / (x.min(y) + 0.05)
    }

    #[test]
    fn a_selection_path_reads_on_any_color_of_picture() {
        let [light, dark] = path_tones().map(|tone| [tone.r(), tone.g(), tone.b()]);
        // Every gray, and the pure and mixed colors of a palette: one of
        // the two tones stands out from each by at least 3 to 1 (what
        // WCAG asks of a mark that is not text).
        let mut pictures: Vec<[u8; 3]> = (0..=255_u8).map(|value| [value; 3]).collect();
        for r in [0_u8, 128, 255] {
            for g in [0_u8, 128, 255] {
                for b in [0_u8, 128, 255] {
                    pictures.push([r, g, b]);
                }
            }
        }
        for picture in pictures {
            let best = contrast(dark, picture).max(contrast(light, picture));
            assert!(best >= 3.0, "{picture:?}: {best}");
        }
        // White paper and black ink, the two that the old line lost.
        assert!(contrast(dark, [255; 3]) > 15.0);
        assert!(contrast(light, [0; 3]) > 15.0);
    }

    #[test]
    fn the_light_rim_shows_on_both_sides_of_the_dark_core() {
        let theme = Theme::from_rice(&sue_rice::RiceSchema::new());
        let core = firm(&theme);
        let rim = core + 2.0 * thin(&theme);
        assert!(rim - core >= 2.0, "a point of rim each side");
        assert!(core >= 1.5, "the core is firmer than a hairline");
    }
}
