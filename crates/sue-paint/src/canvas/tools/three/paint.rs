//! Keep selected joints, pins and rotation axes legible on both dark
//! and light artwork. The drawing layer itself never contains controls.

use egui::{Align2, Color32, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, Vec2, vec2};
use sue_wm::Theme;
use sue_wm::icons::{self, Icon};
use sue_wm::ui::TextRole;

use super::rig::{Hit, Rig};

const LETTERS: [&str; 3] = ["X", "Y", "Z"];

fn degrees(value: f32) -> String {
    let value = if value.abs() < 0.05 { 0.0 } else { value };
    if value.fract() == 0.0 {
        format!("{value:.0}")
    } else {
        format!("{value:.1}")
    }
}

impl Rig {
    pub(super) fn caption(&self, focus: Option<Hit>, limits: bool) -> Option<String> {
        let name = |part| {
            self.bones
                .iter()
                .find(|bone| bone.index == part)
                .map(|bone| crate::localize(bone.name))
        };
        match focus {
            Some(Hit::Swivel) => Some(tr!("pose-swivel")),
            Some(Hit::Arrow(axis, _)) => Some(tr!("pose-move-axis", axis = LETTERS[axis])),
            Some(Hit::Part(id)) if Some(id) != self.chosen => name(id),
            _ => {
                let part = name(self.chosen?)?;
                let Some(turn) = self.angles else {
                    return Some(part);
                };
                let active = match focus {
                    Some(Hit::Ring(axis, _) | Hit::Tangent(axis, _)) => axis,
                    _ => {
                        return Some(tr!(
                            "pose-joint-angles",
                            name = part.as_str(),
                            x = degrees(turn[0]),
                            y = degrees(turn[1]),
                            z = degrees(turn[2])
                        ));
                    }
                };
                let axis = LETTERS[active];
                let value = degrees(turn[active]);
                let Some([min, max]) = self.ranges.filter(|_| limits).map(|range| range[active])
                else {
                    return Some(tr!(
                        "pose-axis-value",
                        name = part.as_str(),
                        axis = axis,
                        value = value
                    ));
                };
                if min == max {
                    Some(tr!(
                        "pose-axis-locked",
                        name = part.as_str(),
                        axis = axis,
                        value = value
                    ))
                } else if min <= -180. && max >= 180. {
                    Some(tr!(
                        "pose-axis-value",
                        name = part.as_str(),
                        axis = axis,
                        value = value
                    ))
                } else {
                    Some(tr!(
                        "pose-axis-bounds",
                        name = part.as_str(),
                        axis = axis,
                        value = value,
                        low = degrees(min),
                        high = degrees(max)
                    ))
                }
            }
        }
    }

    pub(super) fn paint_rig(
        &self,
        painter: &Painter,
        screen: impl Fn(Pos2) -> Pos2,
        pins: &[usize],
        focus: Option<Hit>,
        theme: &Theme,
    ) {
        // Axis and joint colors need to stand out over arbitrary artwork.
        const BLUE: Color32 = Color32::from_rgb(72, 165, 252);
        const SELECTED: Color32 = Color32::from_rgb(255, 177, 59);
        const DARK: Color32 = Color32::from_rgb(27, 33, 43);
        const SWIVEL: Color32 = Color32::from_rgb(213, 53, 69);
        const AXES: [Color32; 3] = [
            Color32::from_rgb(255, 97, 88),
            Color32::from_rgb(79, 211, 123),
            Color32::from_rgb(104, 163, 255),
        ];

        use crate::canvas::marks;
        let corner = theme.corner(sue_wm::ui::Radius::Xs);
        let active = focus.and_then(|hit| match hit {
            Hit::Ring(axis, _) | Hit::Tangent(axis, _) => Some(axis),
            _ => None,
        });
        let hovered = focus.and_then(|hit| {
            if let Hit::Part(part) = hit {
                Some(part)
            } else {
                None
            }
        });
        // Do not drown small hands in controllers. Hairlines and narrow
        // dots for fingers, larger grips for whole limbs.
        for bone in &self.bones {
            let points = bone.points.map(&screen);
            let lit = Some(bone.index) == self.chosen;
            let near = Some(bone.index) == hovered;
            let line = if lit {
                SELECTED
            } else if near {
                Color32::WHITE
            } else {
                BLUE.gamma_multiply(if bone.behind { 0.22 } else { 0.50 })
            };
            if lit || near {
                painter.line_segment(points, (5.0, DARK.gamma_multiply(0.65)));
            }
            painter.line_segment(points, (if lit || near { 2.5 } else { 1.1 }, line));
        }
        for ring in &self.rings {
            let color = AXES[ring.axis];
            let width = if active == Some(ring.axis) { 3.2 } else { 1.6 };
            let points: Vec<_> = ring.points.iter().copied().map(&screen).collect();
            painter.add(Shape::line(
                points.clone(),
                Stroke::new(width + marks::firm(theme), DARK.gamma_multiply(0.55)),
            ));
            painter.add(Shape::line(points, Stroke::new(width, color)));
        }
        for arrow in &self.arrows {
            let [a, b] = arrow.points.map(&screen);
            let along = (b - a).normalized();
            let across = vec2(-along.y, along.x);
            let color = AXES[arrow.axis];
            let size = if matches!(focus, Some(Hit::Arrow(i,_)) if i == arrow.axis) {
                8.0
            } else {
                6.0
            };
            painter.line_segment([a, b], (4.0, DARK));
            painter.line_segment([a, b], (2.5, color));
            painter.add(Shape::convex_polygon(
                vec![
                    b + along * size,
                    b - along * size + across * size,
                    b - along * size - across * size,
                ],
                color,
                (1.0, DARK),
            ));
        }
        for selected in [false, true] {
            for bone in self
                .bones
                .iter()
                .filter(|bone| (Some(bone.index) == self.chosen) == selected)
            {
                let [start, end] = bone.points.map(&screen);
                if bone.index == 7 {
                    crate::launchers::note_mark(painter.ctx(), "figure.left-hand", start);
                }
                let near = Some(bone.index) == hovered;
                let small = start.distance(end) < if self.touch { 14.0 } else { 9.0 };
                let radius = if selected || near {
                    if self.touch { 7.5 } else { 5.5 }
                } else if small {
                    2.1
                } else if self.touch {
                    4.5
                } else {
                    3.2
                };
                if pins.contains(&bone.index) {
                    let side = if self.touch { 22.0 } else { 17.0 };
                    let pin = Rect::from_center_size(start, Vec2::splat(side));
                    painter.rect_stroke(pin, corner, (4.0, DARK), StrokeKind::Middle);
                    painter.rect_stroke(pin, corner, (2.4, BLUE), StrokeKind::Middle);
                }
                if bone.behind && !near && !selected {
                    painter.circle_stroke(start, radius, (1.2, BLUE.gamma_multiply(0.6)));
                    continue;
                }
                let color = if selected {
                    SELECTED
                } else if near {
                    Color32::WHITE
                } else {
                    BLUE
                };
                painter.circle_filled(start, radius + marks::hair(theme), DARK);
                painter.circle_filled(start, radius, color);
                if selected || near {
                    painter.circle_stroke(
                        start,
                        radius + marks::bold(theme),
                        (marks::firm(theme), Color32::WHITE),
                    );
                }
            }
        }
        for ring in &self.rings {
            let center = screen(ring.handle);
            let radius = if self.touch { 10.5 } else { 8.0 };
            let color = AXES[ring.axis];
            let lit = active == Some(ring.axis);
            painter.circle_filled(center, radius, if lit { color } else { DARK });
            painter.circle_stroke(center, radius, (1.5, color));
            painter.text(
                center,
                Align2::CENTER_CENTER,
                LETTERS[ring.axis],
                theme.text_font(TextRole::Caption),
                if lit { DARK } else { Color32::WHITE },
            );
        }
        if let Some((axis, knob, _)) = self.swivel {
            let (hinge, center) = (screen(axis), screen(knob));
            let radius = if self.touch { 14.0 } else { 10.0 };
            painter.line_segment([hinge, center], (1.8, SWIVEL));
            painter.circle_filled(center, radius, SWIVEL);
            let white = if focus == Some(Hit::Swivel) { 2.4 } else { 1.1 };
            painter.circle_stroke(center, radius, (white, Color32::WHITE));
            icons::paint(
                painter,
                Rect::from_center_size(center, Vec2::splat(radius - marks::bold(theme)) * 2.0),
                Icon::RotateRight,
                Color32::WHITE,
            );
        }
    }
}
