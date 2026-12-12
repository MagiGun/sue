//! The color palettes: the wheel, the sliders, intermediate and
//! approximate colors. Every control is one of `sue_wm::ui`'s, so each
//! takes the keyboard, shows its focus ring and names itself.

use egui::{CornerRadius, Id, Rect, Sense, Ui, UiBuilder, pos2, vec2};
use sue_wm::Theme;
use sue_wm::ui::{self, Density, Radius, Space};

use crate::color::{self, Hsv};
use crate::colorsets::SliderMode;
use crate::dialogs::{cmyk_of, rgb_of_cmyk};
use crate::panels::child;
use crate::studio::SuePaint;

/// The label column of the color palettes' rows: room for a letter or
/// a short word.
const LABEL_WIDTH: f32 = 32.0;

/// The widest the Color Wheel draws its wheel.
const WHEEL_MOST: f32 = 220.0;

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
    pub(crate) fn color_panel(&mut self, ui: &mut Ui, rect: Rect, theme: &Theme) {
        use crate::dock::Palette;
        let tabs = [
            (tr!("color-wheel"), Palette::Color.symbol(), true, None),
            (
                tr!("color-slider"),
                Palette::ColorSlider.symbol(),
                true,
                Some(Palette::ColorSlider),
            ),
            (
                tr!("intermediate-color"),
                Palette::Intermediate.symbol(),
                true,
                Some(Palette::Intermediate),
            ),
            (
                tr!("approximate-color"),
                Palette::Approximate.symbol(),
                true,
                Some(Palette::Approximate),
            ),
        ];
        let (body, tab) = self.torn_header(ui, rect, &tabs, self.color_tab, theme);
        self.color_tab = tab;
        let body = body.shrink(theme.space(Space::P8));
        match self.color_tab {
            0 => self.color_wheel(ui, body, theme),
            2 => self.intermediate_colors(ui, body, theme),
            3 => self.approximate_colors(ui, body, theme),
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
            Id::unique(("sue-paint-color-grid", id)),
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
    pub(super) fn intermediate_colors(&mut self, ui: &mut Ui, body: Rect, theme: &Theme) {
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
                Id::unique(("sue-paint-intermediate-corner", index)),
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
    pub(super) fn approximate_colors(&mut self, ui: &mut Ui, body: Rect, theme: &Theme) {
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

    /// The Color Wheel palette: the wheel centered, as large as the
    /// palette allows up to [`WHEEL_MOST`], and the drawing color's
    /// channels as rows under it.
    fn color_wheel(&mut self, ui: &mut Ui, body: Rect, theme: &Theme) {
        let density = Density::of(ui);
        let rows = density.row() * 3.0 + density.gap() * 2.0;
        let gap = theme.space(Space::P8);
        let side = body
            .width()
            .min(body.height() - rows - gap)
            .min(WHEEL_MOST)
            // Short of room the rows stay whole and the wheel gives way.
            .max(density.row() * 2.0);
        let area = sue_wm::ui::snap_rect(Rect::from_min_size(
            pos2(body.center().x - side / 2.0, body.top()),
            vec2(side, side),
        ));
        // Sue's own color wheel, the one every color control shares.
        let [r, g, b] = self.drawing_color();
        let mut rgba = [r, g, b, u8::MAX];
        let mut wheel = ui.new_child(UiBuilder::new().max_rect(area));
        let pick = sue_wm::color_wheel(&mut wheel, Id::unique("sue-paint-wheel"), &mut rgba, side);
        if pick.changed {
            let [h, s, _] = sue_wm::hsv_of([rgba[0], rgba[1], rgba[2]]);
            if s > 0.0 {
                self.hue = h;
            }
            self.set_drawing_color([rgba[0], rgba[1], rgba[2]]);
        }
        let mut inner = child(
            ui,
            Rect::from_min_max(pos2(body.left(), area.bottom() + gap), body.max),
            "color-wheel-rows",
        );
        inner.spacing_mut().item_spacing.y = density.gap();
        let mode = if self.color_ui.slider_mode == SliderMode::Hsv {
            SliderMode::Hsv
        } else {
            SliderMode::Rgb
        };
        self.channel_rows(&mut inner, mode, "wheel", theme);
    }

    /// The Color Slider palette: a switch between hue, saturation and
    /// value; red, green and blue; and cyan, magenta, yellow and black,
    /// their sliders, and the hex code.
    pub(super) fn color_sliders(&mut self, ui: &mut Ui, theme: &Theme) {
        let modes: Vec<String> = SliderMode::ALL.iter().map(|mode| mode.label()).collect();
        let chosen = SliderMode::ALL
            .iter()
            .position(|mode| *mode == self.color_ui.slider_mode);
        let picked = ui::segmented("sue-paint-color-slider-mode", &modes, chosen)
            .full_width()
            .show(ui, theme)
            .picked;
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
        let response = ui::text_field("sue-paint-color-hex", &mut self.hex)
            .label(&tr!("hex"))
            .show_at(ui, row.field(), theme);
        let response = ui::tooltip(response, &ui::Tip::new(&tr!("hex")), theme);
        if response.lost_focus() {
            match color::parse_hex(&self.hex) {
                Some(rgb) => self.set_drawing_color(rgb),
                None => self.hex = color::hex(self.drawing_color()),
            }
        }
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
                let hsv = Hsv::from_rgb(color::unit(rgb));
                let mut values = [
                    if hsv.s > 0.0 { hsv.h } else { self.hue },
                    hsv.s * 100.0,
                    hsv.v * 100.0,
                ];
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
                    self.hue = values[0];
                    next = Some(color::bytes(
                        Hsv {
                            h: values[0],
                            s: values[1] / 100.0,
                            v: values[2] / 100.0,
                        }
                        .to_rgb(),
                    ));
                }
            }
            SliderMode::Cmyk => {
                let mut values = cmyk_of(rgb).map(|ink| ink * 100.0);
                let mut changed = false;
                let names = [
                    tr!("color-c"),
                    tr!("color-m"),
                    tr!("color-y"),
                    tr!("color-k"),
                ];
                let inks = values.map(|ink| ink / 100.0);
                for (index, name) in names.iter().enumerate() {
                    let colors = stops(|t| {
                        let mut at = inks;
                        at[index] = t;
                        rgb_of_cmyk(at)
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
                    next = Some(rgb_of_cmyk(values.map(|ink| ink / 100.0)));
                }
            }
        }
        if let Some(rgb) = next {
            let hue = self.hue;
            self.set_drawing_color(rgb);
            // A hue set on its slider stays while the color is gray.
            if mode == SliderMode::Hsv {
                self.hue = hue;
            }
        }
    }
}
