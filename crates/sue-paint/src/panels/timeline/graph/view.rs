//! Time and value axes and a view of the actual playback curve.

use super::*;
use crate::canvas::marks;
use egui::{Painter, Shape, Stroke, Vec2};
use std::ops::Range;

#[derive(Clone, Copy)]
pub(super) struct View {
    /// Lower left in zero-based frames and display values.
    low: [f64; 2],
    span: [f64; 2],
}

/// Label spacing in powers of ten with two subdivisions.
fn ticks(low: f64, span: f64, count: f64, minimum: f64) -> impl Iterator<Item = f64> {
    let step = (span / count.max(1.0)).max(minimum);
    let base = 10.0_f64.powf(step.log10().floor());
    let step = [1.0, 2.0, 5.0, 10.0]
        .into_iter()
        .map(|n| n * base)
        .find(|&n| n >= step)
        .unwrap_or(step);
    let first = (low / step).ceil();
    (0..512)
        .map(move |i| (first + f64::from(i)) * step)
        .take_while(move |value| *value <= low + span)
}

fn label(value: f64) -> String {
    if value.abs() >= 1e5 || (value != 0.0 && value.abs() < 0.001) {
        format!("{value:.1e}")
    } else {
        format!("{value:.3}")
            .trim_end_matches('0')
            .trim_end_matches('.')
            .to_owned()
    }
}

/// The two arms on each side of a selected key. Incoming handles are
/// attached to the right key even though their segment is stored at left.
pub(super) fn handles(keys: &[Key], selected: Option<Pick>) -> impl Iterator<Item = Pick> + '_ {
    let index = selected.and_then(|pick| pick.index(keys));
    [index.and_then(|i| i.checked_sub(1)), index]
        .into_iter()
        .flatten()
        .filter(move |&i| {
            i + 1 < keys.len() && matches!(keys[i].interpolation, Interpolation::Bezier { .. })
        })
        .flat_map(move |i| {
            [
                Pick {
                    time: keys[i].time,
                    side: Some(Side::Out),
                },
                Pick {
                    time: keys[i + 1].time,
                    side: Some(Side::In),
                },
            ]
        })
}

impl View {
    pub(super) fn fit(source: Source<'_>) -> Self {
        let keys = source.keys();
        let mut bottom = source.current() * source.multiplier();
        if !bottom.is_finite() {
            bottom = 0.0
        }
        let mut top = bottom;
        let mut include = |value: f64| {
            if value.is_finite() {
                top = top.max(value);
                bottom = bottom.min(value);
            }
        };
        for (i, key) in keys.iter().enumerate() {
            include(key.value * source.multiplier());
            if let Interpolation::Bezier { out, incoming } = key.interpolation
                && let Some(next) = keys.get(i + 1)
            {
                include((key.value + out[1]) * source.multiplier());
                include((next.value + incoming[1]) * source.multiplier());
            }
        }
        let (bottom, top) = if keys.len() < 2 && source.suffix() == "%" {
            (0.0_f64.min(bottom), 100.0_f64.max(top))
        } else if (top - bottom).abs() < 1e-8 {
            let margin = match source.suffix() {
                "px" => f64::from(source.size[0].max(source.size[1])) * 0.05,
                "" => 1.0,
                _ => 20.0,
            };
            (bottom - margin.max(1.0), top + margin.max(1.0))
        } else {
            (bottom, top)
        };
        let end = f64::from(source.length.saturating_sub(1).max(1));
        let left = keys.first().map_or(0.0, |key| {
            (key.time.seconds() * source.rate.as_f64()).min(0.0)
        });
        let right = keys.last().map_or(end, |key| {
            (key.time.seconds() * source.rate.as_f64()).max(end)
        });
        let span = (top - bottom).clamp(0.001, 1e12);
        let pad = (right - left) * 0.035;
        Self {
            low: [left - pad, bottom - 0.18 * span],
            span: [right - left + 2.0 * pad, 1.36 * span],
        }
    }

    pub(super) fn zoom(&mut self, pivot: [f64; 2], factors: [f64; 2]) {
        for axis in 0..2 {
            let new =
                (self.span[axis] / factors[axis]).clamp([0.25, 0.001][axis], [1e8, 1e12][axis]);
            self.low[axis] += (self.span[axis] - new) * pivot[axis].clamp(0.0, 1.0);
            self.span[axis] = new;
        }
    }

    pub(super) fn pan(&mut self, plot: Rect, delta: Vec2) {
        self.low[0] -= f64::from(delta.x / plot.width()) * self.span[0];
        self.low[1] += f64::from(delta.y / plot.height()) * self.span[1];
    }

    pub(super) fn fractions(plot: Rect, pos: Pos2) -> [f64; 2] {
        [
            f64::from((pos.x - plot.left()) / plot.width()),
            f64::from((plot.bottom() - pos.y) / plot.height()),
        ]
    }

    pub(super) fn point(self, plot: Rect, pos: Pos2) -> [f64; 2] {
        let p = Self::fractions(plot, pos);
        [
            self.low[0] + self.span[0] * p[0],
            self.low[1] + self.span[1] * p[1],
        ]
    }

    pub(super) fn pos(self, plot: Rect, point: [f64; 2]) -> Pos2 {
        let x = ((point[0] - self.low[0]) / self.span[0]) as f32;
        let y = ((point[1] - self.low[1]) / self.span[1]) as f32;
        pos2(
            plot.left() + (plot.width() * x).clamp(-1e5, 1e5),
            plot.bottom() - (plot.height() * y).clamp(-1e5, 1e5),
        )
    }

    fn visible(self, keys: &[Key], fps: f64) -> Range<usize> {
        let left = keys.partition_point(|k| k.time.seconds() * fps < self.low[0]);
        let right = keys.partition_point(|k| k.time.seconds() * fps <= self.low[0] + self.span[0]);
        left..right
    }

    pub(super) fn hit(
        self,
        plot: Rect,
        pos: Pos2,
        source: Source<'_>,
        selected: Option<Pick>,
        reach: f32,
    ) -> Option<Pick> {
        if !plot.expand(3.0).contains(pos) {
            return None;
        }
        let keys = source.keys();
        let frame = self.point(plot, pos)[0];
        let i = keys.partition_point(|k| k.time.seconds() * source.rate.as_f64() < frame);
        let mut nearest = None;
        let mut distance = reach;
        // A screen-space tolerance in both dimensions, even in dense
        // curves. Only inspect keys within the horizontal hit radius.
        let reach = f64::from(reach) * self.span[0] / f64::from(plot.width());
        let left =
            keys[..i].partition_point(|k| k.time.seconds() * source.rate.as_f64() < frame - reach);
        let right = i + keys[i..]
            .partition_point(|k| k.time.seconds() * source.rate.as_f64() <= frame + reach);
        for pick in
            handles(keys, selected).chain(keys[left..right].iter().map(|key| Pick::key(key.time)))
        {
            let Some(point) = source.point(keys, pick) else {
                continue;
            };
            let d = self.pos(plot, point).distance(pos);
            if d < distance || (d == distance && Some(pick) == selected) {
                distance = d;
                nearest = Some(pick);
            }
        }
        nearest
    }

    fn axes(self, ui: &Ui, plot: Rect, source: Source<'_>, theme: &Theme) {
        let painter = ui.painter();
        let font = theme.text_font(TextRole::Caption);
        let unit = font.size;
        let label_y = plot.top() - unit * 0.8;
        let step = f64::from(plot.width() / (unit * 4.2));
        for value in ticks(self.low[0], self.span[0], step, 1.0) {
            if value < 0.0 {
                continue;
            }
            let x = self.pos(plot, [value, 0.0]).x;
            painter.vline(x, plot.y_range(), theme.hairline());
            painter.text(
                pos2(x, label_y),
                Align2::CENTER_CENTER,
                (value.round() as i64).saturating_add(1).to_string(),
                font.clone(),
                theme.text_muted(),
            );
        }
        painter.text(
            pos2(plot.left() - unit * 0.5, label_y),
            Align2::RIGHT_CENTER,
            source.suffix(),
            font.clone(),
            theme.text_muted(),
        );
        let step = f64::from(plot.height() / (unit * 1.7));
        for value in ticks(self.low[1], self.span[1], step, 0.0001) {
            let y = self.pos(plot, [0.0, value]).y;
            painter.hline(
                plot.x_range(),
                y,
                if value == 0.0 {
                    Stroke::new(theme.hairline().width, theme.border_strong())
                } else {
                    theme.hairline()
                },
            );
            painter.text(
                pos2(plot.left() - unit * 0.5, y),
                Align2::RIGHT_CENTER,
                label(value),
                font.clone(),
                theme.text_muted(),
            );
        }
        let x = self.pos(plot, [f64::from(source.frame), 0.0]).x;
        if plot.x_range().contains(x) {
            painter.vline(x, plot.y_range(), theme.selected_stroke());
            let ink = if wm_ui::contrast(theme.text, theme.border_active)
                >= wm_ui::contrast(theme.panel, theme.border_active)
            {
                theme.text
            } else {
                theme.panel
            };
            let label =
                painter.layout_no_wrap(source.frame.saturating_add(1).to_string(), font, ink);
            let height = theme.line_height(TextRole::Caption);
            let width = label.size().x.max(theme.space(Space::P32)) + theme.space(Space::P8);
            let head = Rect::from_center_size(pos2(x, label_y), vec2(width, height));
            painter.rect_filled(head, theme.corner(wm_ui::Radius::Xs), theme.border_active);
            let origin = head.center() - label.size() / 2.0;
            painter.galley(origin, label, ink);
        }
    }

    /// Sample only the visible portion of a cubic. This uses the same
    /// inversion of handle time that playback and export use. Explicit
    /// corners keep Hold steps and short segments sharp when zoomed out.
    fn line(
        self,
        plot: Rect,
        source: Source<'_>,
        curve: &Curve,
        visible: Range<usize>,
    ) -> Vec<Pos2> {
        let fps = source.rate.as_f64();
        let mult = source.multiplier();
        let keys = curve.keys();
        let sample = |frame: f64| {
            let time = Time::from_seconds(frame / fps);
            self.pos(plot, [frame, curve.sample(time).unwrap_or(0.0) * mult])
        };
        let end = self.low[0] + self.span[0];
        let mut line = vec![sample(self.low[0])];
        let step = self.span[0] * 2.0 / f64::from(plot.width());
        if visible.len() > plot.width() as usize * 2 {
            for i in 1..=(plot.width() as usize) {
                line.push(sample(
                    self.low[0] + i as f64 * self.span[0] / f64::from(plot.width()),
                ));
            }
        } else {
            for index in
                visible.start.saturating_sub(1)..visible.end.min(keys.len().saturating_sub(1))
            {
                let key = keys[index];
                let next = keys[index + 1];
                let start = (key.time.seconds() * fps).max(self.low[0]);
                let finish = (next.time.seconds() * fps).min(end);
                if start >= finish {
                    continue;
                }
                if key.time.seconds() * fps >= self.low[0] {
                    line.push(self.pos(plot, [start, key.value * mult]));
                }
                match key.interpolation {
                    Interpolation::Bezier { .. } => {
                        let n = ((finish - start) / step).ceil() as usize;
                        for i in 1..n {
                            line.push(sample(start + i as f64 * step));
                        }
                    }
                    Interpolation::Constant => {
                        line.push(self.pos(plot, [finish, key.value * mult]))
                    }
                    Interpolation::Linear => {}
                }
                if next.time.seconds() * fps <= end {
                    line.push(self.pos(plot, [finish, next.value * mult]));
                }
            }
        }
        line.push(sample(end));
        line.dedup();
        line
    }

    pub(super) fn paint(
        self,
        ui: &Ui,
        plot: Rect,
        source: Source<'_>,
        curve: Option<&Curve>,
        selected: Option<Pick>,
        theme: &Theme,
    ) {
        self.axes(ui, plot, source, theme);
        let painter = ui.painter().with_clip_rect(plot.expand(3.0));
        let Some(curve) = curve.filter(|c| !c.keys().is_empty()) else {
            let y = self
                .pos(plot, [0.0, source.current() * source.multiplier()])
                .y;
            painter.hline(plot.x_range(), y, theme.hairline_active());
            painter.text(
                plot.center() - Vec2::Y * (plot.height() * 0.2),
                Align2::CENTER_CENTER,
                if source.read_only() {
                    tr!("graph-locked")
                } else {
                    tr!("graph-empty")
                },
                theme.text_font(TextRole::Caption),
                theme.text_muted(),
            );
            return;
        };
        let keys = curve.keys();
        let visible = self.visible(keys, source.rate.as_f64());
        let width = theme.hairline().width;
        let stroke = Stroke::new(
            Theme::STRONG_STROKE,
            if source.read_only() {
                theme.text_muted()
            } else {
                theme.focus()
            },
        );
        painter.add(Shape::line(
            self.line(plot, source, curve, visible.clone()),
            stroke,
        ));
        let point = |pick| source.point(keys, pick).map(|xy| self.pos(plot, xy));
        for pick in handles(keys, selected) {
            let (Some(key), Some(handle)) = (point(Pick::key(pick.time)), point(pick)) else {
                continue;
            };
            painter.line_segment([key, handle], Stroke::new(width, theme.text_muted()));
            let active = Some(pick) == selected;
            let radius = if active {
                marks::control_point(theme) / 2.0
            } else {
                marks::knob_small(theme)
            };
            painter.circle_filled(
                handle,
                radius,
                if active { theme.focus() } else { theme.panel },
            );
            painter.circle_stroke(handle, radius, Stroke::new(marks::firm(theme), theme.text));
        }
        let stride = visible.len().div_ceil(plot.width() as usize).max(1);
        for key in keys[visible].iter().step_by(stride) {
            let at = self.pos(
                plot,
                [
                    key.time.seconds() * source.rate.as_f64(),
                    key.value * source.multiplier(),
                ],
            );
            key_mark(&painter, at, false, theme);
        }
        if let Some(pick) = selected
            && let Some(at) = point(Pick::key(pick.time))
        {
            key_mark(&painter, at, true, theme);
        }
    }
}

pub(super) fn key_mark(painter: &Painter, at: Pos2, selected: bool, theme: &Theme) {
    let radius = if selected {
        marks::knob(theme) + marks::firm(theme)
    } else {
        marks::knob(theme)
    };
    let x = Vec2::X * radius;
    let y = Vec2::Y * radius;
    painter.add(Shape::convex_polygon(
        vec![at - y, at + x, at + y, at - x],
        if selected { theme.focus() } else { theme.panel },
        Stroke::new(marks::firm(theme), theme.text),
    ));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn independent_axis_zoom_keeps_the_point_under_the_pointer_and_pan_follows_it() {
        let plot = Rect::from_min_size(pos2(30.0, 60.0), vec2(640.0, 100.0));
        let mut view = View {
            low: [-2.0, -100.0],
            span: [32.0, 250.0],
        };
        let pivot = pos2(177.0, 97.0);
        let point = view.point(plot, pivot);
        view.zoom(View::fractions(plot, pivot), [1.0, 3.0]);
        assert_eq!(view.span[0], 32.0);
        assert!(view.pos(plot, point).distance(pivot) < 0.001);
        view.zoom(View::fractions(plot, pivot), [4.0, 1.0]);
        assert_eq!(view.span[0], 8.0);
        let delta = vec2(12.0, -13.0);
        view.pan(plot, delta);
        assert!(view.pos(plot, point).distance(pivot + delta) < 0.001);
    }

    #[test]
    fn readable_ticks_do_not_repeat_frame_numbers() {
        assert_eq!(
            ticks(-0.8, 6.0, 18.0, 1.0).collect::<Vec<_>>(),
            [0.0, 1.0, 2.0, 3.0, 4.0, 5.0]
        );
        assert_eq!(label(0.0), "0");
        assert_eq!(label(-4.125), "-4.125");
    }
}
