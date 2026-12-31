//! The color palettes: the wheel, the sliders, intermediate and
//! approximate colors. Every control is one of `sue_wm::ui`'s, so each
//! takes the keyboard, shows its focus ring and names itself.

use egui::{CornerRadius, Id, Rect, Sense, Ui, UiBuilder, pos2, vec2};
use sue_wm::ui::{self, Density, Radius, Space};
use sue_wm::{AppletContext, Theme, WheelColor};

use crate::color::{self, Hsv};
use crate::colorsets::SliderMode;
use crate::dialogs::{cmyk_of, rgb_of_cmyk};
use crate::dock::Palette;
use crate::panels::{child, tearable};
use crate::studio::SuePaint;

use super::panel_id as selector_id;

/// The label column of the color palettes' rows: room for a letter or
/// a short word.
const LABEL_WIDTH: f32 = 32.0;

/// The widest the Color Wheel draws its wheel.
const WHEEL_MOST: f32 = 512.0;

/// Keep the shape switch reachable when a short panel needs to scroll.
const WHEEL_LEAST: f32 = 96.0;

/// A tall palette stacks its channel rows below the wheel. When the
/// wheel would be less than four rows tall, try them beside it, leaving
/// room for the channel letter, number and a patch of the gradient.
fn wheel_slots(body: Rect, density: Density, gap: f32) -> (Rect, Rect) {
    let rows = density.row() * 4.0 + density.gap() * 3.0;
    let stacked = (body.height() - rows - gap)
        .min(body.width())
        .min(WHEEL_MOST);
    let channels = LABEL_WIDTH + density.number_box() + density.row() + gap;
    let beside = (body.width() - channels - gap)
        .min(body.height().max(rows))
        .min(WHEEL_MOST);
    if stacked < density.row() * 4.0 && beside >= WHEEL_LEAST && beside > stacked {
        let mid = body.top() + body.height().max(rows) / 2.0;
        let wheel =
            Rect::from_center_size(pos2(body.left() + beside / 2.0, mid), vec2(beside, beside));
        let controls = Rect::from_min_max(
            pos2(wheel.right() + gap, mid - rows / 2.0),
            pos2(body.right(), mid + rows / 2.0),
        );
        return (wheel, controls);
    }
    let side = stacked.max(WHEEL_LEAST).min(body.width()).max(0.0);
    let wheel = Rect::from_min_size(
        pos2(body.center().x - side / 2.0, body.top()),
        vec2(side, side),
    );
    let controls = Rect::from_min_size(
        pos2(body.left(), wheel.bottom() + gap),
        vec2(body.width(), rows),
    );
    (wheel, controls)
}

/// How many colors a color slider's track is painted with.
const STOPS: usize = 13;

/// The colors along a color slider's track: what `at(t)` gives from `t`
/// 0 to 1.
fn stops(at: impl Fn(f32) -> [u8; 3]) -> Vec<egui::Color32> {
    (0..STOPS)
        .map(|index| {
            let [r, g, b] = at(index as f32 / (STOPS - 1) as f32);
            egui::Color32::from_rgb(r, g, b)
        })
        .collect()
}

/// A slider row of the color palettes: `name`, the track (painted with
/// `colors`, the color each place on it gives; none for a plain one) and
/// its field. `true` when the value changed.
#[allow(clippy::too_many_arguments, reason = "one row, said in full")]
fn slider_row(
    ui: &mut Ui,
    salt: impl egui::AsIdSalt,
    name: &str,
    value: &mut f32,
    range: std::ops::RangeInclusive<f64>,
    unit: &str,
    colors: &[egui::Color32],
    theme: &Theme,
) -> bool {
    let mut wide = f64::from(*value);
    let slider = ui::slider(("sue-paint-color-slider", salt), &mut wide, range)
        .suffix(unit)
        .gradient(colors);
    let response = ui::property_grid()
        .label_width(LABEL_WIDTH)
        .slider(ui, theme, name, slider);
    let changed = ui::tooltip(response, &ui::Tip::new(name), theme).changed();
    if changed {
        *value = wide as f32;
    }
    changed
}

impl SuePaint {
    pub(crate) fn drawing_wheel(&self, sub: bool) -> WheelColor {
        let rgb = if sub { self.sub } else { self.main };
        let mut wheel = self.color_ui.wheels[usize::from(sub)]
            .unwrap_or_else(|| WheelColor::new(rgb, self.hue));
        wheel.sync(rgb);
        wheel
    }

    pub(crate) fn choose_wheel(&mut self, wheel: WheelColor) {
        if self.drawing_color() != wheel.rgb() {
            self.set_drawing_color(wheel.rgb());
        }
        self.color_ui.wheels[usize::from(self.sub_active)] = Some(wheel);
        self.hue = wheel.hsv()[0];
        self.transparent = false;
    }

    pub(crate) fn color_panel(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        cx: &mut AppletContext<'_>,
        theme: &Theme,
    ) {
        // The wheel is this palette's own; the rest can be torn off.
        let tabs = [
            (Palette::Color.title(), Palette::Color.symbol(), true, None),
            tearable(Palette::ColorSlider),
            tearable(Palette::Intermediate),
            tearable(Palette::Approximate),
            tearable(Palette::Ramp),
        ];
        let (body, tab) = self.torn_header(ui, rect, &tabs, self.color_tab, theme);
        self.color_tab = tab;
        let body = body.shrink(theme.space(Space::P8));
        match self.color_tab {
            0 => self.color_wheel(ui, body, theme),
            2 => self.intermediate_colors(ui, body, theme),
            3 => self.approximate_colors(ui, body, theme),
            4 => self.ramp_panel(ui, body, cx, theme),
            _ => {
                let mut inner = child(ui, body, "color-sliders");
                self.color_sliders(&mut inner, theme);
            }
        }
    }

    /// A grid of `colors(column, row)`, `columns` by `rows` in `area`; a
    /// click picks a color. The cell picked, if any.
    fn color_grid(
        ui: &mut Ui,
        area: Rect,
        (columns, rows): (u32, u32),
        id: &str,
        theme: &Theme,
        colors: impl Fn(u32, u32) -> [u8; 3],
    ) -> Option<[u8; 3]> {
        let cell = vec2(area.width() / columns as f32, area.height() / rows as f32);
        let gap = theme.hairline().width / 2.0;
        for row in 0..rows {
            for column in 0..columns {
                let [r, g, b] = colors(column, row);
                let rect = Rect::from_min_size(
                    area.min + vec2(column as f32 * cell.x, row as f32 * cell.y),
                    cell,
                );
                ui.painter().rect_filled(
                    rect.shrink(gap),
                    CornerRadius::ZERO,
                    egui::Color32::from_rgb(r, g, b),
                );
            }
        }
        let response = ui.interact(
            area,
            selector_id(ui, Id::unique(("sue-paint-color-grid", id))),
            Sense::click(),
        );
        ui::focus_ring(ui, &response, theme.radius(Radius::Xs), theme);
        let name = match id {
            "intermediate" => tr!("intermediate-color"),
            _ => tr!("approximate-color"),
        };
        let response = ui::tooltip(
            response,
            &ui::Tip::new(&name).help(&tr!("click-a-color-to-draw-with-it")),
            theme,
        );
        let at = response
            .interact_pointer_pos()
            .filter(|_| response.clicked())?;
        let column = (((at.x - area.left()) / cell.x) as u32).min(columns - 1);
        let row = (((at.y - area.top()) / cell.y) as u32).min(rows - 1);
        Some(colors(column, row))
    }

    /// Clip Studio Paint's Intermediate Color palette: the colors between
    /// four corners; a click on a corner sets it to the drawing color.
    pub(crate) fn intermediate_colors(&mut self, ui: &mut Ui, body: Rect, theme: &Theme) {
        let (corners, steps) = self.intermediate;
        let steps = steps.clamp(2, 24);
        let density = Density::of(ui);
        let corner = density.icon();
        let gap = theme.space(Space::P4);
        let footer = density.control_height() + theme.space(Space::P8);
        let side = (body.width() - corner * 2.0)
            .min(body.height() - corner * 2.0 - footer)
            .max(corner * 2.0);
        let area = Rect::from_min_size(
            pos2(body.center().x - side / 2.0, body.top() + corner),
            vec2(side, side),
        );
        let mix = |a: [u8; 3], b: [u8; 3], t: f32| {
            [0, 1, 2].map(|channel| {
                (f32::from(a[channel]) + (f32::from(b[channel]) - f32::from(a[channel])) * t)
                    .round() as u8
            })
        };
        let picked = Self::color_grid(
            ui,
            area,
            (steps, steps),
            "intermediate",
            theme,
            |column, row| {
                let (u, v) = (
                    column as f32 / (steps - 1) as f32,
                    row as f32 / (steps - 1) as f32,
                );
                mix(
                    mix(corners[0], corners[1], u),
                    mix(corners[2], corners[3], u),
                    v,
                )
            },
        );
        if let Some(rgb) = picked {
            self.set_drawing_color(rgb);
            self.transparent = false;
        }
        // The corners: click one to give it the drawing color.
        let drawing = self.drawing_color();
        let names = [
            tr!("corner-top-left"),
            tr!("corner-top-right"),
            tr!("corner-bottom-left"),
            tr!("corner-bottom-right"),
        ];
        for (index, at) in [
            area.left_top() - vec2(corner, corner),
            pos2(area.right(), area.top() - corner),
            pos2(area.left() - corner, area.bottom()),
            area.right_bottom(),
        ]
        .into_iter()
        .enumerate()
        {
            let rect = Rect::from_min_size(at, vec2(corner, corner)).shrink(gap / 2.0);
            let [r, g, b] = corners[index];
            sue_wm::swatch(ui, rect, [r, g, b, u8::MAX], theme);
            let response = ui.interact(
                rect,
                selector_id(ui, Id::unique(("sue-paint-intermediate-corner", index))),
                Sense::click(),
            );
            ui::focus_ring(ui, &response, theme.radius(Radius::Xs), theme);
            let response = ui::tooltip(
                response,
                &ui::Tip::new(&names[index]).help(&tr!("set-to-the-drawing-color")),
                theme,
            );
            if response.clicked() {
                self.intermediate.0[index] = drawing;
            }
        }
        let mut steps = self.intermediate.1 as f32;
        let mut inner = child(
            ui,
            Rect::from_min_max(
                pos2(body.left(), area.bottom() + corner + theme.space(Space::P4)),
                body.max,
            ),
            "intermediate-steps",
        );
        if slider_row(
            &mut inner,
            "intermediate-steps",
            &tr!("steps-2"),
            &mut steps,
            2.0..=24.0,
            "",
            &[],
            theme,
        ) {
            self.intermediate.1 = steps.round() as u32;
        }
    }

    /// Clip Studio Paint's Approximate Color palette: colors near the
    /// drawing color, changing one way across and another down.
    pub(crate) fn approximate_colors(&mut self, ui: &mut Ui, body: Rect, theme: &Theme) {
        let (across, down, reach) = self.approximate;
        let base = Hsv::from_rgb(color::unit(self.drawing_color()));
        let steps = 9_u32;
        let density = Density::of(ui);
        let footer = density.control_height() * 2.0 + theme.space(Space::P12);
        let side = body
            .width()
            .min(body.height() - footer)
            .max(density.control_height() * 2.0);
        let area = Rect::from_min_size(
            pos2(body.center().x - side / 2.0, body.top()),
            vec2(side, side),
        );
        let shift = |hsv: Hsv, axis: u8, t: f32| {
            let mut hsv = hsv;
            match axis {
                0 => hsv.h = (hsv.h + t * reach * 180.0).rem_euclid(360.0),
                1 => hsv.s = (hsv.s + t * reach).clamp(0.0, 1.0),
                _ => hsv.v = (hsv.v - t * reach).clamp(0.0, 1.0),
            }
            hsv
        };
        let picked = Self::color_grid(
            ui,
            area,
            (steps, steps),
            "approximate",
            theme,
            |column, row| {
                let (u, v) = (
                    column as f32 / (steps - 1) as f32 * 2.0 - 1.0,
                    row as f32 / (steps - 1) as f32 * 2.0 - 1.0,
                );
                color::bytes(shift(shift(base, across, u), down, v).to_rgb())
            },
        );
        if let Some(rgb) = picked {
            self.set_drawing_color(rgb);
            self.transparent = false;
        }
        let mut inner = child(
            ui,
            Rect::from_min_max(
                pos2(body.left(), area.bottom() + theme.space(Space::P8)),
                body.max,
            ),
            "approximate-axes",
        );
        let names = [tr!("hue"), tr!("saturation"), tr!("brightness")];
        inner.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = theme.space(Space::P4);
            let half = (ui.available_width() - theme.space(Space::P4)) / 2.0;
            for (salt, label, axis) in [
                ("across", tr!("across"), &mut self.approximate.0),
                ("down", tr!("down"), &mut self.approximate.1),
            ] {
                let mut chosen = usize::from((*axis).min(2));
                let response = ui::dropdown(("sue-paint-approximate", salt), &mut chosen, &names)
                    .label(&label)
                    .width(half)
                    .show(ui, theme);
                let response = ui::tooltip(response, &ui::Tip::new(&label), theme);
                if response.changed() {
                    *axis = u8::try_from(chosen).unwrap_or(0);
                }
            }
        });
        let mut spread = reach * 100.0;
        if slider_row(
            &mut inner,
            "approximate-range",
            &tr!("range"),
            &mut spread,
            5.0..=100.0,
            "%",
            &[],
            theme,
        ) {
            self.approximate.2 = spread / 100.0;
        }
    }

    /// The Color Wheel palette and the drawing color's three channels.
    pub(crate) fn color_wheel(&mut self, ui: &mut Ui, body: Rect, theme: &Theme) {
        if !body.is_positive() {
            return;
        }
        let density = Density::of(ui);
        let (area, controls) = wheel_slots(body, density, theme.space(Space::P8));
        // A panel resized by hand may not even fit the channels.
        if controls.bottom() > body.bottom() + 0.5 {
            let mut inner = child(ui, body, "color-wheel-scroll");
            ui::ScrollView::vertical("color-wheel-contents")
                .min_scrolled_height(0.0)
                .on(theme.panel)
                .show(&mut inner, theme, |ui| {
                    let size = vec2(body.width(), controls.bottom() - body.top());
                    let (content, _) = ui.allocate_exact_size(size, Sense::hover());
                    let shift = content.min - body.min;
                    self.wheel_contents(
                        ui,
                        area.translate(shift),
                        controls.translate(shift),
                        true,
                        theme,
                    );
                });
        } else {
            self.wheel_contents(ui, area, controls, false, theme);
        }
    }

    fn wheel_contents(
        &mut self,
        ui: &mut Ui,
        mut area: Rect,
        mut controls: Rect,
        scrolling: bool,
        theme: &Theme,
    ) {
        let density = Density::of(ui);
        let step = density.row() + density.gap();
        // Keep a direct path to the full picker at the top of a tiny panel.
        let top = if scrolling {
            let mut y = controls.top();
            if controls.top() >= area.bottom() {
                y = area.top();
                area = area.translate(egui::Vec2::Y * step);
            }
            controls.min.y += step;
            y
        } else {
            controls.max.y -= step;
            controls.bottom() + density.gap()
        };
        let entry = Rect::from_min_size(
            pos2(controls.left(), top),
            vec2(controls.width(), density.row()),
        );
        let area = sue_wm::ui::snap_rect(area);
        let mut color = self.drawing_wheel(self.sub_active);
        let mut wheel = ui.new_child(UiBuilder::new().max_rect(area));
        if color.show(
            &mut wheel,
            selector_id(ui, Id::unique("sue-paint-wheel")),
            area.width(),
        ) {
            self.choose_wheel(color);
        }
        let mut inner = child(ui, controls, "color-wheel-rows");
        inner.spacing_mut().item_spacing.y = Density::of(ui).gap();
        let mode = if self.color_ui.slider_mode == SliderMode::Hsv {
            SliderMode::Hsv
        } else {
            SliderMode::Rgb
        };
        self.channel_rows(&mut inner, mode, "wheel", theme);
        let [r, g, b] = self.drawing_color();
        let wide = entry.width() >= density.row() + density.gap() + 82.;
        let chip = if wide {
            Rect::from_min_size(entry.min, vec2(density.row(), density.row()))
        } else {
            entry
        };
        let response = ui.interact(
            chip,
            selector_id(ui, Id::unique("sue-paint-wheel-swatch")),
            Sense::click(),
        );
        let label = tr!("edit-drawing-color");
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &label));
        sue_wm::swatch(ui, chip, [r, g, b, 255], theme);
        ui::focus_ring(ui, &response, theme.radius(Radius::Xs), theme);
        if ui::tooltip(response, &ui::Tip::new(&label), theme).clicked() {
            self.open_drawing_color_settings();
        }
        if wide {
            let mut rect = entry;
            rect.min.x = chip.right() + density.gap();
            let mut editor = child(ui, entry, "color-wheel-code");
            self.drawing_code(
                &mut editor,
                rect,
                selector_id(ui, Id::unique("sue-paint-wheel-code")),
                &tr!("drawing-color-code"),
                theme,
            );
        }
    }

    fn drawing_code(&mut self, ui: &mut Ui, rect: Rect, id: Id, label: &str, theme: &Theme) {
        let [r, g, b] = self.drawing_color();
        if let Some([r, g, b, _]) =
            sue_wm::color_code(ui, id, rect, [r, g, b, 255], false, label, theme)
        {
            self.choose_wheel(WheelColor::new([r, g, b], self.hue));
        }
    }

    /// The Color Slider palette: a switch between hue, saturation and
    /// value; red, green and blue; and cyan, magenta, yellow and black,
    /// their sliders, and the hex code.
    pub(crate) fn color_sliders(&mut self, ui: &mut Ui, theme: &Theme) {
        let density = Density::of(ui);
        let tallest = 6. * density.row() + 7. * density.gap() + 2. * theme.space(Space::P4);
        if ui.available_height() >= tallest {
            return self.slider_contents(ui, theme);
        }
        ui::ScrollView::vertical("sue-paint-color-slider-contents")
            .min_scrolled_height(0.)
            .on(theme.panel)
            .show(ui, theme, |ui| self.slider_contents(ui, theme));
    }

    fn slider_contents(&mut self, ui: &mut Ui, theme: &Theme) {
        let modes: Vec<String> = SliderMode::ALL.iter().map(|mode| mode.label()).collect();
        let chosen = SliderMode::ALL
            .iter()
            .position(|mode| *mode == self.color_ui.slider_mode);
        let picked = if ui.available_width() < 140. {
            let mut index = chosen.unwrap_or_default();
            ui::dropdown("sue-paint-color-slider-mode", &mut index, &modes)
                .label(&tr!("color-number-mode"))
                .width(ui.available_width().max(0.))
                .show(ui, theme)
                .changed()
                .then_some(index)
        } else {
            ui::segmented("sue-paint-color-slider-mode", &modes, chosen)
                .full_width()
                .show(ui, theme)
                .picked
        };
        if let Some(mode) = picked.and_then(|index| SliderMode::ALL.get(index)) {
            self.color_ui.slider_mode = *mode;
        }
        ui.add_space(theme.space(Space::P4));
        ui.spacing_mut().item_spacing.y = Density::of(ui).gap();
        let mode = self.color_ui.slider_mode;
        self.channel_rows(ui, mode, "sliders", theme);
        ui.add_space(theme.space(Space::P4));
        let row = ui::property_grid()
            .label_width(LABEL_WIDTH)
            .row(ui, theme, &tr!("hex"));
        self.drawing_code(
            ui,
            row.field(),
            selector_id(ui, Id::unique("sue-paint-color-hex")),
            &tr!("hex"),
            theme,
        );
    }

    /// The drawing color's channels in `mode`, a slider row each, its
    /// track painted with the colors it gives. `salt` tells apart the
    /// palettes that show them.
    fn channel_rows(&mut self, ui: &mut Ui, mode: SliderMode, salt: &str, theme: &Theme) {
        let rgb = self.drawing_color();
        let mut next = None;
        match mode {
            SliderMode::Rgb => {
                let mut values = rgb.map(f32::from);
                let mut changed = false;
                let names = [tr!("color-r"), tr!("color-g"), tr!("color-b")];
                for (index, name) in names.iter().enumerate() {
                    let colors = stops(|t| {
                        let mut at = rgb;
                        at[index] = (t * 255.0).round() as u8;
                        at
                    });
                    changed |= slider_row(
                        ui,
                        ("rgb", salt, index),
                        name,
                        &mut values[index],
                        0.0..=255.0,
                        "",
                        &colors,
                        theme,
                    );
                }
                if changed {
                    next = Some(values.map(|value| value.round().clamp(0.0, 255.0) as u8));
                }
            }
            SliderMode::Hsv => {
                let mut wheel = self.drawing_wheel(self.sub_active);
                let [h, s, v] = wheel.hsv();
                let mut values = [h, s * 100., v * 100.];
                let mut changed = false;
                let names = [tr!("color-h"), tr!("color-s"), tr!("color-v")];
                let now = [values[0], values[1] / 100.0, values[2] / 100.0];
                for (index, name) in names.iter().enumerate() {
                    let (range, unit) = if index == 0 {
                        (0.0..=359.0, "\u{b0}")
                    } else {
                        (0.0..=100.0, "%")
                    };
                    // Hue shows every hue at full strength, so it reads
                    // even on a gray; saturation and value run between
                    // the color's own ends.
                    let colors = stops(|t| {
                        let [h, s, v] = match index {
                            0 => [t * 359.0, 1.0, 1.0],
                            1 => [now[0], t, now[2]],
                            _ => [now[0], now[1], t],
                        };
                        color::bytes(Hsv { h, s, v }.to_rgb())
                    });
                    changed |= slider_row(
                        ui,
                        ("hsv", salt, index),
                        name,
                        &mut values[index],
                        range,
                        unit,
                        &colors,
                        theme,
                    );
                }
                if changed {
                    wheel.set_hsv([values[0], values[1] / 100., values[2] / 100.]);
                    self.choose_wheel(wheel);
                }
            }
            SliderMode::Cmyk => {
                // With a printer profile these are the inks it prints with.
                let mut values = self
                    .inks
                    .percent(rgb)
                    .unwrap_or_else(|| cmyk_of(rgb).map(|ink| ink * 100.0));
                let mut changed = false;
                let names = [
                    tr!("color-c"),
                    tr!("color-m"),
                    tr!("color-y"),
                    tr!("color-k"),
                ];
                let inks = values;
                for (index, name) in names.iter().enumerate() {
                    let colors = stops(|t| {
                        let mut at = inks;
                        at[index] = t * 100.0;
                        self.inks
                            .shown(at)
                            .unwrap_or_else(|| rgb_of_cmyk(at.map(|ink| ink / 100.0)))
                    });
                    changed |= slider_row(
                        ui,
                        ("cmyk", salt, index),
                        name,
                        &mut values[index],
                        0.0..=100.0,
                        "%",
                        &colors,
                        theme,
                    );
                }
                if changed {
                    let other = if self.sub_active { self.main } else { self.sub };
                    next = self
                        .inks
                        .pick(values, &[other])
                        .or_else(|| Some(rgb_of_cmyk(values.map(|ink| ink / 100.0))));
                }
            }
        }
        if let Some(rgb) = next {
            self.choose_wheel(WheelColor::new(rgb, self.hue));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_black_drawing_color_keeps_its_own_hue_and_leaves_transparency() {
        let mut paint = SuePaint {
            transparent: true,
            ..Default::default()
        };
        let mut main = paint.drawing_wheel(false);
        main.set_hsv([240., 0., 0.]);
        paint.choose_wheel(main);
        assert!(!paint.transparent);
        paint.sub_active = true;
        paint.choose_wheel(WheelColor::new([255, 0, 0], 0.));
        paint.sub_active = false;
        let mut restored = paint.drawing_wheel(false);
        let [h, s, _] = restored.hsv();
        restored.set_hsv([h, s, 1.]);
        paint.choose_wheel(restored);
        assert_eq!(paint.drawing_color(), [0, 0, 255]);
        assert_eq!(paint.sub, [255, 0, 0]);
        paint.set_drawing_color([0, 255, 0]);
        assert_eq!(paint.drawing_wheel(false).hsv(), [120., 1., 1.]);
    }

    #[test]
    fn small_panels_keep_a_scrollable_picker_and_a_large_float_uses_the_extra_space() {
        for density in [Density::Compact, Density::Regular, Density::Touch] {
            for width in [62., 96., 144., 260.] {
                let body = Rect::from_min_size(pos2(40., 120.), vec2(width, 52.));
                let (wheel, rows) = wheel_slots(body, density, 8.);
                assert!(wheel.width() >= width.min(WHEEL_LEAST));
                assert!(rows.height() >= density.row() * 4. + density.gap() * 3.);
                assert!(!wheel.intersects(rows));
                assert!(wheel.left() >= body.left() && rows.right() <= body.right());
                assert!(rows.bottom() > body.bottom());
            }
            let body = Rect::from_min_size(pos2(0., 0.), vec2(420., 660.));
            let (wheel, rows) = wheel_slots(body, density, 8.);
            assert_eq!(wheel.width(), 420.);
            assert!(body.contains_rect(rows));
        }
    }

    #[test]
    fn the_wheel_uses_the_space_beside_its_channels_in_a_short_palette() {
        for (width, height) in [(269.0, 123.0), (248.0, 116.0), (306.0, 134.0)] {
            let body = Rect::from_min_size(pos2(40.0, 500.0), vec2(width, height));
            let (wheel, rows) = wheel_slots(body, Density::Compact, 8.0);
            assert!(body.contains_rect(wheel) && body.contains_rect(rows));
            assert!(wheel.right() + 8.0 <= rows.left());
            assert_eq!(wheel.width(), wheel.height());
            assert!(wheel.width() >= 110.0);
            assert!(rows.width() >= 128.0);
            assert!(rows.height() >= 80.0);
        }
        let tall = Rect::from_min_size(pos2(0.0, 0.0), vec2(306.0, 240.0));
        let (wheel, rows) = wheel_slots(tall, Density::Compact, 8.0);
        assert_eq!(wheel.center().x, tall.center().x);
        assert!(rows.top() >= wheel.bottom() + 8.0);
        assert_eq!(rows.width(), tall.width());
    }
}
