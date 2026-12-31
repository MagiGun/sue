//! The Shading Ramp palette: the run of colors a painter shades one color
//! with ([`crate::ramp`]), as a lit ball and a strip of swatches to draw
//! with. It keeps its base color until a new one is taken, so picking a
//! shadow never moves the ramp it came from.

use egui::{Color32, ColorImage, Id, Rect, Sense, StrokeKind, TextureHandle, TextureOptions, Ui};
use egui::{pos2, vec2};
use sue_wm::icons::Icon;
use sue_wm::ui::{self, Density, Radius, Space};
use sue_wm::{AppletContext, Theme};

use super::panel_id;
use crate::ramp::{self, Look, MAX_STEPS, MAX_TURN, ShadingRamp, Start};
use crate::studio::SuePaint;

/// The label column of its rows: room for a short word or two.
const LABEL_WIDTH: f32 = 64.0;

/// The ball's width, and the least a palette has to be wide to put the
/// swatches beside it rather than below.
const BALL: f32 = 88.0;
const BESIDE: f32 = 208.0;

/// How many colors a bar's track is painted with.
const STOPS: u8 = 13;

/// What the palette keeps between frames.
#[derive(Clone, Default)]
pub(crate) struct RampUi {
    /// The color it starts from, the drawing color when it first shows.
    base: Option<[u8; 3]>,
    look: Look,
    steps: u8,
    ball: Option<(ShadingRamp, usize, TextureHandle)>,
    /// The phone's Shades page shows it rather than Approximate Color.
    pub(crate) on_phone: bool,
}

impl std::fmt::Debug for RampUi {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RampUi")
            .field("base", &self.base)
            .field("look", &self.look)
            .field("steps", &self.steps)
            .finish_non_exhaustive()
    }
}

/// One value of a [`Look`], as its value bar shows it.
pub(crate) struct LookBar {
    pub(crate) key: &'static str,
    pub(crate) name: String,
    pub(crate) help: String,
    pub(crate) value: f64,
    pub(crate) normal: f64,
    pub(crate) range: std::ops::RangeInclusive<f64>,
    pub(crate) unit: &'static str,
    set: fn(&mut Look, f32),
    /// Where on the ramp the value shows best.
    at: f32,
}

impl LookBar {
    /// The three of `look`, in the order they are shown.
    pub(crate) fn all(look: Look) -> [Self; 3] {
        let normal = Look::default();
        let percent = |value: f32| f64::from(value * 100.0).round();
        [
            Self {
                key: "light",
                name: tr!("ramp-light"),
                help: tr!("ramp-light-help"),
                value: percent(look.light),
                normal: percent(normal.light),
                range: -100.0..=100.0,
                unit: "",
                set: |look, value| look.light = value / 100.0,
                at: 0.2,
            },
            Self {
                key: "turn",
                name: tr!("ramp-turn"),
                help: tr!("ramp-turn-help"),
                value: f64::from(look.turn),
                normal: f64::from(normal.turn),
                range: 0.0..=f64::from(MAX_TURN),
                unit: "\u{b0}",
                set: |look, value| look.turn = value,
                at: 0.0,
            },
            Self {
                key: "depth",
                name: tr!("ramp-depth"),
                help: tr!("ramp-depth-help"),
                value: percent(look.depth),
                normal: percent(normal.depth),
                range: 0.0..=100.0,
                unit: "%",
                set: |look, value| look.depth = value / 100.0,
                at: 0.0,
            },
        ]
    }

    /// The bar itself, holding `value`.
    pub(crate) fn slider<'a>(&'a self, value: &'a mut f64) -> ui::Slider<'a> {
        ui::slider(("shading-ramp", self.key), value, self.range.clone())
            .name(&self.name)
            .default_value(self.normal)
            .suffix(self.unit)
            .decimals(0)
    }

    /// Gives `look` the value of the bar.
    pub(crate) fn put(&self, look: &mut Look, value: f64) {
        (self.set)(look, value.round() as f32);
    }

    /// The colors along the track: the shadow of `base` each place gives.
    fn colors(&self, base: [u8; 3], look: Look) -> Vec<Color32> {
        let (from, to) = (*self.range.start(), *self.range.end());
        (0..STOPS)
            .map(|stop| {
                let part = f64::from(stop) / f64::from(STOPS - 1);
                let mut look = look;
                self.put(&mut look, from + (to - from) * part);
                let [r, g, b] = ShadingRamp::new(base, look).at(self.at);
                Color32::from_rgb(r, g, b)
            })
            .collect()
    }
}

/// The looks to start from, in `width`. One that was changed is Custom.
/// `true` when another was picked.
pub(crate) fn start_menu(ui: &mut Ui, look: &mut Look, width: f32, theme: &Theme) -> bool {
    let mut names: Vec<String> = Start::ALL.iter().map(|start| start.label()).collect();
    let mut chosen = Start::of(*look)
        .and_then(|start| Start::ALL.iter().position(|other| *other == start))
        .unwrap_or(names.len());
    if chosen == names.len() {
        names.push(tr!("ramp-custom"));
    }
    let label = tr!("ramp-start");
    let response = ui::dropdown("shading-ramp-start", &mut chosen, &names)
        .label(&label)
        .width(width)
        .show(ui, theme);
    let changed = response.changed();
    ui::tooltip(response, &ui::Tip::new(&label), theme);
    if let Some(start) = Start::ALL.get(chosen).filter(|_| changed) {
        *look = start.look();
        return true;
    }
    false
}

/// A ball lit from the upper left in the colors of `ramp`, `side` pixels
/// wide, on nothing.
fn ball_image(ramp: &ShadingRamp, side: usize) -> ColorImage {
    const LEVELS: usize = 512;
    // Two samples each way, so the edge and the steps are smooth.
    const PARTS: usize = 2;
    let colors: Vec<[u8; 3]> = (0..LEVELS)
        .map(|level| ramp.shown(level as f32 / (LEVELS - 1) as f32))
        .collect();
    let place = |at: usize| (at as f32 + 0.5) / (side * PARTS) as f32 * 2.0 - 1.0;
    let mut pixels = Vec::with_capacity(side * side);
    for y in 0..side {
        for x in 0..side {
            let (mut sum, mut hits) = ([0_u32; 3], 0);
            for part in 0..PARTS * PARTS {
                let across = place(x * PARTS + part % PARTS);
                let down = place(y * PARTS + part / PARTS);
                if let Some(at) = ramp::ball(across, down) {
                    let rgb = colors[(at * (LEVELS - 1) as f32).round() as usize];
                    for (sum, value) in sum.iter_mut().zip(rgb) {
                        *sum += u32::from(value);
                    }
                    hits += 1;
                }
            }
            let [r, g, b] = sum.map(|value| (value / hits.max(1)) as u8);
            let alpha = hits * 255 / (PARTS * PARTS) as u32;
            pixels.push(Color32::from_rgba_unmultiplied(r, g, b, alpha as u8));
        }
    }
    ColorImage::new([side, side], pixels)
}

impl SuePaint {
    pub(crate) fn ramp_panel(
        &mut self,
        ui: &mut Ui,
        body: Rect,
        cx: &mut AppletContext<'_>,
        theme: &Theme,
    ) {
        // The scroll bar goes in the margin, beside the colors. One for
        // fingers lies further in.
        let margin = theme.space(Space::P8);
        let mut whole = body;
        whole.max.x += margin;
        let width = if sue_wm::widgets::is_touch(ui.ctx()) {
            body.width() - margin
        } else {
            body.width()
        };
        let mut inner = super::child(ui, whole, "shading-ramp");
        ui::ScrollView::vertical("sue-paint-shading-ramp")
            .min_scrolled_height(0.0)
            .auto_shrink(false, true)
            .on(theme.panel)
            .show(&mut inner, theme, |ui| {
                ui.set_max_width(width);
                self.ramp_contents(ui, cx, theme);
            });
    }

    fn ramp_contents(&mut self, ui: &mut Ui, cx: &mut AppletContext<'_>, theme: &Theme) {
        let drawing = self.drawing_color();
        let mut state = std::mem::take(&mut self.color_ui.ramp);
        let base = *state.base.get_or_insert(drawing);
        let density = Density::of(ui);
        let gap = theme.space(Space::P4);
        ui.spacing_mut().item_spacing = vec2(gap, density.gap());

        // The base color, taking a new one and the looks to start from.
        ui.horizontal(|ui| {
            let side = density.icon_button();
            let (rect, response) = ui.allocate_exact_size(vec2(side, side), Sense::hover());
            let [r, g, b] = base;
            sue_wm::swatch(ui, rect, [r, g, b, u8::MAX], theme);
            let code = crate::color::hex(base);
            ui::tooltip(
                response,
                &ui::Tip::new(&tr!("ramp-base-color")).help(&code),
                theme,
            );
            if ui::icon_button("ramp-take", Icon::Replace, &tr!("ramp-take"))
                .enabled(base != drawing)
                .show(ui, theme)
                .clicked()
            {
                state.base = Some(drawing);
            }
            let width = ui.available_width();
            start_menu(ui, &mut state.look, width, theme);
        });
        let ramp = ShadingRamp {
            base: state.base.unwrap_or(base),
            look: state.look,
            steps: state.steps,
        };

        // The ball and the swatches.
        let wide = ui.available_width();
        let beside = wide >= BESIDE;
        let height = if beside {
            BALL
        } else {
            BALL + gap + density.row()
        };
        let (area, _) = ui.allocate_exact_size(vec2(wide, height), Sense::hover());
        let ball = Rect::from_min_size(
            pos2(
                if beside {
                    area.left()
                } else {
                    area.center().x - BALL / 2.0
                },
                area.top(),
            ),
            vec2(BALL, BALL),
        );
        let strip = if beside {
            Rect::from_min_max(pos2(ball.right() + gap * 2.0, area.top()), area.max)
        } else {
            Rect::from_min_max(pos2(area.left(), ball.bottom() + gap), area.max)
        };
        let from_ball = ramp_ball(ui, ball, &ramp, &mut state.ball, theme);
        let picked = ramp_swatches(ui, strip, &ramp, drawing, theme).or(from_ball);
        if let Some(rgb) = picked {
            self.set_drawing_color(rgb);
            self.transparent = false;
        }

        // Bending it.
        let grid = ui::property_grid().label_width(LABEL_WIDTH);
        for bar in LookBar::all(state.look) {
            let colors = bar.colors(ramp.base, state.look);
            let mut value = bar.value;
            let slider = bar.slider(&mut value).gradient(&colors);
            let response = grid.slider(ui, theme, &bar.name, slider);
            let changed = response.changed();
            ui::tooltip(response, &ui::Tip::new(&bar.name).help(&bar.help), theme);
            if changed {
                bar.put(&mut state.look, value);
            }
        }
        let (name, help) = (tr!("steps-2"), tr!("ramp-steps-help"));
        let mut steps = f64::from(state.steps);
        let slider = ui::slider("shading-ramp-steps", &mut steps, 0.0..=f64::from(MAX_STEPS))
            .default_value(0.0)
            .decimals(0);
        let response = grid.slider(ui, theme, &name, slider);
        let changed = response.changed();
        ui::tooltip(response, &ui::Tip::new(&name).help(&help), theme);
        if changed {
            // One step would be the base color alone.
            state.steps = match steps.round() as u8 {
                1 if state.steps == 0 => 2,
                1 => 0,
                steps => steps,
            };
        }

        ui.add_space(gap);
        let (add, color) = (tr!("ramp-add-to-set"), tr!("ramp-color-grays"));
        let half = (wide - gap) / 2.0;
        let fits = [&add, &color]
            .into_iter()
            .all(|name| ui::button(name, name).size(ui.painter(), theme, density).x <= half);
        let (mut to_set, mut to_grays) = (false, false);
        let mut buttons = |ui: &mut Ui| {
            let width = if fits { half } else { wide };
            to_set = ui::button("ramp-add-to-set", &add)
                .min_width(width)
                .show(ui, theme)
                .clicked();
            let grays = ui::button("ramp-color-grays", &color)
                .min_width(width)
                .enabled(self.layer().is_some())
                .show(ui, theme);
            to_grays = grays.clicked();
            let tip = ui::Tip::new(&color);
            ui::tooltip(grays, &tip.help(&tr!("ramp-color-grays-help")), theme);
        };
        if fits {
            ui.horizontal(buttons);
        } else {
            buttons(ui);
        }
        self.color_ui.ramp = state;
        if to_set {
            for tone in ramp.tones() {
                self.color_sets.add_color(tone.rgb);
            }
            self.save_color_sets(cx);
        }
        if to_grays {
            self.color_grays(&ramp, cx);
        }
    }

    /// Colors the current layer's grays with `ramp`, those in the
    /// selection when there is one. The layer stays the current one, so
    /// painting goes on in gray and pressing again changes the colors.
    fn color_grays(&mut self, ramp: &ShadingRamp, cx: &mut AppletContext<'_>) {
        let (Some(doc), Some(layer)) = (self.doc(), self.layer()) else {
            return;
        };
        let arena = &cx.world.arena;
        match crate::doc::color_grays(arena, doc.picture, layer, ramp, doc.selection.as_ref()) {
            Ok((edit, _)) => {
                Self::apply(cx, edit);
            }
            Err(message) => cx.fail(message),
        }
    }
}

/// The lit ball in `rect`. A press on it picks the color under the
/// pointer.
fn ramp_ball(
    ui: &mut Ui,
    rect: Rect,
    ramp: &ShadingRamp,
    kept: &mut Option<(ShadingRamp, usize, TextureHandle)>,
    theme: &Theme,
) -> Option<[u8; 3]> {
    let side = (rect.width() * ui.pixels_per_point()).round().max(1.0) as usize;
    if kept
        .as_ref()
        .is_none_or(|(shown, pixels, _)| shown != ramp || *pixels != side)
    {
        let image = ball_image(ramp, side);
        match kept {
            Some((shown, pixels, texture)) => {
                texture.set(image, TextureOptions::LINEAR);
                (*shown, *pixels) = (*ramp, side);
            }
            None => {
                let texture =
                    ui.ctx()
                        .load_texture("shading-ramp-ball", image, TextureOptions::LINEAR);
                *kept = Some((*ramp, side, texture));
            }
        }
    }
    if let Some((_, _, texture)) = kept {
        ui.painter().image(
            texture.id(),
            rect,
            Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
            super::run_button::UNTINTED,
        );
    }
    let id = panel_id(ui, Id::unique("sue-paint-ramp-ball"));
    let response = ui.interact(rect, id, Sense::click_and_drag());
    let pressed = response.clicked() || response.dragged();
    let at = response.interact_pointer_pos().filter(|_| pressed);
    let tip = tr!("ramp-ball");
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, &tip));
    ui::tooltip(
        response,
        &ui::Tip::new(&tip).help(&tr!("click-a-color-to-draw-with-it")),
        theme,
    );
    let place = (at? - rect.center()) / (rect.width() / 2.0);
    ramp::ball(place.x, place.y).map(|at| ramp.shown(at))
}

/// The ramp's colors in `strip`, from light to dark. The one picked.
fn ramp_swatches(
    ui: &mut Ui,
    strip: Rect,
    ramp: &ShadingRamp,
    drawing: [u8; 3],
    theme: &Theme,
) -> Option<[u8; 3]> {
    let tones = ramp.tones();
    let gap = theme.space(Space::P2);
    let width = (strip.width() + gap) / tones.len() as f32;
    let radius = theme.radius(Radius::Xs);
    let mut picked = None;
    // A dark ramp can hold one color twice: only the first is marked.
    let marked = tones.iter().position(|tone| tone.rgb == drawing);
    for (index, tone) in tones.iter().enumerate() {
        let rect = Rect::from_min_size(
            pos2(strip.left() + index as f32 * width, strip.top()),
            vec2((width - gap).max(1.0), strip.height()),
        );
        let [r, g, b] = tone.rgb;
        let chosen = marked == Some(index);
        sue_wm::swatch(ui, rect, [r, g, b, u8::MAX], theme);
        if chosen {
            ui.painter()
                .rect_stroke(rect, radius, theme.selected_stroke(), StrokeKind::Inside);
        }
        let id = panel_id(ui, Id::unique(("sue-paint-ramp-tone", index)));
        let response = ui.interact(rect, id, Sense::click());
        response.widget_info(|| {
            egui::WidgetInfo::selected(egui::Role::Button, true, chosen, &tone.name)
        });
        ui::focus_ring(ui, &response, radius, theme);
        let code = crate::color::hex(tone.rgb);
        let response = ui::tooltip(response, &ui::Tip::new(&tone.name).help(&code), theme);
        if response.clicked() {
            picked = Some(tone.rgb);
        }
    }
    picked
}
