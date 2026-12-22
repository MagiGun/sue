use egui::{Align2, CornerRadius, Key, Pos2, Rect, Sense, Ui, Vec2, pos2, vec2};
use sue_wm::Theme;
use sue_wm::icons::Icon;
use sue_wm::ui::{self, Density, Radius, Space, TextRole};

use super::layout::{self, Layout};
use super::{Inspector, Pane, Reference, Target};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    Turn,
    Pan,
    Farther,
    Nearer,
    Fit,
    Opposite,
    Reset,
    Expand,
}

impl Action {
    const ALL: [Self; 8] = [
        Self::Turn,
        Self::Pan,
        Self::Farther,
        Self::Nearer,
        Self::Fit,
        Self::Opposite,
        Self::Reset,
        Self::Expand,
    ];

    fn label(self, expanded: bool) -> (Icon, String) {
        match self {
            Self::Turn => (Icon::ToolRotateView, tr!("views-3d-turn")),
            Self::Pan => (Icon::ToolHand, tr!("views-3d-pan")),
            Self::Farther => (Icon::ZoomOut, tr!("zoom-out")),
            Self::Nearer => (Icon::ZoomIn, tr!("zoom-in")),
            Self::Fit => (Icon::ZoomFit, tr!("views-3d-fit")),
            Self::Opposite => (Icon::FlipHorizontal, tr!("views-3d-opposite")),
            Self::Reset => (Icon::Reset, tr!("reset")),
            Self::Expand if expanded => (Icon::ViewGrid, tr!("views-3d-grid")),
            Self::Expand => (Icon::Fullscreen, tr!("views-3d-expand")),
        }
    }
}

impl Pane {
    fn zoom(&mut self, source: &Reference, factor: f32, anchor: Vec2) {
        if !factor.is_finite() || factor <= 0. || factor == 1. {
            return;
        }
        let old = source.span(&self.view);
        self.view.distance = (self.view.distance / factor).clamp(0.5, self.view.distance.max(100.));
        let shift = anchor * (source.span(&self.view) - old);
        self.view.pan[0] += shift.x;
        self.view.pan[1] += shift.y;
    }

    fn drag(&mut self, source: &Reference, delta: Vec2, height: f32, moving: bool) {
        if delta == Vec2::ZERO {
            return;
        }
        if moving {
            let unit = source.span(&self.view) / height.max(1.);
            self.view.pan[0] += delta.x * unit;
            self.view.pan[1] += delta.y * unit;
        } else {
            let yaw = (self.view.yaw - delta.x * 0.5 + 180.).rem_euclid(360.) - 180.;
            self.view = source.turn(self.view, yaw, self.view.pitch + delta.y * 0.5);
        }
    }

    fn opposite(&mut self, source: &Reference, target: Target) {
        if let Some(i) = self.preset {
            self.preset = Some(i ^ 1);
            self.reset(source, target);
        } else {
            self.view = source.turn(
                self.view,
                (self.view.yaw + 180.).rem_euclid(360.),
                -self.view.pitch,
            );
        }
    }
}

impl Inspector {
    fn act(&mut self, action: Action) {
        let Some(source) = self.source.as_ref().filter(|_| !self.applying) else {
            return;
        };
        let pane = &mut self.panes[self.chosen];
        match action {
            Action::Turn => self.moving = false,
            Action::Pan => self.moving = true,
            Action::Farther => pane.zoom(source, 0.8, Vec2::ZERO),
            Action::Nearer => pane.zoom(source, 1.25, Vec2::ZERO),
            Action::Fit => pane.view = source.fit(pane.view, self.target.size),
            Action::Opposite => pane.opposite(source, self.target),
            Action::Reset => pane.reset(source, self.target),
            Action::Expand => self.expanded = !self.expanded,
        }
    }

    fn toolbar(&mut self, ui: &Ui, theme: &Theme, layout: &Layout) {
        let enabled = self.source.is_some() && !self.applying;
        for (index, action) in Action::ALL.into_iter().enumerate() {
            let rect = layout.button(index);
            let (icon, label) = action.label(self.expanded);
            let selected = match action {
                Action::Turn => Some(!self.moving),
                Action::Pan => Some(self.moving),
                _ => None,
            };
            let salt = ("sue-3d-views", index);
            let keys = match action {
                Action::Nearer => "+",
                Action::Farther => "−",
                Action::Fit => "F",
                Action::Reset => "R",
                _ => "",
            };
            let response = if layout.named() && !matches!(action, Action::Farther | Action::Nearer)
            {
                let button = match selected {
                    Some(on) => ui::toggle_button(salt, &label, on),
                    None => ui::button(salt, &label),
                };
                button.icon(icon).shortcut(keys).enabled(enabled).show_at(
                    ui,
                    rect.shrink2(Vec2::X * theme.space(Space::P2)),
                    theme,
                )
            } else {
                let mut button = ui::icon_button(salt, icon, &label);
                if rect.width() >= 60. {
                    button = button.caption(&label);
                }
                if let Some(on) = selected {
                    button = button.selected(on);
                }
                button
                    .shortcut(keys)
                    .enabled(enabled)
                    .show_at(ui, rect, theme)
            };
            if response.clicked() {
                self.act(action);
                ui.ctx().request_repaint();
            }
        }
    }

    fn keys(&mut self, ui: &Ui, height: f32) {
        let pressed =
            |key| ui.input(|i| i.key_pressed(key) && !i.modifiers.command && !i.modifiers.alt);
        for (i, key) in [Key::Num1, Key::Num2, Key::Num3, Key::Num4]
            .into_iter()
            .enumerate()
        {
            if pressed(key) {
                self.chosen = i;
            }
        }
        for (key, action) in [
            (Key::Plus, Action::Nearer),
            (Key::Equals, Action::Nearer),
            (Key::Minus, Action::Farther),
            (Key::F, Action::Fit),
            (Key::R, Action::Reset),
            (Key::Space, Action::Expand),
        ] {
            if pressed(key) && (key != Key::Space || ui.memory(|m| m.focused().is_none())) {
                self.act(action);
            }
        }
        let Some(source) = &self.source else { return };
        let delta = vec2(
            i32::from(pressed(Key::ArrowRight)) as f32 - i32::from(pressed(Key::ArrowLeft)) as f32,
            i32::from(pressed(Key::ArrowDown)) as f32 - i32::from(pressed(Key::ArrowUp)) as f32,
        );
        let moving = self.moving || ui.input(|i| i.modifiers.shift);
        self.panes[self.chosen].drag(source, delta * 10., height, moving);
    }

    fn input(&mut self, ui: &Ui, frame: &Layout) -> bool {
        let Some(source) = &self.source else {
            return false;
        };
        let mut quick = false;
        let touch = ui.input(egui::InputState::multi_touch);
        if let Some(touch) = &touch {
            self.pinching = self.pinching.or_else(|| {
                (0..4).find(|&i| {
                    (!self.expanded || self.chosen == i)
                        && frame.pane(i, self.expanded).contains(touch.center_pos)
                })
            });
        } else if self.pinching.is_some() {
            // Releasing one finger must not orbit under the finger left.
            if !ui.input(|i| i.pointer.any_down()) {
                self.pinching = None;
            }
            return false;
        }
        for (i, pane) in self.panes.iter_mut().enumerate() {
            if self.expanded && self.chosen != i {
                continue;
            }
            let rect = frame.pane(i, self.expanded);
            let response = ui.interact(
                rect,
                ui.scope_id().with(("3d-inspect", i)),
                Sense::click_and_drag(),
            );
            let name = pane.label();
            response.widget_info(|| {
                egui::WidgetInfo::selected(egui::Role::RadioButton, true, self.chosen == i, &name)
            });
            let image = canvas(rect, self.target.size);
            let height = image.height().max(1.);
            let anchor = |at: Pos2| (image.clamp(at) - image.center()) / height;
            if let Some(touch) = &touch {
                if self.pinching == Some(i) {
                    self.chosen = i;
                    pane.drag(source, touch.translation_delta, height, true);
                    pane.zoom(source, touch.zoom_delta, anchor(touch.center_pos));
                    quick = touch.translation_delta != Vec2::ZERO || touch.zoom_delta != 1.;
                }
                continue;
            }
            if response.clicked() || response.drag_started() {
                self.chosen = i;
                response.request_focus();
            }
            if response.double_clicked() {
                pane.view = source.fit(pane.view, self.target.size);
            }
            if response.dragged() {
                let pan = self.moving
                    || ui.input(|i| {
                        i.modifiers.shift
                            || i.pointer.button_down(egui::PointerButton::Secondary)
                            || i.pointer.button_down(egui::PointerButton::Middle)
                    });
                pane.drag(source, response.drag_delta(), height, pan);
                quick |= response.drag_delta() != Vec2::ZERO;
            }
            if response.hovered() {
                let scroll = ui.input_mut(|i| std::mem::take(&mut i.smooth_scroll_delta.y));
                if scroll != 0. {
                    self.chosen = i;
                    let at = response.hover_pos().unwrap_or_else(|| image.center());
                    pane.zoom(source, (scroll / 380.).clamp(-0.6, 0.6).exp(), anchor(at));
                    quick = true;
                }
                ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
            }
        }
        quick
    }

    pub(super) fn controls(&mut self, ui: &mut Ui, theme: &Theme) -> bool {
        let density = Density::of(ui);
        let touch = density == Density::Touch;
        let mut room = ui.available_rect_before_wrap().size();
        // If the user manually shrinks a window below even a single row
        // of views, let the host scroll it rather than squeezing them away.
        room.y = room.y.max(if room.x < 440. { 208. } else { 112. });
        let (room, _) = ui.allocate_exact_size(room, Sense::hover());
        if room.width() < 48. || room.height() < 48. {
            return false;
        }
        let layout = Layout::new(
            room,
            density.icon_button().max(ui::TOOL_BUTTON),
            self.readonly.is_some() || self.applying,
        );
        let mut quick = false;
        if !self.applying && self.source.is_some() {
            let height = canvas(layout.pane(self.chosen, self.expanded), self.target.size).height();
            self.keys(ui, height);
            quick = self.input(ui, &layout);
        }
        self.toolbar(ui, theme, &layout);
        if let Some(status) = layout.status {
            let text = if self.applying {
                tr!("views-3d-rendering")
            } else if let Some(note) = &self.readonly {
                note.clone()
            } else if self.source.is_none() {
                tr!("views-3d-loading")
            } else if touch || status.width() < 530. {
                if self.moving {
                    tr!("views-3d-touch-pan")
                } else {
                    tr!("views-3d-touch")
                }
            } else if self.moving {
                tr!("views-3d-hint-pan")
            } else {
                tr!("views-3d-hint")
            };
            let painter = ui.painter_at(status);
            let font = theme.text_font(TextRole::Caption);
            let shown = painter.text(
                status.left_center(),
                Align2::LEFT_CENTER,
                text,
                font.clone(),
                theme.text_muted(),
            );
            if status.right() - shown.right() > 140. {
                let [w, h] = self.target.size;
                painter.text(
                    status.right_center(),
                    Align2::RIGHT_CENTER,
                    format!("{w} x {h}"),
                    font,
                    theme.text_muted(),
                );
            }
        }
        for (index, pane) in self.panes.iter().enumerate() {
            if self.expanded && index != self.chosen {
                continue;
            }
            let area = layout.pane(index, self.expanded);
            pane.paint(ui, theme, area, self.target.size, index == self.chosen);
        }
        quick
    }
}

fn pane_header(rect: Rect) -> Rect {
    let height = if rect.height() >= Density::Regular.row() * 5. {
        Density::Regular.row()
    } else {
        TextRole::BodyStrong.line_height() + Space::P4.pt()
    };
    Rect::from_min_size(rect.min, vec2(rect.width(), height))
}

fn stage(rect: Rect) -> Rect {
    let frame = rect.shrink(Theme::STRONG_STROKE);
    Rect::from_min_max(pos2(frame.left(), pane_header(rect).bottom()), frame.max)
}

fn canvas(rect: Rect, size: [u32; 2]) -> Rect {
    layout::image(stage(rect).shrink(ui::hairline_width()), size)
}

impl Pane {
    fn paint(&self, ui: &Ui, theme: &Theme, rect: Rect, size: [u32; 2], selected: bool) {
        let painter = ui.painter_at(rect);
        let radius = theme.radius(Radius::Lg);
        let header = pane_header(rect);
        let fill = if selected {
            theme.fill_selected()
        } else {
            theme.surface(1)
        };
        painter.rect_filled(rect, radius, fill);
        let stage = stage(rect);
        let background = theme.void.lerp_to_gamma(theme.panel, 0.35);
        painter.rect_filled(stage, theme.radius(Radius::Xs), background);
        let edge = if selected {
            theme.selected_stroke()
        } else {
            theme.hairline()
        };
        painter.rect_stroke(rect, radius, edge, egui::StrokeKind::Inside);
        let font = theme.text_font(TextRole::Caption);
        let center = header.left_center();
        let pad = theme.space(Space::P8);
        let dot = theme.space(Space::P4);
        let mark = center + Vec2::X * (pad + dot);
        if selected {
            painter.circle_filled(mark, dot, theme.border_active);
        } else {
            let hair = theme.hairline().width;
            painter.circle_stroke(
                mark,
                (dot - hair).max(hair),
                egui::Stroke::new(hair, theme.border_strong_on(fill)),
            );
        }
        let name = painter.text(
            mark + Vec2::X * (dot + pad),
            Align2::LEFT_CENTER,
            self.label(),
            theme.text_font(TextRole::BodyStrong),
            theme.text,
        );
        if header.right() - name.right() > 108. {
            let camera = self.view;
            let angle = format!("{:.0}°  /  {:.0}°", camera.yaw, camera.pitch);
            painter.text(
                header.right_center() - Vec2::X * pad,
                Align2::RIGHT_CENTER,
                angle,
                font.clone(),
                theme.text_muted_on(fill),
            );
        }
        let picture = canvas(rect, size);
        if let Some(texture) = &self.texture {
            let paper = if theme.is_light() {
                theme.panel
            } else {
                theme.text_muted_on(background)
            };
            painter.rect_filled(picture, CornerRadius::ZERO, paper);
            let uv = Rect::from_min_max(Pos2::ZERO, pos2(1., 1.));
            painter.image(
                texture.id(),
                picture,
                uv,
                crate::panels::run_button::UNTINTED,
            );
        } else if self.ready() {
            painter.text(
                stage.center(),
                Align2::CENTER_CENTER,
                tr!("views-3d-outside"),
                font,
                theme.text_muted_on(background),
            );
        }
    }
}
