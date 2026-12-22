//! The preview samples the same projected curves as the inserted keys.
//! Keep a small plot per active channel until the placement changes.

use super::*;
use crate::canvas::marks;
use egui::{RichText, Shape, Ui, pos2, vec2};
use sue_core::Time;
use sue_wm::Theme;
use sue_wm::ui::{self as wm_ui, TextRole};

impl Action {
    fn title(&self) -> String {
        match self {
            Self::Apply => tr!("motion-apply"),
            Self::Save => tr!("motion-save"),
            Self::Rename => tr!("motion-rename"),
            Self::Remove => tr!("motion-remove"),
            Self::Import => tr!("motion-import"),
            Self::Export => tr!("motion-export"),
            Self::Undo => tr!("motion-undo"),
        }
    }
}

impl Timing {
    fn title(&self) -> String {
        match self {
            Self::Duration => tr!("motion-keep-duration"),
            Self::Frames => tr!("motion-keep-frames"),
            Self::Selection => tr!("motion-fit"),
            Self::Custom => tr!("motion-custom"),
        }
    }
}

#[derive(Clone, Debug, Default)]
pub(super) struct Preview {
    request: Option<(Action, usize, Timing, u32, bool, bool)>,
    display: Option<Result<Display, String>>,
    channel: usize,
}

#[derive(Clone, Debug)]
struct Display {
    source: String,
    frames: u32,
    names: Vec<String>,
    plots: Vec<Plot>,
}

#[derive(Clone, Debug)]
struct Plot {
    unit: &'static str,
    samples: Vec<f64>,
    marks: Vec<[f64; 2]>,
}

fn note(ui: &mut Ui, text: &str, theme: &Theme) {
    ui.label(
        RichText::new(text)
            .font(theme.text_font(TextRole::Caption))
            .color(theme.text_muted()),
    );
}

fn check(ui: &mut Ui, id: &'static str, label: &str, value: &mut bool, theme: &Theme) {
    if wm_ui::checkbox(id, label, *value).show(ui, theme).clicked() {
        *value = !*value;
    }
}

impl Form {
    pub(crate) fn ui(&mut self, ui: &mut Ui, theme: &Theme) {
        let title = if self.playhead.camera() {
            tr!("motion-camera-row", name = self.layer.clone())
        } else {
            tr!("motion-layer-row", name = self.layer.clone())
        };
        note(ui, &title, theme);
        if self.playhead.locked() {
            note(ui, &tr!("motion-read-only"), theme);
        }
        wm_ui::form_grid(ui, "motion-form", theme, |grid| {
            let actions: Vec<_> = self.actions.iter().map(Action::title).collect();
            let old = self.action;
            grid.row(&tr!("motion-action"), |ui| {
                wm_ui::dropdown("motion-action", &mut self.action, &actions).show(ui, theme);
            });
            let action = self.action();
            let changed = old != self.action;
            if changed {
                self.confirmed = false;
                self.error = None;
                if action == Action::Save {
                    self.name = library::available(&self.library, self.target(), &self.layer);
                }
            }
            if matches!(
                action,
                Action::Apply | Action::Export | Action::Rename | Action::Remove
            ) {
                let previous = self.choice;
                grid.row(&tr!("motion-preset"), |ui| {
                    wm_ui::dropdown("motion-preset", &mut self.choice, &self.names).show(ui, theme);
                });
                if changed || previous != self.choice {
                    self.confirmed = false;
                    self.error = None;
                    if action == Action::Rename {
                        self.name.clone_from(&self.names[self.choice]);
                    }
                }
            }
            if matches!(action, Action::Save | Action::Rename) {
                grid.row(&tr!("motion-name"), |ui| {
                    if wm_ui::text_field("motion-name", &mut self.name)
                        .show(ui, theme)
                        .changed()
                    {
                        self.error = None;
                    }
                });
            }
            if action == Action::Apply {
                let mut timings = vec![Timing::Duration, Timing::Frames];
                if self.selection.span() > 1 {
                    timings.push(Timing::Selection);
                }
                timings.push(Timing::Custom);
                let labels: Vec<_> = timings.iter().map(Timing::title).collect();
                let mut index = timings.iter().position(|t| *t == self.timing).unwrap_or(0);
                grid.row(&tr!("motion-timing"), |ui| {
                    wm_ui::dropdown("motion-timing", &mut index, &labels).show(ui, theme);
                });
                if timings[index] == Timing::Custom
                    && self.timing != Timing::Custom
                    && let Some(Ok(display)) = &self.preview.display
                {
                    self.frames = display.frames;
                }
                self.timing = timings[index];
                if self.timing == Timing::Custom {
                    grid.row(&tr!("motion-frame-count"), |ui| {
                        let mut frames = f64::from(self.frames);
                        let max =
                            f64::from(100_000_u32.saturating_sub(self.playhead.start()).max(1));
                        if wm_ui::number_field("motion-length", &mut frames)
                            .decimals(0)
                            .range(1.0..=max)
                            .show(ui, theme)
                            .changed()
                        {
                            self.frames = frames.round().clamp(1.0, max) as u32;
                        }
                    });
                }
                grid.row("", |ui| {
                    check(
                        ui,
                        "motion-relative",
                        &tr!("motion-relative"),
                        &mut self.relative,
                        theme,
                    )
                });
                grid.row("", |ui| {
                    check(
                        ui,
                        "motion-resize",
                        &tr!("motion-resize"),
                        &mut self.resize,
                        theme,
                    )
                });
            }
        });
        match self.action() {
            Action::Import => note(ui, &tr!("motion-import-note"), theme),
            Action::Undo => note(
                ui,
                &tr!(
                    "motion-undo-note",
                    name = self.undo_name.clone().unwrap_or_default()
                ),
                theme,
            ),
            _ => {
                self.show_preview(ui, theme);
                match self.action() {
                    Action::Save if self.selection.span() > 1 => {
                        note(
                            ui,
                            &tr!(
                                "motion-saved-range",
                                first = self.selection.start + 1,
                                last = self.selection.end
                            ),
                            theme,
                        );
                    }
                    Action::Save => note(ui, &tr!("motion-saved-whole"), theme),
                    Action::Apply => {
                        note(ui, &tr!("motion-replace-note"), theme);
                        if self.destination().dormant() {
                            ui.label(
                                RichText::new(tr!("motion-enable-existing")).color(theme.warning()),
                            );
                        }
                    }
                    Action::Remove => check(
                        ui,
                        "motion-confirm",
                        &tr!("motion-confirm-remove"),
                        &mut self.confirmed,
                        theme,
                    ),
                    Action::Export => note(ui, &tr!("motion-export-note"), theme),
                    _ => {}
                }
            }
        }
        if let Some(error) = &self.error {
            ui.label(RichText::new(error).color(theme.warning()));
        }
    }

    fn display(&self) -> Result<Display, String> {
        if self.action() == Action::Save {
            let motion = self.source.as_ref().map_err(Clone::clone)?;
            return Ok(Display::of(motion, motion));
        }
        let motion = Motion::from_preset(self.selected()?)?;
        if self.action() == Action::Apply {
            let result = self.projected(&motion)?;
            Ok(Display::of(&motion, &result))
        } else {
            Ok(Display::of(&motion, &motion))
        }
    }

    fn show_preview(&mut self, ui: &mut Ui, theme: &Theme) {
        let request = (
            self.action(),
            self.choice,
            self.timing,
            self.frames,
            self.relative,
            self.resize,
        );
        if self.preview.request != Some(request) {
            self.preview.display = Some(self.display());
            self.preview.request = Some(request);
            self.error = None;
        }
        let Some(display) = &self.preview.display else {
            return;
        };
        let display = match display {
            Ok(display) => display,
            Err(error) => {
                ui.label(RichText::new(error).color(theme.warning()));
                return;
            }
        };
        note(ui, &display.source, theme);
        if self.action() == Action::Apply {
            let target = self.destination();
            let end = target.start() + display.frames;
            note(
                ui,
                &tr!(
                    "motion-destination",
                    first = target.start() + 1,
                    last = end,
                    length = end.max(target.length())
                ),
                theme,
            );
        }
        self.preview.channel = self.preview.channel.min(display.plots.len() - 1);
        wm_ui::form_grid(ui, "motion-preview-form", theme, |grid| {
            grid.row(&tr!("graph-channel"), |ui| {
                wm_ui::dropdown("motion-channel", &mut self.preview.channel, &display.names)
                    .show(ui, theme);
            });
        });
        display.plots[self.preview.channel].paint(ui, theme);
    }
}

impl Display {
    fn of(source: &Motion, motion: &Motion) -> Self {
        let [width, height] = source.size();
        let source = tr!(
            "motion-source",
            width = width,
            height = height,
            count = source.frames(),
            rate = format!("{:.2}", source.rate().as_f64())
        );
        let labels = [
            tr!("position-x"),
            tr!("position-y"),
            tr!("scale"),
            tr!("rotation"),
            tr!("center-of-rotation-x"),
            tr!("center-of-rotation-y"),
            tr!("opacity"),
        ];
        let mut names = Vec::new();
        let mut plots = Vec::new();
        for i in motion.active() {
            let Some(curve) = motion.curve(i) else {
                continue;
            };
            names.push(labels[i].clone());
            let (scale, unit) = match i {
                2 | 6 => (100.0, "%"),
                3 if motion.camera() => (1.0_f64.to_degrees(), "°"),
                3 => (1.0, "°"),
                _ => (1.0, "px"),
            };
            let last = Time::from_frames(i64::from(motion.frames() - 1), motion.rate()).seconds();
            let samples = (0..=160)
                .map(|step| {
                    let time = Time::from_seconds(last * f64::from(step) / 160.0);
                    curve.sample(time).unwrap_or_default() * scale
                })
                .collect();
            let stride = curve.keys().len().div_ceil(48);
            let marks = curve
                .keys()
                .iter()
                .step_by(stride)
                .map(|key| {
                    [
                        if last == 0.0 {
                            0.0
                        } else {
                            key.time.seconds() / last
                        },
                        key.value * scale,
                    ]
                })
                .collect();
            plots.push(Plot {
                unit,
                samples,
                marks,
            });
        }
        Self {
            source,
            frames: motion.frames(),
            names,
            plots,
        }
    }
}

impl Plot {
    fn paint(&self, ui: &mut Ui, theme: &Theme) {
        let height = wm_ui::Density::Regular.row() * 3.0;
        let (area, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), height), egui::Sense::hover());
        let painter = ui.painter().with_clip_rect(area.intersect(ui.clip_rect()));
        painter.rect_filled(area, theme.corner(wm_ui::Radius::Md), theme.panel);
        let plot = area.shrink(theme.space(wm_ui::Space::P8));
        let (low, high) = self
            .samples
            .iter()
            .copied()
            .chain(self.marks.iter().map(|p| p[1]))
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), v| {
                (a.min(v), b.max(v))
            });
        let point = |x: f64, value: f64| {
            let fraction = if high > low {
                (value - low) / (high - low)
            } else {
                0.5
            };
            pos2(
                plot.left() + x as f32 * plot.width(),
                plot.bottom() - fraction as f32 * plot.height(),
            )
        };
        for i in 0..=4 {
            let t = i as f32 / 4.0;
            painter.vline(
                plot.left() + t * plot.width(),
                plot.y_range(),
                theme.hairline(),
            );
            painter.hline(
                plot.x_range(),
                plot.top() + t * plot.height(),
                theme.hairline(),
            );
        }
        let last = self.samples.len() - 1;
        let line: Vec<_> = self
            .samples
            .iter()
            .enumerate()
            .map(|(i, v)| point(i as f64 / last as f64, *v))
            .collect();
        painter.add(Shape::line(line, theme.focus_stroke()));
        for &[x, value] in &self.marks {
            painter.circle_filled(point(x, value), marks::speck_big(theme), theme.text);
        }
        let label = |value: f64| format!("{value:.2}{}", self.unit);
        let probe = response.hover_pos().map(|p| {
            let t = ((p.x - plot.left()) / plot.width().max(1.0)).clamp(0.0, 1.0);
            let i = (t * last as f32).round() as usize;
            let value = self.samples[i];
            let pos = point(i as f64 / last as f64, value);
            painter.vline(pos.x, plot.y_range(), theme.hairline_active());
            painter.circle_filled(pos, marks::knob(theme), theme.focus());
            label(value)
        });
        let start = label(self.samples[0]);
        let end = label(self.samples[last]);
        let caption = if let Some(value) = probe {
            tr!("motion-probe", start = start, end = end, value = value)
        } else {
            tr!("motion-endpoints", start = start, end = end)
        };
        note(ui, &caption, theme);
    }
}
