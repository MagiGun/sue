//! Channel, interpolation, point selection and exact numeric entry.

use super::*;
use crate::anim::motion::batch::Op;
use crate::panels::timeline::icon;
use sue_wm::ui::Tip;

struct Row {
    rect: Rect,
    gap: f32,
}

impl Row {
    fn take(&mut self, width: f32) -> Rect {
        let rect = Rect::from_min_size(
            self.rect.min,
            vec2(width.min(self.rect.width().max(0.0)), self.rect.height()),
        );
        self.rect.min.x = rect.right() + self.gap;
        rect
    }

    fn square(&mut self) -> Rect {
        self.take(self.rect.height())
    }
}

/// Exact values shown while a numeric field is being dragged. The egui
/// field needs its last value back on the next frame to continue a drag.
fn display(source: Source<'_>, pick: Pick, drag: Option<Drag>) -> Option<[f64; 2]> {
    match drag {
        Some(Drag::Key { to, value, .. }) => Some([
            crate::anim::frame_index(to, source.rate) as f64,
            value * source.multiplier(),
        ]),
        Some(Drag::Handle { offset, .. }) => {
            let key = source.keys()[pick.index(source.keys())?];
            Some([
                (key.time.seconds() + offset[0]) * source.rate.as_f64(),
                (key.value + offset[1]) * source.multiplier(),
            ])
        }
        None => source.point(source.keys(), pick),
    }
}

impl Graph {
    /// How many keys are chosen, or how far a drag has taken them.
    fn group_text(&self, source: Source<'_>) -> String {
        let shown = |value: f64| {
            let value = (value * 100.0).round() / 100.0;
            // No minus sign on a value that rounds to nothing.
            format!("{:+}", if value == 0.0 { 0.0 } else { value })
        };
        match self.group.op() {
            Some(Op::Move { frames, value }) => format!(
                "{frames:+} {}  {} {}",
                tr!("graph-frame-unit"),
                shown(value * source.multiplier()),
                source.suffix(),
            ),
            Some(Op::Retime { first, last }) => {
                tr!("graph-span", first = first + 1, last = last + 1)
            }
            Some(Op::Scale { factor, .. }) => format!("{:.0}%", factor * 100.0),
            None => tr!("graph-keys", count = self.group.times.len()),
        }
    }

    pub(super) fn controls(
        &mut self,
        ui: &mut Ui,
        area: Rect,
        source: &mut Source<'_>,
        action: &mut Action,
        theme: &Theme,
    ) -> Rect {
        let side = Density::of(ui).icon_button();
        let gap = theme.space(Space::P2);
        let left = area.left() + gap;
        let right = area.right() - gap;
        let mut row = Row {
            rect: Rect::from_min_max(
                pos2(left, area.top() + gap),
                pos2(right, area.top() + gap + side),
            ),
            gap,
        };
        if self.picker.width > 0. {
            row.take(self.picker.width);
        }
        let animation = source.entity.ext::<Animation>();
        let names: Vec<String> = source
            .channels()
            .iter()
            .enumerate()
            .map(|(axis, &key)| {
                let name = if let Some(joint) = source.joint {
                    let label = match axis {
                        0 => tr!("graph-joint-x"),
                        1 => tr!("graph-joint-y"),
                        _ => tr!("graph-joint-z"),
                    };
                    if joint.fixed(axis) {
                        tr!("property-3d-locked", name = label.as_str())
                    } else {
                        label
                    }
                } else {
                    match key {
                        three::YAW => tr!("camera-angle"),
                        three::PITCH => tr!("camera-height"),
                        three::PAN_X => tr!("graph-camera-pan-x"),
                        three::PAN_Y => tr!("graph-camera-pan-y"),
                        three::DISTANCE => tr!("distance"),
                        three::FOV => tr!("perspective"),
                        three::MANGA => tr!("manga-perspective"),
                        three::TRAVEL => tr!("world-flight-distance"),
                        three::LIGHT => tr!("light"),
                        three::LIGHT_HEIGHT => tr!("light-height"),
                        three::INTENSITY => tr!("light-intensity"),
                        three::AMBIENT => tr!("ambient-light"),
                        three::FOG => tr!("fog"),
                        three::FOG_HEIGHT => tr!("fog-height"),
                        three::OBJECT_X => {
                            format!("{} {}", tr!("world-model-name"), tr!("position-x"))
                        }
                        three::OBJECT_Y => {
                            format!("{} {}", tr!("world-model-name"), tr!("position-y"))
                        }
                        three::OBJECT_Z => tr!("world-panel-depth"),
                        three::OBJECT_YAW => tr!("turn-round"),
                        three::OBJECT_PITCH => tr!("turn-lean"),
                        three::OBJECT_ROLL => tr!("turn-tilt"),
                        three::OBJECT_SCALE => tr!("object-scale"),
                        motion::POSITION_X | camera::X => tr!("position-x"),
                        motion::POSITION_Y | camera::Y => tr!("position-y"),
                        motion::SCALE | camera::SCALE => tr!("scale"),
                        motion::ROTATION | camera::ANGLE => tr!("rotation"),
                        motion::CENTER_X | camera::PIVOT_X => tr!("center-of-rotation-x"),
                        motion::CENTER_Y | camera::PIVOT_Y => tr!("center-of-rotation-y"),
                        motion::OPACITY | camera::OPACITY => tr!("opacity"),
                        mix::LEVEL => tr!("mixer-level"),
                        mix::PAN => tr!("mixer-pan"),
                        _ => key.to_owned(),
                    }
                };
                let count = animation
                    .and_then(|a| a.channel(key))
                    .map_or(0, |curve| curve.keys().len());
                if count == 0 {
                    name
                } else {
                    format!("{name} ({count})")
                }
            })
            .collect();
        let channel_width = (row.rect.width() - 4.0 * (side + gap)).clamp(1.0, 6.0 * side);
        let mut index = source.channel;
        let response = wm_ui::dropdown(
            (
                "graph-channel",
                source.entity.id(),
                source.joint.map(|j| (j.model, j.index)),
            ),
            &mut index,
            &names,
        )
        .label(&tr!("graph-channel"))
        .show_at(ui, row.take(channel_width), theme);
        wm_ui::tooltip(response, &Tip::new(&tr!("graph-channel")), theme);
        if index != source.channel {
            source.channel = index;
            self.choose(*source);
        }
        if wm_ui::icon_button("graph-select", icon("tool-select"), &tr!("graph-select"))
            .selected(self.group.picking)
            .show_at(ui, row.square(), theme)
            .clicked()
        {
            self.group.picking = !self.group.picking;
        }
        if wm_ui::icon_button("graph-fit", icon("zoom-fit"), &tr!("graph-fit"))
            .show_at(ui, row.square(), theme)
            .clicked()
        {
            self.view = Some(View::fit(*source));
        }
        let at = Pick::key(source.time(source.frame));
        if wm_ui::icon_button("graph-add", icon("keyframe-add"), &tr!("add-keyframe"))
            .enabled(!source.read_only() && at.index(source.keys()).is_none())
            .show_at(ui, row.square(), theme)
            .clicked()
        {
            self.group.times.clear();
            self.selected = source.add(
                [
                    f64::from(source.frame),
                    source.current() * source.multiplier(),
                ],
                action,
            );
        }
        let count = self
            .group
            .times
            .len()
            .max(usize::from(self.selected.is_some()));
        let remove = if source.joint.is_some() && source.keys().len() <= count {
            tr!("graph-last-joint-key")
        } else if count > 1 {
            tr!("graph-delete-keys")
        } else {
            tr!("delete-keyframe")
        };
        if wm_ui::icon_button("graph-delete", icon("minus"), &remove)
            .enabled(source.can_delete(count))
            .show_at(ui, row.square(), theme)
            .clicked()
        {
            self.delete(*source, action);
        }
        if let Some(pick) = self.selected {
            let rows = if source.joint.is_some() { 4.0 } else { 5.0 };
            if row.rect.width() < side * 11.5
                && area.height() > rows * side
                && area.width() >= 8.0 * side
            {
                row.rect = Rect::from_min_max(
                    pos2(left, row.rect.bottom() + gap),
                    pos2(right, row.rect.bottom() + gap + side),
                );
            }
            self.point_controls(ui, &mut row, *source, pick, action, theme);
        }
        let remaining = row.rect.width();
        let keyed = source.camera || motion::keyframes_on(source.entity);
        if !keyed
            && !source.keys().is_empty()
            && remaining >= side
            && wm_ui::icon_button(
                "graph-enable",
                icon("keyframes"),
                &tr!("enable-layer-keyframes"),
            )
            .enabled(!source.locked)
            .show_at(ui, row.square(), theme)
            .clicked()
        {
            action.edit = Some(motion::enable_keyframes(source.entity.id(), true));
        }
        if row.rect.width() >= side * 2.0 {
            let text = if source.read_only() {
                tr!("graph-locked")
            } else if !keyed && !source.keys().is_empty() {
                tr!("graph-disabled")
            } else if !self.group.times.is_empty() {
                self.group_text(*source)
            } else {
                let name = || source.entity.name().to_owned();
                self.title.clone().unwrap_or_else(name)
            };
            ui.painter().with_clip_rect(row.rect).text(
                row.rect.left_center() + egui::Vec2::X * gap,
                Align2::LEFT_CENTER,
                text,
                theme.text_font(TextRole::Caption),
                if source.read_only() {
                    theme.danger()
                } else {
                    theme.text_muted()
                },
            );
        }
        let size = theme.text_font(TextRole::Caption).size;
        let top = row.rect.bottom() + 2.0 * gap;
        ui.painter()
            .hline(area.x_range(), top - gap, theme.hairline());
        Rect::from_min_max(
            pos2(left + size * 4.3, top + size + 3.0 * gap),
            pos2(right - size * 0.8, area.bottom() - size * 0.65),
        )
    }

    fn point_controls(
        &mut self,
        ui: &mut Ui,
        row: &mut Row,
        source: Source<'_>,
        mut pick: Pick,
        action: &mut Action,
        theme: &Theme,
    ) {
        let keys = source.keys();
        let Some(segment) = pick.segment(keys) else {
            return;
        };
        let key = keys[segment];
        let times = if self.group.times.is_empty() {
            vec![key.time]
        } else {
            self.group.times.clone()
        };
        let side = row.rect.height();
        if row.rect.width() < 2.5 * side {
            return;
        }
        let mut names = vec![
            tr!("keyframe-smooth"),
            tr!("keyframe-linear"),
            tr!("keyframe-hold"),
        ];
        let mode = |time: Time| {
            if graph::manual(source.entity, source.name(), time) {
                return Some(3);
            }
            let key = keys[Pick::key(time).index(keys)?];
            Some(match Ease::of(key.interpolation) {
                Ease::Smooth => 0,
                Ease::Linear => 1,
                Ease::Hold => 2,
            })
        };
        let mut ease = mode(key.time).unwrap_or(0);
        if times.iter().any(|&time| mode(time) != Some(ease)) {
            names.push(tr!("graph-mixed"));
            ease = 3;
        } else if ease == 3 {
            names.push(tr!("graph-manual"));
        }
        let before = ease;
        let compact = source.joint.is_some() && row.rect.width() < side * 11.5;
        let ease_width = if compact {
            row.rect.width() * 0.30
        } else {
            4.1 * side
        };
        let response = wm_ui::dropdown(
            ("graph-ease", source.entity.id(), source.name(), key.time),
            &mut ease,
            &names,
        )
        .label(&tr!("keyframe-interpolation"))
        .enabled(!source.read_only())
        .show_at(ui, row.take(ease_width), theme);
        wm_ui::tooltip(response, &Tip::new(&tr!("graph-ease-help")), theme);
        if before != ease
            && !source.read_only()
            && let Some(ease) = Ease::ALL.get(ease)
        {
            action.edit = source
                .picks(&times)
                .ease(source.arena, source.entity.id(), *ease);
            self.selected = Some(Pick::key(pick.time));
            return;
        }
        // Handles and exact values belong to one key.
        if !self.group.times.is_empty() {
            return;
        }
        if row.rect.width() < 2.2 * side {
            return;
        }
        let mut parts = vec![None];
        let mut labels = vec![tr!("graph-key")];
        for (side, name) in [(Side::In, tr!("graph-in")), (Side::Out, tr!("graph-out"))] {
            if source
                .point(
                    keys,
                    Pick {
                        side: Some(side),
                        ..pick
                    },
                )
                .is_some()
            {
                parts.push(Some(side));
                labels.push(name);
            }
        }
        let mut part = parts
            .iter()
            .position(|&item| item == pick.side)
            .unwrap_or(0);
        let part_width = if compact {
            row.rect.width() * 0.27
        } else {
            2.5 * side
        };
        let response = wm_ui::dropdown(
            ("graph-part", source.entity.id(), source.name(), pick.time),
            &mut part,
            &labels,
        )
        .label(&tr!("graph-part"))
        .enabled(parts.len() > 1)
        .show_at(ui, row.take(part_width), theme);
        wm_ui::tooltip(response, &Tip::new(&tr!("graph-part")), theme);
        if pick.side != parts[part] {
            pick.side = parts[part];
            self.selected = Some(pick);
        }
        let minimum = if compact { 3.5 } else { 4.0 };
        if row.rect.width() < side * minimum {
            return;
        }
        let Some(mut point) = display(source, pick, self.pending.and_then(|p| p.drag)) else {
            return;
        };
        let width = ((row.rect.width() - row.gap) * 0.5).min(side * 3.25);
        let key = pick.side.is_none();
        let mut field_drag = false;
        let mut field_end = false;
        let mut change = false;
        point[0] += 1.0;
        for (axis, value) in point.iter_mut().enumerate() {
            let (label, suffix) = if axis == 0 {
                (tr!("graph-point-frame"), tr!("graph-frame-unit"))
            } else {
                (tr!("graph-point-value"), source.suffix().to_owned())
            };
            let range = if axis == 0 && key {
                1.0..=f64::from(source.length)
            } else {
                -1e10..=1e10
            };
            let response = wm_ui::number_field(
                (
                    "graph-field",
                    source.entity.id(),
                    source.name(),
                    pick.time,
                    pick.side,
                    axis,
                ),
                value,
            )
            .label(&label)
            .suffix(&suffix)
            .range(range)
            .speed(if axis == 0 {
                if key { 0.25 } else { 0.025 }
            } else {
                0.1 * source.step()
            })
            .decimals(if axis == 0 && key { 0 } else { 3 })
            .step(if axis == 0 && key { 1.0 } else { 0.01 })
            .enabled(!source.read_only())
            .show_at(ui, row.take(width), theme);
            let response = wm_ui::tooltip(response, &Tip::new(&label), theme);
            field_drag |= response.dragged();
            field_end |= response.drag_stopped();
            change |= response.changed();
        }
        point[0] -= 1.0;
        if source.read_only() || self.cancelled {
            return;
        }
        if field_drag {
            self.pending = Some(Pending {
                pick,
                revision: source.entity.revision(),
                origin: None,
                drag: source.propose(pick, point),
            });
        } else {
            let drag = if field_end && self.pending.is_some_and(|pending| pending.origin.is_none())
            {
                self.pending.take().and_then(|pending| pending.drag)
            } else if change {
                source.propose(pick, point)
            } else {
                None
            };
            if let Some(drag) = drag {
                self.commit(source, drag, action);
            }
        }
    }
}
