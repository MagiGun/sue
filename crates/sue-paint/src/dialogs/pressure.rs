//! Pen Pressure Settings: the curve every tool uses, fitted to a hand.

use std::collections::VecDeque;

use egui::{RichText, Sense, Ui};
use sue_model::Response;
use sue_platform::stylus::{self, PenKind, PenSample, PenSource};
use sue_rice::{RiceValue, SetRiceValue};
use sue_wm::ui::{ProgressBar, Radius, Space, TextRole, button, checkbox};
use sue_wm::{AppletContext, Theme, widgets};

use super::{Outcome, note, tip};
use crate::studio::SuePaint;

/// The setting that holds the pen pressure curve every tool uses.
pub(crate) const PEN_PRESSURE: &str = "sue_paint.pen_pressure";

/// The pen pressure curve Sue Paint starts with: a little softer than
/// straight, as most hands press drawing tablets, so a usual press is
/// already more than half a line. File, Pen Pressure Settings fits it to a
/// hand.
pub(crate) const DEFAULT_PEN_PRESSURE: &str = "0,0 0.4,0.5 1,1";

/// Pen Pressure Settings (Clip Studio Paint's Adjust pen pressure): draw
/// on the pad as you normally would and the curve is fitted to how hard
/// you press, then made stronger or lighter by hand or on the graph.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PressureDialog {
    /// The curve being adjusted.
    pub curve: Response,
    /// The pen's own pressures drawn on the pad, as they came.
    pub raw: Vec<f32>,
    /// The pad's lines: points (from the pad's corner) and raw pressure.
    pub lines: Vec<Vec<(egui::Vec2, f32)>>,
    /// The fitted curve is being tried out.
    pub checked: bool,
    /// The graph shows.
    pub show_graph: bool,
    /// The last stroke on the pad, until the next one or a reset.
    readings: Readings,
}

impl PressureDialog {
    /// Adjusting from `curve`, the one in use.
    pub(crate) fn new(curve: Response) -> Self {
        Self {
            curve,
            raw: Vec::new(),
            lines: Vec::new(),
            checked: false,
            show_graph: true,
            readings: Readings::default(),
        }
    }

    /// The fewest pressures [`Self::fit`] works from.
    pub(crate) const ENOUGH: usize = 24;

    /// A curve for someone who drew `raw` (pressures as they normally
    /// press): the firm end of their pressing reaches a full line and
    /// their usual pressing half of one. `None` until there are enough.
    pub(crate) fn fit(raw: &[f32]) -> Option<Response> {
        let mut sorted: Vec<f32> = raw
            .iter()
            .copied()
            .filter(|pressure| pressure.is_finite() && *pressure > 0.0)
            .collect();
        if sorted.len() < Self::ENOUGH {
            return None;
        }
        sorted.sort_by(f32::total_cmp);
        let at = |share: f32| sorted[((sorted.len() - 1) as f32 * share).round() as usize];
        let firm = at(0.95).clamp(0.15, 1.0);
        let usual = at(0.5).clamp(0.02, firm * 0.9);
        let gamma = (0.5_f32.ln() / (usual / firm).ln()).clamp(0.35, 2.8);
        let out = |x: f32| (x / firm).min(1.0).powf(gamma);
        let mut points: Vec<[f32; 2]> = [0.0, 0.25, 0.5, 0.75, 1.0]
            .iter()
            .map(|share| [share * firm, out(share * firm)])
            .collect();
        points.push([1.0, 1.0]);
        Some(Response::new(&points))
    }

    /// Reset to default: the curve Sue Paint starts with, and the pad
    /// cleared.
    pub(crate) fn reset(&mut self) {
        self.curve = DEFAULT_PEN_PRESSURE.parse().unwrap_or_default();
        self.raw.clear();
        self.lines.clear();
        self.checked = false;
        self.readings = Readings::default();
    }
}

/// Input seen on the pad only. Keep the final contact when the tip
/// lifts so the artist can read the figures without holding a stroke.
#[derive(Clone, Debug, Default, PartialEq)]
struct Readings {
    source: Option<PenSource>,
    pointer: bool,
    ink: bool,
    force: Option<f32>,
    tilt: Option<[f32; 2]>,
    twist: Option<f32>,
    eraser: bool,
    times: VecDeque<f64>,
}

impl Readings {
    /// The last half second of one stroke from one source. The rate
    /// describes packets delivered to Sue, not the display's frames.
    fn record(&mut self, sample: PenSample) {
        if sample.kind == PenKind::Up {
            return;
        }
        if self.source != Some(sample.source) || sample.kind == PenKind::Down {
            self.times.clear();
        }
        self.source = Some(sample.source);
        // Mouse packets carry a constant 1 for painting. It must never
        // appear as a pressure reading or influence the fitted curve.
        self.force = sample
            .pressure
            .filter(|_| sample.source != PenSource::Mouse);
        self.tilt = sample.tilt;
        self.twist = sample.twist;
        self.eraser = sample.eraser;
        let time = sample.time;
        while self.times.len() >= 512 || self.times.front().is_some_and(|first| time - first > 0.5)
        {
            self.times.pop_front();
        }
        self.times.push_back(time);
    }

    /// Short strokes and bursts with indistinguishable time stamps
    /// cannot give a useful rate.
    fn hz(&self) -> Option<f64> {
        let span = self.times.back()? - self.times.front()?;
        (self.times.len() >= 6 && span >= 0.05).then(|| (self.times.len() - 1) as f64 / span)
    }

    fn device(&self) -> String {
        let name = match self.source {
            None => tr!("pressure-pointer"),
            Some(PenSource::Mouse) => tr!("pressure-mouse"),
            Some(PenSource::WinTab) => tr!("pressure-wintab"),
            Some(PenSource::XInput) => tr!("pressure-xinput"),
            Some(PenSource::WaylandTablet) => tr!("pressure-wayland"),
            Some(PenSource::Browser) => tr!("pressure-browser"),
            Some(PenSource::Touch)
                if self.ink
                    && sue_platform::OsFamily::current() == sue_platform::OsFamily::Android =>
            {
                tr!("pressure-android-stylus")
            }
            Some(PenSource::Touch) if self.ink => tr!("pressure-windows-ink"),
            Some(PenSource::Touch) => tr!("pressure-touch"),
        };
        if self.eraser {
            tr!("pressure-eraser", name = name)
        } else {
            name
        }
    }
}

/// Pen Pressure Settings: the words, the buttons, the pad and the graph.
/// OK keeps the curve as it stands, tried out or shaped on the graph by
/// hand; Reset to default sits in the footer.
pub(super) fn pressure_ui(ui: &mut Ui, pressure: &mut PressureDialog, theme: &Theme) -> Outcome {
    let words = if pressure.checked {
        tr!("draw-again-try-adjusted-pressure-stronger")
    } else {
        tr!("draw-freely-pad-pen-while-drawing")
    };
    note(ui, &words, theme);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = theme.space(Space::P8);
        if pressure.checked {
            let label = tr!("stronger");
            let pressed = button("sue-paint-pressure-stronger", &label).show(ui, theme);
            if tip(pressed, &label, "", theme).clicked() {
                pressure.curve = pressure.curve.map_outputs(|y| y.powf(0.8));
            }
            let label = tr!("lighter");
            let pressed = button("sue-paint-pressure-lighter", &label).show(ui, theme);
            if tip(pressed, &label, "", theme).clicked() {
                pressure.curve = pressure.curve.map_outputs(|y| y.powf(1.25));
            }
        } else {
            let enough = pressure.raw.len() >= PressureDialog::ENOUGH;
            let label = tr!("check-adjusted-settings");
            let hint = tr!("draw-few-lines-pen-first");
            let pressed = button("sue-paint-pressure-check", &label)
                .enabled(enough)
                .hint(if enough { "" } else { &hint })
                .show(ui, theme);
            if tip(pressed, &label, "", theme).clicked()
                && let Some(curve) = PressureDialog::fit(&pressure.raw)
            {
                pressure.curve = curve;
                pressure.checked = true;
                pressure.lines.clear();
            }
        }
    });

    // The pad: lines as wide as the adjusted pressure makes them.
    let height = theme.space(Space::P8) * 19.0;
    let (pad, response) =
        ui.allocate_exact_size(egui::Vec2::new(ui.available_width(), height), Sense::drag());
    read_pad(ui, pressure, pad, &response);
    draw_pad(ui, pressure, pad, theme);
    let label = tr!("show-pen-pressure-graph");
    let shown = checkbox("sue-paint-pressure-graph", &label, pressure.show_graph).show(ui, theme);
    if tip(shown, &label, "", theme).clicked() {
        pressure.show_graph = !pressure.show_graph;
    }
    let live = response.dragged();
    let graph = |ui: &mut Ui, pressure: &mut PressureDialog| {
        let side = height.min((ui.available_width() - 52.0).max(60.0));
        widgets::response_curve(
            ui,
            "pen-pressure",
            &mut pressure.curve,
            side,
            widgets::CurveLabels::pressure(),
            theme,
        );
    };
    // Use the spare space beside the curve on desktop. Stack the same
    // readings above the graph if the dialog is too narrow for both.
    if pressure.show_graph && ui.available_width() >= height + 52.0 + theme.space(Space::P8) * 29.0
    {
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = theme.space(Space::P16);
            graph(ui, pressure);
            ui.vertical(|ui| readings_ui(ui, pressure, live, theme));
        });
    } else {
        readings_ui(ui, pressure, live, theme);
        if pressure.show_graph {
            graph(ui, pressure);
        }
    }
    Outcome::Open
}

fn read_pad(ui: &Ui, pressure: &mut PressureDialog, pad: egui::Rect, response: &egui::Response) {
    // One reader per frame. Nothing pressed outside the pad or left
    // over from a dialog button goes into a stroke or the next canvas.
    let packets = stylus::take_pen_samples();
    if response.drag_started() {
        pressure.readings = Readings::default();
        pressure.lines.push(Vec::new());
        if pressure.lines.len() > 40 {
            pressure.lines.remove(0);
        }
    }
    if (response.dragged() || response.drag_stopped())
        && let Some(line) = pressure.lines.last_mut()
    {
        let touch = ui.input(|input| {
            input.events.iter().find_map(|event| match event {
                egui::Event::Touch {
                    id,
                    force,
                    pos,
                    phase: egui::TouchPhase::Start | egui::TouchPhase::Move,
                    ..
                } if pad.contains(*pos) => Some((id.0, *force)),
                _ => None,
            })
        });
        if let Some((id, _)) = touch {
            pressure.readings.ink = stylus::touch_is_pen(id) == Some(true);
        }
        let mut point = |pos: egui::Pos2, force: Option<f32>| {
            // Only the preview needs positions. Bound even a very long
            // scribble and do not store a motionless pointer every frame.
            let offset = pos - pad.min;
            if line.last().is_none_or(|(last, _)| *last != offset) {
                if line.len() >= 4096 {
                    let mut keep = false;
                    line.retain(|_| {
                        keep = !keep;
                        keep
                    });
                }
                line.push((offset, force.unwrap_or(1.0)));
            }
            if let Some(value) = force
                && value > 0.0
                && pressure.raw.len() < 4000
            {
                pressure.raw.push(value);
            }
        };
        if packets.is_empty()
            && response.dragged()
            && let Some(pos) = response
                .interact_pointer_pos()
                .filter(|pos| pad.contains(*pos))
        {
            // A host with only egui events has no packet clock. Never
            // infer a device, a sample rate or a pressure from a frame.
            if let Some((_, force)) = touch {
                pressure.readings.source = Some(PenSource::Touch);
                pressure.readings.force =
                    force.filter(|f| f.is_finite()).map(|f| f.clamp(0.0, 1.0));
                point(pos, pressure.readings.force);
            } else if pressure.readings.source.is_none() {
                pressure.readings.pointer = true;
                point(pos, None);
            }
        }
        for sample in packets {
            let pos = egui::pos2(sample.pos[0], sample.pos[1]);
            if pad.contains(pos)
                && sample.kind != PenKind::Up
                && (sample.pressure.is_some()
                    || sample.source == PenSource::Touch
                    || sample.kind == PenKind::Down)
            {
                pressure.readings.record(sample);
                point(pos, pressure.readings.force);
            }
        }
    }
}

fn draw_pad(ui: &Ui, pressure: &PressureDialog, pad: egui::Rect, theme: &Theme) {
    let painter = ui.painter_at(pad);
    // The pad is a sheet of the theme's lightest surface, inked in its
    // text color.
    painter.rect_filled(pad, theme.radius(Radius::Md), theme.surface(0));
    painter.rect_stroke(
        pad,
        theme.radius(Radius::Md),
        theme.hairline(),
        egui::StrokeKind::Inside,
    );
    for line in &pressure.lines {
        for pair in line.windows(2) {
            let width = theme.space(Space::P2) * (0.3 + 4.5 * pressure.curve.eval(pair[1].1));
            painter.line_segment(
                [pad.min + pair[0].0, pad.min + pair[1].0],
                egui::Stroke {
                    width,
                    color: theme.text,
                },
            );
        }
    }
    if pressure.lines.last().is_some_and(|line| !line.is_empty())
        && pressure.readings.force.is_none()
        && (pressure.readings.source.is_some() || pressure.readings.pointer)
    {
        painter.text(
            pad.center_bottom() - egui::Vec2::new(0.0, theme.space(Space::P8)),
            egui::Align2::CENTER_BOTTOM,
            tr!("pointer-reports-no-pen-pressure"),
            theme.text_font(TextRole::Caption),
            theme.text_muted(),
        );
    }
}

/// Pressure and adjusted output use the same scale as the graph. Tilt is
/// measured as a fraction of each device axis, not as an angle.
fn readings_ui(ui: &mut Ui, pressure: &PressureDialog, live: bool, theme: &Theme) {
    let readings = &pressure.readings;
    let seen = readings.source.is_some() || readings.pointer;
    let device = if live {
        tr!("pressure-live")
    } else if seen {
        tr!("pressure-last")
    } else {
        tr!("pressure-input")
    };
    let caption = |text: &str| RichText::new(text).font(theme.text_font(TextRole::Caption));
    let row = |ui: &mut Ui, name: &str, value: Option<String>| {
        ui.horizontal(|ui| {
            ui.label(caption(name).color(theme.text_muted()));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if let Some(value) = value {
                    ui.label(caption(&value).color(theme.text));
                } else {
                    ui.label(caption(&tr!("pressure-unavailable")).color(theme.text_muted()));
                }
            });
        })
        .response
    };
    ui.spacing_mut().item_spacing.y = theme.space(Space::P4);
    row(
        ui,
        &device,
        Some(if seen {
            readings.device()
        } else {
            tr!("pressure-idle")
        }),
    );
    let percent = |f: f32| format!("{}%", sue_lang::number(f64::from(f) * 100.0, 0));
    for (label, force) in [
        (tr!("pressure-raw"), readings.force),
        (
            tr!("pressure-adjusted"),
            readings.force.map(|value| pressure.curve.eval(value)),
        ),
    ] {
        row(ui, &label, force.map(percent));
        if let Some(value) = force {
            ProgressBar::new(value).label(&label).show(ui, theme);
        } else {
            ui.add_space(
                ProgressBar::thickness(theme, sue_wm::ui::Density::of(ui)) + theme.space(Space::P4),
            );
        }
    }
    let tilt = row(
        ui,
        &tr!("pressure-tilt"),
        readings
            .tilt
            .map(|[x, y]| format!("{} / {}", percent(x), percent(y))),
    );
    tip(tilt, &tr!("pressure-tilt-help"), "", theme);
    row(
        ui,
        &tr!("pressure-twist"),
        readings
            .twist
            .map(|twist| format!("{}°", sue_lang::number(f64::from(twist), 0))),
    );
    let rate = row(
        ui,
        &tr!("pressure-rate"),
        readings
            .hz()
            .map(|hz| tr!("pressure-hz", rate = sue_lang::number(hz, 0))),
    );
    tip(rate, &tr!("pressure-rate-help"), "", theme);
}

impl SuePaint {
    /// Keeps the fitted curve for every tool.
    pub(super) fn pressure_ok(cx: &mut AppletContext<'_>, pressure: &PressureDialog) {
        let text = pressure.curve.to_string();
        if let Err(error) = cx.edit_rice(SetRiceValue::new(PEN_PRESSURE, RiceValue::Text(text))) {
            cx.fail(tr!(
                "cannot-keep-the-pen-pressure",
                error = crate::why(&error)
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pressure_probe_counts_packet_intervals_per_stroke() {
        let mut readings = Readings::default();
        let mut packet = PenSample::at(PenSource::WinTab, [10.0, 50.0], 0.0);
        packet.pressure = Some(0.45);
        packet.tilt = Some([-0.25, 0.5]);
        packet.twist = Some(230.0);
        packet.eraser = true;
        for i in 0..101 {
            packet.time = f64::from(i) / 125.0;
            readings.record(packet);
        }
        assert!(readings.times.len() < 101);
        assert!((readings.hz().unwrap() - 125.0).abs() < 0.001);
        let before = readings.clone();
        packet.kind = PenKind::Up;
        packet.pressure = None;
        readings.record(packet);
        assert_eq!(readings, before);
        assert_eq!(readings.tilt, Some([-0.25, 0.5]));
        assert_eq!(readings.twist, Some(230.0));
        assert!(readings.eraser);
        packet.kind = PenKind::Down;
        readings.record(packet);
        assert_eq!(readings.hz(), None);
        packet.kind = PenKind::Move;
        for _ in 0..1000 {
            readings.record(packet);
        }
        assert!(readings.times.len() <= 512);
        assert_eq!(readings.hz(), None);
    }

    #[test]
    fn pressure_probe_mouse_is_not_full_pressure_and_reset_clears_data() {
        let mut dialog = PressureDialog::new(Response::default());
        let mut packet = PenSample::at(PenSource::Touch, [100.0, 200.0], 0.0);
        packet.pressure = Some(0.25);
        dialog.readings.record(packet);
        assert_eq!(dialog.readings.force, Some(0.25));
        packet.source = PenSource::Mouse;
        packet.pressure = Some(1.0);
        dialog.readings.record(packet);
        assert_eq!(dialog.readings.force, None);
        assert_eq!(dialog.readings.times.len(), 1);
        dialog.reset();
        assert_eq!(dialog.readings, Readings::default());
    }

    #[test]
    fn the_default_pen_curve_is_a_little_soft() {
        let curve: Response = DEFAULT_PEN_PRESSURE.parse().unwrap();
        assert!((curve.eval(0.0)).abs() < 1e-3);
        assert!((curve.eval(1.0) - 1.0).abs() < 1e-3);
        let usual = curve.eval(0.4);
        assert!(usual > 0.42 && usual < 0.6, "softer than straight: {usual}");
        // Rising all the way.
        let mut last = 0.0;
        for step in 1..=20 {
            let value = curve.eval(step as f32 / 20.0);
            assert!(value >= last);
            last = value;
        }
    }

    #[test]
    fn pen_pressure_fits_to_how_hard_someone_presses() {
        assert_eq!(PressureDialog::fit(&[0.5; 3]), None, "not enough drawn");
        // A light hand: presses between 5% and 60%.
        let light: Vec<f32> = (0..200)
            .map(|step| 0.05 + 0.55 * step as f32 / 199.0)
            .collect();
        let curve = PressureDialog::fit(&light).unwrap();
        assert!(
            curve.eval(0.6) > 0.85,
            "a firm press is a full line: {}",
            curve.eval(0.6)
        );
        let usual = curve.eval(0.33);
        assert!((usual - 0.5).abs() < 0.15, "a usual press is half: {usual}");
        assert!((curve.eval(1.0) - 1.0).abs() < 1e-3);
        // Stronger and Lighter move it up and down.
        let stronger = curve.map_outputs(|y| y.powf(0.8));
        assert!(stronger.eval(0.33) > usual);
        // It reads back from its setting.
        assert_eq!(
            curve
                .to_string()
                .parse::<Response>()
                .unwrap()
                .points()
                .len(),
            curve.points().len()
        );
    }
}
